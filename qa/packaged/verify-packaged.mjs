#!/usr/bin/env node
// Verifies an electron-builder output folder for the current OS/arch. Dependency-free on purpose.
//   node qa/packaged/verify-packaged.mjs [outputDir]
// Discovers everything by walking (no hard-coded product or file names):
//   - installer artifacts exist (mac: .dmg/.zip, win: .exe/.msi/.zip/.appx)
//   - unpacked app found (mac: *.app, win: folder with resources/app.asar or resources/app)
//   - app.asar (or app/) holds package.json and its "main" entry
//   - agent-desktop engine executable(s) present in resources, sha256 sidecars match,
//     macOS helper present and Mach-O, CLI `version` reports the locked agent-desktop version,
//     CLI `status` returns valid JSON (read-only; never requests permissions or touches windows)
// Writes out_dir / engine_bin / app_dir to $GITHUB_OUTPUT when set. Exit 0 pass, 1 fail.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, mkdtempSync, openSync, readFileSync, readSync, closeSync, readdirSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const platform = process.platform;
const arch = process.arch;
const failures = [];
const log = (m) => console.log(`[packaged] ${m}`);
const fail = (m) => { failures.push(m); console.error(`[packaged] FAIL: ${m}`); };
const readJson = (f) => JSON.parse(readFileSync(f, 'utf8'));

function* walk(dir, depth = 0, maxDepth = 12) {
  let entries;
  try { entries = readdirSync(dir, { withFileTypes: true }); } catch { return; }
  for (const e of entries) {
    const p = path.join(dir, e.name);
    yield { path: p, name: e.name, dir: e.isDirectory(), file: e.isFile() };
    if (e.isDirectory() && !e.isSymbolicLink() && depth < maxDepth) yield* walk(p, depth + 1, maxDepth);
  }
}

