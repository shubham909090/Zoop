import {parseFlow,type Flow} from './flow';
import {webRequest,type WebRequest} from './web';
import { extraRequest, type VisualRequest, type ShellRequest } from './extra';
import { navigation, type Navigation } from './navigation';
import { filesRequest, type FilesRequest } from './files';
// Wire protocol shared by the host, the helper, the local agent IPC and the tests.
// Pure TypeScript: no Electron or Node imports, so the renderer can use it too.

export type Grant = 'view' | 'interact' | 'terminal' | 'files';
/**
 * The permission switches (files: copy files to and from this computer), plus `terminalSession` when the host also allowed a
 * long-lived terminal session. That key is present (and `true`) only together with
 * `terminal`; it is never sent or stored as `false`.
 */
export type Grants = Record<Exclude<Grant, 'files'>, boolean> & { files?: true; terminalSession?: true };

export const NO_GRANTS: Grants = { view: false, interact: false, terminal: false };

type SingleRequest = WebRequest | Navigation | ShellRequest | VisualRequest | FilesRequest
  | { op: 'status' }
  | { op: 'windows'; for?: string }
  | { op: 'snapshot'; windowId: string; query?:string; deep?:boolean; role?:string; interactive?:boolean; menu?:boolean; popover?:boolean; observe?:boolean; nested?:boolean }
  | { op: 'click'; ref: string; double?: true }
  | { op: 'setValue'; ref: string; text: string }
  | { op: 'terminal'; command: string };

const batchOps = ['window','press','click','control','rightClick','scroll','setValue','snapshot','windows'] as const;
type BatchStep = Extract<SingleRequest, {op: typeof batchOps[number]}>;
export type EngineRequest = Flow | SingleRequest | {op:'batch'; steps:BatchStep[]; waitFor?:string};

export type Op = EngineRequest['op'];

export type AgentResponse = { ok: true; result: unknown } | { ok: false; error: string };

/** Which host grant each engine operation needs. */
export const GRANT_FOR_OP: Record<Op, Grant> = {
  flow:'interact', web:'interact', batch: 'interact', visual: 'view', shell: 'terminal', status: 'view',
  windows: 'view',
  snapshot: 'view', look: 'view', point: 'interact',
  control: 'interact', click: 'interact',
  window: 'interact', launch: 'interact', tidy: 'interact', surface: 'interact', rightClick: 'interact', drag: 'interact', scroll: 'interact', press: 'interact',
  setValue: 'interact',
  terminal: 'terminal', files: 'files',
};

export const LIMITS = {
  id: 256,
  text: 100_000,
  command: 8_000,
  name: 60,
};

export class ProtocolError extends Error {}

function str(value: unknown, field: string, max: number, allowEmpty = false): string {
  if (typeof value !== 'string') throw new ProtocolError(`"${field}" must be a string`);
  if (!allowEmpty && value.length === 0) throw new ProtocolError(`"${field}" must not be empty`);
  if (value.length > max) throw new ProtocolError(`"${field}" is longer than ${max} characters`);
  return value;
}

