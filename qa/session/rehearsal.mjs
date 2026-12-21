#!/usr/bin/env node
// Pairkite two-instance session rehearsal (dev-only, localhost-only). See README.md.
//
// REAL:      two Electron instances of the built app (dist/), each with its own throwaway --user-data-dir;
//            PeerJS signaling + WebRTC data channel through a local PeerServer and a loopback TURN relay;
//            invite, verification codes, approval, grants, revoke and stop through the app's own UI;
//            the helper's agent entry points (`--cli`, `--mcp`) over the app's private local IPC;
//            the native engine's read-only `status`; one harmless shell command (prints a fixed marker) run by the host.
// The test drives the real command window, accepting only its fixed printable marker.
// Optional stop variants simulate lifecycle events in the test instance.
// OPTIONAL:  on disposable Windows CI or explicitly on a Mac, drive the native fixture by pid and random title.
// NEVER:     any non-loopback network request,
//            the user's real profile, home folder or keychain.
//
// Exit codes: 0 PASS, 1 FAIL, 2 UNAVAILABLE (prerequisite missing; nothing tested).

import { isolateRelay } from './outage.mjs';
import { localRelay } from './coturn.mjs';
import { observeRoute, verifyRoute } from './route.mjs';
import { launchCompanion } from '../native/companion.mjs';
import { fixtureTarget, verifyFixtureTitle } from '../native/target.mjs';
import { _electron, chromium } from 'playwright-core';
import { PeerServer } from 'peer';
import Turn from 'node-turn';
import assert from 'node:assert/strict';
import { execFile, spawn } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import dgram from 'node:dgram';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import {pathToFileURL} from 'node:url';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const VERBOSE = process.env.TD_QA_VERBOSE === '1';
const SHOTS = process.env.TD_QA_SHOTS ? path.resolve(process.env.TD_QA_SHOTS) : undefined;
// Reuse the lock rehearsal to cover a temporary helper profile with spaces.
const trial = process.env.TD_QA_STOP === 'lock-screen';
const TOTAL_MS = Number(process.env.TD_QA_TIMEOUT_MS) || 180_000;
const APPROVED = process.platform === 'win32' ? "[Console]::Write('QA-approved')" : 'printf QA-approved';
const DENIED = process.platform === 'win32' ? "[Console]::Write('QA-denied')" : 'printf QA-denied';
const NATIVE_PLATFORM = { darwin: /^macos$/, win32: /^win/i }[process.platform]; // agent-desktop `status` platform field

const log = (m) => console.log(`[session] ${m}`);
const pass = (m) => console.log(`[session] PASS ${m}`);
const clip = (s, n = 200) => String(s ?? '').replace(/\s+/g, ' ').slice(0, n);
class Unavailable extends Error {}

// ---------------------------------------------------------------- preflight
// Use the development runtime. Packaged apps deliberately disable the Node inspector Playwright needs.
let exe;
let appArgs;
function preflight() {
  if (!NATIVE_PLATFORM) throw new Unavailable(`native status is only rehearsed on macOS and Windows (this is ${process.platform})`);
  if (process.env.TD_QA_APP_EXE) throw new Unavailable('Use the dev runtime. Packaged builds disable inspection.');
  if (!existsSync(path.join(REPO, 'dist', 'main.js'))) throw new Unavailable('dist/main.js missing: run `npm run build` in the repo root first');
  try {
    exe = createRequire(path.join(REPO, 'package.json'))('electron');
  } catch {
    throw new Unavailable('electron not installed: run `npm ci` in the repo root first');
  }
  appArgs = ['.'];
}

// ---------------------------------------------------------------- resources (all cleaned up in finish())
const cleanup = [];
const children = new Set();
// Short root: macOS Unix socket paths for the app's agent IPC must stay under ~100 bytes.
const root = mkdtempSync(path.join(process.platform === 'win32' ? os.tmpdir() : '/tmp', 'td-session-'));
const home = path.join(root, 'home');
mkdirSync(home);
cleanup.push(() => rmSync(root, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 }));

// Child env: no inherited Node/Electron overrides, a throwaway HOME (the host runs the shell command there).
const childEnv = { ...process.env, HOME: home, USERPROFILE: home, ZOOP_JSON: '1' };
for (const k of ['ELECTRON_RUN_AS_NODE', 'NODE_OPTIONS', 'ELECTRON_ENABLE_LOGGING']) delete childEnv[k];
childEnv.CODEX_HOME = path.join(home, '.codex');
childEnv.CLAUDE_CONFIG_DIR = path.join(home, '.claude');
const chromiumFlags = ['--disable-background-networking', '--use-mock-keychain', '--no-first-run', '--disable-component-update'];

const freeUdpPort = () =>
  new Promise((resolve, reject) => {
    const s = dgram.createSocket('udp4');
    s.once('error', reject);
    s.bind(0, '127.0.0.1', () => {
      const { port } = s.address();
      s.close(() => resolve(port));
    });
  });

const withTimeout = (promise, ms, what) => {
  let t;
  return Promise.race([promise, new Promise((_, rej) => (t = setTimeout(() => rej(new Error(`timeout: ${what}`)), ms)))]).finally(() =>
    clearTimeout(t),
  );
};

async function eventually(what, fn, ms = 6000) {
  const end = Date.now() + ms;
  for (;;) {
    try {
      return await fn();
    } catch (error) {
      if (Date.now() > end) throw new Error(`${what}: ${error.message}`);
      await new Promise((r) => setTimeout(r, 250));
    }
  }
}

// ---------------------------------------------------------------- local network: PeerServer + loopback TURN
const route = process.env.PAIRKITE_QA_COTURN;
const outage = process.env.PAIRKITE_QA_OUTAGE === '1';
let testRelay;
async function startNetwork() {
  let turnPort;
  do { turnPort = await freeUdpPort(); } while (turnPort >= 49160 && turnPort <= 49223);
  let iceServers;
  if (route && outage) throw new Error('Outage tests require the built-in loopback relay');
  if (route) {
    iceServers = await localRelay(root, turnPort, route, cleanup);
  } else {
    const credential = randomBytes(20).toString('hex');
    const turn = new Turn({
      listeningIps: ['127.0.0.1'],
      relayIps: ['127.0.0.1'],
      listeningPort: turnPort,
      authMech: 'long-term',
      credentials: { qa: credential },
      debugLevel: VERBOSE ? 'INFO' : 'ERROR',
    });
    turn.start();
    testRelay = turn;
    cleanup.push(() => turn.stop());
    iceServers = [{ urls: `turn:127.0.0.1:${turnPort}?transport=udp`, username: 'qa', credential }];
  }
  const peer = await withTimeout(
    new Promise((resolve) => PeerServer({ host: '127.0.0.1', port: 0, path: '/', allow_discovery: false, key: 'peerjs' }, resolve)),
    5000,
    'local PeerServer',
  );
  cleanup.push(() => withTimeout(new Promise((r) => peer.close(r)), 2000, 'PeerServer close').catch(() => {}));
  const peerPort = peer.address().port;
  log(`local signaling 127.0.0.1:${peerPort}, loopback TURN ${route || "auto"} 127.0.0.1:${turnPort}`);
  return {
    peerServer: { host: '127.0.0.1', port: peerPort, path: '/', secure: false, key: 'peerjs' },
    iceServers,
  };
}

// ---------------------------------------------------------------- app instances
const apps = [];
const processes = new Map();

async function launch(role, network) {
  const dir = path.join(root, trial && role === 'helper' ? 'pk-trial-QA helper' : role);
  mkdirSync(dir, { recursive: true, mode: 0o700 });
  writeFileSync(path.join(dir, 'network.json'), JSON.stringify(network));
  const app = await _electron.launch({
    executablePath: exe,
    args: [...appArgs, `--user-data-dir=${dir}`, ...chromiumFlags],
    cwd: REPO,
    env: childEnv,
    timeout: 20_000,
  });
  apps.push(app);
  processes.set(app, app.process());
  app.process().stderr?.on('data', (d) => VERBOSE && process.stderr.write(`[${role}:stderr] ${clip(d, 300)}\n`));

  // Guard 1: any non-loopback request from this instance is cancelled and fails the run.
  // Guard 2: deny any unrelated OS dialog. The real command window is driven below.
  await app.evaluate(
    ({ session, dialog, clipboard }) => {
      globalThis.__qa = { blocked: [], prompts: [], copied: [] };
      // Never change the person's clipboard. Capture only writes from the temporary app.
      clipboard.writeText = text => { globalThis.__qa.copied.push(text); };
      session.defaultSession.webRequest.onBeforeRequest((details, callback) => {
        const u = new URL(details.url);
        const loopback = ['127.0.0.1', 'localhost', '[::1]'].includes(u.hostname);
        const ok = ['file:', 'devtools:', 'data:', 'blob:'].includes(u.protocol) || loopback;
        if (!ok) globalThis.__qa.blocked.push(details.url.slice(0, 120));
        callback({ cancel: !ok });
      });
      const answer = (opts) => {
        globalThis.__qa.prompts.push({ title: opts?.title });
        return 0;
      };
      dialog.showMessageBox = async (...a) => ({ response: answer(a.at(-1)), checkboxChecked: false });
      dialog.showMessageBoxSync = (...a) => answer(a.at(-1));
      dialog.showErrorBox = (title, content) => globalThis.__qa.prompts.push({ command: `error: ${title} ${content}`, run: false });
    },
  );

  const page = await app.firstWindow();
  page.setDefaultTimeout(8000);
  page.on('pageerror', (e) => console.log(`[${role}:pageerror] ${clip(e.message)}`));
  page.on('console', (m) => {
    if (VERBOSE || m.text().startsWith('[route] ICE ') || m.type() === 'error' || m.type() === 'warning') console.log(`[${role}:${m.type()}] ${clip(m.text().replace(/td[0-9a-f]{32}/gi, '[peer]'))}`);
  });
  await page.locator('#choose-host').waitFor();
  const cfg = await page.evaluate(() => window.harbor.config());
  assert.equal(cfg.network.peerServer.port, network.peerServer.port, `${role} did not load the local network.json`);
  if (route || outage || process.env.WH_QA_PAIRED_UI === '1') await observeRoute(page, Boolean(outage || (route && route !== 'direct')));
  return { role, app, page, dir };
}

