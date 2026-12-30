// The window that shows the screen of another computer. It asks for the next piece, puts it where
// it belongs and asks again. Two requests are always on the way, so the picture keeps moving on a
// slow line too. Nothing is asked for while nobody can see this window.
import { listenControl, validPCM } from '../shared/listen';
import { type Ask, type Frame, reason } from '../shared/live';
import { jpegSize } from '../shared/watch';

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
  arrow.toggleAttribute('hidden', !pointer);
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
  $('tools').hidden = $('screens').hidden && $('listen').hidden;
}
new MutationObserver(tools).observe($('listen'), { attributes: true });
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
void call<{ name: string }>('about')
  .then((v) => {
    name = v.name || name;
    tell(`Connecting to ${name}…`);
  })
  .catch(() => undefined)
  .then(() => start());