/** Validates an untrusted request and returns a clean copy with only the known fields. */
export function parseEngineRequest(input: unknown): EngineRequest {
  if (!input || typeof input !== 'object' || Array.isArray(input)) {
    throw new ProtocolError('Request must be an object');
  }
  const r = input as Record<string, unknown>;
  switch (r.op) {
    case 'flow': try{return parseFlow(r.steps)}catch(e){throw new ProtocolError((e as Error).message)}
    case 'batch': {
      const steps = r.steps;
      if (!Array.isArray(steps) || !steps.length || steps.length > 12) throw new ProtocolError('Use 1–12 steps.');
      const clean = steps.map((step,i) => {
        // Check the allowlist before parsing to exclude recursion and privileged operations.
        if (!step || !batchOps.includes(step.op) || (step.op==='window' && step.action==='quit')) throw new ProtocolError('Unsupported batch action.');
        if ((step.op === 'snapshot' || step.op === 'windows') && i !== steps.length-1)
          throw new ProtocolError('Only the final step can read windows or take a snapshot.');
        return parseEngineRequest(step) as BatchStep;
      });
      if (JSON.stringify(clean).length > 32768) throw new ProtocolError('Batch is too large.');
      if (r.waitFor !== undefined) {
        const last = clean.at(-1);
        if (last?.op !== 'snapshot' || last.query || last.deep)
          throw new ProtocolError('waitFor needs an unfiltered final snapshot.');
        const waitFor = str(r.waitFor,'waitFor',200);
        if (!waitFor.trim()) throw new ProtocolError('Give expected text.');
        return {op:'batch',steps:clean,waitFor};
      }
      return {op:'batch',steps:clean};
    }
    case 'web':
      try{return webRequest(r)}catch(e){throw new ProtocolError((e as Error).message)}
    case 'files':
      try { return filesRequest(r); } catch (e) { throw new ProtocolError((e as Error).message); }
    case 'visual': case 'shell':
      try { return extraRequest(r); } catch (e) { throw new ProtocolError((e as Error).message); }
    case 'window': case 'launch': case 'tidy': case 'look': case 'point': case 'surface': case 'press': case 'control': case 'rightClick': case 'drag': case 'scroll':
      try { return navigation(r); } catch (err) { throw new ProtocolError((err as Error).message); }
    case 'status':
    case 'windows':
      return { op: r.op };
    case 'snapshot':
      return { op: 'snapshot', windowId: str(r.windowId, 'windowId', LIMITS.id),
        ...(r.query !== undefined ? {query:str(r.query,'query',200)}:{}),
        ...(r.role !== undefined ? {role:str(r.role,'role',200)}:{}),
        ...(r.interactive===true ? {interactive:true}:{}),
        ...(r.deep===true ? {deep:true}:{}),
        ...(r.menu===true ? {menu:true}:{}), ...(r.popover===true ? {popover:true}:{}),
        // A look that issues no refs and leaves the window's current refs valid.
        ...(r.observe===true ? {observe:true}:{}),
        // Says of each control how many of the next ones are inside it.
        ...(r.nested===true ? {nested:true}:{}) };
    case 'click':
      return { op: 'click', ref: str(r.ref, 'ref', LIMITS.id), ...(r.double===true ? {double:true}:{}) };
    case 'setValue':
      return { op: 'setValue', ref: str(r.ref, 'ref', LIMITS.id), text: str(r.text, 'text', LIMITS.text, true) };
    case 'terminal':
      return { op: 'terminal', command: str(r.command, 'command', LIMITS.command) };
    default:
      throw new ProtocolError(`Unknown op ${JSON.stringify(r.op)}`);
  }
}

export function parseGrants(input: unknown): Grants {
  const g = (input && typeof input === 'object' ? input : {}) as Record<string, unknown>;
  const grants: Grants = { view: g.view === true, interact: g.interact === true, terminal: g.terminal === true, ...(g.files === true ? { files: true as const } : {}) };
  // Interacting needs element refs, which only come from a snapshot.
  if (grants.interact) grants.view = true;
  // A terminal session is an extension of the terminal grant, never a grant of its own.
  if (grants.terminal && g.terminalSession === true) return { ...grants, terminalSession: true };
  return grants;
}

/** True when any permission that was on in `before` is off in `after`, including `terminalSession`. */
export function grantsReduced(before: Grants, after: Grants): boolean {
  if (before.terminalSession === true && after.terminalSession !== true) return true;
  if (before.files === true && after.files !== true) return true;
  return (Object.keys(NO_GRANTS) as Grant[]).some((name) => before[name] && !after[name]);
}

// Control (Cc), invisible format incl. bidi/zero-width (Cf), line and paragraph separators
// (Zl, Zp), and lone surrogates (Cs).
const UNSAFE_NAME_CHARS = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Cs}]/gu;

export function cleanName(input: unknown, fallback: string): string {
  if (typeof input !== 'string') return fallback;
  // One visible line only, so a peer cannot spoof or reorder the approval text.
  const cleaned = input
    .replace(/[\s\u0085]+/gu, ' ')
    .replace(UNSAFE_NAME_CHARS, '')
    .replace(/ {2,}/g, ' ')
    .trim();
  // Cut by code point so the limit never splits a surrogate pair.
  return Array.from(cleaned).slice(0, LIMITS.name).join('').trim() || fallback;
}

