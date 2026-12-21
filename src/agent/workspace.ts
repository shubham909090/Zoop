// Helper-side orchestration of the existing engine ops, so an agent can find,
// read and act on windows across many apps in one call. It adds no wire op:
// every step is one ordinary EngineRequest sent through `send`, so the host's
// grants, stale-ref checks and activity log apply to each step as before.
//
// Keep only window ids and short keyed digests of controls: role/name for matching
// after native ambiguity, whole rows for "what changed" reads and for carrying an
// unchanged control's ref to a newer read. Never cache field values, images or
// text between calls.
// WorkspaceError carries structured recovery details through CLI and MCP.

import {ownerHint,privateControl,privateSearch} from '../shared/privateInput';
import {hmac} from '@noble/hashes/hmac';
import {sha256} from '@noble/hashes/sha2';
import {bytesToHex,randomBytes} from '@noble/hashes/utils';
import { type EngineRequest, parseEngineRequest } from '../shared/protocol';
import {controlLine} from './compact';
import {Team,TeamBusy,worker} from './team';
import type { LocalRequest } from './tools';

type Send = (request: EngineRequest) => Promise<unknown>;
type Obj = Record<string, unknown>;
type Control = { ref?: string; role?: string; name?: string; value?: string; description?: string; depth?: number; [k: string]: unknown };

export const WORKSPACE_LIMITS = { windowIds: 5, candidates: 20, apps: 30, knownSnapshots: 64, responseChars: 900_000, filterChars: 200 };

const EXTRA_FIELDS = ['visualFallback', 'app', 'title', 'group', 'windowIds', 'interactive', 'query', 'role', 'limit', 'waitSeconds', 'changes', 'verify', 'expect'];
const REF_OPS = new Set(['click', 'control', 'rightClick', 'scroll', 'setValue']);
/** What a read covered: reads compare or carry refs only within the same scope. */
const scopeOf = (r: Obj) => JSON.stringify([r.query ?? null, r.role ?? null, r.interactive === true, r.menu === true, r.popover === true]);
const REF_SNAPSHOT = /^@([A-Za-z0-9_-]{3,64}):e\d{1,7}$/;
// Engine refusals raised before anything reaches the app (src/engine.ts).
const NOT_SENT_CODES = new Set(['INVALID_REQUEST', 'INVALID_REF', 'STALE_REF', 'UNKNOWN_REF', 'TEXT_TOO_LARGE', 'DESKTOP_BUSY', 'APP_NOT_RESPONDING', 'ELEVATED_WINDOW']);
// The helper's send throws Error('message (CODE)') when the host engine answered with a failure
// (src/main/hostSession.ts). Errors without a code come from the connection or session layer
// (ended, reconnecting, permissions changed, timed out): after those nothing more is read.
const ENGINE_CODE = /\(([A-Z0-9_]{1,64})\)$/;
// Uncoded refusals that the host or helper raise before sending anything.
const NOT_SENT_TEXT = /Nothing was (sent|done)|has not allowed/;

class SessionChanged extends Error {}

/**
 * A structured refusal or failed action. The message is the JSON detail, so MCP (isError: true)
 * and the CLI (stderr, non-zero exit) both report it as an error without losing candidates or next steps.
 */
export class WorkspaceError extends Error {
  constructor(readonly detail: Obj) {
    super(JSON.stringify(detail, null, 2));
    this.name = 'WorkspaceError';
  }
}

interface Failure {
  error: Obj;
  delivered: false | 'unknown';
  /** The host engine answered and the session is still live, so one fresh snapshot may be read. */
  canRead: boolean;
}

/** Classifies an action failure, thrown (real helper) or returned as { ok: false } (engine shape). */
function failureOf(thrown: unknown, result?: unknown): Failure {
  if (thrown === undefined) {
    const e = isObj(result) && isObj(result.error) ? result.error : { message: String((isObj(result) && result.error) || 'The request failed.') };
    const notSent = e.retry === 'safe' || NOT_SENT_CODES.has(String(e.code));
    return { error: e, delivered: notSent ? false : 'unknown', canRead: !notSent && typeof e.code === 'string' && e.code !== 'ENGINE_CLOSED' };
  }
  const message = thrown instanceof Error ? thrown.message : String(thrown);
  const code = ENGINE_CODE.exec(message)?.[1];
  const notSent = code ? NOT_SENT_CODES.has(code) : NOT_SENT_TEXT.test(message);
  return { error: code ? { code, message } : { message }, delivered: notSent ? false : 'unknown', canRead: !notSent && !!code && code !== 'ENGINE_CLOSED' };
}

const isObj = (v: unknown): v is Obj => !!v && typeof v === 'object' && !Array.isArray(v);
const lower = (v: unknown) => (typeof v === 'string' ? v.toLowerCase() : '');
const refusal = (code: string, message: string, extra: Obj = {}) => new WorkspaceError({ ok: false, error: { code, message }, ...extra });

function optText(r: Obj, key: string): string | undefined {
  const v = r[key];
  if (v === undefined) return undefined;
  if (typeof v !== 'string' || v.length === 0 || v.length > WORKSPACE_LIMITS.filterChars) {
    throw new Error(`"${key}" must be a non-empty string of at most ${WORKSPACE_LIMITS.filterChars} characters.`);
  }
  return v;
}
function optFlag(r: Obj, key: string): boolean {
  const v = r[key];
  if (v === undefined || v === false) return false;
  if (v === true) return true;
  throw new Error(`"${key}" must be true or false.`);
}

