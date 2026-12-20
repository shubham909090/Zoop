import test from 'node:test';
import assert from 'node:assert/strict';
import { HostSession } from './hostSession';
import { AgentWorkspace } from '../agent/workspace';
import { parseCliArgs } from '../agent/cli';
import { TOOLS } from '../agent/tools';

const first = { op: 'click', name: 'File', windowId: 'w-a' };
const step = { op: 'click', name: 'Save', app: 'Demo', title: 'Dialog' };
function setup(options: Record<string, unknown> = {}, delivery = 'delivered_verified') {
  const inputs: unknown[] = [];
  let seq = 0;
  const session = new HostSession({
    onActivity() {},
    createEngine: () => ({
      close() {},
      async run(r: any) {
        if (r.op === 'windows')
          return {
            ok: true,
            windows: inputs.length === 1 ? [{ windowId: 'w-b', app: 'Demo', title: 'Dialog' }] : [],
          };
        if (r.op === 'snapshot') {
          const id = 'snap' + ++seq;
          return {
            ok: true,
            snapshotId: id,
            windowId: r.windowId,
            app: 'Demo',
            title: r.windowId === 'w-a' ? 'Editor' : 'Dialog',
            complete: true,
            controls: [
              { ref: '@' + id + ':e1', role: 'button', name: inputs.length ? 'Save' : 'File', value: 'clean' },
            ],
            ...options,
          };
        }
        inputs.push(r);
        return { ok: true, delivery };
      },
    }),
  });
  session.start('demo', { interact: true, view: true });
  const flow = async (...steps: unknown[]) => {
    const r = await session.handle({ op: 'flow', steps });
    if (!r.ok) throw Error(r.error);
    return r.result as Record<string, unknown>;
  };
  return { inputs, session, flow };
}
test('one flow crosses a fresh dialog and proves closure without replaying input', async () => {
  const { flow, inputs } = setup();
  const steps = [first, step, { op: 'waitFor', app: 'Demo', title: 'Dialog', gone: true }];
  const r = await flow(...steps);
  assert.equal(r.completed, 3);
  assert.deepEqual(inputs, [
    { op: 'click', ref: '@snap1:e1' },
    { op: 'click', ref: '@snap2:e1' },
  ]);
  assert.deepEqual(
    parseCliArgs(['flow', JSON.stringify(steps)]),
    TOOLS.find((t) => t.name === 'remote_flow')!.toRequest({ steps }),
  );
});
test('preflight, scope and ambiguity stop before delivery', async () => {
  for (const overrides of [
    { complete: false },
    { identityUnproven: true },
    { ownerInputRequired: true },
    { omittedControls: 5 },
    {
      controls: [
        { name: 'File', ref: '@abc:e1' },
        { name: 'File', ref: '@abc:e2' },
      ],
    },
  ]) {
    const { inputs, flow } = setup(overrides);
    assert.equal((await flow(first)).ok, false);
    assert.equal(inputs.length, 0);
  }
  const { inputs, flow } = setup();
  await assert.rejects(flow(first, { op: 'terminal', command: 'ignored' }));
  await assert.rejects(flow(...Array(13).fill(first)));
  await assert.rejects(flow({ ...first, timeoutMs: 5000 }));
  await assert.rejects(flow({ ...first, menu: true }), /menu steps/);
  for (const expect of [{ value: 'dirty' }, { app: 'Other' }, { title: 'Other' }]) {
    const r = await flow({ ...first, expect });
    assert.equal(r.step, 1);
    assert.ok(r.snapshot);
  }
  assert.equal(inputs.length, 0);
});
test('one uncertain delivery stops all later actions and returns the step', async () => {
  const { inputs, flow } = setup({}, 'delivery_uncertain');
  const r = await flow(first, step);
  assert.equal(r.ok, false);
  assert.equal(r.step, 1);
  assert.equal(inputs.length, 1);
});
test('handoff cancels a wait and subsequent inputs', async () => {
  const { inputs, flow, session } = setup();
  const r = flow({ op: 'waitFor', windowId: 'w-a', name: 'Wait', timeoutMs: 3000 }, first);
  await new Promise((resolve) => setTimeout(resolve, 10));
  session.takeControl(true);
  session.takeControl(false);
  await assert.rejects(r, /interrupted/);
  assert.equal(inputs.length, 0);
});
test('a dynamic window needs exclusive scope, even before the first click', async () => {
  const w = new AgentWorkspace();
  const send = async () => assert.fail('should not dispatch');
  await w.run(
    { kind: 'engine', request: { op: 'team', team: 'claim', agent: 'editor', resources: ['w-b'] } },
    send,
  );
  await assert.rejects(
    w.run({ kind: 'engine', request: { op: 'flow', agent: 'other', steps: [first, step] } }, send),
    /RESOURCE_BUSY/,
  );
});
test('disappearing windows after a click are checked against inventory', async () => {
  for (const gone of [false, true]) {
    let clicked = false;
    const h = new HostSession({
      onActivity() {},
      createEngine: () => ({
        close() {},
        async run(r: any) {
          if (r.op === 'click') {
            clicked = true;
            return { ok: true };
          }
          if (r.op === 'windows') return { ok: true, windows: [] };
          if (clicked) return { ok: false, error: { code: 'WINDOW_NOT_AVAILABLE', message: 'Closed' } };
          return { ok: true, windowId: 'w-a', complete: true, controls: [{ name: 'File', ref: '@abc:e1' }] };
        },
      }),
    });
    h.start('demo', { interact: true });
    const r = await h.handle({
      op: 'flow',
      steps: gone ? [first, { ...first, op: 'waitFor', gone: true }] : [first],
    });
    assert.ok(r.ok);
    assert.equal((r.result as any).delta.windowClosed, true);
    assert.ok(clicked);
  }
});