const qaState = (inst) => inst.app.evaluate(() => globalThis.__qa);
const shot = async (page, name) => SHOTS && page.screenshot({ path: path.join(SHOTS, `${name}.png`), scale: 'css', animations: 'disabled' }).catch(() => {});

// ---------------------------------------------------------------- helper-side agent entry points
function runChild(args, { input, timeoutMs = 10_000 } = {}) {
  return new Promise((resolve, reject) => {
    const child = execFile(exe, [...appArgs, ...args], { cwd: REPO, env: childEnv, timeout: timeoutMs, killSignal: 'SIGKILL' }, (err, stdout, stderr) =>
      err ? reject(new Error(stderr || ('Child exited without diagnostics (exit=' + err.code +
        ', signal=' + (err.signal || 'none') + ', killed=' + err.killed +
        ', stdout bytes=' + Buffer.byteLength(stdout || '') + ')'))) : resolve(stdout),
    );
    children.add(child);
    child.on('exit', () => children.delete(child));
    if (input) child.stdin.end(input);
  });
}

const cli = async (inst, ...cmd) => JSON.parse(await runChild([`--user-data-dir=${inst.dir}`, '--cli', ...cmd]));
async function cliFails(inst, pattern, ...cmd) {
  const out = await cli(inst, ...cmd).then(
    (r) => ({ ok: true, r }),
    (e) => ({ ok: false, e }),
  );
  assert.equal(out.ok, false, `--cli ${cmd.join(' ')} unexpectedly succeeded: ${clip(JSON.stringify(out.r))}`);
  assert.match(out.e.message, pattern);
  return out.e.message;
}

// One short-lived `--mcp` process: sends each JSON-RPC call, matches replies by id, killed on timeout.
async function mcp(inst, calls, timeoutMs = 10_000, entry, exercise) {
  const child = spawn(entry?.command ?? exe, entry?.args ?? [...appArgs, `--user-data-dir=${inst.dir}`, '--mcp'], { cwd: REPO, env: childEnv, stdio: ['pipe', 'pipe', 'pipe'] });
  children.add(child);
  child.on('exit', () => children.delete(child));
  let diagnostic = '';
  child.stderr.on('data', (d) => {
    diagnostic = (diagnostic + d).slice(-350);
    if (VERBOSE) process.stderr.write(`[mcp:stderr] ${clip(d)}\n`);
  });
  const timer = setTimeout(() => child.kill('SIGKILL'), timeoutMs);
  const replies = new Map();
  const rl = createInterface({ input: child.stdout });
  const waiters = new Map();
  rl.on('line', (line) => {
    try {
      const msg = JSON.parse(line);
      replies.set(msg.id, msg);
      waiters.get(msg.id)?.();
    } catch {
      /* not JSON-RPC; ignore */
    }
  });
  const exited = new Promise((_, rej) => child.on('close', (c, s) => rej(new Error(`mcp exited early (${c ?? s}) after ${replies.size} replies (stderr: ${clip(diagnostic) || 'none'})`))));
  exited.catch(() => {});
  try {
    const results = [];
    let seq=0;
    async function rpc(method,params) {
      const id = ++seq;
      const got = new Promise((r) => waiters.set(id, r));
      child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
      await Promise.race([got, exited]);
      const msg = replies.get(id);
      assert.ok(msg.result, `mcp ${method} returned no result: ${clip(JSON.stringify(msg))}`);
      replies.delete(id);
      waiters.delete(id);
      return msg.result;
    }
    for (const [method,params] of calls) results.push(await rpc(method,params));
    if (exercise) await exercise(async (name,args={})=>{
      const r=await rpc('tools/call',{name,arguments:args});
      assert.ok(!r.isError, name+' failed: '+clip(r.content?.[0]?.text));
      return toolJson(r);
    });
    return results;
  } finally {
    clearTimeout(timer);
    rl.close();
    child.stdin.end();
    setTimeout(() => child.exitCode == null && child.kill('SIGKILL'), 2000).unref();
  }
}
const toolJson = (r) => JSON.parse(r.content[0].text);
const mcpCalls = [
  ['initialize', { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'td-qa', version: '0' } }],
  ['tools/list', {}],
  ['tools/call', { name: 'remote_session', arguments: {} }],
  ['tools/call', { name: 'remote_status', arguments: {} }],
];

