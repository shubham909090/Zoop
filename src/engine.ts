import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { privateControl, ownerHint } from './shared/privateInput';
import { isTabNavigation, navigation, type Navigation } from './shared/navigation';
// Host-side engine for attended remote support.
//
// Two capabilities, both local and bounded:
//   - accessibility-first UI control through the bundled agent-desktop executable
//     (window IDs and refs from this engine's own current snapshots only), and
//   - one-shot shell commands, each approved locally (exact text) before it runs.
//
// A confirmed unsent pointer action, targeted focus or a system panel may take the foreground.
// This file itself opens no network connection and never asks
// the OS for permissions and never elevates. An approved shell command runs with
// the signed-in user's rights and can do anything that user can, network included.
// Grant checks and session prompts live outside this file.
//
// Process cleanup, honestly stated:
//   - macOS/Linux: every child gets its own process group. When the direct child
//     exits, times out or the engine closes, whatever is still in that group is
//     killed. A descendant that calls setsid()/setpgid() (daemons, `nohup setsid`)
//     leaves the group and cannot be found; the engine then stops reading its
//     pipes 250 ms after the shell exits, so no call waits on it.
//   - Windows: approved commands run inside a Job Object with KILL_ON_JOB_CLOSE,
//     created by the PowerShell bootstrap through Add-Type/P-Invoke (standard
//     .NET and kernel32 APIs, no service, no driver). When PowerShell exits or is
//     killed, Windows ends every process still in the job. Work handed to a
//     process outside the job (a document opened in an already-running app, a
//     scheduled task, a service, WMI/COM activation) is not contained. If the job
//     cannot be created (for example Constrained Language Mode), the command still
//     runs, the result says so, and cleanup falls back to `taskkill /T` while the
//     shell is alive. agent-desktop itself is stopped with `taskkill /T`.
//   Every wait is bounded: a call settles at most a few seconds after its deadline
//   or after close(), whatever its descendants do.

