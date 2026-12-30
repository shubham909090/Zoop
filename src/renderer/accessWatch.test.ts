import assert from 'node:assert/strict';
import test from 'node:test';
import { AccessWatch, type AxReading, axRow } from './accessWatch';

function harness() {
  const timers = new Map<number, () => void>();
  let nextId = 1;
  const answers: Array<(value: boolean) => void> = [];
  const failures: Array<(error: Error) => void> = [];
  const seen: AxReading[] = [];
  let reads = 0;
  const watch = new AccessWatch({
    read: () =>
      new Promise<boolean>((resolve, reject) => {
        reads++;
        answers.push(resolve);
        failures.push(reject);
      }),
    onChange: (reading) => seen.push(reading),
    setTimer: (fn) => {
      const id = nextId++;
      timers.set(id, fn);
      return id;
    },
    clearTimer: (id) => timers.delete(id as number),
  });
  const tick = async () => {
    const pending = [...timers.values()];
    timers.clear();
    for (const fn of pending) fn();
    await flush();
  };
  return { watch, timers, answers, failures, seen, reads: () => reads, tick };
}

const flush = () => new Promise((resolve) => setImmediate(resolve));

test('reads at once, then polls, and reports grant and revocation', async () => {
  const h = harness();
  assert.equal(h.watch.current, 'checking');
  h.watch.start();
  assert.equal(h.reads(), 1);
  h.answers.shift()!(false);
  await flush();
  assert.deepEqual(h.seen, ['off']);
  assert.equal(h.timers.size, 1);
  await h.tick();
  h.answers.shift()!(true);
  await flush();
  await h.tick();
  h.answers.shift()!(false);
  await flush();
  assert.deepEqual(h.seen, ['off', 'on', 'off']);
});

test('unchanged readings do not notify', async () => {
  const h = harness();
  h.watch.start();
  h.answers.shift()!(true);
  await flush();
  await h.tick();
  h.answers.shift()!(true);
  await flush();
  assert.deepEqual(h.seen, ['on']);
});

test('answers after stop are ignored and no timer is left behind', async () => {
  const h = harness();
  h.watch.start();
  h.watch.stop();
  h.answers.shift()!(true);
  await flush();
  assert.deepEqual(h.seen, []);
  assert.equal(h.timers.size, 0);
  assert.equal(h.watch.active, false);
});

test('a newer check wins over an older answer that arrives late', async () => {
  const h = harness();
  h.watch.start();
  void h.watch.check();
  const [stale, fresh] = h.answers.splice(0);
  fresh(false);
  await flush();
  stale(true);
  await flush();
  assert.deepEqual(h.seen, ['off']);
  assert.equal(h.timers.size, 1);
});

test('check does nothing while stopped; start twice reads once', async () => {
  const h = harness();
  await h.watch.check();
  assert.equal(h.reads(), 0);
  h.watch.start();
  h.watch.start();
  assert.equal(h.reads(), 1);
});

test('a failed reading never shows as on', async () => {
  const h = harness();
  h.watch.start();
  h.answers.shift()!(true);
  await flush();
  await h.tick();
  h.failures[1](new Error('ipc gone'));
  await flush();
  assert.deepEqual(h.seen, ['on', 'checking']);
});

test('row copy: success only when on, recovery only after asking', () => {
  assert.deepEqual(axRow('checking', true), { tone: 'checking', text: 'Checking app control…', open: false, relaunch: false });
  assert.deepEqual(axRow('off', false), { tone: 'off', text: 'App control is off', open: true, relaunch: false });
  assert.deepEqual(axRow('off', true), { tone: 'off', text: 'App control is off', open: true, relaunch: true });
  assert.deepEqual(axRow('some', true), { tone: 'off', text: 'Only some apps are allowed', open: true, relaunch: false });
  assert.deepEqual(axRow('on', true), { tone: 'on', text: 'App control is on', open: false, relaunch: false });
});
