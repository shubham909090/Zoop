// Emits only the bytes to sign. The release key stays outside the packager.
import { createHash } from 'node:crypto';
import { lstatSync, readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const [root, target, version] = process.argv.slice(2);
const production=process.argv[5]==='--distribution';
const exe = new Map([
  ['darwin-arm64', production?'Pairkite.app/Contents/MacOS/Pairkite':'Zoop Lab.app/Contents/MacOS/zoop'],
  ['win32-x64', 'zoop.exe'],
]).get(target);
// Lab ships numbered previews (0.7.0-dev.7); the public channel never does.
const preview = production ? '' : '(-[0-9A-Za-z-]+(\\.[0-9A-Za-z-]+)*)?';
if (!exe || !new RegExp('^(0|[1-9]\\d*)(\\.(0|[1-9]\\d*)){2}' + preview + '$').test(version) || !lstatSync(root).isDirectory()) {
  throw Error('Usage: release-inventory.mjs TREE darwin-arm64|win32-x64 X.Y.Z[-preview]');
}
const files = Object.create(null);
let entries = 0,
  bytes = 0;
function scan(dir) {
  for (const name of readdirSync(join(root, dir)).sort()) {
    const relative = dir + name;
    const path = join(root, relative);
    const meta = lstatSync(path);
    if (!/^[a-z0-9_. ()+-]+$/i.test(name) || /[. ]$/.test(name) ||
        /^(con|nul|prn|aux|com[0-9]|lpt[0-9])(\.|$)/i.test(name) || relative.length>512 ||
        ++entries > 1023 || relative === 'zoop-release.json' || /[\\:\x00-\x1f]/.test(name)) {
      throw Error('Invalid package tree');
    }
    if (meta.isDirectory()) {
      scan(relative + '/');
      continue;
    }
    if (!meta.isFile() || meta.size > 300_000_000 || (bytes += meta.size) > 600_000_000) {
      throw Error('Unexpected file type or size');
    }
    files[relative] = {
      size: meta.size,
      sha256: createHash('sha256').update(readFileSync(path)).digest('hex'),
    };
  }
}
scan('');
const payload = JSON.stringify({ schema: 1, product: production?'app.windowharbor.desktop':'com.pairkite.zoop.lab', target, version, files });
if (!files[exe] || Object.keys(files).length > 512 || Buffer.byteLength(JSON.stringify(payload)) > 130800) {
  throw Error('Missing executable or inventory too large');
}
process.stdout.write(payload);
