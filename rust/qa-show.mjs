// The person at a throwaway computer shows something, and Zoop follows it, learns it and does it
// again. Never on a computer somebody uses: it moves the real mouse and types.
//   node rust/qa-show.mjs CLI --disposable
import { execFileSync, spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { mkdirSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { open } from './qa-person.mjs';

const [cli, flag] = process.argv.slice(2);
if (flag !== '--disposable') throw Error('Only on a throwaway computer: add --disposable');
const win = process.platform === 'win32';
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const need = (yes, what) => { if (!yes) throw Error(what); };
const results = [];
async function job(name, run) {
  const t = Date.now();
  let problem = '';
  try { await run(); } catch (e) { problem = String(e.message ?? e).slice(0, 900); }
  results.push(problem);
  console.log(`${problem ? 'NOT OK ' : 'ok     '} ${name}  [${Date.now() - t} ms]${problem ? `\n        ${problem}` : ''}`);
}
const env = { ...process.env, ZOOP_AGENT: 'show' };
/** The answer as it is read, not as it is sent: quotes without strokes. */
const read = (out, more) => Object.assign(new String(out.replaceAll('\\"', '"')), { raw: out }, more);
const say = (args, out, t, bad) => console.log(`  $ zoop ${args.join(' ').slice(0, 150)}  [${Date.now() - t} ms${bad ? ', refused' : ''}]\n    ${out.trim().slice(0, 1800).replaceAll('\n', '\n    ')}`);
function zoop(...args) {
  const t = Date.now();
  let out, bad = false;
  try { out = execFileSync(cli, args, { env, encoding: 'utf8', timeout: 120_000, stdio: ['ignore', 'pipe', 'pipe'] }); } catch (e) { out = `${e.stdout ?? ''}${e.stderr ?? ''}` || String(e); bad = true; }
  say(args, out, t, bad);
  return read(out, { refused: bad });
}
/** Goes on while the person does something. */
function meanwhile(...args) {
  const t = Date.now(), p = spawn(cli, args, { env, stdio: ['ignore', 'pipe', 'pipe'] });
  let out = '';
  for (const s of [p.stdout, p.stderr]) s.setEncoding('utf8').on('data', (d) => (out += d));
  return new Promise((ok) => p.on('close', (code) => { say(args, out, t, code); ok(read(out, { at: Date.now(), refused: code !== 0 })); }));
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

// ---- a small web app of the person, for invoices
const sent = [];
/** When the person did what a rule waits for. */
let since = 0;
const server = createServer((q, r) => {
  const u = new URL(q.url, 'http://x');
  if (u.pathname === '/add') { sent.push(Object.fromEntries(u.searchParams)); console.log('    the page got', JSON.stringify(sent.at(-1))); return r.end('ok'); }
  if (u.pathname === '/saw') { if (since) console.log(`    ${Date.now() - since} ms: ${u.searchParams.get('what')}`); return r.end('ok'); }
  r.setHeader('content-type', 'text/html');
  r.end(`<!doctype html><meta charset="utf-8"><title>Invoices</title><style>body{font:18px sans-serif;margin:40px}label{display:block;margin:14px 0}input,select,button{font:inherit;padding:8px}</style>
<h1>New invoice</h1><form><label>Client <input name="client" aria-label="Client" autocomplete="off"></label><label>Amount <input name="amount" aria-label="Amount" autocomplete="off"></label>
<label>Password <input name="secret" type="password" aria-label="Password" autocomplete="off"></label>
<button type="button" id="add">Add invoice</button> <button type="button">Same again</button></form><ul></ul>
<script>for(const w of ['focusin','input','click'])addEventListener(w,e=>fetch('/saw?what='+w+' '+(e.target.ariaLabel??e.target.textContent??'').slice(0,20)),true);for(const w of ['blur','focus'])addEventListener(w,e=>e.target===window&&fetch('/saw?what=window '+w));add.onclick=async()=>{const f=document.forms[0];await fetch('/add?'+new URLSearchParams({client:f.client.value,amount:f.amount.value}));document.querySelector('ul').innerHTML+='<li>'+f.client.value+' '+f.amount.value;f.reset()}</script>`);
}).listen(0, '127.0.0.1');
await new Promise((ok) => server.once('listening', ok));
const url = `http://127.0.0.1:${server.address().port}/`, browser = win ? 'Edge' : 'Safari';
const person = open();
win ? spawn('cmd', ['/c', 'start', 'msedge', '--no-first-run', url], { detached: true, stdio: 'ignore' }).unref() : execFileSync('open', ['-a', 'Safari', url]);
await pause(6000);

const last = (list) => JSON.stringify(list.at(-1));
await job('Zoop tells what the person does, as text', async () => {
  need(!zoop('local', 'follow', '--wait', '1').refused, 'cannot follow');
  await person.press('Client');
  await pause(400);
  await person('text', 'Rossi');
  await person('key', 'tab');
  await pause(250);
  await person('text', '120');
  await person.press('Add invoice');
  await pause(1200);
  picture('followed');
  need(last(sent) === '{"client":"Rossi","amount":"120"}', `the person could not do it: ${last(sent)}`);
  const out = String(zoop('local', 'follow', '--wait', '3'));
  for (const what of [/typed "Rossi" in[^\n]*Client/i, /typed "120" in[^\n]*Amount/i, /clicked button "Add invoice"/i]) need(what.test(out), `it does not say ${what}`);
  need(!/typed "Rossi"/.test(zoop('local', 'follow', '--wait', '1')), 'it says the same twice');
});
await job('it waits for one thing, and says so at once', async () => {
  const until = meanwhile('local', 'follow', '--until', 'clicks Same again', '--wait', '40');
  await pause(1500);
  await person.press('Client');
  await pause(700);
  await person.press('Same again');
  const t = Date.now(), out = await until;
  console.log(`  it answered ${out.at - t} ms after the click`);
  need(/Same again/.test(out) && !/not yet/i.test(out), 'it did not notice');
  need(out.at - t < 3000, 'it took too long');
});
await job('a shortcut pressed twice starts it, one press does not', async () => {
  const keys = win ? 'f8' : 'ctrl+alt+j';
  const until = meanwhile('local', 'follow', '--until', `I double-press ${keys}`, '--wait', '40');
  await pause(1500);
  await person('key', keys);
  await pause(1500);
  const t = Date.now();
  await person('key', keys);
  await pause(120);
  await person('key', keys);
  const out = await until;
  console.log(`  it answered ${out.at - t} ms after the keys`);
  need(/twice/.test(out) && !/not yet/i.test(out), 'it did not notice');
  need(out.at > t && out.at - t < 3000, 'it answered at the wrong moment');
});
await job('a password is not told', async () => {
  await person.press('Password');
  await pause(400);
  await person('text', 'hunter2');
  await person.press('Client');
  await pause(1500);
  need(!/hunter2/.test(zoop('local', 'follow', '--wait', '2', '--all')), 'the password was read');
});
await job('what the person did becomes a routine', async () => {
  const out = String(zoop('local', 'follow', '--all', '--wait', '0'));
  const lines = [...out.matchAll(/^\s*"?(\d+)[ .:]+(.*)$/gm)].map((m) => [Number(m[1]), m[2]]);
  const [from, to] = [lines.find((l) => /Rossi/.test(l[1])), lines.find((l) => /"Add invoice"/.test(l[1]))];
  need(from && to, 'no numbers in front of the steps');
  const saved = zoop('local', 'routine', 'save', 'Invoice', '--from', String(from[0]), '--to', String(to[0]));
  need(!saved.refused, 'not saved');
  const shown = String(zoop('local', 'routine', 'show', 'Invoice'));
  need(/Rossi/.test(shown) && /120/.test(shown) && /Add invoice/.test(shown), 'steps are missing');
});
await job('the routine does it again, with other texts', async () => {
  const n = sent.length;
  // Not "zoop", which holds up the page that is asked for here.
  need(!(await meanwhile('local', 'routine', 'run', 'Invoice', '--set', 'Client=Bianchi', '--set', 'Amount=75')).refused, 'it did not run');
  await pause(800);
  picture('again');
  need(sent.length === n + 1 && last(sent) === '{"client":"Bianchi","amount":"75"}', `the page got ${last(sent)}`);
});
await job('one step can be changed', async () => {
  const answer = zoop('local', 'routine', 'show', 'Invoice'), shown = String(answer);
  const step = shown.split('\n').map((l) => /^\s*"?(\d+)[ .:]+.*120/.exec(l)?.[1]).find(Boolean) ?? String(JSON.parse(answer.raw).steps.findIndex((s) => /120/.test(JSON.stringify(s))) + 1);
  need(!zoop('local', 'routine', 'change', 'Invoice', step, '{"text":"99"}').refused, 'not changed');
  const n = sent.length;
  need(!(await meanwhile('local', 'routine', 'run', 'Invoice')).refused, 'it did not run');
  await pause(800);
  need(sent.length === n + 1 && last(sent) === '{"client":"Rossi","amount":"99"}', `the page got ${last(sent)}`);
});
let rule = '';
await job('"when I do this, you do that": no agent runs, and it happens', async () => {
  zoop('local', 'follow', '--stop');
  const made = zoop('local', 'routine', 'when', 'I click Same again', 'do', 'Invoice');
  need(!made.refused, 'no rule');
  const n = sent.length;
  await pause(1000);
  await person.press('Same again');
  since = Date.now();
  while (sent.length === n && Date.now() - since < 40_000) await pause(100);
  const took = Date.now() - since;
  since = 0;
  console.log(`  it was done ${took} ms after the click`);
  await pause(3000);
  picture('rule');
  rule = /"id": ?"?([\w-]+)|rule ([\w-]+)/i.exec(zoop('local', 'routine', 'list'))?.slice(1).find(Boolean);
  need(sent.length === n + 1 && last(sent) === '{"client":"Rossi","amount":"99"}', `${sent.length - n} times, and the page got ${last(sent)}`);
  need(rule, 'the list does not show the rule');
  need(took < 15_000, `it took ${took} ms`);
});
await job('a rule that is off does nothing, and what is deleted is gone', async () => {
  need(!zoop('local', 'routine', 'rule', rule, 'off').refused, 'cannot turn it off');
  const n = sent.length;
  await person.press('Same again');
  await pause(5000);
  need(sent.length === n, 'it ran');
  need(!zoop('local', 'routine', 'delete', 'Invoice').refused && !/Invoice/.test(zoop('local', 'routine', 'list')), 'still there');
});
await job('a small model does the same with two simple tools', async () => {
  const p = spawn(cli, ['mcp', 'local'], { env, stdio: ['pipe', 'pipe', 'inherit'] });
  let buf = '', id = 0;
  const waiting = new Map();
  p.stdout.on('data', (d) => { buf += d; for (let i; (i = buf.indexOf('\n')) >= 0;) { const m = JSON.parse(buf.slice(0, i)); buf = buf.slice(i + 1); waiting.get(m.id)?.(m); } });
  const rpc = (method, params) => new Promise((ok) => { waiting.set(++id, ok); p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n'); });
  const call = async (name, args) => { const t = Date.now(), m = await rpc('tools/call', { name, arguments: args }), text = m.result?.content?.[0]?.text ?? JSON.stringify(m.error); console.log(`  > ${name} ${JSON.stringify(args)}  [${Date.now() - t} ms]\n    ${text.slice(0, 900).replaceAll('\n', '\n    ')}`); return text; };
  await rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'qa', version: '1' } });
  const seen = call('watch_user', { until: 'clicks Add invoice' });
  await pause(2500);
  await person.press('Client');
  await pause(400);
  await person('text', 'Verdi');
  await person('key', 'tab');
  await pause(250);
  await person('text', '10');
  await person.press('Add invoice');
  need(/Add invoice/.test(await seen), 'watch_user did not see it');
  await call('watch_user', { stop: true });
  need(!/no routine|error/i.test(await call('routine', { action: 'save', name: 'Small' })), 'not saved');
  const n = sent.length;
  await call('routine', { action: 'do', name: 'Small', values: { Amount: '20' } });
  await pause(800);
  need(sent.length === n + 1 && last(sent) === '{"client":"Verdi","amount":"20"}', `the page got ${last(sent)}`);
  await call('routine', { action: 'delete', name: 'Small' });
  p.stdin.end();
});
person.end();
server.close();
const bad = results.filter(Boolean).length;
console.log(`\n${results.length - bad} of ${results.length} worked`);
process.exit(bad ? 1 : 0);
