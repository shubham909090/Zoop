// Run from the repository root. Requires qa/session dependencies, Chrome and
// an installed CLI tarball. No public signaling, guest apps or OS permissions.
import { strict as assert } from 'node:assert';
import { chmodSync, statSync, mkdtempSync, mkdirSync, writeFileSync, rmSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { execFileSync } from 'node:child_process';
import { setTimeout as sleep } from 'node:timers/promises';
import { PeerServer } from 'peer';
import { chromium } from 'playwright-core';
import { build } from 'esbuild';
import pty from 'node-pty';

const cli = resolve(process.argv[2] || 'release/cli/zoop.cjs');
const root = mkdtempSync(join(tmpdir(), 'zoop-test-'));
const env = { ...process.env, HOME: root, APPDATA: root, USERPROFILE: root };
delete env.PAIRKITE_PROFILE;
const folder = join(
  root,
  ...(process.platform === 'win32' ? [] : ['Library', 'Application Support']),
  'Zoop CLI',
  'peer',
);
const run = (...args) =>
  JSON.parse(
    execFileSync(process.execPath, [cli, ...args], {
      env,
      timeout: 8000,
      encoding: 'utf8',
      stdio: ['pipe', 'pipe', 'pipe'],
    }),
  );
const bundle = async (source) =>
  (
    await build({
      stdin: { contents: source, resolveDir: process.cwd() },
      bundle: true,
      write: false,
      platform: 'browser',
    })
  ).outputFiles[0].text;
const children = new Set();
async function until(predicate, label) {
  const start = Date.now();
  while (!(await predicate())) {
    if (Date.now() - start > 12000) throw Error('Timeout waiting for ' + label);
    await sleep(40);
  }
}
function launch(...args) {
  let log = '',
    ended = false;
  const child = pty.spawn(process.execPath, [cli, ...args], { env, cols: 200, rows: 25 });
  children.add(child);
  child.onData((s) => {
    log += s;
  });
  child.onExit(() => {
    ended = true;
    children.delete(child);
  });
  return {
    child,
    read: () => log,
    wait: (text) =>
      until(() => {
        if (ended && !log.includes(text)) throw Error(log.replace(/WH2-\S+/g, '[redacted]'));
        return log.includes(text);
      }, text),
    exited: () => until(() => ended, 'exit'),
  };
}

let browser, server;
const helperPath = resolve('node_modules/node-pty/prebuilds/darwin-' + process.arch + '/spawn-helper');
const mode = process.platform === 'darwin' ? statSync(helperPath).mode : 0;
if (mode) chmodSync(helperPath, mode | 0o100);
try {
  const { InviteKey } = await import('../../src/main/auth.ts');
  const { key, invite } = InviteKey.generate();
  server = await new Promise((resolve) =>
    PeerServer({ host: '127.0.0.1', port: 0, path: '/', key: 'peerjs' }, resolve),
  );
  const peerServer = { host: '127.0.0.1', port: server.address().port, path: '/', secure: false, key: 'peerjs' };
  const iceServers = [{ urls: 'stun:127.0.0.1:9' }];
  mkdirSync(folder, { recursive: true });
  writeFileSync(join(folder, 'network.json'), JSON.stringify({ peerServer, iceServers }));
  browser = await chromium.launch({ channel: 'chrome', headless: true });
  const host = await browser.newPage();
  await host.addScriptTag({
    content: await bundle(`
    import {Peer} from 'peerjs';
    import {Link} from './src/renderer/link';
    window.accept=(id,server,iceServers)=>new Promise((resolve,reject)=>{
      const peer=window.peer=new Peer(id,{...server,config:{iceServers}});
      peer.on('open',()=>resolve(true));peer.on('error',e=>reject(String(e)));
      peer.on('connection',conn=>{
        const link=window.link=new Link(conn);
        window.received=[];
        link.onMessage(m=>{
          window.received.push(m.t);
          if(m.t==='hello')window.hello={...m,transcript:link.transcript('host')};
          if(m.t==='req')link.send({t:'res',id:m.id,response:{ok:true,result:{windows:[{windowId:'w-1',app:'Test',title:'Fixture'}]}}});
          if(m.t==='watch'){
            const jpeg=document.createElement('canvas').toDataURL('image/jpeg').split(',')[1];
            window.listen = m.listen === true;
            if (window.listen) window.everListened = true;
            link.send({ t: 'watched', id: m.id, jpeg, sound: true, pcm: window.listen ? 'AQACAA==' : undefined });
          }
        });
      });
    });
  `),
  });
  await host.evaluate((a) => window.accept(...a), [key.peerId, peerServer, iceServers]);
  const helper = launch('join');
  await helper.wait('hidden');
  helper.child.write(invite + '\r');
  await helper.wait('Compare this code');
  await host.waitForFunction(() => !!window.hello, null, { timeout: 5000 });
  const hello = await host.evaluate(() => window.hello);
  assert(key.verify('helper', hello.transcript, hello.proof));
  assert(helper.read().includes(key.verificationCode(hello.transcript)));
  assert(!helper.read().includes(invite));
  assert.equal(run('peer', 'session').connected, false);
  const send = (m) => host.evaluate((m) => window.link.send(m), m);
  await send({
    t: 'welcome',
    name: 'Fixture',
    proof: key.proof('host', hello.transcript),
    grants: { view: true },
    screen: 'sharing',
    liveView: 1,
    liveAudio: 1,
  });
  await helper.wait('Connected.');
  assert.equal(run('peer', 'windows').windows[0].app, 'Test');
  const calls = ['remote_session', 'remote_windows'].map((name, id) =>
    JSON.stringify({ jsonrpc: '2.0', id, method: 'tools/call', params: { name, arguments: {} } }),
  );
  const result = execFileSync(process.execPath, [cli, 'peer', 'mcp'], {
    env,
    timeout: 8000,
    encoding: 'utf8',
    input: calls.join('\n') + '\n',
  })
    .trim()
    .split('\n')
    .map((row) => JSON.parse(row));
  assert.equal(result.length, 2);
  assert.equal(JSON.parse(result.find((row) => row.id === 1).result.content[0].text).windows[0].app, 'Test');
  const view = launch('watch');
  await view.wait('http://');
  const url = view.read().match(/http:\/\/127\.0\.0\.1:\d+\/#\w+/)[0];
  const page = await browser.newPage();
  await page.addInitScript(() => {
    const start = AudioBufferSourceNode.prototype.start;
    AudioBufferSourceNode.prototype.start = function (...args) {
      window.rendered = this.buffer?.sampleRate === 24000 && this.buffer?.length === 2;
      return start.apply(this, args);
    };
  });
  await page.goto(url);
  await page.waitForFunction(() => document.querySelector('img')?.naturalWidth > 0, null, { timeout: 6000 });
  await page.waitForSelector('button:visible', { timeout: 3000 });
  assert.equal(await host.evaluate(() => !!window.everListened), false);
  await page.click('button');
  await page.waitForFunction(() => window.rendered === true, null, { timeout: 3000 });
  assert.equal(await host.evaluate(() => window.listen), true);
  await page.click('button');
  await host.waitForFunction(() => window.listen === false, null, { timeout: 3000 });
  console.log('PASS · CLI viewer starts muted, Listen starts PCM playback, Mute stops audio requests');
  assert.equal(page.url(), new URL(url).origin + '/');
  assert.equal((await fetch(new URL(url).origin + '/frame', { method: 'POST' })).status, 403);
  assert.equal(run('peer', 'windows').windows.length, 1);
  await send({ t: 'control', turn: crypto.randomUUID(), local: true, screen: 'sharing' });
  await view.exited();
  assert.equal(run('peer', 'session').stage, 'owner-control');
  assert.throws(() => run('peer', 'windows'));
  await send({ t: 'control', turn: crypto.randomUUID(), local: false, screen: 'sharing' });
  await helper.wait('Control returned');
  assert.equal(run('peer', 'windows').windows.length, 1);
  await send({ t: 'bye', reason: 'done' });
  await helper.exited();
  assert.throws(() => run('peer', 'session'));
  assert(!readdirSync(folder).includes('agent-endpoint.json'));
  assert(!readdirSync(join(folder, 'history'), { recursive: true }).some((p) => /\.(jpg|webm|mp4|part)$/.test(p)));
  const archive = launch('archive', 'list');
  await archive.exited();
  const past = JSON.parse(archive.read());
  assert.equal(past.length, 1);
  const review = launch('archive', 'share', past[0].id);
  await review.wait('One session shared');
  assert.equal(run('peer', 'history').session.id, past[0].id);
  assert.throws(() => run('peer', 'windows'));
  review.child.write('\x03');
  await review.exited();
  const clear = launch('archive', 'clear', past[0].id);
  await clear.wait('Type delete');
  clear.child.write('delete\r');
  await clear.exited();
  assert.equal(readdirSync(join(folder, 'history')).length, 0);
  const here = launch('here', 'start');
  await here.wait('hidden');
  here.child.write('view\r');
  await here.wait('Local view enabled');
  assert.equal(run('here', 'session').grants.interact, false);
  assert.throws(() => run('here', 'press', 'w-1', 'return'));
  assert.throws(() => run('peer', 'session'));
  here.child.write('\x03');
  await here.exited();
  assert.throws(() => run('here', 'session'));
  console.log(
    'PASS · installed CLI ↔ Chromium PeerJS, private invite, proof, consent, IPC, live viewer, handoff, archive sharing/deletion, local view-only and cleanup',
  );
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
} finally {
  if (mode) chmodSync(helperPath, mode);
  for (const child of children) child.kill();
  await browser?.close();
  server?.close();
  rmSync(root, { force: true, recursive: true });
}
// The dev PeerServer keeps a heartbeat even after closing its HTTP server.
process.exit(process.exitCode ?? 0);
