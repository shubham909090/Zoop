import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseCliArgs } from '../agent/cli';
import { TOOLS } from '../agent/tools';
import { GRANT_FOR_OP, grantsReduced, parseEngineRequest, parseGrants } from './protocol';

test('Share files is its own grant, kept only when true, and turning it off counts as reduced', () => {
  assert.deepEqual(parseGrants({ view: true, files: true }), { view: true, interact: false, terminal: false, files: true });
  assert.deepEqual(parseGrants({ view: true, files: 'yes' }), { view: true, interact: false, terminal: false });
  assert.equal(grantsReduced(parseGrants({ files: true }), parseGrants({})), true);
  assert.equal(GRANT_FOR_OP.files, 'files');
});

test('files requests are checked before they leave this computer', () => {
  assert.deepEqual(parseEngineRequest({ op: 'files', action: 'list' }), { op: 'files', action: 'list' });
  assert.deepEqual(parseEngineRequest({ op: 'files', action: 'fetch', path: '~/out.csv', to: '/tmp', replace: true, x: 1 }),
    { op: 'files', action: 'fetch', path: '~/out.csv', to: '/tmp', replace: true });
  assert.throws(() => parseEngineRequest({ op: 'files', action: 'fetch' }), /path/);
  assert.throws(() => parseEngineRequest({ op: 'files', action: 'delete', path: '/x' }), /list, fetch or send/);
  const write = { op: 'files', action: 'write', name: 'a.csv', id: crypto.randomUUID(), offset: 0, size: 3, sha256: 'a'.repeat(64), data: 'YWJj' };
  assert.equal((parseEngineRequest(write) as { data: string }).data, 'YWJj');
  assert.throws(() => parseEngineRequest({ ...write, name: '../a' }), /name/);
  assert.throws(() => parseEngineRequest({ ...write, data: 'x'.repeat(300000) }), /data/);
});

test('CLI files commands make local paths absolute and leave remote paths as given', () => {
  const cwd = process.cwd();
  assert.deepEqual(parseCliArgs(['files', 'ls']), { kind: 'engine', request: { op: 'files', action: 'list' } });
  assert.deepEqual(parseCliArgs(['files', 'fetch', 'C:\\Users\\a\\out.csv', 'data']),
    { kind: 'engine', request: { op: 'files', action: 'fetch', path: 'C:\\Users\\a\\out.csv', to: cwd + '/data' } });
  assert.deepEqual(parseCliArgs(['files', 'send', 'report.pdf', '~/Desktop', '--replace']),
    { kind: 'engine', request: { op: 'files', action: 'send', path: cwd + '/report.pdf', to: '~/Desktop', replace: true } });
  assert.throws(() => parseCliArgs(['files', 'move', 'a']), /files ls/);
  assert.ok(TOOLS.some((t) => t.name === 'remote_files'));
});
