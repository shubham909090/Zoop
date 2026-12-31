// The window that shows the screen of another computer. It asks for the next piece, puts it where
// it belongs and asks again. Two requests are always on the way, so the picture keeps moving on a
// slow line too. Nothing is asked for while nobody can see this window.
import { listenControl, validPCM } from '../shared/listen';
import { type Ask, type Frame, reason } from '../shared/live';
import { jpegSize } from '../shared/watch';
import { type Answer, Hand, chord, held } from './hand';

const $ = <T extends Element = HTMLElement>(id: string) => document.getElementById(id) as unknown as T;
const call = <T>(channel: string, ...args: unknown[]): Promise<T> =>
  (window as any).__TAURI__.core.invoke('bridge', { channel: `live:${channel}`, args });
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const canvas = $<HTMLCanvasElement>('picture');
const ink = canvas.getContext('2d', { alpha: false })!;
const listen = listenControl($<HTMLButtonElement>('listen'));
const MOST = 1_500_000;

let name = 'the other computer';
/** Every start gets a new number, also after this window was closed. Answers to an older one are dropped. */
let run = Date.now();
let last = 0;
let early = new Map<number, Frame>();
let painted: Promise<void> = Promise.resolve();
let heard = 0;
let shaped = false;
let screen: number | 'all' = 0;
let pointer: [number, number] | null = null;
/** Bytes a second, and the shortest way there and back in ms. */
let rate = 1_000_000;
let way = Infinity;
let fit: [number, number] = [0, 0];

// ---------------------------------------------------------------- where things are

function room(): [number, number] {
  const box = $('stage').getBoundingClientRect();
  return [Math.floor(box.width * devicePixelRatio), Math.floor(box.height * devicePixelRatio)];
}
/** One pixel of the picture on one of this screen, or larger when there is room. */
function place(): void {
  const [w, h] = room();
  if (!canvas.width || !w) return;
  let k = Math.min(w / canvas.width, h / canvas.height, 2);
  if (k > 1 && k < 1.02) k = 1;
  const at = (n: number) => `${n / devicePixelRatio}px`;
  const [left, top] = [Math.round((w - canvas.width * k) / 2), Math.round((h - canvas.height * k) / 2)];
  Object.assign(canvas.style, { left: at(left), top: at(top), width: at(canvas.width * k), height: at(canvas.height * k) });
  const arrow = $<SVGElement>('pointer');
  // Their own arrow is where the pointer goes. The other one is only of use when somebody there moves it.
  const own = hand.on && pointer && (performance.now() - moved < 900 || Math.hypot(pointer[0] - spot[0] * canvas.width, pointer[1] - spot[1] * canvas.height) < 16);
  arrow.toggleAttribute('hidden', !pointer || !!own);
  if (pointer) arrow.style.transform = `translate(${at(left + pointer[0] * k)}, ${at(top + pointer[1] * k)})`;
}

// ---------------------------------------------------------------- the picture

