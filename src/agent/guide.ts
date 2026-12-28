// The agent guide: skills/pairkite/SKILL.md is the short page for this computer (`zoop guide`
// and the installed skill). skills/pairkite/more.md is the rest (`zoop guide more`). Both make the MCP
// resource pairkite://guide (windowharbor://guide still reads it for existing clients). scripts/build.mjs inlines the file into the bundle, so
// reading it needs no connection, running window or file outside app.asar. Running from
// source (tests), it is read from the checkout instead.

import { readFileSync } from 'node:fs';
import path from 'node:path';

declare const PAIRKITE_GUIDE: string | undefined;
declare const ZOOP_GUIDE_MORE: string | undefined;

export const GUIDE_URI = 'pairkite://guide';
/** The pre-rename URI. Readable, never listed, so existing clients and configs keep working. */
export const LEGACY_GUIDE_URI = 'windowharbor://guide';
export const GUIDE_MIME = 'text/markdown';

const page = (file: string) => readFileSync(path.join(__dirname, '..', '..', 'skills', 'pairkite', file), 'utf8');

export function guideMarkdown(): string {
  return typeof PAIRKITE_GUIDE === 'string' ? PAIRKITE_GUIDE : page('SKILL.md');
}
export function guideMore(): string {
  return typeof ZOOP_GUIDE_MORE === 'string' ? ZOOP_GUIDE_MORE : page('more.md');
}
