// Pure text for saved devices and grant labels. No DOM, so it is easy to test.

export interface SavedDevice {
  id: string;
  /** This computer's role with that device: 'host' got help from it, 'helper' gave help to it. */
  role: 'host' | 'helper';
  name: string;
  lastUsed: number;
}

export interface SavedRow {
  id: string;
  role: 'host' | 'helper';
  name: string;
  /** Shown only when another saved device has the same name: a short id, e.g. "3F9A". */
  tag?: string;
  meta: string;
  action: string;
  actionLabel: string;
}

const DAY = 86_400_000;

export function whenText(lastUsed: number, now: number): string {
  if (!Number.isFinite(lastUsed) || lastUsed <= 0) return 'Not used yet';
  const startOfToday = new Date(now);
  startOfToday.setHours(0, 0, 0, 0);
  const t0 = startOfToday.getTime();
  if (lastUsed >= t0) return 'Today';
  if (lastUsed >= t0 - DAY) return 'Yesterday';
  const days = Math.ceil((t0 - lastUsed) / DAY);
  if (days < 7) return `${days} days ago`;
  return new Date(lastUsed).toLocaleDateString([], { month: 'short', day: 'numeric' });
}

/** A short, stable label from a saved device's local record id (not a secret), e.g. "3F9A". */
export function deviceTag(id: string, length = 4): string | undefined {
  const clean = id.replace(/[^0-9a-z]/gi, '').toUpperCase();
  return clean ? clean.slice(0, Math.max(length, 1)) : undefined;
}

/** Shortest tags (at least 4 characters) that tell these ids apart. */
function distinctTags(ids: readonly string[]): Map<string, string | undefined> {
  const longest = Math.max(4, ...ids.map((id) => deviceTag(id, 64)?.length ?? 0));
  let length = 4;
  while (length < longest && new Set(ids.map((id) => deviceTag(id, length))).size < ids.length) length++;
  return new Map(ids.map((id) => [id, deviceTag(id, length)]));
}

/** The name as shown, falling back to the role's default. */
function displayName(d: SavedDevice): string {
  return d.name.trim() || (d.role === 'host' ? 'Helper' : 'Remote computer');
}

/**
 * Most recent first. Devices that show the same name (after trim, case ignored) get a short tag
 * from their record id, so a tag stays with its device however the list reorders.
 */
export function savedRows(devices: readonly SavedDevice[], now = Date.now()): SavedRow[] {
  const sorted = [...devices].sort((a, b) => b.lastUsed - a.lastUsed);
  const key = (d: SavedDevice) => displayName(d).toLowerCase();
  const groups = new Map<string, string[]>();
  for (const d of sorted) groups.set(key(d), [...(groups.get(key(d)) ?? []), d.id]);
  const tags = new Map<string, string | undefined>();
  for (const ids of groups.values()) if (ids.length > 1) for (const [id, tag] of distinctTags(ids)) tags.set(id, tag);
  return sorted.map((d) => {
    const name = displayName(d);
    const host = d.role === 'host';
    const tag = tags.get(d.id);
    return {
      id: d.id,
      role: d.role,
      name,
      tag,
      meta: `${host ? 'Helped you' : 'You helped'} · ${whenText(d.lastUsed, now)}`,
      action: host ? 'Get help' : 'Help',
      actionLabel: `${host ? 'Get help from' : 'Help'} ${name}${tag ? ` (${tag})` : ''}`,
    };
  });
}

export interface GrantView {
  view: boolean;
  interact: boolean;
  terminal: boolean;
  files?: boolean;
  terminalSession?: boolean;
}

/** Plain words for what the helper may do. */
export function grantLabels(g: GrantView): string[] {
  const labels: string[] = [];
  if (g.view) labels.push(g.interact || g.terminal ? 'View windows' : 'View only');
  if (g.interact) labels.push('Use apps');
  if (g.files) labels.push('Share files');
  if (g.terminal) labels.push(g.terminalSession ? 'Commands this session' : 'Commands with approval');
  return labels;
}

/** The line under the "For this session" switch: one scope, or ask per command. */
export function sessionNote(session: boolean): string {
  return session ? 'No prompts until the session ends' : 'Off: you approve each command';
}
