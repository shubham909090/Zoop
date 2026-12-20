// Host-side gatekeeper. Every request from the remote helper passes through here:
// it must parse, the session must be live, and the host must have granted the
// matching permission. Input and command queues are independent. The engine orders desktop
// operations per window. Ending a session or withdrawing a permission cancels
// older work before it can reach a later session.

import {runFlow} from './flow';
import { ownerHint, privateSearch } from '../shared/privateInput';
import { isTabNavigation } from '../shared/navigation';
import {
  type AgentResponse,
  type EngineRequest,
  GRANT_FOR_OP,
  type Grants,
  NO_GRANTS,
  ProtocolError,
  describeRequest,
  grantsReduced,
  parseEngineRequest,
  parseGrants,
} from '../shared/protocol';

export interface Engine {
  run(request: unknown, navigationKeys?:readonly string[]): Promise<unknown>;
  windowForRef?(ref: string): string | undefined;
  close(): void;
}

export interface Activity {
  at: number;
  summary: string;
  outcome: 'done' | 'refused' | 'failed';
  detail?: string;
}

export interface HostSessionDeps {
  createEngine(allowForeground:(id:string)=>boolean): Engine;
  extra?(request: Extract<EngineRequest,{op:'shell'|'visual'|'web'}>): Promise<unknown>;
  resetExtra?(handoff?:'hold'|'return'|'held'):void;
  running?(activity:string):void;
  onActivity(activity: Activity): void;
}

const MAX_ERROR_TEXT = 500;

/** Engines report failures as `{ ok: false, error: { code, message } }` instead of throwing. */
function engineFailure(result: unknown): string | undefined {
  if (!result || typeof result !== 'object' || (result as { ok?: unknown }).ok !== false) return undefined;
  const error = (result as { error?: unknown }).error;
  if (typeof error === 'string') return error.slice(0, MAX_ERROR_TEXT) || 'The request failed.';
  const e = (error && typeof error === 'object' ? error : {}) as { code?: unknown; message?: unknown };
  const message = typeof e.message === 'string' && e.message ? e.message.slice(0, MAX_ERROR_TEXT) : 'The request failed.';
  const code = typeof e.code === 'string' && /^[A-Z0-9_]{1,64}$/.test(e.code) ? e.code : undefined;
  return code ? `${message} (${code})` : message;
}

interface Cancellation {
  promise: Promise<'cancelled'>;
  cancel(): void;
}

function newCancellation(): Cancellation {
  let cancel!: () => void;
  const promise = new Promise<'cancelled'>((resolve) => {
    cancel = () => resolve('cancelled');
  });
  return { promise, cancel };
}

export class HostSession {
  private grants: Grants = { ...NO_GRANTS };
  private engine: Engine | undefined;
  private shellBusy=new Set<string>();
  private runningCommands=new Map<symbol,string>();
  private terminalQueue: Promise<unknown> = Promise.resolve();
  private active = false;
  // The connection to the helper is interrupted: nothing runs until it is proven live again.
  private paused = false;
  private local = false;
  // Older helpers may ignore ownerInputRequired and request a targeted
  // fallback photo anyway. Keep only window ids, never the private content.
  private readonly privateWindows = new Set<string>();
  private blockAllFallbacks = false;
  private inputQueue: Promise<unknown> = Promise.resolve();

  get ownerControl(): boolean { return this.active && this.local; }

  // This latch is independent of connectivity. Neither a network recovery nor
  // a grant update can pass control back to the helper.
  takeControl(local: boolean): void {
    if (!this.active || this.local === local) return;
    this.local = local;
    this.invalidate(local ? 'hold' : 'return');
  }
  // Every request belongs to the generation it arrived in. Ending, restarting or
  // narrowing a session starts a new generation; older requests can then never
  // run, act or deliver a result.
  private generation = 0;
  private cancellation = newCancellation();
  // Counts ended sessions, to tell "session over" from "permissions narrowed".
  private sessionSerial = 0;
  helperName = '';

  constructor(private readonly deps: HostSessionDeps) {}

  get isActive(): boolean {
    return this.active;
  }

  get isPaused(): boolean {
    return this.active && this.paused;
  }

  get currentGrants(): Grants {
    return { ...this.grants };
  }

