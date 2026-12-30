// The live picture of a screen, in pieces: only what changed is sent, as sharp as the screen is.
// The app makes them (rust/src/live.rs). A linked computer sends them straight to the app here.
// In a help session they go over its connection: every request gets one answer, nothing is pushed.
import { validPCM } from './listen';
import { type WatchMessage, watchJPEG } from './watch';

export interface Ask {
  /** The room for the picture, in pixels of this screen. */
  fit: [number, number];
  /** About how many bytes the answer may have. */
  budget: number;
  first?: true;
  /** Every start of the window has its own. */
  run?: number;
  screen?: number | 'all';
  listen?: true;
  /** The person was asked before and said no. Ask once more. */
  again?: true;
}
export type Area = [number, number, number, number];
export interface Frame {
  /** Answers are put together in this order. */
  n: number;
  first?: boolean;
  /** How long the other computer took. The rest was the way. */
  ms: number;
  w?: number;
  h?: number;
  tiles?: Array<{ x: number; y: number; jpeg: string }>;
  draft?: { at: Area; parts: Area[]; jpeg: string };
  /** One whole picture, from a Zoop that knows no pieces. */
  whole?: string;
  full?: [number, number];
  screens?: number;
  pointer?: [number, number] | null;
  sound?: true;
  pcm?: string;
}
export type LookMessage =
  | { t: 'look'; id: number; ask: Ask }
  | { t: 'looked'; id: number; frame: Frame }
  | { t: 'looked'; id: number; error: string };

/** Why there is no picture. The word in brackets at the end of what the app says. */
export function reason(error: unknown): string {
  return /\(([A-Z_]+)\)\s*$/.exec(error instanceof Error ? error.message : String(error))?.[1] ?? '';
}
const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));
const TOLD = ['ASKING', 'DECLINED', 'WAIT', 'SCREEN_UNAVAILABLE'];

/** The side that is looked at. */
export class LookHost {
  private open = 0;
  constructor(
    private look: (ask: unknown) => Promise<Frame>,
    private congested: () => boolean = () => false,
    private audio?: (listen: boolean) => Promise<{ sound?: true; pcm?: string }>,
  ) {}
  async answer(message: Record<string, unknown>): Promise<LookMessage | undefined> {
    const { id, ask } = message;
    if (message.t !== 'look' || !Number.isSafeInteger(id) || !ask || typeof ask !== 'object') return;
    const mine = { t: 'looked' as const, id: id as number };
    if (this.open >= 4) return { ...mine, error: '(WAIT)' };
    this.open++;
    try {
      // Commands go first.
      for (let i = 0; i < 10 && this.congested(); i++) await sleep(50);
      const frame = await this.look(ask);
      const extra = await this.audio?.((ask as Ask).listen === true).catch(() => undefined);
      if (extra?.sound === true) {
        frame.sound = true;
        if ((ask as Ask).listen === true && validPCM(extra.pcm)) frame.pcm = extra.pcm;
      }
      return { ...mine, frame };
    } catch (error) {
      // What went wrong here is nobody else's business.
      const why = reason(error);
      return { ...mine, error: `(${TOLD.includes(why) ? why : 'WAIT'})` };
    } finally {
      this.open--;
    }
  }
}

/** The side that looks. An older Zoop on the other side sends whole pictures, one at a time. */
export class LookFar {
  private send?: (m: LookMessage | WatchMessage) => void;
  private pieces = false;
  private sound = false;
  private id = 0;
  private waiting = new Map<number, { done: (m: Record<string, unknown>) => void; fail: (e: Error) => void }>();
  private turn: Promise<unknown> = Promise.resolve();
  private shown = 0;
  private last = 0;

  connect(send: (m: LookMessage | WatchMessage) => void, pieces: boolean, sound: boolean): void {
    this.disconnect();
    this.send = send;
    this.pieces = pieces;
    this.sound = sound;
  }
  disconnect(): void {
    this.send = undefined;
    for (const { fail } of this.waiting.values()) fail(Error('(CONNECTION_LOST)'));
    this.waiting.clear();
  }
  receive(m: Record<string, unknown>): void {
    const one = this.waiting.get(m.id as number);
    this.waiting.delete(m.id as number);
    one?.done(m);
  }
  private ask(make: (id: number) => LookMessage | WatchMessage): Promise<Record<string, unknown>> {
    const id = ++this.id;
    return new Promise((resolve, reject) => {
      if (!this.send) return reject(Error('(NO_SESSION)'));
      const timer = setTimeout(() => {
        this.waiting.delete(id);
        reject(Error('(CONNECTION_LOST)'));
      }, 15_000);
      const end = <T>(then: (v: T) => void) => (v: T) => {
        clearTimeout(timer);
        then(v);
      };
      this.waiting.set(id, { done: end(resolve), fail: end(reject) });
      this.send(make(id));
    });
  }
  async look(ask: Ask): Promise<Frame> {
    if (!this.pieces) {
      const mine = this.turn.then(() => this.whole(ask));
      this.turn = mine.catch(() => undefined);
      return mine;
    }
    const m = await this.ask((id) => ({ t: 'look', id, ask }));
    if (m.frame && typeof m.frame === 'object') return m.frame as Frame;
    throw Error(typeof m.error === 'string' ? m.error : '(WAIT)');
  }
  private async whole(ask: Ask): Promise<Frame> {
    for (let turn = 0; turn < 8; turn++) {
      await sleep(Math.max(0, this.last + 125 - performance.now()));
      this.last = performance.now();
      const width = turn ? 640 : ask.fit[0] > 960 ? 1280 : 960;
      const listen = this.sound && ask.listen === true;
      const m = await this.ask((id) => ({ t: 'watch', id, width, ...(listen ? { listen: true as const } : {}) }));
      if (m.error === 'off') throw Error('(SCREEN_OFF)');
      if (watchJPEG(m.jpeg)) {
        const sound = this.sound && m.sound === true;
        const heard = sound && validPCM(m.pcm) ? { pcm: m.pcm } : {};
        return { n: ++this.shown, first: true, ms: 0, whole: m.jpeg, ...(sound ? { sound: true as const } : {}), ...heard };
      }
      await sleep(250);
    }
    throw Error('(WAIT)');
  }
}
