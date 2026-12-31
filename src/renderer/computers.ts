// The computers linked with this one: the list on the home screen, linking with a code, the one
// question it takes, and a page for each computer. Everything is decided and kept by the app.
import type { HarborApi } from '../preload/preload';
import { type Computer, type Lets, allowedWords, direction, linkCode, presence, sorted } from '../shared/computers';

const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

interface State {
  computers: Computer[];
  startup?: boolean;
  awake?: boolean;
  /** A computer that has the code waits for an answer. */
  asks?: Asks | null;
}
interface Asks {
  name: string;
  platform: string;
  offers: boolean;
  lets: Lets | null;
}
interface Page {
  view(): string;
  show(name: string): void;
  notice(title: string, text: string): void;
  whenText(at: number): string | undefined;
  /** Opens the home screen with the keyboard focus on this element. */
  home(focus?: string): void;
}

const LAPTOP = '<svg viewBox="0 0 24 24"><rect x="4" y="5" width="16" height="11" rx="2"/><path d="M2 19.5h20"/></svg>';
const TOWER = '<svg viewBox="0 0 24 24"><rect x="2.5" y="4" width="19" height="13" rx="2"/><path d="M9 20.5h6M12 17v3.5"/></svg>';
const SWITCHES = ['see', 'apps', 'files', 'commands', 'ask'] as const;
const LOOK_AGAIN = 20_000;
/** The app says what to do in plain words, with a code for agents behind it. */
const plain = (error: unknown) => String(error).replace(/^Error:\s*/, '').replace(/\s*\([A-Z_]+\)$/, '');

