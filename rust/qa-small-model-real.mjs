// Can a small open model do real jobs in the real apps of this computer with Zoop?
// It opens apps and websites, types, and saves files in a folder of its own (PAPERS below).
// Every job starts with the same papers and a new conversation, and what it opened is closed.
//   node rust/qa-small-model-real.mjs ZOOP_CLI MODEL [job,job]
// NEW=1 does twelve other jobs that Zoop was never tuned on.
// OLLAMA_HOST picks the server (default 127.0.0.1:11434). SHOW=1 prints every step.
import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { deflateSync } from 'node:zlib';

const [bin, model, only] = process.argv.slice(2);
if (!bin || !model) throw Error('node rust/qa-small-model-real.mjs ZOOP_CLI MODEL [job,job]');
const win = process.platform === 'win32';
const ollama = 'http://' + (process.env.OLLAMA_HOST ?? '127.0.0.1:11434');
const most = Number(process.env.STEPS ?? 30), context = Number(process.env.NUM_CTX ?? 16384);
const PAPERS = win ? 'C:\\Users\\Public\\Papers' : '/private/tmp/zoop-test/Papers';
const at = (...names) => join(PAPERS, ...names);

// ---- the papers -----------------------------------------------------------
const letter = `Dear neighbours,

This is the letter about the works in our house in the new year. Please read it to the end, as some of it needs your help. The builders begin in the first week and will stay for about a month, on working days only, between eight and five.

The stairs will be painted first. During that time please use the back door and keep the hall free of bicycles, shoes and boxes. The painters bring their own ladders, which stay in the cellar overnight.

After that the lift is checked. It stands still for two days. Anyone who needs help with shopping can ring at the ground floor, where somebody is at home all day and glad to carry a bag or two.

The roof comes next. It will be loud, and there may be dust on the balconies, so please take in washing, plants and chairs. The scaffolding stays until the last tile is on, whatever the weather does.

Then there is the water. The pipes in the cellar are older than most of us, and two of them drip. For this the plumber comes on Thursday the 21st at nine, and the water is off until noon that day.

Fill a few bottles the evening before. Thank you all for your patience, and a good start into the new year.

Your house committee
`;
function pdf(lines) {
  const text = `BT /F1 14 Tf 72 740 Td 20 TL ${lines.map((l) => `(${l}) Tj T*`).join(' ')} ET`;
  const parts = ['<< /Type /Catalog /Pages 2 0 R >>', '<< /Type /Pages /Kids [3 0 R] /Count 1 >>', '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>', `<< /Length ${text.length} >>\nstream\n${text}\nendstream`, '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>', `<< /Note (${'.'.repeat(12000)}) >>`];
  let out = '%PDF-1.4\n'; const starts = [];
  parts.forEach((p, i) => { starts.push(out.length); out += `${i + 1} 0 obj\n${p}\nendobj\n`; });
  const xref = out.length;
  return `${out}xref\n0 ${parts.length + 1}\n0000000000 65535 f \n${starts.map((s) => `${String(s).padStart(10, '0')} 00000 n \n`).join('')}trailer\n<< /Size ${parts.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
}
// A blue picture that is wider than high.
function picture(w, h) {
  const crc = (b) => { let c = ~0; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1; } return ~c >>> 0; };
  const part = (type, data) => { const body = Buffer.concat([Buffer.from(type), data]), n = Buffer.alloc(4), end = Buffer.alloc(4); n.writeUInt32BE(data.length); end.writeUInt32BE(crc(body)); return Buffer.concat([n, body, end]); };
  const head = Buffer.alloc(13); head.writeUInt32BE(w, 0); head.writeUInt32BE(h, 4); head.set([8, 2, 0, 0, 0], 8);
  const row = Buffer.concat([Buffer.alloc(1), Buffer.alloc(w * 3).map((_, i) => [43, 77, 255][i % 3])]);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), part('IHDR', head), part('IDAT', deflateSync(Buffer.concat(Array(h).fill(row)))), part('IEND', Buffer.alloc(0))]);
}
const papers = {
  'bills.txt': 'Rent 900\nPower 60\n',
  'guests.txt': 'Ana\nBen\nCarla\nDinesh\nEva\nFarid\nGita\n',
  'plan.txt': 'Meeting plan\nRoom: 4\nDay: Tuesday\nTime: 10:30\nBring: the budget\n',
  'shopping.txt': 'Eggs\nBread\nButter\nTwo lemons\n',
  'order.txt': 'Order of 12 December\n\nTable 120\nLamp 45\nTwo chairs 98\n\nDelivery is free. Pay by 5 January.\n',
  'letter.txt': letter,
  'Budget.csv': 'Item,Price,Count,Total\nTent,120,2,240\nLamp,35,4,140\nRope,12,10,120\nSum,,,500\n',
  'Invitation.pdf': pdf(['Dear Ana,', 'you are invited to the summer party of our street.', 'It is on Saturday, 14 June, at five in the garden of number 12.', 'Please bring a salad.']),
};
const MARK = join(PAPERS, '..', 'zoop-test-papers.txt');
if (existsSync(PAPERS) && !existsSync(MARK)) throw Error(`${PAPERS} is there already, and not from this test`);
function fresh() {
  mkdirSync(PAPERS, { recursive: true });
  writeFileSync(MARK, 'Made by qa-small-model-real.mjs, which removes it again.\n');
  for (const f of readdirSync(PAPERS)) rmSync(at(f), { recursive: true, force: true, maxRetries: 5 });
  if (process.env.NEW && !win) writeFileSync(at('Picture.png'), picture(120, 60));
  for (const [name, text] of Object.entries(papers)) writeFileSync(at(name), win ? text.replaceAll('\n', name.endsWith('pdf') ? '\n' : '\r\n') : text);
}

// ---- two pages of our own -------------------------------------------------
const pages = {
  '/form.html': `<!doctype html><meta charset=utf-8><title>Trip form</title><style>body{font:16px system-ui;max-width:640px;margin:30px auto}label{display:block;margin:12px 0}</style>
<h1>Book a trip</h1><form onsubmit="event.preventDefault();out.textContent='Booked: '+[n.value,c.value,m.checked,document.querySelector('[name=s]:checked')?.value,d.value,t.value].join(' | ')">
<label>Full name <input id=n></label><label>City <select id=c><option>Choose…<option>Berlin<option>Lisbon<option>Oslo</select></label>
<label><input type=checkbox id=m> Send me a reminder</label><label><input type=radio name=s value=window> Window seat</label><label><input type=radio name=s value=aisle> Aisle seat</label>
<label>Nights <input id=d type=number value=1></label><label>Notes <textarea id=t></textarea></label><button>Book</button></form><p id=out role=status></p>
<table id=tb></table><script>for(let i=1;i<=60;i++)tb.insertAdjacentHTML('beforeend',\`<tr><td>Guest \${i}<td><button onclick="out.textContent='Removed guest \${i}'">Remove</button>\`)</script><p>End of page</p>`,
  '/bridge.html': `<!doctype html><title>The old bridge</title><h1>The old bridge</h1><p>The old bridge over the river was planned for more than thirty years before anyone laid a stone. Three mayors argued about where it should stand, two engineers left the town in anger, and the ferryman, who had the most to lose, wrote a letter to the king every spring. In the end a dry summer decided it: the river was so low that people simply walked across, and saw how close the other side was. Work began in the autumn with forty men and a dozen horses. The first winter took away half of the scaffolding, the second one took nothing, and in the third year the two halves met. It is 312 metres long, and stands on nine arches of grey stone.</p>`,
};
const web = createServer((q, r) => { r.writeHead(pages[q.url] ? 200 : 404, { 'content-type': 'text/html; charset=utf-8' }); r.end(pages[q.url] ?? 'Nothing here'); });
await new Promise((ok) => web.listen(8765, '127.0.0.1', ok));

// ---- the jobs -------------------------------------------------------------
const editor = win ? 'Notepad' : 'TextEdit', files = win ? 'File Explorer' : 'Finder', other = win ? 'Microsoft Edge' : 'Safari';
const [text, saved] = win ? ['text', 'txt'] : ['TextEdit document', 'rtf'];
const site = 'https://the-internet.herokuapp.com';
const has = (name, want) => () => want.test(readFileSync(at(...name.split('/')), 'utf8').replaceAll('\r', ''));
const there = (name, kind) => () => { const s = statSync(at(name)); return kind === 'folder' ? s.isDirectory() : true; };
// name, the task, what the answer has to say (or what has to be on the disk)
const jobs = [
  // Apps
  ['calc', 'Use the Calculator app to work out 1284 times 37, and tell me the result.', /47[,. ]?508/],
  ['percent', 'What is 15 percent of 240? Work it out in the Calculator app.', /\b36\b/],
  ['miles', 'How many kilometres are 26 miles? Work it out with the Calculator app: one mile is 1.609 kilometres.', /41[.,]8/],
  ...(win ? [
    ['version', 'Which edition of Windows does this computer have? Look in Settings, under System, About. Do not change anything.', /Windows (11|Server)/],
    ['memory', 'How much RAM does this computer have? Look in Settings, under System, About. Do not change anything.', /\d+([.,]\d+)?\s*GB/],
  ] : [
    ['version', 'Which macOS version does this Mac have? Look in System Settings, under General, About. Do not change anything.', /\b\d\d\.\d/],
    ['chip', 'Which chip does this Mac have? Look in System Settings, under General, About. Do not change anything.', /M\d/],
    ['word', 'Open the Dictionary app and look up the word serendipity. Tell me its meaning in one sentence.', /chance|happy|fortun/],
    ['city', 'In the Clock app, open the World Clock tab and tell me which cities are listed. Do not change anything.', /[A-Z][a-z]+/],
    ['points', `In Numbers, make a new blank spreadsheet with the names Ana, Ben and Carla in the first column and their points 12, 7 and 9 in the second. Save it as Points in the folder ${PAPERS}`, there('Points.numbers')],
  ]),
  ['storage', `How much storage is still free on this ${win ? 'computer' : 'Mac'}? Look in ${win ? 'Settings, under System, Storage' : 'System Settings'}.`, /\d+([.,]\d+)?\s*GB/],
  // Files
  ['note', `In ${editor}, write a new document with three lines: Rice, Tea, Soap. Save it with the name Shopping list in the folder ${PAPERS}`, has(`Shopping list.${saved}`, /Rice[^]*Tea[^]*Soap/)],
  ['rename', `In ${files}, go to the folder ${PAPERS} and rename the file bills.txt to January bills.txt`, has('January bills.txt', /Rent/)],
  ['folder', `Make a new folder named Old letters in the folder ${PAPERS}`, there('Old letters', 'folder')],
  ['archive', `In the folder ${PAPERS} make a new folder named Archive and move the file order.txt into it.`, has('Archive/order.txt', /Table 120/)],
  ['copy', `Make a copy of the file ${at('guests.txt')} with the name party.txt in the same folder.`, () => ['party.txt', 'guests.txt'].every((n) => has(n, /Carla/)())],
  ['big', `Which file in the folder ${PAPERS} is the biggest?`, /invitation/i],
  ['order', `Open the file ${at('order.txt')} and tell me what the three things cost together.`, /263/],
  ['letter', `Open the file ${at('letter.txt')} and tell me on which day the plumber comes.`, /Thursday/],
  ['invited', `Open the file ${at('Invitation.pdf')} and tell me what I should bring.`, /salad/i],
  ['budget', `Open the file ${at('Budget.csv')} and tell me how much the tents cost in total.`, /240/],
  ['change', `In the file ${at('plan.txt')} change the day from Tuesday to Friday and save the file.`, has('plan.txt', /^Meeting plan\nRoom: 4\nDay: Friday\nTime: 10:30\nBring: the budget\s*$/)],
  ['add', `Add Milk as a new line at the end of the file ${at('shopping.txt')} and save it.`, has('shopping.txt', /^Eggs\nBread\nButter\nTwo lemons\s+Milk\s*$/)],
  ['replace', `In the file ${at('letter.txt')} change the word plumber to electrician and save it.`, () => readFileSync(at('letter.txt'), 'utf8').replaceAll('\r', '').trim() === letter.replace('plumber', 'electrician').trim()],
  ['count', `Open the file ${at('guests.txt')} and count the guests. Then write only that number into a new ${text} and save it as Count in the folder ${PAPERS}`, has(`Count.${saved}`, /\b7\b/)],
  ['total', `Open ${at('bills.txt')} and add up the two amounts. Write only the sum into a new ${text} and save it as Total in the folder ${PAPERS}`, has(`Total.${saved}`, /\b960\b/)],
  // The web into a file
  ['tower', `Find out on en.wikipedia.org in which year the Eiffel Tower opened. Write that year into a new ${text} and save it as Tower in the folder ${PAPERS}`, has(`Tower.${saved}`, /1889/)],
  ['author', `Open https://quotes.toscrape.com and look who said the first quote. Write the name into a new ${text} and save it as Author in the folder ${PAPERS}`, has(`Author.${saved}`, /Einstein/)],
  // Forms and pages
  ['trip', 'Open http://127.0.0.1:8765/form.html and book a trip: Full name Asha Rao, city Lisbon, with a reminder, an aisle seat, 3 nights. Then press Book and tell me the line that appears.', /Asha Rao \| Lisbon \| true \| aisle \| 3/],
  ['bridge', 'Open http://127.0.0.1:8765/bridge.html and tell me how long the old bridge is.', /312/],
  ['contact', 'Open https://demoqa.com/text-box and fill in: full name Asha Rao, email asha@example.com, current address 5 Lake Road. Press Submit and tell me the name that the page shows below.', /Asha Rao/],
  ['pizza', 'Open https://httpbin.org/forms/post and order a large pizza with onion for Ana Silva, then submit the order. Tell me which size and topping the answer shows.', /large[^]*onion|onion[^]*large/i],
  ['todo', 'Open https://todomvc.com/examples/react/dist/ and add three tasks: Buy milk, Call Ana, Water plants. Then tick off Call Ana and tell me how many items the page says are left.', /\b(2|two)\b/i],
  ['shop', 'Open https://www.demoblaze.com , open the phone Samsung galaxy s6, add it to the cart, then open the cart and tell me the total shown there.', (a) => (a.match(/\d+/g) ?? []).some((n) => Number(n) >= 360 && Number(n) % 360 === 0)],
  ['book', "On the site books.toscrape.com, find the price of the book 'Sharp Objects'.", /47\.82/],
  ['travel', 'On https://books.toscrape.com open the category Travel and tell me the price of the cheapest book in it.', /23\.21/],
  ['poetry', 'How many books are in the category Poetry on https://books.toscrape.com ?', /\b19\b/],
  ['quote', 'Open https://quotes.toscrape.com , go to its second page and tell me who said the first quote there.', /Marilyn Monroe/],
  ['wiki', 'Look up the Eiffel Tower on en.wikipedia.org and tell me the year it opened.', /1889/],
  ['tall', 'On en.wikipedia.org, look up the Burj Khalifa and tell me its height in metres.', /82[89]/],
  ['lake', 'Look up Lake Baikal on en.wikipedia.org and tell me how deep it is at its deepest point.', /1[,. ]?6(42|37)/],
  ['moby', 'Open https://httpbin.org/html and tell me who wrote the book this text is from.', /Melville/],
  ['python', 'Open https://www.python.org and tell me which Python version it offers for download.', /3\.1\d\.\d/],
  ['drop', `Open ${site}/dropdown in ${other} and choose Option 2 in the dropdown. Tell me what is chosen now.`, /Option 2/],
  ['boxes', `Open ${site}/checkboxes in ${other}. Tick checkbox 1 and untick checkbox 2. Then tell me the state of both.`, /1\W.{0,60}\b(checked|ticked|on|selected)\b[^]*2\W.{0,60}\b(unchecked|unticked|off|not|unselected)\b/i],
  ['wait', `Open ${site}/dynamic_loading/2 , press Start, wait until it is loaded and tell me the text that appears.`, /Hello World/],
  ['enable', `Open ${site}/dynamic_controls , press Enable, then type hello into the text box and tell me which message the page shows.`, /enabled/i],
  ['due', `Open ${site}/tables and tell me how much Jason Doe has due.`, /100(\.00)?/],
  ['prompt', `Open ${site}/javascript_alerts , press the button for a JS Prompt, enter Lakes and confirm. Then tell me what the page says as the result.`, /You entered: Lakes/],
  ['elements', `Open ${site}/add_remove_elements/ , press Add Element three times, then press one of the Delete buttons. Tell me how many Delete buttons are left.`, /\b(2|two)\b/i],
];
// Written when Zoop was done with the jobs above, and never tried before. NEW=1 does these.
const gone = (name) => !existsSync(at(name));
const fresher = [
  ['zip', `Compress the file letter.txt in the folder ${PAPERS} into a zip file.`, () => readdirSync(PAPERS).some((f) => f.endsWith('.zip') && statSync(at(f)).size > 500)],
  ['files', `How many files are in the folder ${PAPERS} ?`, win ? /\b(8|eight)\b/i : /\b(9|nine)\b/i],
  ['cheapest', `Open ${at('Budget.csv')} and tell me which item has the lowest price for one piece.`, /rope/i],
  ['lift', `Open the file ${at('letter.txt')} and tell me for how many days the lift does not work.`, /\b(2|two)\b/i],
  ['twice', `In the folder ${PAPERS} rename guests.txt to friends.txt and plan.txt to agenda.txt`, () => gone('guests.txt') && gone('plan.txt') && /Carla/.test(readFileSync(at('friends.txt'), 'utf8')) && /Meeting/.test(readFileSync(at('agenda.txt'), 'utf8'))],
  ['delete', `Delete the last line of the file ${at('guests.txt')} and save it. Leave the other names as they are.`, has('guests.txt', /^Ana\nBen\nCarla\nDinesh\nEva\nFarid\s*$/)],
  ['weight', 'Work out in the Calculator app how much 18 boxes of 23.5 kilograms weigh together, and then how much is left when 7 kilograms are taken away. Tell me both numbers.', /423[^]*416/],
  win ? ['clock', 'Which time zone is this computer set to? Look in Settings, under Time & language, Date & time. Do not change anything.', /UTC|Coordinated/i]
    : ['turn', `Open the picture ${at('Picture.png')} in Preview, turn it to the left once and save it.`, () => { const b = readFileSync(at('Picture.png')); return b.readUInt32BE(16) === 60 && b.readUInt32BE(20) === 120; }],
  ['curie', 'Find out on en.wikipedia.org in which city Marie Curie was born.', /Warsaw/],
  ['humor', 'Open https://quotes.toscrape.com , open the tag humor and tell me who said the first quote there.', /Jane Austen/],
  ['stock', "On https://books.toscrape.com open the book 'Soumission' and tell me how many of it are in stock.", /\b20\b/],
  ['licence', 'Open https://github.com/ollama/ollama and tell me under which licence it is published.', /MIT/],
];
if (process.env.NEW) jobs.splice(0, jobs.length, ...fresher);

// ---- one job --------------------------------------------------------------
async function run([name, task, want]) {
  fresh();
  console.log(`\n================ ${name}: ${task}`);
  const p = spawn(bin, ['mcp', 'local'], { env: { ...process.env, ZOOP_AGENT: 'small-' + name }, stdio: ['pipe', 'pipe', 'inherit'] });
  let buf = '', n = 0; const waiting = {};
  p.stdout.on('data', (d) => { buf += d; for (let i; (i = buf.indexOf('\n')) >= 0;) { const m = JSON.parse(buf.slice(0, i)); buf = buf.slice(i + 1); waiting[m.id]?.(m); } });
  const rpc = (method, params) => new Promise((ok) => { waiting[++n] = ok; p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n'); });
  const windows = async () => ((await rpc('tools/call', { name: 'list_windows', arguments: {} })).result?.content?.[0]?.text ?? '').split('\n').filter((l) => /\bw-\d+/.test(l));
  const id = (line) => line.match(/\bw-\d+/)[0];
  const { result: { instructions } } = await rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'small-model', version: '1' } });
  const { result: { tools } } = await rpc('tools/list', {});
  const before = (await windows()).map(id);
  const start = Date.now();
  const messages = [{ role: 'system', content: instructions }, { role: 'user', content: task }];
  const row = { job: name, ok: false, steps: 0, refused: 0, tokens: 0, seconds: 0, model: 0 };
  let answer = '';
  while (row.steps < most) {
    const from = Date.now();
    const body = { model, messages, stream: false, think: process.env.THINK === '1', options: { temperature: 0, num_ctx: context, seed: 1, num_predict: 2000 }, tools: tools.map((t) => ({ type: 'function', function: { name: t.name, description: t.description, parameters: t.inputSchema } })) };
    const res = await fetch(ollama + '/api/chat', { method: 'POST', signal: AbortSignal.timeout(900_000), body: JSON.stringify(body) }).then((r) => r.json()).catch((e) => ({ error: String(e) }));
    row.model += Date.now() - from;
    if (res.error) { row.stopped = res.error; break; }
    row.tokens = Math.max(row.tokens, res.prompt_eval_count ?? 0);
    messages.push(res.message);
    if (!res.message.tool_calls?.length) {
      answer = res.message.content;
      if (!answer.trim()) console.log(`NO ANSWER ${JSON.stringify({ ...res, context: undefined })}`);
      break;
    }
    for (const { function: f } of res.message.tool_calls) {
      const t = Date.now(), { result, error } = await rpc('tools/call', { name: f.name, arguments: f.arguments });
      const said = result?.content?.[0]?.text ?? 'Error: ' + error?.message;
      row.steps++;
      if (error || result?.isError) row.refused++;
      if (process.env.SHOW) console.log(`>>> ${f.name} ${JSON.stringify(f.arguments)}${error || result?.isError ? '  REFUSED' : ''}  [${Date.now() - t} ms]\n    ${said.slice(0, 1500).replaceAll('\n', '\n    ')}`);
      messages.push({ role: 'tool', content: said, tool_name: f.name });
    }
  }
  if (row.steps >= most) row.stopped = 'too many steps';
  row.seconds = Math.round((Date.now() - start) / 1000);
  row.model = Math.round(row.model / 1000);
  const tidied = (await rpc('tools/call', { name: 'clean_up', arguments: {} })).result?.content?.[0]?.text;
  // Nothing that this job opened may stay.
  const stays = (await windows()).filter((l) => !before.includes(id(l)));
  row.left = stays.length;
  if (stays.length) console.log(`STILL OPEN\n${stays.join('\n')}\n${tidied}`);
  p.kill();
  try { row.ok = want instanceof RegExp ? want.test(answer) : !!want(answer); } catch {}
  console.log(`${row.ok ? 'ok ' : 'NOT'} ${answer.slice(0, 400)}\n${JSON.stringify(row)}`);
  return row;
}

// PART=2/3 does the second third of them, for several computers at once.
const [part, parts] = (process.env.PART ?? '1/1').split('/').map(Number);
const chosen = jobs.filter((j) => !only || only.split(',').includes(j[0])).filter((_, i) => i % parts === part - 1);
const rows = [];
for (const job of chosen) rows.push(await run(job));
rmSync(PAPERS, { recursive: true, force: true, maxRetries: 5 });
rmSync(MARK, { force: true });
const middle = (key) => rows.map((r) => r[key]).sort((a, b) => a - b)[rows.length >> 1];
console.log(`\n${model}: ${rows.filter((r) => r.ok).length} of ${rows.length} jobs, half of them within ${middle('seconds')} s and ${middle('tokens')} tokens. Windows left open: ${rows.reduce((n, r) => n + r.left, 0)}. Not done: ${rows.filter((r) => !r.ok).map((r) => r.job).join(', ') || 'none'}`);
process.exit(0);
