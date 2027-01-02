import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  FRAME_CHUNK,
  FrameReader,
  PROTOCOL_VERSION,
  checkHello,
  cleanName,
  grantsReduced,
  frameMessage,
  isInviteCode,
  parseEngineRequest,
  parseGrants,
  parseInvite,
  sdpFingerprint,
  shortInviteBody,
} from './protocol';

test('parseEngineRequest keeps only known fields and rejects bad input', () => {
  // What an agent opened is written down under its name, also on another computer.
  assert.deepEqual(parseEngineRequest({ op: 'launch', app: 'Notes', for: 'web' }), { op: 'launch', app: 'Notes', for: 'web' });
  assert.deepEqual(parseEngineRequest({ op: 'launch', app: 'Notes', own: true }), { op: 'launch', app: 'Notes', own: true });
  const folder = { op: 'launch', app: 'C:\\Users\\Ana B\\My papers\\list.txt', own: true };
  assert.deepEqual(parseEngineRequest(folder), folder);
  for (const app of ['\\\\server\\share', 'C:\\a" /x', 'C:\\a.exe:stream', 'C:/a', '/etc', 'C:\\a|b'])
    assert.throws(() => parseEngineRequest({ op: 'launch', app }), app);
  assert.deepEqual(parseEngineRequest({ op: 'launch', app: 'ms-settings:colors', own: true }), { op: 'launch', app: 'ms-settings:colors' });
  const pane = 'x-apple.systempreferences:com.apple.Appearance-Settings.extension';
  assert.deepEqual(parseEngineRequest({ op: 'launch', app: pane }), { op: 'launch', app: pane });
  for (const app of ['x-apple.systempreferences:', 'x-apple.systempreferences:a/../b', 'ms-settings:colors?x=1', 'ms-settings:a b', 'ms-store:colors', 'ms-settings://x'])
    assert.throws(() => parseEngineRequest({ op: 'launch', app }), app);
  assert.deepEqual(parseEngineRequest({ op: 'tidy', action: 'close', for: 'web', skip: ['w-2', 'screen', 7], shared: ['w-3', 'screen'] }), { op: 'tidy', action: 'close', skip: ['w-2'], shared: ['w-3'], for: 'web' });
  // A Zoop that does not know it has to refuse it, and not close everything.
  assert.deepEqual(parseEngineRequest({ op: 'window', action: 'close', windowId: 'w-1', for: 'web', skip: ['w-2'] }), { op: 'window', action: 'close', windowId: 'w-1', skip: ['w-2'], for: 'web' });
  assert.deepEqual(parseEngineRequest({ op: 'tidy', action: 'note', windowId: 'w-1', show: true }), { op: 'tidy', action: 'note', windowId: 'w-1', show: true });
  assert.deepEqual(parseEngineRequest({ op: 'click', ref: '@e1', extra: 'x' }), { op: 'click', ref: '@e1' });
  assert.deepEqual(parseEngineRequest({ op: 'point', windowId: 'w-1', text: 'Save', part: true, x: 1, y: 2, extra: 'x' }), { op: 'point', windowId: 'w-1', text: 'Save', part: true, x: 1, y: 2 });
  assert.deepEqual(parseEngineRequest({ op: 'setValue', ref: 'r', text: '' }), { op: 'setValue', ref: 'r', text: '' });
  // Some words of a text box give way to others, also when they go over several lines.
  const change = { op: 'press', windowId: 'w-1', text: 'Room 5', into: 'r', part: 'Room 4\nTuesday' };
  assert.deepEqual(parseEngineRequest(change), change);
  for (const part of ['', ' \n', 'a\tb', 'a\rb']) assert.throws(() => parseEngineRequest({ ...change, part }), part);
  assert.throws(() => parseEngineRequest({ op: 'terminal', command: '' }));
  assert.throws(() => parseEngineRequest({ op: 'terminal', command: 'x'.repeat(9000) }));
  assert.throws(() => parseEngineRequest({ op: 'exec', command: 'ls' }));
  assert.throws(() => parseEngineRequest(['status']));
  assert.throws(() => parseEngineRequest(null));
});

test('interact implies view; unknown values are false', () => {
  assert.deepEqual(parseGrants({ interact: true }), { view: true, interact: true, terminal: false });
  assert.deepEqual(parseGrants({ view: 'yes', terminal: 1 }), { view: false, interact: false, terminal: false });
});