  start(helperName: string, grants: unknown): Grants {
    this.end();
    this.helperName = helperName;
    this.grants = parseGrants(grants);
    this.active = true;
    return this.currentGrants;
  }

  /**
   * The connection dropped: stop running and queued work now (and the engine with it) but
   * keep the session and its grants, so End and permission changes still work while it
   * reconnects. Returns true if this paused a live session.
   */
  pause(): boolean {
    if (!this.active || this.paused) return false;
    this.paused = true;
    this.invalidate();
    return true;
  }

  /** The same channel proved live and resynced. Grants are unchanged by recovery. */
  resume(): Grants {
    if (!this.active) throw new Error('No active session');
    this.paused = false;
    return this.currentGrants;
  }

  setGrants(grants: unknown): Grants {
    if (!this.active) throw new Error('No active session');
    const next = parseGrants(grants);
    // Includes dropping terminalSession while terminal itself stays on.
    const reduced = grantsReduced(this.grants, next);
    this.grants = next;
    // Fail closed: any withdrawn permission stops in-flight work (including
    // running commands), drops queued requests and forgets snapshot refs.
    if (reduced) this.invalidate(this.local && next.view ? 'held' : undefined);
    return this.currentGrants;
  }

  end(): void {
    this.sessionSerial += 1;
    // Handoff, reconnection and grant changes reset refs within the same
    // session. Only a clean read or a new session can lift a privacy block.
    this.privateWindows.clear();
    this.blockAllFallbacks = false;
    this.active = false;
    this.local = false;
    this.paused = false;
    this.grants = { ...NO_GRANTS };
    this.invalidate();
  }

  /** Starts a new generation: cancels queued and running requests and closes the engine. */
  private invalidate(handoff?:'hold'|'return'|'held'): void {
    this.generation += 1;
    this.deps.resetExtra?.(handoff);
    const engine = this.engine;
    this.engine = undefined;
    const cancellation = this.cancellation;
    this.cancellation = newCancellation();
    // Requests of the old generation refuse themselves; new ones never wait behind them.
    this.inputQueue = Promise.resolve();
    this.shellBusy.clear();
    this.runningCommands.clear();
    this.terminalQueue = Promise.resolve();
    cancellation.cancel();
    try {
      engine?.close();
    } catch {
      // Closing is best effort; the engine is discarded either way.
    }
  }

  handle(raw: unknown): Promise<AgentResponse> {
    const generation = this.generation;
    const serial = this.sessionSerial;
    let request: EngineRequest;
    try {
      request = parseEngineRequest(raw);
    } catch (error) {
      return Promise.resolve({ ok: false, error: error instanceof ProtocolError ? error.message : 'Invalid request' });
    }
    if ((request.op!=='web' && GRANT_FOR_OP[request.op] === 'interact') || (request.op==='visual' && ((request.action==='point'||request.action==='gesture')||request.action==='photo'))) {
      // Native pointer actions are outside the accessibility engine's input lock.
      const task = this.inputQueue.then(() => this.process(request, generation, serial));
      this.inputQueue = task.catch(() => undefined);
      return task;
    }
    if(request.op==='shell'){
      const lane=request.lane??'';
      if(this.shellBusy.has(lane))return Promise.resolve({ok:false,error:'Terminal busy. Nothing was sent.'});
      this.shellBusy.add(lane);
      return this.process(request,generation,serial).finally(()=>{
        if(generation===this.generation)this.shellBusy.delete(lane);
      });
    }
    if (request.op !== 'terminal') return this.process(request, generation, serial);
    const queued = Date.now();
    const run = this.terminalQueue.then(() => Date.now()-queued>90_000 ? {ok:false as const,error:'The command expired in the queue. Nothing was sent.'}:this.process(request, generation, serial));
    this.terminalQueue = run.catch(() => undefined);
    return run;
  }