interface Filter {
  interactive: boolean;
  query?: string;
  role?: string;
  limit?: number;
}
function optLimit(r: Obj): number | undefined {
  const v = r.limit;
  if (v === undefined) return undefined;
  const n = typeof v === 'string' && /^\d{1,4}$/.test(v) ? Number(v) : v;
  if (typeof n !== 'number' || !Number.isInteger(n) || n < 1 || n > 2000) throw new Error('"limit" must be a whole number from 1 to 2000.');
  return n;
}
const readFilter = (r: Obj): Filter => ({ interactive: optFlag(r, 'interactive'), query: optText(r, 'query'), role: optText(r, 'role'), limit: optLimit(r) });
const filtering = (f: Filter) => f.interactive || f.query !== undefined || f.role !== undefined || f.limit !== undefined;

function matchesText(c: Control, text: string): boolean {
  const normalize = (v:unknown) => lower(v).replace(/\r\n?/g,'\n');
  const needle = normalize(text);
  return [c.name, c.value, c.description, c.cell].some(v => normalize(v).includes(needle));
}

// Older hosts may expose an unfiltered protected field or a placeholder
// without the flag. Remove the control and its descendants before learning refs.
function protectRead(result:unknown):unknown{
  if(!isObj(result) || !Array.isArray(result.controls))return result;
  if(!result.controls.some(c=>isObj(c) && privateControl(c)))return result;
  const controls:unknown[]=[];
  let hiddenDepth:number|undefined;
  for(const c of result.controls){
    if(!isObj(c))continue;
    if(hiddenDepth!==undefined && (typeof c.depth!=='number' || c.depth>hiddenDepth))continue;
    hiddenDepth=undefined;
    if(privateControl(c)){
      hiddenDepth=typeof c.depth==='number'?c.depth:0;
      controls.push({role:'protected',name:'Owner input required',depth:hiddenDepth});
    }else controls.push(c);
  }
  return {...result,controls,ownerInputRequired:true,next:ownerHint};
}

/** Compacts a snapshot result by filter and trims it to `budget` JSON characters. Failed results pass through. */
function shape(result: unknown, filter: Filter, budget: number): unknown {
  if (!isObj(result) || result.ok !== true || !Array.isArray(result.controls)) return result;
  const out: Obj = { ...result };
  let controls = result.controls as Control[];
  if (filtering(filter)) {
    const role = filter.role?.toLowerCase();
    controls = controls
      .filter((c) => (!filter.interactive || typeof c.ref === 'string') && (!role || lower(c.role).includes(role)) && (!filter.query || matchesText(c, filter.query)))
      .map(({ depth: _depth, ...rest }) => rest);
    out.totalControls = result.controls.length;
    out.shownControls = controls.length;
  }
  if (filter.limit !== undefined && controls.length > filter.limit) {
    out.moreControls = controls.length - filter.limit;
    controls = controls.slice(0, filter.limit);
    out.shownControls = controls.length;
    out.note = [out.note, `Showing the first ${filter.limit} controls. Find others with query or role, or raise limit.`].filter(Boolean).join(' ');
  }
  out.controls = controls;
  let size = JSON.stringify(out).length;
  if (size > budget) {
    const all = controls.length;
    while (size > budget && controls.length > 0) {
      controls = controls.slice(0, Math.floor((controls.length * budget * 0.9) / size));
      out.controls = controls;
      size = JSON.stringify(out).length;
    }
    out.truncatedControls = all - controls.length;
    out.note = [out.note, 'Response size limit: some controls were left out; narrow with interactive, query or role.'].filter(Boolean).join(' ');
  }
  return out;
}

type Win = { windowId: string; app: string; title: string; [k: string]: unknown };

export class AgentWorkspace {
  private team = new Team();
  private listing?:Promise<unknown>;
  private frame?: {id:string;agent:string;target:string};
  private readers = new Map<string,string>();
  private browsers=new Map<number,string>();
  private shells = new Map<string,{id:string;until:number}>();
  private generation = 0;
  private snapshotWindows = new Map<string, string>();
  private signatures = new Map<string, Map<string,string>>();
  private batchVerify = new Set<string>();
  /** Per read, in order: the control's ref (if any) and a keyed digest of its whole row. */
  private rows = new Map<string, {scope: string; list: [string | undefined, string][]}>();
  /** The newest read of each window. */
  private latest = new Map<string, string>();
  private key = randomBytes(32);
  private signature(c:Control) {
    return bytesToHex(hmac(sha256,this.key,JSON.stringify([c.role,c.name])).subarray(0,12));
  }

  /** Call when the session ends, pauses or changes: forgets ids and makes in-flight calls fail. */
  reset(keepShells=false): void {
    this.generation++;
    this.team.reset();
    this.browsers.clear();
    this.listing=undefined;
    this.frame=undefined;
    this.readers.clear();
    if(!keepShells)this.shells.clear();
    this.snapshotWindows.clear();
    this.signatures.clear();
    this.batchVerify.clear();
    this.rows.clear();
    this.latest.clear();
    this.key=randomBytes(32);
  }

  async run(local: LocalRequest, send: Send, photo?: (windowId:string)=>Promise<unknown>): Promise<unknown> {
    if (local.kind !== 'engine') throw new Error('Unknown request');
    const {agent:name,...raw} = local.request;
    const agent=worker(name);
    if(raw.op==='team'){
      const generation=this.generation;
      const state=await this.team.command(agent,raw);
      if(this.generation!==generation)throw Error('Session changed. Recheck the team.');
      if(raw.team==='release' && this.frame?.agent===agent)this.frame=undefined;
      return {...state,browsers:[...this.browsers].map(([slot,agent])=>({slot,agent:agent||'unlabelled'})),terminals:[...this.shells].filter(([,s])=>s.until>performance.now()).map(([name])=>name||'unlabelled')};
    }
    const scope=this.team.scope(agent);
    try {
      return await this.execute(raw,agent,scope.use,send,photo);
    } finally {scope.done();}
  }