test('cleanName strips control and bidi characters', () => {
  assert.equal(cleanName('Sam‮\u0007 ', 'x'), 'Sam');
  assert.equal(cleanName('', 'Helper'), 'Helper');
  assert.equal(cleanName(42, 'Helper'), 'Helper');
});

test('cleanName keeps names on one visible line', () => {
  // Line/paragraph separators and line breaks become one space.
  assert.equal(cleanName('Sam\u2028Lee\u2029\r\n\u0085Ops', 'x'), 'Sam Lee Ops');
  // Invisible direction marks, isolates, zero-width and BOM characters are dropped.
  assert.equal(cleanName('\u2067Sa\u200dm\u061c\u200e\ufeff\u2069', 'x'), 'Sam');
  // Only invisible characters: fall back.
  assert.equal(cleanName('\u200b\u2066\u2028', 'Helper'), 'Helper');
  // The length cut never leaves half a surrogate pair.
  const cut = cleanName(`${'a'.repeat(59)}😀😀`, 'x');
  assert.equal(cut, `${'a'.repeat(59)}😀`);
  assert.equal(cleanName('Ana \ud800 Lima', 'x'), 'Ana Lima');
});

test('grantsReduced is true only when a granted permission is withdrawn', () => {
  const none = { view: false, interact: false, terminal: false };
  const all = { view: true, interact: true, terminal: true };
  assert.equal(grantsReduced(none, all), false);
  assert.equal(grantsReduced(all, all), false);
  assert.equal(grantsReduced(all, { ...all, view: false }), true);
  assert.equal(grantsReduced({ ...none, terminal: true }, { ...none, view: true }), true);
});

test('invite parsing tolerates whitespace and rejects junk', () => {
  const id = 'a'.repeat(32);
  const secret = 'b'.repeat(64);
  assert.deepEqual(parseInvite(` WH1-${id}-\n${secret} `), { peerId: `td${id}`, secretHex: secret });
  assert.throws(() => parseInvite(`WH1-${id}-${secret.slice(1)}`));
  assert.throws(() => parseInvite('hello'));
});

test('terminalSession is granted only when terminal and terminalSession are both strictly true', () => {
  assert.deepEqual(parseGrants({ terminal: true, terminalSession: true }), { view: false, interact: false, terminal: true, terminalSession: true });
  for (const input of [
    { terminal: true },
    { terminal: true, terminalSession: false },
    { terminal: true, terminalSession: 'true' },
    { terminal: true, terminalSession: 1 },
    { terminal: 1, terminalSession: true },
    { terminalSession: true },
    { view: true, interact: true, terminalSession: true },
  ]) {
    const grants = parseGrants(input);
    assert.equal(Object.hasOwn(grants, 'terminalSession'), false, JSON.stringify(input));
  }
  assert.deepEqual(Object.keys(parseGrants(null)), ['view', 'interact', 'terminal']);
});

test('grantsReduced counts losing terminalSession as a reduction', () => {
  const terminal = { view: false, interact: false, terminal: true };
  const session = { ...terminal, terminalSession: true as const };
  assert.equal(grantsReduced(session, terminal), true);
  assert.equal(grantsReduced(session, parseGrants({ terminal: true, terminalSession: false })), true);
  assert.equal(grantsReduced(session, session), false);
  assert.equal(grantsReduced(terminal, session), false);
  assert.equal(grantsReduced(session, { ...session, view: true }), false);
});

