import {spaceFolder,machine} from './spaces';
import {WebLanes} from '../main/web';
import {testSite} from '../shared/web';
import { homedir } from 'node:os';
import { join, dirname, basename } from 'node:path';
import { mkdirSync, readFileSync, writeFileSync, rmSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import { createInterface } from 'node:readline/promises';
import { Writable } from 'node:stream';
import {guestSlot,openGuest} from '../main/guest';
import { AgentIpcServer, callAgentIpc, readEndpoint, type IpcHandler } from '../main/agentIpc';
import { InviteKey } from '../main/auth';
import { History } from '../main/history';
import { HostSession } from '../main/hostSession';
import { LocalDesktop } from '../main/localDesktop';
import { locateNativeBinary } from '../main/nativeBinary';
import { loadNetworkConfig } from '../main/networkConfig';
import { createEngine } from '../engine';
import pins from '../../scripts/agent-desktop-checksums.json';
import { parseCliArgs } from '../agent/cli';
import { serveStdio } from '../agent/mcpServer';
import type { LocalRequest } from '../agent/tools';
import { guideMarkdown } from '../agent/guide';
import { connect } from './connect';
import { PeerSession } from './session';
import { viewer } from './viewer';

export const usage = `Standalone · no desktop install on this computer
  zoop space NAME join | peer ... | watch | archive ...   independent computer or VM
  zoop vm list | start UUID  open a local VirtualBox guest for a separate desktop
  zoop join                 enter a private invite in this terminal
  zoop peer session         check access from another terminal
  zoop peer windows --group list apps on the approved computer
  zoop peer mcp             agent bridge for that session only
  zoop watch                open a private link to view the shared screen
  zoop here start [SITE]    allow local testing and optional background browsers
  zoop here windows         inspect your own computer from another terminal
  zoop archive list | show ID [offset] | share ID | delete-video ID FILENAME | clear ID

Desktop · use the running app for unprefixed commands`;

type Target = 'peer' | 'here';
function folder(target: Target,space?:string) {
  const base =
    process.platform === 'win32' ? process.env.APPDATA : join(homedir(), 'Library', 'Application Support');
  if (!base || !['darwin', 'win32'].includes(process.platform)) throw Error('Zoop requires macOS or Windows.');
  return target==='peer'?spaceFolder(join(base,'Zoop CLI'),space):join(base,'Zoop CLI',target);
}

function terminal() {
  if (!process.stdin.isTTY || !process.stderr.isTTY) throw Error('Use an interactive terminal for this command.');
}
async function prompt(text: string) {
  terminal();
  process.stderr.write(text);
  const output = new Writable({
    write(_data, _enc, done) {
      done();
    },
  });
  const reader = createInterface({ input: process.stdin, output, terminal: true, historySize: 0 });
  const abort = new AbortController();
  reader.once('SIGINT', () => abort.abort());
  reader.once('close', () => abort.abort());
  try {
    return (await reader.question('', { signal: abort.signal })).trim();
  } finally {
    reader.close();
    process.stderr.write('\n');
  }
}

// Each target has its own private endpoint. Never fall back to a different
// session when a service exits. Keep one writer for each history directory.
async function exclusive(dir: string, run: () => Promise<void>) {
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  const file = join(dir, 'owner.lock');
  const lock = () => writeFileSync(file, String(process.pid), { flag: 'wx', mode: 0o600 });
  try {
    lock();
  } catch (e) {
    if ((e as NodeJS.ErrnoException).code !== 'EEXIST') throw e;
    const pid = Number(readFileSync(file, 'utf8'));
    if (!Number.isSafeInteger(pid) || pid <= 0) throw Error('CLI profile busy.');
    try {
      process.kill(pid, 0);
      throw Error('Already running. End the other Zoop CLI session first.');
    } catch (err) {
      if ((err as NodeJS.ErrnoException).code !== 'ESRCH') throw err;
    }
    if (readFileSync(file, 'utf8') !== String(pid)) throw Error('CLI profile busy.');
    rmSync(file);
    lock();
  }
  try {
    await run();
  } finally {
    rmSync(file, { force: true });
  }
}
async function foreground(
  dir: string,
  handler: IpcHandler,
  stop: () => void,
  until?: Promise<void>,
  limit?: number,
) {
  const server = new AgentIpcServer(dir, handler);
  let exit!: () => void;
  const ended = new Promise<void>((r) => {
    exit = r;
  });
  const timer = limit ? setTimeout(exit, limit) : undefined;
  const signals = ['SIGINT', 'SIGTERM', 'SIGHUP'] as const;
  for (const signal of signals) process.once(signal, exit);
  process.stdin.once('end', exit);
  process.stdin.resume();
  try {
    await server.start();
    await (until ? Promise.race([ended, until]) : ended);
  } finally {
    clearTimeout(timer);
    for (const signal of signals) process.off(signal, exit);
    process.stdin.off('end', exit);
    process.stdin.pause();
    server.stop();
    stop();
  }
}

async function joinPeer(space?:string) {
  const key = InviteKey.fromInvite(await prompt('Paste invite privately, then press Enter (hidden): '));
  const dir = folder('peer',space);
  if (process.env.PAIRKITE_PROFILE)
    throw Error(
      'Unset PAIRKITE_PROFILE to use the independent CLI profile. Put any custom network.json in ' + dir,
    );
  const config = loadNetworkConfig(join(dir, 'network.json'));
  if (!config.config) throw Error(config.error);
  await exclusive(dir, async () => {
    const history = new History(join(dir, 'history'));
    console.error('Connecting… Session summaries and requested media stay here until you clear them.');
    const link = connect(key, config.config!, console.error);
    const session = new PeerSession(link, key, history, console.error);
    await foreground(
      dir,
      (r) => session.handle(r as LocalRequest),
      () => session.stop(),
      session.done,
    );
    if (!session.approved) throw Error('No session started. Check the invite and connection.');
    console.error('Session ended.');
  });
}

async function local(raw?:string) {
  const site=raw===undefined?'':testSite(raw);
  const web=new WebLanes();
  const dir = folder('here');
  terminal();
  await exclusive(dir, async () => {
    let binDir: string;
    try {
      binDir = join(dirname(require.resolve('agent-desktop/package.json')), 'bin');
    } catch {
      throw Error('Install agent-desktop@1.4.1 alongside the CLI to use this computer.');
    }
    const files = locateNativeBinary({ platform: process.platform, arch: process.arch, binDir });
    for (const file of [files.binary, ...Object.values(files.env)]) {
      const expected = (pins.sha256 as Record<string, string>)[basename(file)];
      if (createHash('sha256').update(readFileSync(file)).digest('hex') !== expected)
        throw Error('Desktop engine checksum mismatch.');
    }
    await macAccess(files.binary, files.env);
    const grant = await prompt(
      (site?'Allow background Chrome on '+JSON.stringify(site)+' with control.\n':'')+
      'All processes in this account can see window text. Control also allows opening Chrome guest windows and typing, including in terminals.\nType view or control to allow 30 minutes (hidden), or Enter to cancel: ',
    );
    if (grant !== 'view' && grant !== 'control') throw Error('Local access cancelled.');
    const host = new HostSession({
      extra:async req=>{if(req.op!=='web')throw Error('Unsupported local action.');return web.run(req)},
      resetExtra:()=>web.stop(),
      createEngine: allowForeground => createEngine({ allowForeground, binary: files.binary, launchInstalled:async name=>guestSlot(name)?openGuest(name):'Only Chrome guest 1 through 4 available here.', confirmCommand: async () => false }),
      onActivity: (a) => console.error(a.outcome, JSON.stringify(a.summary)),
    });
    const desktop = new LocalDesktop(host, dir);
    host.start('Local CLI', { view: true, interact: grant === 'control', terminal: false });
    if(site&&grant==='control')web.enable(site);
    console.error('Local ' + grant + ' enabled. Try zoop here windows in another terminal. Ctrl+C ends access.');
    await foreground(
      dir,
      (r) => desktop.run(r as LocalRequest),
      () => {
        desktop.reset();
        host.end();
      },
      undefined,
      1800000,
    );
  });
}

/** The app macOS holds responsible for this terminal (Terminal, iTerm, VS Code, T3 Code...). */
function hostApp() {
  let pid = process.ppid;
  for (let i = 0; i < 30 && pid > 1; i++) {
    const [ppid, ...cmd] = execFileSync('/bin/ps', ['-o', 'ppid=,comm=', '-p', String(pid)], { encoding: 'utf8' }).trim().split(/\s+/);
    const app = /\/([^/]+)\.app\/Contents\//.exec(cmd.join(' '));
    if (app) return app[1];
    pid = Number(ppid);
  }
  return 'the terminal app';
}

/** zoop here acts through this terminal, so macOS asks about the terminal, not Zoop.
 * Check silently; when missing, open the exact page once and wait for the person here. */
async function macAccess(binary: string, extra: Record<string, string>) {
  if (process.platform !== 'darwin') return;
  const env = { ...process.env, ...extra };
  // A broken install is not a missing permission: report it instead of sending the owner to Settings.
  const granted = () => {
    let text: string;
    try { text = execFileSync(binary, ['status'], { env, encoding: 'utf8', timeout: 5000 }); }
    catch (e) { throw Error('The desktop engine could not run: ' + (e instanceof Error ? e.message : String(e)) + '. Reinstall the Zoop CLI.'); }
    const state = (JSON.parse(text) as { data?: { permissions?: { accessibility?: unknown } } }).data?.permissions?.accessibility;
    if (typeof state !== 'string') throw Error('The desktop engine did not report Accessibility. Reinstall the Zoop CLI.');
    return state === 'granted';
  };
  if (granted()) return;
  const app = hostApp();
  const major = Number(execFileSync('/usr/bin/sw_vers', ['-productVersion'], { encoding: 'utf8' }).split('.')[0]);
  const page = major >= 27 ? 'Device Control and Data Access' : 'Accessibility';
  try { execFileSync(binary, ['permissions', '--request'], { env, stdio: 'ignore', timeout: 5000 }); } catch { /* the page below still works */ }
  execFileSync('/usr/bin/open', ['x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility']);
  console.error(`macOS needs Accessibility for ${app} (zoop here works through it).
I opened System Settings → Privacy & Security → ${page}. Turn on ${app} there. Waiting up to 2 minutes...
Note: this lets every command run in ${app} control the screen. The Zoop app keeps this separate.`);
  for (const until = Date.now() + 120000; Date.now() < until; ) {
    await new Promise(r => setTimeout(r, 1000));
    if (granted()) return console.error(`${app} is allowed. Continuing.`);
  }
  throw Error(`${app} still lacks Accessibility. Turn it on in System Settings → Privacy & Security → ${page}, then run zoop here start again. If it is already on, quit and reopen ${app}. (PERMISSION_NEEDED)`);
}

async function archive(args: string[],space?:string) {
  const [action, id, value] = args;
  const dir = folder('peer',space);
  terminal();
  await exclusive(dir, async () => {
    const history = new History(join(dir, 'history'));
    if (action === 'list' && args.length === 1) return console.log(JSON.stringify(history.list(), null, 2));
    if (action === 'show' && id && args.length <= 3)
      return console.log(JSON.stringify(history.read(id, Number(value ?? 0)), null, 2));
    if (action === 'delete-video' && id && value && args.length === 3) {
      if (!/\.(webm|mp4)$/.test(value)) throw Error('Choose an MP4 or WebM from zoop archive show ID.');
      history.openFile(id, value);
      if ((await prompt(`Delete only ${value} from visit ${id}? Type delete (hidden): `)) !== 'delete')
        throw Error('Cancelled.');
      history.deleteRecording(id, value);
      return console.error('Recording deleted. Visit kept.');
    }
    if (action === 'clear' && id && args.length === 2) {
      if ((await prompt('Delete this session and all its media? Type delete (hidden): ')) !== 'delete')
        throw Error('Cancelled.');
      history.clear(id);
      return console.error('Cleared.');
    }
    if (action === 'share' && id && args.length === 2) {
      history.allow(id, true);
      console.error('One session shared with local agents for 30 minutes. Use zoop peer history. Ctrl+C revokes.');
      return foreground(
        dir,
        async (raw) => {
          const req = raw as LocalRequest;
          if (req.kind !== 'history') throw Error('History only. No remote session.');
          return history.forAgent(req.offset);
        },
        () => history.revoke(),
        undefined,
        1800000,
      );
    }
    throw Error(usage);
  });
}

function endpoint(target: Target,space?:string) {
  try {
    return readEndpoint(folder(target,space));
  } catch {
    throw Error(
      target === 'here'
        ? 'Start zoop here start in a terminal first.'
        : 'Run zoop join first. No desktop session was selected.',
    );
  }
}
export async function standaloneRun(target: 'peer' | 'here', args: string[],space?:string) {
  const req = parseCliArgs(args);
  if (req.kind === 'guide') return guideMarkdown();
  if (req.kind === 'device') throw Error('Choose one target per command.');
  const result = await callAgentIpc(endpoint(target,space), req);
  if (
    result &&
    typeof result === 'object' &&
    req.kind === 'engine' &&
    ['visual', 'snapshot'].includes(String(req.request.op))
  )
    Reflect.deleteProperty(result, 'jpeg');
  return result;
}

export async function standalone(args: string[], version: string,space?:string) {
  if(args[0]==='vm'&&!space)return machine(args.slice(1),prompt);
  if(args[0]==='space'&&!space){
    if(!args[1]||!['join','peer','watch','archive'].includes(args[2]))throw Error('Use space NAME join, peer, watch or archive.');
    folder('peer',args[1]);
    return standalone(args.slice(2),version,args[1]);
  }
  const [target, action] = args;
  if (target === 'join' && args.length === 1) return joinPeer(space);
  if (target === 'here' && action === 'start' && args.length<=3) return local(args[2]);
  if (target === 'archive') return archive(args.slice(1),space);
  if (target === 'watch' && args.length === 1) {
    terminal();
    const ep = endpoint('peer',space);
    const frame = (listen=false) => callAgentIpc(ep, { kind: 'watch',listen }, 6000);
    const state = (await callAgentIpc(ep, { kind: 'session' })) as {
      liveView?: boolean;
      screen?: string;
      grants?: { view?: boolean };
    };
    if (!state.liveView) throw Error('Connect to a host with Watch live support.');
    if (!state.grants?.view || !state.screen || state.screen === 'off')
      throw Error('Ask the owner to turn on Share screens.');
    const view = await viewer(frame);
    console.error('Open privately on this computer. Ctrl+C stops viewing.\n' + view.url);
    process.once('SIGINT', view.stop);
    try {
      await view.done;
    } finally {
      process.off('SIGINT', view.stop);
      view.stop();
    }
    return;
  }
  if ((target === 'peer' || target === 'here') && action) {
    if (action === 'mcp' && args.length === 2) {
      let selected: string | undefined;
      return serveStdio(
        async (req) => {
          const ep = endpoint(target,space);
          if (req.kind === 'session') selected = ep.token;
          if (req.kind === 'engine' && selected !== ep.token)
            throw Error('Check session before working on this target.');
          return callAgentIpc(ep, req);
        },
        version,
        process.stdin,
        process.stdout,
        target,
      );
    }
    const value = await standaloneRun(target, args.slice(1),space);
    console.log(typeof value === 'string' ? value : JSON.stringify(value, null, 2));
    return;
  }
  throw Error(usage);
}
