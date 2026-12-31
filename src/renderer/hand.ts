// The person's own mouse and keyboard, for the computer in the live window. What they do goes there
// in the order it was done. A mouse that only moves is told as often as the line carries it, and a
// click is never left out.

export type Act =
  | ['m', number, number]
  | ['d' | 'u', number, number, number, number, number]
  | ['w', number, number, number, number, number]
  | ['t' | 'k' | 'p', string];
export interface Answer {
  platform?: string;
  copied?: true;
}
/** What of a key or mouse event is needed here. */
export interface Press {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  isComposing?: boolean;
  keyCode?: number;
  getModifierState?: (key: string) => boolean;
}
type Held = Pick<Press, 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>;

const MAC = 'darwin';
/** Shortcuts use Command on a Mac and Ctrl on Windows. The person presses what they know. */
function meant(e: Held, here: string, there: string): { ctrl: boolean; cmd: boolean } {
  if ((here === MAC) === (there === MAC)) return { ctrl: e.ctrlKey, cmd: e.metaKey };
  return here === MAC ? { ctrl: e.ctrlKey || e.metaKey, cmd: false } : { ctrl: e.metaKey, cmd: e.ctrlKey };
}
/** What is held during a click: 1 shift, 2 ctrl, 4 alt, 8 command or the Windows key. */
export function held(e: Held, here: string, there: string): number {
  const { ctrl, cmd } = meant(e, here, there);
  return (e.shiftKey ? 1 : 0) | (ctrl ? 2 : 0) | (e.altKey ? 4 : 0) | (cmd ? 8 : 0);
}

const NAMED: Record<string, string> = {
  Enter: 'return', Tab: 'tab', Escape: 'escape', Backspace: 'backspace', Delete: 'delete', Home: 'home', End: 'end',
  PageUp: 'pageup', PageDown: 'pagedown', ArrowLeft: 'left', ArrowRight: 'right', ArrowUp: 'up', ArrowDown: 'down',
};
/** The key without what is held, also on a keyboard with other letters. */
function plain(e: Press): string | undefined {
  if (e.key === ' ' || e.code === 'Space') return 'space';
  if (/^[!-~]$/.test(e.key) && !e.altKey) return e.key === '+' ? '=' : e.key.toLowerCase();
  const [, letter, digit] = /^(?:Key([A-Z])|Digit(\d))$/.exec(e.code) ?? [];
  return letter?.toLowerCase() ?? digit;
}
/**
 * The shortcut for the other computer, or a key that writes nothing. Nothing for one that writes: the
 * text box of the window makes the letters, with every accent and every language.
 */
export function chord(e: Press, here: string, there: string): string | undefined {
  if (e.isComposing || e.keyCode === 229 || e.key === 'Dead' || e.key === 'Process') return;
  const { ctrl, cmd } = meant(e, here, there);
  let name: string | undefined = NAMED[e.key] ?? (/^F([1-9]|1[0-2])$/.test(e.key) ? e.key.toLowerCase() : undefined);
  if (!name) {
    // Ctrl and Alt together write a letter on many keyboards. So does Option on a Mac.
    const writes = e.getModifierState?.('AltGraph') || (e.altKey && here === MAC && !e.metaKey && !e.ctrlKey);
    if (writes || !(e.ctrlKey || e.metaKey || e.altKey)) return;
    name = plain(e);
    if (!name) return;
  }
  const win = there === MAC ? 'cmd+' : 'win+';
  return `${cmd ? win : ''}${ctrl ? 'ctrl+' : ''}${e.altKey ? 'alt+' : ''}${e.shiftKey ? 'shift+' : ''}${name}`;
}

/** So many messages are on the way at once. The other side puts them in order. */
const AT_ONCE = 4;
/** A held button is let go there when nothing is heard for two seconds. */
const BEAT = 500;

export class Hand {
  private acts: Act[] = [];
  private flying = 0;
  private n = 0;
  private run = 0;
  private down = false;
  private beat: ReturnType<typeof setInterval> | undefined;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor(
    private send: (message: { run: number; n: number; do: Act[]; end?: true }) => Promise<Answer>,
    /** Something was not done there. */
    private failed: (error: unknown) => void,
    private copied: () => void = () => undefined,
  ) {}
  get on(): boolean {
    return this.run > 0;
  }
  /** Takes the mouse and keyboard there. Tells which kind of computer it is. */
  async start(): Promise<string> {
    this.stop();
    const run = (this.run = Date.now() + Math.random());
    const { platform } = await this.send({ run, n: 0, do: [] }).catch((error: unknown) => {
      if (this.run === run) this.stop();
      throw error;
    });
    if (!platform) {
      this.stop();
      throw Error('(UPDATE_NEEDED)');
    }
    this.n = 1;
    this.beat = setInterval(() => this.down && !this.acts.length && this.flush(true), BEAT);
    return platform;
  }
  /** Gives the mouse and keyboard back. What is held there comes up at once. */
  stop(): void {
    if (this.n) void this.send({ run: this.run, n: this.n, do: [], end: true }).catch(() => undefined);
    clearInterval(this.beat);
    clearTimeout(this.timer);
    this.timer = undefined;
    this.acts = [];
    this.run = this.n = this.flying = 0;
    this.down = false;
  }
  add(...acts: Act[]): void {
    if (!this.n) return;
    for (const a of acts) {
      const last = this.acts.at(-1);
      if (a[0] === 'm' && last?.[0] === 'm' && !this.down) this.acts.pop();
      if (a[0] === 'w' && last?.[0] === 'w' && last[5] === a[5]) {
        a[3] += last[3];
        a[4] += last[4];
        this.acts.pop();
      }
      if (a[0] === 't' && last?.[0] === 't') {
        a[1] = last[1] + a[1];
        this.acts.pop();
      }
      if (a[0] === 'd') this.down = true;
      if (a[0] === 'u') this.down = false;
      this.acts.push(a);
    }
    // Moves wait a moment for more of them. Everything else goes at once.
    if (this.acts.some((a) => a[0] !== 'm' && a[0] !== 'w')) this.flush();
    else this.timer ??= setTimeout(() => this.flush(), 12);
  }
  private flush(empty = false): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    if (!this.n || this.flying >= AT_ONCE || !(empty || this.acts.length)) return;
    const run = this.run;
    this.flying++;
    this.send({ run, n: this.n++, do: this.acts.splice(0, 100) }).then(
      (done) => {
        if (this.run !== run) return;
        if (done.copied) this.copied();
        this.flying--;
        this.flush();
      },
      (error: unknown) => {
        if (this.run !== run) return;
        this.flying--;
        this.failed(error);
        if (this.run === run) this.flush();
      },
    );
  }
}