test('isInviteCode accepts WH1 and canonical WH2 shapes only', () => {
  const wh1 = `WH1-${'a'.repeat(32)}-${'b'.repeat(64)}`;
  assert.equal(isInviteCode(wh1), true);
  assert.equal(isInviteCode(` ${wh1.toUpperCase().replace('WH1', 'wh1')}\n`), true);
  for (const good of ['WH2-AAAAAAAAAAAAAAAAAAAAAA', 'WH2-_-z9Zz09_-aBcDeFgHiJkw', ' WH2-abcdefghij\nklmnopqrstuQ ', 'wh2-AAAAAAAAAAAAAAAAAAAAAg']) {
    assert.equal(isInviteCode(good), true, good);
  }
  for (const bad of [
    '',
    'hello',
    `WH1-${'a'.repeat(31)}-${'b'.repeat(64)}`,
    'WH2-AAAAAAAAAAAAAAAAAAAAAB', // non-canonical trailing bits
    'WH2-AAAAAAAAAAAAAAAAAAAAAq', // case matters in the body
    'WH2-AAAAAAAAAAAAAAAAAAAAA',
    'WH2-AAAAAAAAAAAAAAAAAAAAAAA',
    'WH2-AAAAAAAAAAAAAAAAAAAAA=',
    'WH2-AAAAAAAAAAAAAAAAAAAA+A',
    'WH2-AAAAAAAAAAAAAAAAAAAAAA==',
    'WH3-AAAAAAAAAAAAAAAAAAAAAA',
  ]) {
    assert.equal(isInviteCode(bad), false, bad);
  }
  assert.equal(isInviteCode(undefined as unknown as string), false);
  assert.equal(shortInviteBody(' WH2-abcdefghij klmnopqrstuQ'), 'abcdefghijklmnopqrstuQ');
});

test('parseInvite stays WH1-only', () => {
  assert.throws(() => parseInvite('WH2-AAAAAAAAAAAAAAAAAAAAAA'));
});

const FP = Array.from({ length: 32 }, (_, i) => i.toString(16).padStart(2, '0')).join(':');

test('sdpFingerprint extracts the one sha-256 fingerprint', () => {
  const sdp = `v=0\r\na=fingerprint:sha-256 ${FP}\r\na=setup:actpass\r\n`;
  assert.equal(sdpFingerprint(sdp), FP.toUpperCase());
  assert.equal(sdpFingerprint(`v=0\na=fingerprint:sha-256 ${FP}\n`), FP.toUpperCase());
  assert.throws(() => sdpFingerprint('v=0\r\n'));
  assert.throws(() => sdpFingerprint(undefined));
});

test('sdpFingerprint rejects several fingerprint lines', () => {
  const other = FP.replace(/^00/, 'ff');
  assert.throws(() => sdpFingerprint(`a=fingerprint:sha-256 ${FP}\r\na=fingerprint:sha-256 ${other}\r\n`), /more than one/);
  // Even identical repeats, and a second line with another hash, are ambiguous.
  assert.throws(() => sdpFingerprint(`a=fingerprint:sha-256 ${FP}\r\na=fingerprint:sha-256 ${FP}\r\n`), /more than one/);
  assert.throws(() => sdpFingerprint(`a=fingerprint:sha-1 ${FP.slice(0, 59)}\r\na=fingerprint:sha-256 ${FP}\r\n`), /more than one/);
});

test('sdpFingerprint rejects malformed sha-256 fingerprints', () => {
  for (const bad of ['ab:CD:01', `${FP}:aa`, FP.replace(/:/g, ''), FP.replace(/^00/, '0g'), `${FP.slice(0, -2)}:`, `::${FP.slice(2)}`]) {
    assert.throws(() => sdpFingerprint(`a=fingerprint:sha-256 ${bad}\r\n`), /well-formed/, bad);
  }
  assert.throws(() => sdpFingerprint(`a=fingerprint:sha-1 ${FP}\r\n`), /well-formed/);
});

test('checkHello refuses other protocol versions', () => {
  assert.deepEqual(checkHello({ t: 'hello', v: PROTOCOL_VERSION, name: 'Sam', proof: 'p' }), { ok: true, name: 'Sam', proof: 'p' });
  for (const v of [PROTOCOL_VERSION + 1, 0, undefined, String(PROTOCOL_VERSION)]) {
    const result = checkHello({ t: 'hello', v, name: 'Sam', proof: 'p' });
    assert.equal(result.ok, false);
    assert.match((result as { reason: string }).reason, /versions/);
  }
  assert.equal(checkHello({ t: 'bye' }).ok, false);
});

test('large messages are framed and reassembled', () => {
  const big = { t: 'res' as const, id: 1, response: { ok: true as const, result: 'x'.repeat(FRAME_CHUNK * 2.5) } };
  const frames = frameMessage(big, 7);
  assert.equal(frames.length, 3);
  const reader = new FrameReader();
  assert.equal(reader.push(frames[0]), undefined);
  assert.equal(reader.push(frames[1]), undefined);
  assert.deepEqual(reader.push(frames[2]), big);
  assert.deepEqual(new FrameReader().push(frameMessage({ t: 'bye', reason: 'x' }, 1)[0]), { t: 'bye', reason: 'x' });
});

