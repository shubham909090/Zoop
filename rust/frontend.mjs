// Run from the repository root. Only renderer assets enter the WebView.
import { build } from 'esbuild';
import { mkdirSync, readFileSync, copyFileSync, writeFileSync, rmSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { resolve } from 'node:path';
const out = 'rust/web';
rmSync(out, { recursive: true, force: true });
mkdirSync(out);
mkdirSync('rust/bin', { recursive: true });
for (const name of ['index', 'banner', 'live']) {
  const html = readFileSync('src/renderer/' + name + '.html', 'utf8')
    .replace(
      "default-src 'none';",
      "default-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none';",
    )
    .replace("media-src 'self'", "media-src 'self' blob:")
    .replace("connect-src 'self'", "connect-src 'self' ipc: http://ipc.localhost")
    .replace("style-src 'self'\"", "style-src 'self'; connect-src ipc: http://ipc.localhost 'self'\"")
    .replace('<script src=', name === 'live' ? '<script src=' : '<script src="bridge.js"></script><script src=');
  writeFileSync(out + '/' + name + '.html', html);
}
for (const f of ['styles.css', 'banner.css', 'live.css']) copyFileSync('src/renderer/' + f, out + '/' + f);
copyFileSync('build/icon.png', out + '/icon.png');
await build({
  bundle: true,
  minify: true,
  target: ['safari16', 'chrome110'],
  outdir: out,
  alias: { electron: resolve('rust/webview.ts') },
  entryPoints: {
    bridge: 'src/preload/preload.ts',
    renderer: 'src/renderer/renderer.ts',
    banner: 'src/renderer/banner.ts',
    live: 'src/renderer/live.ts',
  },
});
const {
  outputFiles: [bundle],
} = await build({
  bundle: true,
  write: false,
  format: 'esm',
  stdin: {
    contents: "export * from './src/agent/tools';export * from './src/agent/cli'",
    resolveDir: process.cwd(),
  },
});
const { TOOLS, SERVER_INSTRUCTIONS, CLI_USAGE, LOCAL_HELP } = await import(
  'data:text/javascript;base64,' + Buffer.from(bundle.contents).toString('base64')
);
const tools = TOOLS.map((t) => ({ ...t, template: t.toRequest({}) }));
writeFileSync(
  'rust/bin/protocol.json',
  JSON.stringify({ tools, instructions: SERVER_INSTRUCTIONS, usage: CLI_USAGE, localHelp: LOCAL_HELP }),
);
const pins = JSON.parse(readFileSync('scripts/agent-desktop-checksums.json'));
for (const [file, hash] of Object.entries(pins.sha256)) {
  if (!/darwin-arm64|win32-x64/.test(file)) continue;
  const src = 'node_modules/agent-desktop/bin/' + file;
  if (createHash('sha256').update(readFileSync(src)).digest('hex') !== hash) throw Error('Invalid ' + file);
  copyFileSync(src, 'rust/bin/' + file);
}
import { appendFileSync } from 'node:fs';
appendFileSync(
  out + '/styles.css',
  `
.native-review { color:CanvasText; background:Canvas; border:none; border-radius:14px; width:min(380px,88vw); padding:22px 22px 18px; font:13px/1.45 -apple-system,BlinkMacSystemFont,"Segoe UI",sans-serif; box-shadow:0 18px 50px rgba(0,0,0,.35) }
.native-review h2 { font-size:15px; font-weight:600; margin:0 0 8px }
.native-review p { margin:0 0 18px; opacity:.75 }
.native-review pre {white-space:pre-wrap; overflow-wrap:anywhere; max-height:50vh; overflow:auto; margin:0 0 18px; padding:10px; border-radius:8px; background:rgba(127,127,127,.12); font:12px/1.4 ui-monospace,Menlo,monospace}
.native-actions { display:flex; justify-content:flex-end; gap:8px }
.native-review button { font:inherit; padding:6px 16px; border:none; border-radius:7px; background:rgba(127,127,127,.18); color:inherit; cursor:pointer }
.native-review button.primary { background:#0a84ff; color:#fff }
.native-review::backdrop {background:rgba(0,0,0,.35)}
`,
);
await build({entryPoints:['rust/webWorker.ts'],outfile:'rust/bin/web.mjs',platform:'node',bundle:true,
  format:'esm',minify:true,define:{'process.env.WS_NO_BUFFER_UTIL':'true','process.env.WS_NO_UTF_8_VALIDATE':'true'},banner:{js:"import {createRequire as zoopRequire} from 'node:module';const require=zoopRequire(import.meta.url);"}});