// Only act on a window with the exact nonce and pid we started.
// Test the whole helper MCP -> WebRTC -> host -> native accessibility path, including live withdrawal.
async function pairedDesktop(host, helper) {
  if (process.platform === 'darwin') {
    assert.equal(process.env.WH_QA_PAIRED_UI, 'mac-fixture');
  } else {
    assert.equal(process.platform, 'win32');
    assert.equal(process.env.GITHUB_ACTIONS, 'true');
    assert.equal(process.env.RUNNER_ENVIRONMENT, 'github-hosted');
  }
  await host.page.check('#a-interact');
  await eventually('interact grant', async () => assert.equal((await cli(helper, 'session')).grants.interact, true));
  const nonce = randomBytes(8).toString('hex');
  // The two QA apps can retain focus on macOS. Minimize only their main
  // windows so the fixture can establish its foreground baseline first.
  async function setWorkspacesMinimized(minimize) {
    if (process.platform !== 'darwin') return;
    for (const instance of [helper, host]) {
      await withTimeout(instance.app.evaluate(async ({ BrowserWindow }, minimize) => {
        const window = BrowserWindow.getAllWindows().find(w => w.webContents.getURL().endsWith('/index.html'));
        if (window.isMinimized() === minimize) return;
        await new Promise(resolve => {
          window.once(minimize ? 'minimize' : 'restore', () => resolve());
          if (minimize) window.minimize();
          else window.restore();
        });
      }, minimize), 5000, 'test window transition');
    }
    assert.equal(await host.app.evaluate(({ BrowserWindow }) =>
      BrowserWindow.getAllWindows().some(w => w.webContents.getURL().endsWith('/banner.html') && w.isVisible() && !w.isMinimized())
    ), true, 'sharing strip must stay visible');
  }
  await setWorkspacesMinimized(true);
  const other = await launchCompanion(root, nonce, childEnv, children, withTimeout);
  const fixture = spawn(exe, [path.join(REPO, 'qa/native/fixture/main.cjs'), '--qa-nonce=' + nonce,
    '--user-data-dir=' + path.join(root, 'fixture')], { env: childEnv, stdio: ['pipe', 'pipe', 'inherit'] });
  children.add(fixture);
  fixture.once('exit', () => children.delete(fixture));
  fixture.stdin.on('error', () => {});
  const lines = createInterface({ input: fixture.stdout });
  const stream = lines[Symbol.asyncIterator]();
  async function receive(type) {
    for (;;) {
      const { value, done } = await withTimeout(stream.next(),8000,'fixture reply '+type);
      assert.equal(done, false, 'fixture exited');
      let reply;
      try { reply = JSON.parse(value); } catch { continue; }
      if (reply.type === type) return reply;
    }
  }
  async function call(name, args = {}, denied = false) {
    log('fixture ' + name);
    const [, result] = await mcp(helper, [mcpCalls[0], ['tools/call', { name, arguments: args }]], 35000);
    if (denied) {
      assert.equal(result.isError, true, name + ' succeeded after revocation');
      assert.match(result.content[0].text, /allowed|permission/i);
      return;
    }
    assert.ok(!result.isError, name + ' failed: ' + clip(result.content?.[0]?.text));
    if(name==='remote_visual' && args.action==='photo'){
      const image=result.content[1];
      assert.equal(image?.type,'image');
      assert.equal(Buffer.from(image.data,'base64').toString('hex',0,3),'ffd8ff');
    }
    return toolJson(result);
  }
  async function checkState() {
    fixture.stdin.write('{"type":"state","id":1}\n');
    const { state } = await withTimeout(receive('state'), 3000, 'fixture state');
    assert.equal(state.clicks, 1);
    assert.equal(state.status, 'applied:' + nonce);
    assert.equal(state.focusEvents.support, 0);
    assert.equal(state.pageFocusEvents, 0, 'target document received focus after startup');
    assert.equal(state.hasFocus, false);
    return state;
  }
  try {
    const ready = await withTimeout(receive('ready'), 15000, 'fixture ready');
    assert.equal(ready.pid, fixture.pid);
    const { windows } = await call('remote_windows');
    assert.ok(!windows.some(w => w.pid === host.app.process().pid), 'host approval UI visible to helper');
    const title = 'Pairkite QA Fixture ' + nonce;
    const target = fixtureTarget(windows, fixture.pid, title);
    const companion = windows.find(w => w.pid === other.pid && w.title === other.title);
    assert.ok(companion, 'native companion is missing from the window list');
    assert.notEqual(target.app, companion.app);
    const grouped = await call('remote_windows', { title: nonce, group: true });
    assert.ok(grouped.apps.some(a => a.windows.some(w => w.windowId === companion.windowId)));
    if (windows.filter(w => w.title.includes(nonce)).length > 1) {
      // A partial title must never silently pick the first match.
      const [, ambiguous] = await mcp(helper, [mcpCalls[0], ['tools/call', {
        name: 'remote_snapshot', arguments: { title: nonce },
      }]]);
      assert.equal(ambiguous.isError, true);
      const choice = toolJson(ambiguous);
      assert.equal(choice.error.code, 'AMBIGUOUS_WINDOW');
      assert.ok(choice.candidates.some(w => w.windowId === companion.windowId));
    }
    const targeted = await cli(helper, 'snapshot', '--title', other.title, '--interactive', '--query', 'QA Confirm');
    assert.equal(targeted.windowId, companion.windowId);
    assert.equal(targeted.controls.length, 1);
    assert.equal(targeted.controls[0].name, 'QA Confirm');
    const { snapshots } = await call('remote_snapshot', { windowIds: [target.windowId, companion.windowId] });
    assert.deepEqual(snapshots.map(s => s.windowId), [target.windowId, companion.windowId]);
    const { controls } = snapshots[0];
    verifyFixtureTitle(target, title, controls);
    const field = controls.find(c => c.ref && c.name === 'QA Name' && /field|edit|text/i.test(c.role));
    const confirm = snapshots[1].controls.find(c => c.ref && c.name === 'QA Confirm');
    assert.ok(field && confirm, 'both processes must supply real actionable refs');
    // Separate agent processes issue actions against two apps at the same time.
    const [edited, confirmed] = await Promise.all([
      call('remote_set_value', { ref: field.ref, text: nonce, verify: true }),
      cli(helper, 'click', '--expect', 'Applied 1', confirm.ref),
    ]);
    assert.equal(edited.snapshot?.windowId, target.windowId);
    const button = edited.snapshot.controls.find(c => c.ref && c.name === 'QA Apply' && /button/i.test(c.role));
    assert.ok(button, 'missing refreshed Apply ref');
    assert.equal(confirmed.snapshot?.windowId, companion.windowId);
    assert.equal(confirmed.verified, true);
    other.assertClickedOnce();
    await call('remote_click', { ref: button.ref });
    await eventually('background action', async () => assert.equal((await checkState()).focused, 'decoy'));
    other.assertClickedOnce();
    pass('two apps, one multi-window read, concurrent MCP/CLI actions and fresh verification without focus');
    await setWorkspacesMinimized(false);
    if(process.platform==='win32' && process.env.PAIRKITE_QA_START==='1'){
      // Screen capture is only exercised on a disposable hosted desktop.
      assert.equal(process.env.RUNNER_ENVIRONMENT, 'github-hosted');
      await cliFails(helper,/Share screens/i,'photo');
      await host.page.check('#a-share');
      await eventually('window shared',async()=>{
        const status=await host.page.textContent('#pick-status');
        assert.ok(status.startsWith('Sharing'),status.slice(0,60));
      });
      await cliFails(helper,/Allow recording/i,'record','start');
      assert.equal((await cli(helper,'session')).screen,'sharing');
      await host.page.check('#a-video');
      await eventually('recording consent reaches helper',async()=>assert.equal((await cli(helper,'session')).screen,'recording-allowed'));
      const recording=await cli(helper,'record','start');
      assert.equal(recording.recording,true);
      await host.page.getByText('Recording · Turn off to stop',{exact:true}).waitFor();
      fixture.stdin.write('{"type":"focusDecoy"}\n');
      await receive('focused');
      // The OS can still be animating the restored window. Wait for the
      // focused fixture before the single attempt to send any input.
      await eventually('fixture in front',async()=>{
        const state=await call('remote_windows',{title:ready.decoyTitle});
        assert.ok(state.windows.some(w=>w.focused && w.pid===fixture.pid));
      });
      const photo=await call('remote_visual',{action:'photo'});
      const verifyVideo=file=>{
        assert.ok(/Pairkite-[a-f0-9-]+\.(mp4|webm)$/.test(file));
        const bytes=readFileSync(file);
        if(file.endsWith('.mp4'))assert.equal(bytes.toString('latin1',4,8),'ftyp');
        else assert.equal(bytes.toString('hex',0,4),'1a45dfa3');
      };
      assert.equal(photo.path,undefined,'MCP photo should return inline');
      assert.ok(photo.width>50 && photo.height>50);
      const targetPoint={action:'point',text:'Pairkite QA 42',frame:photo.frame,x:Math.floor(photo.width/2),y:Math.floor(photo.height/2)};
      await call('remote_visual',targetPoint);
      const verifyTyped=async()=>{
        fixture.stdin.write('{"type":"pointCount"}\n');
        assert.equal((await receive('pointCount')).value,'1');
        fixture.stdin.write('{"type":"pointText"}\n');
        assert.equal((await receive('pointText')).value,'Pairkite QA 42');
      };
      // SendInput queues events. Chrome can still be processing the line when
      // the native helper exits. Only reread the fixture, never send twice.
      await eventually('complete input delivered once',verifyTyped,3000);
      await cliFails(helper,/fresh photo/i,'point',photo.frame,String(targetPoint.x),String(targetPoint.y));
      const fresh=await call('remote_visual',{action:'photo'});
      fixture.stdin.write('{"type":"moveFocus"}\n');
      assert.equal((await receive('frontChanged')).value,true);
      await cliFails(helper,/front|target changed|focus/i,'point',fresh.frame,String(targetPoint.x),String(targetPoint.y),'must not arrive');
      await verifyTyped();
      fixture.stdin.write('{"type":"frontText"}\n');
      assert.equal((await receive('frontText')).value,'');
      pass('changing foreground between photo and action blocks physical input');
      await eventually('video flows while other actions run',async()=>{
        const status=await call('remote_visual',{action:'record-status'});
        assert.ok(status.recording && status.bytes>0);
      });
      const beforeHold=await call('remote_visual',{action:'record-status'});
      await host.page.click('#active-control');
      await eventually('capture paused for owner',async()=>assert.equal((await cli(helper,'session')).stage,'owner-control'));
      await cliFails(helper,/owner has control/i,'photo');
      await host.page.click('#active-control');
      await eventually('recording resumes without asking again',async()=>{
        assert.equal((await cli(helper,'session')).screen,'recording');
        const resumed=await call('remote_visual',{action:'record-status'});
        assert.ok(resumed.recording && resumed.bytes>beforeHold.bytes);
      });
      const movie=await call('remote_visual',{action:'record-stop'});
      assert.equal(movie.interrupted,false);
      verifyVideo(movie.path);
      await eventually('stop keeps consent',async()=>assert.equal((await cli(helper,'session')).screen,'recording-allowed'));
      assert.equal(await host.page.isChecked('#a-video'),true);
      await cli(helper,'record','start');
      await eventually('second recording',async()=>assert.ok((await cli(helper,'record','status')).bytes>0));
      const secondMovie=await cli(helper,'record','stop');
      assert.equal(secondMovie.interrupted,false);
      assert.notEqual(secondMovie.path,movie.path);
      verifyVideo(secondMovie.path);
      await host.page.uncheck('#a-video');
      await eventually('recording revoked',async()=>assert.equal((await cli(helper,'session')).screen,'sharing'));
      await cliFails(helper,/Allow recording/i,'record','start');
      pass('background video, screenshots, visual typing, session recording consent and revocation');
      const clip=await call('remote_visual',{action:'clip',seconds:2});
      verifyVideo(clip.path);
      await host.page.uncheck('#a-share');
      await cliFails(helper,/Share screens/i,'photo');
      pass('verified screen capture, foreground-only input, stale refusal, video retrieval and stop');
    }
    if (process.platform === 'win32') {
      // Only on the disposable hosted desktop checked above. Launch outside
      // the terminal job, then require a new, still-live Notepad window.
      const before = new Set((await call('remote_windows')).windows.map(w => w.pid));
      await call('remote_launch', { app: 'Notepad' });
      const editor = await eventually('launched Notepad', async () => {
        const current = await call('remote_windows');
        const match = current.windows.find(w => !before.has(w.pid) && /notepad/i.test(w.app + ' ' + w.title));
        assert.ok(match);
        return match;
      });
      const editorView = await call('remote_snapshot', { windowId: editor.windowId });
      assert.equal(editorView.windowId, editor.windowId);
      assert.ok(editorView.controls.some(c => c.ref), 'Notepad returned no usable controls');
      pass('launched a new Notepad from MCP and read its controls after the launch call returned');
      const actions = ['minimize','restore','focus'];
      const started = performance.now();
      const batch = await call('remote_batch',{steps:actions.map(action => ({op:'window',action,windowId:editor.windowId}))});
      pass('Notepad batch: '+Math.round(performance.now()-started)+' ms including network, '+batch.hostMs+' ms on host');
      assert.equal(batch.results.length,actions.length);
      for (const [i,action] of actions.entries()) {
        const result = batch.results[i];
        assert.equal(result.window.pid,editor.pid);
        if (action === 'focus') assert.equal(result.window.focused,true);
        else assert.equal(result.window.minimized,action==='minimize');
      }
      pass('minimized, restored and focused only the new Notepad window');
      await mcp(helper,[mcpCalls[0]],110000,undefined,call=>windowsWorkflow(call,editor,nonce));
      if (process.env.PAIRKITE_QA_START === '1') {
        // This changes focus. Only exercise the real Start menu on the disposable Windows desktop.
        const panel = await call('remote_surface', { surface: 'start-menu' });
        assert.equal(panel.surface, 'start-menu');
        assert.ok(panel.windowId, 'Start did not expose a panel window');
        const menu = await call('remote_snapshot', { windowId: panel.windowId });
        assert.equal(menu.windowId, panel.windowId);
        assert.ok(menu.controls.some(c => c.ref), 'No accessible Start menu controls');
        pass('opened Start through MCP and read its controls by panel ID');
      }
    }
    await host.page.uncheck('#a-interact');
    await eventually('interact revoke', async () => assert.equal((await cli(helper, 'session')).grants.interact, false));
    await call('remote_click', { ref: button.ref }, true);
    if (process.platform === 'win32') await call('remote_launch', { app: 'Notepad' }, true);
    if (process.platform === 'win32' && process.env.PAIRKITE_QA_START === '1') {
      await call('remote_surface', { surface: 'start-menu' }, true);
      pass('refused Start after app control was revoked');
    }
    await checkState();
    pass('paired MCP set the fixture value and invoked the button once without focus, then refused after revocation');
  } finally {
    other.close();
    lines.close();
    fixture.stdin.end('{"type":"quit"}\n');
  }
}