test('frame reader rejects out-of-order and oversized frames', () => {
  const frames = frameMessage({ t: 'bye', reason: 'y'.repeat(FRAME_CHUNK * 2) }, 3);
  assert.throws(() => new FrameReader().push(frames[1]));
  assert.throws(() => new FrameReader().push('p1:0:99999:x'));
  assert.throws(() => new FrameReader().push('zzz'));
});

test('unicode survives framing across real UTF-8 and every frame fits 64 KiB', () => {
  const encoder = new TextEncoder();
  const decoder = new TextDecoder('utf-8', { fatal: true });
  const texts = [
    `"${'😀'.repeat(40_000)}`, // odd offset puts pair boundaries on every old slice edge
    '漢'.repeat(FRAME_CHUNK), // a single UTF-16 chunk that used to be 180 KB on the wire
    `a${'é漢😀'.repeat(30_000)}\u{10FFFF}`,
    '\ud800 lone surrogate',
  ];
  for (const text of texts) {
    const message = { t: 'res' as const, id: 9, response: { ok: true as const, result: text } };
    const reader = new FrameReader();
    let out: unknown;
    for (const frame of frameMessage(message, 42)) {
      const wire = encoder.encode(frame);
      assert.ok(wire.length < 65_536, `frame is ${wire.length} bytes`);
      out = reader.push(decoder.decode(wire));
    }
    assert.deepEqual(out, message);
  }
});

test('frame reader bounds untrusted input', () => {
  const frames = frameMessage({ t: 'bye', reason: 'z'.repeat(FRAME_CHUNK * 2) }, 5);
  const other = frameMessage({ t: 'bye', reason: 'w'.repeat(FRAME_CHUNK * 2) }, 6);
  // Only one partial message may be pending: a second id or a whole message in between is rejected.
  let reader = new FrameReader();
  reader.push(frames[0]);
  assert.throws(() => reader.push(other[0]));
  reader = new FrameReader();
  reader.push(frames[0]);
  assert.throws(() => reader.push('m{}'));
  reader = new FrameReader();
  reader.push(frames[0]);
  assert.throws(() => reader.push(`p5:1:4:${'z'.repeat(10)}`)); // count changed mid-message
  assert.throws(() => new FrameReader().push(`m${'x'.repeat(FRAME_CHUNK * 2)}`));
  assert.throws(() => new FrameReader().push(`p1:0:2:${'x'.repeat(FRAME_CHUNK + 1)}`));
  assert.throws(() => new FrameReader().push('p1:0:2:'));
  assert.throws(() => new FrameReader().push('p1:0:1:{}'));
  assert.throws(() => new FrameReader().push('p99999999999999999999:0:2:x'));
  // Many tiny parts cannot exceed the reassembled size cap.
  reader = new FrameReader();
  const chunk = 'x'.repeat(FRAME_CHUNK);
  assert.throws(() => {
    for (let i = 0; i < 1_600; i++) reader.push(`p1:${i}:1600:${chunk}`);
  }, /too large/);
});

test('video negotiation keeps legacy requests and scopes targeted photos', () => {
  for (const action of ['beginVideo','clip']) {
    const wire = {op:'visual',action,...(action==='clip'?{seconds:3}:{})};
    assert.deepEqual(parseEngineRequest(wire),wire);
    assert.deepEqual(parseEngineRequest({...wire,avcSamples:true}),wire);
    assert.deepEqual(parseEngineRequest({...wire,format:'avc1'}),wire);
    const mp4 = {...wire,format:'mp4'};
    assert.deepEqual(parseEngineRequest(mp4),mp4);
    assert.deepEqual(parseEngineRequest({...mp4,avcSamples:true}),{...mp4,avcSamples:true});
  }
  const photo={op:'visual',action:'photo',windowId:'w-1'};
  assert.deepEqual(parseEngineRequest({...photo,savePhoto:true}),photo);
  for (const windowId of [1,'','w-1/w-2','w-1\n']) assert.throws(()=>parseEngineRequest({...photo,windowId}));
});
