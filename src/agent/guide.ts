// The agent guide (src/agent/guide.md), served by `--cli guide` and the MCP
// resource pairkite://guide (windowharbor://guide still reads it for existing clients). scripts/build.mjs inlines the file into the bundle, so
// reading it needs no connection, running window or file outside app.asar. Running from
// source (tests), it is read from the checkout instead.

import { readFileSync } from 'node:fs';
import path from 'node:path';

declare const PAIRKITE_GUIDE: string | undefined;

export const GUIDE_URI = 'pairkite://guide';
/** The pre-rename URI. Readable, never listed, so existing clients and configs keep working. */
export const LEGACY_GUIDE_URI = 'windowharbor://guide';
export const GUIDE_MIME = 'text/markdown';

let cached: string | undefined;

export function guideMarkdown(): string {
  if (cached === undefined) {
    cached =
      typeof PAIRKITE_GUIDE === 'string'
        ? PAIRKITE_GUIDE
        : readFileSync(path.join(__dirname, 'guide.md'), 'utf8');
  }
  return cached;
}
