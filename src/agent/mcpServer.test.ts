import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { closeSync, mkdtempSync, openSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { devNull, tmpdir } from 'node:os';
import path from 'node:path';
import { PassThrough } from 'node:stream';
import { test } from 'node:test';
import { pathToFileURL } from 'node:url';
import { build } from 'esbuild';
import { CLI_USAGE, parseCliArgs } from './cli';
import { GUIDE_URI, guideMarkdown, guideMore, LEGACY_GUIDE_URI } from './guide';
import { createMcpHandler, serveStdio } from './mcpServer';
import { openStdin } from './stdin';
import { type LocalRequest, SERVER_INSTRUCTIONS, TOOLS } from './tools';

// Every wait below is bounded, so a stdin regression fails fast instead of hanging the run.
const TEST_TIMEOUT_MS = 20_000;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function within<T>(promise: Promise<T>, ms: number, what: string): Promise<T> {
  let timer: NodeJS.Timeout | undefined;
  const timeout = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(`timed out after ${ms} ms: ${what}`)), ms);
  });
  try {
    return await Promise.race([promise, timeout]);
  } finally {
    clearTimeout(timer);
  }
}
async function readAll(stream: NodeJS.ReadableStream): Promise<string> {
  let text = '';
  for await (const chunk of stream) text += chunk;
  return text;
}

test('initialize, list and call tools', async () => {
  const seen: LocalRequest[] = [];
  const handle = createMcpHandler(async (request) => {
    seen.push(request);
    if (request.kind === 'engine' && request.request.op === 'terminal') throw new Error('not allowed');
    return { fine: true };
  }, '0.1.0');

  const init = (await handle({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-06-18' } })) as any;
  assert.equal(init.result.protocolVersion, '2025-06-18');
  assert.equal(init.result.serverInfo.name, 'zoop');

  const list = (await handle({ jsonrpc: '2.0', id: 2, method: 'tools/list' })) as any;
  assert.ok(list.result.tools.some((t: { name: string }) => t.name === 'remote_snapshot'));

  const ok = (await handle({ jsonrpc: '2.0', id: 3, method: 'tools/call', params: { name: 'remote_click', arguments: { ref: 'e4' } } })) as any;
  assert.equal(ok.result.isError, false);
  assert.deepEqual(seen.at(-1), { kind: 'engine', request: { op: 'click', ref: 'e4' } });

  const bad = (await handle({ jsonrpc: '2.0', id: 4, method: 'tools/call', params: { name: 'remote_terminal', arguments: { command: 'ls' } } })) as any;
  assert.equal(bad.result.isError, true);
  assert.match(bad.result.content[0].text, /not allowed/);

  assert.equal(await handle({ jsonrpc: '2.0', method: 'notifications/initialized' }), undefined);
  const unknown = (await handle({ jsonrpc: '2.0', id: 5, method: 'nope' })) as any;
  assert.equal(unknown.error.code, -32601);
});

test('stdio transport answers line by line', { timeout: TEST_TIMEOUT_MS }, async () => {
  const input = new PassThrough();
  const output = new PassThrough();
  const done = serveStdio(async () => ({}), '0.1.0', input, output);
  const lines: string[] = [];
  output.on('data', (chunk) => lines.push(...String(chunk).split('\n').filter(Boolean)));
  input.write('{"jsonrpc":"2.0","id":1,"method":"ping"}\nnot json\n');
  input.end();
  await within(done, 5_000, 'serveStdio to finish');
  await sleep(10);
  const replies = lines.map((line) => JSON.parse(line));
  assert.deepEqual(replies.find((r) => r.id === 1), { jsonrpc: '2.0', id: 1, result: {} });
  assert.equal(replies.find((r) => r.id === null).error.code, -32700);
});

// Regression: Electron's Windows main process hands out a process.stdin that is
// already at EOF. The win32 path must read the inherited fd 0 pipe instead and
// keep serving while the parent holds stdin open.
test('win32 stdin reads the inherited pipe and serves until it closes', { timeout: TEST_TIMEOUT_MS }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'wh-stdin-'));
  let child: ReturnType<typeof spawn> | undefined;
  try {
    const script = path.join(dir, 'child.mts');
    const url = (file: string) => pathToFileURL(path.join(import.meta.dirname, file)).href;
    writeFileSync(
      script,
      `import { openStdin } from ${JSON.stringify(url('stdin.ts'))};
import { serveStdio } from ${JSON.stringify(url('mcpServer.ts'))};
const { stream, kind } = openStdin('win32');
await serveStdio(async () => ({}), '0.1.0', stream, process.stdout);
process.stderr.write(kind);`,
    );
    const proc = spawn(process.execPath, ['--import', 'tsx', script], { stdio: ['pipe', 'pipe', 'pipe'] });
    child = proc;
    let stdout = '';
    let stderr = '';
    proc.stdout.on('data', (d) => (stdout += d));
    proc.stderr.on('data', (d) => (stderr += d));
    const exit = new Promise<number | null>((r) => proc.on('exit', r));
    let exited = false;
    void exit.then(() => (exited = true));

    proc.stdin.write('{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}\n');
    const deadline = Date.now() + 10_000;
    while (!stdout.includes('\n') && !exited && Date.now() < deadline) await sleep(20);
    assert.ok(stdout.includes('\n'), `no reply from the child (exited: ${exited}): ${stderr}`);
    assert.equal(JSON.parse(stdout.split('\n')[0]).result.serverInfo.name, 'zoop', stderr);
    await sleep(200);
    assert.equal(exited, false, 'server must stay up while stdin is open');

    proc.stdin.end();
    assert.equal(await within(exit, 5_000, 'child exit after stdin closed'), 0, stderr);
    assert.equal(stderr, 'pipe');
  } finally {
    if (child && child.exitCode === null && child.signalCode === null) child.kill();
    rmSync(dir, { recursive: true, force: true });
  }
});