export function computersView(api: HarborApi, page: Page) {
  let all: Computer[] = [];
  let open: string | undefined;
  /** Where the person was when another computer asked. */
  let before = 'home';
  let looking = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let codeTimer: ReturnType<typeof setInterval> | undefined;
  let typed = 0;

  // ---- switches, the same five on the question and on the page of a computer
  const box = (prefix: string, key: string) => $<HTMLInputElement>(`${prefix}-${key}`);
  const read = (prefix: string): Lets =>
    Object.fromEntries(SWITCHES.map((key) => [key, box(prefix, key).checked])) as unknown as Lets;
  function write(prefix: string, lets: Lets | null): void {
    for (const key of SWITCHES) box(prefix, key).checked = lets?.[key] === true;
  }
  /** Who uses an app sees it. */
  function tie(prefix: string, changed: () => void): void {
    for (const key of SWITCHES)
      box(prefix, key).addEventListener('change', () => {
        if (key === 'apps' && box(prefix, 'apps').checked) box(prefix, 'see').checked = true;
        if (key === 'see' && !box(prefix, 'see').checked) box(prefix, 'apps').checked = false;
        changed();
      });
  }

  // ---- the list
  function meta(c: Computer): string {
    const at = presence(c);
    const seen = at.tone === 'offline' ? page.whenText(c.seen) : undefined;
    return `${seen ? `Offline, last seen ${seen}` : at.text} · ${direction(c)}`;
  }
  function render(): void {
    const list = $('computers-list');
    $('computers').hidden = all.length === 0;
    list.replaceChildren(
      ...sorted(all).map((c) => {
        const item = document.createElement('li');
        const row = document.createElement('button');
        row.className = 'computer-row';
        row.dataset.id = c.id;
        const mark = document.createElement('span');
        mark.className = 'saved-mark';
        mark.setAttribute('aria-hidden', 'true');
        mark.innerHTML = c.platform === 'darwin' ? LAPTOP : TOWER;
        const text = document.createElement('span');
        text.className = 'saved-text';
        const name = document.createElement('strong');
        name.textContent = c.name;
        const line = document.createElement('small');
        const dot = document.createElement('i');
        dot.className = 'dot';
        dot.dataset.tone = presence(c).tone;
        line.append(dot, meta(c));
        text.append(name, line);
        row.append(mark, text);
        row.onclick = () => openPage(c.id);
        item.append(row);
        return item;
      }),
    );
    // Side by side, those that let this computer see them.
    if (!$<HTMLButtonElement>('computers-watch').disabled)
      $('computers-watch').hidden = all.filter((c) => c.online === true && c.uses?.see === true).length < 2;
    if (page.view() === 'computer') renderPage();
  }
  /** `look` asks each computer whether it is there. That takes a moment, so the list comes first. */
  async function refresh(look: boolean): Promise<void> {
    const state = (await api.links.list(look)) as State;
    const known = new Map(all.map((c) => [c.id, c]));
    all = state.computers.map((c) => {
      const old = known.get(c.id);
      if (c.online !== undefined) return c;
      // It said something a moment ago, or it is as it was the last time.
      const online = Date.now() - c.seen < 60_000 ? true : old?.online;
      return { ...c, online, locked: old?.locked };
    });
    $<HTMLInputElement>('startup').checked = state.startup === true;
    $<HTMLInputElement>('awake').checked = state.awake === true;
    render();
    if (state.asks && page.view() !== 'link-allow') asked(state.asks);
  }
  function watched(): boolean {
    return (page.view() === 'home' || page.view() === 'computer') && document.visibilityState === 'visible';
  }
  async function look(): Promise<void> {
    clearTimeout(timer);
    if (looking || !watched()) return;
    looking = true;
    try {
      await refresh(false);
      if (all.length) await refresh(true);
    } catch (error) {
      console.error(error);
    } finally {
      looking = false;
    }
    if (watched() && all.length) timer = setTimeout(() => void look(), LOOK_AGAIN);
  }

  // ---- showing a code
  async function showCode(): Promise<void> {
    const button = $<HTMLButtonElement>('code-start');
    button.disabled = true;
    button.textContent = 'One moment…';
    try {
      const { code, until } = (await api.links.code()) as { code: string; until: number };
      $('link-code').textContent = code;
      const left = () => {
        const minutes = Math.max(1, Math.ceil((until - Date.now()) / 60_000));
        $('link-left').textContent = `Works once, for ${minutes} more ${minutes === 1 ? 'minute' : 'minutes'}`;
      };
      left();
      clearInterval(codeTimer);
      codeTimer = setInterval(left, 5000);
      page.show('link-code');
    } catch (error) {
      console.error(error);
      page.notice('Could not make a code', 'Zoop needs the internet for this. Check your connection and try again.');
    } finally {
      button.disabled = false;
      button.textContent = 'Show code';
    }
  }
  function leaveCode(): void {
    clearInterval(codeTimer);
    void api.links.hide();
    page.home('code-start');
  }

  // ---- the one question
  function asked(a: Asks): void {
    if (page.view() !== 'link-allow') before = page.view();
    $('link-name').textContent = a.name;
    write('l', a.lets ?? { see: true, apps: true, files: true, commands: false, ask: false });
    $('link-offers').hidden = !a.offers;
    answers(false);
    page.show('link-allow');
  }
  function answers(off: boolean): void {
    $<HTMLButtonElement>('link-yes').disabled = off || SWITCHES.slice(0, 4).every((key) => !box('l', key).checked);
    $<HTMLButtonElement>('link-no').disabled = off;
  }
  async function reply(yes: boolean): Promise<void> {
    answers(true);
    try {
      await api.links.reply(yes ? { ...read('l'), start: true } : null);
    } catch {
      page.notice('Nobody is asking any more', 'The other computer gave up. Show a new code to try again.');
    }
  }

  // ---- typing in a code
  /** True when the text was a code, so nobody else has to look at it. */
  function typeCode(text: string): boolean {
    const code = linkCode(text);
    if (!code) return false;
    const mine = ++typed;
    page.show('link-wait');
    api.links.add(code).then(
      (done) => {
        $<HTMLInputElement>('helper-invite').value = '';
        $('helper-invite').dispatchEvent(new Event('input'));
        void refresh(false).then(() => {
          const row = all.find((c) => c.id === (done as { id: string }).id);
          if (mine !== typed || page.view() !== 'link-wait') return;
          if (row) openPage(row.id, true);
          else page.home();
          void look();
        });
      },
      (error) => {
        if (mine !== typed || page.view() !== 'link-wait') return;
        page.notice('Not linked', plain(error));
      },
    );
    return true;
  }

  // ---- the page of a computer
  function openPage(id: string, fresh = false): void {
    open = id;
    $('computer-fresh').hidden = !fresh;
    delete $('computer-forget').dataset.confirm;
    $('computer-forget').textContent = 'Remove';
    renderPage();
    page.show('computer');
  }
  function renderPage(): void {
    const c = all.find((c) => c.id === open);
    if (!c) return page.home();
    const name = $<HTMLInputElement>('computer-name');
    if (document.activeElement !== name) name.value = c.name;
    const at = presence(c);
    $('computer-dot').dataset.tone = at.tone;
    $('computer-state').textContent = at.tone === 'offline' ? meta(c).split(' · ')[0] : at.text;
    $('computer-uses').hidden = !c.uses;
    $('computer-watch').hidden = c.uses?.see !== true;
    $('computer-control').hidden = !(c.uses?.see && c.uses.apps);
    $('computer-can').replaceChildren(
      ...allowedWords(c.uses).map((word) => Object.assign(document.createElement('span'), { className: 'pill on', textContent: word })),
    );
    write('c', c.lets);
    $('computer-lets-note').textContent = c.lets
      ? c.lets.ask
        ? 'You are asked each time it starts to work here.'
        : 'It never has to ask again. Changes count at once.'
      : 'Nothing. Turn something on to let it use this computer.';
  }
  async function saveLets(): Promise<void> {
    const c = all.find((c) => c.id === open);
    if (!c) return;
    const lets = read('c');
    // "Ask first" alone allows nothing.
    if (box('c', 'ask').checked && !lets.see && !lets.files && !lets.commands) return renderPage();
    try {
      await api.links.change(c.id, { lets });
    } catch (error) {
      console.error(error);
    }
    await refresh(false);
  }
  async function rename(): Promise<void> {
    const c = all.find((c) => c.id === open);
    const name = $<HTMLInputElement>('computer-name').value.trim();
    if (c && name && name !== c.name) await api.links.change(c.id, { name });
    await refresh(false);
  }
  function prompt(c: Computer): string {
    return `You can use my computer "${c.name}" with Zoop, from this one. No invite and no waiting: it is linked. Start with: zoop on "${c.name}" windows --group. What works here as zoop local COMMAND works there as zoop on "${c.name}" COMMAND; files send and files fetch copy files. All of it: zoop on "${c.name}" help. Last step: zoop on "${c.name}" tidy.`;
  }

  // ---- wiring
  tie('l', () => answers(false));
  tie('c', () => void saveLets());
  $('code-start').onclick = () => void showCode();
  $('code-stop').onclick = () => leaveCode();
  $('code-copy').onclick = () => {
    void api.copy($('link-code').textContent ?? '');
    $('code-copy').textContent = 'Copied';
    setTimeout(() => ($('code-copy').textContent = 'Copy code'), 2000);
  };
  $('link-yes').onclick = (event) => event.isTrusted && void reply(true);
  $('link-no').onclick = () => void reply(false);
  $('link-stop').onclick = () => {
    typed++;
    void api.links.hide();
    page.home('helper-invite');
  };
  $('computer-name').onchange = () => void rename();
  $('computer-name').onkeydown = (event) => {
    if (event.key === 'Enter') $('computer-name').blur();
  };
  let copied: ReturnType<typeof setTimeout> | undefined;
  $('computer-copy').onclick = () => {
    const c = all.find((c) => c.id === open);
    if (!c) return;
    void api.copy(prompt(c));
    $('computer-copy').textContent = 'Copied. Paste it to your agent';
    clearTimeout(copied);
    copied = setTimeout(() => ($('computer-copy').textContent = 'Copy for agent'), 2500);
  };
  async function watch(id: string, button: HTMLButtonElement, control = false): Promise<void> {
    const text = button.textContent;
    button.disabled = true;
    button.textContent = 'Connecting…';
    try {
      await api.links.watch(id, control);
    } catch (error) {
      page.notice('No picture', plain(error));
    } finally {
      button.disabled = false;
      button.textContent = text;
    }
  }
  $('computer-watch').onclick = () => void (open && watch(open, $<HTMLButtonElement>('computer-watch')));
  $('computer-control').onclick = () => void (open && watch(open, $<HTMLButtonElement>('computer-control'), true));
  $('computers-watch').onclick = () => void watch('all', $<HTMLButtonElement>('computers-watch'));
  let sure: ReturnType<typeof setTimeout> | undefined;
  $('computer-forget').onclick = async () => {
    const button = $('computer-forget');
    if (button.dataset.confirm === undefined) {
      button.dataset.confirm = '';
      button.textContent = 'Remove for good?';
      sure = setTimeout(() => {
        delete button.dataset.confirm;
        button.textContent = 'Remove';
      }, 3000);
      return;
    }
    clearTimeout(sure);
    if (open) await api.links.forget(open).catch((error: unknown) => console.error(error));
    await refresh(false);
    page.home();
  };
  $('startup').onchange = async () => {
    const box = $<HTMLInputElement>('startup');
    box.checked = await api.links.startup(box.checked).catch(() => !box.checked);
  };
  $('awake').onchange = async () => {
    const box = $<HTMLInputElement>('awake');
    box.checked = await api.links.awake(box.checked).catch(() => !box.checked);
  };
  api.links.onChanged(() => void refresh(false).catch(() => undefined));
  api.links.onAsks((a) => asked(a as Asks));
  api.links.onDone((done) => {
    clearInterval(codeTimer);
    const here = page.view() === 'link-allow' || page.view() === 'link-code';
    if (done.linked) {
      void refresh(false).then(() => {
        const row = all.find((c) => c.id === done.id);
        if (!here) return;
        if (before.endsWith('-active')) page.show(before);
        else if (row) openPage(row.id, true);
        else page.home();
      });
      return;
    }
    if (!here) return;
    if (before.endsWith('-active')) page.show(before);
    else if (done.failed === 'declined') page.home('code-start');
    else if (done.failed === 'expired') page.notice('The code is too old', 'It works for ten minutes. Show a new one when you are ready.');
    else page.notice('Not linked', 'The other computer gave up. Show a new code to try again.');
  });
  document.addEventListener('visibilitychange', () => void look());
  return { look, typeCode, back: () => page.home() };
}