  async visual(raw: Obj, capture: (request:Obj)=>Promise<unknown>){
    const {agent:name,...request}=raw;
    const agent=worker(name);
    const scope=this.team.scope(agent);
    const generation=this.generation;
    try {
      if((request.action==='point'||request.action==='gesture')){
        if(!this.frame || request.frame!==this.frame.id || this.frame.agent!==agent)
          throw Error('Take a fresh photo as this agent. Nothing was sent.');
        scope.use([this.frame.target,...(request.gesture==='drop' && typeof request.targetWindowId==='string'?[request.targetWindowId]:[])]);
        this.frame=undefined;
        this.listing=undefined;
      } else if(request.action==='photo'){
        scope.use([typeof request.windowId==='string'?request.windowId:'screen']);
      }
      const result=await capture(request);
      if((request.action==='point'||request.action==='gesture')&&generation===this.generation)this.listing=undefined;
      if(generation!==this.generation)throw Error('Session changed. Inspect before continuing.');
      if(request.action==='photo'&&isObj(result)&&typeof result.frame==='string'){
        this.frame={id:result.frame,agent,target:typeof result.windowId==='string'?result.windowId:'screen'};
      }
      return result;
    } finally {scope.done();}
  }

  private async execute(raw:Obj,agent:string,use:(ids:string[])=>void,send:Send,photo?: (windowId:string)=>Promise<unknown>):Promise<unknown>{
    const moved:{from:string;to:string}[]=[];
    raw=this.carry(raw,agent,moved);
    const result=await this.dispatch(raw,agent,use,send,photo);
    return moved.length && isObj(result) ? {...result,refsUpdated:moved} : result;
  }

  /**
   * A ref from an older read of a window this agent read again names the same
   * control in the newer read when its whole row is unchanged and appears as
   * often in both reads (matched by order). Anything else stays as given, so
   * the engine refuses it as stale before sending.
   */
  private carry(raw:Obj,agent:string,moved:{from:string;to:string}[]):Obj{
    const one=(step:unknown):unknown=>{
      if(!isObj(step)||!REF_OPS.has(String(step.op))||typeof step.ref!=='string')return step;
      const to=this.newer(step.ref,agent);
      if(!to)return step;
      moved.push({from:step.ref,to});
      return {...step,ref:to};
    };
    if(raw.op==='batch'&&Array.isArray(raw.steps))return {...raw,steps:raw.steps.map(one)};
    return one(raw) as Obj;
  }

  private newer(ref:string,agent:string):string|undefined{
    const sid=REF_SNAPSHOT.exec(ref)?.[1];
    const windowId=sid&&this.snapshotWindows.get(sid);
    const latest=windowId&&this.latest.get(windowId);
    if(!sid||!latest||latest===sid||this.readers.get(sid)!==agent||this.readers.get(latest)!==agent)return;
    const old=this.rows.get(sid), now=this.rows.get(latest);
    if(!old||!now||old.scope!==now.scope)return;
    const at=old.list.findIndex(([r])=>r===ref);
    if(at<0)return;
    const digest=old.list[at][1];
    const nth=old.list.slice(0,at).filter(([,d])=>d===digest).length;
    const same=now.list.filter(([,d])=>d===digest);
    if(same.length!==old.list.filter(([,d])=>d===digest).length)return;
    return same[nth][0];
  }

  /** Rows of the newer read that the older one lacked, by position, plus counts. */
  private changes(base:string|undefined,sid:unknown,agent:string){
    const old=base&&this.rows.get(base), now=typeof sid==='string'&&this.rows.get(sid);
    if(!old||!now||base===sid||old.scope!==now.scope||this.readers.get(base)!==agent)return;
    const left=new Map<string,number>();
    for(const [,d] of old.list)left.set(d,(left.get(d)??0)+1);
    const added=new Set<number>();
    now.list.forEach(([,d],i)=>{
      const n=left.get(d)??0;
      if(n>0)left.set(d,n-1); else added.add(i);
    });
    let removed=0;
    for(const n of left.values())removed+=n;
    return {added,unchanged:now.list.length-added.size,removed};
  }

  /** Keeps only the new or changed controls of a fresh read, with a short summary. */
  private onlyChanges(read:unknown,base:string|undefined,agent:string):unknown{
    if(!isObj(read)||read.ok!==true||!Array.isArray(read.controls)||read.contentMissing===true||read.ownerInputRequired===true||read.identityUnproven===true)return read;
    const diff=this.changes(base,read.snapshotId,agent);
    if(!diff)return read;
    return {...read,controls:read.controls.filter((_,i)=>diff.added.has(i)),
      changes:{unchanged:diff.unchanged,removed:diff.removed},
      next:diff.added.size||diff.removed?'Only new or changed controls are listed. Refs from your previous read still work for unchanged ones.':
        'Nothing changed since your previous read. Its refs still work.'};
  }

