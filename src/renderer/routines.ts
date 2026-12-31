// What the user showed once, on the home screen: a list, and a page for each with its steps and the
// rules that start it. Agents write them. Here the user sees them, runs them, turns them off or
// deletes them.
import type { HarborApi } from '../preload/preload';

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

export interface Routine {
  name: string;
  steps: string[];
  /** The other computer it is done on. */
  on?: string | null;
  /** The computer whose agent wrote it. */
  from?: string | null;
}
export interface Rule {
  id: string;
  when: string;
  do: string;
  on: boolean;
  from?: string | null;
  last?: { at: number; wrong: string | null } | null;
}
interface Page {
  view(): string;
  show(name: string): void;
  whenText(at: number): string | undefined;
  home(): void;
}

const LOOP = '<svg viewBox="0 0 24 24"><path d="M4.5 12a7.5 7.5 0 0 1 12.8-5.3L20 9.4M19.5 12a7.5 7.5 0 0 1-12.8 5.3L4 14.6M20 4.6v4.8h-4.8M4 19.4v-4.8h4.8"/></svg>';

/** The one line under its name: what starts it, or how long it is. Pure. */
export function summary(r: Routine, rules: Rule[]): string {
  const own = rules.filter((rule) => rule.do === r.name);
  const on = own.filter((rule) => rule.on);
  const steps = `${r.steps.length} ${r.steps.length === 1 ? 'step' : 'steps'}`;
  if (on.length > 1) return `Starts by itself in ${on.length} cases`;
  if (on[0]) return `When you ${on[0].when}`;
  return own.length ? `${steps} · does not start by itself now` : steps;
}

export function routinesView(api: HarborApi, page: Page) {
  let routines: Routine[] = [];
  let rules: Rule[] = [];
  let open: string | undefined;
  let running = false;
  let said = '';

  function render(): void {
    $('routines').hidden = routines.length === 0;
    $('routines-list').replaceChildren(
      ...routines.map((r) => {
        const item = document.createElement('li');
        const row = document.createElement('button');
        row.className = 'computer-row';
        const mark = document.createElement('span');
        mark.className = 'saved-mark';
        mark.setAttribute('aria-hidden', 'true');
        mark.innerHTML = LOOP;
        const text = document.createElement('span');
        text.className = 'saved-text';
        const name = Object.assign(document.createElement('strong'), { textContent: r.name });
        const line = Object.assign(document.createElement('small'), { textContent: summary(r, rules) });
        text.append(name, line);
        row.append(mark, text);
        row.onclick = () => openPage(r.name);
        item.append(row);
        return item;
      }),
    );
    if (page.view() === 'routine') renderPage();
  }
  async function refresh(): Promise<void> {
    const all = (await api.routines.list()) as { routines: Routine[]; rules: Rule[] };
    routines = all.routines;
    rules = all.rules;
    render();
  }
  function openPage(name: string): void {
    open = name;
    said = '';
    const button = $('routine-delete');
    delete button.dataset.confirm;
    button.textContent = 'Delete';
    renderPage();
    page.show('routine');
  }
  function state(r: Routine, own: Rule[]): string {
    if (running) return 'Zoop is doing it now…';
    if (said) return said;
    const last = own.map((rule) => rule.last).filter((l) => !!l).sort((a, b) => b.at - a.at)[0];
    const when = last && page.whenText(last.at);
    const parts = [
      r.on && `Done on ${r.on}`,
      r.from && `Made from ${r.from}`,
      last && when && (last.wrong ? `Last time (${when}) it ${last.wrong}` : `Last done ${when}`),
    ].filter((s) => !!s);
    return parts.join(' · ') || summary(r, []);
  }
  function renderPage(): void {
    const r = routines.find((r) => r.name === open);
    if (!r) return page.home();
    const own = rules.filter((rule) => rule.do === r.name);
    $('routine-name').textContent = r.name;
    $('routine-state').textContent = state(r, own);
    $('routine-run').textContent = running ? 'Stop' : 'Do it now';
    $('routine-steps').replaceChildren(...r.steps.map((text) => Object.assign(document.createElement('li'), { textContent: text })));
    $('routine-rules-part').hidden = own.length === 0;
    $('routine-rules').replaceChildren(
      ...own.map((rule) => {
        const row = document.createElement('label');
        row.className = 'grant';
        const text = document.createElement('span');
        text.className = 'grant-text';
        text.append(Object.assign(document.createElement('strong'), { textContent: `When you ${rule.when}` }));
        if (rule.from) text.append(Object.assign(document.createElement('small'), { textContent: `Made from ${rule.from}` }));
        const box = Object.assign(document.createElement('input'), { type: 'checkbox', className: 'switch', checked: rule.on });
        box.onchange = () => void api.routines.rule(rule.id, box.checked ? 'on' : 'off').catch(console.error).finally(refresh);
        row.append(text, box);
        return row;
      }),
    );
  }
  async function run(): Promise<void> {
    if (running) return void api.routines.stop();
    const name = open;
    if (!name) return;
    running = true;
    said = '';
    renderPage();
    try {
      const done = (await api.routines.run(name)) as { ok: boolean; stopped_at?: number; why?: string };
      said = done.ok ? 'Done.' : `It stopped at step ${done.stopped_at}. ${(done.why ?? '').split('\n')[0]}`;
    } catch (error) {
      said = String(error).replace(/^Error:\s*/, '').replace(/\s*\([A-Z_]+\)$/, '');
    } finally {
      running = false;
      if (page.view() === 'routine') renderPage();
    }
  }
  let sure: ReturnType<typeof setTimeout> | undefined;
  $('routine-run').onclick = () => void run();
  $('routine-delete').onclick = async () => {
    const button = $('routine-delete');
    if (button.dataset.confirm === undefined) {
      button.dataset.confirm = '';
      button.textContent = 'Delete for good?';
      sure = setTimeout(() => {
        delete button.dataset.confirm;
        button.textContent = 'Delete';
      }, 3000);
      return;
    }
    clearTimeout(sure);
    if (open) await api.routines.delete(open).catch((error: unknown) => console.error(error));
    await refresh();
    page.home();
  };
  api.routines.onChanged(() => void refresh().catch(() => undefined));
  return { look: () => refresh().catch(() => undefined) };
}
