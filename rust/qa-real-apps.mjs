// Real apps, driven through the ten plain tools (`mcp local`) on a throwaway computer.
// Never on a computer somebody uses: it opens apps, types and saves files.
//   node rust/qa-real-apps.mjs CLIENT --disposable
// Prints every call with its time and answer, and at the end what worked. Exit code 1 if anything did not.
import { spawn, execFileSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';

const [bin, flag] = process.argv.slice(2);
if (flag !== '--disposable') throw Error('Only on a throwaway computer: add --disposable');
process.env.ZOOP_AGENT ??= 'qa'; // raw reads below are the same agent's
const win = process.platform === 'win32', mod = win ? 'ctrl' : 'cmd';
const max = Number(process.env.MAX ?? 1800);

// ---- one session of the small-model tools ----
const p = spawn(bin, ['mcp', 'local'], { stdio: ['pipe', 'pipe', 'inherit'] });
let buf = '', n = 0;
const waiting = new Map();
p.stdout.on('data', (d) => { buf += d; for (let i; (i = buf.indexOf('\n')) >= 0;) { const m = JSON.parse(buf.slice(0, i)); buf = buf.slice(i + 1); waiting.get(m.id)?.(m); } });
const rpc = (method, params) => new Promise((ok, no) => {
  const id = ++n, late = setTimeout(() => no(Error(`${method} took over 100 s`)), 100_000);
  waiting.set(id, (m) => { clearTimeout(late); ok(m); });
  p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
});
const times = [];
async function call(name, args = {}) {
  const t = Date.now(), { result, error } = await rpc('tools/call', { name, arguments: args });
  const text = result?.content?.[0]?.text ?? JSON.stringify(error), ms = Date.now() - t;
  times.push([name, ms]);
  console.log(`\n>>> ${name} ${JSON.stringify(args)}  [${ms} ms${result?.isError ? ', error' : ''}]\n${text.slice(0, max)}${text.length > max ? `\n… ${text.length} characters` : ''}`);
  if (/^Window w-/m.test(text)) last = text;
  return { text, failed: !!result?.isError, ms };
}
// RAW=folder keeps what the engine itself reads from each window, for tests with real content.
// It replaces the names given before, so only when a job is over, or before a new read.
let looks = 0, last = '';
function keep() {
  const id = last.match(/^Window (w-\d+)/m)?.[1];
  if (!process.env.RAW || !id) return;
  mkdirSync(process.env.RAW, { recursive: true });
  try { writeFileSync(join(process.env.RAW, `${++looks}-${id}.json`), execFileSync(bin, ['--json', 'local', 'snapshot', id], { maxBuffer: 1e8 })); } catch (e) { console.log(`   [raw] ${e.message.slice(0, 200)}`); }
}
const results = [];
async function job(name, run) {
  console.log(`\n================ ${name}`);
  let problem = '';
  try { await run(); } catch (e) { problem = String(e.message ?? e).slice(0, 300); }
  keep();
  results.push([name, problem]);
  console.log(problem ? `---- NOT OK: ${problem}` : '---- ok');
}
const need = (yes, what) => { if (!yes) throw Error(what); };
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(check, seconds = 8) { for (let i = 0; i < seconds * 5; i++) { if (check()) return true; await pause(200); } return false; }

// ---- a small website that remembers what was done on it ----
const done = [];
const rows = Array.from({ length: 220 }, (_, i) => `<tr><td>Invoice ${1000 + i}</td><td>${i * 7 + 3}.00</td><td><button onclick="did('open ${1000 + i}')">Open</button></td></tr>`).join('');
const pages = {
  '/form': `<title>Sign up</title><h1>New customer</h1><form onsubmit="event.preventDefault();did('form '+[...new FormData(this)].map(x=>x.join('=')).join('&'));document.querySelector('#s').textContent='Saved, thank you'">
<p><label>Full name <input name=name></label><p><label>Email <input name=email type=email></label>
<p><label>Country <select name=country><option>Austria<option>India<option>Peru</select></label>
<p><label><input type=checkbox name=news> Send me news</label><p><label>Notes <textarea name=notes></textarea></label>
<p><button type=button onclick="did('cancel')">Cancel</button> <button>Submit</button></form><p id=s></p>`,
  '/todo': `<title>My tasks</title><h1>My tasks</h1><ul>${['Buy stamps', 'Pay rent', 'Call mum'].map((t) => `<li><span>${t}</span> <button onclick="did('delete ${t}');this.parentNode.remove()">Delete</button></li>`).join('')}</ul>`,
  '/table': `<title>Invoices</title><h1>Invoices</h1><table><tr><th>Invoice<th>Sum<th>Do</tr>${rows}</table>`,
  '/slow': `<title>Report</title><h1>Report</h1><button onclick="setTimeout(()=>{document.querySelector('p').textContent='Report ready: 42 pages'},2500)">Make report</button><p>Nothing yet</p>`,
};
const server = createServer((q, r) => {
  const url = new URL(q.url, 'http://x');
  if (url.pathname === '/did') { done.push(url.searchParams.get('w')); console.log(`   [page] ${done.at(-1)}`); return r.end('ok'); }
  const page = pages[url.pathname];
  r.writeHead(page ? 200 : 404, { 'content-type': 'text/html; charset=utf-8' });
  r.end(page ? `<!doctype html><meta charset=utf-8><script>const did=(w)=>fetch('/did?w='+encodeURIComponent(w))</script>${page}` : '');
}).listen(0, '127.0.0.1');
await new Promise((r) => server.once('listening', r));
const site = `http://127.0.0.1:${server.address().port}`;
const has = (w) => until(() => done.some((d) => d.includes(w)));

await rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'qa', version: '1' } });
const folder = mkdtempSync(join(tmpdir(), 'zoop-qa-'));