  private async dispatch(raw:Obj,agent:string,use:(ids:string[])=>void,send:Send,photo?: (windowId:string)=>Promise<unknown>):Promise<unknown>{
    // Check all targets synchronously before sending even the first batch step.
    const generation = this.generation;
    const guard=(parsed:EngineRequest)=>{
      if(parsed.op==='flow'){
        // A future dialog has no id yet. Reserve the screen for dynamic scopes.
        use(parsed.steps.map(s=>s.windowId??'screen'));
        return;
      }
      const keys:string[]=[];
      for(const op of parsed.op==='batch'?parsed.steps:[parsed]){
        if(op.op==='launch'||op.op==='surface')this.team.checkFocus(agent);
        if(op.op==='launch'){
          const slot=/^Chrome guest ([1-4])$/i.exec(op.app)?.[1];
          if(slot)keys.push('guest-'+slot);
        }
        if('windowId' in op && op.windowId)keys.push(op.windowId);
        if(op.op==='window'&&op.action==='quit')keys.push('screen');
        if('ref' in op){
          const sid=REF_SNAPSHOT.exec(op.ref)?.[1];
          const win=sid&&this.snapshotWindows.get(sid);
          if(win)keys.push(win);
          else if(agent)throw refusal('UNKNOWN_REF','Take a fresh snapshot with your agent label. Nothing was sent.',{delivered:false});
          else keys.push('screen');
          if(sid && this.readers.has(sid) && this.readers.get(sid)!==agent)
            throw refusal('FOREIGN_REF','Take your own snapshot after handoff. Nothing was sent.',{
              windowId:win,owner:win?this.team.owner(win):undefined,delivered:false});
        }
      }
      use(keys);
    };
    // "app" names the launch target. Only windows/snapshot use it as a filter.
    const extended = isObj(raw) && EXTRA_FIELDS.some(k =>
      raw[k] !== undefined && !(raw.op === 'launch' && k === 'app'));
    const step = async (request: Obj): Promise<unknown> => {
      if (generation !== this.generation) throw new SessionChanged();
      let result: unknown;
      try {
        const parsed=parseEngineRequest(request);
        if(parsed.op==='batch'){
          const changed=new Set<string>();
          for(const step of parsed.steps){
            if(step.op==='window'||step.op==='press')changed.add(step.windowId);
            if('ref' in step){
              const snap=REF_SNAPSHOT.exec(step.ref)?.[1];
              const id=snap && this.snapshotWindows.get(snap);
              if(id && changed.has(id))throw Error('Window changes invalidate its refs. Nothing was sent. Use the fresh ref directly or focus and take a new snapshot first.');
            }
          }
        }
        guard(parsed);
        if(parsed.op==='web'){
          const owner=this.browsers.get(parsed.slot);
          if(owner!==undefined && owner!==agent)throw refusal('FOREIGN_BROWSER','Use your own test browser.',{owner,delivered:false});
          if(owner===undefined && parsed.action!=='open' && parsed.action!=='close')throw Error('Open the browser first.');
          // Reserve before sending, so concurrent workers cannot claim the same slot.
          const opening=owner===undefined && parsed.action==='open';
          if(opening)this.browsers.set(parsed.slot,agent);
          const reply=await send(parsed).catch(error=>{
            if(opening && generation===this.generation && this.browsers.get(parsed.slot)===agent)this.browsers.delete(parsed.slot);
            throw error;
          });
          if(generation!==this.generation)throw new SessionChanged();
          if(parsed.action==='close')this.browsers.delete(parsed.slot);
          return reply;
        }
        if(parsed.op==='shell') {
          delete parsed.lane;
          if(agent)parsed.lane=agent;
          // Older peers may ignore the lane. Never forward another agent's handle.
          if(parsed.action!=='open' && parsed.id!==this.shells.get(agent)?.id)
            throw refusal('FOREIGN_SHELL','Terminal expired or owned by a different worker. Nothing was sent.',{delivered:false});
        }
        // Collapse overlapping inventory requests without caching completed
        // reads. A mutation always starts a new inventory generation.
        if(parsed.op==='windows'){
          const pending=this.listing??=send(parsed);
          try { result=await pending; }
          finally { if(this.listing===pending)this.listing=undefined; }
        }else{
          const mutates=parsed.op!=='snapshot'&&parsed.op!=='status';
          if(mutates){
            this.listing=undefined;
            if(parsed.op!=='shell'&&parsed.op!=='terminal')this.frame=undefined;
          }
          try { result=await send(parsed); }
          finally { if(mutates && generation===this.generation)this.listing=undefined; }
        }
        if(generation!==this.generation)throw new SessionChanged();
        if(parsed.op==='shell' && isObj(result) && result.ok===true){
          for(const [name,s] of this.shells)if(s.until<=performance.now())this.shells.delete(name);
          if(parsed.action==='close'||typeof result.exitCode==='number')this.shells.delete(agent);
          else if(typeof result.id==='string'&&/^[a-f0-9]{32}$/.test(result.id)){
            this.shells.delete(agent);
            this.shells.set(agent,{id:result.id,until:performance.now()+300_000});
            while(this.shells.size>16)this.shells.delete(this.shells.keys().next().value!);
          }
        }
        if(parsed.op==='windows' && isObj(result) && Array.isArray(result.windows)){
          result={...result,windows:result.windows.map(w=>{
            if(!isObj(w)||typeof w.windowId!=='string')return w;
            const {claim:_peerClaim,...win}=w;
            const claim=this.team.owner(w.windowId);
            return claim?{...win,claim}:win;
          })};
        }
        if(parsed.op==='snapshot')result=protectRead(result);
        if(parsed.op==='flow' && isObj(result)){
          if(isObj(result.snapshot)){
            result.snapshot=protectRead(result.snapshot);
            if(!result.snapshotBeforeAction)this.learn(result.snapshot,agent);
          }
          if(result.ok===false)throw new WorkspaceError(result);
        }
        if(parsed.op==='batch' && isObj(result) && Array.isArray(result.results))
          result={...result,results:result.results.map(protectRead)};
      } catch (error) {
        // A pause or disconnect rejects in-flight requests: report the session change, never the step error.
        if (generation !== this.generation) throw new SessionChanged();
        if(error instanceof Error && /--force/.test(error.message) && /POLICY_DENIED/.test(error.message))
          throw Error('Shortcut blocked. Zoop does not support force. Check the exact target before continuing. (POLICY_DENIED)');
        const failedStep=error instanceof Error && request.op==='batch' && Array.isArray(request.steps)
          ? request.steps[Number(/^Step (\d+) failed/.exec(error.message)?.[1])-1] : request;
        if (error instanceof Error && ENGINE_CODE.exec(error.message)?.[1]==='AMBIGUOUS_TARGET'
            && isObj(failedStep) && typeof failedStep.ref==='string' && ['click','rightClick','setValue','scroll'].includes(String(failedStep.op))) {
          const id=REF_SNAPSHOT.exec(failedStep.ref)?.[1];
          const windowId=id && this.snapshotWindows.get(id);
          const match=id && this.signatures.get(id)?.get(failedStep.ref);
          if(windowId && match) {
            // A read may recover the target. Never dispatch another input,
            // including when the native adapter reports the retry is safe.
            let fresh:unknown;
            try { fresh=await step({op:'snapshot',windowId,deep:true}); }
            catch(readError){ if(readError instanceof SessionChanged)throw readError; }
            const candidates:Obj[]=[];
            const parents:Control[]=[];
            if(isObj(fresh)&&fresh.ok===true&&fresh.windowId===windowId&&!fresh.identityUnproven&&Array.isArray(fresh.controls)){
              for(const c of fresh.controls as Control[]){
                if(!isObj(c))continue;
                while(parents.length && (parents.at(-1)?.depth??0)>=(c.depth??0))parents.pop();
                if(typeof c.ref==='string' && this.signature(c)===match){
                  candidates.push({ref:c.ref,role:c.role,name:c.name,
                    within:parents.slice(-2).map(p=>({role:p.role,name:p.name}))});
                  if(candidates.length===5)break;
                }
                if(c.name)parents.push(c);
              }
            }
            throw refusal('AMBIGUOUS_TARGET',error.message,{windowId,delivered:'unknown',verified:null,candidates,
              next:candidates.length?'Inspect these fresh matches and the outcome before acting. Never replay automatically.':
                'Check the current window. Use a focused shortcut or a shared photo if appropriate. Never replay automatically.'});
          }
        }
        throw error;
      }
      if (generation !== this.generation) throw new SessionChanged();
      if (request.op === 'batch' && isObj(result) && Array.isArray(result.results) && Array.isArray(request.steps)) {
        const last=request.steps.at(-1);
        this.learn(result.results.at(-1),agent,isObj(last)&&last.op==='snapshot'?scopeOf(last):undefined);
      }
      this.learn(result,agent,request.op==='snapshot'?scopeOf(request):undefined);
      return result;
    };
    try {
      if (!extended) {
        try {
          return await step(raw);
        } catch (error) {
          if (error instanceof SessionChanged || error instanceof TeamBusy || error instanceof WorkspaceError) throw error;
          const failure = failureOf(error);
          const code = String(failure.error.code);
          if (!['click', 'rightClick', 'scroll', 'setValue'].includes(String(raw.op)) ||
              !['STALE_REF', 'UNKNOWN_REF', 'AMBIGUOUS_TARGET'].includes(code)) throw error;
          const sid = typeof raw.ref === 'string' && REF_SNAPSHOT.exec(raw.ref)?.[1];
          const windowId = sid && this.snapshotWindows.get(sid);
          if (!windowId) throw error;
          // Re-read only a known scope. An action is never retried or inferred.
          let candidates: unknown;
          try {
            const read = await step({ op: 'snapshot', windowId });
            if (isObj(read) && read.windowId === windowId && read.ok === true &&
                !read.identityUnproven && Array.isArray(read.controls)) {
              candidates = shape(read, { interactive: true }, 32_000);
            }
          } catch (readError) {
            if (readError instanceof SessionChanged) throw readError;
          }
          throw new WorkspaceError({
            ok: false, delivered: failure.delivered, error: failure.error, windowId, candidates,
            next: 'Inspect the new candidates. Do not repeat the action. If content is missing, check the window or use a fresh photo only with screen sharing enabled.',
          });
        }
      }
      switch (raw.op) {
        case 'windows':
          return await this.windows(raw, step);
        case 'snapshot':
          return await this.snapshot(raw, agent, step, photo && (async id=>{
            if(this.generation!==generation)throw new SessionChanged();
            try { return await this.visual({agent:agent||undefined,action:'photo',windowId:id},()=>photo(id)); }
            finally { if(this.generation!==generation)throw new SessionChanged(); }
          }));
        case 'rightClick':
        case 'scroll':
        case 'click':
        case 'setValue':
          return await this.act(raw, agent, step);
        default:
          throw new Error(`Op "${String(raw.op)}" takes no extra options.`);
      }
    } catch (error) {
      if (error instanceof SessionChanged) {
        throw new Error('The session changed during this call. Results were discarded; anything already sent has an unknown outcome. Call remote_session and do not repeat actions blindly.');
      }
      throw error;
    }
  }