// Only the disposable helper's macOS permission reading is simulated. No OS grant is changed.
async function checkAccessibilityUpdates(helper) {
  if (process.platform !== 'darwin') {
    assert.equal(await helper.page.isVisible('#ax-row'), false);
    return;
  }
  const { app, page } = helper;
  await app.evaluate(({ systemPreferences }) => {
    const probe = globalThis.__qa.macPermission = {
      original: systemPreferences.isTrustedAccessibilityClient,
      allowed: false,
      prompts: 0,
    };
    systemPreferences.isTrustedAccessibilityClient = (prompt) => {
      if (prompt) probe.prompts++;
      return probe.allowed;
    };
  });
  try {
    assert.equal(await page.isVisible('#ax-row'), false);
    await page.locator('#edit-names').click();
    const status = page.locator('#ax-title');
    for (const allowed of [false, true, false]) {
      await app.evaluate((_, on) => { globalThis.__qa.macPermission.allowed = on; }, allowed);
      const expected = allowed ? 'Accessibility is on' : 'Accessibility is off';
      await status.filter({ hasText: expected }).waitFor({ timeout: 10000 });
      assert.equal(await page.isVisible('#ax-button'), !allowed);
    }
    assert.equal(await app.evaluate(() => globalThis.__qa.macPermission.prompts), 0);
    await page.locator('#edit-names').click();
    assert.equal(await page.isVisible('#ax-row'), false);
    pass('Mac sharing permissions were opt-in and reflected grant and revocation');
  } finally {
    await app.evaluate(({ systemPreferences }) => {
      systemPreferences.isTrustedAccessibilityClient = globalThis.__qa.macPermission.original;
      delete globalThis.__qa.macPermission;
    });
  }
}

// ---------------------------------------------------------------- the rehearsal
// Only fixed, harmless output markers run without a per-command prompt in this fixture.
async function runSessionCommands(host, helper) {
  const windows = [];
  const record = w => windows.push(w);
  host.app.on('window', record);
  try {
    for (const marker of ['QA-one', 'QA-two']) {
      const result = await cli(helper, 'terminal', APPROVED.replace('QA-approved', marker));
      assert.equal(result.stdout, marker);
      assert.equal(result.exitCode, 0);
    }
    // After a saved reconnect the live strip and click-through tint can finish
    // loading while the first command runs. Neither is an approval prompt.
    for (const win of windows) {
      const url = win.url();
      if (url.endsWith('/banner.html')) continue;
      if (url.startsWith('data:text/html;charset=utf-8,') &&
          decodeURIComponent(url).includes('<title>Zoop · Remote control</title>')) continue;
      assert.fail('Unexpected window in session mode: ' + (url.startsWith('file:') ? url.split('/').pop() : 'unknown'));
    }
    pass('two commands completed under one host grant without additional prompts');
  } finally {
    host.app.off('window', record);
  }
}

async function exerciseOutage(host, helper) {
  // Send a harmless command into the black hole BEFORE either end detects it.
  // Once the connection recovers, SCTP can still deliver the queued frame.
  // No successful receipt for it may ever appear in the host's activity.
  const restore = isolateRelay(testRelay);
  const interrupted = runChild([`--user-data-dir=${helper.dir}`, '--cli', 'terminal', DENIED],
    { timeoutMs: 26000 }).then(() => 'ran', error => error.message);
  try {
    await eventually('agent sees interruption', async () => {
      const state = await cli(helper, 'session');
      assert.equal(state.stage, 'reconnecting');
      assert.equal(state.connected, false);
      assert.equal(state.grants, undefined);
    }, 17500);
    assert.match(await interrupted, /reconnect|lost|paused|interrupt|unknown|stopped|changed/i);
    const state = toolJson((await mcp(helper, mcpCalls.slice(0, 3)))[2]);
    assert.equal(state.stage, 'reconnecting');
    assert.equal(state.connected, false);
    await cliFails(helper, /reconnect|not connected|paused|interrupted/i, 'terminal', DENIED);
    await shot(helper.page, '03-reconnecting');
    const banner = host.app.windows().find(p => p.url().endsWith('banner.html'));
    await banner.locator('#live-text').filter({ hasText: 'Paused' }).waitFor();
    assert.ok(await banner.isVisible('#end'));
    await shot(banner, '03-paused-bar');
    await banner.click('#collapse');
    await banner.locator('#expand').waitFor();
    await assertEndFits(banner);
    await shot(banner, '03-paused-mini');
    await banner.click('#expand');
    await banner.locator('#collapse').waitFor();
    await shot(host.page, '03-paused');
    // The host keeps control of the existing grants during the interruption.
    await host.page.uncheck('#a-view');
  } finally {
    restore();
  }
  await eventually('original session and latest permissions', async () => {
    const s = await cli(helper, 'session');
    assert.equal(s.connected, true);
    assert.equal(s.grants.terminalSession, true);
    assert.equal(s.grants.view, false);
  }, 23000);
  await cliFails(helper, /allowed|permission/i, 'status');
  await host.page.check('#a-view');
  await eventually('view restored', async () => assert.equal((await cli(helper, 'session')).grants.view, true));
  assert.match(String((await cli(helper, 'status')).platform), NATIVE_PLATFORM);
  // Fresh requests must work after resync. Don't log any actual window metadata.
  const groups = await cli(helper, 'windows', '--group');
  assert.ok(Array.isArray(groups.apps), 'could not list apps after recovery');
  assert.equal(await host.page.locator('#host-activity .outcome-done').filter({hasText:'QA-denied'}).count(), 0,
    'a buffered command ran after recovery');
  pass('UDP loss paused MCP/CLI, discarded a buffered command and respected permissions changed offline');
}

async function assertEndFits(banner) {
  await eventually('full End button inside the sharing bar', async () => {
    const fits = await banner.locator('#end').evaluate(button => {
      const rect = button.getBoundingClientRect();
      return rect.width > 0 && rect.height > 0 && rect.left >= 0 && rect.top >= 0
        && rect.right <= window.innerWidth - 3 && rect.bottom <= window.innerHeight;
    });
    assert.ok(fits, 'End button clipped');
  });
}

async function exerciseBar(host, banner) {
  const width = () => host.app.evaluate(({ BrowserWindow }) =>
    BrowserWindow.getAllWindows().find(win => win.webContents.getURL().endsWith('banner.html')).getBounds().width);
  const full = await width();
  assert.equal(await banner.locator('.grip').evaluate(el => getComputedStyle(el).webkitAppRegion), 'drag');
  assert.equal(await banner.locator('#end').evaluate(el => getComputedStyle(el).webkitAppRegion), 'no-drag');
  const canMove = await host.app.evaluate(({ BrowserWindow, screen }) => {
    const win = BrowserWindow.getAllWindows().find(w => w.webContents.getURL().endsWith('banner.html'));
    const { x, y } = win.getBounds();
    const area = screen.getDisplayMatching(win.getBounds()).workArea;
    win.setPosition(x, Math.min(y + 70, area.y + area.height - 50));
    return win.isMovable() && win.getBounds().y !== y;
  });
  assert.ok(canMove, 'sharing bar cannot move');
  await banner.click('#collapse');
  await banner.locator('#expand').waitFor();
  await eventually('compact native bar', async () => assert.ok((await width()) < full * 0.75));
  await assertEndFits(banner);
  await shot(banner, '05-mini');
  await banner.click('#expand');
  await eventually('expanded native bar', async () => assert.equal(await width(), full));
  pass('sharing strip shrinks the native window, keeps End visible and expands again');
}

