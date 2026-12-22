// Keep explicit CLI-only targets separate from the installed desktop bridge.
import { standalone, standaloneRun, usage } from '../standalone/commands';
import { homedir } from 'node:os';
import { existsSync, lstatSync, statSync } from 'node:fs';
import { join, isAbsolute } from 'node:path';
import { spawn } from 'node:child_process';
import { readEndpoint, callAgentIpc, IpcUnavailableError } from '../main/agentIpc';
import { legacyProfileDir } from '../main/profile';
import { installSkill } from './skill';
import { parseCliArgs, CLI_USAGE, type DeviceRequest } from './cli';
import { serveStdio } from './mcpServer';
import { guideMarkdown } from './guide';
import { compactResult, rawJson } from './compact';
import type { LocalRequest } from './tools';
import { version } from '../../package.json';

const win = process.platform === 'win32';
const root = win ? process.env.APPDATA : join(homedir(), 'Library', 'Application Support');
const download = 'https://github.com/shubham909090/Zoop/releases';
const appPaths = win
  ? [
      process.env.LOCALAPPDATA && join(process.env.LOCALAPPDATA, 'Programs', 'Zoop', 'zoop.exe'),
      process.env.LOCALAPPDATA && join(process.env.LOCALAPPDATA, 'Programs', 'Zoop Lab', 'zoop.exe'),
      process.env.LOCALAPPDATA && join(process.env.LOCALAPPDATA, 'Programs', 'windowharbor', 'Pairkite.exe'),
      process.env.ProgramFiles && join(process.env.ProgramFiles, 'Pairkite', 'Pairkite.exe'),
    ]
  : ['/Applications/Zoop.app', join(homedir(), 'Applications', 'Zoop.app'), '/Applications/Zoop Lab.app', '/Applications/Pairkite.app', join(homedir(), 'Applications', 'Pairkite.app')];
