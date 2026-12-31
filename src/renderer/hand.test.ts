import assert from 'node:assert/strict';
import test from 'node:test';
import { type Act, type Answer, type Press, Hand, chord, held } from './hand';

const press = (key: string, how: Partial<Press> = {}): Press => ({
  key, code: /^[a-z]$/i.test(key) ? `Key${key.toUpperCase()}` : '', ctrlKey: false, metaKey: false, altKey: false, shiftKey: false, ...how,
});
const [mac, win] = ['darwin', 'win32'];

test('shortcuts are the ones the other computer knows', () => {
  const save = press('s', { metaKey: true });
  assert.equal(chord(save, mac, mac), 'cmd+s');
  assert.equal(chord(save, mac, win), 'ctrl+s');
  assert.equal(chord(press('s', { ctrlKey: true }), win, mac), 'cmd+s');
  assert.equal(chord(press('c', { ctrlKey: true }), mac, win), 'ctrl+c');
  assert.equal(chord(press('Z', { metaKey: true, shiftKey: true }), mac, win), 'ctrl+shift+z');
  assert.equal(chord(press('e', { metaKey: true }), win, win), 'win+e');
  assert.equal(chord(press('Enter'), mac, win), 'return');
  assert.equal(chord(press('Tab', { shiftKey: true }), win, mac), 'shift+tab');
  assert.equal(chord(press('F5'), mac, win), 'f5');
  assert.equal(chord(press('f', { altKey: true }), win, win), 'alt+f');
  assert.equal(chord(press('с', { code: 'KeyC', ctrlKey: true }), win, win), 'ctrl+c');
  assert.equal(chord(press('+', { metaKey: true, shiftKey: true }), mac, win), 'ctrl+shift+=');
});
test('a key that writes is left to the text box', () => {
  assert.equal(chord(press('a'), mac, win), undefined);
  assert.equal(chord(press(' ', { code: 'Space' }), mac, win), undefined);
  assert.equal(chord(press('é'), win, mac), undefined);
  assert.equal(chord(press('Dead', { altKey: true }), mac, win), undefined);
  assert.equal(chord(press('@', { altKey: true, code: 'KeyL' }), mac, win), undefined);
  assert.equal(chord(press('@', { ctrlKey: true, altKey: true, getModifierState: (k) => k === 'AltGraph' }), win, mac), undefined);
  assert.equal(chord(press('Enter', { isComposing: true }), mac, win), undefined);
  assert.equal(chord(press('Shift', { shiftKey: true }), mac, win), undefined);
  assert.equal(chord(press('Meta', { metaKey: true }), mac, win), undefined);
});
test('what is held during a click', () => {
  assert.equal(held(press('', { metaKey: true }), mac, win), 2);
  assert.equal(held(press('', { ctrlKey: true, shiftKey: true }), win, mac), 9);
  assert.equal(held(press('', { altKey: true }), mac, mac), 4);
});

const soon = (ms = 0) => new Promise((resolve) => setTimeout(resolve, ms));
test('everything goes in order, and only idle moves are left out', async () => {
  const sent: Array<{ run: number; n: number; do: Act[]; end?: true }> = [];
  const answers: Array<(a: Answer) => void> = [];
  const hand = new Hand(
    (m) => {
      sent.push(m);
      return m.n ? new Promise((resolve) => answers.push(resolve)) : Promise.resolve({ platform: win });
    },
    (e) => assert.fail(String(e)),
  );
  hand.add(['m', 0, 0]);
  assert.equal(sent.length, 0);
  assert.equal(await hand.start(), win);
  hand.add(['m', 0.1, 0.1], ['m', 0.2, 0.2], ['d', 0.2, 0.2, 0, 1, 0]);
  assert.deepEqual(sent[1].do, [['m', 0.2, 0.2], ['d', 0.2, 0.2, 0, 1, 0]]);
  hand.add(['m', 0.3, 0.3], ['m', 0.4, 0.4], ['u', 0.4, 0.4, 0, 1, 0]);
  assert.equal(sent[2].do.length, 3); // The way of a drag counts.
  hand.add(['k', 'return']);
  hand.add(['k', 'tab']);
  // The line is full: what comes now waits, letters as one text.
  hand.add(['t', 'a']);
  hand.add(['t', 'b'], ['w', 0, 0, 0, 10, 0], ['w', 0, 0, 0, 20, 0]);
  assert.equal(sent.length, 5);
  answers[0]({});
  await soon();
  assert.deepEqual(sent[5].do, [['t', 'ab'], ['w', 0, 0, 0, 30, 0]]);
  assert.deepEqual(sent.map((m) => m.n), [0, 1, 2, 3, 4, 5]);
  hand.stop();
  // What is held there comes up at once.
  assert.equal(sent[6].end, true);
  assert.equal(sent[6].run, sent[0].run);
  hand.add(['t', 'c']);
  assert.equal(sent.length, 7);
});
test('an older Zoop there does not know this, and an error does not stop the rest', async () => {
  const old = new Hand(async () => ({}), (e) => assert.fail(String(e)));
  await assert.rejects(old.start(), /UPDATE_NEEDED/);
  assert.equal(old.on, false);
  const errors: unknown[] = [];
  const hand = new Hand(async (m) => (m.n === 1 ? Promise.reject(Error('no')) : { platform: mac }), (e) => errors.push(e));
  await hand.start();
  hand.add(['k', 'tab']);
  await soon();
  assert.equal(errors.length, 1);
  assert.equal(hand.on, true);
  hand.stop();
});