function outputDir() {
  if (process.argv[2]) return path.resolve(process.argv[2]);
  const pkg = readJson(path.join(REPO, 'package.json'));
  const candidates = [];
  if (pkg.build?.directories?.output) candidates.push(pkg.build.directories.output);
  for (const name of readdirSync(REPO)) {
    if (/^electron-builder\.(json|json5)$/.test(name)) {
      try { const c = readJson(path.join(REPO, name)); if (c.directories?.output) candidates.push(c.directories.output); } catch {}
    } else if (/^electron-builder\.ya?ml$/.test(name)) {
      const m = /^\s*output:\s*["']?([^"'\s#]+)/m.exec(readFileSync(path.join(REPO, name), 'utf8'));
      if (m) candidates.push(m[1]);
    }
  }
  candidates.push('release', 'dist', 'out');
  for (const c of candidates) {
    const abs = path.resolve(REPO, c);
    if (!existsSync(abs)) continue;
    const hasPackage = [...walk(abs, 0, 2)].some((e) => e.name.endsWith('.app') || /-unpacked$/.test(e.name));
    if (hasPackage) return abs;
  }
  throw new Error(`No electron-builder output found (tried: ${candidates.join(', ')}). Pass the folder as an argument.`);
}

function lockedEngineVersion() {
  const lock = readJson(path.join(REPO, 'package-lock.json'));
  return lock.packages?.['node_modules/agent-desktop']?.version ?? lock.dependencies?.['agent-desktop']?.version;
}

// asar: [u32 4][u32 headerPickleSize][u32 payloadSize][u32 jsonLength][json...]
function asarFiles(file) {
  const fd = openSync(file, 'r');
  try {
    const head = Buffer.alloc(16);
    readSync(fd, head, 0, 16, 0);
    const len = head.readUInt32LE(12);
    const json = Buffer.alloc(len);
    readSync(fd, json, 0, len, 16);
    const header = JSON.parse(json.toString('utf8'));
    const files = new Set();
    const visit = (node, prefix) => {
      for (const [name, child] of Object.entries(node.files ?? {})) {
        const p = prefix ? `${prefix}/${name}` : name;
        if (child.files) visit(child, p); else files.add(p);
      }
    };
    visit(header, '');
    return { files, read: (rel) => {
      let node = header;
      for (const part of rel.split('/')) node = node?.files?.[part];
      if (!node || node.unpacked || node.size === undefined) return undefined;
      const buf = Buffer.alloc(node.size);
      const rfd = openSync(file, 'r');
      try { readSync(rfd, buf, 0, node.size, 8 + head.readUInt32LE(4) + Number(node.offset)); } finally { closeSync(rfd); }
      return buf.toString('utf8');
    } };
  } finally { closeSync(fd); }
}

function checkAppPayload(resources) {
  const asar = path.join(resources, 'app.asar');
  const appDir = path.join(resources, 'app');
  let pkgText, hasFile;
  if (existsSync(asar)) {
    const a = asarFiles(asar);
    pkgText = a.read('package.json');
    const unpacked = path.join(resources, 'app.asar.unpacked');
    hasFile = (rel) => a.files.has(rel) || existsSync(path.join(unpacked, rel));
  } else if (existsSync(appDir)) {
    pkgText = readFileSync(path.join(appDir, 'package.json'), 'utf8');
    hasFile = (rel) => existsSync(path.join(appDir, rel));
  } else return fail(`no app.asar or app/ in ${resources}`);
  if (!pkgText) return fail('package.json missing from app payload');
  const main = path.posix.normalize(JSON.parse(pkgText).main ?? 'index.js').replace(/^\.\//, '');
  if (hasFile(main)) log(`app payload ok (main: ${main})`); else fail(`app payload lacks its main entry ${main}`);
}

// No GUI, registration or remote host is needed to teach a new agent.
function checkOfflineGuide(app, resources) {
  const rel = path.join('skills', 'zoop', 'SKILL.md');
  const normalize = (s) => s.replace(/\r\n/g, '\n').trim();
  const guide = normalize(readFileSync(path.join(REPO, rel), 'utf8'));
  if (!guide || normalize(readFileSync(path.join(resources, rel), 'utf8')) !== guide)
    return fail('The packaged agent skill differs from the source guide.');
  // The executable is named after productName (Pairkite); the package name stays windowharbor.
  const product = JSON.parse(readFileSync(path.join(REPO, 'package.json'), 'utf8')).productName;
  const exe = platform === 'darwin'
    ? path.join(app, 'Contents', 'MacOS', product)
    : path.join(app, `${product}.exe`);
  const profile = mkdtempSync(path.join(tmpdir(), 'pairkite offline guide '));
  try {
    const result = spawnSync(exe, [`--user-data-dir=${profile}`, '--cli', 'guide'], {
      encoding: 'utf8', timeout: 15000, stdio: ['ignore', 'pipe', 'pipe'], windowsHide: true,
      env: { ...process.env, HOME: profile, USERPROFILE: profile },
    });
    if (result.error) throw new Error(`${result.error.message} (guide bytes: ${result.stdout?.length ?? 0}, stderr: ${result.stderr?.slice(-350) || 'none'})`);
    if (result.status !== 0 || normalize(result.stdout) !== guide)
      return fail(`Offline --cli guide mismatch (exit ${result.status}, stderr: ${result.stderr?.slice(-350) || 'none'}).`);
    log('offline agent guide matches bundled SKILL.md');
  } finally {
    rmSync(profile, {recursive: true, force: true, maxRetries: 4});
  }
}

function findUnpackedApps(out) {
  const apps = [];
  for (const e of walk(out, 0, 3)) {
    if (!e.dir) continue;
    if (platform === 'darwin' && e.name.endsWith('.app')) {
      const res = path.join(e.path, 'Contents', 'Resources');
      if (existsSync(res)) apps.push({ app: e.path, resources: res });
    } else if (platform === 'win32' && e.name.toLowerCase() === 'resources' &&
      (existsSync(path.join(e.path, 'app.asar')) || existsSync(path.join(e.path, 'app')))) {
      apps.push({ app: path.dirname(e.path), resources: e.path });
    }
  }
  // Ignore .app bundles nested inside another (Electron's own helper apps).
  return apps.filter((a) => !apps.some((b) => b !== a && a.app.startsWith(b.app + path.sep)));
}

function checkInstallers(out) {
  const exts = platform === 'darwin' ? ['.dmg', '.zip', '.pkg'] : ['.exe', '.msi', '.zip', '.appx', '.msix'];
  const found = readdirSync(out).filter((n) => exts.some((x) => n.toLowerCase().endsWith(x)))
    .filter((n) => !/^(__uninstaller|elevate)/i.test(n))
    .map((n) => ({ n, size: statSync(path.join(out, n)).size }));
  if (!found.length) return fail(`no ${exts.join('/')} artifact directly in ${out}`);
  for (const f of found) {
    log(`artifact ${f.n} (${(f.size / 1048576).toFixed(1)} MiB)`);
    if (f.size < 10 * 1048576) fail(`artifact ${f.n} is suspiciously small`);
  }
}

const isMachO = (f) => {
  const b = Buffer.alloc(4); const fd = openSync(f, 'r'); readSync(fd, b, 0, 4, 0); closeSync(fd);
  return [0xfeedfacf, 0xcffaedfe, 0xcafebabe, 0xbebafeca].includes(b.readUInt32BE(0));
};
const isPE = (f) => {
  const b = Buffer.alloc(2); const fd = openSync(f, 'r'); readSync(fd, b, 0, 2, 0); closeSync(fd);
  return b.toString('latin1') === 'MZ';
};

function checkSidecar(file) {
  const sidecar = `${file}.sha256`;
  if (!existsSync(sidecar)) return fail(`missing checksum sidecar for ${path.basename(file)} (the app verifies it at runtime)`);
  const expected = readFileSync(sidecar, 'utf8').trim().split(/\s+/)[0].toLowerCase();
  const actual = createHash('sha256').update(readFileSync(file)).digest('hex');
  if (expected !== actual) fail(`${path.basename(file)} does not match its sha256 sidecar`);
}

function runJson(bin, args, env) {
  const r = spawnSync(bin, args, { encoding: 'utf8', timeout: 30_000, env, stdio: ['ignore', 'pipe', 'pipe'] });
  if (r.error) throw r.error;
  const line = r.stdout.trim().split(/\r?\n/).reverse().find((l) => l.startsWith('{'));
  if (!line) throw new Error(`${args.join(' ')}: exit ${r.status}, no JSON. stderr: ${r.stderr.slice(0, 500)}`);
  return { status: r.status, json: JSON.parse(line) };
}

function checkEngine(resources, version) {
  const exe = [...walk(resources)].filter((e) => e.file && /agent-desktop/i.test(e.name) && !/\.(sha256|js|json|md|map|d\.ts|txt)$/i.test(e.name))
    .map((e) => e.path)
    .filter((f) => (platform === 'darwin' ? isMachO(f) : isPE(f)));
  // Inside app.asar nothing can execute; such copies must not be the only ones.
  const runnable = exe.filter((f) => !f.split(path.sep).includes('app.asar'));
  if (!runnable.length) { fail(`no agent-desktop executable found under ${resources}`); return undefined; }
  const helpers = runnable.filter((f) => /helper/i.test(path.basename(f)));
  const clis = runnable.filter((f) => !helpers.includes(f));
  for (const f of runnable) { log(`engine file ${path.relative(resources, f)}`); checkSidecar(f); }
  if (platform === 'darwin' && !helpers.length) fail('macOS helper executable is missing');

  const home = mkdtempSync(path.join(tmpdir(), 'pairkite-qa-home-'));
  const env = { ...process.env, HOME: home, USERPROFILE: home, AGENT_DESKTOP_HOME: home };
  if (helpers[0]) env.AGENT_DESKTOP_MACOS_HELPER_PATH = helpers[0];
  let good;
  try {
    for (const cli of clis) {
      try {
        const v = runJson(cli, ['version'], env);
        const got = v.json?.data?.version;
        if (v.status !== 0 || v.json.ok !== true) { log(`${path.basename(cli)} version not ok (other arch?)`); continue; }
        if (version && got !== version) { fail(`${path.basename(cli)} reports ${got}, lockfile pins ${version}`); continue; }
        log(`${path.basename(cli)} version ${got} (${v.json.data.os}/${v.json.data.target})`);
        const s = runJson(cli, ['status'], env);
        if (s.status !== 0 || s.json.command !== 'status' || s.json.ok !== true) { fail(`${path.basename(cli)} status returned unexpected JSON`); continue; }
        const perms = s.json.data?.permissions ?? {};
        log(`status ok=${s.json.ok} permissions: ${Object.entries(perms).map(([k, p]) => `${k}=${p?.state}`).join(', ') || 'n/a'}`);
        good ??= cli;
      } catch (err) {
        log(`${path.basename(cli)} could not run here: ${err.message}`);
      }
    }
  } finally { rmSync(home, { recursive: true, force: true }); }
  if (!good) fail(`no bundled agent-desktop CLI runs on ${platform}-${arch}`);
  if (clis.length > 1) log(`note: ${clis.length} engine CLIs bundled; only one is needed per platform`);
  return good;
}

try {
  const out = outputDir();
  log(`${platform}-${arch}, output ${out}`);
  const version = lockedEngineVersion();
  if (!version) fail('agent-desktop not found in package-lock.json');
  checkInstallers(out);
  const apps = findUnpackedApps(out);
  if (!apps.length) fail(`no unpacked ${platform === 'darwin' ? '.app' : 'win-unpacked'} app under ${out}`);
  let engineBin, appDir;
  if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `out_dir=${out.split(path.sep).join('/')}\n`);
  for (const { app, resources } of apps) {
    log(`app ${path.relative(out, app)}`);
    checkAppPayload(resources);
    if (platform === 'darwin') {
      // Finder may choose en_GB even when NSBundle falls back to en (e.g. en-IN).
      for (const locale of ['en', 'en_GB']) {
        const strings = path.join(resources, locale + '.lproj', 'InfoPlist.strings');
        const display = spawnSync('/usr/bin/plutil', ['-extract', 'CFBundleDisplayName', 'raw', '-o', '-', strings], { encoding: 'utf8' });
        if (display.status !== 0 || display.stdout.trim() !== 'Zoop') fail('Incorrect Mac display name for ' + locale);
      }
    }
    const unpacked=path.join(resources,'app.asar.unpacked','dist');
    const native=spawnSync(process.execPath,['-e',
      'const n=require(process.argv[1]); if(n.SecretKey.generate().public().toBytes().length!==32)process.exit(2)',
      path.join(unpacked,'iroh.node')],{timeout:10000,encoding:'utf8'});
    if(native.status!==0)fail('Missing or invalid packaged QUIC module: '+native.stderr?.slice(-350));
    else log('packaged QUIC module loaded and generated a temporary identity');
    const binaries=platform==='darwin'?['PairkitePoint','pty.node','spawn-helper']:['PairkitePoint.exe','conpty.node','conpty/OpenConsole.exe','conpty/conpty.dll'];
    for(const name of binaries){
      const file=name.startsWith('Pairkite')?path.join(unpacked,name):path.join(resources,'pty','prebuilds',platform+'-'+arch,name);
      if(!existsSync(file)||statSync(file).size===0)fail('Missing native component '+name);
    }
    // Test the actual archive layout. A copied spawn-helper can exist and
    // have execute permission but still be unreachable by the PTY module.
    const test=spawnSync(process.execPath,[path.join(REPO,'qa','packaged','terminal.cjs'),path.join(resources,'pty')],{
      encoding:'utf8',timeout:12000,windowsHide:true
    });
    if(test.status!==0)fail('Packaged terminal failed: '+[test.error?.message,test.stderr?.slice(0,300),test.status].join(' '));
    log('packaged terminal retained state and closed');
    checkOfflineGuide(app, resources);
    const bin = checkEngine(resources, version);
    engineBin ??= bin; appDir ??= app;
  }
  if (process.env.GITHUB_OUTPUT && engineBin) appendFileSync(process.env.GITHUB_OUTPUT, `engine_bin=${engineBin}\napp_dir=${appDir}\n`);
} catch (err) {
  fail(err.message);
}
if (failures.length) { console.error(`[packaged] ${failures.length} failure(s)`); process.exit(1); }
log('PASS');