async function open(jpeg: unknown): Promise<ImageBitmap> {
  if (typeof jpeg !== 'string') throw Error('No picture');
  const raw = Uint8Array.from(atob(jpeg), (c) => c.charCodeAt(0));
  const size = jpegSize(raw);
  if (!size || size[0] > 8192 || size[1] > 8192) throw Error('No picture');
  return createImageBitmap(new Blob([raw], { type: 'image/jpeg' }));
}
function sized(w: number, h: number): void {
  if (!(w > 0 && h > 0 && w <= 8192 && h <= 8192)) throw Error('No picture');
  if (canvas.width === w && canvas.height === h) return;
  canvas.width = w;
  canvas.height = h;
}
async function paint(f: Frame, mine: number): Promise<void> {
  const tiles = f.tiles ?? [];
  const [whole, draft, ...pieces] = await Promise.all([
    f.whole ? open(f.whole) : undefined,
    f.draft ? open(f.draft.jpeg) : undefined,
    ...tiles.map((t) => open(t.jpeg)),
  ]);
  if (mine !== run) return;
  if (whole) {
    sized(whole.width, whole.height);
    ink.drawImage(whole, 0, 0);
  } else if (f.w && f.h) sized(f.w, f.h);
  if (draft && f.draft) {
    ink.save();
    ink.beginPath();
    for (const [x, y, w, h] of f.draft.parts) ink.rect(x, y, w, h);
    ink.clip();
    ink.imageSmoothingQuality = 'high';
    ink.drawImage(draft, ...f.draft.at);
    ink.restore();
  }
  pieces.forEach((p, i) => p && ink.drawImage(p, tiles[i].x, tiles[i].y));
  for (const p of [whole, draft, ...pieces]) p?.close();
  if ('pointer' in f) pointer = f.pointer ?? null;
  if (canvas.width) {
    fresh = true;
    clearTimeout(leaving);
    delete document.body.dataset.old;
    canvas.setAttribute('aria-label', `The screen of ${name}, live`);
  }
  const full = f.full ?? (whole && !shaped ? [canvas.width, canvas.height] : undefined);
  if (full && !shaped) {
    shaped = true;
    void call('shape', ...full).catch(() => undefined);
  }
  if (f.screens) choices(f.screens);
  place();
}
function put(f: Frame, mine: number): void {
  // The old picture is gone already, and this is only what changed in it.
  if (!f.first && !canvas.width) return void start();
  if (f.first) {
    last = f.n;
    early.clear();
  } else {
    early.set(f.n, f);
  }
  const next = f.first ? [f] : [];
  for (let one = early.get(last + 1); one; one = early.get(last + 1)) {
    early.delete(++last);
    next.push(one);
  }
  // One is missing for good: from the start.
  if (early.size > 5) return void start();
  for (const one of next) painted = painted.then(() => paint(one, mine));
}

// ---------------------------------------------------------------- asking

