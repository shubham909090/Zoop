// Can a small open model do desktop jobs with Zoop? Runs a pretend desktop behind the real
// client (nothing on screen moves) and lets a local Ollama model work through it.
//   node rust/qa-small-model.mjs ZOOP_CLI MODEL [local|remote] [task]
// OLLAMA_HOST picks the server (default 127.0.0.1:11434).
import { createServer } from 'node:net';
import { spawn } from 'node:child_process';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const [bin, model, mode = 'local', only] = process.argv.slice(2);
const ollama = 'http://' + (process.env.OLLAMA_HOST ?? '127.0.0.1:11434');

// ---- the pretend desktop -------------------------------------------------
const b = (name, on, extra = {}) => ({ role: 'button', name, on, ...extra });
const t = (value) => ({ role: 'statictext', value });
const field = (name, store, key) => ({ role: 'textfield', name, value: store[key] || undefined, set: (v) => (store[key] = v) });
function desktop() {
  const s = { notes: [], draft: '', dark: false, lang: 'English', saved: null, name: '', email: '', sent: null, confirm: false, order: null, filter: '' };
  const people = Array.from({ length: 90 }, (_, i) => ({ name: `Person ${i + 1}`, phone: `555-01${String(i + 10).padStart(2, '0')}` }));
  people[71] = { name: 'Maria Lopez', phone: '555-7788' };
  const orders = [['1040', 'Bakery', '$88.10'], ['1041', 'Garage', '$310.00'], ['1042', 'Flower shop', '$129.50'], ['1043', 'Cinema', '$42.00']];
  const apps = {
    Notes: { title: 'All Notes', open: false, view: () => [b('New Note', () => { s.editing = true; s.draft = ''; }), b('Delete', () => {}, { states: ['disabled'] }), ...s.notes.map(t),
      ...(s.editing ? [{ role: 'textarea', name: 'Note text', value: s.draft || undefined, set: (v) => (s.draft = v) }, b('Save', () => { s.notes.push(s.draft); s.editing = false; })] : [])] },
    Settings: { title: 'Appearance', open: true, view: () => [b('Back', () => {}), { role: 'heading', name: 'Appearance' }, { role: 'checkbox', name: 'Dark mode', states: s.dark ? ['checked'] : [], on: () => (s.dark = !s.dark) },
      { role: 'combobox', name: 'Language', value: s.lang, pick: ['English', 'French', 'German'], choose: (o) => (s.lang = o) }, b('Apply', () => (s.saved = s.lang))] },
    Orders: { title: 'Orders this week', open: true, view: () => [{ role: 'heading', name: 'Orders this week' }, ...orders.flatMap(([id, who, sum]) => [t('Order ' + id), t(who), t(sum), b('Open order ' + id, () => (s.order = id))]), t('4 orders')] },
    'Sign-up': { title: 'New customer', open: true, view: () => [{ role: 'heading', name: 'New customer' }, field('Full name', s, 'name'), field('Email', s, 'email'), b('Cancel', () => {}), b('Submit', () => { s.confirm = true; })] },
    Contacts: { title: 'Contacts', open: true, view: () => [{ role: 'textfield', name: 'Search', value: s.filter || undefined, set: (v) => (s.filter = v) }, ...people.filter((p) => p.name.toLowerCase().includes(s.filter.toLowerCase())).flatMap((p) => [b(p.name, () => {}), t(p.phone)])] },
  };
  const wins = () => {
    const list = Object.entries(apps).filter(([, a]) => a.open).map(([app, a], i) => ({ windowId: 'w-' + (10 + Object.keys(apps).indexOf(app)), app, title: a.title, focused: i === 0, minimized: false, accessible: true }));
    if (s.confirm) list.push({ windowId: 'w-99', app: 'Sign-up', title: 'Confirm', focused: true, minimized: false, accessible: true });
    return list;
  };
  const view = (id) => id === 'w-99' ? [t(`Create customer ${s.name}?`), b('No', () => (s.confirm = false)), b('Yes, create', () => { s.confirm = false; s.sent = { name: s.name, email: s.email }; })] : apps[wins().find((w) => w.windowId === id).app].view();
  let reads = 0, last = null, cursor = null;
  const live = new Map();
  const refuse = (code, message, extra) => { throw Error(JSON.stringify({ ok: false, error: { code, message }, ...extra })); };
  function snapshot(r) {
    let id = r.windowId;
    if (!id) {
      const hit = wins().filter((w) => (!r.app || w.app.toLowerCase().includes(String(r.app).toLowerCase())) && (!r.title || w.title.toLowerCase().includes(String(r.title).toLowerCase())));
      if (hit.length !== 1) refuse(hit.length ? 'AMBIGUOUS_WINDOW' : 'NO_MATCHING_WINDOW', 'No single open window matches. List windows.', { candidates: wins() });
      id = hit[0].windowId;
    }
    const w = wins().find((x) => x.windowId === id);
    if (!w) refuse('WINDOW_NOT_FOUND', 'Window unavailable. List windows again.');
    for (const [k, v] of live) if (v.id === id) live.delete(k);
    const sid = 's' + String(++reads).padStart(5, '0') + 'abc';
    let n = 0;
    let controls = view(id).map((c) => {
      const act = c.on || c.set || c.choose;
      const ref = act ? `@${sid}:e${++n}` : undefined;
      if (ref) live.set(ref, { id, c });
      return { role: c.role, ...(c.name ? { name: c.name } : {}), ...(c.value ? { value: c.value } : {}), states: c.states ?? [], actions: act ? ['Click'] : [], depth: 3, ...(ref ? { ref } : {}) };
    });
    const has = (c, q) => [c.name, c.value].some((v) => v?.toLowerCase().includes(q.toLowerCase()));
    if (r.query) controls = controls.filter((c) => has(c, r.query));
    if (r.waitSeconds) { if (!controls.length) refuse('NOT_FOUND', `"${r.query}" did not appear within ${r.waitSeconds} s.`); return { ok: true, found: true, windowId: id, app: w.app, title: w.title, snapshotId: sid, complete: true, controls }; }
    if (r.role) controls = controls.filter((c) => c.role.includes(r.role));
    if (r.interactive) controls = controls.filter((c) => c.ref);
    const total = controls.length;
    if (r.limit) controls = controls.slice(0, r.limit);
    last = id;
    return { ok: true, windowId: id, app: w.app, title: w.title, snapshotId: sid, complete: true, controls, shownControls: controls.length, totalControls: total, next: 'Use only refs from this snapshot.' };
  }
  function act(ref, fn) {
    const hit = live.get(ref);
    if (!hit) refuse('STALE_REF', 'Take a fresh snapshot (STALE_REF)');
    fn(hit.c);
    cursor = hit.c.set ?? null;
    last = hit.id;
    return { ok: true, ref, windowId: hit.id, delivery: 'delivered_unverified', inputPath: 'accessibility' };
  }
  function engine(r) {
    const after = (v) => (r.verify || r.expect) && wins().some((w) => w.windowId === last) ? { ...v, snapshot: snapshot({ windowId: last, ...(r.query ? { query: r.query } : {}) }) } : v;
    switch (r.op) {
      case 'status': return { ok: true, platform: 'macos' };
      case 'windows': { const list = wins().filter((w) => (!r.app || w.app.toLowerCase().includes(r.app.toLowerCase())) && (!r.title || w.title.toLowerCase().includes(r.title.toLowerCase()))); return { ok: true, windows: list, total: list.length }; }
      case 'snapshot': return r.windowIds ? { ok: true, results: r.windowIds.map((windowId) => snapshot({ ...r, windowId })) } : snapshot(r);
      case 'launch': { const app = Object.keys(apps).find((a) => a.toLowerCase() === String(r.app).toLowerCase()); if (!app) throw Error('No installed app matched. Use its full application name.'); apps[app].open = true; return { ok: true, app, windows: wins().filter((w) => w.app === app) }; }
      case 'click': return after(act(r.ref, (c) => c.on?.()));
      case 'rightClick': case 'scroll': return after(act(r.ref, () => {}));
      case 'control': return act(r.ref, (c) => { if (r.action === 'select') { if (!c.pick?.includes(r.option)) refuse('ACTION_FAILED', 'No such option: ' + r.option); c.choose(r.option); } else if (r.action !== 'expand' && r.action !== 'collapse') { const on = (c.states ?? []).includes('checked'); if (r.action === 'toggle' || (r.action === 'check') !== on) c.on?.(); } });
      case 'setValue': return after(act(r.ref, (c) => { if (!c.set) refuse('ACTION_FAILED', 'This control takes no text.'); c.set(r.text); }));
      case 'press': if (r.text !== undefined) cursor?.(r.text);
      case 'window': case 'surface': return { ok: true, windowId: r.windowId, delivery: 'delivered_unverified' };
      case 'team': return { ok: true, claims: [] };
      case 'batch': return { ok: true, results: r.steps.map(engine) };
      default: throw Error('Unsupported action');
    }
  }
  return { s, engine };
}
const TASKS = {
  note: ['Write a new note in the Notes app that says: Buy milk and eggs. Save it.', (s) => s.notes.length === 1 && /buy milk and eggs/i.test(s.notes[0])],
  total: ['Look in the Orders app. What is the amount of order 1042? Answer with the amount.', (s, a) => /129\.50/.test(a)],
  dark: ['Turn on Dark mode in the Settings app.', (s) => s.dark === true],
  language: ['In the Settings app, change the Language to French and apply it.', (s) => s.saved === 'French'],
  customer: ['In the Sign-up app, create a new customer: full name Ana Silva, email ana@example.com. Finish the whole process.', (s) => s.sent?.name === 'Ana Silva' && s.sent?.email === 'ana@example.com'],
  phone: ['Find the phone number of Maria Lopez in the Contacts app. Answer with the number.', (s, a) => /555-7788/.test(a)],
};