await job('list the windows', async () => { const r = await call('list_windows'); need(!r.failed, 'no list'); });

await job('fill in a web form', async () => {
  let r = await call('open_website', { url: `${site}/form` });
  if (/choose its browser window/.test(r.text)) { const id = r.text.match(/(w-\d+)[^\n]*(Sign up|Edge|Safari|Chrome)/)?.[1]; r = await call('read_window', { window: id }); }
  if (!/Full name/.test(r.text)) { await call('wait_for', { text: 'Full name' }); r = await call('read_window'); }
  need(/Full name/.test(r.text), 'the form is not shown');
  await call('type_text', { control: 'Full name', text: 'Ana Lopes' });
  await call('type_text', { control: 'Email', text: 'ana@lopes.example' });
  r = await call('select_option', { control: 'Country', option: 'Indonesia' });
  need(r.failed && /India/.test(r.text.split('\n')[0]), 'a wrong option does not get the right ones');
  await call('select_option', { control: 'Country', option: 'India' });
  await call('click', { control: 'Send me news' });
  await call('type_text', { control: 'Notes', text: 'Calls "after" 5 & before 7: ünïcode ok' });
  r = await call('click', { control: 'Submit' });
  need(await has('form '), 'the form was not sent');
  const sent = done.find((d) => d.startsWith('form '));
  for (const part of ['name=Ana Lopes', 'email=ana@lopes.example', 'country=India', 'news=on', 'notes=Calls "after" 5 & before 7: ünïcode ok']) need(sent.includes(part), `missing ${part} in ${sent}`);
  need(/Saved, thank you/.test(r.text) || /Saved, thank you/.test((await call('read_window')).text), 'the answer of the page is not shown');
  need(!done.includes('cancel'), 'Cancel was pressed');
});

