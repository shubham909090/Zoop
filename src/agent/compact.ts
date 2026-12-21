// Agents read snapshots as text. One line per control keeps a page read about
// ten times smaller than the raw JSON (which repeats action lists, depths and
// descriptions equal to the name). Set ZOOP_JSON=1 (or the CLI's leading
// --json) for the raw objects. Keep in step with rust/src/cli.rs `compact`.

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => !!v && typeof v === 'object' && !Array.isArray(v);
const SKIP = new Set(['ref', 'role', 'name', 'description', 'value', 'states', 'actions', 'depth']);

/** Long texts (chat messages, page paragraphs) are cut in big whole-window reads; a filtered read shows them whole. */
export const CLIP = { controls: 25, chars: 160 };
const clip = (s: string, max: number) => (s.length > max ? `${s.slice(0, max)}…(+${s.length - max})` : s);

/** `@s1:e5 textfield "Address" = "trello.com" focused` */
export function controlLine(c: Obj, max = Infinity): string {
  const text = (v: unknown) => (typeof v === 'string' && v !== '' ? clip(v, max) : undefined);
  const name = text(c.name);
  const description = text(c.description);
  const value = text(c.value);
  const actions = Array.isArray(c.actions) ? c.actions : [];
  // Chrome marks every web control "collapsed"; it means something only where it can expand.
  const expands = actions.includes('Expand') || actions.includes('Collapse');
  const states = (Array.isArray(c.states) ? c.states : []).filter(s => typeof s === 'string' && (s !== 'collapsed' || expands));
  const parts: string[] = [];
  if (typeof c.ref === 'string') parts.push(c.ref);
  parts.push(typeof c.role === 'string' ? c.role : 'unknown');
  if (name) parts.push(JSON.stringify(name));
  if (description && description !== name) parts.push('desc ' + JSON.stringify(description));
  // A field's text always shows, even when it repeats the name: no value means empty.
  const editable = typeof c.role === 'string' && /field|textarea|combobox/i.test(c.role);
  if (value && (value !== name || editable)) parts.push('= ' + JSON.stringify(value));
  parts.push(...(states as string[]));
  for (const [k, v] of Object.entries(c)) if (!SKIP.has(k) && v !== undefined && v !== null) parts.push(`${k}=${JSON.stringify(v)}`);
  return parts.join(' ');
}

/** Replaces every `controls` list of objects (snapshot, verify, batch, flow) with one line per control. */
export function compactResult(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(compactResult);
  if (!isObj(value)) return value;
  const out: Obj = {};
  for (const [k, v] of Object.entries(value)) {
    // Only snapshot controls (a role, no test-browser element handle).
    const snapshot = Array.isArray(v) && v.every(c => isObj(c) && typeof c.role === 'string' && !('element' in c));
    // A search or role read (totalControls set) shows whole texts: the match may sit late in them.
    const max = snapshot && v.length > CLIP.controls && !('totalControls' in value) ? CLIP.chars : Infinity;
    out[k] = k === 'controls' && snapshot ? (v as Obj[]).map(c => controlLine(c, max)) : compactResult(v);
  }
  return out;
}

export const rawJson = () => process.env.ZOOP_JSON === '1';