  private forget(id: string): void {
    const windowId=this.snapshotWindows.get(id);
    if(windowId&&this.latest.get(windowId)===id)this.latest.delete(windowId);
    this.rows.delete(id);
    this.snapshotWindows.delete(id);
    this.signatures.delete(id);
    this.readers.delete(id);
    this.batchVerify.delete(id);
  }

  private learn(result: unknown,agent:string,scope?:string): void {
    if (!isObj(result) || result.ok !== true || typeof result.snapshotId !== 'string' || typeof result.windowId !== 'string') return;
    const digests=new Map<string,string>();
    const list:[string|undefined,string][]=[];
    if(Array.isArray(result.controls))for(const c of result.controls.slice(0,3000)){
      if(!isObj(c))continue;
      const ref=typeof c.ref==='string' && c.ref.length<=90 ? c.ref : undefined;
      if(ref && typeof c.name==='string' && c.name)digests.set(ref,this.signature(c));
      list.push([ref,bytesToHex(hmac(sha256,this.key,JSON.stringify([controlLine({...c,ref:undefined}),c.depth??null])).subarray(0,10))]);
    }
    // Rows are kept only for a known scope of a complete list (all controls learned).
    if(scope!==undefined && Array.isArray(result.controls) && result.controls.length<=3000)this.rows.set(result.snapshotId,{scope,list});
    else this.rows.delete(result.snapshotId);
    this.latest.set(result.windowId,result.snapshotId);
    if(result.batchVerify===true)this.batchVerify.add(result.snapshotId);
    else this.batchVerify.delete(result.snapshotId);
    this.signatures.set(result.snapshotId,digests);
    this.snapshotWindows.delete(result.snapshotId);
    this.snapshotWindows.set(result.snapshotId, result.windowId);
    this.readers.set(result.snapshotId,agent);
    while (this.snapshotWindows.size > WORKSPACE_LIMITS.knownSnapshots) {
      const oldest=this.snapshotWindows.keys().next().value as string;
      const windowId=this.snapshotWindows.get(oldest);
      if(windowId&&this.latest.get(windowId)===oldest)this.latest.delete(windowId);
      this.rows.delete(oldest);
      this.signatures.delete(oldest);
      this.readers.delete(oldest);
      this.batchVerify.delete(oldest);
      this.snapshotWindows.delete(oldest);
    }
  }

