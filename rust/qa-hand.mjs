// Two throwaway computers, a Mac and a Windows PC. The person at one opens the live screen of the
// other and works there with their own mouse and keyboard. Then the other way round.
// Never on a computer somebody uses: it moves the real mouse, types and writes the list of linked
// computers.
//   ZOOP_QA_SEED=... node rust/qa-hand.mjs APP CLI --disposable
import { execFileSync, spawn } from 'node:child_process';
import { createHmac, createPrivateKey, createPublicKey } from 'node:crypto';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { open } from './qa-person.mjs';

const [app, cli, flag] = process.argv.slice(2), seed = process.env.ZOOP_QA_SEED;
if (flag !== '--disposable') throw Error('Only on a throwaway computer: add --disposable');
if (!seed || seed.length < 64) throw Error('The two computers need the same ZOOP_QA_SEED');
const win = process.platform === 'win32';
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const need = (yes, what) => { if (!yes) throw Error(what); };
const results = [];
async function job(name, run) {
  const t = Date.now();
  let problem = '';
  try { await run(); } catch (e) { problem = String(e.message ?? e).slice(0, 900); picture(`failed-${results.length}`); }
  results.push(problem);
  console.log(`${problem ? 'NOT OK ' : 'ok     '} ${name}  [${Date.now() - t} ms]${problem ? `\n        ${problem}` : ''}`);
}
const env = { ...process.env, ZOOP_AGENT: 'hand' };
delete env.ZOOP_QA_SEED;
function zoop(...args) {
  const t = Date.now();
  let out, bad = false;
  try { out = execFileSync(cli, args, { env, encoding: 'utf8', timeout: 120_000, stdio: ['ignore', 'pipe', 'pipe'] }); } catch (e) { out = `${e.stdout ?? ''}${e.stderr ?? ''}` || String(e); bad = true; }
  console.log(`  $ zoop ${args.join(' ').slice(0, 130)}  [${Date.now() - t} ms${bad ? ', refused' : ''}]\n    ${out.trim().slice(0, 500).replaceAll('\n', '\n    ')}`);
  return Object.assign(new String(out), { refused: bad });
}
async function until(check, seconds, what) {
  for (const t = Date.now(); Date.now() - t < seconds * 1000; await pause(400)) { const v = await check(); if (v) return v; }
  throw Error(what);
}
function picture(name) {
  mkdirSync('raw', { recursive: true });
  try {
    if (!win) return execFileSync('screencapture', ['-x', `raw/${name}.png`]);
    execFileSync('powershell', ['-NoProfile', '-Command', `Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen; $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); $i.Save("$pwd\\raw\\${name}.png")`]);
  } catch (e) { console.log('  no picture', String(e).slice(0, 200)); }
}

// ---- both know each other already
const key = (name) => createHmac('sha256', seed).update(name).digest();
const id = (name) => createPublicKey(createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), key(name)]), format: 'der', type: 'pkcs8' })).export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex');
const [me, other] = win ? ['PC', 'Mac'] : ['Mac', 'PC'];
const profile = win ? join(process.env.APPDATA, 'Zoop Lab') : join(homedir(), 'Library/Application Support/Zoop Lab');
const box = join(homedir(), 'zoop-hand'), far = win ? '/Users/runner/zoop-hand/' : 'C:\\Users\\runneradmin\\zoop-hand\\';
mkdirSync(box, { recursive: true });
const all = { see: true, apps: true, files: true, commands: true, ask: false };
win ? execFileSync('powershell', ['-NoProfile', '-Command', 'Get-Process zoop -ErrorAction SilentlyContinue | Stop-Process -Force']) : execFileSync('sh', ['-c', 'pkill -x zoop; exit 0']);
await pause(1500);
writeFileSync(join(profile, 'computers.json'), JSON.stringify({ key: key(me).toString('hex'), computers: [{ id: id(other), name: other, platform: win ? 'darwin' : 'win32', version: '', linked: Date.now(), seen: Date.now(), uses: all, lets: all }] }), { mode: 0o600 });
win ? spawn(app, ['--background'], { detached: true, stdio: 'ignore' }).unref() : execFileSync('open', ['-g', '-a', '/Applications/Zoop.app', '--args', '--background']);
/** What macOS asks the person: the local network, and once a month whether pictures are fine. */
function allow() {
  if (win) return;
  try {
    execFileSync('osascript', ['-e', `tell application "System Events"
repeat with p in (every process)
  try
    if exists (button "Allow" of window 1 of p) then click button "Allow" of window 1 of p
  end try
end repeat
end tell`], { stdio: 'ignore', timeout: 30_000 });
  } catch { /* No question. */ }
}
for (let i = 0; i < 4; i++) { await pause(1500); allow(); }
const person = open();
const [, , wide, high] = (await person('screen')).split(' ').map(Number);
console.log(`${me}, with a screen of ${wide} x ${high}`);
await job('the other computer is there', () => until(() => JSON.parse(zoop('computers')).computers?.some((c) => c.state === 'online'), 2700, `${other} did not come`));