async function pull(mine: number, first: boolean, again = false): Promise<boolean> {
  const sent = performance.now();
  const ask: Ask = { fit, budget: Math.round(Math.min(MOST, Math.max(48_000, rate / 4))), screen, run: mine };
  if (first) ask.first = true;
  if (again) ask.again = true;
  if (listen.active) ask.listen = true;
  try {
    const f = await call<Frame>('pull', ask);
    if (mine !== run) return false;
    heard = performance.now();
    const bytes = [f.whole, f.draft?.jpeg, ...(f.tiles ?? []).map((t) => t.jpeg)].reduce((n, s) => n + (s?.length ?? 0), 0);
    const road = heard - sent - f.ms;
    if (bytes < 4000) way = Math.min(way, road);
    else if (f.ms) rate += (Math.min(2e7, (bytes * 1000) / Math.max(8, road - (way === Infinity ? 0 : way))) - rate) * 0.4;
    listen.receive(f.sound === true, validPCM(f.pcm) ? f.pcm : undefined);
    put(f, mine);
    // A computer that is slow at drawing asks for less.
    await painted;
    return mine === run;
  } catch (error) {
    if (mine === run) trouble(error);
    return false;
  }
}
async function start(again = false): Promise<void> {
  const mine = ++run;
  fresh = false;
  fit = room();
  early.clear();
  painted = Promise.resolve();
  heard = performance.now();
  if (document.hidden) return;
  if (!(await pull(mine, true, again))) return;
  const go = async () => {
    let on = true;
    while (on) on = await pull(mine, false);
  };
  void go();
  void go();
}
/** What the person can do about it, in plain words. With a time it is tried again by itself. */
function trouble(error: unknown): void {
  const mine = ++run;
  const why = reason(error);
  const said = String(error instanceof Error ? error.message : error).replace(/^Error:\s*/, '').replace(/\s*\([A-Z_]+\)\s*$/, '');
  const [text, wait]: [string, number?] = {
    ASKING: [`${name} is being asked to share the screen…`, 1200] as [string, number],
    DECLINED: [`${name} did not share the screen.`] as [string],
    PAUSED: [`${name} has control now. The picture comes back when you get it again.`, 2000] as [string, number],
    COMPUTER_BUSY: [`${name} is in a help session, or its user has taken control.`, 4000] as [string, number],
    SCREEN_OFF: ['Ask them to turn on Share screens in Zoop.', 2500] as [string, number],
    WAIT: ['One moment…', 1500] as [string, number],
    COMPUTER_LOCKED: [`${name} is locked. The picture comes when somebody unlocks it.`, 4000] as [string, number],
    COMPUTER_OFFLINE: [`${name} cannot be reached. Trying again…`, 4000] as [string, number],
    CONNECTION_LOST: [`Connecting to ${name} again…`, 1500] as [string, number],
    SCREEN_UNAVAILABLE: ['The screen there cannot be read right now. Trying again…', 3000] as [string, number],
    NO_SESSION: ['The help session has ended.'] as [string],
  }[why] ?? [said || 'Something went wrong.'];
  tell(text);
  // What may not be seen any more goes at once.
  if (!['WAIT', 'CONNECTION_LOST', 'COMPUTER_OFFLINE', 'SCREEN_UNAVAILABLE'].includes(why)) wipe();
  $('again').hidden = wait !== undefined || why === 'NO_SESSION';
  $('again').textContent = why === 'DECLINED' ? 'Ask again' : 'Try again';
  if (wait !== undefined)
    void sleep(wait).then(() => {
      if (mine === run) void start();
    });
}
/** Puts words over the picture. When it does not come back soon, the old one goes. */
function tell(text: string): void {
  if ($('text').textContent !== text) $('text').textContent = text;
  if (!('old' in document.body.dataset)) leaving = setTimeout(wipe, 6000);
  document.body.dataset.old = '';
}
let leaving: ReturnType<typeof setTimeout> | undefined;
function wipe(): void {
  fresh = false;
  clearTimeout(leaving);
  canvas.width = canvas.height = 0;
  canvas.setAttribute('aria-label', 'No picture yet');
}

// ---------------------------------------------------------------- the few buttons

function choices(many: number): void {
  const box = $('screens');
  if (box.childElementCount !== (many > 1 ? many + 1 : 0)) {
    const one = (value: number | 'all', text: string) => {
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = text;
      b.dataset.screen = String(value);
      b.onclick = () => {
        screen = value;
        shaped = true;
        choices(many);
        void start();
      };
      return b;
    };
    box.replaceChildren(...(many > 1 ? [...Array(many).keys()].map((i) => one(i, String(i + 1))).concat(one('all', 'All')) : []));
    box.hidden = many < 2;
  }
  for (const b of box.querySelectorAll('button')) b.setAttribute('aria-pressed', String(b.dataset.screen === String(screen)));
  tools();
}
function tools(): void {
  $('tools').hidden = !hand.on && !('said' in document.body.dataset) && !canvas.width;
}
new MutationObserver(tools).observe($('listen'), { attributes: true });

// ---------------------------------------------------------------- their mouse and keyboard

const keys = $<HTMLTextAreaElement>('keys');
let here = 'darwin';
let there = 'win32';
/** The picture is the one of now: a click on it means what is seen. */
let fresh = false;
/** Where the mouse is in the picture, and when it moved last. */
let spot: [number, number] = [0, 0];
let moved = 0;
/** The button that is down there. */
let down: number | undefined;
let quiet: ReturnType<typeof setTimeout> | undefined;