  private async listMatching(raw: Obj, step: (r: Obj) => Promise<unknown>): Promise<{ result: Obj; all: Win[]; matched: Win[] } | { failed: unknown }> {
    const app = optText(raw, 'app')?.toLowerCase();
    const title = optText(raw, 'title')?.toLowerCase();
    const result = await step({ op: 'windows' });
    if (!isObj(result) || result.ok !== true || !Array.isArray(result.windows)) return { failed: result };
    const all = result.windows as Win[];
    const matched = all.filter((w) => (!app || lower(w.app).includes(app)) && (!title || lower(w.title).includes(title) || lower(w.profile).includes(title)));
    return { result, all, matched };
  }

  private async windows(raw: Obj, step: (r: Obj) => Promise<unknown>): Promise<unknown> {
    const group = optFlag(raw, 'group');
    const listed = await this.listMatching(raw, step);
    if ('failed' in listed) return listed.failed;
    const { result, all, matched } = listed;
    const out: Obj = { ...result, matched: matched.length, total: all.length };
    if (group) {
      const apps = new Map<string, Obj[]>();
      for (const { app, pid: _pid, ...win } of matched) {
        if (!apps.has(app)) apps.set(app, []);
        apps.get(app)!.push(win);
      }
      delete out.windows;
      out.apps = [...apps].map(([app, windows]) => ({ app, windows }));
    } else out.windows = matched;
    return out;
  }

