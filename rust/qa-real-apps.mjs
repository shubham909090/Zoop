// Real apps, driven through the plain tools (`mcp local`) on a throwaway computer.
// Never on a computer somebody uses: it opens apps, types and saves files.
//   node rust/qa-real-apps.mjs CLIENT --disposable
// Prints every call with its time and answer, and at the end what worked. Exit code 1 if anything did not.
import { spawn, execFile, execFileSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, renameSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { basename, join } from 'node:path';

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
  // Sent in the same moment, the next step would count as sent together with the failed one.
  if (result?.isError) await new Promise((r) => setTimeout(r, 500));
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
// ---- the person at this computer ----
const windows = () => JSON.parse(execFileSync(bin, ['--json', 'local', 'windows'], { encoding: 'utf8' })).windows;
// The pages in the browser window of the person. Edge greets a new computer with one of its own.
const pagesOf = (title) => {
  const id = windows().find((w) => title.test(w.title))?.windowId;
  return id ? JSON.parse(cli('snapshot', id, '--role', 'tab')).controls.map((c) => c.name) : [];
};
const front = () => windows().find((w) => w.focused)?.title ?? 'nothing';
function show(file) { win ? spawn('cmd', ['/c', 'start', '/max', 'notepad', file], { detached: true, stdio: 'ignore' }).unref() : execFileSync('open', ['-a', 'TextEdit', file]); }
// Works in the window with this title: it is in front, and a key was used just now.
function works(title) {
  if (!win) return;
  // Windows lets nobody but the person take the front, except just after a key.
  const script = `Add-Type -Name U -Namespace Z -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();'
for ($i = 0; !$h -and $i -lt 40; $i++) { if ($i) { Start-Sleep -Milliseconds 500 }; $h = (Get-Process notepad -ErrorAction SilentlyContinue | ? { $_.MainWindowTitle -match '${title}' } | select -First 1).MainWindowHandle }
[Z.U]::keybd_event(0x12,0,0,0); [Z.U]::SetForegroundWindow($h) | Out-Null; [Z.U]::keybd_event(0x12,0,2,0); Start-Sleep 1; [Z.U]::GetForegroundWindow() -eq $h`;
  const there = execFileSync('powershell', ['-NoProfile', '-Command', script], { encoding: 'utf8' }).trim();
  console.log(`   [in front] ${title}: ${there}`);
  need(there === 'True', 'the test could not put a window in front');
}
// Any key of theirs (F24 does nothing).
const touches = () => execFileSync('powershell', ['-NoProfile', '-Command', `Add-Type -Name K -Namespace Z -MemberDefinition '[DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, IntPtr e);'; [Z.K]::keybd_event(0x87,0,0,0); [Z.K]::keybd_event(0x87,0,2,0)`]);
const results = [];
// ONLY=words does the jobs with these words in their name.
const only = new RegExp(process.env.ONLY ?? '');
async function job(name, run) {
  if (!only.test(name)) return;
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
const kinds = { option: 'listbox', menuitem: 'menu', menuitemradio: 'menu', menuitemcheckbox: 'menu', tab: 'tablist', treeitem: 'tree', radio: 'radiogroup', checkbox: 'group', switch: 'group', gridcell: 'row', listitem: 'list', link: 'group', button: 'group' };
const pages = {
  '/form': `<title>Sign up</title><h1>New customer</h1><form onsubmit="event.preventDefault();did('form '+[...new FormData(this)].map(x=>x.join('=')).join('&'));document.querySelector('#s').textContent='Saved, thank you'">
<p><label>Full name <input name=name></label><p><label>Email <input name=email type=email></label>
<p><label>Country <select name=country><option>Austria<option>India<option>Peru</select></label>
<p><label><input type=checkbox name=news> Send me news</label> <label><input type=radio name=plan value=large> Large plan</label><p><label>Notes <textarea name=notes></textarea></label>
<p><button type=button onclick="did('cancel')">Cancel</button> <button>Submit</button></form><p id=s></p>`,
  '/todo': `<title>My tasks</title><h1>My tasks</h1><ul>${['Buy stamps', 'Pay rent', 'Call mum'].map((t) => `<li><span>${t}</span> <button onclick="did('delete ${t}');this.parentNode.remove()">Delete</button></li>`).join('')}</ul>`,
  '/table': `<title>Invoices</title><h1>Invoices</h1><table><tr><th>Invoice<th>Sum<th>Do</tr>${rows}</table>`,
  '/play': `<title>Play</title><h1>Play</h1><button ondblclick="did('double')">Card</button><p><input aria-label="Search" onkeydown="if(event.key==='Enter')did('search '+this.value)"><p><a href=/slow target=_blank>More</a>`,
  // Nothing here is a control: days, two boxes to drag, a drawing, a box that Enter sends.
  '/bare': `<title>Bare page</title><style>.g{display:grid;grid-template-columns:repeat(7,44px);gap:4px}.g div,.b{height:36px;display:grid;place-items:center;background:#dde}.b{width:90px;height:90px;display:inline-grid;margin:8px}</style><h1>March</h1><div class=g>${Array.from({ length: 31 }, (_, i) => `<div onclick="did('day ${i + 1}')">${i + 1}</div>`).join('')}</div>
<div><div class=b draggable=true ondragstart="event.dataTransfer.setData('text','A')">A</div><div class=b ondragover="event.preventDefault()" ondrop="event.preventDefault();did('dropped '+event.dataTransfer.getData('text')+' on B')">B</div></div>
<canvas id=c width=420 height=150 onclick="did(event.offsetY<75?'drawing start':'drawing stop')"></canvas>
<div contenteditable=true role=textbox aria-label=Message style="border:1px solid;min-height:40px" onkeydown="if(event.key==='Enter'&&!event.shiftKey){event.preventDefault();did('sent '+this.innerText.trim().split(/\\n+/).join(' / '))}"></div>
<script>const k=c.getContext('2d');k.font='28px sans-serif';k.fillText('Start game',20,45);k.fillText('Leave table',20,120)</script>`,
  '/boxes': `<title>Boxes</title><h1>Boxes</h1><div id=e contenteditable role=textbox aria-multiline=true aria-label="Report" style="border:1px solid;height:120px;overflow:auto">${Array.from({ length: 12 }, (_, i) => `<p>Row ${i}</p>`).join('')}</div>
    <label>Area<br><textarea id=t rows=4>One\nTwo</textarea></label> <label>City <input id=c value=Nash></label> <label>Plate <input id=f value=ABCD maxlength=4></label>
    <button onclick="did('boxes '+[e.innerText.trim().split(/\\n+/).slice(-2).join(' / '),t.value.replace(/\\n/g,' / '),c.value,f.value].join(' ; '))">Send</button>`,
  // As on X, LinkedIn or YouTube: the page only knows of text that it saw being typed.
  '/post': `<title>New post</title><style>[contenteditable]{border:1px solid;padding:8px;margin:6px}</style><h1>New post</h1><div id=a contenteditable role=textbox aria-label=Headline>untitled</div><div id=b contenteditable role=textbox aria-multiline=true aria-label=Story><p><br></p></div><div id=d contenteditable role=textbox aria-label=Tags></div><p><label>Place <input id=f></label>
<button onclick="did('post '+[a,b,d,f].map((e)=>e.heard??'nothing').join(' ; '))">Publish</button><script>addEventListener('input',({target:e})=>{if(location.search=='?busy'&&!window.was&&e.innerText.length>300){window.was=1;for(const t=Date.now();Date.now()-t<700;);const o=e;e=o.cloneNode(true);o.replaceWith(e);e.focus();getSelection().selectAllChildren(e);getSelection().collapseToEnd()}e.heard=(e.value??e.innerText).trim().split(/\\n+/).join(' / ')})</script>`,
  '/letter': `<title>Letter</title><h1>Letter</h1><p><label>Notes<br><textarea rows=5 cols=50>Ring twice.\nLeave it at the back door.\nCall before Monday.</textarea></label>
<div contenteditable role=textbox aria-multiline=true aria-label=Letter style="border:1px solid;padding:8px"><p>Dear Ben,</p><p>see you on <b>Monday</b> at noon.</p><p>Ana</p></div><button onclick="did('letter '+[...document.querySelectorAll('[contenteditable] p')].map(x=>x.textContent.replace(/\\s/g,' ')).join(' / ')+' | '+document.querySelector('textarea').value.split('\\n').join(' / '))">Send</button>`,
  // Its message comes when the next step is on its way.
  '/late': `<title>Late shop</title><h1>Late shop</h1><button onclick="setTimeout(()=>alert('Lamp added'),4000)">Add lamp</button> <button onclick="did('cart');document.querySelector('p').textContent='Total 45'">Open cart</button><p>Closed</p>`,
  '/ask': `<title>Cart</title><h1>Cart</h1><button onclick="say(confirm('Empty the cart?')?'Emptied':'Kept')">Empty</button> <button onclick="say('List '+prompt('Name of the list?'))">Name it</button><p>Three things</p><script>const say=(t)=>{document.querySelector('p').textContent=t;did(t)}</script>`,
  // Something private is on it, and that is no reason to leave its dropdown to the person.
  '/join': `<title>Join us</title><h1>Join us</h1><form onsubmit="event.preventDefault();did('join '+[...new FormData(this)].map(x=>x.join('=')).join('&'))"><p><label>City <input name=city></label><p><label>Password <input type=password name=secret></label><p><label>Size <select name=size><option>Small<option>Medium<option>Large</select></label><p><button>Join</button></form>`,
  '/twins': `<title>Shelf</title><h1>Shelf</h1><p><label>Pieces <input type=number value=1 min=1></label><p>${[1, 2, 3].map((n) => `<button onclick="did('put ${n} x'+document.querySelector('input').value)">Put</button>`).join(' ')}`,
  // Words of a list and of tables that a click does something to: exactly one click each.
  '/once': `<title>Only once</title><h1>Only once</h1><script>let sent=0;addEventListener('dblclick',()=>did('twice'))</script>
<ul><li><input type=checkbox onchange="did('ticked '+this.checked)"><label onclick="did('words of milk')">Buy milk</label> <button onclick="did('deleted')">x</button></li><li onclick="did('chose Ana')">Call Ana</li><li><a href="#r" onclick="did('link report')">Read report</a></li></ul>
<table><tr onclick="did('row Lima')"><td>Peru</td><td>Lima</td></tr><tr><td onclick="did('cell Graz')">Graz</td><td><button onclick="did('deleted')">Remove</button></td></tr></table>
<div role=grid><div role=row><div role=gridcell tabindex=-1 onclick="did('day 14')">14 March</div></div></div><div style="height:2600px"></div><ul><li onclick="did('chose Zoe')">Call Zoe</li></ul>`,
  // An office: a list, a page for each order that asks before it books, and a form at the end.
  '/orders': `<title>Orders</title><h1>Orders</h1><ul>${[101, 102, 103].map((o) => `<li><a href="/order-${o}">Order ${o}</a></li>`).join('')}</ul><p><a href="/month">Close the month</a>`,
  ...Object.fromEntries([[101, 'Ana Lopes', 120], [102, 'Ben Okafor', 75], [103, 'Chen Wei', 310]].map(([o, who, sum]) => [`/order-${o}`, `<title>Order ${o}</title><h1>Order ${o}</h1><p>Customer: ${who}</p><p>To pay: ${sum} euros</p><p id=s>Open</p>
<button onclick="did('deleted ${o}')">Delete order</button> <button onclick="if(confirm('Book ${sum} euros as paid?')){did('paid ${o}');document.querySelector('#s').textContent='Paid, thank you'}">Mark as paid</button><p><a href="/orders">All orders</a>`])),
  '/month': `<title>Close the month</title><h1>Close the month</h1><form onsubmit="event.preventDefault();did('month '+[...new FormData(this)].map(x=>x.join('=')).join('&').replace(/\\s*\\n/g,' / '));document.querySelector('#s').textContent='The month is closed'"><p><label>Month <select name=month>${['January', 'February', 'March', 'April'].map((m) => `<option>${m}`).join('')}</select></label><p><label>Total <input name=total inputmode=numeric></label><p><label>Remarks <textarea name=remarks rows=5></textarea></label><p><label><input type=checkbox name=checked> I have checked it</label><p><button type=button onclick="did('threw away')">Throw away</button> <button>Close month</button></form><p id=s></p>`,
  // Lists that the page draws itself, as MUI, Radix or react-select do; choices of zero size under a
  // footer that stays; an editor that mixes up the first text it gets.
  '/drawn': `<title>Drawn here</title><style>.l{position:absolute;border:1px solid;background:#fff}.l div{padding:6px 12px}.d{height:230px;width:520px;border:1px solid;overflow:auto}footer{position:sticky;bottom:0;background:#fff;padding:14px;border-top:1px solid}.q{margin:22px 12px}.q input{position:absolute;opacity:0;width:0;height:0;margin:0}.q label{padding:6px 14px;border:1px solid;margin-right:8px}#m{border:1px solid;min-height:60px;padding:8px}</style><h1>Drawn here</h1>
<div id=m contenteditable role=textbox aria-multiline=true aria-label="Message Body"><div><br></div></div>
<p><button id=e role=combobox aria-expanded=false aria-haspopup=listbox aria-label=Expiration>180 Days</button> <button id=r aria-haspopup=menu aria-expanded=false>Role: Viewer</button></p>
<p><input id=c role=combobox aria-expanded=false aria-autocomplete=list aria-label=City> <label>Years <select id=y aria-label=Years><option>Select an option<option>1 year<option>4 years</select></label></p>
<div id=kb style="position:relative;width:200px;height:30px;border:1px solid"><input id=k role=combobox aria-expanded=false aria-haspopup=listbox aria-label=Colour style="position:absolute;inset:0;opacity:0"><span id=kt style="position:absolute;inset:5px">Ocean</span></div>
<div class=d role=dialog aria-label="Apply here">${[1, 2, 3, 4, 5].map((i) => `<fieldset class=q><legend>Question ${i}?</legend><input type=radio name=q${i} id=y${i} value=Yes><label for=y${i}>Yes</label><input type=radio name=q${i} id=n${i} value=No><label for=n${i}>No</label></fieldset>`).join('')}<footer><button onclick="send()">Next</button></footer></div>
<script>const gone=()=>{document.querySelectorAll('.l').forEach((l)=>l.remove());[e,r,c,k].forEach((x)=>x.setAttribute('aria-expanded','false'))},open=(x)=>x.getAttribute('aria-expanded')==='true';
function list(at,role,item,names,then){gone();const l=document.createElement('div'),b=at.getBoundingClientRect();l.className='l';l.setAttribute('role',role);l.innerHTML=names.map((t)=>'<div role='+item+' tabindex=-1>'+t+'</div>').join('');document.body.append(l);l.style.left=b.left+'px';l.style.top=b.bottom+scrollY+'px';at.setAttribute('aria-expanded','true');l.onmousedown=(v)=>v.preventDefault();l.onclick=(v)=>{then(v.target.textContent);gone()}}
e.onclick=()=>open(e)?gone():list(e,'listbox','option',['30 Days','90 Days','180 Days'],(t)=>e.textContent=t);r.onclick=()=>open(r)?gone():list(r,'menu','menuitemradio',['Owner','Editor','Viewer'],(t)=>r.textContent='Role: '+t);
c.oninput=()=>setTimeout(()=>{gone();const f=['Mumbai, India','Pune, Maharashtra, India','Pune Cantonment, India','Delhi, India'].filter((x)=>x.toLowerCase().includes(c.value.toLowerCase()));if(c.value&&f.length)list(c,'listbox','option',f,(t)=>c.value=t)},250);
document.onkeydown=(v)=>{if(v.key==='Escape')gone()};let was=0;m.addEventListener('input',()=>{clearTimeout(m.t);m.t=setTimeout(()=>{if(!was&&m.innerText.length>60){was=1;const w=document.createTreeWalker(m,4);for(let n;n=w.nextNode();)if(n.data.startsWith('Hello,')){n.data='Hello'+n.data.slice(6);break}m.append(',')}},30)});
c.onblur=k.onblur=()=>gone();kb.onmousedown=(v)=>{v.preventDefault();k.focus();open(k)?gone():list(k,'listbox','option',['Ocean','Purple','Red'],(t)=>kt.textContent=t)};
const send=()=>did('drawn '+[m.innerText.trim().split(/\\n+/).join(' / '),e.textContent,r.textContent,c.value,y.value,kt.textContent,[1,2,3,4,5].map((i)=>document.querySelector('input[name=q'+i+']:checked')?.value??'-').join('')].join(' ; '))</script>`,
  '/many': `<title>Many clicks</title><h1>Many clicks</h1><input aria-label=Name><table><tr><td onclick="did('hit Graz')">Graz</td><td onclick="did('hit Lima')">Lima</td></tr></table><ul><li onclick="did('hit Ana')">Call Ana</li></ul>`,
  // Every kind of control, and how often each one was clicked.
  // What looks like the thing that was asked for, and is another one.
  '/traps': `<title>Traps here</title><style>.l{border:1px solid #888;background:#fff;width:160px}.l div{padding:6px}td{padding:6px 20px}</style><h1>Traps here</h1>
<table id=t border=1><tr><th>Name<th>State<tr><td>Ana<td><button role=combobox aria-expanded=false aria-haspopup=listbox aria-label=Status>Open</button><tr><td>Ben<td><button role=combobox aria-expanded=false aria-haspopup=listbox aria-label=Status>Open</button></table>
<p><select aria-label=Size><option>0.5 GB<option>1.5 GB<option>2 GB</select></p>
<div><input role=combobox aria-expanded=false aria-autocomplete=list aria-label=Fruit></div><p onclick="say('WRONG plum')">Plum</p>
<div style="position:relative"><input role=combobox aria-expanded=false aria-autocomplete=list aria-label=Tree></div><p style="margin-top:130px" onclick="say('WRONG birch')">Birch</p><p id=log></p>
<script>const all=[];const say=(x)=>{all.push(x);log.textContent='TRUTH '+JSON.stringify({all});did(x)};
document.querySelectorAll('td button').forEach(b=>b.onclick=()=>{const l=document.createElement('div');l.className='l';l.setAttribute('role','listbox');l.innerHTML=['Open','Paid','Late'].map(x=>\`<div role=option tabindex=-1>\${x}</div>\`).join('');const r=b.getBoundingClientRect();l.style.cssText=\`position:absolute;left:\${r.right+10}px;top:\${r.top+scrollY}px\`;document.body.append(l);b.setAttribute('aria-expanded','true');l.onclick=(e)=>{b.textContent=e.target.textContent;say(b.closest('tr').cells[0].textContent.trim()+' '+b.textContent);l.remove();b.setAttribute('aria-expanded','false')}});
document.querySelector('select').onchange=(e)=>say('size '+e.target.value);
for(const [name,names,over] of [['Fruit',['Fig','Plum','Pear'],0],['Tree',['Oak','Birch','Elm'],1]]){const i=document.querySelector(\`[aria-label=\${name}]\`);let l;const shut=()=>{l?.remove();l=null;i.setAttribute('aria-expanded','false')},open=()=>{shut();const fit=names.filter(n=>n.toLowerCase().includes(i.value.toLowerCase()));if(!fit.length)return;l=document.createElement('div');l.className='l';if(over)l.style.cssText='position:absolute;top:30px;left:0;z-index:5';l.innerHTML=fit.map(n=>\`<div>\${n}</div>\`).join('');l.onmousedown=(e)=>e.preventDefault();l.onclick=(e)=>{i.value=e.target.textContent;say(name+' '+i.value);shut()};i.after(l);i.setAttribute('aria-expanded','true')};i.onclick=open;i.oninput=open;i.onblur=shut}
setTimeout(()=>{t.rows[1].before(t.rows[2]);say('swapped')},9000);</script>`,
  '/kinds': `<title>One click each</title><h1>One click each</h1>${Object.entries(kinds).map(([k, around]) => `<div role=${around}><div role=${k} tabindex=0 id="${k}" ${/radio|check|switch/.test(k) ? 'aria-checked=false' : ''}>Drawn ${k}</div></div>`).join('')}
<button id=switched role=switch aria-checked=false>A switch</button> <button id=held aria-pressed=false>Held down</button> <details><summary id=more>More here</summary>z</details><ul><li id=line onclick="1">A plain line</li></ul>
<table border=1><tr><th>Who</th><th>Do</th><th>More</th></tr>${['Ana', 'Ben', 'Cem'].map((w) => `<tr><td>${w}</td><td><button id="open ${w}">Open</button></td><td><a href="#" id="see ${w}">See</a></td></tr>`).join('')}</table>
<script>const c={};let t;document.querySelectorAll('[id]').forEach((e)=>e.onclick=()=>{c[e.id]=(c[e.id]??0)+1;for(const a of ['aria-checked','aria-pressed'])if(e.hasAttribute(a))e.setAttribute(a,e.getAttribute(a)!=='true');if(/option|treeitem|^tab$/.test(e.id))e.setAttribute('aria-selected','true');clearTimeout(t);t=setTimeout(()=>did('once '+JSON.stringify(c)),300)})</script>`,
  '/waits': `<title>Late page</title><h1>Late page</h1>`,
  '/theirs': `<title>Of the person</title><h1>Of the person</h1>`,
  '/slow': `<title>Report</title><h1>Report</h1><button onclick="setTimeout(()=>{document.querySelector('p').textContent='Report ready: 42 pages'},2500)">Make report</button><p>Nothing yet</p>`,
};
// A second page with the same address would quietly take the place of the first.
const addresses = readFileSync(new URL(import.meta.url), 'utf8').match(/^  '\/[\w-]+'(?=: `)/gm);
const twice = addresses.filter((a, i) => addresses.indexOf(a) !== i);
if (twice.length || addresses.length < 20) { console.log(`Two pages have one address: ${twice.join()} (${addresses.length} pages)`); process.exit(1); }
const server = createServer(async (q, r) => {
  const url = new URL(q.url, 'http://x');
  if (url.pathname === '/did') { done.push(url.searchParams.get('w')); console.log(`   [page] ${done.at(-1)}`); return r.end('ok'); }
  const page = pages[url.pathname];
  if (url.pathname === '/waits') await pause(7000);
  r.writeHead(page ? 200 : 404, { 'content-type': 'text/html; charset=utf-8' });
  r.end(page ? `<!doctype html><meta charset=utf-8><script>const did=(w)=>fetch('/did?w='+encodeURIComponent(w))</script>${page}` : '');
}).listen(0, '127.0.0.1');
await new Promise((r) => server.once('listening', r));
const site = `http://127.0.0.1:${server.address().port}`;
const has = (w) => until(() => done.some((d) => d.includes(w)));

await rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'qa', version: '1' } });
const folder = mkdtempSync(join(tmpdir(), 'zoop-qa-'));

await job('list the windows', async () => { const r = await call('list_windows'); need(!r.failed, 'no list'); });

// The start screen of Office has its first item chosen already, and opens what is clicked. Before any
// page is open: when a window closes, the next one comes forward, and that would be one of them.
if (win) await job('an item of a list that is chosen already', async () => {
  const p = spawn('powershell', ['-NoProfile', '-STA', '-Command', `Add-Type -A PresentationFramework; $w=New-Object Windows.Window; $w.Title='Start screen'; $w.Width=420; $w.Height=320; $l=New-Object Windows.Controls.ListBox; 'Blank document','Letter','Invoice' | % { [void]$l.Items.Add($_) }; $l.SelectedIndex=0; $l.Add_PreviewMouseLeftButtonUp({ $w.Title='Opened '+$l.SelectedItem }); $w.Content=$l; [void]$w.ShowDialog()`], { stdio: 'ignore' });
  try {
    need(await until(() => windows().some((w) => w.title === 'Start screen'), 25), 'the test window did not come up');
    await call('read_window', { window: 'Start screen' });
    const r = await call('click', { control: 'Blank document' });
    need(!r.failed && await until(() => windows().some((w) => w.title === 'Opened Blank document'), 5), 'it was not opened');
  } finally { p.kill(); }
});

await job('fill in a web form', async () => {
  let r = await call('open_website', { url: `${site}/form` });
  if (/choose its browser window/.test(r.text)) { const id = r.text.match(/(w-\d+)[^\n]*(Sign up|Edge|Safari|Chrome)/)?.[1]; r = await call('read_window', { window: id }); }
  if (!/Full name/.test(r.text)) { await call('wait_for', { text: 'Full name' }); r = await call('read_window'); }
  need(/Full name/.test(r.text), 'the form is not shown');
  need(/own buttons work by name too/.test(r.text) && r.text.length < 1500, `a small page comes with ${r.text.length} characters`);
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

// On a Mac, Chrome gives Zoop other parts of a page than Safari, and more of them.
const chrome = !win && existsSync('/Applications/Google Chrome.app') ? ['Google Chrome'] : [];
for (const browser of [undefined, ...chrome]) {
const own = browser ? { browser } : {}, named = browser ? ` in ${browser}` : '';
done.length = 0;
await job(`one click is one click${named}`, async () => {
  let r = await call('open_website', { url: `${site}/once`, ...own });
  if (!/Call Ana/.test(r.text)) { await call('wait_for', { text: 'Call Ana' }); r = await call('read_window'); }
  need(/checkbox[^\n]*Buy milk/.test(r.text), 'the box to tick is not shown');
  for (const [name, does] of [['Call Ana', 'chose Ana'], ['Read report', 'link report'], ['Lima', 'row Lima'], ['Graz', 'cell Graz'], ['14 March', 'day 14'], ['Call Zoe', 'chose Zoe']]) {
    const before = done.length;
    r = await call('click', { control: name });
    need(!r.failed, `${name} was not clicked`);
    await has(does);
    await pause(700);
    need(done.slice(before).join() === does, `a click on ${name} did: ${done.slice(before).join() || 'nothing'}`);
  }
});
// How often a click is lost: ONLY='many clicks'. Takes too long for every time, and differs from one
// cloud Mac to the next: compare two ways of clicking turn by turn on the same one.
if (process.env.ONLY === 'many clicks') await job(`many clicks${named}`, async () => {
  await call('open_website', { url: `${site}/many`, ...own });
  let lost = 0, slow = 0;
  const all = 90;
  for (let i = 0; i < all; i++) {
    if (i % 9 === 0) await call('type_text', { control: 'Name', text: `Ana ${i}` });
    const name = ['Graz', 'Lima', 'Call Ana'][i % 3], before = done.length;
    const r = await call('click', { control: name });
    if (await until(() => done.length > before, 2)) continue;
    if (await until(() => done.length > before, 6)) slow++; else { lost++; console.log(`LOST ${i} ${name}: ${r.text.split('\n')[0]}`); }
  }
  console.log(`MANY${named}: ${lost} of ${all} lost, ${slow} late`);
  need(!lost, `${lost} of ${all} clicks were lost`);
});
await job(`a long page${named}`, async () => {
  let r = await call('open_website', { url: `${site}/table`, ...own });
  r = await call('read_window', { find: 'Invoice 1187' });
  need(/1187/.test(r.text), 'row 1187 was not found');
  const line = r.text.split('\n').find((l) => /^\W*button "Open".*1187/.test(l));
  r = await call('click', { control: line ? line.trim() : 'Open in row "Invoice 1187"' });
  need(await has('open 1187'), 'the right row was not opened');
});
}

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
  show(note);
  await pause(3000);
  works('in-front');
  await pause(2000);
  let r = await call('read_window', { window: 'Sign up' });
  need(/Full name/.test(r.text), 'the form is not readable there');
  r = await call('click', { control: 'Send me news' });
  need(!r.failed, 'the box was not checked');
  r = await call('click', { control: 'Large plan' });
  need(!r.failed, 'the plan was not chosen');
  await call('type_text', { control: 'Full name', text: 'Ben Okri' });
  r = await call('select_option', { control: 'Country', option: 'peru' });
  need(!r.failed, 'the country was not chosen');
  await call('click', { control: 'Submit' });
  need(await has('form '), 'the form was not sent');
  const sent = done.find((d) => d.startsWith('form '));
  for (const part of ['name=Ben Okri', 'country=Peru', 'news=on', 'plan=large']) need(sent.includes(part), `missing ${part} in ${sent}`);
  if (win) { await pause(1500); need(/in-front/.test(front()), `the window of the person did not come back: ${front()}`); }
});

await job('a button on a page behind another window', async () => {
  await call('open_website', { url: `${site}/slow` });
  works('in-front');
  await pause(4000);
  await call('click', { control: 'Make report' });
  const r = await call('wait_for', { text: 'Report ready', seconds: 8 });
  need(/42 pages/.test(r.text), 'the first press on a covered page was lost');
});

await job('text, drawings and drags on a page without controls', async () => {
  await call('open_website', { url: `${site}/bare` });
  await call('click', { control: '5' });
  need(await has('day 5'), 'the 5th was not clicked');
  await call('click', { control: '17' });
  need(await has('day 17'), 'the 17th was not clicked');
  await call('drag', { from: 'A', to: 'B' });
  need(await has('dropped A on B'), 'A was not dropped on B');
  const drawn = await call('click', { control: 'Leave table' });
  // Without Screen Recording nothing sees a drawing. Then it has to say what is missing.
  need(/turns on Screen Recording/.test(drawn.text) || await has('drawing stop'), 'the words in the drawing were not clicked');
  need(!done.includes('drawing start'), 'the wrong words were clicked');
});

await job('several lines into a box that Enter sends', async () => {
  await call('open_website', { url: `${site}/bare` });
  await call('type_text', { control: 'Message', text: 'Hello Ana\nsee you at five' });
  await pause(500);
  need(!done.some((d) => d.startsWith('sent')), 'it was sent before its end');
  // More text goes on after the last word.
  await call('type_text', { text: ' sharp' });
  await call('press_key', { key: 'enter' });
  need(await has('sent '), 'it was not sent');
  need(done.includes('sent Hello Ana / see you at five sharp'), `something else was sent: ${done.at(-1)}`);
});

await job('boxes that a page draws itself', async () => {
  const right = 'post Lamp shop ; We open on Monday. / Come and see us. ; lamps ; Graz';
  await call('open_website', { url: `${site}/post` });
  for (const [control, text] of [['Headline', 'Lamp shop'], ['Story', 'We open on Monday.\nCome and see us.'], ['Tags', 'lamps'], ['Place', 'Graz']]) await call('type_text', { control, text });
  await call('click', { control: 'Publish' });
  need(await has('post '), 'nothing was published');
  need(done.at(-1) === right, `the page knows: ${done.at(-1)}`);
  // The same with the plain commands.
  await call('open_website', { url: `${site}/post?again` });
  const id = windows().find((w) => /^New post/.test(w.title))?.windowId, ref = (name) => JSON.parse(cli('snapshot', id, '--query', name)).controls.find((c) => c.name === name && c.ref).ref;
  for (const [name, text] of [['Headline', 'Lamp shop'], ['Story', 'We open on Monday.\nCome and see us.'], ['Tags', 'lamps'], ['Place', 'Graz']]) cli('set-value', ref(name), text);
  cli('click', ref('Publish'));
  need(await until(() => done.filter((d) => d.startsWith('post ')).length > 1), 'nothing was published the second time');
  need(done.at(-1) === right, `the page knows after set-value: ${done.at(-1)}`);
});

// LinkedIn does it when its button to proofread appears.
await job('a long text, and the page is busy and puts another box in its place', async () => {
  const lines = Array.from({ length: 12 }, (_, i) => `${i + 1}. The lamp shop has a new lamp, and it is it's brightest one so far this year.`);
  await call('open_website', { url: `${site}/post?busy` });
  const r = await call('type_text', { control: 'Story', text: lines.join('\n') });
  need(!r.failed, 'it stopped');
  await call('click', { control: 'Publish' });
  need(await has('post '), 'nothing was published');
  need(done.at(-1) === `post nothing ; ${lines.join(' / ')} ; nothing ; nothing`, `the page knows: ${done.at(-1)}`);
});

await job('change a few words of a letter on a page', async () => {
  await call('open_website', { url: `${site}/letter` });
  for (const [was, now] of [['at noon', 'at ten'], ['Dear Ben,', 'Dear Bella,'], ['Ring twice.', 'Ring once.'], ['Call before Monday.', 'Call on Friday.']]) {
    const r = await call('type_text', { control: was, text: now });
    need(!r.failed, `"${was}" was not changed`);
  }
  await call('click', { control: 'Send' });
  need(await has('letter '), 'the letter was not sent');
  const sent = done.findLast((d) => d.startsWith('letter ')), right = 'letter Dear Bella, / see you on Monday at ten. / Ana | Ring once. / Leave it at the back door. / Call on Friday.';
  need(sent === right, `it says: ${sent}`);
});

await job('words for the end of a text on a page', async () => {
  await call('open_website', { url: `${site}/boxes` });
  for (const [control, more] of [['Report', 'Last row'], ['Area', 'Three'], ['City', 'ville']]) {
    const r = await call('change_text', { control, new: more });
    need(!r.failed, `nothing was added to ${control}`);
  }
  // This one takes no more, and it is told.
  need((await call('change_text', { control: 'Plate', new: 'E' })).failed, 'a full box was taken for changed');
  await call('click', { control: 'Send' });
  need(await has('boxes '), 'the boxes were not sent');
  const sent = done.findLast((d) => d.startsWith('boxes ')), right = 'boxes Row 11 / Last row ; One / Two / Three ; Nashville ; ABCD';
  need(sent === right, `it says: ${sent}`);
});

await job('a message of a page that comes late', async () => {
  done.length = 0;
  await call('open_website', { url: `${site}/late` });
  await call('click', { control: 'Add lamp' });
  await pause(5500);
  let r = await call('click', { control: 'Open cart' });
  need(/Lamp added/.test(r.text), 'the message is not shown');
  need(r.failed || !/^Clicked "Open cart"/.test(r.text) || done.includes('cart'), 'it says "Clicked", and nothing was');
  r = await call('click', { control: r.text.match(/button "(OK|Close)"/)?.[1] ?? 'OK' });
  need(!r.failed && !/Lamp added/.test(r.text.split('\n').slice(1).join('\n')), 'the message is still there');
  if (!done.includes('cart')) r = await call('click', { control: 'Open cart' });
  need(await has('cart'), 'the cart was not opened');
  need(/Total 45/.test(r.text) || /Total 45/.test((await call('read_window')).text), 'the cart is not shown');
});

// The page asks, gets the answer, and goes on.
async function asks(beside) {
  done.length = 0;
  await call('open_website', { url: `${site}/ask` });
  let r = await call('click', { control: 'Empty' });
  // The person works in another window of this very browser: then no page can ask, and it says so.
  if (beside && /the browser said no/.test(r.text)) return console.log('   [told] a page cannot ask now');
  need(/Empty the cart\?/.test(r.text), done.includes('Kept') ? 'the page could not ask, and took it for a no' : 'the question is not shown');
  r = await call('click', { control: 'OK' });
  need(await has('Emptied'), 'the yes did not arrive');
  need(/Emptied/.test(r.text), 'the page is not shown after the answer');
  r = await call('click', { control: 'Empty' });
  await call('click', { control: 'Cancel' });
  need(await has('Kept'), 'the no did not arrive');
  r = await call('click', { control: 'Name it' });
  need(/Name of the list\?/.test(r.text), 'the second question is not shown');
  const box = r.text.match(/text box "([^"]+)"/)?.[1];
  await call('type_text', { text: 'Garden', ...(box ? { control: box } : {}) });
  await call('click', { control: 'OK' });
  need(await has('List Garden'), `the page got: ${done.at(-1)}`);
}
await job('the questions of a page', () => asks());