const hand: Hand = new Hand(
  (message) => call<Answer>('hand', message),
  (error) => {
    const why = reason(error);
    if (why === 'WAIT' || why === 'CONNECTION_LOST') return void take(true);
    if (!why || why === 'ELEVATED_WINDOW') return say(words(error));
    leave(words(error));
  },
  () => say('Copied. You can paste it here too.', 2500),
);
function words(error: unknown): string {
  const text = String(error instanceof Error ? error.message : error).replace(/^Error:\s*/, '').replace(/\s*\([A-Z_]+\)\s*$/, '');
  return (
    text ||
    ({
      NOT_ALLOWED: 'By hand you can do everything there. They have to allow both in Zoop: Use your apps, and Run commands.',
      UPDATE_NEEDED: `Zoop on ${name} is too old for this. Update it there.`,
      PERMISSION_NEEDED: `Zoop on ${name} has no Accessibility permission yet. Its user can turn it on in Zoop's settings.`,
      ELEVATED_WINDOW: 'A window in front there runs as administrator. Windows lets only the person at that computer click in it.',
      PAUSED: `${name} has control now.`,
    }[reason(error)] ?? 'That did not work. Try again.')
  );
}
function say(text: string, ms = 7000): void {
  clearTimeout(quiet);
  $('said').textContent = text;
  document.body.dataset.said = '';
  quiet = setTimeout(() => {
    delete document.body.dataset.said;
    $('said').textContent = hand.on ? `Your mouse and keyboard work on ${name}` : '';
    tools();
  }, ms);
  tools();
}
/** Takes the mouse and keyboard there, or takes them again after the line was gone. */
async function take(again = false): Promise<void> {
  down = undefined;
  try {
    if (!again) {
      $('hand').textContent = 'One moment…';
      await call('control');
    }
    there = await hand.start();
  } catch (error) {
    const why = reason(error);
    if (again && (why === 'WAIT' || why === 'CONNECTION_LOST' || why === 'COMPUTER_OFFLINE')) {
      say(`Connecting to ${name} again…`);
      await sleep(1500);
      if ('hand' in document.body.dataset) return take(true);
    }
    return leave(words(error));
  }
  if (again && !('hand' in document.body.dataset)) return hand.stop();
  document.body.dataset.hand = '';
  $('hand').textContent = 'Stop';
  $('hand').title = 'Ctrl+Alt+Esc';
  $('menu').textContent = there === 'darwin' ? 'Spotlight' : 'Windows key';
  $('menu').hidden = keys.hidden = false;
  say(`Your mouse and keyboard work on ${name}`, 0);
  fit = room();
  place();
  keys.focus();
}
function leave(why = ''): void {
  hand.stop();
  down = undefined;
  delete document.body.dataset.hand;
  $('hand').textContent = 'Use mouse and keyboard';
  $('hand').removeAttribute('title');
  $('menu').hidden = keys.hidden = true;
  say(why, why ? 9000 : 0);
  fit = room();
  place();
}
$('hand').onclick = () => (hand.on ? leave() : void take());
$('menu').onclick = () => {
  hand.add(['k', there === 'darwin' ? 'cmd+space' : 'win']);
  keys.focus();
};
addEventListener('control', () => hand.on || void take());