async function replaceDeadChannel(host, helper) {
  await host.page.evaluate(() => {
    const dc = window.__qaHostChannel;
    if (dc?.readyState !== 'open') throw Error('No active data channel');
    dc.close(); // no Pairkite goodbye, no opportunity to reuse this transport
  });
  for (const inst of [host, helper]) await inst.page.locator('#notice-retry').waitFor({timeout: 15000});
  const disconnected = await cli(helper, 'session');
  assert.equal(disconnected.connected, false);
  assert.equal(disconnected.stage, 'lost');
  await shot(helper.page, '09-lost');
  await shot(host.page, '09-lost-host');
  await host.page.click('#notice-retry');
  await host.page.locator('#host-wait-text').filter({hasText:/waiting/i}).waitFor();
  await helper.page.click('#notice-retry');
  await host.page.locator('#approve-allow').waitFor({timeout: 15000});
  assert.equal(await host.page.isVisible('#approve-code'), false);
  await cliFails(helper, /not connected/i, 'terminal', DENIED);
  await host.page.click('#approve-allow');
  await helper.page.locator('#helper-end').waitFor();
  await verifyRoute(helper.page, 'relay');
  assert.equal((await cli(helper, 'session')).grants.terminalSession, true);
  pass('dead transport replaced with a fresh channel only after the host approved');
}

async function reconnect(host, helper, network) {
  const devices = inst => inst.page.evaluate(async () => (await window.harbor.devices.home()).devices);
  for (const inst of [host, helper]) {
    const items = await devices(inst);
    assert.equal(items.length, 1, inst.role + ' did not save device');
    assert.deepEqual(Object.keys(items[0]).sort(), ['id','lastUsed','name','role']);
    assert.equal(items[0].role, inst.role);
    assert.equal(items[0].name, inst === host ? 'Mira' : 'Studio Mac');
    assert.deepEqual((await qaState(inst)).blocked, []);
    assert.deepEqual((await qaState(inst)).prompts, []);
  }
  // Restart from the same two disposable profiles. A saved row must survive a full restart.
  await Promise.all([host.app.close(), helper.app.close()]);
  Object.assign(host, await launch('host', network));
  Object.assign(helper, await launch('helper', network));
  assert.equal((await cli(helper, 'session')).connected, false);
  const row = inst => inst.page.locator('.saved-go').first();
  if (process.platform === 'darwin') {
    for (const instance of [host, helper]) {
      await instance.page.locator('#saved-unlock').waitFor();
      assert.equal(await row(instance).count(), 0);
      await instance.page.locator('#saved-unlock').click();
    }
  }
  await row(host).waitFor();
  await row(helper).waitFor();
  await shot(helper.page, '06-saved');
  await shot(host.page, '06-saved-host');
  // Start with the host offline to exercise retry without pasting an invite.
  await row(helper).click();
  await helper.page.locator('#notice-retry').waitFor({timeout: 40000});
  const offline = await cli(helper, 'session');
  assert.equal(offline.stage, 'saved_offline');
  await shot(helper.page, '06-retry');
  await row(host).click();
  await host.page.locator('#host-wait-text').filter({hasText:/waiting/i}).waitFor();
  await helper.page.click('#notice-retry');
  await host.page.locator('#approve-allow').waitFor({timeout: 15000});
  await shot(host.page, '07-reconnect');
  assert.equal(await host.page.isVisible('#approve-code'), false);
  assert.equal(await host.page.isChecked('#g-view'), false);
  assert.equal(await host.page.isChecked('#g-terminal'), true);
  assert.equal(await host.page.isChecked('#g-session'), true);
  assert.equal((await cli(helper, 'session')).connected, false);
  await cliFails(helper, /not connected/i, 'terminal', DENIED);
  await host.page.click('#approve-allow');
  await helper.page.locator('#helper-end').waitFor();
  if (route || outage) await verifyRoute(helper.page, route ?? 'relay');
  await cliFails(helper,/Finish the active session/,'local','start');
  const session = await cli(helper, 'session');
  assert.equal(session.connected, true);
  assert.equal(session.grants.terminalSession, true);
  await runSessionCommands(host, helper);
  if (outage) await replaceDeadChannel(host, helper);
  await shot(host.page, '08-session');
  await shot(helper.page, '08-helper');
  await host.page.uncheck('#a-terminal');
  await eventually('revoke on reconnect', async () => assert.equal((await cli(helper, 'session')).grants.terminal, false));
  await cliFails(helper, /allowed|permission/i, 'terminal', DENIED);
  const bar = host.app.windows().find(p => p.url().endsWith('banner.html'));
  await bar.click('#collapse');
  await bar.locator('#expand').waitFor();
  await bar.click('#end');
  await helper.page.locator('#notice-home').waitFor();
  await eventually('end from compact bar', async () => assert.equal((await cli(helper,'session')).connected, false));
  for (const inst of [host,helper]) {
    if (await inst.page.isVisible('#notice-home')) await inst.page.click('#notice-home');
    await row(inst).waitFor();
    await inst.page.locator('.saved-forget').first().click();
    await inst.page.locator('.saved-forget[data-confirm]').first().click();
    await eventually('forget device', async () => assert.equal((await devices(inst)).length, 0));
  }
  await cliFails(helper,/Share with agent/i,'history');
  await helper.page.click('#history-open');
  const rows = helper.page.locator('#history-list button.history-row');
  await rows.nth(1).waitFor();
  const count = await rows.count();
  // The first session contains real desktop captures on the hosted Windows VM.
  const withMedia = process.env.WH_QA_PAIRED_UI === '1' && process.env.PAIRKITE_QA_START === '1';
  await rows.nth(withMedia ? count - 1 : 0).click();
  await helper.page.getByRole('button',{ name:'Share with agent',exact:true }).click();
  const past = await eventually('history grant', () => cli(helper,'history'));
  assert.ok(past.session.ended);
  assert.ok(past.entries.length);
  const calls = [mcpCalls[0], ['tools/call',{name:'local_history',arguments:{}}]];
  const local = toolJson((await mcp(helper,calls))[1]);
  assert.equal(local.session.id,past.session.id);
  if (withMedia) {
    assert.ok(local.media.filter(f=>/\.(mp4|webm)$/.test(f.name)).length>=2);
    assert.ok(local.entries.some(e=>e.video && e.elapsedMs>0));
    await helper.page.getByRole('button',{name:/Play video/}).first().click();
    await eventually('saved recording decodes in History',async()=>{
      assert.ok(await helper.page.locator('.history-video video').evaluate(v=>v.videoWidth>0 && v.currentTime>0));
    });
    await helper.page.getByRole('button',{name:'Close video'}).click();
    for (const [ext,magic] of [['.jpg','ffd8ff'],local.media.some(f=>f.name.endsWith('.mp4'))?['.mp4','66747970']:['.webm','1a45dfa3']]) {
      const item = local.media.find(f=>f.name.endsWith(ext));
      assert.ok(item && item.path.includes(path.join('History-v1',past.session.id)));
      const offset=ext==='.mp4'?4:0;
      assert.equal(readFileSync(item.path).toString('hex',offset,offset+magic.length/2),magic);
    }
  }
  await helper.page.getByRole('button',{ name:'Clear history',exact:true }).click();
  await helper.page.getByRole('button',{ name:'Delete',exact:true }).click();
  await helper.page.getByRole('button',{name:'Delete',exact:true}).waitFor({state:'hidden'});
  await rows.first().waitFor();
  assert.equal(await rows.count(), count-1);
  for (const item of local.media) assert.equal(existsSync(item.path),false);
  assert.ok((await mcp(helper,calls))[1].isError);
  await cliFails(helper,/Share with agent/i,'history');
  pass('retrieved an approved session after disconnect and removed just that session');
  pass('saved permissions survive restart and retry, require fresh approval and can be forgotten');
}