await job('the right one of three equal buttons', async () => {
  let r = await call('open_website', { url: `${site}/todo` });
  if (!/Pay rent/.test(r.text)) { await call('wait_for', { text: 'Pay rent' }); r = await call('read_window'); }
  r = await call('click', { control: 'Delete' });
  need(r.failed && !done.some((d) => d.startsWith('delete')), 'one was pressed without knowing which');
  const line = r.text.split('\n').find((l) => /^\W*button "Delete".*Pay rent/.test(l));
  need(line, 'the rows are not named');
  await call('click', { control: line.replace(/^[-\s]*/, '') });
  need(await has('delete Pay rent'), 'the right row was not deleted');
  need(done.filter((d) => d.startsWith('delete')).length === 1, 'more than one was deleted');
});

await job('a long page', async () => {
  let r = await call('open_website', { url: `${site}/table` });
  r = await call('read_window', { find: 'Invoice 1187' });
  need(/1187/.test(r.text), 'row 1187 was not found');
  const line = r.text.split('\n').find((l) => /^\W*button "Open".*1187/.test(l));
  r = await call('click', { control: line ? line.trim() : 'Open in row "Invoice 1187"' });
  need(await has('open 1187'), 'the right row was not opened');
});

await job('wait for something slow', async () => {
  await call('open_website', { url: `${site}/slow` });
  await call('click', { control: 'Make report' });
  const r = await call('wait_for', { text: 'Report ready' });
  need(/42 pages/.test(r.text), 'it did not wait');
});

// The usual place of a browser while somebody works: behind the window they work in.
await job('a web form behind another window', async () => {
  done.length = 0;
  const note = join(folder, 'in-front.txt');
  writeFileSync(note, 'In front');
  await call('open_website', { url: `${site}/form` });
  if (win) spawn('cmd', ['/c', 'start', '/max', 'notepad', note], { detached: true, stdio: 'ignore' }).unref(); else execFileSync('open', ['-a', 'TextEdit', note]);
  await pause(3000);
  if (win) {
    // Windows lets nobody but the person take the front, except just after a key.
    const front = `Add-Type -Name U -Namespace Z -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();'
$h = (Get-Process notepad | ? { $_.MainWindowTitle -match 'in-front' } | select -First 1).MainWindowHandle
[Z.U]::keybd_event(0x12,0,0,0); [Z.U]::SetForegroundWindow($h) | Out-Null; [Z.U]::keybd_event(0x12,0,2,0); Start-Sleep 1; [Z.U]::GetForegroundWindow() -eq $h`;
    const covered = execFileSync('powershell', ['-NoProfile', '-Command', front], { encoding: 'utf8' }).trim();
    console.log(`   [covered] ${covered}`);
    need(covered === 'True', 'the test could not cover the browser');
    await pause(3000);
  }
  let r = await call('read_window', { window: 'Sign up' });
  need(/Full name/.test(r.text), 'the form is not readable there');
  r = await call('click', { control: 'Send me news' });
  need(!r.failed, 'the box was not checked');
  await call('type_text', { control: 'Full name', text: 'Ben Okri' });
  r = await call('select_option', { control: 'Country', option: 'peru' });
  need(!r.failed, 'the country was not chosen');
  await call('click', { control: 'Submit' });
  need(await has('form '), 'the form was not sent');
  const sent = done.find((d) => d.startsWith('form '));
  for (const part of ['name=Ben Okri', 'country=Peru', 'news=on']) need(sent.includes(part), `missing ${part} in ${sent}`);
});

await job('an app that is already open', async () => {
  const r = await call('open_app', { name: win ? 'Notepad' : 'TextEdit' });
  need(!r.failed && /In front/.test(r.text), 'its text is not shown');
  try { win ? execFileSync('taskkill', ['/f', '/im', 'notepad.exe'], { stdio: 'ignore' }) : execFileSync('pkill', ['-x', 'TextEdit']); } catch {}
  await pause(1500);
});