test('win32 stdin redirected from a file reads to EOF', { timeout: TEST_TIMEOUT_MS }, async () => {
  const dir = mkdtempSync(path.join(tmpdir(), 'wh-stdin-'));
  const file = path.join(dir, 'in.txt');
  writeFileSync(file, 'hello\n');
  const fd = openSync(file, 'r');
  try {
    const { stream, kind } = openStdin('win32', fd);
    assert.equal(kind, 'file');
    assert.equal(await within(readAll(stream), 5_000, 'reading the file to EOF'), 'hello\n');
  } finally {
    closeSync(fd);
    rmSync(dir, { recursive: true, force: true });
  }
});

// A device is neither a regular file nor a handle net.Socket accepts: it must fall back to fs.
test('win32 stdin from the null device falls back to a file stream', { timeout: TEST_TIMEOUT_MS }, async () => {
  const fd = openSync(devNull, 'r');
  try {
    const { stream, kind } = openStdin('win32', fd);
    assert.equal(kind, 'file');
    assert.equal(await within(readAll(stream), 5_000, 'reading the null device to EOF'), '');
  } finally {
    closeSync(fd);
  }
});

test('non-Windows keeps process.stdin', () => {
  assert.equal(openStdin('darwin').stream, process.stdin);
});

test('cli argument parsing', () => {
  assert.deepEqual(parseCliArgs(['terminal', 'echo', 'hi']), { kind: 'engine', request: { op: 'terminal', command: 'echo hi' } });
  assert.deepEqual(parseCliArgs(['set-value', 'e1', 'a', 'b']), { kind: 'engine', request: { op: 'setValue', ref: 'e1', text: 'a b' } });
  assert.throws(() => parseCliArgs(['snapshot']));
  assert.throws(() => parseCliArgs(['bogus']));
  assert.deepEqual(parseCliArgs(['guide']), { kind: 'guide' });
  assert.deepEqual(parseCliArgs(['guide', 'more']), { kind: 'guide', more: true });
  assert.match(CLI_USAGE, /--cli guide/);
});

const SKILL_FILE = path.join(import.meta.dirname, '..', '..', 'skills', 'pairkite', 'SKILL.md');

test('the guide is a portable Agent Skill', () => {
  const text = guideMarkdown();
  assert.equal(text, readFileSync(SKILL_FILE, 'utf8'));
  const front = /^---\r?\n([\s\S]*?)\r?\n---\r?\n/.exec(text);
  assert.ok(front, 'frontmatter');
  const name = /^name: (.+)$/m.exec(front[1])?.[1];
  const description = /^description: (.+)$/m.exec(front[1])?.[1] ?? '';
  assert.equal(name, 'pairkite');
  assert.ok(description.length > 0 && description.length <= 1024);
  // Every agent loads this page: keep it small enough for a small model.
  assert.ok(text.length < 5000, `${text.length} characters`);
  assert.match(text, /zoop guide more/);
  const full = guideMore();
  for (const tool of TOOLS) assert.ok(full.includes(tool.name), `guide mentions ${tool.name}`);
  for (const phrase of [GUIDE_URI, LEGACY_GUIDE_URI, '--cli guide', 'Join', 'Allow', 'untrusted', 'COMMAND_DENIED', 'invite code']) {
    assert.ok(full.includes(phrase), `guide mentions ${phrase}`);
  }
});