import { spawn, spawnSync, type ChildProcess } from "node:child_process";
import { accessSync, constants as fsConstants, mkdtempSync, realpathSync, rmSync, statSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { isAbsolute, join } from "node:path";

export type EngineRequest = Navigation
  | { op: "status" }
  | { op: "windows" }
  | { op: "snapshot"; windowId: string; query?:string; deep?:boolean; role?:string; interactive?:boolean }
  | { op: "click"; ref: string }
  | { op: "setValue"; ref: string; text: string }
  | { op: "terminal"; command: string };

export interface EngineOptions {
  /** Absolute path to the bundled agent-desktop executable. */
  binary: string;
  allowForeground?:(windowId:string)=>boolean;
  project?:()=>string|undefined;
  quitHelper?:string;
  launchInstalled?: (name: string) => Promise<string>;
  /** Local approval of the exact command text. Anything but `true` denies. */
  confirmCommand: (command: string) => Promise<boolean>;
  /**
   * Extra process IDs whose windows must never be listed, observed or acted on
   * (for example an Electron helper that owns host UI). The engine always adds
   * its own process ID and its parent's.
   */
  protectedPids?: readonly number[];
  /** Shell command deadline. Default 60 s, clamped to 1 s .. 10 min. */
  terminalTimeoutMs?: number;
}

export interface Engine {
  run(request: unknown, navigationKeys?: readonly string[]): Promise<unknown>;
  windowForRef(ref: string): string | undefined;
  close(): void;
}

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Result = { ok: true; [key: string]: Json } | { ok: false; error: { code: string; message: string; [key: string]: Json } };

export const LIMITS = Object.freeze({
  commandChars: 8192,
  textBytes: 128 * 1024, // agent-desktop's own --stdin cap
  terminalStreamBytes: 64 * 1024,
  desktopOutputBytes: 8 * 1024 * 1024,
  windows: 100,
  controls: 600,
  stringChars: 300,
  trackedWindows: 16,
  parallelWindows: 3,
  queuedDesktop: 48,
  snapshotDepth: 30,
});

const DESKTOP_DEADLINE_MS = { status: 15_000, windows: 15_000, snapshot: 25_000, action: 20_000 } as const;
// IDs agent-desktop prints: snapshot ids are [A-Za-z0-9_-]{3,64}; refs are @<snapshot>:e<N>.
const REF_RE = /^@([A-Za-z0-9_-]{3,64}):e(\d{1,7})$/;
const WINDOW_ID_RE = /^[A-Za-z0-9][A-Za-z0-9_.:-]{0,127}$/;

class Refusal extends Error {
  readonly code: string;
  constructor(code: string, message: string) {
    super(message);
    this.code = code;
  }
}

function refuse(code: string, message: string): never {
  throw new Refusal(code, message);
}

// ---------- request validation (exact shapes, no extra fields) ----------

function parseRequest(raw: unknown): EngineRequest {
  if (raw === null || typeof raw !== "object" || Array.isArray(raw)) refuse("INVALID_REQUEST", "Request must be a plain object.");
  const proto = Object.getPrototypeOf(raw);
  if (proto !== Object.prototype && proto !== null) refuse("INVALID_REQUEST", "Request must be a plain object.");
  const r = raw as Record<string, unknown>;
  const keys = Object.keys(r).sort().join(",");
  const str = (k: string) => {
    const v = r[k];
    if (typeof v !== "string") refuse("INVALID_REQUEST", `Field "${k}" must be a string.`);
    if (v.includes("\0")) refuse("INVALID_REQUEST", `Field "${k}" must not contain NUL.`);
    return v;
  };
  const shape = (expected: string) => {
    if (keys !== expected) refuse("INVALID_REQUEST", `Op "${String(r.op)}" takes exactly: ${expected}.`);
  };
  switch (r.op) {
    case "window": case "launch": case "surface": case "press": case "control": case "rightClick": case "scroll": {
      let action: Navigation;
      try { action = navigation(r); } catch (err) { refuse("INVALID_REQUEST", (err as Error).message); }
      shape(Object.keys(action).sort().join(","));
      return action;
    }
    case "status":
    case "windows":
      shape("op");
      return { op: r.op };
    case "snapshot":
      shape((r.deep===true?"deep,":"")+(r.interactive===true?"interactive,":"")+"op,"+(r.query!==undefined?"query,":"")+(r.role!==undefined?"role,":"")+"windowId");
      if (r.role!==undefined && (!str("role") || str("role").length>200)) refuse("INVALID_REQUEST","Invalid role.");
      if (r.query!==undefined && (!str("query") || str("query").length>200)) refuse("INVALID_REQUEST","Invalid search.");
      return {op:"snapshot",windowId:str("windowId"),...(r.interactive===true?{interactive:true}:{}),...(r.role!==undefined?{role:str("role")}:{}),...(r.query!==undefined?{query:str("query")}:{}),...(r.deep===true?{deep:true}:{})};
    case "click":
      shape("op,ref");
      return { op: "click", ref: str("ref") };
    case "setValue":
      shape("op,ref,text");
      return { op: "setValue", ref: str("ref"), text: str("text") };
    case "terminal":
      shape("command,op");
      return { op: "terminal", command: str("command") };
    default:
      refuse("INVALID_REQUEST", "Unknown op. Use status, windows, snapshot, click, setValue or terminal.");
  }
}

// ---------- bounded process runner ----------

const isWindows = process.platform === "win32";
/** After the direct child exits, how long its pipes may stay open (held by an escaped descendant). */
const PIPE_GRACE_MS = 250;
/** After a kill (deadline or close), how long before the call settles regardless. */
const KILL_GRACE_MS = 2000;

interface RunOutcome {
  exitCode: number | null;
  signal: string | null;
  timedOut: boolean;
  killed: boolean;
  /** POSIX: processes were still in the command's process group after it exited, and were killed. */
  leftovers: boolean;
  /** The direct child exited but something outside its reach still held its output pipes. */
  pipesHeld: boolean;
  stdout: Buffer;
  stderr: Buffer;
  stdoutTruncated: boolean;
  stderrTruncated: boolean;
  durationMs: number;
  spawnError?: string;
}

interface Proc {
  child: ChildProcess;
  exited: boolean;
  /** Engine close: stop it now and settle soon whatever its descendants do. */
  abort(sync: boolean): void;
}

function systemRoot(): string {
  const root = process.env.SystemRoot ?? process.env.windir;
  return root && isAbsolute(root) ? root : "C:\\Windows";
}

/** Kill what is left in a POSIX process group. True if anything was there. */
function sweepGroup(pgid: number): boolean {
  try {
    process.kill(-pgid, 0);
  } catch {
    return false; // empty group (ESRCH)
  }
  try {
    process.kill(-pgid, "SIGKILL");
    return true;
  } catch {
    return false;
  }
}

function stopProcess(p: Proc, sync: boolean): void {
  const pid = p.child.pid;
  if (pid === undefined) return;
  if (!isWindows) {
    // While the leader is alive its pid is the group id. After it exits the
    // exit handler has already swept the group once; never signal that id again,
    // because a recycled pid could own it.
    if (p.exited) return;
    try {
      process.kill(-pid, "SIGKILL");
    } catch {
      try { p.child.kill("SIGKILL"); } catch { /* already gone */ }
    }
    return;
  }
  // Windows: parent links die with the parent, so `/T` only helps while the root
  // is alive. Terminal commands are additionally held by their job object.
  if (p.exited) return;
  const taskkill = join(systemRoot(), "System32", "taskkill.exe");
  const args = ["/pid", String(pid), "/T", "/F"];
  const terminateRoot = () => {
    if (!p.exited) try { p.child.kill("SIGKILL"); } catch { /* already gone */ }
  };
  if (sync) {
    try { spawnSync(taskkill, args, { stdio: "ignore", windowsHide: true, timeout: 3000 }); } catch { /* fall through */ }
    terminateRoot();
    return;
  }
  try {
    const tk = spawn(taskkill, args, { stdio: "ignore", windowsHide: true });
    const guard = setTimeout(() => { try { tk.kill(); } catch { /* ignore */ } terminateRoot(); }, 3000);
    guard.unref();
    const done = () => { clearTimeout(guard); terminateRoot(); };
    tk.once("error", done);
    tk.once("exit", done);
  } catch {
    terminateRoot();
  }
}

function runBounded(
  file: string,
  args: readonly string[],
  opts: { env: NodeJS.ProcessEnv; cwd: string; input?: string; timeoutMs: number; maxBytes: number; track: Set<Proc> },
): Promise<RunOutcome> {
  const started = Date.now();
  return new Promise((resolve) => {
    let child: ChildProcess;
    try {
      child = spawn(file, args as string[], {
        cwd: opts.cwd,
        env: opts.env,
        shell: false,
        windowsHide: true,
        detached: !isWindows, // own process group on POSIX
        stdio: [opts.input === undefined ? "ignore" : "pipe", "pipe", "pipe"],
      });
    } catch (err) {
      resolve({ exitCode: null, signal: null, timedOut: false, killed: false, leftovers: false, pipesHeld: false, stdout: Buffer.alloc(0), stderr: Buffer.alloc(0), stdoutTruncated: false, stderrTruncated: false, durationMs: 0, spawnError: String((err as Error).message) });
      return;
    }
    const out = { chunks: [] as Buffer[], bytes: 0, truncated: false };
    const errOut = { chunks: [] as Buffer[], bytes: 0, truncated: false };
    const collect = (sink: typeof out) => (chunk: Buffer) => {
      const room = opts.maxBytes - sink.bytes;
      if (room <= 0) { sink.truncated = true; return; }
      const part = chunk.length > room ? chunk.subarray(0, room) : chunk;
      if (part.length < chunk.length) sink.truncated = true;
      sink.chunks.push(part);
      sink.bytes += part.length;
    };
    child.stdout?.on("data", collect(out));
    child.stderr?.on("data", collect(errOut));

    let timedOut = false;
    let killed = false;
    let leftovers = false;
    let pipesHeld = false;
    let spawnError: string | undefined;
    let exitCode: number | null = null;
    let exitSignal: string | null = null;
    let settled = false;
    const timers: NodeJS.Timeout[] = [];
    const later = (ms: number, fn: () => void) => { timers.push(setTimeout(fn, ms)); };

    const proc: Proc = {
      child,
      exited: false,
      abort(sync: boolean) {
        killed = true;
        stopProcess(proc, sync);
        if (!sync) later(KILL_GRACE_MS, finish);
      },
    };
    opts.track.add(proc);

    function finish(): void {
      if (settled) return;
      settled = true;
      for (const t of timers) clearTimeout(t);
      opts.track.delete(proc);
      // Stop reading pipes an escaped descendant may still hold.
      child.stdout?.destroy();
      child.stderr?.destroy();
      child.stdin?.destroy();
      resolve({
        exitCode,
        signal: exitSignal,
        timedOut,
        killed,
        leftovers,
        pipesHeld,
        stdout: Buffer.concat(out.chunks),
        stderr: Buffer.concat(errOut.chunks),
        stdoutTruncated: out.truncated,
        stderrTruncated: errOut.truncated,
        durationMs: Date.now() - started,
        spawnError,
      });
    }

    later(opts.timeoutMs, () => {
      timedOut = true;
      stopProcess(proc, false);
      later(KILL_GRACE_MS, finish);
    });
    child.on("error", (err) => {
      spawnError = err.message;
      if (child.pid === undefined) finish(); // never started
    });
    child.on("exit", (code, signal) => {
      proc.exited = true;
      exitCode = code;
      exitSignal = signal;
      // Same-group jobs the command left behind (`sleep 9 &`) die with it.
      if (!isWindows && child.pid !== undefined) leftovers = sweepGroup(child.pid);
      // Normally the pipes close at once; a setsid() escapee could hold them forever.
      later(PIPE_GRACE_MS, () => { if (!settled) pipesHeld = true; finish(); });
    });
    child.on("close", (code, signal) => {
      if (exitCode === null && code !== null) exitCode = code;
      if (exitSignal === null && signal !== null) exitSignal = signal;
      finish();
    });
    if (opts.input !== undefined && child.stdin) {
      child.stdin.on("error", () => { /* child may exit before reading */ });
      child.stdin.end(opts.input, "utf8");
    }
  });
}

// ---------- shaping output for the agent ----------

function clip(value: unknown, max: number = LIMITS.stringChars): string | undefined {
  if (typeof value !== "string" || value.length === 0) return undefined;
  return value.length > max ? `${value.slice(0, max)}…` : value;
}

// System Settings names its window after the open pane. Everyday panes are usable; anything
// else (Privacy & Security, Users, Passwords, Sharing, Login Items...) stays with the owner.
const SETTINGS_PANES=new Set(['system settings','general','about','storage','wi-fi','bluetooth','network','appearance','displays','sound','focus','notifications','battery','wallpaper','screen saver','desktop & dock','control center','menu bar','keyboard','trackpad','mouse','date & time','language & region','spotlight','siri','apple intelligence & siri','printers & scanners','airdrop & handoff']);
export function sensitiveWindow(w:Record<string,Json>) {
  if(String(w.app).toLowerCase()==='system settings'&&!SETTINGS_PANES.has(String(w.title??'').toLowerCase().replace(/\u2011/g,'-')))return true;
  return /security ?agent|authorizationhost|credentials?uibroker|consent|logonui|windows security|keychain access|passwords|user account control|enter your password|authentication required|verify your identity|sign in to your account/i.test(w.app+' '+w.title);
}

function foregroundNeeded(error:unknown, action:string) {
  const e=error as {code?:string; message?:string; disposition?:{delivery?:string;retry?:string};details?:{kind?:string;effect?:string;foreground_effect?:boolean;mechanisms?:unknown[]}};
  if(e?.disposition?.delivery!=='not_delivered'||e.disposition.retry!=='safe'||e.message?.includes('--force'))return false;
  const d=e.details;
  if(action==='scroll')return e.code==='ACTION_NOT_SUPPORTED' && d?.kind==='scroll_advertised_but_inert';
  if(e.code!=='POLICY_DENIED'||!d)return false;
  if(action==='right-click' && (d.effect==='cursor_move'||d.effect==='focus_steal'))return true;
  return d.foreground_effect===true && (['shows_menu','opens_dialog','popover_command'].includes(d.kind??'') ||
    (Array.isArray(d.mechanisms)&&d.mechanisms.length>0));
}

function pickError(env: Record<string, unknown>): Result {
  const e = (env.error ?? {}) as Record<string, unknown>;
  const disposition = (e.disposition ?? {}) as Record<string, unknown>;
  const error: { code: string; message: string; [key: string]: Json } = {
    code: typeof e.code === "string" ? e.code : "DESKTOP_ERROR",
    message: clip(e.message, 1000) ?? "agent-desktop reported an error.",
  };
  if(error.code==='POLICY_DENIED' && /--force/.test(error.message))
    error.message='This shortcut is blocked. Zoop does not support force. Check the target and use a supported action.';
  if(error.code==='PERM_DENIED' && /AXFrontmost|Accessibility/i.test(error.message))
    error.message+=' On the Mac being helped, open Settings from Zoop and enable Accessibility for the running app. Recheck before continuing.';
  if (error.code === 'AMBIGUOUS_TARGET') {
    error.message += ' Do not retry the same ref. For scrolling use PageDown or PageUp in the focused window. For a visible control use a fresh shared photo and confirm its position first.';
  }
  if (error.code === 'STALE_REF') error.message += ' Read the target window again and use only its new refs.';
  if (isStillThinAfterSettle(env)) error.message += ' Page controls are unavailable. Inspect a shared photo if allowed, or check for a different window.';
  if (error.code === 'ACTION_FAILED' && /does not hold keyboard focus.*no key was sent/i.test(error.message))
    error.message += ' Check the target, then batch focus and press on that window.';
  const suggestion = clip(e.suggestion, 1000);
  if (suggestion && !suggestion.includes('--force')) error.suggestion = suggestion;
  if (typeof disposition.delivery === "string") error.delivery = disposition.delivery;
  // Only "safe" means nothing was sent; anything else must be re-observed first.
  error.retry = disposition.retry === "safe" ? "safe" : "unsafe";
  return { ok: false, error };
}

/** agent-desktop 1.4.1's Windows "still thin after settle" error (crates/windows/src/tree/observe.rs). */
function isStillThinAfterSettle(env: Record<string, unknown>): boolean {
  const e = (env.error ?? {}) as Record<string, unknown>;
  return e.code === "ACTION_FAILED" && typeof e.message === "string" && e.message.startsWith("The Chromium tree is still thin after its accessibility build settled");
}

/** True when the tree holds a document node with at least one actionable (ref'd) descendant. */
function hasRenderedContent(tree: unknown): boolean {
  const hasRef = (node: unknown, depth: number): boolean => {
    if (depth > 200 || node === null || typeof node !== "object") return false;
    const n = node as Record<string, unknown>;
    if (typeof n.ref_id === "string" && REF_RE.test(n.ref_id)) return true;
    return Array.isArray(n.children) && n.children.some((c) => hasRef(c, depth + 1));
  };
  const find = (node: unknown, depth: number): boolean => {
    if (depth > 200 || node === null || typeof node !== "object") return false;
    const n = node as Record<string, unknown>;
    const children = Array.isArray(n.children) ? n.children : [];
    if (typeof n.role === "string" && n.role.toLowerCase() === "document" && children.some((c) => hasRef(c, depth + 1))) return true;
    return children.some((c) => find(c, depth + 1));
  };
  return find(tree, 0);
}

interface Control {
  ref?: string;
  role: string;
  name?: string;
  value?: string;
  description?: string;
  states?: string[];
  actions?: string[];
  depth: number;
}

function flattenTree(tree: unknown, refs: Set<string>, query?:string, role?:string, interactive=false): { controls: Control[]; omitted: number; ownerInputRequired:boolean } {
  let ownerInputRequired=false;
  const controls: Control[] = [];
  const normalized = (v:string) => v.toLowerCase().replace(/\r\n?/g,"\n");
  const needle = query && normalized(query);
  const wantedRole=role?.toLowerCase();
  let extraTextBudget = 32768;
  let omitted = 0;
  const walk = (node: unknown, depth: number) => {
    if (node === null || typeof node !== "object") return;
    const n = node as Record<string, unknown>;
    // Do not expose flagged password fields, even through search, child text
    // or a guessed ref. Unmarked fields and shared pixels still require care.
    if(privateControl(n)){
      ownerInputRequired=true;
      if(!needle && !wantedRole && !interactive && controls.length<LIMITS.controls)controls.push({role:'protected',name:'Owner input required',depth});
      return;
    }
    const ref = typeof n.ref_id === "string" && REF_RE.test(n.ref_id) ? n.ref_id : undefined;
    // Filter before the response cap, but still inspect descendants for
    // protected fields. A toolbar match cannot hide a password lower down.
    if((interactive && !ref) || (wantedRole && !(typeof n.role==='string' && n.role.toLowerCase().includes(wantedRole)))){
      if(Array.isArray(n.children))for(const child of n.children)walk(child,depth+1);
      return;
    }
    const excerpt = (v:unknown, limit:number=LIMITS.stringChars) => {
      if (needle && typeof v==="string" && v.length>limit) {
        const index = normalized(v).indexOf(needle);
        if (index >= 0) {
          const start = Math.max(0,index-50);
          return (start ? "…" : "") + clip(v.replace(/\r\n?/g,"\n").slice(start),limit);
        }
      }
      return clip(v,limit);
    };
    const name = excerpt(n.name);
    const value = excerpt(n.value, LIMITS.stringChars + Math.min(8192, extraTextBudget));
    const description = excerpt(n.description);
    if ((ref || name || value) && (!needle || [name,value,description].some(v=>v && normalized(v).includes(needle)))) {
      extraTextBudget = Math.max(0, extraTextBudget - Math.max(0,(value?.length ?? 0)-LIMITS.stringChars));
      if (controls.length >= LIMITS.controls) omitted++;
      else {
        const c: Control = { role: typeof n.role === "string" ? n.role : "unknown", depth };
        if (ref) { c.ref = ref; refs.add(ref); }
        if (name) c.name = name;
        if (value) c.value = value;
        if (description) c.description = description;
        const strs = (v: unknown) => (Array.isArray(v) ? v.filter((s): s is string => typeof s === "string").slice(0, 12) : []);
        const states = strs(n.states);
        if (states.length) c.states = states;
        const actions = strs(n.available_actions);
        if (actions.length) c.actions = actions;
        controls.push(c);
      }
    }
    if (Array.isArray(n.children)) for (const child of n.children) walk(child, depth + 1);
  };
  walk(tree, 0);
  return { controls, omitted, ownerInputRequired };
}

// ---------- engine ----------

function cleanEnv(extra: Record<string, string>): NodeJS.ProcessEnv {
  const env: NodeJS.ProcessEnv = {};
  for (const [k, v] of Object.entries(process.env)) {
    // Inherited agent-desktop scope (session, home, agent id, helpers) is never reused.
    if (k.toUpperCase().startsWith("AGENT_DESKTOP_")) continue;
    if (k.toUpperCase() === "ELECTRON_RUN_AS_NODE") continue;
    env[k] = v;
  }
  return { ...env, ...extra };
}

// ---------- command text the person approves ----------

// Characters that render invisibly or reorder what is shown, so the approval
// dialog could show something other than what runs: controls (C0/C1, CR),
// format characters (bidi embeddings/overrides/isolates, LRM/RLM/ALM, zero-width
// joiners and spaces, BOM, soft hyphen, tag characters), line/paragraph
// separators, non-ASCII spaces, private-use, unassigned and lone surrogates,
// plus blank-rendering letters and variation selectors.
const HIDDEN_RE = /[\p{Cc}\p{Cf}\p{Co}\p{Cn}\p{Cs}\p{Zl}\p{Zp}\p{Zs}͏ᅟᅠ឴឵᠋-᠏⠀ㅤ︀-️ﾠ\u{E0100}-\u{E01EF}]/u;

/** Null when the text shows exactly what runs; otherwise why it is refused. */
function unsafeCommandText(command: string): string | null {
  let index = 0;
  for (const ch of command) {
    const cp = ch.codePointAt(0)!;
    if (cp !== 0x09 && cp !== 0x0a && cp !== 0x20 && HIDDEN_RE.test(ch)) {
      const hex = cp.toString(16).toUpperCase().padStart(4, "0");
      return `The command contains U+${hex} at character ${index + 1}, which is invisible or reorders text, so the approval could show something other than what runs. Use plain text and \\n line breaks.`;
    }
    index += ch.length;
  }
  // Whitespace padding can push the real command out of the approval dialog's view.
  if (/[ \t]{32,}/.test(command)) return "The command contains a run of 32 or more spaces or tabs, which can hide text in the approval dialog.";
  if (/\n[ \t]*\n[ \t]*\n[ \t]*\n/.test(command)) return "The command contains three or more blank lines in a row, which can hide text in the approval dialog.";
  return null;
}

// ---------- shells ----------

// Windows PowerShell 5.1 bootstrap. The approved command arrives on stdin as UTF-8
// (it never appears in a command line), output is UTF-8, the process joins a
// kill-on-close job, and the exit code tells the truth.
const POWERSHELL_BOOTSTRAP = String.raw`
$ErrorActionPreference = 'Continue'
$ProgressPreference = 'SilentlyContinue'
$tdUtf8 = New-Object System.Text.UTF8Encoding $false
try { [Console]::OutputEncoding = $tdUtf8 } catch { }
$OutputEncoding = $tdUtf8
$tdReader = New-Object System.IO.StreamReader -ArgumentList ([Console]::OpenStandardInput()), $tdUtf8
$tdCommand = $tdReader.ReadToEnd()
$tdReader.Dispose()
try {
  Add-Type -ErrorAction Stop -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class WindowHarborJob {
  [StructLayout(LayoutKind.Sequential)] struct Basic { public long A; public long B; public uint LimitFlags; public UIntPtr C; public UIntPtr D; public uint E; public UIntPtr F; public uint G; public uint H; }
  [StructLayout(LayoutKind.Sequential)] struct Io { public ulong A, B, C, D, E, F; }
  [StructLayout(LayoutKind.Sequential)] struct Extended { public Basic Basic; public Io Io; public UIntPtr A; public UIntPtr B; public UIntPtr C; public UIntPtr D; }
  [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern IntPtr CreateJobObjectW(IntPtr attributes, string name);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool SetInformationJobObject(IntPtr job, int infoClass, ref Extended info, int length);
  [DllImport("kernel32.dll", SetLastError = true)] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
  [DllImport("kernel32.dll")] static extern IntPtr GetCurrentProcess();
  static IntPtr held;
  public static void Contain() {
    IntPtr job = CreateJobObjectW(IntPtr.Zero, null);
    if (job == IntPtr.Zero) throw new Win32Exception();
    Extended info = new Extended();
    info.Basic.LimitFlags = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
    if (!SetInformationJobObject(job, 9, ref info, Marshal.SizeOf(typeof(Extended)))) throw new Win32Exception();
    if (!AssignProcessToJobObject(job, GetCurrentProcess())) throw new Win32Exception();
    held = job; // never closed here: it closes when this process ends, ending the whole job
  }
}
'@
  [WindowHarborJob]::Contain()
} catch {
  [Console]::Error.WriteLine('WINDOWHARBOR_NO_JOB')
}
$Error.Clear()
$global:LASTEXITCODE = 0
try {
  $tdBlock = [ScriptBlock]::Create($tdCommand)
} catch {
  [Console]::Error.WriteLine($_.Exception.Message)
  exit 1
}
$tdFailed = $false
try {
  & $tdBlock
} catch {
  $tdFailed = $true
  [Console]::Error.WriteLine(($_ | Out-String).TrimEnd())
}
if ($tdFailed) { exit 1 }
if ($global:LASTEXITCODE -is [int] -and $global:LASTEXITCODE -ne 0) { exit $global:LASTEXITCODE }
# PowerShell 5.1 turns native stderr lines into NativeCommandError records when its
# own stderr is redirected; those are output, not failures.
if (@($Error | Where-Object { "$($_.FullyQualifiedErrorId)" -notlike 'NativeCommandError*' }).Count -gt 0) { exit 1 }
exit 0
`;
const NO_JOB_MARKER = "WINDOWHARBOR_NO_JOB";

// The Windows build compiles the same kill-on-close Job Object once. The
// digest is part of main.js inside the integrity-checked application archive.
declare const WINDOWS_JOB_HASH: string;
function windowsBootstrap(): string {
  if (typeof WINDOWS_JOB_HASH === 'undefined' || !WINDOWS_JOB_HASH) return POWERSHELL_BOOTSTRAP;
  const file = join(__dirname.includes('app.asar') ? process.resourcesPath : __dirname, 'Pairkite.Job.dll');
  if (createHash('sha256').update(readFileSync(file)).digest('hex') !== WINDOWS_JOB_HASH)
    refuse('SHELL_UNAVAILABLE', 'The Windows process helper failed verification. Reinstall Pairkite.');
  const source = POWERSHELL_BOOTSTRAP;
  const begin = source.indexOf('  Add-Type');
  const end = source.indexOf('  [WindowHarborJob]::Contain()');
  return source.slice(0, begin) + "  Add-Type -ErrorAction Stop -LiteralPath '" + file.replaceAll("'", "''") + "'\n" + source.slice(end);
}

function userShell(command: string): { file: string; args: string[]; input?: string } {
  if (isWindows) {
    return {
      file: join(systemRoot(), "System32", "WindowsPowerShell", "v1.0", "powershell.exe"),
      args: ["-NoLogo", "-NoProfile", "-NonInteractive", "-EncodedCommand", Buffer.from(windowsBootstrap(), "utf16le").toString("base64")],
      input: command,
    };
  }
  const shell = process.env.SHELL;
  const file = shell && isAbsolute(shell) && !/\s/.test(shell) ? shell : "/bin/sh";
  return { file, args: ["-c", command] };
}

export function createEngine(options: EngineOptions): Engine {
  if (!options || typeof options.confirmCommand !== "function") throw new TypeError("confirmCommand is required.");
  const binary = options.binary;
  if (typeof binary !== "string" || !isAbsolute(binary)) throw new TypeError("binary must be an absolute path.");
  if (!statSync(binary).isFile()) throw new TypeError("binary must be a file.");
  if (process.platform !== "win32") accessSync(binary, fsConstants.X_OK);

  const protectedPids = new Set<number>([process.pid, process.ppid, ...(options.protectedPids ?? [])].filter((p) => Number.isInteger(p) && p > 0));
  const terminalTimeoutMs = Math.min(600_000, Math.max(1000, Math.floor(options.terminalTimeoutMs ?? 60_000)));

  // Private, per-engine agent-desktop state root: refmaps, sessions and traces never
  // touch ~/.agent-desktop and are deleted on close.
  const stateRoot = realpathSync(mkdtempSync(join(tmpdir(), "windowharbor-ad-")));
  const desktopEnv = cleanEnv({ AGENT_DESKTOP_HOME: stateRoot });

  const children = new Set<Proc>();
  // windowId -> its current snapshot; snapshotId -> refs it returned.
  const currentSnapshot = new Map<string, string>();
  // Remember only which reader worked, never content. Chromium may spend
  // the full eight seconds waiting on every read of a small, complete UI.
  const thinOwners = new Map<string, Json>();
  // Shell panels can be tool windows absent from list-windows. Remember at most
  // one native observation per allowlisted panel, never its contents.
  const panels = new Map<string, { surface: string; app: string; pid: number }>();
  const snapshotRefs = new Map<string, { windowId: string; refs: Set<string>; pid:Json; app:Json; canFocus:boolean; deep:boolean }>();
  let closed = false;
  // Each window has its own native refmap. Never use an untrusted window ID as a path.
  const homes = new Map<string, string>();
  const active = new Set<string>();
  let inputBusy = false;
  const waiting: { key: string; input: boolean; start: () => void; cancel: () => void }[] = [];
  let terminalBusy = false;

  const killAll = () => { for (const p of [...children]) p.abort(false); };
  // Host process exiting: only synchronous work runs now.
  const killAllNow = () => { for (const p of [...children]) p.abort(true); };
  process.once("exit", killAllNow);

  async function desktop(args: string[], deadlineMs: number, input?: string, home = stateRoot): Promise<Record<string, unknown>> {
    // Queued work that reaches this point after close() must not start a process.
    if (closed) refuse("ENGINE_CLOSED", "The support session ended.");
    const outcome = await runBounded(binary, args, {
      env: { ...desktopEnv, AGENT_DESKTOP_HOME: home },
      cwd: home,
      input,
      timeoutMs: deadlineMs,
      maxBytes: LIMITS.desktopOutputBytes,
      track: children,
    });
    if (closed || outcome.killed) refuse("ENGINE_CLOSED", "The support session ended.");
    if (outcome.spawnError) refuse("DESKTOP_UNAVAILABLE", `agent-desktop could not start: ${outcome.spawnError}`);
    if (outcome.timedOut) refuse("DESKTOP_TIMEOUT", "agent-desktop did not answer in time; observe again before acting.");
    if (outcome.stdoutTruncated) refuse("DESKTOP_OUTPUT_TOO_LARGE", "agent-desktop output exceeded the engine limit.");
    try {
      const parsed = JSON.parse(outcome.stdout.toString("utf8"));
      if (parsed && typeof parsed === "object" && typeof parsed.ok === "boolean") return parsed;
    } catch { /* fall through */ }
    refuse("DESKTOP_BAD_OUTPUT", `agent-desktop returned no JSON envelope (exit ${outcome.exitCode}).`);
  }

  function releaseHome(key: string): void {
    thinOwners.delete(key);
    const home = homes.get(key);
    if (!home) return;
    homes.delete(key);
    try { rmSync(home, { recursive: true, force: true }); } catch { /* retried on engine close */ }
  }

  // FIFO within one window. A busy window never occupies a second slot.
  // The empty key is reserved for status and window enumeration.
  function pump(): void {
    while (!closed && active.size < LIMITS.parallelWindows) {
      // Reads can overlap. Only one operation can change focus or send input.
      // A read behind an action on the same window must not jump ahead of it.
      const blocked = new Set(active);
      const i = waiting.findIndex(item => {
        if (blocked.has(item.key)) return false;
        if (!item.input || !inputBusy) return true;
        blocked.add(item.key);
        return false;
      });
      if (i < 0) return;
      const [job] = waiting.splice(i, 1);
      active.add(job.key);
      if (job.input) { inputBusy = true; inventory = undefined; }
      job.start();
    }
  }

  function schedule(key: string, input: boolean, fn: (home: string) => Promise<Result>): Promise<Result> {
    if (closed) refuse("ENGINE_CLOSED", "The support session ended.");
    if (waiting.length >= LIMITS.queuedDesktop) refuse("DESKTOP_BUSY", "Desktop queue full. Nothing was sent.");
    return new Promise<Result>((resolve, reject) => {
      waiting.push({
        key, input,
        cancel: () => reject(new Refusal("ENGINE_CLOSED", "The support session ended.")),
        start: () => {
          Promise.resolve().then(() => {
            if (closed) refuse("ENGINE_CLOSED", "The support session ended.");
            if (key && !homes.has(key)) homes.set(key, mkdtempSync(join(stateRoot, "win-")));
            return fn(homes.get(key) ?? stateRoot);
          }).finally(() => {
            active.delete(key);
            if (input) inputBusy = false;
            if (!currentSnapshot.has(key)) releaseHome(key);
            pump();
          }).then(resolve, reject);
        },
      });
      pump();
    });
  }

  // Share only an in-flight read. A completed inventory is never reused, and
  // neither focus checks nor reads during a mutation borrow an earlier list.
  let inventory: ReturnType<typeof listWindows> | undefined;
  function readInventory() {
    if (inputBusy) return listWindows();
    if (!inventory) {
      const pending = inventory = listWindows();
      const clear = () => { if (inventory === pending) inventory = undefined; };
      pending.then(clear, clear);
    }
    return inventory;
  }

  async function listWindows(home = stateRoot): Promise<{ visible: Record<string, Json>[]; hidden: number } | Result> {
    const env = await desktop(["list-windows", "--timeout-ms=5000"], DESKTOP_DEADLINE_MS.windows, undefined, home);
    if (env.ok !== true) return pickError(env);
    const data = Array.isArray(env.data) ? env.data : Array.isArray((env.data as Record<string, unknown>)?.windows) ? ((env.data as Record<string, unknown>).windows as unknown[]) : [];
    const visible: Record<string, Json>[] = [];
    let hidden = 0;
    for (const w of data) {
      if (!w || typeof w !== "object") continue;
      const win = w as Record<string, unknown>;
      const pid = typeof win.pid === "number" ? win.pid : NaN;
      const id = typeof win.id === "string" ? win.id : "";
      // A window with no provable owner is treated like the host's own.
      if (!Number.isInteger(pid) || protectedPids.has(pid) || !WINDOW_ID_RE.test(id)) { hidden++; continue; }
      if (visible.length >= LIMITS.windows) continue;
      const entry: Record<string, Json> = { windowId: id, title: clip(win.title) ?? "", app: clip(win.app_name ?? win.app) ?? "", pid };
      // agent-desktop reports WindowState { is_focused, minimized, accessible },
      // nested as `state` or inline; older builds used `focused`.
      const state = win.state && typeof win.state === "object" && !Array.isArray(win.state) ? (win.state as Record<string, unknown>) : win;
      const flag = (...names: string[]) => {
        for (const n of names) {
          if (typeof state[n] === "boolean") return state[n] as boolean;
          if (typeof win[n] === "boolean") return win[n] as boolean;
        }
        return undefined;
      };
      const focused = flag("is_focused", "focused");
      const minimized = flag("minimized", "is_minimized");
      const accessible = flag("accessible", "is_accessible");
      if (focused !== undefined) entry.focused = focused;
      if (minimized !== undefined) entry.minimized = minimized;
      if (accessible !== undefined) entry.accessible = accessible;
      visible.push(entry);
    }
    return { visible, hidden };
  }

  function refWindow(ref: string): string {
    const m = REF_RE.exec(ref);
    if (!m) refuse("INVALID_REF", "Use a ref exactly as a snapshot returned it, like @s8f3k2p9:e12.");
    const owner = snapshotRefs.get(m[1]);
    if (!owner || currentSnapshot.get(owner.windowId) !== m[1]) refuse("STALE_REF", "That ref is not from the current snapshot of its window. Take a snapshot and use its refs.");
    if (!owner.refs.has(ref)) refuse("UNKNOWN_REF", "That ref was not in the snapshot. Use a ref from its controls list.");
    return owner.windowId;
  }

  function refTimeout(ref:string) {
    return snapshotRefs.get(REF_RE.exec(ref)?.[1] ?? '')?.deep ? "--timeout-ms=12000" : "--timeout-ms=5000";
  }

  // Only a structured, pre-delivery refusal can request the foreground.
  // Never infer safety from error text, and never replay text entry.
  async function pointerAction(ref:string, args:string[], home:string):Promise<Result> {
    const first=await desktop(args, DESKTOP_DEADLINE_MS.action, undefined, home);
    if(first.ok===true || !foregroundNeeded(first.error,args[0]))return actionResult(first,{ref});
    const scope=snapshotRefs.get(REF_RE.exec(ref)?.[1]??'');
    if(!scope?.canFocus||options.allowForeground?.(scope.windowId)===false)return pickError(first);
    const now=await listWindows(home);
    if('ok' in now)return now;
    const candidates=now.visible.filter(w=>w.windowId===scope.windowId);
    const target=candidates[0];
    if(candidates.length!==1||!target||target.pid!==scope.pid||target.app!==scope.app||
       target.minimized===true||!target.app||sensitiveWindow(target)||now.visible.some(w=>w.focused && sensitiveWindow(w)))
      return pickError(first);
    refWindow(ref);
    if(options.allowForeground?.(scope.windowId)===false)return pickError(first);
    return actionResult(await desktop([...args,'--headed'], DESKTOP_DEADLINE_MS.action,undefined,home),{ref,foregroundRequested:true});
  }

  function actionResult(env: Record<string, unknown>, extra: Record<string, Json>): Result {
    if (env.ok !== true) return pickError(env);
    const data = (env.data ?? {}) as Record<string, unknown>;
    const disposition = (data.disposition ?? {}) as Record<string, unknown>;
    const out: Result = { ok: true, ...extra, next: "Take a fresh snapshot to verify the result before the next step." };
    if (typeof disposition.delivery === "string") out.delivery = disposition.delivery;
    const steps=Array.isArray(data.steps)?data.steps:[];
    const methods=steps.filter(s=>s?.outcome==='succeeded');
    out.inputPath=methods.some(s=>s.mechanism==='physical_synthetic')?'synthetic':
      methods.some(s=>s.mechanism==='semantic_api')?'accessibility':
      disposition.delivery==='not_delivered'?'unchanged':'unknown';
    const method=methods.at(-1)?.label;
    if(typeof method==='string' && /^[A-Za-z][A-Za-z0-9._ -]{0,63}$/.test(method))out.method=method;
    if (typeof data.effect === "string") out.effect = data.effect;
    return out;
  }

  async function handle(req: EngineRequest, keys?: readonly string[]): Promise<Result> {
    switch (req.op) {
      case "launch":
        return schedule("", true, async () => {
          if (!options.launchInstalled) refuse("UNAVAILABLE", "Launching applications requires the desktop host.");
          const error = await options.launchInstalled(req.app);
          if (error) refuse("LAUNCH_FAILED", error);
          return {ok:true, app:req.app, next:"Launch requested. List windows to verify startup before interacting."};
        });
      case "surface":
        return schedule("", true, async () => {
          if (!isWindows && req.surface !== "notification-center") refuse("UNAVAILABLE", "This surface is available on Windows.");
          const env = await desktop(["open-system-surface", "--surface", req.surface, "--headed"], DESKTOP_DEADLINE_MS.action);
          const result = actionResult(env, { surface: req.surface });
          if (!result.ok) return result;
          for (const [id, panel] of panels) if (panel.surface === req.surface) panels.delete(id);
          const win = (env.data as { window?: Record<string, unknown> } | undefined)?.window;
          if (!win) return { ...result, next: "This panel did not expose a window. List windows to check what is available." };
          const { id, app_name: app, pid } = win;
          if (typeof id !== "string" || !WINDOW_ID_RE.test(id) || typeof app !== "string" || !app ||
              typeof pid !== "number" || !Number.isSafeInteger(pid) || pid <= 0 || protectedPids.has(pid))
            refuse("WINDOW_NOT_AVAILABLE", "The system panel did not expose a usable owner.");
          panels.set(id, { surface: req.surface, app, pid });
          return { ...result, windowId: id, next: "Snapshot this windowId directly. The panel may not appear in the ordinary window list." };
        });
      case "window": {
        const { windowId, action } = req;
        if (!WINDOW_ID_RE.test(windowId)) refuse("INVALID_WINDOW_ID", "Use an id from windows.");
        return schedule(windowId, true, async home => {
          const listed = await listWindows(home);
          if ("ok" in listed) return listed;
          const win = listed.visible.find(w => w.windowId === windowId);
          if (!win || panels.has(windowId)) refuse("WINDOW_NOT_AVAILABLE", "Choose an application window from windows.");
          const previous = currentSnapshot.get(windowId);
          if (previous) snapshotRefs.delete(previous);
          currentSnapshot.delete(windowId);
          if(action==='quit'){
            if(!options.quitHelper)refuse('UNSUPPORTED','App quit requires an updated Mac host.');
            if(win.app!==req.expectedApp || !/^w-[1-9][0-9]*$/.test(windowId) ||
               listed.visible.some(w=>w.app===win.app && w.pid!==win.pid))
              refuse('TARGET_MISMATCH','Check the exact app and window. No quit request was sent.');
            for(const w of listed.visible){
              if(w.pid!==win.pid)continue;
              const id=String(w.windowId);
              const snapshot=currentSnapshot.get(id);
              if(snapshot)snapshotRefs.delete(snapshot);
              currentSnapshot.delete(id);
            }
            if(closed)refuse('ENGINE_CLOSED','Session ended.');
            const outcome=await runBounded(options.quitHelper,['--quit',windowId.slice(2),String(win.pid),req.expectedApp],
              {env:desktopEnv,cwd:home,timeoutMs:4000,maxBytes:128,track:children});
            const status=outcome.stdout.toString().trim();
            if(outcome.exitCode!==0 || (status!=='confirmed' && status!=='pending')){
              if(outcome.exitCode===2)refuse('TARGET_MISMATCH','Check the window, exact app and Accessibility. No quit request was sent.');
              refuse('STATE_UNCONFIRMED','Quit not confirmed. Check for a save dialog or changed target before continuing.');
            }
            return {ok:true,action,windowId,app:win.app,confirmed:status==='confirmed',pending:status==='pending'};
          }
          if ((action === "focus" && win.focused===true) ||
              (action === "minimize" && win.minimized===true) ||
              (action === "restore" && win.minimized===false)) {
            return {ok:true,action,windowId,window:win,unchanged:true,next:"Take a fresh snapshot before using controls."};
          }
          const command = action === "focus" ? "focus-window" : action;
          const result = actionResult(await desktop([command, "--window-id=" + windowId, "--headed"], DESKTOP_DEADLINE_MS.action, undefined, home), { windowId, action });
          // UWP reports its frame broker while minimized. Re-observe, never re-send.
          const calculator = /^(calculatorapp|calculator|applicationframehost)(\.exe)?$/i;
          const canSwitch = action !== 'focus' && calculator.test(String(win.app));
          if (!result.ok && (!canSwitch || /DENIED|PERMISSION/.test(result.error.code))) return result;
          for (const delay of [0, 100, 220]) {
            if (delay) await new Promise(resolve => setTimeout(resolve, delay));
            const after = await listWindows(home);
            if ("ok" in after) return after;
            const state = after.visible.find(w => w.windowId === windowId);
            if (state && state.pid !== win.pid) {
              const broker = /^applicationframehost(\.exe)?$/i;
              if (canSwitch && calculator.test(String(state.app)) &&
                  broker.test(String(win.app)) !== broker.test(String(state.app)) &&
                  state.minimized === (action === 'minimize')) {
                // This is evidence of state only, never authority to continue with a different process.
                return {ok:true,action,windowId,window:state,identityChanged:true,delivery:'unknown',
                  next:'Requested state observed under a different process. Recheck the window before acting.'};
              }
              break;
            }
            if (!result.ok) continue;
            if(process.platform==='darwin' && action==='restore' && state && state.app===win.app &&
               state.focused===true && state.minimized===undefined)
              return {ok:true,action,windowId,window:state,next:"Window is focused. Take a new snapshot."};
            if (state && (action === "focus" ? state.focused === true : state.minimized === (action === "minimize")))
              return { ok:true, action, windowId, window:state, next:"Take a fresh snapshot before using controls." };
          }
          if (!result.ok) return result;
          return { ok:false, error:{code:"STATE_UNCONFIRMED", message:"Window state could not be confirmed. List windows before trying again."} };
        });
      }
      case "press":
        if (!WINDOW_ID_RE.test(req.windowId)) refuse("INVALID_WINDOW_ID", "Use an id from windows.");
        return schedule(req.windowId, true, async home => {
          const listed = await listWindows(home);
          if ("ok" in listed) return listed;
          const win = listed.visible.find(w => w.windowId === req.windowId);
          if (!win) refuse("WINDOW_NOT_AVAILABLE", "List windows again.");
          // The OS shortcut backend targets an app instance, not an individual control.
          if (listed.visible.some(w => w.pid === win.pid && w.windowId !== req.windowId))
            refuse("AMBIGUOUS_WINDOW", "Multiple windows share this process. Use a specific control instead.");
          // An explicitly targeted shortcut can request focus once. Never use
          // focus as a retry after dispatch: the key may already have arrived.
          if (win.focused === false && !panels.has(req.windowId)) {
            const previous = currentSnapshot.get(req.windowId);
            if (previous) snapshotRefs.delete(previous);
            currentSnapshot.delete(req.windowId);
            const focused = actionResult(await desktop(["focus-window", "--window-id=" + req.windowId, "--headed"],
              DESKTOP_DEADLINE_MS.action, undefined, home), { windowId:req.windowId, action:"focus" });
            if (!focused.ok) return focused;
            for (const delay of [0, 60, 160]) {
              if (delay) await new Promise(resolve => setTimeout(resolve, delay));
              const fresh = await listWindows(home);
              if ("ok" in fresh) return fresh;
              const target = fresh.visible.find(w=>w.windowId===req.windowId);
              if (!target || target.pid!==win.pid || target.app!==win.app ||
                  fresh.visible.some(w=>w.pid===win.pid && w.windowId!==req.windowId))
                refuse("WINDOW_NOT_AVAILABLE", "Target changed during focus. No key sent. List windows again.");
              if (target.focused===true) { win.focused=true; break; }
            }
          }
          if (win.focused!==true) refuse("FOCUS_UNCONFIRMED", "Could not confirm keyboard focus. No key sent. Check the target window.");
          // Even an already-focused shortcut can replace the document.
          // Drop previous refs before dispatch, including uncertain delivery.
          const beforeKey = currentSnapshot.get(req.windowId);
          if (beforeKey) snapshotRefs.delete(beforeKey);
          // Keep the bounded window slot warm for the next read. Its old
          // id has no ref map, so it cannot authorize any more input.
          // One native process can execute consecutive tab keys. Only the internal
          // scheduler supplies keys. No helper JSON is passed through to native batch.
          if (keys && keys.length>1 && keys.length<=12 && keys[0]===req.key &&
              keys.every(isTabNavigation) && win.focused===true &&
              /^(google chrome|chrome|msedge|microsoft edge|brave|chromium|firefox|safari)(\.exe)?$/i.test(String(win.app))) {
            const commands=keys.map(combo=>({command:"press",args:{window_id:req.windowId,combo}}));
            const envelope=await desktop(["batch",JSON.stringify(commands),"--stop-on-error","--timeout-ms=10000"],
              DESKTOP_DEADLINE_MS.action,undefined,home);
            if (envelope.ok!==true) return pickError(envelope);
            const entries=(envelope.data as {results?:unknown[]})?.results;
            if (!Array.isArray(entries) || entries.length!==keys.length)
              refuse("NAVIGATION_UNCONFIRMED","Navigation may have run. Read the active tab before continuing.");
            const navigationResults:Json[]=[];
            for (const [index,raw] of entries.entries()) {
              const entry=raw as Record<string,unknown>;
              if (entry?.index!==index || entry.command!=="press" || entry.execution!=="completed" ||
                  entry.ok!==true || ["unknown","delivery_uncertain"].includes((entry.data as {disposition?:{delivery?:string}})?.disposition?.delivery??""))
                refuse("NAVIGATION_UNCONFIRMED","Navigation key "+(index+1)+" was not confirmed. Inspect the tab before continuing.");
              navigationResults.push({ok:true,windowId:req.windowId});
            }
            return {ok:true,navigationResults};
          }
          const env = await desktop(["press", req.key, "--window-id=" + req.windowId], DESKTOP_DEADLINE_MS.action, undefined, home);
          return actionResult(env, {windowId:req.windowId});
        });
      case "control":
        return schedule(refWindow(req.ref), true, async home => {
          refWindow(req.ref);
          const args = [req.action, req.ref, ...(req.option ? [req.option] : []), refTimeout(req.ref)];
          const env = await desktop(args, DESKTOP_DEADLINE_MS.action, undefined, home);
          return actionResult(env, {ref:req.ref, action:req.action});
        });
      case "scroll": case "rightClick":
        return schedule(refWindow(req.ref), true, async home => {
          refWindow(req.ref);
          const args = req.op === "scroll" ? ["scroll", req.ref, "--direction", req.direction, "--amount", String(req.amount)] : ["right-click", req.ref];
          if (refTimeout(req.ref)==="--timeout-ms=12000") args.push(refTimeout(req.ref));
          return pointerAction(req.ref,args,home);
        });
      case "status":
        return schedule("", false, async () => {
          const env = await desktop(["status"], DESKTOP_DEADLINE_MS.status);
          if (env.ok !== true) return pickError(env);
          const d = (env.data ?? {}) as Record<string, unknown>;
          const out: Result = { ok: true, platform: clip(d.platform) ?? process.platform, version: clip(d.version) ?? "unknown" };
          if (d.permissions && typeof d.permissions === "object") out.permissions = JSON.parse(JSON.stringify(d.permissions)) as Json;
          const session = d.session as Record<string, unknown> | undefined;
          if (session && typeof session.state === "string") out.desktopSession = session.state;
          return out;
        });
      case "windows":
        return schedule("", false, async () => {
          const listed = await readInventory();
          if ("ok" in listed) return listed;
          return { ok: true, windows: listed.visible, hiddenWindows: listed.hidden, next: "Read known windows together. For navigation use remote_batch or CLI batch focus ID press ID ctrl+2 snapshot ID with the actual ID and shortcut." };
        });
      case "snapshot": {
        const windowId = req.windowId;
        if (!WINDOW_ID_RE.test(windowId)) refuse("INVALID_WINDOW_ID", "Use a windowId from the windows op.");
        return schedule(windowId, false, async (home) => {
          // A panel is resolved by its native shell kind, never by passing
          // an unlisted handle as a generic window. Verify its owner below.
          const panel = panels.get(windowId);
          let win: { pid: Json; app: Json; minimized?: Json };
          if (panel) {
            win = panel;
          } else {
            const listed = await readInventory();
            if ("ok" in listed) return listed;
            const found = listed.visible.find(w => w.windowId === windowId);
            if (!found) refuse("WINDOW_NOT_AVAILABLE", "That window is not available. List windows again.");
            win = { pid: found.pid, app: found.app, minimized: found.minimized };
          }
          const selector = panel ? `--surface=${panel.surface}` : `--window-id=${windowId}`;
          // Chromium otherwise spends the full eight seconds settling even when
          // a minimized renderer is not publishing its document. Limit that first
          // pass on Windows, preserving the full budget for genuinely large trees.
          const baseArgs = ["snapshot", selector, `--max-depth=${LIMITS.snapshotDepth}`];
          const snapshotArgs = [...baseArgs, req.deep ? "--timeout-ms=12000" : "--timeout-ms=8000"];
          const quick = !req.deep && !panel && (isWindows || win.minimized === true);
          const readPublished = async () => {
            const forced = await desktop([...snapshotArgs, "--force-electron-a11y"], DESKTOP_DEADLINE_MS.snapshot, undefined, home);
            return forced.ok === true && hasRenderedContent((forced.data as Record<string, unknown> | undefined)?.tree) ? forced : undefined;
          };
          // On the first observation allow the native activation pass. After
          // a proven false positive, try a fresh published tree first. A
          // recycled window or a reload must still get normal activation.
          const known = !panel && thinOwners.has(windowId) && thinOwners.get(windowId) === win.pid;
          thinOwners.delete(windowId);
          let published = known ? await readPublished() : undefined;
          let env = published ?? await desktop(quick ? [...baseArgs, win.minimized ? "--timeout-ms=800" : "--timeout-ms=1600"] : snapshotArgs, DESKTOP_DEADLINE_MS.snapshot, undefined, home);
          if (quick && !published && env.ok !== true && /timeout|deadline|timed out/i.test(JSON.stringify(env.error)) && !isStillThinAfterSettle(env)) {
            env = await desktop(snapshotArgs, DESKTOP_DEADLINE_MS.snapshot, undefined, home);
          }
          const toolbarOnly = !panel && env.ok === true && !published &&
            /^(google chrome|chrome|msedge|microsoft edge|brave|chromium)(\.exe)?$/i.test(String(win.app)) &&
            (env.data as Record<string, unknown>)?.complete !== true &&
            !hasRenderedContent((env.data as Record<string, unknown>)?.tree);
          if (toolbarOnly) {
            // Let a newly opened tab publish its document without reloading the page.
            await new Promise(resolve => setTimeout(resolve, 120));
            // Always return the most recent ref map, even if still partial.
            env = await desktop([...baseArgs, "--timeout-ms=1800", "--force-electron-a11y"], DESKTOP_DEADLINE_MS.snapshot, undefined, home);
          }
          if (!panel && !toolbarOnly && env.ok !== true && isStillThinAfterSettle(env)) {
            published = await readPublished();
            if (published) env = published;
            else if (win.minimized) refuse("WINDOW_MINIMIZED", "This app stopped publishing controls while minimized. Restore its window and take a new snapshot.");
          }
          if (env.ok !== true) return pickError(env);
          const d = (env.data ?? {}) as Record<string, unknown>;
          const snapshotId = typeof d.snapshot_id === "string" ? d.snapshot_id : "";
          const window = (d.window ?? {}) as Record<string, unknown>;
          if (!/^[A-Za-z0-9_-]{3,64}$/.test(snapshotId) || window.id !== windowId) refuse("DESKTOP_BAD_OUTPUT", "Snapshot did not match the requested window.");
          if (window.pid !== undefined && window.pid !== win.pid)
            refuse("WINDOW_NOT_AVAILABLE", "The window changed owners. List windows again.");
          if (panel && (panels.get(windowId) !== panel || d.app !== panel.app || d.identity_unproven === true))
            refuse("WINDOW_NOT_AVAILABLE", "The system panel changed. Open it again before acting.");
          const refs = new Set<string>();
          const { controls, omitted, ownerInputRequired } = flattenTree(d.tree, refs, req.query, req.role, req.interactive);
          for (const r of refs) if (!r.startsWith(`@${snapshotId}:`)) refs.delete(r);
          if (snapshotRefs.has(snapshotId)) refuse("DESKTOP_BAD_OUTPUT", "The native snapshot ID is already in use.");
          const previous = currentSnapshot.get(windowId);
          if (previous) snapshotRefs.delete(previous);
          currentSnapshot.delete(windowId);
          currentSnapshot.set(windowId, snapshotId);
          if (published) thinOwners.set(windowId, win.pid);
          // The longer ceiling only affects slow resolution. Give incomplete
          // Chromium pages the extra budget on the first input, never retry it.
          const largeBrowser = d.complete !== true &&
            /^(google chrome|chrome|msedge|microsoft edge|brave|chromium)(\.exe)?$/i.test(String(win.app));
          snapshotRefs.set(snapshotId, { windowId, refs, pid:win.pid, app:win.app,
            canFocus:!panel && !ownerInputRequired && d.identity_unproven!==true, deep:!!req.deep || largeBrowser || d.identity_unproven===true });
          while (currentSnapshot.size > LIMITS.trackedWindows) {
            // Never remove a refmap from underneath a running action.
            const [oldWindow, oldSnap] = [...currentSnapshot].find(([id]) => !active.has(id))!;
            releaseHome(oldWindow);
            currentSnapshot.delete(oldWindow);
            snapshotRefs.delete(oldSnap);
          }
          const out: Result = {
            ok: true,
            windowId,
            title: clip(window.title) ?? "",
            app: clip(d.app) ?? (win.app as string),
            snapshotId,
            batchVerify:true,
            complete: d.complete === true,
            controls: controls as unknown as Json,
            next: "Act with click or setValue on a ref from controls. Refs from earlier snapshots of this window no longer work.",
          };
          if (d.identity_unproven===true) {
            out.identityUnproven=true;
            out.next=req.deep ? "Some refs cannot be safely resolved. Use a focused shortcut or a shared photo." :
              "Some refs may be ambiguous. Use a fresh deep snapshot before acting on a large page.";
          }
          if (omitted) out.omittedControls = omitted;
          if (d.complete !== true) out.note = "Snapshot is partial; missing controls are not proof of absence.";
          if (toolbarOnly && !hasRenderedContent(d.tree)) {
            out.complete = false;
            out.toolbarOnly = true;
            out.note = "Browser controls only. Wait for the tab or use a shared photo. Do not reload unsaved work.";
          }
          if(ownerInputRequired){
            out.ownerInputRequired=true;
            out.next=ownerHint;
            if(toolbarOnly)out.note='Browser controls only.';
          }
          return out;
        });
      }
      case "click": {
        return schedule(refWindow(req.ref), true, async (home) => {
          const ref = req.ref;
          refWindow(ref); // A queued snapshot may have replaced it.
          return pointerAction(ref,["click",ref,refTimeout(ref)],home);
        });
      }
      case "setValue": {
        if (Buffer.byteLength(req.text, "utf8") > LIMITS.textBytes) refuse("TEXT_TOO_LARGE", `Text is limited to ${LIMITS.textBytes} bytes.`);
        return schedule(refWindow(req.ref), true, async (home) => {
          const ref = req.ref;
          refWindow(ref); // A queued snapshot may have replaced it.
          // Text goes through stdin: never parsed as a flag, never visible in process arguments.
          const env = await desktop(["set-value", ref, "--stdin", refTimeout(ref)], DESKTOP_DEADLINE_MS.action, req.text, home);
          return actionResult(env, { ref });
        });
      }
      case "terminal":
        return terminal(req.command);
    }
  }

  async function terminal(command: string): Promise<Result> {
    if (command.trim() === "") refuse("INVALID_REQUEST", "Command is empty.");
    if (command.length > LIMITS.commandChars) refuse("COMMAND_TOO_LONG", `Commands are limited to ${LIMITS.commandChars} characters.`);
    // Refused before the person is asked: the dialog must show exactly what would run.
    const unsafe = unsafeCommandText(command);
    if (unsafe) refuse("UNSAFE_COMMAND_TEXT", unsafe);
    if (terminalBusy) refuse("TERMINAL_BUSY", "Another command is still running.");
    terminalBusy = true;
    try {
      let approved = false;
      try {
        approved = (await options.confirmCommand(command)) === true;
      } catch {
        approved = false;
      }
      if (closed) refuse("ENGINE_CLOSED", "The support session ended. The command did not run.");
      if (!approved) return { ok: false, error: { code: "COMMAND_DENIED", message: "The person at this computer did not approve the command. It did not run." } };
      const { file, args, input } = userShell(command);
      const env=cleanEnv({});
      delete env.ZOOP_PROJECT;
      const project=options.project?.();
      if(project)env.ZOOP_PROJECT=project;
      if(process.platform==='darwin')env.PATH=[env.PATH||'/usr/bin:/bin:/usr/sbin:/sbin','/opt/homebrew/bin','/usr/local/bin'].join(':');
      const outcome = await runBounded(file, args, {
        env,
        cwd: homedir(),
        input,
        timeoutMs: terminalTimeoutMs,
        maxBytes: LIMITS.terminalStreamBytes,
        track: children,
      });
      if (outcome.spawnError && outcome.exitCode === null && !outcome.killed && !outcome.timedOut) {
        return { ok: false, error: { code: "SHELL_UNAVAILABLE", message: `The shell did not start, so the command did not run: ${clip(outcome.spawnError, 400) ?? "unknown error"}` } };
      }
      if (outcome.killed || closed) {
        return { ok: false, error: { code: "ENGINE_CLOSED", message: "The support session ended while the command was running. It was stopped and may have partly run." } };
      }
      let stderr = outcome.stderr.toString("utf8");
      const notes: string[] = [];
      if (isWindows) {
        const marker = new RegExp(`^${NO_JOB_MARKER}\\r?\\n`);
        if (marker.test(stderr)) {
          stderr = stderr.replace(marker, "");
          notes.push("Windows could not place this command in a job object, so processes it started in the background may still be running.");
        }
      }
      if(process.platform==='darwin' && /operation not permitted|permission denied/i.test(stderr))
        notes.push("Check the exact path and file permissions. For protected Mac folders, ask the owner to choose the project in Zoop or check Files & Folders in Privacy & Security. Avoid scanning other folders.");
      if (outcome.timedOut) notes.push(`The command did not finish within ${Math.round(terminalTimeoutMs / 1000)} s and was stopped; it may have partly run.`);
      if (outcome.leftovers) notes.push("The command left background processes running; they were stopped when it ended.");
      if (outcome.pipesHeld) notes.push("A process the command started is outside its process group or job and may still be running; output it writes from now on is not collected.");
      const result: Result = {
        ok: true,
        exitCode: outcome.exitCode,
        signal: outcome.signal,
        timedOut: outcome.timedOut,
        durationMs: outcome.durationMs,
        stdout: outcome.stdout.toString("utf8"),
        stderr,
        stdoutTruncated: outcome.stdoutTruncated,
        stderrTruncated: outcome.stderrTruncated,
      };
      if (notes.length) result.note = notes.join(" ");
      return result;
    } finally {
      terminalBusy = false;
    }
  }

  return {
    windowForRef(ref) {
      const id = REF_RE.exec(ref)?.[1];
      const scope = id ? snapshotRefs.get(id) : undefined;
      return scope?.refs.has(ref) ? scope.windowId : undefined;
    },
    async run(request: unknown, keys?:readonly string[]): Promise<unknown> {
      if (closed) return { ok: false, error: { code: "ENGINE_CLOSED", message: "The support session ended." } };
      try {
        return await handle(parseRequest(request),keys);
      } catch (err) {
        if (err instanceof Refusal) return { ok: false, error: { code: closed ? "ENGINE_CLOSED" : err.code, message: err.message } };
        return { ok: false, error: { code: "ENGINE_ERROR", message: clip((err as Error)?.message, 500) ?? "Unexpected engine error." } };
      }
    },
    close(): void {
      if (closed) return;
      closed = true;
      for (const job of waiting.splice(0)) job.cancel();
      homes.clear();
      killAll();
      process.removeListener("exit", killAllNow);
      currentSnapshot.clear();
      snapshotRefs.clear();
      try {
        rmSync(stateRoot, { recursive: true, force: true, maxRetries: 3, retryDelay: 50 });
      } catch { /* best effort; next start uses a new directory */ }
    },
  };
}