const START = 'First line\nSecond line\nThird line\n';
/** This computer is used from the other one. Here is only looked at what came. */
async function used(turn) {
  const file = join(box, `text-${turn}.txt`), ready = join(box, `ready-${turn}.json`), done = join(box, `done-${turn}.txt`);
  writeFileSync(file, START);
  const area = [120, 120, 620, 420];
  win ? spawn('notepad', [file], { detached: true, stdio: 'ignore' }).unref() : execFileSync('open', ['-a', 'TextEdit', file]);
  await until(async () => (await person('place', ...area, `text-${turn}`)) === 'ok', 60, `text-${turn} did not open`);
  await pause(2500);
  const at = (await person.place(`text-${turn}`)) ?? area;
  writeFileSync(ready, JSON.stringify({ screen: [wide, high], at }));
  console.log('  ready', JSON.stringify(at));
  for (const t = Date.now(); !existsSync(done); await pause(1000)) {
    allow();
    const now = await person.place(`text-${turn}`);
    if (now) writeFileSync(join(box, `place-${turn}.json`), JSON.stringify(now));
    if (Date.now() - t > 600_000) throw Error('the other computer did not finish');
  }
  picture(`used-${turn}`);
}
/** The person here works on the other computer, in the live window. */
async function use(turn) {
  const at = {}, get = (name) => {
    const here = join(box, `got-${name}`);
    // The other one writes some of them all the time, and a file that changes on the way is refused.
    for (let i = 0; i < 4; i++) {
      rmSync(here, { force: true });
      const said = zoop('on', other, 'files', 'fetch', far + name, here);
      if (!said.refused) return readFileSync(here, 'utf8');
      if (!/changed while copying/.test(JSON.stringify(said))) return false;
    }
    return false;
  };
  await job(`${me} shows the screen of ${other}, with the mouse and keyboard in hand`, async () => {
    Object.assign(at, JSON.parse(await until(() => get(`ready-${turn}.json`), 600, 'the other one is not ready')));
    const said = zoop('on', other, 'watch', '--control');
    need(!said.refused && JSON.parse(said).control === true, 'no window');
    at.view = await person.find(`The screen of ${other}, live`, 60);
    await person.find('Stop', 30);
    await pause(1500);
    at.view = await person.find(`The screen of ${other}, live`);
    console.log('  the picture is at', JSON.stringify(at.view));
    picture(`use-${turn}-1`);
  });
  if (!at.view) return;
  const spot = (x, y) => [at.view[0] + (x / at.screen[0]) * at.view[2], at.view[1] + (y / at.screen[1]) * at.view[3]].map(Math.round);
  /** In the text over there, below its last line. */
  const inside = spot(at.at[0] + at.at[2] * 0.6, at.at[1] + at.at[3] * 0.75);
  const mod = win ? 'ctrl' : 'cmd', save = async (what, wanted) => {
    await person('key', `${mod}+s`);
    let now;
    try { await until(() => { now = String(get(`text-${turn}.txt`)).replaceAll('\r\n', '\n'); return wanted(now); }, 20, ''); } catch { picture(`use-${turn}-${what}`); throw Error(`${what}: the file there says ${JSON.stringify(now)}`); }
  };
  await job('a picture of the other screen is a file here', async () => {
    const said = zoop('on', other, 'photo'), { path } = said.refused ? {} : JSON.parse(said);
    need(path && existsSync(path) && readFileSync(path).length > 5000, `no picture at ${path}`);
  });
  await job('a click and letters, also with accents', async () => {
    await person('click', ...inside);
    await pause(700);
    await person('text', 'By hand: café, größe, ñandú.');
    await person('key', 'return');
    await person('text', 'Second');
    await save('typed', (t) => t.replace(/\n$/, '') === `${START}By hand: café, größe, ñandú.\nSecond`);
  });
  await job('copy there, paste here, and the other way', async () => {
    await person('key', `${mod}+a`);
    await pause(400);
    await person('key', `${mod}+c`);
    const read = () => (win ? execFileSync('powershell', ['-NoProfile', '-Command', '[Console]::OutputEncoding = [Text.Encoding]::UTF8; Get-Clipboard -Raw'], { encoding: 'utf8' }) : execFileSync('pbpaste', { encoding: 'utf8', env: { ...process.env, LC_CTYPE: 'UTF-8' } }));
    await until(() => /ñandú\.\s+Second/.test(read()), 15, `the clipboard here has ${JSON.stringify(read())}`);
    win ? execFileSync('powershell', ['-NoProfile', '-Command', `Set-Clipboard "Pasted from here$([char]10)in two lines"`]) : execFileSync('pbcopy', { input: 'Pasted from here\nin two lines' });
    await person('key', `${mod}+v`);
    await pause(800);
    await save('pasted', (t) => t.trimEnd() === 'Pasted from here\nin two lines');
  });
  await job('a double click takes a word, and a drag moves the way it was', async () => {
    // The first word of the first line.
    // The place is that of the whole window on a Mac, and of what is below the menu bar on Windows.
    const top = win ? [at.at[0] + 30, at.at[1] + 38] : [at.at[0] + 25, at.at[1] + 9];
    let found;
    for (let dy = 0; dy <= 60 && !found; dy += 12) {
      await person('click', ...spot(top[0], top[1] + dy), 2);
      await pause(500);
      await person('text', 'Moved');
      await pause(300);
      await person('key', `${mod}+s`);
      await pause(1200);
      const now = String(get(`text-${turn}.txt`)).replaceAll('\r\n', '\n').trimEnd();
      console.log('   ', dy, JSON.stringify(now));
      // Windows takes the space behind a word too.
      if (now === `Moved${win ? ' ' : ''}from here\nin two lines`) { found = true; break; }
      await person('key', `${mod}+a`);
      await person('key', `${mod}+v`);
      await pause(500);
    }
    need(found, 'the word was not taken');
    const [x, y] = [at.at[0] + at.at[2] * 0.7, at.at[1] + (win ? 14 : -34)];
    picture(`use-${turn}-before-drag`);
    await person('down', ...spot(x, y));
    for (let i = 1; i <= 8; i++) { await person('move', ...spot(x + i * 10, y + i * 8)); await pause(40); }
    await person('up', ...spot(x + 80, y + 64));
    await pause(2500);
    picture(`use-${turn}-after-drag`);
    const then = JSON.parse(get(`place-${turn}.json`)), way = [then[0] - at.at[0], then[1] - at.at[1]];
    need(Math.abs(way[0] - 80) < 8 && Math.abs(way[1] - 64) < 8, `the window went ${way.join(', ')}`);
  });
  await job('how quick it is', async () => {
    // The whole way: a key here, the letter there, and saved.
    const t = Date.now();
    await person('key', win ? 'ctrl+a' : 'cmd+a');
    await person('text', 'x'.repeat(200));
    console.log(`  200 letters typed in ${Date.now() - t} ms`);
    await save('many', (s) => s.trimEnd() === 'x'.repeat(200));
    console.log(`  all there and saved after ${Date.now() - t} ms`);
  });
  await job('Stop gives it back, and the window closes', async () => {
    await person.press('Stop');
    await person.find('Use mouse and keyboard', 10);
    await person('click', ...inside);
    await person('text', 'not there');
    need(JSON.parse(zoop('on', other, 'watch', '--stop')).closed === true, 'the window was gone');
    await pause(1000);
    need(!/not there/.test(zoop('on', other, 'snapshot', '--app', win ? 'TextEdit' : 'Notepad')), 'it still typed there');
  });
  await job('the next time it only shows, where the window was left', async () => {
    const watch = (...how) => need(!zoop('on', other, 'watch', ...how).refused, 'refused');
    // The window, not the picture in it: that has other edges while the mouse is in hand.
    const frame = async () => { const at = await person.place('Live'); need(at, 'no window'); return at; };
    try {
      watch('--control');
      await person.find('Stop', 60);
      // Asked twice, it is still one wish.
      watch('--control');
      await pause(1500);
      const was = await frame(), bar = [was[0] + was[2] * 0.7, was[1] + (win ? -14 : 14)].map(Math.round);
      await person('down', ...bar);
      for (let i = 1; i <= 8; i++) { await person('move', bar[0] - i * 5, bar[1] + i * 4); await pause(40); }
      await person('up', bar[0] - 40, bar[1] + 32);
      await pause(800);
      const left = await frame();
      watch('--stop');
      await pause(1000);
      watch();
      await person.find('Use mouse and keyboard', 60);
      await pause(3000);
      await person.find('Use mouse and keyboard');
      const again = await frame();
      console.log('  was at', JSON.stringify(was), 'left at', JSON.stringify(left), 'opened at', JSON.stringify(again));
      need(Math.abs(left[0] - was[0]) > 15, 'the window was not moved');
      need([0, 1, 2, 3].every((i) => Math.abs(again[i] - left[i]) < 12), 'it opened somewhere else');
    } finally {
      // The other one has a "Stop" of its own on the screen as long as it is watched.
      zoop('on', other, 'watch', '--stop');
      await pause(1500);
    }
  });
  if (!win) await job('a shape of Paint stays pressed after a click', async () => {
    const of = (out) => /(@\w+:e\d+) switch \\?"Oval\\?"( checked)?/.exec(out);
    zoop('on', other, 'launch', 'Paint');
    const look = () => of(zoop('on', other, 'snapshot', '--app', 'mspaint', '--query', 'Oval'));
    let oval;
    try { oval = await until(look, 40, ''); } catch { return console.log('  no such Paint there'); }
    need(!zoop('on', other, 'click', oval[1]).refused, 'refused');
    need(look()?.[2], 'Oval is not chosen');
    zoop('on', other, 'tidy');
  });
  writeFileSync(join(box, 'over.txt'), 'over');
  zoop('on', other, 'files', 'send', join(box, 'over.txt'), `${far}done-${turn}.txt`);
}
for (const [turn, driver] of ['PC', 'Mac'].entries()) await (driver === me ? use(turn) : job(`${me} is used from ${other}`, () => used(turn)));
// The other one may still need the last answer.
await pause(8000);
person.end();
const bad = results.filter(Boolean).length;
console.log(`\n${results.length - bad} of ${results.length} worked`);
process.exit(bad ? 1 : 0);