const found = appPaths.filter((p): p is string => !!p && isAbsolute(p) && existsSync(p));
// Zoop Lab is the same app under its old name (one profile): a leftover copy is not a second install.
const installed = found.some((p) => /[\\/]Zoop(\.app|[\\/]zoop\.exe)$/.test(p)) ? found.filter((p) => !p.includes('Zoop Lab')) : found;
const app = installed.length === 1 ? installed[0] : undefined;
function profile() {
  const override = process.env.PAIRKITE_PROFILE;
  if (override) {
    if (!isAbsolute(override)) throw Error('PAIRKITE_PROFILE must be an absolute folder path.');
    return override;
  }
  if (!root || (!win && process.platform !== 'darwin')) throw Error('Use Zoop on Windows or macOS.');
  const active = ['Zoop', 'Zoop Lab', 'Pairkite', 'WindowHarbor']
    .map((name) => join(root, name))
    .filter(
      (dir) =>
        lstatSync(dir, { throwIfNoEntry: false })?.isDirectory() && existsSync(join(dir, 'agent-endpoint.json')),
    );
  if (active.length > 1) throw Error('Multiple profiles found. Select PAIRKITE_PROFILE explicitly.');
  if (active.length === 1) return active[0];
  const userData = join(root, 'Pairkite');
  return (
    legacyProfileDir({
      platform: process.platform,
      appData: root,
      userData,
      explicit: false,
      isDirectory: (p) => lstatSync(p, { throwIfNoEntry: false })?.isDirectory() === true,
      isFile: (p) => statSync(p, { throwIfNoEntry: false })?.isFile() === true,
    }) ?? userData
  );
}
/** Starts the installed app. In the background it opens no window; a local agent only sees the top bar. */
async function launch(background: boolean) {
  if (installed.length > 1) throw Error('Multiple desktop installations found. Open the intended app manually.');
  if (!app) throw Error('Install Zoop first. ' + download);
  if (process.env.PAIRKITE_PROFILE) throw Error('Open the selected profile manually.');
  const args = win
    ? background ? ['--background'] : []
    : background ? ['-g', '-a', app, '--args', '--background'] : [app];
  const child = spawn(win ? app : '/usr/bin/open', args, { stdio: 'ignore', detached: true });
  await new Promise<void>((resolve, reject) => {
    child.once('error', reject);
    child.once('spawn', () => {
      child.unref();
      resolve();
    });
  });
}
export async function call(request: LocalRequest | DeviceRequest) {
  try {
    return await callAgentIpc(readEndpoint(profile()), request);
  } catch (error) {
    // Local work starts the app quietly when it is closed. Nothing was sent before this point.
    if (request.kind === 'device' && request.action !== 'stop' && error instanceof IpcUnavailableError && app && !process.env.PAIRKITE_PROFILE) {
      // Hidden: a Mac reopens it from the Dock, Windows from the tray icon.
      await launch(true);
      for (const until = Date.now() + 20000; Date.now() < until; ) {
        await new Promise((r) => setTimeout(r, 300));
        try {
          return await callAgentIpc(readEndpoint(profile()), request);
        } catch (retry) {
          if (!(retry instanceof IpcUnavailableError)) throw retry;
        }
      }
    }
    if (request.kind === 'device' && error instanceof IpcUnavailableError)
      throw Error(
        'Open Zoop 0.6 or later on this computer first. ' +
          (app && !process.env.PAIRKITE_PROFILE ? 'Run zoop open.' : 'Check your installed app and profile.'),
      );
    throw error;
  }
}
export async function run(...args: string[]) {
  if(args[0]==='space'){
    if(!args[1]||args[2]!=='peer')throw Error('Use space NAME peer COMMAND.');
    return standaloneRun('peer',args.slice(3),args[1]);
  }
  if (args[0] === 'peer' || args[0] === 'here') return standaloneRun(args[0], args.slice(1));
  const req = parseCliArgs(args);
  if (req.kind === 'guide') return guideMarkdown();
  const data = await call(req);
  // An older Zoop app ignores waitSeconds and answers one plain read.
  const inner = req.kind === 'device' && req.action === 'run' ? req.command : req;
  if (inner.kind === 'engine' && inner.request.waitSeconds !== undefined && data && typeof data === 'object' &&
      typeof (data as { found?: unknown }).found !== 'boolean' && (data as { ok?: unknown }).ok !== false)
    throw Error('This Zoop app is too old to wait. Update Zoop, then try again.');
  if (
    req.kind === 'engine' &&
    ['visual', 'snapshot'].includes(String(req.request.op)) &&
    data &&
    typeof data === 'object'
  )
    Reflect.deleteProperty(data, 'jpeg');
  return data;
}
async function main(args: string[]) {
  // A leading --json keeps snapshot controls as raw objects (for scripts).
  if (args[0] === '--json') {
    process.env.ZOOP_JSON = '1';
    args = args.slice(1);
  }
  const command = args[0];
  if (['space','vm','join', 'watch', 'here', 'peer', 'archive'].includes(command)) return standalone(args, version);
  if (command === 'skill') {
    if (args[1] !== 'install' || args.length > 3) throw Error('Use zoop skill install [codex|claude|agents]');
    return console.log(installSkill(args[2]));
  }
  if (!command || ['help', '--help', '-h'].includes(command)) {
    console.log(
      'zoop ' +
        version +
        '   ·   macOS / Windows\n\n' +
        usage +
        '\n  zoop skill install [codex|claude|agents]  Install the optional local and remote guide\n  zoop doctor     Check setup and connection\n  zoop open       Open the installed app\n  zoop mcp        Start the agent bridge\n\n' +
        CLI_USAGE.replaceAll('--cli ', 'zoop ').replace('--mcp ', 'zoop mcp '),
    );
    return;
  }
  if (command === '--version') return console.log(version);
  if (command === 'mcp' || command === '--mcp') return serveStdio(call, version, process.stdin, process.stdout);
  if (command === 'doctor') {
    try {
      const session = await run('session');
      console.log(JSON.stringify({ version, app, running: true, session }, null, 2));
    } catch (e) {
      console.log(
        JSON.stringify(
          { version, app: app ?? null, running: false, reason: String(e), next: app ? 'zoop open' : download },
          null,
          2,
        ),
      );
      process.exitCode = 1;
    }
    return;
  }
  if (command === 'open') return launch(false);
  const result = await run(...args);
  console.log(typeof result === 'string' ? result : JSON.stringify(rawJson() ? result : compactResult(result), null, 2));
}
if (require.main === module)
  void main(process.argv.slice(2)).catch((e) => {
    // Agents parse stdout as JSON: errors are JSON too, with a stable code.
    const error = errorJson(e instanceof Error ? e.message : String(e));
    console.log(JSON.stringify(rawJson() ? error : compactResult(error), null, 2));
    process.exitCode = 1;
  });
export function errorJson(text: string) {
  const [message, ...rest] = text.split('\n\n');
  // Structured errors (candidates, delivery state) pass through whole.
  try {
    const e = JSON.parse(message) as { code?: unknown; ok?: unknown; error?: { code?: unknown } } | null;
    if (e && typeof e === 'object' && typeof e.code === 'string') return { ok: false, error: e };
    if (e && typeof e === 'object' && e.ok === false) {
      // Delivery state and completed steps pass through, always with a code.
      if (typeof e.error?.code === 'string') return e;
      const r = e as { error?: { message?: unknown }; observed?: unknown };
      const text = typeof r.error?.message === 'string' ? r.error.message : typeof r.observed === 'string' ? r.observed : 'Stopped';
      const code = /\(([A-Z][A-Z_]+)\)\s*$/.exec(text)?.[1] ?? 'STOPPED';
      return { ...e, error: { code, message: text } };
    }
  } catch { /* prose */ }
  const code = /\(([A-Z][A-Z_]+)\)\s*$/.exec(message)?.[1] ?? 'FAILED';
  return { ok: false, error: { code, message: message.trim() }, ...(rest.length ? { help: 'zoop help' } : {}) };
}