async function rehearse() {
  preflight();
  if (SHOTS) mkdirSync(SHOTS, { recursive: true });
  log(`app: electron . (${REPO}, dist/); profiles under ${root}`);
  if (!process.env.TD_QA_STOP) {
    const profile = { dir: path.join(root, 'offline') };
    const clean = (s) => s.replace(/\r\n/g, '\n').trim();
    const expected = clean(readFileSync(path.join(REPO, 'skills', 'pairkite', 'SKILL.md'), 'utf8'));
    const [init, listed, guide] = await mcp(profile, [
      mcpCalls[0], ['resources/list', {}], ['resources/read', { uri: 'pairkite://guide' }],
    ]);
    assert.ok(init.capabilities.resources);
    assert.match(init.instructions, /remote_session/);
    assert.ok(listed.resources.some(r => r.uri === 'pairkite://guide'));
    assert.equal(guide.contents[0].uri, 'pairkite://guide');
    assert.equal(clean(guide.contents[0].text), expected);
    assert.equal(clean(await runChild([`--user-data-dir=${profile.dir}`, '--cli', 'guide'])), expected);
    pass('offline MCP and CLI teach the same bundled guide before opening a window');
  }
  const network = await startNetwork();
  const host = await launch('host', network);
  const helper = await launch('helper', network);
  pass('two isolated instances started on the local network config');
  if (!process.env.TD_QA_STOP) await checkAccessibilityUpdates(helper);

  // Before any session: CLI and MCP reach the helper's running window but report "not connected".
  assert.equal((await cli(helper, 'session')).connected, false);
  await cliFails(helper, /not connected/i, 'status');
  {
    const [init, list, sess, status] = await mcp(helper, mcpCalls);
    assert.equal(init.serverInfo.name, 'zoop');
    assert.deepEqual(list.tools.map((t) => t.name).sort(), [
      'local_history', 'remote_admin', 'remote_batch', 'remote_click', 'remote_control', 'remote_flow', 'remote_launch', 'remote_press', 'remote_right_click', 'remote_scroll', 'remote_session', 'remote_set_value', 'remote_shell', 'remote_snapshot', 'remote_status', 'remote_surface', 'remote_terminal', 'remote_visual', 'remote_web', 'remote_window', 'remote_windows',
    ]);
    assert.equal(toolJson(sess).connected, false);
    assert.equal(status.isError, true);
  }
  pass('CLI and MCP report no session before approval');

  if (!outage && !process.env.TD_QA_STOP) {
    // Only this disposable instance, only the local-testing dialog, never shell approval.
    await helper.app.evaluate(({dialog})=>{
      const original=dialog.showMessageBox;
      const answers=[1,0]; // Not now, then Allow
      dialog.showMessageBox=async(...args)=>{
        if(args.at(-1)?.message!=='Let your agents use this computer?')return original(...args);
        const response=answers.shift();
        if(!answers.length)dialog.showMessageBox=original;
        return {response,checkboxChecked:false};
      };
    });
    await cliFails(helper,/not started/,'local','start');
    await cliFails(helper,/Local access is off/,'local','status');
    const here=await cli(helper,'local','start');
    assert.equal(here.target,'local');
    assert.deepEqual(here.grants,{view:true,interact:true,terminal:false});
    assert.ok((await cli(helper,'local','status')).platform);
    await cliFails(helper,/not connected/i,'status');
    await cliFails(helper,/not allowed/,'local','terminal',DENIED);
    // Allow is remembered: the next start asks nothing (the stub is gone, so a prompt would hang).
    await cli(helper,'local','stop');
    assert.deepEqual((await cli(helper,'local','start')).grants,{view:true,interact:true,terminal:false});
    if(process.platform==='win32'&&process.env.WH_QA_PAIRED_UI==='1'&&process.env.RUNNER_ENVIRONMENT==='github-hosted'&&process.env.GITHUB_ACTIONS==='true'){
      const fixtures=[];
      try{
        for(let i=0;i<3;i++)fixtures.push(await launchCompanion(root,randomBytes(8).toString('hex'),childEnv,children,withTimeout));
        const {windows}=await cli(helper,'local','windows');
        const ids=fixtures.map(f=>windows.find(w=>w.pid===f.pid&&w.title===f.title)?.windowId);
        assert.ok(ids.every(Boolean));
        const start=performance.now();
        const {snapshots}=await cli(helper,'local','snapshot',...ids);
        const read=performance.now()-start;
        assert.deepEqual(snapshots.map(s=>s.windowId),ids);
        const results=await Promise.all(snapshots.map(s=>{
          const button=s.controls.find(c=>c.ref&&c.name==='QA Confirm');
          assert.ok(button);
          return cli(helper,'local','click','--expect','Applied 1',button.ref);
        }));
        assert.ok(results.every((r,i)=>r.verified&&r.snapshot.windowId===ids[i]));
        for(const f of fixtures)f.assertClickedOnce();
        pass('Local desktop: three native windows read in '+Math.round(read)+' ms, concurrent clients clicked once each and verified in '+Math.round(performance.now()-start-read)+' ms');
      }finally{for(const f of fixtures)f.close()}
    }
    // Turning Always allow off ends the session and asks again next time.
    assert.equal(await helper.page.evaluate(()=>window.harbor.localTrust(false)),false);
    await cliFails(helper,/Local access is off/,'local','status');
    if(await helper.page.isVisible('#notice-home'))await helper.page.click('#notice-home');
    pass('local: Not now denies, Allow is remembered, remote isolation, revoke ends it');
  }

  // Host invites; helper joins with the code; both sides show the same verification code.
  await shot(host.page, '01-home');
  if (SHOTS) {
    await host.page.emulateMedia({ colorScheme: 'dark' });
    await shot(host.page, '01-home-dark');
    await host.page.emulateMedia({ colorScheme: 'light' });
  }
  await helper.page.click('#choose-setup');
  const copyPrompt = async selector => {
    await helper.page.click(selector);
    await eventually('copy reached main', async () => {
      assert.ok(await helper.app.evaluate(() => globalThis.__qa.copied.length > 0));
    });
    return helper.app.evaluate(() => globalThis.__qa.copied.shift());
  };
  await shot(helper.page, '01-agent-start');
  const prompt = await copyPrompt('#setup-agent-copy');
  assert.equal(prompt, await helper.page.textContent('#setup-agent-prompt'));
  assert.match(prompt, /--cli guide/);
  assert.match(prompt, /--cli session/);
  assert.ok(prompt.includes(exe.split(path.sep).at(-1)));
  if (trial) {
    assert.equal(await helper.page.locator('[data-setup-persistent]:visible').count(), 0);
    assert.doesNotMatch(prompt, /t3_mcp_server_update|mcp add/);
  } else {
    await helper.page.locator('#setup-t3-card summary').click();
    await helper.page.locator('#setup-t3').filter({ hasText: 't3_mcp_server_update' }).waitFor();
    await helper.page.locator('#setup-t3-card summary').click();
  }
  const entry = JSON.parse(await helper.page.textContent('#setup-json')).mcpServers.zoop;
  assert.equal(entry.args.at(-1), '--mcp');
  assert.ok(path.isAbsolute(entry.command));
  assert.equal(realpathSync(entry.command), realpathSync(exe));
  assert.equal(entry.args.length, 3);
  assert.equal(realpathSync(entry.args[0]), realpathSync(REPO));
  assert.ok(entry.args[1].startsWith('--user-data-dir='));
  // Electron can resolve /tmp to /private/tmp on macOS.
  assert.equal(realpathSync(entry.args[1].slice('--user-data-dir='.length)), realpathSync(helper.dir));
  assert.ok(prompt.includes(entry.args[1]), 'the agent prompt must identify this profile');
  await shot(helper.page, '01-setup');
  await helper.page.click('#back');
  pass(trial ? 'temporary profile offers only Copy for agent' : 'agent setup provides T3 and stdio instructions');
  assert.equal(await helper.page.isDisabled('#helper-connect'), true);
  await helper.page.fill('#helper-invite', 'WH1-incomplete');
  assert.equal(await helper.page.isDisabled('#helper-connect'), true);
  await host.page.click('#edit-names');
  await host.page.fill('#host-name', 'Studio Mac');
  await host.page.click('#edit-names');
  await host.page.click('#host-start');
  await host.page.locator('#invite-code').filter({ hasText: /\S/ }).waitFor({ timeout: 10_000 });
  const invite = (await host.page.textContent('#invite-code')).trim();
  assert.ok(/^WH2-[A-Za-z0-9_-]{22}$/.test(invite), 'expected a compact private invite');
  await shot(host.page, '01-invite');
  const reveal = host.page.locator('#invite-reveal');
  assert.equal(await reveal.getAttribute('aria-pressed'), 'false');
  await reveal.click();
  assert.equal(await reveal.getAttribute('aria-pressed'), 'true');
  await reveal.click();
  assert.equal(await reveal.getAttribute('aria-pressed'), 'false');
  await host.page.locator('#host-wait-text').filter({ hasText: /waiting/i }).waitFor();
  await helper.page.click('#edit-names');
  await helper.page.fill('#helper-name', 'Mira');
  if (process.env.TD_QA_STOP) await helper.page.uncheck('#helper-remember');
  await helper.page.click('#edit-names');
  await helper.page.fill('#helper-invite', invite);
  assert.equal(await helper.page.isEnabled('#helper-connect'), true);
  assert.equal(await helper.page.isVisible('#helper-connect-label'), true);
  assert.ok(await helper.page.isVisible('#helper-invite'), 'paste must not connect automatically');
  const pasted = await cli(helper, 'session');
  assert.equal(pasted.connected, false);
  assert.equal(pasted.stage, 'ready');
  assert.ok(!JSON.stringify(pasted).includes(invite));
  if (process.env.TD_QA_STOP) await helper.page.click('#helper-connect');
  else await helper.page.press('#helper-invite', 'Enter');
  await host.page.locator('#approve-allow').waitFor({ timeout: 15_000 });
  await helper.page.locator('#helper-code').filter({ hasText: /\S/ }).waitFor();
  assert.equal((await host.page.textContent('#approve-code')).trim(), (await helper.page.textContent('#helper-code')).trim());
  await shot(host.page, '02-approve');
  pass('invite delivered over local signaling; verification codes match');

  const pending = await cli(helper, 'session');
  assert.equal(pending.connected, false, 'connected before the host approved');
  assert.equal(pending.stage, 'approval');
  const progress = JSON.stringify(pending);
  const code = (await helper.page.textContent('#helper-code')).trim();
  assert.ok(!progress.includes(invite) && !progress.includes(code) && !progress.includes(code.replace(/\s/g, '')));
  assert.ok(!progress.includes('Studio Mac') && !progress.includes('Mira'));
  assert.deepEqual(toolJson((await mcp(helper, mcpCalls.slice(0, 3)))[2]), pending);
  pass('agent sees Join and approval progress without invite, comparison code or peer names');
  assert.equal(await host.page.isChecked('#g-video'),false);
  await host.page.check('#g-video');
  assert.equal(await host.page.isChecked('#g-share'),true);
  await host.page.uncheck('#g-share');
  assert.equal(await host.page.isChecked('#g-video'),false);
  assert.equal(await host.page.isChecked('#g-interact'), false);
  assert.equal(await host.page.isChecked('#g-terminal'), false);
  if (process.env.TD_QA_STOP) assert.equal(await host.page.isVisible('#g-remember-row'), false);
  else await host.page.check('#g-remember');
  if (SHOTS) {
    await host.page.check('#g-terminal');
    assert.equal(await host.page.isChecked('#g-session'), true);
    await shot(host.page, '02-once');
    await host.page.uncheck('#g-terminal');
  }
  await host.page.click('#approve-allow');
  await helper.page.locator('#helper-end').waitFor({ timeout: 10_000 });
  if (route || outage) await verifyRoute(helper.page, route ?? 'relay');
  await cliFails(helper,/Finish the active session/,'local','start');
  const session = await cli(helper, 'session');
  assert.equal(session.connected, true);
  assert.equal(session.helping, 'Studio Mac');
  assert.equal(session.screen,'off');
  if (process.env.TD_QA_STOP) {
    for (const inst of [host, helper]) assert.deepEqual(await inst.page.evaluate(async () => (await window.harbor.devices.home()).devices), []);
    pass('helper opted out, neither computer saved a pairing');
  }
  assert.deepEqual(session.grants, { view: true, interact: false, terminal: false });
  await shot(helper.page, '03-agent-handoff');
  const connectedPrompt = await copyPrompt('#helper-agent-copy');
  assert.equal(connectedPrompt, prompt, 'copying while connected must not add session information');
  assert.ok(!connectedPrompt.includes(invite) && !connectedPrompt.includes('Studio Mac') && !connectedPrompt.includes('Mira'));
  pass('one prompt works from setup and the active session with no remote information');
  const commands = helper.page.locator('.setup-details');
  if (trial) {
    assert.equal(await commands.isVisible(), false);
  } else {
    await commands.locator('summary').click();
    for (const id of ['snip-claude', 'snip-codex', 'snip-raw']) {
      const box = helper.page.locator('#' + id);
      await box.waitFor();
      const line = await box.textContent();
      assert.ok(line.includes(entry.args[1]));
      if (id !== 'snip-raw') assert.match(line, /\bzoop --/);
      assert.ok(await box.evaluate(el => el.scrollWidth <= el.clientWidth + 1 && el.scrollHeight <= el.clientHeight + 1), id + ' clips');
      assert.equal(await copyPrompt('[data-copy="' + id + '"]'), line);
    }
    await shot(helper.page, '03-commands');
    await commands.locator('summary').click();
  }
  await shot(helper.page, '03-connected');
  pass('host approval with view-only grants reached the helper CLI');

  // Real native engine on the host, read-only.
  const status = await cli(helper, 'status');
  assert.match(String(status.platform), NATIVE_PLATFORM);
  {
    // Use the exact command and arguments shown by Agent setup, with no extra flags.
    const [, , sess, st] = await mcp(helper, mcpCalls, 10_000, entry);
    assert.equal(toolJson(sess).connected, true);
    assert.notEqual(st.isError, true, `MCP remote_status failed: ${clip(st.content?.[0]?.text)}`);
    assert.match(String(toolJson(st).platform), NATIVE_PLATFORM);
  }
  pass(`native status over WebRTC via CLI and MCP (engine ${clip(status.version, 40)})`);

  // Terminal without the grant: refused by the host before any prompt.
  await cliFails(helper, /allowed|permission/i, 'terminal', DENIED);
  assert.equal((await qaState(host)).prompts.length, 0, 'host prompted although terminal was not granted');
  pass('terminal refused without grant, no prompt shown');

  // Approve a real command, then exercise decline, Escape, revocation and a long, literal command.
  await host.page.check('#a-terminal');
  await eventually('session commands reach helper', async () =>
    assert.equal((await cli(helper, 'session')).grants.terminalSession, true));
  await runSessionCommands(host, helper);
  if(!outage && !process.env.TD_QA_STOP){
    const term=await cli(helper,'shell','open');
    const set=process.platform==='win32'?'$pairkiteTest = 17 * 31':'pairkiteTest=$((17 * 31))';
    await cli(helper,'shell','line',term.id,set);
    const line=await cli(helper,'shell','line',term.id,'echo $pairkiteTest');
    let out=line.output;
    await eventually('interactive shell state',async()=>{
      if(!out.includes('527'))out+=(await cli(helper,'shell','read',term.id)).output;
      assert.ok(out.includes('527'));
    });
    const strip=host.app.windows().find(p=>p.url().endsWith('banner.html'));
    await strip.click('#live');
    await eventually('bar opens sharing controls',async()=>assert.equal(await host.page.evaluate(()=>document.activeElement.id),'a-share'));
    assert.equal(await host.page.isChecked('#a-share'),false);
    await strip.click('#handoff');
    await eventually('owner has control',async()=>assert.equal((await cli(helper,'session')).stage,'owner-control'));
    await cliFails(helper,/owner has control/i,'status');
    await cliFails(helper,/owner has control/i,'shell','line',term.id,'echo refused');
    const handback = cli(helper,'wait');
    await host.page.waitForTimeout(500);
    await host.page.click('#active-control');
    assert.equal((await handback).grants.terminalSession,true);
    await eventually('helper has control',async()=>assert.equal((await cli(helper,'session')).grants.terminalSession,true));
    await cli(helper,'status');
    pass('Take control blocks reads and input. Give back restores access without reopening the terminal.');
    await cliFails(helper,/expired|closed/i,'shell','read',term.id);
    pass('interactive terminal kept state between independent requests and closed');
  }
  if (outage) await exerciseOutage(host, helper);
  await shot(host.page, '03-session-commands');
  if (SHOTS) {
    const activeBar = host.app.windows().find(p => p.url().endsWith('banner.html'));
    await shot(activeBar, '03-bar');
  }
  await host.page.uncheck('#a-session');
  await eventually('switching to per-command review reaches helper', async () => {
    const { grants } = await cli(helper, 'session');
    assert.equal(grants.terminal, true);
    assert.equal(grants.terminalSession, undefined);
  });
  async function review(command, action) {
    const prompt = host.app.waitForEvent('window', { timeout: 9000 });
    const refusal = action === 'offline' ? /interrupt|paused|session changed|connection|stopped|ended/i
      : action.startsWith('revoke') ? /changed permissions|stopped|session changed/i
      : /did not approve|denied/i;
    const request = action === 'run' ? cli(helper, 'terminal', command) :
      cliFails(helper, refusal, 'terminal', command);
    request.catch(() => {});
    const page = await prompt;
    page.setDefaultTimeout(8000);
    await page.locator('#command-text').filter({ hasText: /QA-/ }).waitFor();
    assert.equal(await page.textContent('#command-text'), command);
    assert.equal(await page.textContent('#command-helper'), 'Mira');
    assert.equal(await page.evaluate(() => document.activeElement.id), 'command-decline');
    const closed = page.waitForEvent('close');
    if (action === 'run') {
      assert.equal(command, APPROVED);
      await page.waitForSelector('#command-run:enabled');
      await shot(page, '03-review');
      await page.click('#command-run');
    } else if (action === 'escape') {
      // A decision for an old review cannot act on the current one.
      const staleRejected = await page.evaluate(async () => {
        try {
          await window.commandPrompt.decide('expired-review', false);
          return false;
        } catch (error) {
          return /Not allowed/.test(String(error));
        }
      });
      assert.equal(staleRejected, true, 'stale command decision must be refused');
      assert.equal(await page.locator('#command-text img').count(), 0);
      await page.keyboard.down('Escape').catch((e) => { if (!page.isClosed()) throw e; });
    } else if (action === 'offline') {
      // Let Electron signal a local connection change while a review is open.
      await host.page.evaluate(() => window.dispatchEvent(new Event('offline')));
      await closed;
      await host.page.evaluate(() => window.dispatchEvent(new Event('online')));
      await eventually('recover on network return', async () => {
        assert.ok(await host.page.isHidden('#active-conn'));
        assert.equal((await cli(helper, 'session')).connected, true);
      }, 15_000);
    } else if (action === 'revoke-view') {
      await host.page.uncheck('#a-view');
    } else if (action === 'revoke') {
      await host.page.uncheck('#a-terminal');
    } else {
      await page.click('#command-decline');
    }
    await closed;
    return request;
  }
  const ran = await review(APPROVED, 'run');
  assert.equal(ran.stdout, 'QA-approved');
  assert.equal(ran.exitCode, 0);
  await review(DENIED, 'decline');
  if (outage) await review(DENIED, 'offline');
  await review(DENIED + '\n' + '# <img src="no">\n'.repeat(40) + '# QA-end', 'escape');
  await review(DENIED, 'revoke-view');
  await eventually('command review cancelled on view withdrawal', async () => {
    const { grants } = await cli(helper, 'session');
    assert.equal(grants.view, false);
    assert.equal(grants.terminal, true);
  });
  await host.page.check('#a-view');
  await review(DENIED, 'revoke');
  await eventually('terminal revoke', async () => assert.equal((await cli(helper, 'session')).grants.terminal, false));
  await host.page.check('#a-terminal');
  pass('real command window approved the exact command, refused via button and Escape, closed on revoke');

  if (['1', 'mac-fixture'].includes(process.env.WH_QA_PAIRED_UI)) await pairedDesktop(host, helper);

  // Live revoke of "view".
  await host.page.uncheck('#a-view');
  await eventually('view revoke', () => cliFails(helper, /allowed|permission/i, 'status'));
  await shot(host.page, '04-active');
  pass('live revoke of view enforced');

  // Stop from the host's always-on-top banner.
  const banner = await eventually('banner window', async () => {
    const w = host.app.windows().find((p) => p.url().endsWith('banner.html'));
    assert.ok(w, 'no banner');
    return w;
  });
  await shot(banner, '05-banner');
  await exerciseBar(host, banner);
  const stop = process.env.TD_QA_STOP || 'button';
  assert.ok(['button', 'lock-screen', 'suspend', 'banner-loss', 'reload', 'banner-reload'].includes(stop), 'unsupported TD_QA_STOP');
  const hostState = await qaState(host);
  if (stop === 'button') {
    await banner.click('#end');
  } else if (stop === 'reload' || stop === 'banner-reload') {
    const closing = banner.waitForEvent('close', { timeout: 6000 });
    await host.app.evaluate(({ BrowserWindow }, isBanner) => {
      const suffix = isBanner ? 'banner.html' : 'index.html';
      BrowserWindow.getAllWindows().find(win => win.webContents.getURL().endsWith(suffix)).reload();
    }, stop === 'banner-reload');
    await closing;
  } else if (stop === 'banner-loss') {
    await host.app.evaluate(({ BrowserWindow }) => {
      const w = BrowserWindow.getAllWindows().find(win => win.webContents.getURL().endsWith('banner.html'));
      w.webContents.emit('render-process-gone', {}, { reason: 'crashed' });
    });
  } else {
    const closed = new Promise(resolve => processes.get(host.app).once('exit', resolve));
    await host.app.evaluate(({ powerMonitor }, event) => {
      setImmediate(() => powerMonitor.emit(event));
    }, stop);
    assert.equal(await withTimeout(closed, 6000, 'host process exit'), 0);
    assert.equal(existsSync(path.join(host.dir, 'agent-endpoint.json')), false, 'host endpoint survived shutdown');
  }
  await helper.page.locator('#notice-home').waitFor({ timeout: stop === 'button' ? 10_000 : 75_000 });
  await eventually('session end reaches helper CLI', async () => assert.equal((await cli(helper, 'session')).connected, false));
  assert.equal(toolJson((await mcp(helper, mcpCalls.slice(0, 3)))[2]).connected, false);
  await cliFails(helper, /not connected/i, 'status');
  pass(`${stop} ended the session for helper UI, CLI and MCP`);
  if (stop === 'button') await reconnect(host, helper, network);

  for (const inst of [host, helper]) {
    const { blocked, prompts } = inst === host && ['lock-screen', 'suspend'].includes(stop) ? hostState : await qaState(inst);
    assert.deepEqual(blocked, [], `${inst.role} attempted non-loopback requests`);
    assert.deepEqual(prompts, [], inst.role + ' showed an unexpected native dialog');
  }
  pass('no non-loopback requests; no unexpected dialogs');
}