if (win) await job('the person keeps the front', async () => {
  works('in-front');
  let r = await call('open_app', { name: 'Calculator' });
  need(!r.failed && /behind/.test(r.text), 'it did not open behind');
  await pause(1500);
  let now = '';
  const back = async () => { for (let i = 0; i < 8 && !/in-front/.test(now = front()); i++) await pause(500); return /in-front/.test(now); }; // A slow computer takes its time.
  need(await back(), `after opening an app: ${now}`);
  r = await call('press_key', { key: '7' });
  need(!r.failed && /\b7\b/.test(r.text), 'the key did not arrive');
  need(await back(), `after a key: ${now}`);
});

// One command of the CLI, as another agent gives them: time goes by between two of them.
function cli(...args) {
  const t = Date.now();
  let said;
  try { said = execFileSync(bin, ['--json', 'local', ...args], { encoding: 'utf8' }); } catch (e) { said = `${e.stdout || e.stderr || e}`; }
  console.log(`   [cli ${Date.now() - t} ms] ${args.join(' ')} -> ${said.slice(0, 240).replace(/\s+/g, ' ')}`);
  return said;
}
// One command of the CLI. The pages come from this very program, so it must not stand still meanwhile.
const plain = (...a) => new Promise((ok) => {
  const t = Date.now();
  execFile(bin, ['--json', 'local', ...a], { encoding: 'utf8', maxBuffer: 1e8 }, (e, out, err) => {
    console.log(`   [cli ${Date.now() - t} ms] ${a.join(' ').replace(/\s+/g, ' ')} -> ${(out || err).slice(0, 400).replace(/\s+/g, ' ')}`);
    try { ok(JSON.parse(out || err)); } catch { ok({}); }
  });
});
// The plain commands on a page that draws its own lists, two agents at once, each in a window of its own.
await job('lists and choices that a page draws itself', async () => {
  const text = 'Hello,\n\nthe lamps you asked for are here. Please come before Friday.\n\nThank you, Ana';
  const [opened, other] = (await Promise.all([plain('launch', `${site}/drawn`), plain('--agent', 'qa-two', 'launch', `${site}/bare`)])).map((r) => r.window?.windowId);
  need(opened && other && opened !== other, `two agents got the windows ${opened} and ${other}`);
  const all = async () => (await plain('snapshot', opened)).controls ?? [], ref = async (find) => (await all()).find((c) => c.ref && find(c))?.ref ?? 'nothing';
  const named = (name, role = /./) => ref((c) => c.name?.startsWith(name) && role.test(c.role));
  need(await named('Message Body') !== 'nothing', 'the page is not shown');
  await plain('set-value', await named('Message Body'), text);
  for (const [name, option] of [['Expiration', '90 Days'], ['Role', 'Editor'], ['City', 'Pune, Maharashtra, India'], ['Years', '4 years'], ['Colour', 'Purple']]) await plain('control', 'select', await named(name), option);
  const missing = JSON.stringify(await plain('control', 'select', await named('Expiration'), '7 Days'));
  need(/30 Days/.test(missing) && !/"ok":\s*true/.test(missing), 'a missing option does not get the ones there are');
  await plain('press', opened, 'escape');
  for (const q of [1, 3, 5]) {
    const now = await all(), from = now.findIndex((c) => c.name?.startsWith(`Question ${q}`)), yes = now.slice(from).find((c) => c.ref && /radio/.test(c.role) && /^Yes/.test(c.name ?? ''));
    await plain('click', from < 0 ? 'nothing' : yes?.ref ?? 'nothing');
  }
  await plain('click', await named('Next', /button/));
  need(await has('drawn '), 'it was not sent');
  const sent = done.findLast((d) => d.startsWith('drawn ')), right = 'drawn Hello, / the lamps you asked for are here. Please come before Friday. / Thank you, Ana ; 90 Days ; Role: Editor ; Pune, Maharashtra, India ; 4 years ; Purple ; Yes-Yes-Yes';
  need(sent === right, `the page knows: ${sent}`);
  // One tab goes somewhere else and back, and a window of somebody else is left alone.
  const title = () => windows().find((w) => w.windowId === opened)?.title ?? '';
  for (const [to, now] of [[`${site}/todo`, /My tasks/], ['back', /Drawn here/], ['forward', /My tasks/], ['reload', /My tasks/], [`${site}/play`, /Play/]]) {
    const r = await plain('go', opened, to);
    need(r.ok && await until(() => now.test(title()), 2), `after "go ${to}" it shows ${title()}`);
  }
  need(!(await plain('--agent', 'qa-two', 'go', opened, `${site}/form`)).ok && /Play/.test(title()), 'another agent took the window along');
  // A picture of a window behind others, and one window closed while the rest stays.
  const seen = await plain('photo', opened);
  need(seen.ok || /Screen Recording|screen/i.test(JSON.stringify(seen)), 'no picture, and no reason');
  // A test Mac does not allow pictures, and its settings come up in front to ask for it.
  const settings = () => windows().some((w) => w.app === 'System Settings');
  if (!win && !seen.ok && await until(settings, 6)) {
    execFileSync('killall', ['System Settings']);
    await until(() => !settings(), 6);
  }
  const before = windows().map((w) => w.windowId);
  await plain('press', opened, `${mod}+n`);
  const news = () => windows().find((w) => !before.includes(w.windowId))?.windowId;
  need(await until(() => news(), 5), 'no second window came');
  const second = news();
  need(!(await plain('--agent', 'qa-two', 'window', 'close', opened)).ok, 'another agent closed the window');
  await plain('window', 'close', second);
  const still = () => windows().map((w) => w.windowId);
  need(await until(() => !still().includes(second), 4) && still().includes(opened) && still().includes(other), `left: ${still().join()}`);
  await plain('--agent', 'qa-two', 'window', 'close', other);
  need(await until(() => !still().includes(other), 4) && still().includes(opened), 'the other window is still there, or too much was closed');
});
// A click that arrives twice chooses the wrong thing, and one that never arrives was told as done once.
await job('every kind of control gets exactly one click', async () => {
  const id = (await plain('launch', `${site}/kinds`)).window?.windowId;
  const want = {};
  const click = async (key, find) => {
    const one = ((await plain('snapshot', id)).controls ?? []).find((c) => c.ref && find(c));
    // Safari does not say of everything that it can be clicked.
    if (!one && !win) { console.log(`   [no ref] ${key}`); return; }
    const r = one ? await plain('click', one.ref) : { none: true };
    want[key] = (want[key] ?? 0) + 1;
    if (!await until(() => JSON.parse(done.findLast((d) => d.startsWith('once '))?.slice(5) ?? '{}')[key] === want[key], 3)) bad.push(`${key}: ${JSON.stringify(r).slice(0, 200)}`);
  };
  const bad = [], called = (name) => (c) => c.name === name;
  for (const k of Object.keys(kinds)) await click(k, called(`Drawn ${k}`));
  for (const [key, name] of [['switched', 'A switch'], ['held', 'Held down'], ['more', 'More here'], ['line', 'A plain line']]) await click(key, called(name));
  for (const [key, name, who] of [['open Ben', 'Open', 'Ben'], ['see Cem', 'See', 'Cem']]) await click(key, (c) => c.name === name && String(c.row).includes(who));
  // Chosen already, and clicked all the same.
  for (const k of ['option', 'treeitem']) await click(k, called(`Drawn ${k}`));
  await pause(600);
  const got = JSON.parse(done.findLast((d) => d.startsWith('once '))?.slice(5) ?? '{}');
  need(!bad.length && Object.keys({ ...got, ...want }).every((k) => got[k] === want[k]), `clicks ${JSON.stringify(got)}; not as it should be: ${bad.join(' ; ')}`);
});
await job('what only looks like it is left alone', async () => {
  const from = done.length, id = (await plain('launch', `${site}/traps`)).window?.windowId;
  const all = async () => (await plain('snapshot', id)).controls ?? [];
  const row = (await all()).find((c) => c.ref && c.name === 'Status' && String(c.row).includes('Ana'));
  const since = () => done.slice(from), swapped = () => since().includes('swapped');
  need(row && !swapped(), 'it was not read in time');
  need(await until(swapped, 12), 'the rows did not change places');
  const told = [];
  const choose = async (at, option) => { const r = await plain('control', 'select', at ?? 'nothing', option); told.push(`${option}: ${JSON.stringify(r).slice(0, 160)}`); await pause(300); return r; };
  const box = async (name) => (await all()).find((c) => c.ref && c.name === name)?.ref;
  await choose(row.ref, 'Paid');
  const size = await choose(await box('Size'), '1');
  for (const [name, option] of [['Tree', 'Birch'], ['Fruit', 'Plum']]) await choose(await box(name), option);
  const got = since().filter((d) => d !== 'swapped');
  console.log(`   [page] ${got.join(' ; ')}`);
  need(!size.ok && got.every((d) => ['Ana Paid', 'Fruit Plum', 'Tree Birch'].includes(d)), `${got.join(' ; ')} | ${told.join(' | ')}`);
  need(got.includes('Tree Birch'), `it was not chosen: ${told.join(' | ')}`);
});
// A browser that was not open takes long to start, and can come up with pages of its own or of the
// last time next to the one that was asked for. Only that one is the agent's.
if (win && /starts again/.test(process.env.ONLY ?? '')) await job('a browser that was closed and starts again', async () => {
  const ours = () => windows().filter((w) => /Edge/.test(w.title ?? ''));
  const tabs = async (w) => ((await plain('snapshot', w, '--role', 'tab')).controls ?? []).map((t) => t.name).join(' ; ');
  const bad = [];
  for (const [address, title, goes] of [['waits', 'Late page'], ['todo', 'My tasks'], ['todo', 'Invoices', true]]) {
    for (const w of ours()) await plain('window', 'close', w.windowId);
    try { execFileSync('taskkill', ['/im', 'msedge.exe'], { stdio: 'ignore' }); } catch {}
    need(await until(() => !ours().length, 15), `still open: ${ours().map((w) => w.title).join(' ; ')}`);
    await pause(3000);
    // Somebody else's page comes first, and ours is a tab next to it.
    spawn('cmd', ['/c', 'start', 'msedge', `${site}/play`], { detached: true, stdio: 'ignore' });
    await pause(250);
    const t = Date.now(), r = await plain('launch', `${site}/${address}`), id = r.window?.windowId;
    console.log(`   [round] ${address} ${Date.now() - t} ms ${id} ${r.loaded} ${ours().map((w) => `${w.windowId} ${w.title}`).join(' | ')}`);
    await pause(3000);
    console.log(`   [tabs] ${await tabs(id)}`);
    if (goes) { cli('press', id, 'ctrl+l'); cli('type', id, `${site}/table`); cli('press', id, 'enter'); await pause(1500); console.log(`   [tabs] ${await tabs(id)}`); }
    console.log(`   [tidy] ${JSON.stringify(await plain('tidy'))}`);
    await pause(1500);
    const left = [];
    for (const w of ours()) left.push(await tabs(w.windowId));
    console.log(`   [left] ${left.join(' | ')}`);
    if (left.some((l) => l.includes(title))) bad.push(`${address}: ${left.join(' | ')}`);
  }
  need(!bad.length, bad.join(' ; '));
});
// Lists as the best known libraries draw them. Only when asked for: ONLY='websites'. They change, and
// some are down at times.
if (process.env.ONLY === 'websites') for (const [name, url, box, option] of [
  ['react-select', 'https://react-select.com/home', /^$/, 'Purple'],
  ['MUI', 'https://mui.com/material-ui/react-select/', /^Age/, 'Twenty'],
  ['Radix', 'https://www.radix-ui.com/primitives/docs/components/select', /^Food/, 'Banana'],
]) await job(`websites: ${name}`, async () => {
  const id = (await plain('launch', url)).window?.windowId;
  await pause(3000);
  const all = async () => (await plain('snapshot', id)).controls ?? [];
  const find = async () => (await all()).find((c) => c.ref && c.role === 'combobox' && box.test(c.name ?? ''));
  const r = await plain('control', 'select', (await find())?.ref ?? 'nothing', option);
  need(r.ok, `it says ${JSON.stringify(r).slice(0, 200)}`);
  await pause(500);
  const now = await all(), at = now.findIndex((c) => c.ref && c.role === 'combobox' && box.test(c.name ?? ''));
  const near = now.slice(Math.max(0, at - 4), at + 4).map((c) => `${c.role} ${c.name} ${c.value ?? ''}`).join(' | ');
  console.log(`   [near] ${near}`);
  need(near.includes(option), 'the dropdown does not show it');
});
// Boxes that are typed in, as the best known libraries make them.
if (process.env.ONLY === 'websites') await job('websites: boxes that are typed in', async () => {
  const names = ['Ocean', 'Blue', 'Purple', 'Red', 'Orange'];
  const log = `<script>const ev=[];let t0=performance.now();for(const k of ['pointerdown','pointerup','mousedown','mouseup','click','focusin','focusout','keydown','input'])addEventListener(k,(e)=>{const el=e.target.closest?.('[role=option],[role=combobox]')??e.target;ev.push(Math.round(performance.now()-t0)+' '+k+' '+(el.textContent??'').slice(0,8)+'/'+(el.getAttribute?.('role')??el.nodeName)+(e.type==='focusout'?' to '+(e.relatedTarget?.getAttribute?.('role')??e.relatedTarget?.nodeName):'')+' '+(e.isTrusted?'real':'made'))},true);
for(const k of ['blur','focus'])addEventListener(k,(e)=>{if(e.target===window)ev.push(Math.round(performance.now()-t0)+' WINDOW '+k)});
window.told=(v)=>{out.textContent='Chosen: '+v;did('value '+v)};setInterval(()=>{if(ev.length)did('ev '+ev.splice(0).join(' ; '))},1500);window.onerror=(m)=>did('error '+m)</script>`;
  const react = "import React from 'https://esm.sh/react@18.3.1';import {createRoot} from 'https://esm.sh/react-dom@18.3.1/client';const h=React.createElement,names=" + JSON.stringify(names) + ",opts=names.map(x=>({value:x,label:x})),show=(x)=>createRoot(document.getElementById('r')).render(x);", deps = '?deps=react@18.3.1,react-dom@18.3.1';
  const libs = {
    'react-select': `import Sel from 'https://esm.sh/react-select@5${deps}';show(h(Sel,{options:opts,defaultValue:opts[0],'aria-label':'Colour',onChange:o=>told(o.value)}))`,
    'mui-auto': `import A from 'https://esm.sh/@mui/material@6/Autocomplete${deps}';import T from 'https://esm.sh/@mui/material@6/TextField${deps}';show(h(A,{options:names,onChange:(e,v)=>told(v),renderInput:p=>h(T,{...p,label:'Colour'})}))`,
    antd: `import {Select} from 'https://esm.sh/antd@5.21.6${deps}&bundle';show(h(Select,{showSearch:true,style:{width:200},options:opts,defaultValue:'Ocean','aria-label':'Colour',onChange:v=>told(v)}))`,
    headless: `import {Combobox,ComboboxInput,ComboboxOptions,ComboboxOption,ComboboxButton} from 'https://esm.sh/@headlessui/react@2${deps}';function A(){const [v,set]=React.useState('Ocean'),[q,ask]=React.useState('');return h(Combobox,{value:v,onChange:x=>{set(x);told(x)},onClose:()=>ask('')},h(ComboboxInput,{'aria-label':'Colour',onChange:e=>ask(e.target.value)}),h(ComboboxButton,null,'v'),h(ComboboxOptions,{anchor:'bottom'},names.filter(n=>n.toLowerCase().includes(q.toLowerCase())).map(n=>h(ComboboxOption,{key:n,value:n},n))))}show(h(A))`,
    downshift: `import {useCombobox} from 'https://esm.sh/downshift@9${deps}';function A(){const [items,set]=React.useState(names);const c=useCombobox({items,onInputValueChange:({inputValue:q})=>set(names.filter(n=>n.toLowerCase().includes((q??'').toLowerCase()))),onSelectedItemChange:({selectedItem:i})=>told(i)});return h('div',null,h('input',{...c.getInputProps(),'aria-label':'Colour'}),h('button',{...c.getToggleButtonProps(),'aria-label':'toggle'},'v'),h('ul',c.getMenuProps(),c.isOpen&&items.map((n,i)=>h('li',{key:n,...c.getItemProps({item:n,index:i})},n))))}show(h(A))`,
  };
  const bad = [];
  for (const [lib, code] of Object.entries(libs)) {
    pages[`/typed-${lib}`] = `<title>${lib} here</title><h1>${lib} here</h1><p id=out>Nothing chosen</p><div id=r style="width:300px;margin:40px 40px 400px"></div>${log}<script type=module>${react}${code}</script>`;
    const id = (await plain('launch', `${site}/typed-${lib}`)).window?.windowId; await pause(2500);
    const box = async () => ((await plain('snapshot', id)).controls ?? []).find((c) => c.ref && c.role === 'combobox');
    // The library comes from the net, and that can take a while.
    for (let i = 0; i < 10 && !(await box()); i++) await pause(1000);
    const value = () => done.findLast((d) => d.startsWith('value '));
    for (const option of ['Purple', 'Red', 'Blue']) {
      const one = await box(), r = await plain('control', 'select', one?.ref ?? 'nothing', option);
      const yes = await until(() => value() === `value ${option}`, 2);
      console.log(`   [typed ${lib}] select ${option}: ${yes ? 'ok' : `WRONG ${value()}`} ${r.delivery ?? ''} ${JSON.stringify(r).slice(0, 260)}`);
      if (!yes) bad.push(`${lib} ${option}`);
      await pause(1700);
    }
    // By hand: a click on the box, and one on the option.
    const one = await box(); await plain('click', one?.ref ?? 'nothing'); await pause(600);
    const list = ((await plain('snapshot', id)).controls ?? []), option = list.find((c) => c.ref && c.name === 'Orange' && /option|listitem/.test(c.role));
    if (!option) { console.log(`   [typed ${lib}] its list does not open at a click`); continue; }
    const r = await plain('click', option.ref), yes = await until(() => value() === 'value Orange', 2);
    console.log(`   [typed ${lib}] click Orange: ${yes ? 'ok' : `WRONG ${value()}`} ${JSON.stringify(option)} ${JSON.stringify(r).slice(0, 260)}`);
    if (!yes) bad.push(`${lib} by click`);
    await pause(1700);
  }
  need(!bad.length, bad.join(', '));
});
if (win) await job('a box that closes when the person goes on', async () => {
  // Between a shortcut and what is typed after it, the window of the person is in front again. Then
  // a browser forgets what was selected in its address, and the Explorer closes the box for it.
  const back = async (after) => { for (let i = 0; i < 12; i++) { if (/in-front/.test(front())) return; await pause(400); } throw Error(`their window did not come back after ${after}`); };
  const go = async (id, address, title) => {
    works('in-front');
    for (const step of [['press', id, 'ctrl+l'], ['type', id, address]]) { cli(...step); await back(step[0]); }
    cli('press', id, 'enter');
    need(await until(() => windows().some((w) => w.windowId === id && w.title.includes(title))), `not there: ${windows().find((w) => w.windowId === id)?.title}`);
  };
  await call('open_website', { url: `${site}/todo` });
  await go(windows().find((w) => /My tasks/.test(w.title)).windowId, `${site}/table`, 'Invoices');
  mkdirSync(join(folder, 'Papers'), { recursive: true });
  await call('open_app', { name: join(folder, 'Papers') });
  await go(windows().find((w) => /Papers/.test(w.title)).windowId, folder, basename(folder));
});