  private async snapshot(raw: Obj, agent: string, step: (r: Obj) => Promise<unknown>, photo?: (windowId:string)=>Promise<unknown>): Promise<unknown> {
    const visual=optFlag(raw,'visualFallback');
    const changes=optFlag(raw,'changes');
    if(changes && (visual || raw.waitSeconds!==undefined))throw Error('Use changes without visual fallback or waiting.');
    if(visual && raw.windowIds!==undefined)throw Error('Visual fallback needs one foreground window.');
    const filter = readFilter(raw);
    const search = {...(filter.role?{role:filter.role}:{}),...(filter.interactive?{interactive:true}:{}),...(filter.query?{query:filter.query}:{}), ...(optFlag(raw,'deep')?{deep:true}:{}), ...(optFlag(raw,'menu')?{menu:true}:{}), ...(optFlag(raw,'popover')?{popover:true}:{})};
    if(visual && (search.menu||search.popover))throw Error('Visual fallback reads a window, not its menu bar or popover.');
    // A cut-off list must never look "thin" and trigger a photo.
    if(visual && filter.limit!==undefined)throw Error('Use limit without visual fallback.');
    if(search.menu&&search.popover)throw Error('Choose menu or popover.');
    // The newest earlier read of the window, before this read replaces it.
    const read1=async (windowId:string, budget:number)=>{
      const base=this.latest.get(windowId);
      const fresh=await step({op:'snapshot',windowId,...search});
      return shape(changes?this.onlyChanges(fresh,base,agent):fresh,filter,budget);
    };
    const byName = raw.app !== undefined || raw.title !== undefined;
    const forms = [raw.windowId !== undefined, raw.windowIds !== undefined, byName].filter(Boolean).length;
    if (forms !== 1) throw new Error('Give exactly one of windowId, windowIds, or app/title.');
    if (raw.waitSeconds !== undefined) {
      // Reads only, so a long wait (a deploy, an upload) never blocks other agents' input.
      const seconds = typeof raw.waitSeconds === 'string' && /^\d{1,3}$/.test(raw.waitSeconds) ? Number(raw.waitSeconds) : raw.waitSeconds;
      if (typeof seconds !== 'number' || !Number.isInteger(seconds) || seconds < 1 || seconds > 300) throw new Error('"waitSeconds" must be 1 to 300.');
      if (typeof raw.windowId !== 'string' || !filter.query || visual || search.menu || search.popover) throw new Error('Waiting needs one windowId and query (the text to wait for).');
      const started = performance.now();
      for (let pause = 1000; ; pause = Math.min(pause * 1.5, 5000)) {
        const read = shape(await step({ op: 'snapshot', windowId: raw.windowId, ...search }), filter, WORKSPACE_LIMITS.responseChars);
        const waited = Math.round((performance.now() - started) / 1000);
        if (!isObj(read) || read.ok !== true) return read;
        if (Array.isArray(read.controls) && read.controls.length) return { ...read, found: true, waitedSeconds: waited };
        // A sign-in or code prompt appeared instead: hand it to the owner now, not after the wait.
        if (read.ownerInputRequired === true) return { ...read, found: false, waitedSeconds: waited, next: ownerHint };
        // Misses replace each other: keep the ref table for other agents' reads.
        if (typeof read.snapshotId === 'string') this.forget(read.snapshotId);
        // The last read lands on the deadline itself.
        const left = seconds * 1000 - (performance.now() - started);
        if (left <= 0)
          throw refusal('NOT_FOUND', `"${filter.query}" did not appear within ${seconds} s. Read the window to see where it stands.`, { windowId: raw.windowId, waitedSeconds: waited });
        await new Promise(r => setTimeout(r, Math.min(pause, left)));
      }
    }

    if (raw.windowIds !== undefined) {
      const ids = raw.windowIds;
      if (!Array.isArray(ids) || ids.length === 0 || ids.length > WORKSPACE_LIMITS.windowIds || !ids.every((id) => typeof id === 'string' && id.length > 0)) {
        throw new Error(`"windowIds" must list 1 to ${WORKSPACE_LIMITS.windowIds} window ids.`);
      }
      const unique = [...new Set(ids as string[])];
      const budget = Math.floor(WORKSPACE_LIMITS.responseChars / unique.length);
      const snapshots: unknown[] = [];
      let stopped: string | undefined;
      // Refill each of three slots as soon as its own read finishes. Do not
      // hold fast apps behind a slow browser. Preserve the caller's order.
      let cursor=0;
      const readOne=async (windowId:string)=>{
        if (stopped !== undefined) {
          return { windowId, ok: false, error: { code: 'NOT_READ', message: 'Not read: an earlier window failed at the connection or session level.' } };
        }
        try {
          return await read1(windowId, budget);
        } catch (error) {
          if (error instanceof SessionChanged) throw error;
          if(error instanceof TeamBusy)return {windowId,ok:false,error:{code:'RESOURCE_BUSY',message:error.message}};
          const message = error instanceof Error ? error.message : String(error);
          const code = ENGINE_CODE.exec(message)?.[1];
          // A per-window engine failure (coded) lets the rest be read; anything else stops reading.
          if (!code || code === 'ENGINE_CLOSED') stopped = message;
          return { windowId, ok: false, error: { code: code ?? 'REQUEST_FAILED', message } };
        }
      };
      const readNext=async ()=>{
        while(cursor<unique.length){
          const index=cursor++;
          snapshots[index]=await readOne(unique[index]);
        }
      };
      await Promise.all(Array.from({length:Math.min(unique.length,3)},readNext));
      const out: Obj = { ok: true, snapshots, next: 'Each snapshot replaces older refs for its window. Act on refs from these results.' };
      if (stopped !== undefined) out.next = 'Reading stopped after a connection or session error. Call remote_session before reading or acting again.';
      return out;
    }

    let windowId = raw.windowId;
    if (byName) {
      const listed = await this.listMatching(raw, step);
      if ('failed' in listed) return listed.failed;
      const { all, matched } = listed;
      if (matched.length === 0) {
        const apps = [...new Set(all.map((w) => w.app))].slice(0, WORKSPACE_LIMITS.apps);
        throw refusal('NO_MATCHING_WINDOW', 'No open window matches. Check the app names below or list windows.', { apps });
      }
      if (matched.length > 1) {
        const candidates = matched.slice(0, WORKSPACE_LIMITS.candidates).map(({ windowId, app, title, profile, focused, minimized, accessible }) => ({
          windowId, app, title, ...(typeof profile==='string'?{profile}:{}),
          ...(typeof focused==='boolean'?{focused}:{}),
          ...(typeof minimized==='boolean'?{minimized}:{}),
          ...(typeof accessible==='boolean'?{accessible}:{})
        }));
        throw refusal('AMBIGUOUS_WINDOW', `${matched.length} windows match. Nothing was read. Pick one windowId (ask the user if unsure), or narrow app/title.`, {
          candidates,
          ...(matched.length > candidates.length ? { moreCandidates: matched.length - candidates.length } : {}),
        });
      }
      windowId = matched[0].windowId;
    }
    let read:unknown;
    try { read=await read1(windowId as string,WORKSPACE_LIMITS.responseChars); }
    catch(error){
      if(!visual || !photo || !(error instanceof Error) || !/Chromium tree is still thin.*\(ACTION_FAILED\)$/.test(error.message))throw error;
      read={ok:false,note:'The browser did not expose its page controls.'};
    }
    if (!visual || !photo || typeof windowId!=='string' || !isObj(read))return read;
    // A search of a very large window never saw its other fields: a photo could show private input.
    if(read.searched===true)return {...read,visualUnavailable:'This window is too large to check for private fields, so no photo. Search with other words or a role.'};
    if(read.ownerInputRequired===true || privateSearch(filter.query) || privateSearch(filter.role)){
      if(read.ok===false)throw refusal('OWNER_INPUT_REQUIRED',ownerHint,{windowId,ownerInputRequired:true});
      return {...read,ownerInputRequired:true,visualUnavailable:ownerHint,next:ownerHint};
    }
    const thin=read.ok===false || read.toolbarOnly===true || read.contentMissing===true ||
      (Array.isArray(read.controls) && (read.controls.length===0 ||
        (read.complete===false && !read.controls.some(c=>isObj(c)&&c.ref))));
    if(!thin)return read;
    try{
      const frame=await photo(windowId);
      if(!isObj(frame)||frame.windowId!==windowId)throw Error('Foreground changed. Check the intended window.');
      return {...frame,mode:'visual',next:'Photo of all shared displays. Confirm the foreground target before using point.'};
    }catch(error){
      if(error instanceof SessionChanged)throw error;
      const message=error instanceof Error?error.message:'Photo unavailable.';
      if(read.ok===false)throw refusal('NO_PAGE_CONTROLS',String(read.note),{windowId,next:message});
      return {...read,visualUnavailable:message};
    }
  }