function commandSummary(kind:string,text:string):string{
  // This is an in-memory activity aid, never a safe place to type secrets.
  if(/password|passphrase|bearer\s|api[_-]?key|secret|token|--auth|authorization:|private key/i.test(text))return kind+': [potential secret hidden]';
  return kind+': '+(text.length>360?text.slice(0,359)+'…':text);
}

export function describeRequest(r: EngineRequest): string {
  switch (r.op) {
    case 'visual': return ({watch:'Live screen',photo:'Screenshot',clip:'Screen recording',gesture:'Screen gesture',point:r.text?'Visual click and type':'Visual click',part:'Video transfer',beginVideo:'Start recording',endVideo:'Stop recording',readVideo:'Recording transfer'})[r.action];
    case 'shell': return r.action==='line' ? commandSummary('Interactive',r.line??'') : 'Interactive terminal · ' + r.action;
    case 'files': return r.action === 'list' ? 'Files · list' : 'Files · ' + r.action + ' ' + (r.path ?? '').split(/[/\\]/).pop();
    case 'tidy': return r.action==='note' ? 'A window came up' : 'Close what the agent opened';
    case 'launch': return (r.windowId ? 'Go to ' : 'Open ') + r.app.split(/[?#]/)[0];
    case 'flow': return 'Flow · '+r.steps.map(s=>s.op).join(' → ');
    case 'batch': return 'Sequence · ' + r.steps.map(step => step.op).join(' → ');
    case 'window': return r.action==='quit'?'Request quit · '+r.expectedApp:'Window · ' + r.action + ' ' + r.windowId;
    case 'web': return 'Test browser '+r.slot+' · '+r.action;
    case 'surface': return 'Open ' + r.surface;
    case 'press': return 'Sent a key to window ' + r.windowId;
    case 'control': return 'Native control · '+r.action;
    case 'rightClick': return 'Opened context menu for ' + r.ref;
    case 'drag': return 'Dragged ' + r.ref;
    case 'look': return 'Read the words in the picture of window ' + r.windowId;
    case 'point': return (r.to ? 'Dragged' : 'Clicked') + ' words in window ' + r.windowId;
    case 'scroll': return 'to' in r ? 'Scrolled a list to a row' : 'Scrolled ' + r.direction + ' on ' + r.ref;
    case 'status':
      return 'Checked desktop status';
    case 'windows':
      return 'Listed open windows';
    case 'snapshot':
      return `Read window ${r.windowId}`;
    case 'click':
      return `Clicked element ${r.ref}`;
    case 'setValue':
      return `Set text of element ${r.ref} (${r.text.length} characters)`;
    case 'terminal':
      return commandSummary('Terminal',r.command);
  }
}

// ---- Peer messages (sent over the encrypted WebRTC data channel) ----

export const PROTOCOL_VERSION = 1;

// Informational only. Never persisted as a grant or used to authorize capture.
export type ScreenState = 'off' | 'sharing' | 'recording-allowed' | 'recording';
export function parseScreenState(raw: unknown): ScreenState | undefined {
  return raw === 'off' || raw === 'sharing' || raw === 'recording-allowed' || raw === 'recording' ? raw : undefined;
}

export type PeerMessage =
  | import('../renderer/fileExchange').Parcel
  | import('./watch').WatchMessage
  | import('./live').LookMessage
  | { t: 'screen'; state: ScreenState }
  | { t: 'hello'; files?:2; look?:1; liveView?:1; liveAudio?:1; v: number; name: string; proof: string; remember?: boolean; link?: unknown }
  | { t: 'welcome'; handoff?:1; admin?:1; files?:2; look?:1; liveView?:1; liveAudio?:1; screen?: ScreenState; name: string; grants: Grants; proof: string; pairSecret?: string; link?: unknown }
  | { t: 'deny'; reason: string }
  // `sync` marks the host's answer to a helper's `sync`: the current grants after a recovery.
  | { t: 'grants'; grants: Grants; sync?: true }
  | { t: 'handoff'; turn?:string;repair?:string;command?:string;reason?:string;ticket?:string }
  | {t:'repair';turn:string;ticket:string;repair:string;result:string;exitCode?:number;output?:string}
  | { t: 'control'; local: boolean; turn: string; screen?: ScreenState }
  | { t: 'req'; id: number; request: EngineRequest; turn?: string }
  | { t:'photoSlice'; id:number; offset:number; data:string }
  | { t: 'res'; id: number; response: AgentResponse }
  | { t: 'bye'; reason: string }
  // Recovery after a brief interruption of the same channel. The host asks with `resync`
  // once its side is live again; the helper sends `sync` when its side is live again or
  // when asked. Work resumes only after the host answers `sync` with `grants` + `sync`.
  | { t: 'resync' }
  | { t: 'sync' }
  // Link-level liveness, handled inside Link and never passed to the session code.
  | { t: 'ping' }
  | { t: 'pong' };

/**
 * The transcript binds the shared invite secret to this exact pair of DTLS
 * certificates, so a signaling server that relays a man-in-the-middle cannot
 * reuse a proof from one leg on the other.
 */
export function transcriptFor(hostFingerprint: string, helperFingerprint: string): string {
  return `WindowHarbor/v${PROTOCOL_VERSION}|host=${hostFingerprint}|helper=${helperFingerprint}`;
}

const FINGERPRINT_LINE = /^a=fingerprint:/i;
const SHA256_FINGERPRINT = /^a=fingerprint:sha-256 ((?:[0-9A-Fa-f]{2}:){31}[0-9A-Fa-f]{2})$/;

/**
 * Pulls the sha-256 DTLS fingerprint out of an SDP blob, normalised to upper case.
 * Exactly one fingerprint line is accepted: with several (or another hash), the
 * certificate DTLS actually checks might not be the one the transcript binds.
 */
export function sdpFingerprint(sdp: string | undefined | null): string {
  const lines = (sdp ?? '').split(/\r?\n/).map((line) => line.trim()).filter((line) => FINGERPRINT_LINE.test(line));
  if (lines.length !== 1) {
    throw new ProtocolError(lines.length ? 'Connection has more than one DTLS fingerprint' : 'Connection has no sha-256 DTLS fingerprint');
  }
  const match = SHA256_FINGERPRINT.exec(lines[0]);
  if (!match) throw new ProtocolError('Connection has no well-formed sha-256 DTLS fingerprint');
  return match[1].toUpperCase();
}

/**
 * After the channel shows life again, how long either side waits for the resync handshake
 * before treating the path as dead. Bounded so a peer that never answers (e.g. an older
 * version) cannot keep a session paused forever.
 */
export const RESYNC_WAIT_MS = 15_000;

/** How long the host waits for a helper's hello on a fresh connection before dropping it. */
export const HELLO_TIMEOUT_MS = 15_000;

export type HelloCheck = { ok: true; name: unknown; proof: unknown } | { ok: false; reason: string };

/** Checks a helper's hello before any proof work. A different protocol version is refused with a readable reason. */
export function checkHello(message: Record<string, unknown>): HelloCheck {
  if (message.t !== 'hello') return { ok: false, reason: 'Expected a hello.' };
  if (message.v !== PROTOCOL_VERSION) {
    return { ok: false, reason: 'The two computers run incompatible Zoop versions. Update both, then try again.' };
  }
  return { ok: true, name: message.name, proof: message.proof };
}

// ---- Invites ----

export const INVITE_PREFIX = 'WH1';

export interface ParsedInvite {
  peerId: string;
  secretHex: string;
}

/** Invite format: WH1-<32 hex peer id>-<64 hex secret>. Whitespace is ignored so it survives chat apps. */
export function parseInvite(input: string): ParsedInvite {
  const compact = input.replace(/\s+/g, '').toLowerCase();
  const match = /^wh1-([0-9a-f]{32})-([0-9a-f]{64})$/.exec(compact);
  if (!match) throw new ProtocolError('That does not look like a Zoop invite code.');
  return { peerId: `td${match[1]}`, secretHex: match[2] };
}

export function formatInvite(peerIdHex: string, secretHex: string): string {
  return `${INVITE_PREFIX}-${peerIdHex}-${secretHex}`;
}

/**
 * Compact first-time invite: `WH2-` and 22 characters, the canonical unpadded base64url
 * form of 128 random bits. The body is case-sensitive; the peer id and secret are derived
 * from it in the main process (src/main/shortInvite.ts).
 */
export const SHORT_INVITE_PREFIX = 'WH2';
export const SHORT_INVITE_BODY_LENGTH = 22;
// 22 characters carry 132 bits; for 128 bits the last character's low 4 bits must be zero,
// which leaves A, Q, g or w. Any other last character is a non-canonical encoding.
const SHORT_INVITE = /^[Ww][Hh]2-([A-Za-z0-9_-]{21}[AQgw])$/;

/** The 22-character body of a canonical WH2 invite, or undefined. Whitespace is ignored; case is kept. */
export function shortInviteBody(input: string): string | undefined {
  if (typeof input !== 'string') return undefined;
  const match = SHORT_INVITE.exec(input.replace(/\s+/g, ''));
  return match ? match[1] : undefined;
}

/** True for a well-formed WH1 or canonical WH2 invite. Shape only: nothing is derived or checked against a host. */
export function isInviteCode(input: string): boolean {
  if (typeof input !== 'string') return false;
  if (shortInviteBody(input) !== undefined) return true;
  try {
    parseInvite(input);
    return true;
  } catch {
    return false;
  }
}

// ---- Framing: large messages are split so they fit the data channel's message limit ----
//
// The data channel is reliable and ordered, and a sender writes every frame of a
// message synchronously, so at most one multi-part message is ever in flight.
// FRAME_CHUNK is a UTF-8 byte budget for a frame's payload: with the header
// (under 40 bytes) every frame stays below the 64 KiB SCTP message limit.

export const FRAME_CHUNK = 60_000;
export const MAX_MESSAGE = 32 * 1024 * 1024;
/** UTF-16 units per chunk are at least a third of the byte budget (3-byte characters), less one split character. */
const MAX_PARTS = Math.ceil(MAX_MESSAGE / (FRAME_CHUNK / 3 - 1));

/** Splits text into chunks of at most `budget` UTF-8 bytes without breaking a surrogate pair. */
function utf8Chunks(text: string, budget: number): string[] {
  const chunks: string[] = [];
  let start = 0;
  let bytes = 0;
  for (let i = 0; i < text.length; ) {
    const c = text.charCodeAt(i);
    let units = 1;
    let size: number;
    if (c < 0x80) size = 1;
    else if (c < 0x800) size = 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) {
        size = 4;
        units = 2;
      } else size = 3;
    } else size = 3;
    if (bytes + size > budget) {
      chunks.push(text.slice(start, i));
      start = i;
      bytes = 0;
    }
    bytes += size;
    i += units;
  }
  chunks.push(text.slice(start));
  return chunks;
}

