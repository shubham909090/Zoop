/** Linked computers, as the window and the command line show them. No DOM, so it is easy to test. */

/** What a linked computer may do on the other one. `null` is nothing at all. */
export interface Lets {
  see: boolean;
  apps: boolean;
  files: boolean;
  commands: boolean;
  /** Its user is asked first, each time somebody starts to work there. */
  ask: boolean;
}

export interface Computer {
  id: string;
  name: string;
  platform: string;
  version: string;
  seen: number;
  /** What it lets this computer do there. */
  uses: Lets | null;
  /** What this computer lets it do here. */
  lets: Lets | null;
  /** It is doing something here right now. */
  working?: boolean;
  /** Unknown until it was looked for. */
  online?: boolean;
  locked?: boolean;
}

/** Same letters as in links.rs: none that people mix up. */
const LETTERS = /^[0-9A-HJKMNP-TV-Z]{8}$/;

/** The code to link two computers, however it was typed: "7k4m 92qx" is 7K4M-92QX. */
export function linkCode(text: string): string | undefined {
  const plain = text
    .replace(/[\s-]/g, '')
    .toUpperCase()
    .replace(/O/g, '0')
    .replace(/[IL]/g, '1');
  return LETTERS.test(plain) ? `${plain.slice(0, 4)}-${plain.slice(4)}` : undefined;
}

export type Tone = 'working' | 'online' | 'locked' | 'offline' | 'unknown';

/** Is it there? One word and the colour of its dot. */
export function presence(c: Computer): { tone: Tone; text: string } {
  if (c.working) return { tone: 'working', text: 'Working here now' };
  if (c.online === undefined) return { tone: 'unknown', text: 'Looking…' };
  if (!c.online) return { tone: 'offline', text: 'Offline' };
  return c.locked ? { tone: 'locked', text: 'Locked' } : { tone: 'online', text: 'Online' };
}

/** Who may use whom, in plain words. */
export function direction(c: Computer): string {
  if (c.uses && c.lets) return 'You can use each other';
  if (c.uses) return 'You can use it';
  return c.lets ? 'It can use this computer' : 'Nothing allowed';
}

/** What is allowed, as short words. */
export function allowedWords(lets: Lets | null): string[] {
  if (!lets) return [];
  const words: string[] = [];
  if (lets.apps) words.push('Use apps');
  else if (lets.see) words.push('See windows');
  if (lets.files) words.push('Copy files');
  if (lets.commands) words.push('Run commands');
  if (lets.ask) words.push('Asks first');
  return words;
}

/** First those that are there, then by name. The order does not jump while one is being looked for. */
export function sorted(all: readonly Computer[]): Computer[] {
  const there = (c: Computer) => (c.working || c.online ? 0 : 1);
  return [...all].sort((a, b) => there(a) - there(b) || a.name.localeCompare(b.name));
}
