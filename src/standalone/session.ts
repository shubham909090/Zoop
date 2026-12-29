import {COMMAND,validReason,validRequest,receipt,result as repairResult} from '../shared/repairs';
import {randomUUID as repairTicket} from 'node:crypto';
import { AgentWorkspace } from '../agent/workspace';
import { worker } from '../agent/team';
import type { LocalRequest } from '../agent/tools';
import type { InviteKey } from '../main/auth';
import type { History } from '../main/history';
import { Recording } from '../main/recording';
import { receiveCapture } from '../main/receive';
import { Recovery } from '../renderer/recovery';
import type { Link } from '../renderer/link';
import {
  cleanName,
  NO_GRANTS,
  parseGrants,
  grantsReduced,
  parseScreenState,
  parseEngineRequest,
  PROTOCOL_VERSION,
  type ScreenState,
  type EngineRequest,
  type AgentResponse,
  type Grants,
} from '../shared/protocol';
import { validPCM } from '../shared/listen';
import { watchJPEG } from '../shared/watch';

type Notice = (text: string) => void;
type Pending = { finish: (reply: AgentResponse) => void; watch: boolean };
const changed = 'The session changed. Check the result before continuing. Never replay an action.';

// One foreground join process owns the connection and coordinates all its clients.
// The desktop host remains the authority for every operation, including capture.
export class PeerSession {
  private workspace = new AgentWorkspace();
  private recording = new Recording(() => {});
  private pending = new Map<number, Pending>();
  private waiters = new Set<() => void>();
  private epoch = 0;
  private sequence = 0;
  private watchWidth = 960;
  private turn?: string;
  private owner = false;
  private grants: Grants = { ...NO_GRANTS };
  private screen?: ScreenState;
  private name = '';
  private repairStatus?:{ticket:string;repair:string;command?:string;result:string;exitCode?:number;output?:string};
  private canAdmin=false;
  /** A late handoff acknowledgement can still reach the owner's panel, which stays open for 2 minutes. */
  private repairLateUntil=0;
  private canHandoff = false;
  private liveView = false;
  private liveAudio = false;
  private transcript = '';
  private recovery: Recovery;
  private active = false;
  private closed = false;
  private connected = false;
  private ended!: () => void;
  readonly done = new Promise<void>((resolve) => {
    this.ended = resolve;
  });
  constructor(
    private link: Link,
    key: InviteKey,
    private history: History,
    private notice: Notice,
  ) {
    this.recovery = new Recovery({
      role: 'helper',
      send: (m) => link.send(m),
      pause: () => {
        this.screen = 'off';
        this.reset();
      },
      resume: async (grants) => {
        if (grants) this.grants = grants;
        return grants;
      },
      giveUp: () => link.close(),
      render: (state) =>
        notice(state === 'live' ? 'Reconnected. Read fresh state.' : 'Reconnecting. Work paused.'),
    });
    const cancel = link.deadline(45000);
    link.onClose(() => this.stop());
    link.onState((s) => {
      if (this.active) this.recovery.linkState(s);
      else if (s !== 'live') link.close();
    });
    link.conn.on('open', () => {
      if (this.transcript || this.closed) return;
      cancel();
      try {
        this.transcript = link.transcript('helper');
        notice(
          'Compare this code with the owner before they allow access: ' + key.verificationCode(this.transcript),
        );
        link.send({
          t: 'hello',
          name: 'Zoop CLI',
          v: PROTOCOL_VERSION,
          proof: key.proof('helper', this.transcript),
          liveView: 1, liveAudio: 1,
          remember: false,
        });
      } catch {
        link.close();
      }
    });
    link.onMessage((m) => {
      if (!this.active) {
        if (m.t === 'deny') {
          notice('The owner declined.');
          link.close();
          return;
        }
        if (m.t === 'screen') {
          this.screen = parseScreenState(m.state);
          return;
        }
        if (m.t !== 'welcome') return;
        if (!this.transcript || !key.verify('host', this.transcript, m.proof)) {
          notice('Host verification failed.');
          link.close();
          return;
        }
        this.name = cleanName(m.name, 'Remote computer');
        this.grants = parseGrants(m.grants);
        this.screen ??= parseScreenState(m.screen);
        this.canHandoff=m.handoff===1;
        this.canAdmin=m.admin===1;
        this.liveView = m.liveView === 1;
        this.liveAudio = this.liveView && m.liveAudio === 1;
        this.history.begin(this.name);
        this.active = this.connected = true;
        notice('Connected. In another terminal run zoop peer session. Ctrl+C ends access.');
        return;
      }
      if (this.recovery.message(m)) return;
      switch (m.t) {
        case 'bye':
          link.close();
          break;
        case 'repair':{
          const pending=this.repairStatus;
          if(this.owner&&(pending?.result==='requested'||pending?.result==='unconfirmed'&&Date.now()<this.repairLateUntil)&&m.turn===this.turn&&pending.ticket===m.ticket&&pending.repair===m.repair&&repairResult(m.result)){
            this.repairLateUntil=0;
            Object.assign(pending,receipt(pending.repair,m.result,m.exitCode,m.output));
            this.history.repair(pending.repair,pending.result,pending.output,pending.command,pending.exitCode);
          }
          break;
        }
        case 'control': {
          if (typeof m.local !== 'boolean' || typeof m.turn !== 'string' || m.turn.length !== 36)
            return link.close();
          this.turn = m.turn;
          this.owner = m.local;
          if(!this.owner&&this.repairStatus?.result==='requested')this.repairStatus.result='unconfirmed';
          if(!this.owner)this.repairLateUntil=0;
          const screen = parseScreenState(m.screen);
          this.screen = this.owner ? 'off' : screen;
          const keep = screen === 'recording' && this.grants.view && this.recovery.state === 'live';
          this.reset(keep);
          if (keep) this.recording.handoff(this.owner);
          notice(this.owner ? 'Owner in control. Work paused.' : 'Control returned. Read fresh state.');
          break;
        }
        case 'screen': {
          const state = parseScreenState(m.state);
          if (!state || this.recovery.state !== 'live') break;
          if (!this.owner) this.screen = state;
          if (state === 'off') this.cancelWatch();
          if (this.owner && state !== 'recording') this.recording.interrupt();
          break;
        }
        case 'grants': {
          const next = parseGrants(m.grants);
          if (JSON.stringify(next) !== JSON.stringify(this.grants)) {
            const reduced = grantsReduced(this.grants, next);
            this.grants = next;
            if (!next.view) this.screen = 'off';
            if (reduced) this.reset(this.owner && next.view);
            else {
              this.epoch++;
              this.workspace.reset(true);
            }
          }
          break;
        }
        case 'res':
        case 'watched': {
          if (typeof m.id !== 'number') break;
          const p = this.pending.get(m.id);
          if (!p || p.watch !== (m.t === 'watched')) break;
          if (p.watch) {
            const retry = m.error === 'busy' || (m.error === 'unavailable' && this.watchWidth > 640);
            if (retry) this.watchWidth = 640;
            p.finish({
              ok: true,
              result: watchJPEG(m.jpeg) ? { jpeg: m.jpeg, ...(this.liveAudio && m.sound===true ? {sound:true,...(validPCM(m.pcm)?{pcm:m.pcm}:{})}:{}) } : { error: retry ? 'busy' : 'off' },
            });
          } else {
            const r = m.response as AgentResponse;
            p.finish(
              r?.ok === true
                ? r
                : {
                    ok: false,
                    error: r?.ok === false && typeof r.error === 'string' ? r.error : 'Invalid host reply.',
                  },
            );
          }
          break;
        }
      }
    });
  }
  get approved() {
    return this.connected;
  }
  private cancelWatch() {
    for (const p of this.pending.values()) if (p.watch) p.finish({ ok: false, error: 'Sharing stopped.' });
  }
  private reset(keep = false) {
    this.epoch++;
    this.workspace.reset();
    for (const p of this.pending.values()) p.finish({ ok: false, error: changed });
    for (const wake of this.waiters) wake();
    if (!keep) this.recording.interrupt();
  }
  stop() {
    if (this.closed) return;
    this.closed = true;
    if (this.active && !this.link.isClosed) this.link.send({ t: 'bye', reason: 'Helper left' });
    this.active = false;
    this.reset();
    this.recovery.end();
    this.link.close(true);
    this.ended();
    this.history.end();
  }
  private check() {
    if (!this.active || this.owner || this.recovery.state !== 'live')
      throw Error('No access. Check session and wait for handback.');
  }
  private request(step?: EngineRequest,listen=false) {
    this.check();
    if (this.pending.size >= 32) throw Error('Queue full. Nothing sent.');
    const id = ++this.sequence;
    const video = step?.op === 'visual' && step.action.endsWith('Video');
    return new Promise<unknown>((resolve, reject) => {
      const timer = setTimeout(
        () => finish({ ok: false, error: 'Response timed out. Check the result before continuing.' }),
        !step ? 4500 : video ? 12000 : 900000,
      );
      const finish = (r: AgentResponse) => {
        clearTimeout(timer);
        this.pending.delete(id);
        if (r.ok) resolve(r.result);
        else reject(Error(r.error));
      };
      this.pending.set(id, { watch: !step, finish });
      try {
        if (step) this.link.prioritizeCommand();
        this.link.send(
          step ? { t: 'req', id, request: step, turn: this.turn } : { t: 'watch', id, width: this.watchWidth,...(this.liveAudio && listen ? {listen:true as const}:{}) },
        );
      } catch {
        finish({ ok: false, error: changed });
      }
    });
  }
  async handle(req: LocalRequest | { kind: 'watch'; listen?:boolean }) {
    if (req.kind === 'session') {
      const yielding=req.handoff===true;
      if((req.repair!==undefined||req.command!==undefined)&&(!yielding||!validRequest(req.repair,req.command)||!validReason(req.reason)||this.owner||this.waiters.size||!this.grants.terminal))throw Error('Choose one listed repair, or command with the exact command, plus a short reason and Run commands permission.')
      if(req.repair===COMMAND&&!this.canAdmin)throw Error('The other computer needs Zoop 0.6.5 or Zoop Lab 0.7.0-dev.3 for admin commands. Nothing was sent.');
      if(req.repair!==undefined&&(this.repairStatus?.result==='requested'||Date.now()<this.repairLateUntil))
        throw Error('An earlier admin request is still with the owner. Check session repair. Nothing new was sent.');;
      if(yielding && (!this.active || this.recovery.state!=='live' || req.waitMs!==undefined))
        throw Error('Handoff needs an active remote session.');
      if(yielding && !this.owner && !this.canHandoff)throw Error('Ask the owner to use Take control before private work.');
      const ms = yielding ? 4000 : req.waitMs ?? 0;
      if (!Number.isInteger(ms) || ms < 0 || ms > 60000) throw Error('Invalid wait.');
      if (ms && this.active && this.owner!==yielding && this.recovery.state === 'live') {
        if (this.waiters.size >= 16) throw Error('Too many waiting agents.');
        await new Promise<void>((resolve) => {
          const wake = () => {
            clearTimeout(timer);
            this.waiters.delete(wake);
            resolve();
          };
          const timer = setTimeout(wake, ms);
          this.waiters.add(wake);
          if(yielding){
            if(req.repair)this.repairStatus={ticket:repairTicket(),repair:req.repair,...(req.command!==undefined?{command:req.command}:{}),result:'requested'};
            this.link.send({t:'handoff',turn:this.turn,...(req.repair?{ticket:this.repairStatus!.ticket,repair:req.repair,...(req.command!==undefined?{command:req.command}:{}),reason:req.reason}:{})});
          }
        });
        if(yielding && (!this.active || !this.owner || this.recovery.state!=='live')){
          if(req.repair!==undefined&&this.repairStatus?.result==='requested'&&!this.owner){
            this.repairStatus.result='unconfirmed';
            this.repairLateUntil=Date.now()+125000;
            throw Error('Handoff not confirmed yet. The owner may still see the request for 2 minutes, so check session repair before asking again.');
          }
          throw Error('Handoff unconfirmed. Ask the owner to use Take control before private work.');
        }
      }
      if (!this.active)
        return { connected: false, stage: this.closed ? 'lost' : this.transcript ? 'approval' : 'contacting' };
      if (this.recovery.state !== 'live') return { connected: false, stage: 'reconnecting' };
      return {
        connected: true,
        helping: this.name,...(this.repairStatus?{repair:this.repairStatus}:{}),
        stage: this.owner ? 'owner-control' : 'ready',
        grants: this.owner ? NO_GRANTS : this.grants,
        screen: this.screen,
        liveView: this.liveView,
      };
    }
    this.check();
    if (req.kind === 'watch') {
      if (!this.liveView) throw Error('Update the host for Watch live.');
      if (!this.grants.view || !this.screen || this.screen === 'off')
        throw Error('The owner must enable Share screens.');
      if (this.link.deferWatch || [...this.pending.values()].some((p) => p.watch)) return { error: 'busy' };
      return this.request(undefined,req.listen===true);
    }
    if (req.kind !== 'engine') throw Error('Use zoop archive to review past sessions.');
    if (req.request.op === 'files' && (req.request.action === 'fetch' || req.request.action === 'send'))
      throw Error('Copying files needs the Zoop app on your own computer. Without it you can list folders, and read or write small text files with the terminal.');
    const agent = worker(req.request.agent);
    const epoch = this.epoch;
    const session = this.history.current;
    const send = async (step: EngineRequest) => {
      const parsed = parseEngineRequest(step);
      const video =
        parsed.op === 'visual' &&
        ['readVideo', 'endVideo'].includes(parsed.action) &&
        this.recording.status().recording;
      if (this.epoch !== epoch && !video) throw Error(changed);
      const start = performance.now();
      let result: unknown,
        ok = false;
      try {
        result = await this.request(parsed);
        if (this.epoch !== epoch && !video) throw Error(changed);
        ok = true;
        return result;
      } finally {
        try {
          this.history.record(session, parsed, ok, result, Math.round(performance.now() - start), agent);
        } catch {
          this.notice('Could not save this activity.');
        }
      }
    };
    const capture = async (raw: Record<string, unknown>) => {
      const step = parseEngineRequest({ ...raw, format: 'mp4' });
      if (step.op !== 'visual' || !['photo', 'point', 'gesture', 'clip'].includes(step.action))
        throw Error('Invalid capture.');
      return receiveCapture(
        step,
        await send(step),
        () => this.history.mediaDir(session),
        send,
        raw.savePhoto === true,
      );
    };
    if (req.request.op === 'visual') {
      switch (req.request.action) {
        case 'record-start':
          return this.recording.start(this.history, false, send);
        case 'record-stop':
          return this.recording.stop();
        case 'record-status':
          return this.recording.status();
      }
      return this.workspace.visual(req.request, capture);
    }
    return this.workspace.run(req, send, (id) => {
      if (!this.screen || this.screen === 'off') throw Error('Screen sharing is off.');
      return capture({ op: 'visual', action: 'photo', windowId: id, savePhoto: req.request.savePhoto === true });
    });
  }
}
