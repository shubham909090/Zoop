import assert from 'node:assert/strict';
import { test } from 'node:test';
import { type Computer, allowedWords, direction, linkCode, presence, sorted } from './computers';

const all = { see: true, apps: true, files: true, commands: true, ask: false };
const pc: Computer = { id: 'a', name: 'Office PC', platform: 'win32', version: '0.9.0', seen: 1, uses: all, lets: null };

test('a code is read however it was typed, and nothing else is one', () => {
  for (const said of ['7K4M-92QX', '7k4m92qx', ' 7k4m 92qx ']) assert.equal(linkCode(said), '7K4M-92QX');
  assert.equal(linkCode('OIL0-1234'), '0110-1234');
  for (const no of ['', '7K4M', '7K4M-92QX1', 'WH2-abcdefgh', 'UUUU-UUUU']) assert.equal(linkCode(no), undefined);
});

test('a computer says if it is there and who may use whom', () => {
  assert.equal(presence(pc).text, 'Looking…');
  assert.equal(presence({ ...pc, online: false }).tone, 'offline');
  assert.equal(presence({ ...pc, online: true, locked: true }).text, 'Locked');
  assert.equal(presence({ ...pc, online: true, working: true }).tone, 'working');
  assert.equal(direction(pc), 'You can use it');
  assert.equal(direction({ ...pc, uses: null, lets: all }), 'It can use this computer');
  assert.equal(direction({ ...pc, lets: all }), 'You can use each other');
  assert.deepEqual(allowedWords({ ...all, apps: false, commands: false, ask: true }), ['See windows', 'Copy files', 'Asks first']);
  assert.deepEqual(allowedWords(null), []);
});

test('those that are there come first', () => {
  const names = sorted([
    { ...pc, name: 'B' },
    { ...pc, name: 'C', online: true },
    { ...pc, name: 'A', online: false },
  ]).map((c) => c.name);
  assert.deepEqual(names, ['C', 'A', 'B']);
});