// ---------------------------------------------------------------- teardown
let finishing = false;
async function finish(code, message) {
  if (finishing) return;
  finishing = true;
  for (const app of apps) {
    const proc = processes.get(app);
    if (proc.exitCode !== null || proc.signalCode !== null) continue;
    await withTimeout(app.close(), 5000, 'close').catch(() => proc.kill('SIGKILL'));
  }
  for (const child of children) child.kill('SIGKILL');
  for (const fn of cleanup.reverse()) await Promise.resolve().then(fn).catch(() => {});
  console.log(code === 0 ? 'RESULT: PASS' : `RESULT: ${code === 2 ? 'UNAVAILABLE' : 'FAIL'} — ${clip(message, 600)}`);
  process.exit(code);
}

const watchdog = setTimeout(() => finish(1, `overall timeout after ${TOTAL_MS} ms`), TOTAL_MS);
watchdog.unref();
for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => finish(1, `interrupted (${sig})`));

rehearse().then(
  () => finish(0),
  async (error) => {
    if (error instanceof Unavailable) return finish(2, error.message);
    for (const inst of apps) {
      for (const w of inst.windows()) {
        const view = await w.evaluate(() => document.querySelector('[data-view]:not([hidden])')?.dataset.view).catch(() => '');
        const notice = await w.locator('#notice-text').textContent({ timeout: 300 }).catch(() => '');
        console.log(`[session] state: ${clip(w.url().split('/').pop(), 40)} view=${view} notice=${clip(notice, 120)}`);
      }
    }
    return finish(1, error.message);
  },
);