await job('a double click, and Enter after typing', async () => {
  let r = await call('open_website', { url: `${site}/play` });
  r = await call('click', { control: 'Card', button: 'double' });
  need(await has('double'), 'the double click did not arrive');
  r = await call('type_text', { control: 'Search', text: 'lakes', enter: true });
  need(await has('search lakes'), 'Enter was not pressed');
  r = await call('click', { control: 'More' }); // opens a tab of its own
  need(!r.failed, 'the link was not opened');
  await pause(1500);
});

await job('a number box, and one of three equal buttons', async () => {
  let r = await call('open_website', { url: `${site}/twins` });
  r = await call('type_text', { control: 'Pieces', text: '4' });
  need(!r.failed, 'the number was not typed');
  r = await call('click', { control: 'Put' });
  const all = [...r.text.matchAll(/^button "Put" (#\d+)/gm)].map((m) => m[1]);
  need(r.failed && all.length === 3, 'it did not ask which one');
  r = await call('click', { control: `Put ${all[1]}` });
  need(!r.failed && await has('put 2 x4'), `the page got: ${done.at(-1)}`);
});

await job('a dropdown next to a password box', async () => {
  let r = await call('open_website', { url: `${site}/join` });
  if (!/Size/.test(r.text)) { await call('wait_for', { text: 'Size' }); r = await call('read_window'); }
  need(!/part 1 of|"Reload"$/m.test(r.text.split('own buttons')[0]), 'the buttons of the browser are listed too');
  await call('type_text', { control: 'City', text: 'Lima' });
  r = await call('select_option', { control: 'Size', option: 'Large' });
  need(!r.failed, 'the option was not chosen');
  await call('click', { control: 'Join' });
  need(await has('join '), 'the form was not sent');
  need(done.at(-1) === 'join city=Lima&secret=&size=Large', `the page got: ${done.at(-1)}`);
});

await job('an app that is already open', async () => {
  let r = await call('open_app', { name: win ? 'Notepad' : 'TextEdit' });
  need(!r.failed && /window of your own/.test(r.text) && /in-front/.test(r.text), 'no window of its own, or the one of the person is not named');
  r = await call('read_window', { window: 'in-front' });
  need(!r.failed && /In front/.test(r.text), 'its text is not shown');
  // The person did something a moment ago, but they never went to the pages of the agent.
  await call('clean_up');
  await pause(1500);
  need(!win || !windows().some((w) => /edge/i.test(w.app)), 'pages of the agent are left');
  try { win ? execFileSync('taskkill', ['/f', '/im', 'notepad.exe'], { stdio: 'ignore' }) : execFileSync('pkill', ['-x', 'TextEdit']); } catch {}
  await pause(1500);
});

const editor = win ? 'Notepad' : 'TextEdit', words = 'Milk, eggs and 2 lemons';
await job(`write and save in ${editor}`, async () => {
  let r = await call('open_app', { name: editor });
  if (!win && /New Document/.test(r.text)) r = await call('click', { control: 'New Document' });
  // Windows 11 shows the files of the last time again.
  if (win && !/Untitled/.test(r.text)) r = await call('press_key', { key: 'ctrl+n' });
  r = await call('type_text', { text: words });
  if (r.failed) { const box = r.text.match(/^text box "([^"]+)"/m)?.[1]; r = await call('type_text', { control: box, text: words }); }
  need(/2 lemons/.test(r.text) || /2 lemons/.test((await call('read_window')).text), 'the text is not there');
  // A shortcut never arrives as its letter.
  for (let i = 0; i < 10; i++) {
    r = await call('press_key', { key: `${mod}+a` });
    need(!r.failed && r.text.includes(`${words}"`), `${mod}+a changed the text, time ${i + 1}`);
  }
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
  await call('click', { control: 'Clear' }); // What the job before left in it.
  for (const key of ['7', 'plus', '5', 'equals']) {
    // Something of the person comes up in the middle of a step.
    if (win && key === '5') spawn('cmd', ['/c', 'start "Stranger" conhost.exe cmd /k title Stranger'], { shell: false, windowsVerbatimArguments: true, stdio: 'ignore' });
    const names = { 7: ['Seven', '7'], 5: ['Five', '5'], plus: ['Plus', 'Add', '+'], equals: ['Equals', '='] }[key];
    for (const c of names) { r = await call('click', { control: c }); if (!r.failed) break; }
    need(!r.failed, `no ${key}`);
  }
  need(/\b12\b/.test(r.text), '7 + 5 is not 12 here');
  // All of a sum at once, and the same one again.
  for (let i = 0; i < 2; i++) {
    r = await call('type_text', { text: '240*15%=' });
    need(!r.failed && /It shows now: .*\b36\b/.test(r.text), '15 % of 240 is not 36 here');
  }
  await call('type_text', { text: '7+5=' });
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

await job('go to a folder and rename a file', async () => {
  const place = join(folder, 'Papers');
  mkdirSync(place, { recursive: true });
  writeFileSync(join(place, 'bills.txt'), 'Rent');
  const r = await call('open_app', { name: place });
  need(!r.failed && /bills/.test(r.text), 'the folder is not shown');
  const file = /bills\.txt/.test(r.text) ? 'bills.txt' : 'bills';
  await call('click', { control: file });
  await call('press_key', { key: win ? 'f2' : 'enter' });
  await call('type_text', { text: file.replace('bills', 'January bills'), enter: true });
  need(await until(() => existsSync(join(place, 'January bills.txt'))), 'the file has not got its new name');
});

await job('the menu of a file', async () => {
  const place = join(folder, 'Papers');
  writeFileSync(join(place, 'notes.txt'), 'Milk');
  let r = await call('open_app', { name: place });
  // It was made just now, and the list can be a moment behind.
  for (let i = 0; i < 5 && !/"notes/.test(r.text); i++) { await new Promise((ok) => setTimeout(ok, 600)); r = await call('read_window'); }
  const file = /notes\.txt/.test(r.text) ? 'notes.txt' : 'notes';
  r = await call('click', { control: file, how: 'right' });
  if (win) {
    need(r.failed && /delete a file: files/.test(r.text), 'it does not say what does it');
    r = await call('click', { control: file });
    need(/delete it: files/.test(r.text), 'a click on a file does not say what comes next');
    // To write into the name of a file is to rename it.
    r = await call('type_text', { control: file, text: file.replace('notes', 'old notes') });
    need(await until(() => existsSync(join(place, 'old notes.txt'))), 'the file has not got its new name');
    return;
  }
  need(!r.failed && /Rename/.test(r.text), 'its menu is not shown');
  r = await call('click', { control: 'Rename' });
  need(!r.failed, 'the menu took no click');
  r = await call('type_text', { text: file.replace('notes', 'old notes'), enter: true });
  need(await until(() => existsSync(join(place, 'old notes.txt'))), 'the file has not got its new name');
  // One that nobody used goes away with the next step.
  await call('click', { control: file.replace('notes', 'old notes'), how: 'right' });
  r = await call('open_app', { name: place });
  need(!r.failed, 'the menu is in the way');
  r = await call('read_window'); // Opening it again lists only what is new.
  need(!r.failed && /old notes/.test(r.text), 'the menu is in the way');
});

await job('read a long file to its end, change one line, save it', async () => {
  const file = join(folder, 'Papers', 'plan.txt'), nl = win ? '\r\n' : '\n';
  const all = Array.from({ length: 90 }, (_, i) => `Point ${i + 1} of the plan`);
  all.splice(40, 0, 'Day: Tuesday');
  all.push('The code word is marble');
  writeFileSync(file, all.join(nl));
  let r = await call('open_app', { name: file });
  need(!r.failed, 'the file was not opened');
  const box = r.text.match(/text box "([^"]+)"/)?.[1];
  r = await call('read_window', { find: 'code word' });
  need(/marble/.test(r.text), 'its last line is not shown');
  r = await call('type_text', { control: 'Day: Tuesday', text: 'Day: Friday' });
  need(!r.failed, 'the line was not changed');
  await call('press_key', { key: `${mod}+s` });
  const right = all.join('\n').replace('Tuesday', 'Friday');
  need(await until(() => readFileSync(file, 'utf8').replace(/\r\n?/g, '\n').trim() === right), `the file says: ${readFileSync(file, 'utf8').slice(900, 1200)}`);
  // One more line, the way small models do it: they name the box each time.
  need(box, 'its text box has no name');
  const line = { control: box, text: '\nBring a pen' };
  r = await call('type_text', line);
  need(r.failed, 'one line took the place of the whole text');
  await call('press_key', { key: win ? 'ctrl+end' : 'cmd+down' });
  r = await call('type_text', line);
  need(!r.failed, 'the new line was refused');
  await call('press_key', { key: `${mod}+s` });
  need(await until(() => readFileSync(file, 'utf8').replace(/\r\n?/g, '\n').trim() === `${right}\nBring a pen`), `the file ends: ${readFileSync(file, 'utf8').slice(-120)}`);
});

await job('open a file by its path, and one that is not there', async () => {
  const file = join(folder, 'Papers', 'Dear Ana.txt');
  writeFileSync(file, 'See you on Friday');
  let r = await call('open_app', { name: file });
  need(!r.failed && /See you on Friday/.test(r.text), 'the file is not shown');
  // One that the browser shows comes up as one more page, and goes again with the rest.
  writeFileSync(join(folder, 'Papers', 'Garden.html'), '<title>Garden day</title><h1>Bring gloves</h1>');
  r = await call('open_app', { name: join(folder, 'Papers', 'Garden.html') });
  need(!r.failed && /Garden day/.test(r.text), 'the page of the file is not shown');
  r = await call('open_app', { name: join(folder, 'Papers', 'Nothing.txt') });
  need(r.failed && /no folder or file/.test(r.text), 'it does not say that it is not there');
});

if (win) await job('a file that no app here opens', async () => {
  // Windows asks for an app in a box that is in no list, and then no other window gets any keys.
  const file = join(folder, 'Papers', 'Costs.csv');
  writeFileSync(file, 'What,Price\r\nTent,80');
  let r = await call('open_app', { name: file });
  need(!r.failed && /Tent/.test(r.text), 'the table is not shown');
  writeFileSync(join(folder, 'Papers', 'Plan.odt'), 'x');
  r = await call('open_app', { name: join(folder, 'Papers', 'Plan.odt') });
  need(!r.failed || /No app on this computer opens \.odt/.test(r.text), 'it does not say why');
  const box = execFileSync('powershell', ['-NoProfile', '-Command', '@(Get-Process OpenWith -ErrorAction SilentlyContinue).Count'], { encoding: 'utf8' }).trim();
  need(box === '0', 'Windows asks for an app');
  writeFileSync(join(folder, 'Papers', 'Leaf.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64'));
  r = await call('open_app', { name: join(folder, 'Papers', 'Leaf.png') });
  need(!r.failed || /No app on this computer opens \.png/.test(r.text), 'a picture is not opened');
  r = await call('open_app', { name: join(folder, 'Papers', 'Dear Ana.txt') });
  need(!(await call('press_key', { key: 'ctrl+end' })).failed, 'no key arrives any more');
});

if (win) await job('Windows asks which app should open a file', async () => {
  writeFileSync(join(folder, 'Papers', 'Plan.zqx'), 'x');
  let r = await call('open_app', { name: join(folder, 'Papers') });
  const file = /Plan\.zqx/.test(r.text) ? 'Plan.zqx' : 'Plan';
  r = await call('click', { control: file, button: 'double' });
  // On a slow computer the box comes after the answer. Then the next step tells of it.
  if (!r.failed) { await pause(3000); r = await call('press_key', { key: 'home' }); }
  need(r.failed && /asked in a box which app/.test(r.text), 'it does not say that Windows asks for an app');
  need(!(await call('press_key', { key: 'end' })).failed, 'no key arrives any more');
});

await job('make a folder', async () => {
  const papers = join(folder, 'Papers');
  let r = await call('open_app', { name: papers });
  r = await call('press_key', { key: win ? 'ctrl+shift+n' : 'cmd+shift+n' });
  need(!r.failed, 'no new folder came');
  r = await call('type_text', { text: 'Old letters', enter: true });
  need(await until(() => existsSync(join(papers, 'Old letters'))), 'the folder is not there');
  need(/Old letters/.test(r.text), 'the folder is not shown');
  // The box for the name goes by the name that is in it, too.
  r = await call('press_key', { key: win ? 'ctrl+shift+n' : 'cmd+shift+n' });
  r = await call('type_text', { control: win ? 'New folder' : 'untitled folder', text: 'Bills', enter: true });
  need(!r.failed && await until(() => existsSync(join(papers, 'Bills'))), 'the second folder has not got its name');
});

await job('file chores, each in one step', async () => {
  const place = join(folder, 'Chores'), at = (...n) => join(place, ...n);
  mkdirSync(place, { recursive: true });
  for (const n of ['guests', 'order', 'keep']) writeFileSync(at(`${n}.txt`), n);
  const files = (action, name, to) => call('files', { action, path: at(name), ...(to && { to }) });
  const right = async (r, done, what) => need(!r.failed && await until(done), what);
  await right(await files('new_folder', 'Archive'), () => existsSync(at('Archive')), 'no folder');
  await right(await files('rename', 'guests.txt', 'friends.txt'), () => existsSync(at('friends.txt')) && !existsSync(at('guests.txt')), 'no new name');
  await right(await files('copy', 'friends.txt', 'party.txt'), () => existsSync(at('party.txt')) && existsSync(at('friends.txt')), 'no copy');
  await right(await files('move', 'order.txt', at('Archive')), () => existsSync(at('Archive', 'order.txt')) && !existsSync(at('order.txt')), 'not moved');
  await right(await files('copy', 'friends.txt', at('Archive')), () => existsSync(at('Archive', 'friends.txt')) && existsSync(at('friends.txt')), 'no copy in the other folder');
  await right(await files('zip', 'party.txt'), () => readdirSync(place).some((n) => /party.*\.zip$/.test(n)), 'no zip file');
  // Only a line of it may have been meant, so the first time it is asked back.
  need((await files('delete', 'party.txt')).failed && existsSync(at('party.txt')), 'the whole file went at the first call');
  await right(await files('delete', 'party.txt'), () => !existsSync(at('party.txt')), 'not deleted');
  if (win) { // Its ending can be left away, as in File Explorer.
    writeFileSync(at('solo.txt'), 'solo');
    need((await files('delete', 'solo')).failed && existsSync(at('solo.txt')), 'without its ending the whole file went at the first call');
    await right(await files('delete', 'solo'), () => !existsSync(at('solo.txt')), 'not deleted without its ending');
  }
  // Letters with an accent are one name, however the computer writes them.
  await right(await files('rename', 'friends.txt', 'Übung é.txt'), () => readdirSync(place).some((n) => n.normalize('NFC') === 'Übung é.txt'), 'no accents');
  await right(await files('rename', 'Übung é.txt', 'friends.md'), () => existsSync(at('friends.md')) && !existsSync(at('friends.txt')), 'no other ending');
  await right(await files('rename', 'friends.md', 'friends.txt'), () => existsSync(at('friends.txt')), 'the ending is not back');
  // Another file with almost that name is not meant, nor what lies next to a file.
  mkdirSync(at('Report'));
  for (const n of ['plan.pdf.bak', 'box.zip']) writeFileSync(at(n), n);
  for (const n of ['Report.pdf', 'plan.pdf', 'plan', join('box.zip', 'keep.txt')]) for (const time of [1, 2]) need((await files('delete', n)).failed, `delete ${n} was not refused the time ${time}`);
  need(['Report', 'plan.pdf.bak', 'box.zip', 'keep.txt'].every((n) => existsSync(at(n))), 'the wrong file was deleted');
  need((await files('move', 'keep.txt', at('Nowhere'))).failed, 'moved to a folder that is not there');
  // Nothing is ever replaced, and what is not there is said.
  for (const [action, name, to] of [['rename', 'friends.txt', 'keep.txt'], ['copy', 'friends.txt', 'keep.txt'], ['move', 'friends.txt', at('Archive')], ['new_folder', 'Archive'], ['rename', 'nobody.txt', 'x.txt']]) {
    const r = await files(action, name, to);
    need(r.failed, `${action} ${name} was not refused`);
  }
  await pause(500);
  need(['keep', 'friends'].every((n) => existsSync(at(`${n}.txt`))) && readFileSync(at('keep.txt'), 'utf8') === 'keep', 'a file was lost');
});

// Finder gives a file that an app just saved without its folder. Another one with that name stays.
if (!win) await job('a file that was just saved, and others with its name', async () => {
  const at = (...n) => join(folder, 'Twins', ...n);
  const save = (path, text) => { writeFileSync(`${path}.new`, text); renameSync(`${path}.new`, path); };
  const files = (action, path, to) => call('files', { action, path, ...(to && { to }) });
  const [a, b] = ['A', 'B'].map((n) => at(n, 'Reports'));
  for (const [n, d] of [['a', a], ['b', b]]) {
    mkdirSync(d, { recursive: true });
    writeFileSync(join(d, 'budget.txt'), n);
    need(!(await call('open_app', { name: d })).failed, 'the folder is not shown');
    await pause(1000);
    save(join(d, 'budget.txt'), `${n} again`);
  }
  await pause(1000);
  // The window shows the second folder, with the same name and such a file.
  let r = await files('rename', join(a, 'budget.txt'), 'plan.txt');
  need(readdirSync(b).join() === 'budget.txt', 'the file of the other folder got the name');
  need(!r.failed && await until(() => existsSync(join(a, 'plan.txt'))), 'a file that was just saved got no new name');
  save(join(a, 'plan.txt'), 'a, a third time');
  await pause(1000);
  for (const time of [1, 2]) r = await files('delete', join(b, 'budget.txt'));
  need(existsSync(join(a, 'plan.txt')), 'the wrong file was deleted');
  need(!r.failed && await until(() => !existsSync(join(b, 'budget.txt'))), 'the file is still there');
  // In a list, with a folder in it opened: what is in there is not in the folder of the window.
  const list = at('List');
  mkdirSync(join(list, 'Archive'), { recursive: true });
  for (const f of [['Archive', 'budget.txt'], ['note.txt']]) writeFileSync(join(list, ...f), 'one');
  await call('open_app', { name: list });
  await call('press_key', { key: 'cmd+2' });
  await call('click', { control: 'Archive' });
  await call('press_key', { key: 'right' });
  await pause(1000);
  save(join(list, 'Archive', 'budget.txt'), 'two');
  save(join(list, 'note.txt'), 'two');
  await pause(1000);
  need(/budget/.test((await call('read_window')).text), 'the test did not open the folder in the list');
  for (const time of [1, 2]) need((await files('delete', join(list, 'budget.txt'))).failed, 'what is not there was deleted');
  need(existsSync(join(list, 'Archive', 'budget.txt')), 'the file in the open folder was deleted');
  r = await files('rename', join(list, 'note.txt'), 'done.txt');
  await call('press_key', { key: 'cmd+1' });
  need(!r.failed && await until(() => existsSync(join(list, 'done.txt'))), 'no new name in a list');
});

await job('change words of a text, and add a line', async () => {
  const file = join(folder, 'Papers', 'visit.txt');
  writeFileSync(file, ['Dear Ana', 'the plumber comes on Thursday', 'Bye'].join(win ? '\r\n' : '\n'));
  await call('open_app', { name: file });
  let r = await call('change_text', { old: 'plumber', new: 'electrician' });
  need(!r.failed, 'the word was not changed');
  r = await call('change_text', { new: 'P.S. Bring a key' });
  need(!r.failed, 'the line was not added');
  await call('press_key', { key: `${mod}+s` });
  // Two lines at once, as a model copies them from what it was shown.
  r = await call('change_text', { old: 'comes on Thursday\nBye', new: 'comes on Friday\nSee you' });
  need(!r.failed, 'two lines were not changed');
  await call('press_key', { key: `${mod}+s` });
  const right = 'Dear Ana\nthe electrician comes on Friday\nSee you\nP.S. Bring a key';
  need(await until(() => readFileSync(file, 'utf8').replace(/\r\n?/g, '\n').trim() === right), `the file says: ${readFileSync(file, 'utf8')}`);
});

await job('drag a file into a folder', async () => {
  const place = join(folder, 'Zoop files'), box = join(place, 'Box');
  mkdirSync(box, { recursive: true });
  for (const f of ['letter.txt', 'list.txt']) writeFileSync(join(place, f), f);
  win ? spawn('explorer', [place], { detached: true, stdio: 'ignore' }).unref() : execFileSync('open', [place]);
  await until(() => windows().some((w) => /Zoop files/.test(w.title)), 15);
  await pause(1500);
  const r = await call('read_window', { window: 'Zoop files' });
  const letter = /letter\.txt/.test(r.text) ? 'letter.txt' : 'letter';
  need(r.text.includes(letter), 'the files are not listed');
  // All of them are chosen, and only the one that is named goes.
  await call('press_key', { window: 'Zoop files', key: win ? 'ctrl+a' : 'cmd+a' });
  await call('drag', { window: 'Zoop files', from: letter, to: 'Box' });
  need(await until(() => existsSync(join(box, 'letter.txt'))), 'the file is not in the folder');
  need(existsSync(join(place, 'list.txt')), 'another file was moved too');
  await call('press_key', { window: 'Zoop files', key: win ? 'ctrl+w' : 'cmd+w' });
});

// ---- long jobs, over several apps ----
const text = (file) => readFileSync(file, 'utf8').replace(/\r\n?/g, '\n').trim();
// What a step leads to. A page may need a moment.
async function leads(r, what, why) {
  for (let i = 0; i < 4 && !what.test(r.text); i++) { await pause(700); r = await call('read_window'); }
  need(what.test(r.text), why);
  return r;
}
await job('a long job: orders of a website into a file, a form, and the file put away', async () => {
  done.length = 0;
  const place = join(folder, 'Office'), file = join(place, 'paid.txt'), lines = ['Paid orders'];
  mkdirSync(join(place, 'Archive'), { recursive: true });
  writeFileSync(file, lines[0]);
  let r = await leads(await call('open_website', { url: `${site}/orders` }), /Order 103/, 'the orders are not shown'), total = 0;
  for (const o of [101, 102, 103]) {
    r = await leads(await call('click', { control: `Order ${o}` }), /To pay: \d+/, `order ${o} is not shown`);
    const sum = Number(r.text.match(/To pay: (\d+)/)[1]), who = r.text.match(/Customer: ([^"\n·]+)/)[1].trim();
    r = await leads(await call('click', { control: 'Mark as paid' }), /Book \d+ euros/, 'its question is not shown');
    r = await leads(await call('click', { control: 'OK' }), /Paid, thank you/, `order ${o} is not booked`);
    r = await call('open_app', { name: file });
    need(!r.failed && /Paid orders/.test(r.text), 'the file is not shown');
    lines.push(`${o} ${who} ${sum}`);
    r = await call('change_text', { new: lines.at(-1) });
    need(!r.failed, `the line of ${o} was not added`);
    total += sum;
    r = await leads(await call('read_window', { window: `Order ${o}` }), /All orders/, 'the page is not shown again');
    r = await leads(await call('click', { control: 'All orders' }), /Close the month/, 'the list is not shown again');
  }
  r = await leads(await call('click', { control: 'Close the month' }), /Remarks/, 'the form is not shown');
  await call('select_option', { control: 'Month', option: 'March' });
  await call('type_text', { control: 'Total', text: String(total) });
  await call('type_text', { control: 'Remarks', text: lines.slice(1).join('\n') });
  await call('click', { control: 'I have checked it' });
  r = await leads(await call('click', { control: 'Close month' }), /The month is closed/, 'the form was not sent');
  r = await call('open_app', { name: file });
  await call('press_key', { key: `${mod}+s` });
  need(await until(() => text(file) === lines.join('\n')), `the file says: ${text(file)}`);
  need(!(await call('files', { action: 'copy', path: file, to: 'March.txt' })).failed, 'the file was not copied');
  need(!(await call('files', { action: 'move', path: join(place, 'March.txt'), to: join(place, 'Archive') })).failed, 'the copy was not put away');
  r = await call('open_app', { name: join(place, 'Archive', 'March.txt') });
  need(/103 Chen Wei 310/.test(r.text), 'the file that was put away says something else');
  need(done.join(' ; ') === `paid 101 ; paid 102 ; paid 103 ; month month=March&total=${total}&remarks=${lines.slice(1).join(' / ')}&checked=on`, `the website got: ${done.join(' ; ')}`);
  need(!/asks something first/.test((await call('clean_up')).text), 'it could not tidy up');
});
await job('a long job: go through a list in a file, do each on a page, and tick it off', async () => {
  done.length = 0;
  const file = join(folder, 'Papers', 'to check.txt'), wanted = [1007, 1064, 1131, 1188, 1219];
  writeFileSync(file, wanted.map((n) => `Invoice ${n}`).join(win ? '\r\n' : '\n'));
  await leads(await call('open_app', { name: file }), /1219/, 'the list is not shown');
  await leads(await call('open_website', { url: `${site}/table` }), /Invoice 1\d{3}/, 'the invoices are not shown');
  const sums = [];
  for (const n of wanted) {
    let r = await call('read_window', { window: 'Invoices', find: `Invoice ${n}` });
    need(new RegExp(`${n}`).test(r.text), `invoice ${n} was not found`);
    const row = r.text.split('\n').find((l) => /^\W*button "Open"/.test(l) && l.includes(`${n}`));
    r = await call('click', { control: row?.trim() ?? `Open in row "Invoice ${n}"` });
    need(await has(`open ${n}`), `invoice ${n} was not opened`);
    sums.push((n - 1000) * 7 + 3);
    await leads(await call('read_window', { window: 'to check' }), /Invoice 1219/, 'the list is not shown again');
    r = await call('change_text', { old: `Invoice ${n}`, new: `Invoice ${n} ok, ${sums.at(-1)}.00` });
    need(!r.failed, `invoice ${n} was not ticked off`);
  }
  await call('press_key', { key: `${mod}+s` });
  const right = wanted.map((n, i) => `Invoice ${n} ok, ${sums[i]}.00`).join('\n');
  need(await until(() => text(file) === right), `the file says: ${text(file)}`);
  need(done.join() === wanted.map((n) => `open ${n}`).join(), `the page got: ${done.join()}`);
  await call('clean_up');
});

await job('keep one page of several', async () => {
  const old = windows().map((w) => w.windowId);
  const now = () => windows().filter((w) => !old.includes(w.windowId));
  for (const page of ['form', 'slow', 'table']) await call('open_website', { url: `${site}/${page}` });
  let r = await call('clean_up', { keep: 'Report' });
  await pause(1000);
  const names = now().flatMap((w) => [w.title, ...pagesOf(new RegExp(`^${w.title.replace(/[^\\w ]/g, '.')}$`))]);
  console.log(`   [kept] ${names.join(' | ')}`);
  need(names.some((n) => /Report/.test(n)), 'the page to keep was closed');
  need(!names.some((n) => /Sign up|Invoices/.test(n)), 'a page that nobody wanted to keep is open');
  r = await call('read_window', { window: now().find((w) => /Report/.test(w.title)).windowId });
  need(/Make report/.test(r.text), 'the kept page is not usable');
  await call('press_key', { key: `${mod}+w` });
  // With it goes the window, when nothing else was left in it.
  await until(() => !now().length);
  need(!now().some((w) => /Report|Sign up|Invoices/.test(w.title)), `left behind it: ${now().map((w) => w.title).join(', ')}`);
});

await job('leave nothing behind', async () => {
  for (const page of ['form', 'slow', 'play']) await call('open_website', { url: `${site}/${page}` });
  await call('click', { control: 'More' }); // opens a tab of its own
  const mine = join(folder, 'mine.txt');
  writeFileSync(mine, 'Of the person');
  // Nobody touches this Mac, so in a TextEdit that the agent started it would be the agent's.
  win ? show(mine) : execFileSync('open', ['-n', '-a', 'TextEdit', mine, '--args', '-ApplePersistenceIgnoreState', 'YES']);
  if (win) {
    // The person clicks a link in another app: there is a key or a click of theirs just before it.
    await until(() => windows().some((w) => /mine/.test(w.title)));
    touches();
    spawn('cmd', ['/c', 'start', 'msedge', `${site}/theirs`], { stdio: 'ignore' });
  }
  await pause(4000);
  console.log(windows().map((w) => `   [open] ${w.app}: ${w.title}`).join('\n'));
  let r = await call('clean_up');
  for (let i = 0; i < 4 && /asks something first/.test(r.text); i++) {
    const no = r.text.match(/button "((?:Don.?t save|Delete|No)[^"]*)"/i)?.[1];
    need(no, 'its question cannot be answered');
    await call('click', { control: no });
    r = await call('clean_up');
  }
  await pause(1500);
  const left = windows().map((w) => `${w.app}: ${w.title}`);
  console.log(left.map((w) => `   [left] ${w}`).join('\n'));
  need(left.some((w) => /mine/.test(w)), 'the window of the person was closed');
  need(!win || left.some((w) => /Of the person/.test(w)), 'the page of the person was closed');
  need(!win || left.some((w) => /Stranger/.test(w)), 'a window nobody opened here was closed');
  const own = left.filter((w) => /Sign up|My tasks|Invoices|Report|Play|Garden|Calculator|Settings|Explorer|Finder|zoop-list/.test(w) && !/mine|Of the person/.test(w));
  need(!own.length, `still open: ${own.join(', ')}`);
  const beside = win ? pagesOf(/^Of the person/).filter((t) => /Sign up|My tasks|Invoices|Report|Play|Garden/.test(t)) : [];
  need(!beside.length, `pages of the agent are left next to the one of the person: ${beside.join(', ')}`);
});

if (win) await job('a page and a link of it next to the window of the person', async () => {
  let r = await call('open_website', { url: `${site}/play` });
  need(/Card/.test(r.text), 'the page is not shown');
  r = await call('click', { control: 'More' });
  need(!r.failed, 'the link was not opened');
  await pause(1500);
  need(windows().some((w) => /Report and 1 more/.test(w.title)), 'the link opened no tab next to its page');
  await asks(true);
  await call('clean_up');
  await pause(1500);
  // Edge greets a new computer with a page of its own.
  const left = windows().filter((w) => /edge/i.test(w.app) && !/Year in Review|Welcome/.test(w.title)).map((w) => w.title);
  console.log(`   [left] ${left.join(' | ')}`);
  const beside = pagesOf(/^Of the person/).filter((t) => /Report|Play|Cart/.test(t));
  need(left.length === 1 && /^Of the person/.test(left[0]) && !beside.length, `left open: ${left.join(', ')} ${beside.join(', ')}`);
});

p.kill();
server.close();
if (win) try { execFileSync('taskkill', ['/f', '/im', 'msedge.exe'], { stdio: 'ignore' }); } catch {}
const sorted = times.map(([, ms]) => ms).sort((a, b) => a - b);
console.log(`\n================ ${process.platform} ${process.arch}: ${results.filter(([, e]) => !e).length} of ${results.length} ok, ${times.length} calls, median ${sorted[sorted.length >> 1]} ms, slowest ${sorted.at(-1)} ms`);
for (const [name, problem] of results) console.log(`${problem ? 'NOT OK' : 'ok    '}  ${name}${problem ? `: ${problem}` : ''}`);
process.exit(results.some(([, e]) => e) ? 1 : 0);