// ---- the real client in front of it ----------------------------------------
const home = mkdtempSync(join(tmpdir(), 'zoop-small-'));
const token = 'a'.repeat(64), sock = join(home, 's.sock');
let desk = desktop();
const server = createServer((c) => {
  let buf = '';
  c.on('error', () => {});
  c.on('data', (d) => {
    buf += d;
    for (let i; (i = buf.indexOf('\n')) >= 0; ) {
      const m = JSON.parse(buf.slice(0, i));
      buf = buf.slice(i + 1);
      const r = m.request.kind === 'device' && m.request.action === 'run' ? m.request.command : m.request;
      let reply;
      try {
        const session = { connected: true, stage: 'ready', grants: { view: true, interact: true, terminal: false }, screen: 'off' };
        reply = { id: m.id, ok: true, result: r.kind === 'engine' ? desk.engine(r.request) : session };
      } catch (e) { reply = { id: m.id, ok: false, error: e.message }; }
      c.write(JSON.stringify(reply) + '\n');
    }
  });
}).listen(sock);
writeFileSync(join(home, 'agent-endpoint.json'), JSON.stringify({ token, path: sock, reuse: 1 }), { mode: 0o600 });
function client() {
  const p = spawn(bin, mode === 'local' ? ['mcp', 'local'] : ['mcp'], { env: { ...process.env, PAIRKITE_PROFILE: home }, stdio: ['pipe', 'pipe', 'inherit'] });
  let buf = '', n = 0;
  const wait = {};
  p.stdout.on('data', (d) => { buf += d; for (let i; (i = buf.indexOf('\n')) >= 0; ) { const m = JSON.parse(buf.slice(0, i)); buf = buf.slice(i + 1); wait[m.id]?.(m); } });
  return { rpc: (method, params) => new Promise((r) => { wait[++n] = r; p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id: n, method, params }) + '\n'); }), stop: () => p.kill() };
}
const rows = [];
for (const [name, [task, good]] of Object.entries(TASKS)) {
  if (only && only !== name) continue;
  desk = desktop();
  const c = client(), started = Date.now();
  const { result: init } = await c.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'qa', version: '1' } });
  const { result: { tools } } = await c.rpc('tools/list', {});
  const messages = [{ role: 'system', content: init.instructions + (mode === 'local' ? '' : '\nThe remote computer is already connected and allowed.') }, { role: 'user', content: task }];
  let answer = '', steps = 0, errors = 0, tokens = 0, stop = 'done';
  for (;;) {
    const res = await fetch(ollama + '/api/chat', { method: 'POST', signal: AbortSignal.timeout(240000), body: JSON.stringify({ model, messages, stream: false, options: { temperature: 0, num_ctx: 8192, seed: 1, num_predict: 4000 }, tools: tools.map((x) => ({ type: 'function', function: { name: x.name, description: x.description, parameters: x.inputSchema } })) }) }).then((r) => r.json()).catch((e) => ({ error: String(e) }));
    if (res.error) { stop = res.error; break; }
    tokens = Math.max(tokens, res.prompt_eval_count ?? 0);
    messages.push(res.message);
    if (!res.message.tool_calls?.length) { answer = res.message.content; break; }
    for (const call of res.message.tool_calls) {
      const { result, error } = await c.rpc('tools/call', { name: call.function.name, arguments: call.function.arguments });
      const text = result?.content?.[0]?.text ?? 'Error: ' + error?.message;
      if (error || result?.isError) errors++;
      if (process.env.SHOW) console.log(`  ${call.function.name} ${JSON.stringify(call.function.arguments)}\n    ${text.slice(0, 700).replaceAll('\n', '\n    ')}`);
      messages.push({ role: 'tool', content: text, tool_name: call.function.name });
      steps++;
    }
    if (steps >= 20) { stop = 'too many steps'; break; }
  }
  c.stop();
  const ok = !!good(desk.s, answer);
  if (process.env.SHOW) console.log('  answer:', answer.slice(0, 300));
  rows.push({ task: name, ok, steps, errors, peakTokens: tokens, seconds: Math.round((Date.now() - started) / 1000), stop });
  console.log(JSON.stringify(rows.at(-1)));
}
console.log(`${model} ${mode}: ${rows.filter((r) => r.ok).length}/${rows.length} tasks, ${rows.reduce((a, r) => a + r.steps, 0)} steps`);
server.close();
rmSync(home, { recursive: true, force: true });
process.exit(0);
