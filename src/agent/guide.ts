// The agent guide: skills/zoop/SKILL.md is the short page for this computer (`zoop guide`
// and the installed skill). skills/zoop/more.md is the rest (`zoop guide more`). Both make the MCP
// resource zoop://guide (its older names still read it, for clients that know those). scripts/build.mjs inlines the file into the bundle, so
// reading it needs no connection, running window or file outside app.asar. Running from
// source (tests), it is read from the checkout instead.

import { readFileSync } from 'node:fs';
import path from 'node:path';

declare const ZOOP_GUIDE: string | undefined;
declare const ZOOP_GUIDE_MORE: string | undefined;

export const GUIDE_URI = 'zoop://guide';
/** The URIs of before. Readable, never listed, so existing clients and configs keep working. */
export const OLD_GUIDE_URIS = ['pairkite://guide', 'windowharbor://guide'];
export const GUIDE_MIME = 'text/markdown';

const page = (file: string) => readFileSync(path.join(__dirname, '..', '..', 'skills', 'zoop', file), 'utf8');

export function guideMarkdown(): string {
  return typeof ZOOP_GUIDE === 'string' ? ZOOP_GUIDE : page('SKILL.md');
}
export function guideMore(): string {
  return typeof ZOOP_GUIDE_MORE === 'string' ? ZOOP_GUIDE_MORE : page('more.md');
}