/** Where the mouse is in the picture. A drag may leave it, and stays at its edge. */
function where(e: MouseEvent): boolean {
  const box = canvas.getBoundingClientRect();
  const [x, y] = [(e.clientX - box.left) / box.width, (e.clientY - box.top) / box.height];
  const inside = x >= 0 && y >= 0 && x < 1 && y < 1;
  if (!hand.on || !fresh || !(inside || down !== undefined)) return false;
  spot = [Math.min(Math.max(x, 0), 1), Math.min(Math.max(y, 0), 1)];
  return true;
}
/** Control and a click is the right button on a Mac. */
const right = (e: MouseEvent) => e.button === 2 || (here === 'darwin' && e.button === 0 && e.ctrlKey);
function lift(e?: MouseEvent): void {
  if (down === undefined) return;
  hand.add(['u', ...spot, down, Math.max(1, e?.detail ?? 1), e && !right(e) ? held(e, here, there) : 0]);
  down = undefined;
}
addEventListener('mousemove', (e) => {
  if (!where(e)) return;
  moved = performance.now();
  hand.add(['m', ...spot]);
});
$('stage').addEventListener('mousedown', (e) => {
  if (!hand.on) return;
  e.preventDefault();
  keys.focus();
  if (down !== undefined || e.button > 2 || !where(e)) return;
  down = right(e) ? 1 : e.button === 1 ? 2 : 0;
  hand.add(['d', ...spot, down, Math.max(1, e.detail), right(e) ? 0 : held(e, here, there)]);
});
addEventListener('mouseup', (e) => {
  // Also when the picture is gone for a moment: then it comes up where the mouse was last.
  where(e);
  lift(e);
});
// Nothing stays held there when this window is not in front any more.
addEventListener('blur', () => lift());
addEventListener('contextmenu', (e) => hand.on && e.preventDefault());
$('stage').addEventListener(
  'wheel',
  (e) => {
    if (!where(e)) return;
    e.preventDefault();
    // Windows tells the notches of the wheel here, whatever the size of this screen.
    const notch = e as unknown as { wheelDeltaX?: number; wheelDeltaY?: number };
    const size = e.deltaMode === 1 ? 33 : e.deltaMode === 2 ? 800 : 1;
    const way = (told: number | undefined, moved: number) => (here === 'win32' && told ? -told / 1.2 : moved * size);
    hand.add(['w', ...spot, way(notch.wheelDeltaX, e.deltaX), way(notch.wheelDeltaY, e.deltaY), held(e, here, there)]);
  },
  { passive: false },
);
keys.addEventListener('keydown', (e) => {
  if (!hand.on) return;
  if (e.key === 'Escape' && e.ctrlKey && e.altKey) return leave();
  const c = chord(e, here, there);
  // The text to paste is on this computer. It comes with the next event.
  if (!c || c === 'cmd+v' || c === 'ctrl+v') return;
  e.preventDefault();
  hand.add(['k', c]);
});
keys.addEventListener('paste', (e) => {
  e.preventDefault();
  const text = e.clipboardData?.getData('text/plain') ?? '';
  if (text.length > 500_000) return say('That is too much text to paste. Send it as a file.');
  hand.add(text ? ['p', text] : ['k', there === 'darwin' ? 'cmd+v' : 'ctrl+v']);
});
function typed(): void {
  const text = keys.value;
  keys.value = '';
  if (text) hand.add(['t', text]);
}
keys.addEventListener('input', (e) => (e as InputEvent).isComposing || typed());
keys.addEventListener('compositionend', typed);
// A button of the bar was used: the keyboard goes back to work there.
$('tools').addEventListener('mouseup', () => hand.on && setTimeout(() => keys.focus()));
addEventListener('focus', () => hand.on && keys.focus());

$('again').onclick = () => {
  $('again').hidden = true;
  tell('Connecting…');
  void start(true);
};
// Sharp again as soon as the edge of the window stands still.
let resizing: ReturnType<typeof setTimeout> | undefined;
addEventListener('resize', () => {
  place();
  clearTimeout(resizing);
  resizing = setTimeout(() => (fit = room()), 180);
});
document.addEventListener('visibilitychange', () => {
  if (document.hidden) {
    run++;
    listen.reset();
  } else void start();
});
// A picture that stands still because nothing comes any more says so.
setInterval(() => {
  if (!document.hidden && !('old' in document.body.dataset) && performance.now() - heard > 4000) tell(`Waiting for ${name}…`);
}, 1000);

document.body.dataset.old = '';
void call<{ name: string; platform?: string; control?: boolean }>('about')
  .then((v) => {
    name = v.name || name;
    here = v.platform ?? here;
    tell(`Connecting to ${name}…`);
    return v.control;
  })
  .catch(() => undefined)
  .then((control) => {
    void start();
    if (control) void take();
  });
