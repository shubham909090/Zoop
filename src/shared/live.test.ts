import test from 'node:test';
import assert from 'node:assert/strict';
import { type Ask, type Frame, LookFar, LookHost, type LookMessage, reason } from './live';
import type { WatchMessage } from './watch';

const ask: Ask = { fit: [800, 600], budget: 90_000 };
const frame: Frame = { n: 1, ms: 4, w: 800, h: 600, tiles: [] };

test('the live screen: one answer for each look, and only known reasons', async () => {
  const host = new LookHost(async () => ({ ...frame }));
  assert.deepEqual(await host.answer({ t: 'look', id: 7, ask }), { t: 'looked', id: 7, frame });
  for (const bad of [{ t: 'look', id: 1 }, { t: 'look', id: 'x', ask }, { t: 'watch', id: 1, ask }]) assert.equal(await host.answer(bad), undefined);
  const said = async (text: string) => new LookHost(async () => Promise.reject(Error(text))).answer({ t: 'look', id: 1, ask });
  assert.deepEqual(await said('The person said no. (DECLINED)'), { t: 'looked', id: 1, error: '(DECLINED)' });
  assert.deepEqual(await said('/Users/someone/private (OTHER)'), { t: 'looked', id: 1, error: '(WAIT)' });
  assert.equal(reason('no code here'), '');
});

test('the live screen: sound only when it was asked for and is sound', async () => {
  const host = (pcm: string) => new LookHost(async () => ({ ...frame }), undefined, async () => ({ sound: true, pcm }));
  const got = async (pcm: string, listen?: true) => {
    const m = await host(pcm).answer({ t: 'look', id: 1, ask: { ...ask, listen } });
    return (m as { frame: Frame }).frame;
  };
  assert.deepEqual(await got('AAAAAA=='), { ...frame, sound: true });
  assert.deepEqual(await got('AAAAAA==', true), { ...frame, sound: true, pcm: 'AAAAAA==' });
  assert.deepEqual(await got('////!!!!', true), { ...frame, sound: true });
});

test('the live screen: too many looks at once wait', async () => {
  let finish!: () => void;
  const gate = new Promise<void>((resolve) => (finish = resolve));
  const host = new LookHost(async () => gate.then(() => ({ ...frame })));
  const four = [1, 2, 3, 4].map((id) => host.answer({ t: 'look', id, ask }));
  assert.deepEqual(await host.answer({ t: 'look', id: 5, ask }), { t: 'looked', id: 5, error: '(WAIT)' });
  finish();
  assert.equal((await Promise.all(four)).length, 4);
});

test('the live screen: answers find their question, and a lost connection says so', async () => {
  const sent: Array<LookMessage | WatchMessage> = [];
  const far = new LookFar();
  await assert.rejects(far.look(ask), /NO_SESSION/);
  far.connect((m) => sent.push(m), true, false);
  const [one, two] = [far.look(ask), far.look(ask)];
  await Promise.resolve();
  const ids = sent.map((m) => m.id);
  far.receive({ t: 'looked', id: ids[1], frame: { ...frame, n: 2 } });
  far.receive({ t: 'looked', id: 99, frame });
  far.receive({ t: 'looked', id: ids[0], error: '(ASKING)' });
  assert.equal((await two).n, 2);
  await assert.rejects(one, /ASKING/);
  const last = far.look(ask);
  far.disconnect();
  await assert.rejects(last, /CONNECTION_LOST/);
});

test('the live screen: an older Zoop sends whole pictures', async () => {
  const far = new LookFar();
  // The smallest picture that counts as one: its head says 640 x 400.
  const head = [0xff, 0xd8, 0xff, 0xc0, 0, 17, 8, 1, 144, 2, 128, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1, 0xff, 0xda, 0, 2, 0xff, 0xd9];
  const jpeg = Buffer.from(head).toString('base64');
  far.connect((m) => queueMicrotask(() => far.receive({ t: 'watched', id: m.id, jpeg })), false, false);
  const got = await far.look(ask);
  assert.equal(got.whole, jpeg);
  assert.equal(got.first, true);
  far.connect((m) => queueMicrotask(() => far.receive({ t: 'watched', id: m.id, error: 'off' })), false, false);
  await assert.rejects(far.look(ask), /SCREEN_OFF/);
});