export function frameMessage(message: PeerMessage, messageId: number): string[] {
  const chunks = utf8Chunks(JSON.stringify(message), FRAME_CHUNK);
  if (chunks.length === 1) return [`m${chunks[0]}`];
  return chunks.map((chunk, i) => `p${messageId}:${i}:${chunks.length}:${chunk}`);
}

export class FrameReader {
  private partial: { id: number; count: number; parts: string[]; size: number } | undefined;

  /** Returns a complete message, or undefined while a multi-part message is still arriving. */
  push(frame: string): unknown {
    // A valid payload has at most FRAME_CHUNK UTF-8 bytes, so at most that many UTF-16 units.
    if (frame.length > FRAME_CHUNK + 64) throw new ProtocolError('Frame too large');
    if (frame.startsWith('m')) {
      if (this.partial) throw new ProtocolError('Message interleaved with a multi-part message');
      return JSON.parse(frame.slice(1));
    }
    const match = /^p(\d{1,15}):(\d{1,7}):(\d{1,7}):/.exec(frame);
    if (!match) throw new ProtocolError('Malformed frame');
    const [header, idText, indexText, countText] = match;
    const id = Number(idText);
    const index = Number(indexText);
    const count = Number(countText);
    const data = frame.slice(header.length);
    if (count < 2 || count > MAX_PARTS || index >= count || data.length === 0 || data.length > FRAME_CHUNK) {
      throw new ProtocolError('Bad frame header');
    }
    const entry = this.partial ?? { id, count, parts: [], size: 0 };
    if (entry.id !== id || entry.count !== count || index !== entry.parts.length) {
      throw new ProtocolError('Frames arrived out of order');
    }
    entry.size += data.length;
    if (entry.size > MAX_MESSAGE) throw new ProtocolError('Message too large');
    entry.parts.push(data);
    if (entry.parts.length < count) {
      this.partial = entry;
      return undefined;
    }
    this.partial = undefined;
    return JSON.parse(entry.parts.join(''));
  }
}