const editor = win ? 'Notepad' : 'TextEdit', words = 'Milk, eggs and 2 lemons';
await job(`write and save in ${editor}`, async () => {
  let r = await call('open_app', { name: editor });
  if (!win && /New Document/.test(r.text)) r = await call('click', { control: 'New Document' });
  r = await call('type_text', { text: words });
  if (r.failed) { const box = r.text.match(/^text box "([^"]+)"/m)?.[1]; r = await call('type_text', { control: box, text: words }); }
  need(/2 lemons/.test(r.text) || /2 lemons/.test((await call('read_window')).text), 'the text is not there');
  r = await call('press_key', { key: `${mod}+s` });
  if (!/Save/.test(r.text)) await pause(1500);
  keep();
  r = await call('read_window');
  const file = join(win ? folder : homedir(), 'zoop-list.txt');
  const name = r.text.match(/(?:File name|Save As)[^"\n]*/)?.[0].replace(/:$/, '') ?? (win ? 'File name' : 'Save As');
  r = await call('type_text', { control: win ? 'File name:' : name, text: win ? file : 'zoop-list' });
  if (r.failed && win) r = await call('type_text', { control: 'File name', text: file });
  r = await call('click', { control: 'Save' });
  if (r.failed) { const line = r.text.split('\n').find((l) => /button "Save"/.test(l)); if (line) r = await call('click', { control: line.trim() }); }
  need(await until(() => existsSync(file) || (!win && existsSync(join(homedir(), 'Documents', 'zoop-list.rtf')))), `no file. ${readdirSync(folder)}`);
  if (win) need(readFileSync(file, 'utf8').includes(words), 'the file says something else');
});

await job('calculator', async () => {
  let r = await call('open_app', { name: 'Calculator' });
  need(!r.failed, 'no calculator here');
  for (const key of ['7', 'plus', '5', 'equals']) {
    const names = { 7: ['Seven', '7'], 5: ['Five', '5'], plus: ['Plus', 'Add', '+'], equals: ['Equals', '='] }[key];
    for (const c of names) { r = await call('click', { control: c }); if (!r.failed) break; }
    need(!r.failed, `no ${key}`);
  }
  need(/\b12\b/.test(r.text), '7 + 5 is not 12 here');
  // A Store app sleeps while it is minimized.
  r = await call('click', { control: r.text.match(/button "(Minimize[^"]*)"/)?.[1] ?? 'minimize' });
  await pause(6000);
  r = await call('open_app', { name: 'Calculator' });
  need(!r.failed && /\b12\b/.test(r.text) && /button "(Equals|=)"/.test(r.text), 'it did not wake up');
});

await job('settings', async () => {
  const r = await call('open_app', { name: win ? 'Settings' : 'System Settings' });
  need(!r.failed && /System|General|Network/.test(r.text), 'Settings is not readable');
  const f = await call('click', { control: win ? 'Personalization' : 'Appearance' });
  need(!f.failed && /Background|Themes|Colors|Appearance|Dark/.test(f.text), 'the section did not open');
});

await job('files', async () => {
  const r = await call('open_app', { name: win ? 'File Explorer' : 'Finder' });
  need(!r.failed && /Documents|Downloads|Desktop|This PC/.test(r.text), 'the file window is not readable');
});

p.kill();
server.close();
if (win) try { execFileSync('taskkill', ['/f', '/im', 'msedge.exe'], { stdio: 'ignore' }); } catch {}
const sorted = times.map(([, ms]) => ms).sort((a, b) => a - b);
console.log(`\n================ ${process.platform} ${process.arch}: ${results.filter(([, e]) => !e).length} of ${results.length} ok, ${times.length} calls, median ${sorted[sorted.length >> 1]} ms, slowest ${sorted.at(-1)} ms`);
for (const [name, problem] of results) console.log(`${problem ? 'NOT OK' : 'ok    '}  ${name}${problem ? `: ${problem}` : ''}`);
process.exit(results.some(([, e]) => e) ? 1 : 0);