test('tool names and instructions point agents at the guide', () => {
  assert.deepEqual(
    TOOLS.map((t) => t.name),
    ['remote_session', 'remote_status', 'remote_windows', 'remote_snapshot', 'remote_click', 'remote_set_value', 'remote_terminal', 'remote_follow', 'remote_routine', 'remote_launch', 'remote_surface', 'remote_press', 'remote_scroll', 'remote_control', 'remote_right_click', 'remote_files', 'remote_admin', 'remote_web', 'remote_shell', 'remote_visual', 'remote_window', 'remote_tidy', 'remote_flow', 'remote_batch', 'local_history'],
  );
  assert.ok(SERVER_INSTRUCTIONS.includes(GUIDE_URI));
  assert.match(SERVER_INSTRUCTIONS, /remote_session first/);
  assert.match(TOOLS[0].description, /Join/);
});

test('guide resource is listed and read without calling the window', async () => {
  const handle = createMcpHandler(async () => {
    throw new Error('the guide must not need a connection');
  }, '0.1.0');
  const init = (await handle({ jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25' } })) as any;
  assert.deepEqual(init.result.capabilities.resources, { subscribe: false, listChanged: false });
  assert.ok(init.result.capabilities.tools);

  const list = (await handle({ jsonrpc: '2.0', id: 2, method: 'resources/list' })) as any;
  assert.equal(list.result.resources.length, 1);
  assert.equal(GUIDE_URI, 'pairkite://guide');
  assert.equal(list.result.resources[0].uri, GUIDE_URI);
  assert.equal(list.result.resources[0].name, 'pairkite-guide');
  assert.equal(list.result.resources[0].mimeType, 'text/markdown');

  const read = (await handle({ jsonrpc: '2.0', id: 3, method: 'resources/read', params: { uri: GUIDE_URI } })) as any;
  assert.deepEqual(read.result.contents, [{ uri: GUIDE_URI, mimeType: 'text/markdown', text: guideMore() }]);

  // Existing clients may still ask for the pre-rename URI: same guide, echoed URI, never listed.
  const legacy = (await handle({ jsonrpc: '2.0', id: 6, method: 'resources/read', params: { uri: 'windowharbor://guide' } })) as any;
  assert.deepEqual(legacy.result.contents, [{ uri: LEGACY_GUIDE_URI, mimeType: 'text/markdown', text: guideMore() }]);
  assert.ok(!list.result.resources.some((r: { uri: string }) => r.uri === LEGACY_GUIDE_URI));

  const templates = (await handle({ jsonrpc: '2.0', id: 4, method: 'resources/templates/list' })) as any;
  assert.deepEqual(templates.result.resourceTemplates, []);

  const missing = (await handle({ jsonrpc: '2.0', id: 5, method: 'resources/read', params: { uri: 'pairkite://nope' } })) as any;
  assert.equal(missing.error.code, -32002);
});

// The build inlines the guide so the packaged app never looks for a file inside app.asar.
test('the bundled guide comes from the build-time define, not the file system', async () => {
  const marker = '---\nname: pairkite\ninlined\n';
  const out = await build({
    entryPoints: [path.join(import.meta.dirname, 'guide.ts')],
    bundle: true,
    write: false,
    platform: 'node',
    format: 'cjs',
    logLevel: 'silent',
    define: { PAIRKITE_GUIDE: JSON.stringify(marker) },
  });
  const mod: { exports: { guideMarkdown?: () => string } } = { exports: {} };
  const fakeRequire = (name: string) => {
    if (name === 'node:fs') return { readFileSync: () => assert.fail('read the file system') };
    if (name === 'node:path') return path;
    throw new Error(name);
  };
  new Function('module', 'exports', 'require', '__dirname', out.outputFiles[0].text)(mod, mod.exports, fakeRequire, '/nowhere');
  assert.equal(mod.exports.guideMarkdown?.(), marker);
});