// Exercise the installed browser and Windows shell on a disposable runner.
// Browser inputs are local documents. No saved profile, network sites or private data.
async function windowsWorkflow(call,editor,nonce) {
  assert.equal(process.platform,'win32');
  assert.equal(process.env.RUNNER_ENVIRONMENT,'github-hosted');
  const folder='reports-'+nonce;
  const reports=path.join(root,folder);
  mkdirSync(reports);
  const files=['Dispatch','Orders'].map((label,index)=>{
    const file=path.join(reports,label+'.html');
    const data=index?Array.from({length:650},(_,i)=>'<p>Order '+i+'</p>').join(''):'';
    writeFileSync(file,'<!doctype html><title>'+label+' '+nonce+'</title><h1>'+label+'</h1>'+
      '<button onclick="this.textContent=\'Reviewed\'">Review '+nonce+'</button>'+data);
    return pathToFileURL(file).href;
  });
  const browser=[process.env.ProgramFiles, process.env['ProgramFiles(x86)']].filter(Boolean)
    .map(dir=>path.join(dir,'Google','Chrome','Application','chrome.exe')).find(existsSync);
  assert.ok(browser,'Chrome not installed on hosted desktop');
  // Only bootstrap two deterministic documents here. All measured work below
  // goes through the installed native accessibility adapter and the live session.
  const chrome=await chromium.launchPersistentContext(path.join(root,'chrome'),{
    executablePath:browser,headless:false,viewport:null,chromiumSandbox:true,
    args:['--disable-background-networking','--disable-sync','--no-default-browser-check']
  });
  await chrome.route('**/*',route=>route.request().url().startsWith('file:') ? route.continue() : route.abort());
  const first=chrome.pages()[0]??await chrome.newPage();
  await first.goto(files[0]);
  assert.equal(await first.title(),'Dispatch '+nonce);
  const second=await chrome.newPage();
  await second.goto(files[1]);
  assert.equal(await second.title(),'Orders '+nonce);
  await first.bringToFront();
  async function find(re) {
    return eventually('window '+re,async()=>{
      const {windows}=await call('remote_windows');
      const result=windows.find(w=>re.test(w.title));
      const seen=windows.filter(w=>/chrome|explorer/i.test(w.app)).map(w=>[w.app,w.title.slice(0,75)]);
      assert.ok(result,'expected a matching window for '+re+', hosted fixture saw '+JSON.stringify(seen));
      return result;
    },16000);
  }
  const explorer=spawn(path.join(process.env.SystemRoot,'explorer.exe'),[reports],{stdio:'ignore'});
  explorer.on('error',e=>log(e.message));
  try {
    const web=await find(new RegExp('(Dispatch|Orders) '+nonce));
    const directory=await find(new RegExp(folder));
    const id=web.windowId;
    const rows=[];
    const focus=windowId=>({op:'window',windowId,action:'focus'});
    const tab=key=>({op:'press',windowId:id,key});
    const steps=[focus(id),tab('ctrl+1'),tab('ctrl+2'),tab('ctrl+1')];
    // Same MCP connection, same browser, same four actions. Alternate order.
    for (const batched of [false,true,true,false]) {
      const start=performance.now();
      if (batched) {
        const batch=await call('remote_batch',{steps});
        assert.equal(batch.results.length,steps.length);
      } else {
        for (const {op,...args} of steps) await call('remote_'+op,args);
      }
      const ms=Math.round(performance.now()-start);
      rows.push({mode:batched?'batch':'separate',ms});
      assert.equal((await find(new RegExp('Dispatch '+nonce))).windowId,id);
    }
    pass('Chrome 4 actions over warm MCP '+JSON.stringify(rows));
    const snap=await call('remote_snapshot',{windowId:id,query:'Review '+nonce,deep:true});
    const button=snap.controls.find(c=>c.role==='button'&&c.ref);
    assert.ok(button,'Chrome page button not published');
    const review=await call('remote_batch',{steps:[{op:'click',ref:button.ref},{op:'snapshot',windowId:id}],waitFor:'Reviewed'});
    assert.equal(review.observed,true);
    assert.ok(review.results.at(-1).controls.some(c=>c.name==='Reviewed'));
    await call('remote_batch',{steps:[focus(id),tab('ctrl+2'),tab('pagedown')]});
    assert.equal((await find(new RegExp('Orders '+nonce))).windowId,id);
    const ids=[id,directory.windowId,editor.windowId];
    const start=performance.now();
    const {snapshots}=await call('remote_snapshot',{windowIds:ids});
    for (const [i,snap] of snapshots.entries()) {
      assert.equal(snap.windowId,ids[i]);
      assert.ok(snap.ok && snap.controls.length>0, 'Missing controls for app '+i+' '+JSON.stringify(snap.error));
    }
    pass('Chrome, Explorer and Notepad read in '+Math.round(performance.now()-start)+' ms');
    assert.ok(snapshots[1].controls.some(c=>/Dispatch|Orders/.test(c.name)),'Explorer did not expose the report files');
    const view=await call('remote_batch',{steps:[focus(directory.windowId),focus(editor.windowId),focus(id),{op:'windows'}]});
    assert.ok(view.results.at(-1).windows.some(w=>w.windowId===id&&w.focused));
    await call('remote_press',{windowId:id,key:'ctrl+shift+w'});
    pass('Switched apps, checked foreground and closed isolated Chrome');
  } finally {
    await chrome.close().catch(()=>{});
  }
}