  private async act(raw: Obj, agent: string, step: (r: Obj) => Promise<unknown>): Promise<unknown> {
    const expect = optText(raw, 'expect');
    const verify = optFlag(raw, 'verify') || expect !== undefined;
    const filter = readFilter(raw);
    const { verify: _v, expect: _e, interactive: _i, query: _q, role: _r, limit: _l, ...plain } = raw;
    if (!verify) {
      if (filtering(filter)) throw new Error('interactive, query, role and limit apply to the verify snapshot; add verify: true.');
      return step(plain);
    }
    const snapshotId = typeof raw.ref === 'string' ? REF_SNAPSHOT.exec(raw.ref)?.[1] : undefined;
    const windowId = snapshotId && this.snapshotWindows.get(snapshotId);
    if (!windowId) {
      throw refusal('VERIFY_WINDOW_UNKNOWN', 'Nothing was done: this ref is not from a snapshot taken in this session through this helper, so its window is unknown. Take a snapshot and use its refs.');
    }
    // Only use one-trip verification after this host advertised it. Choose
    // the legacy path before dispatch for oversized edits. Never retry a batch.
    const steps=[plain,{op:'snapshot',windowId}];
    const bundled=this.batchVerify.has(snapshotId!) && JSON.stringify(steps).length<=32768;
    let action: unknown;
    let snapshot: unknown;
    let failure: Failure | undefined;
    try {
      if(bundled){
        const reply=await step({op:'batch',steps});
        if(!isObj(reply)||!Array.isArray(reply.results)||reply.results.length!==2)
          throw Error('Missing verification result. Inspect the target before continuing.');
        [action,snapshot]=reply.results;
        if(!isObj(snapshot)||snapshot.windowId!==windowId||!isObj(action)||action.ok!==true)
          throw Error('Unexpected verification result. Inspect the target before continuing.');
      }else action = await step(plain);
      if (!isObj(action) || action.ok !== true) failure = failureOf(undefined, action);
    } catch (error) {
      if (error instanceof SessionChanged || error instanceof TeamBusy || error instanceof WorkspaceError) throw error;
      if(bundled && error instanceof Error && /^Step 2 failed after 1 completed\./.test(error.message)){
        throw new WorkspaceError({ok:false,delivered:true,verified:null,error:{message:error.message},
          next:'Input completed but verification failed. Read the current state. Do not repeat the action.'});
      }
      failure = failureOf(error);
    }
    if (failure?.delivered === false) {
      throw new WorkspaceError({
        ok: false, delivered: false, verified: null, error: failure.error,
        next: 'Not delivered: nothing changed and nothing was read. Fix the cause (for refs: take a fresh snapshot) before acting again.',
      });
    }
    if (failure && !failure.canRead) {
      throw new WorkspaceError({
        ok: false, delivered: 'unknown', verified: null, error: failure.error,
        next: 'Outcome unknown: it may have taken effect. Nothing more was read. Call remote_session; once connected, take a fresh snapshot to check. Do not repeat it blindly.',
      });
    }
    if(snapshot===undefined)try {
      // Give editable controls one paint cycle to publish changes. Never repeat an input.
      if (raw.op === 'setValue' && expect !== undefined && !failure) await new Promise(r => setTimeout(r, 65));
      snapshot = await step({ op: 'snapshot', windowId });
    } catch (error) {
      if (error instanceof SessionChanged) throw error;
      snapshot = { ok: false, error: { code: 'REQUEST_FAILED', message: error instanceof Error ? error.message : String(error) } };
    }
    const snapOk = isObj(snapshot) && snapshot.ok === true && Array.isArray(snapshot.controls);
    const out: Obj = failure
      ? { ok: false, delivered: 'unknown', verified: null, error: failure.error }
      : { ok: true, action, delivered: true, verified: null };
    // verified only says whether the text is in the fresh snapshot; null when it could not be read.
    if (expect !== undefined && snapOk && !failure && isObj(snapshot)) {
      const controls = snapshot.controls as Control[];
      const partial = snapshot.complete === false || snapshot.omittedControls ||
        controls.some(c => [c.name,c.value,c.description].some(v => typeof v==='string' && v.endsWith('…')));
      out.verified = controls.some(c => matchesText(c, expect)) ? true : partial ? null : false;
    }
    // Compared with the read this ref came from: only what changed, when that read covered the whole window.
    out.snapshot = shape(this.onlyChanges(snapshot, snapshotId, agent), filter, WORKSPACE_LIMITS.responseChars - 20_000);
    if (failure) {
      out.next = 'Outcome unknown: it may have taken effect. Do not repeat it; check the fresh snapshot or ask the user.';
      throw new WorkspaceError(out);
    }
    out.next = !snapOk
      ? 'The host reported the action done, but the fresh snapshot failed, so nothing was checked. Call remote_session, then take a snapshot; earlier refs for this window may be stale.'
      : out.verified === true
        ? 'The expected text is in the fresh snapshot. That shows only that the text is there now, not that this action caused it. Use its refs from now on.'
        : out.verified === false
          ? 'The expected text is not in the fresh snapshot. Do not repeat the action blindly; look at the snapshot (the change may be elsewhere or later) or ask the user.'
          : 'The host reported the action done; that alone does not show the intended effect. Check the fresh snapshot before the next step.';
    return out;
  }
}
