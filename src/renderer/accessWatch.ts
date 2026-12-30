// Live, silent Accessibility readings for the home screen.
// Polls only while running (home shown, page visible). Every answer carries the generation it was asked
// in; stopping or asking again makes older answers stale, so a late reply can never overwrite a newer one.

/** 'some': since macOS 27.3 the owner can let an app control only a few others. */
export type AxReading = 'checking' | 'on' | 'some' | 'off';

export interface AccessWatchOptions {
  read: () => Promise<boolean | 'some'>;
  onChange: (reading: AxReading) => void;
  intervalMs?: number;
  setTimer?: (fn: () => void, ms: number) => unknown;
  clearTimer?: (handle: unknown) => void;
}

export class AccessWatch {
  private generation = 0;
  private running = false;
  private timer: unknown;
  private reading: AxReading = 'checking';
  private readonly intervalMs: number;
  private readonly setTimer: (fn: () => void, ms: number) => unknown;
  private readonly clearTimer: (handle: unknown) => void;

  constructor(private readonly options: AccessWatchOptions) {
    this.intervalMs = options.intervalMs ?? 1500;
    this.setTimer = options.setTimer ?? ((fn, ms) => setTimeout(fn, ms));
    this.clearTimer = options.clearTimer ?? ((handle) => clearTimeout(handle as ReturnType<typeof setTimeout>));
  }

  get current(): AxReading {
    return this.reading;
  }

  get active(): boolean {
    return this.running;
  }

  /** Starts (or keeps) polling, with an immediate reading. */
  start(): void {
    if (this.running) return;
    this.running = true;
    void this.check();
  }

  /** Stops polling; any answer still in flight is ignored. */
  stop(): void {
    this.running = false;
    this.generation++;
    this.cancelTimer();
  }

  /** Reads now (focus, visibility, after a click) and restarts the poll from here. */
  async check(): Promise<void> {
    if (!this.running) return;
    const generation = ++this.generation;
    this.cancelTimer();
    let next: AxReading;
    try {
      const now = await this.options.read();
      next = now === 'some' ? 'some' : now === true ? 'on' : 'off';
    } catch {
      // Unknown is never shown as on.
      next = 'checking';
    }
    if (!this.running || generation !== this.generation) return;
    this.set(next);
    this.timer = this.setTimer(() => {
      this.timer = undefined;
      void this.check();
    }, this.intervalMs);
  }

  private set(reading: AxReading): void {
    if (reading === this.reading) return;
    this.reading = reading;
    this.options.onChange(reading);
  }

  private cancelTimer(): void {
    if (this.timer !== undefined) this.clearTimer(this.timer);
    this.timer = undefined;
  }
}

export interface AxRow {
  tone: 'checking' | 'on' | 'off';
  text: string;
  /** "Open Settings" while off. */
  open: boolean;
  /** "Relaunch" once Settings was opened and the reading is still off. */
  relaunch: boolean;
}

/** What the single status row shows. Success only from a trusted "on" reading. */
export function axRow(reading: AxReading, requested: boolean): AxRow {
  if (reading === 'on') return { tone: 'on', text: 'App control is on', open: false, relaunch: false };
  if (reading === 'some') return { tone: 'off', text: 'Only some apps are allowed', open: true, relaunch: false };
  if (reading === 'off') return { tone: 'off', text: 'App control is off', open: true, relaunch: requested };
  return { tone: 'checking', text: 'Checking app control…', open: false, relaunch: false };
}