  private async process(request: EngineRequest, generation: number, serial: number, keys?:readonly string[]): Promise<AgentResponse> {
    const summary = keys ? 'Navigate · '+keys.join(' → ') : describeRequest(request);
    const refuse = (error: string): AgentResponse => {
      this.deps.onActivity({ at: Date.now(), summary, outcome: 'refused', detail: error });
      return { ok: false, error };
    };
    const grant = GRANT_FOR_OP[request.op];
    const stale = () => generation !== this.generation || !this.active;
    if (!this.active || serial !== this.sessionSerial) return refuse('The session has ended.');
    if (this.local) return refuse('The owner has control. Nothing was done. Wait for them to hand back.');
    if (this.paused) return refuse('The connection was interrupted. Nothing was done.');
    if (generation !== this.generation) return refuse('The session changed before this could run. Nothing was done.');
    if (!this.grants[grant]) return refuse(`The person you are helping has not allowed "${grant}".`);

    if(request.op==='flow'){
      const result=await runFlow(request,async step=>{
        const reply=await this.process(step,generation,serial);
        if(step.op==='snapshot'&&(this.blockAllFallbacks||this.privateWindows.has(step.windowId)))
          return {ok:false,error:ownerHint};
        return reply;
      },this.cancellation.promise,stale,()=>{
        const active=this.engine;
        this.engine=undefined;
        active?.close();
      });
      if(stale())return refuse('Flow interrupted. Do not replay.');
      return {ok:true,result};
    }
    if (request.op === 'batch') {
      // An older helper might skip preflight. Reject known stale sequences
      // before sending even the first shortcut to the real desktop.
      const changed = new Set<string>();
      for (const step of request.steps) {
        if (step.op === 'window' || step.op === 'press') changed.add(step.windowId);
        if ('ref' in step && this.engine?.windowForRef) {
          const target = this.engine.windowForRef(step.ref);
          if (!target || changed.has(target))
            return refuse('Nothing was sent. End the batch with a fresh snapshot before using refs. (STALE_REF)');
        }
      }
      // Own the input queue once. Each step still goes through consent, cancellation and activity.
      const results: unknown[] = [];
      const started = performance.now();
      for (let index=0;index<request.steps.length;index++) {
        const step=request.steps[index];
        if (step.op==='snapshot' && request.steps[index-1]?.op==='setValue') {
          // Let editable controls publish the change before the terminal read.
          await Promise.race([new Promise(r=>setTimeout(r,65)),this.cancellation.promise]);
          if(stale())return refuse('Session changed. Check the result before continuing.');
        }
        if (request.waitFor && step.op==='snapshot') {
          // Stop at the observation. No action depends on untrusted screen text.
          // At most three reads, no extra network turns or repeated inputs.
          const deadline = performance.now()+1500;
          const cancelled = this.cancellation.promise;
          let lastRead: unknown;
          for (const delay of [0,90,240]) {
            if (delay) {
              await Promise.race([new Promise(r=>setTimeout(r,delay)),cancelled]);
              if (stale()) return refuse('Session changed while waiting. Check state before continuing.');
              if (performance.now()>=deadline) break;
            }
            const read=await this.process({...step,query:request.waitFor},generation,serial);
            if (stale()) return refuse('Session changed. Prior actions may have completed. Do not replay.');
            if (!read.ok) return {ok:false,error:'Final read failed after '+results.length+' actions. Never replay automatically. '+read.error};
            lastRead=read.result;
            const observed=read.result as {controls?:unknown[]};
            const found=Array.isArray(observed?.controls) && observed.controls.length>0;
            if (found || delay===240 || performance.now()>=deadline) {
              results.push(observed);
              return {ok:true,result:{ok:true,results,observed:found,hostMs:Math.round(performance.now()-started),
                next:found?'Text observed. Use the new refs.':'Text not observed. Check the current window before another action.'}};
            }
          }
          // A slow initial read can leave no budget for the follow-up. Keep its
          // snapshot instead of dropping the result and forcing another trip.
          results.push(lastRead);
          return {ok:true,result:{ok:true,results,observed:false,hostMs:Math.round(performance.now()-started),
            next:'Read budget expired. Inspect the final snapshot. Do not replay.'}};
        }
        const group:string[]=[];
        if (step.op==='press' && 'key' in step && isTabNavigation(step.key)) {
          for (const next of request.steps.slice(index)) {
            if (next.op!=='press' || !('key' in next) || next.windowId!==step.windowId || !isTabNavigation(next.key)) break;
            group.push(next.key);
          }
        }
        const reply = await this.process(step,generation,serial,group.length>1?group:undefined);
        if (stale()) return refuse('The session changed. Check state before continuing. Do not replay the sequence.');
        if (!reply.ok) return {ok:false, error:'Step ' + (results.length+1) + ' failed after ' + results.length +
          ' completed. Later steps skipped. Check state before retrying. ' + reply.error};
        const state=reply.result as {identityChanged?:boolean; delivery?:string};
        if ((state?.identityChanged || (state?.delivery==='unknown'||state?.delivery==='delivery_uncertain')) && results.length+1 < request.steps.length)
          return {ok:false,error:'Uncertain outcome at step '+(results.length+1)+'. Later actions skipped. List windows again.'};
        const grouped=(reply.result as {navigationResults?:unknown[]})?.navigationResults;
        if (group.length>1 && Array.isArray(grouped) && grouped.length===group.length) {
          results.push(...grouped);
          index+=group.length-1;
        } else results.push(reply.result);
      }
      return {ok:true,result:{ok:true, results, hostMs:Math.round(performance.now()-started)}};
    }

    if(request.op==='visual' && request.gesture==='drop' && (this.blockAllFallbacks ||
       !request.targetWindowId || this.privateWindows.has(request.targetWindowId)))return refuse(ownerHint);
    if (request.op==='visual' && request.action==='photo' && request.windowId &&
        (this.blockAllFallbacks || this.privateWindows.has(request.windowId))) return refuse(ownerHint);
    if (request.op==='shell' && !this.grants.terminalSession) return refuse('An interactive terminal needs Run commands for this session.');
    if (request.op==='visual' && (request.action==='point'||request.action==='gesture') && !this.grants.interact) return refuse('Visual clicks require Use your apps.');
    const terminal=request.op==='terminal'||request.op==='shell';
    const token=Symbol();
    const cancelled = this.cancellation.promise;
    try {
      if(terminal){
        this.runningCommands.set(token,summary);
        this.deps.running?.(summary);
      }
      let task:Promise<unknown>;
      if (request.op==='web'||request.op==='shell'||request.op==='visual') {
        if (!this.deps.extra) return refuse('Update the host to use this tool.');
        task=this.deps.extra(request);
      } else task=(this.engine ??= this.deps.createEngine(id => !this.blockAllFallbacks && !this.privateWindows.has(id))).run(request,keys);
      const outcome = await Promise.race([task, cancelled]);
      if (outcome === 'cancelled' || stale() || !this.grants[grant]) {
        return refuse(
          this.paused
            ? 'The connection was interrupted while this was running; it was stopped.'
            : this.active && serial === this.sessionSerial
            ? 'The person you are helping changed permissions while this was running; it was stopped.'
            : 'The session ended while this was running.',
        );
      }
      const failure = engineFailure(outcome);
      if (request.op === 'snapshot') {
        const read = outcome as { ownerInputRequired?: boolean; complete?: boolean; identityUnproven?: boolean; controls?: unknown[]; omittedControls?: number };
        if (privateSearch(request.query) || privateSearch(request.role) || read?.ownerInputRequired === true) {
          if (this.privateWindows.size < 128) this.privateWindows.add(request.windowId);
          else if (!this.privateWindows.has(request.windowId)) this.blockAllFallbacks = true;
        } else if (!request.query && !request.role && !request.interactive && !failure && read?.complete === true && !read.identityUnproven &&
                   !read.omittedControls && read.controls?.length) {
          this.privateWindows.delete(request.windowId);
        }
      }
      if (failure !== undefined) {
        this.deps.onActivity({ at: Date.now(), summary, outcome: 'failed', detail: failure });
        return { ok: false, error: failure };
      }
      if (request.op !== 'visual' || request.action !== 'readVideo') this.deps.onActivity({ at: Date.now(), summary, outcome: 'done' });
      return { ok: true, result: outcome };
    } catch (error) {
      if (stale()) return refuse('The session ended while this was running.');
      const message = (error instanceof Error ? error.message : String(error)).slice(0, MAX_ERROR_TEXT);
      this.deps.onActivity({ at: Date.now(), summary, outcome: 'failed', detail: message });
      return { ok: false, error: message };
    } finally {
      if(terminal && !stale()){
        this.runningCommands.delete(token);
        this.deps.running?.([...this.runningCommands.values()].at(-1)??'');
      }
    }
  }
}
