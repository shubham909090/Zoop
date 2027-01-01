import assert from 'node:assert/strict';
import { test } from 'node:test';
import { type EngineRequest, parseEngineRequest } from '../shared/protocol';
import { parseCliArgs } from './cli';
import { TOOLS } from './tools';
import { createMcpHandler } from './mcpServer';
import { AgentWorkspace, WORKSPACE_LIMITS, WorkspaceError } from './workspace';

/** What the real helper send throws for an engine failure (src/main/hostSession.ts engineFailure + main.ts). */
const engineError = (message: string, code: string) => new Error(`${message} (${code})`);
/** Runs and expects a WorkspaceError; returns its detail (the JSON in its message). */
async function refused(promise: Promise<unknown>): Promise<any> {
  const error = await promise.then(() => assert.fail('expected an error'), (e: unknown) => e);
  assert.ok(error instanceof WorkspaceError, String(error));
  assert.deepEqual(JSON.parse(error.message), error.detail);
  return error.detail;
}

const WINDOWS = [
  { windowId: 'w1', app: 'Mail', title: 'Inbox', pid: 10 },
  { windowId: 'w2', app: 'Mail', title: 'New Message', pid: 10 },
  { windowId: 'w3', app: 'Notes', title: 'Groceries', pid: 11 },
];
const controls = (windowId: string, snap: string) => [
  { ref: `@${snap}:e1`, role: 'button', name: 'Send', depth: 2 },
  { role: 'text', name: `Body of ${windowId}`, depth: 3 },
  { ref: `@${snap}:e2`, role: 'textfield', name: 'Subject', value: 'Hi', depth: 2 },
];

/** A fake host: records every engine request and answers like the engine would. */
function fakeHost(overrides: Partial<Record<EngineRequest['op'], (r: any) => unknown>> = {}) {
  const sent: EngineRequest[] = [];
  let seq = 0;
  const send = async (request: EngineRequest) => {
    sent.push(request);
    const custom = overrides[request.op];
    if (custom) return custom(request);
    switch (request.op) {
      case 'windows':
        return { ok: true, windows: WINDOWS, hiddenWindows: 0 };
      case 'snapshot': {
        const snap = `snap${++seq}`;
        return { ok: true, windowId: request.windowId, title: 't', app: 'a', snapshotId: snap, complete: true, controls: controls(request.windowId, snap) };
      }
      default:
        return { ok: true, ref: (request as { ref?: string }).ref };
    }
  };
  return { sent, send };
}
const engine = (request: Record<string, unknown>) => ({ kind: 'engine' as const, request });

test('plain requests pass through unchanged', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost();
  await ws.run(engine({ op: 'windows' }), send);
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  await ws.run(engine({ op: 'click', ref: '@snap1:e1' }), send);
  assert.deepEqual(sent, [{ op: 'windows' }, { op: 'snapshot', windowId: 'w1' }, { op: 'click', ref: '@snap1:e1' }]);
});

test('windows filter and group by app', async () => {
  const ws = new AgentWorkspace();
  const { send } = fakeHost();
  const filtered = (await ws.run(engine({ op: 'windows', app: 'mail', title: 'new' }), send)) as any;
  assert.deepEqual(filtered.windows.map((w: any) => w.windowId), ['w2']);
  assert.equal(filtered.total, 3);
  const grouped = (await ws.run(engine({ op: 'windows', group: true }), send)) as any;
  assert.equal(grouped.windows, undefined);
  assert.deepEqual(grouped.apps.map((a: any) => [a.app, a.windows.length]), [['Mail', 2], ['Notes', 1]]);
});

test('snapshot by unique app/title, ambiguity lists candidates without reading', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost();
  const one = (await ws.run(engine({ op: 'snapshot', app: 'notes' }), send)) as any;
  assert.equal(one.windowId, 'w3');
  sent.length = 0;
  const many = await refused(ws.run(engine({ op: 'snapshot', app: 'Mail' }), send));
  assert.equal(many.error.code, 'AMBIGUOUS_WINDOW');
  assert.deepEqual(many.candidates.map((c: any) => c.windowId), ['w1', 'w2']);
  assert.deepEqual(sent, [{ op: 'windows' }], 'no snapshot when ambiguous');
  const none = await refused(ws.run(engine({ op: 'snapshot', title: 'zzz' }), send));
  assert.equal(none.error.code, 'NO_MATCHING_WINDOW');
  assert.deepEqual(none.apps, ['Mail', 'Notes']);
  await assert.rejects(ws.run(engine({ op: 'snapshot', windowId: 'w1', app: 'Mail' }), send), /exactly one/);
});

test('filters keep valid refs and drop depth', async () => {
  const ws = new AgentWorkspace();
  const { send } = fakeHost();
  const r = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', interactive: true, role: 'BUTTON' }), send)) as any;
  assert.deepEqual(r.controls, [{ ref: '@snap1:e1', role: 'button', name: 'Send' }]);
  assert.equal(r.totalControls, 3);
  const q = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', query: 'hi' }), send)) as any;
  assert.deepEqual(q.controls.map((c: any) => c.ref), ['@snap2:e2']);
});

test('limit keeps the first controls and counts the rest', async () => {
  const ws = new AgentWorkspace();
  const { send } = fakeHost();
  const r = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', limit: 2 }), send)) as any;
  assert.deepEqual(r.controls.map((c: any) => c.name), ['Send', 'Body of w1']);
  assert.equal(r.moreControls, 1);
  await assert.rejects(ws.run(engine({ op: 'snapshot', windowId: 'w1', limit: 0 }), send), /limit/);
});

test('waitSeconds reads until the text shows, and only reads', async () => {
  const ws = new AgentWorkspace();
  let reads = 0;
  const { sent, send } = fakeHost({ snapshot: (r: any) => ({ ok: true, windowId: r.windowId, snapshotId: `w${++reads}`, complete: true,
    controls: reads < 2 ? [{ role: 'text', name: 'Deploying' }] : [{ role: 'text', name: 'Success' }] }) });
  const r = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', query: 'success', waitSeconds: 5 }), send)) as any;
  assert.equal(r.found, true);
  assert.deepEqual(sent.map(s => s.op), ['snapshot', 'snapshot']);
  await assert.rejects(ws.run(engine({ op: 'snapshot', windowId: 'w1', waitSeconds: 5 }), send), /query/);
  const never = await refused(ws.run(engine({ op: 'snapshot', windowId: 'w1', query: 'nope', waitSeconds: 1 }), send));
  assert.equal(never.error.code, 'NOT_FOUND');
});

test('a wait stops for private input, keeps no misses, and limit never triggers a photo', async () => {
  const ws = new AgentWorkspace();
  const { send } = fakeHost({ snapshot: (r: any) => ({ ok: true, windowId: r.windowId, snapshotId: `p${Math.random()}`.replace('.', ''), complete: true, controls: [], ownerInputRequired: true }) });
  const r = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', query: 'Dashboard', waitSeconds: 30 }), send)) as any;
  assert.equal(r.found, false);
  assert.equal(r.ownerInputRequired, true);
  await assert.rejects(ws.run(engine({ op: 'snapshot', windowId: 'w1', limit: 1, visualFallback: true }), send, async () => ({})), /limit/);
  const quiet = new AgentWorkspace();
  const empty = fakeHost({ snapshot: (r: any) => ({ ok: true, windowId: r.windowId, snapshotId: `m${Math.random()}`.replace('.', ''), complete: true, controls: [] }) });
  await refused(quiet.run(engine({ op: 'snapshot', windowId: 'w1', query: 'x', waitSeconds: 1 }), empty.send));
  assert.equal((quiet as any).snapshotWindows.size, 0);
});

test('a Chrome profile name finds its window', async () => {
  const ws = new AgentWorkspace();
  const { send } = fakeHost({ windows: () => ({ ok: true, windows: [
    { windowId: 'w7', app: 'Google Chrome', title: 'Coolify', profile: 'GONE', pid: 9 },
    { windowId: 'w8', app: 'Google Chrome', title: 'Coolify', profile: 'Shubham', pid: 9 }] }) });
  const r = (await ws.run(engine({ op: 'windows', app: 'chrome', title: 'gone' }), send)) as any;
  assert.deepEqual(r.windows.map((w: any) => w.windowId), ['w7']);
  const many = await refused(ws.run(engine({ op: 'snapshot', app: 'chrome' }), send));
  assert.deepEqual(many.candidates.map((c: any) => c.profile), ['GONE', 'Shubham']);
});

test('several explicit windows in one call, per-window errors, bounded', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost({
    snapshot: (r) => {
      if (r.windowId === 'bad') throw engineError('The window closed.', 'WINDOW_NOT_FOUND');
      return { ok: true, windowId: r.windowId, snapshotId: `s_${r.windowId}`, controls: [] };
    },
  });
  const r = (await ws.run(engine({ op: 'snapshot', windowIds: ['w1', 'bad', 'w1', 'w3'] }), send)) as any;
  assert.deepEqual(r.snapshots.map((s: any) => [s.windowId, s.ok]), [['w1', true], ['bad', false], ['w3', true]]);
  assert.equal(sent.length, 3);
  const tooMany = Array.from({ length: WORKSPACE_LIMITS.windowIds + 1 }, (_, i) => `w${i}`);
  await assert.rejects(ws.run(engine({ op: 'snapshot', windowIds: tooMany }), send), /1 to 5/);
});

test('large snapshots are trimmed to the response budget', async () => {
  const ws = new AgentWorkspace();
  const big = Array.from({ length: 600 }, (_, i) => ({ ref: `@s1234:e${i}`, role: 'text', name: 'x'.repeat(300), value: 'y'.repeat(300), depth: 1 }));
  const { send } = fakeHost({ snapshot: (r) => ({ ok: true, windowId: r.windowId, snapshotId: 's1234', controls: big }) });
  const ids = ['a', 'b', 'c', 'd', 'e'];
  const r = (await ws.run(engine({ op: 'snapshot', windowIds: ids }), send)) as any;
  assert.ok(JSON.stringify(r).length < 1024 * 1024 * 0.95);
  assert.ok(r.snapshots[0].truncatedControls > 0);
});

test('click with verify: delivered, fresh snapshot of the same window, expect', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost();
  await ws.run(engine({ op: 'snapshot', windowId: 'w2' }), send);
  const r = (await ws.run(engine({ op: 'click', ref: '@snap1:e1', expect: 'body of w2', interactive: true }), send)) as any;
  assert.equal(r.delivered, true);
  assert.equal(r.verified, true, 'expect is checked against the unfiltered snapshot');
  assert.match(r.next, /not that this action caused it/);
  assert.equal(r.snapshot.windowId, 'w2');
  assert.ok(r.snapshot.controls.every((c: any) => c.ref));
  assert.deepEqual(sent.slice(1), [{ op: 'click', ref: '@snap1:e1' }, { op: 'snapshot', windowId: 'w2' }]);
  const noExpect = (await ws.run(engine({ op: 'setValue', ref: '@snap2:e2', text: 'x', verify: true }), send)) as any;
  assert.equal(noExpect.verified, null);
});

test('verify refuses before acting when the window is unknown', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost();
  const r = await refused(ws.run(engine({ op: 'click', ref: '@nope1:e1', verify: true }), send));
  assert.equal(r.error.code, 'VERIFY_WINDOW_UNKNOWN');
  assert.equal(sent.length, 0);
  await assert.rejects(ws.run(engine({ op: 'click', ref: '@nope1:e1', interactive: true }), send), /verify/);
});

test('legacy { ok: false } action results: not-sent and unknown, never retried', async () => {
  const ws = new AgentWorkspace();
  let clicks = 0;
  let answer: unknown = { ok: false, error: { code: 'ACTION_FAILED', message: 'x', retry: 'unsafe' } };
  const { sent, send } = fakeHost({ click: () => (clicks++, answer) });
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  const unknown = await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', verify: true }), send));
  assert.equal(unknown.delivered, 'unknown');
  assert.equal(unknown.snapshot.ok, true);
  answer = { ok: false, error: { code: 'STALE_REF', message: 'stale' } };
  const stale = await refused(ws.run(engine({ op: 'click', ref: '@snap2:e1', verify: true }), send));
  assert.equal(stale.delivered, false);
  assert.equal(stale.snapshot, undefined);
  assert.equal(clicks, 2);
  assert.equal(sent.filter((r) => r.op === 'snapshot').length, 2);
});

test('thrown engine failures: stale is not sent, a coded action failure is unknown and read once', async () => {
  const ws = new AgentWorkspace();
  let fail = engineError('That ref is not from the current snapshot of its window.', 'STALE_REF');
  const { sent, send } = fakeHost({
    click: () => {
      throw fail;
    },
  });
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  const stale = await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', expect: 'x' }), send));
  assert.equal(stale.delivered, false);
  assert.equal(stale.error.code, 'STALE_REF');
  assert.equal(stale.snapshot, undefined);
  assert.equal(sent.length, 2, 'no snapshot after a not-sent action');

  fail = engineError('The press failed.', 'ACTION_FAILED');
  const unknown = await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', expect: 'Body of w1' }), send));
  assert.equal(unknown.delivered, 'unknown');
  assert.equal(unknown.verified, null, 'never verified after a failed action');
  assert.equal(unknown.snapshot.windowId, 'w1');
  assert.match(unknown.next, /Do not repeat/);
  assert.deepEqual(sent.slice(2).map((r) => r.op), ['click', 'snapshot'], 'one action, one read, no retry');
});

test('connection-level action failures are never followed by a read or retry', async () => {
  const ws = new AgentWorkspace();
  let fail = new Error('The remote computer did not answer in time.');
  const { sent, send } = fakeHost({
    click: () => {
      throw fail;
    },
  });
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  const timeout = await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', verify: true }), send));
  assert.equal(timeout.delivered, 'unknown');
  assert.equal(timeout.snapshot, undefined);
  assert.match(timeout.next, /remote_session/);

  fail = new Error('The person you are helping has not allowed "interact".');
  const denied = await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', verify: true }), send));
  assert.equal(denied.delivered, false);

  // The host says when a step that ran out of time was not even begun, and only then.
  fail = new Error('Step 1 failed after 0 completed. Do not replay. The page did not answer. Nothing was sent (TIMEOUT)');
  assert.equal((await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', verify: true }), send))).delivered, false);
  fail = new Error('Step 2 failed after 1 completed. Do not replay. Access paused or ended. Nothing was sent.');
  assert.equal((await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', verify: true }), send))).delivered, 'unknown');

  fail = new Error('The person you are helping changed permissions while this was running; it was stopped.');
  const revoked = await refused(ws.run(engine({ op: 'click', ref: '@snap1:e1', verify: true }), send));
  assert.equal(revoked.delivered, 'unknown');
  assert.equal(revoked.snapshot, undefined);
  assert.deepEqual(sent.map((r) => r.op), ['snapshot', 'click', 'click', 'click', 'click', 'click']);
});

test('disconnect during an action: rejected like main.ts (pending failed, then reset), nothing read', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost({
    click: () => {
      ws.reset();
      throw new Error('The connection was interrupted. Pairkite stopped this request; it may not have finished on the other computer.');
    },
  });
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  await assert.rejects(ws.run(engine({ op: 'click', ref: '@snap1:e1', verify: true }), send), /session changed.*unknown outcome/is);
  assert.deepEqual(sent.map((r) => r.op), ['snapshot', 'click']);
});

test('a pause during the last window of a multi-read drops the earlier results', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost({
    snapshot: (r) => {
      if (r.windowId === 'w3') {
        ws.reset();
        throw new Error('The connection was interrupted. Pairkite stopped this request.');
      }
      return { ok: true, windowId: r.windowId, snapshotId: `s_${r.windowId}`, controls: [{ role: 'text', name: 'secret' }] };
    },
  });
  const error = await ws.run(engine({ op: 'snapshot', windowIds: ['w1', 'w2', 'w3'] }), send).then(() => assert.fail('resolved'), (e: Error) => e);
  assert.match(error.message, /session changed/i);
  assert.doesNotMatch(error.message, /secret|w1/);
  assert.equal(sent.length, 3);
});

test('a connection-level error stops a multi-read; per-window engine errors do not', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost({
    snapshot: (r) => {
      if (r.windowId === 'gone') throw engineError('No such window.', 'WINDOW_NOT_FOUND');
      if (r.windowId === 'slow') throw new Error('The remote computer did not answer in time.');
      return { ok: true, windowId: r.windowId, snapshotId: `s_${r.windowId}`, controls: [] };
    },
  });
  const r = (await ws.run(engine({ op: 'snapshot', windowIds: ['w1', 'gone', 'slow', 'w3'] }), send)) as any;
  assert.deepEqual(r.snapshots.map((s: any) => s.ok === true || s.error.code), [true, 'WINDOW_NOT_FOUND', 'REQUEST_FAILED', 'NOT_READ']);
  assert.deepEqual(sent.map((x: any) => x.windowId), ['w1', 'gone', 'slow']);
  assert.match(r.next, /remote_session/);
});

test('MCP marks structured refusals as errors and keeps their details', async () => {
  const ws = new AgentWorkspace();
  const { send } = fakeHost();
  const handle = createMcpHandler((request) => ws.run(request, send), '0');
  const call = async (name: string, args: object) =>
    ((await handle({ jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } })) as any).result;
  const ambiguous = await call('remote_snapshot', { app: 'Mail' });
  assert.equal(ambiguous.isError, true);
  const detail = JSON.parse(ambiguous.content[0].text);
  assert.equal(detail.error.code, 'AMBIGUOUS_WINDOW');
  assert.deepEqual(detail.candidates.map((c: any) => c.windowId), ['w1', 'w2']);
  const unknownWindow = await call('remote_click', { ref: '@zz123:e1', verify: true });
  assert.equal(unknownWindow.isError, true);
  assert.equal(JSON.parse(unknownWindow.content[0].text).error.code, 'VERIFY_WINDOW_UNKNOWN');
  const fine = await call('remote_snapshot', { app: 'Notes' });
  assert.equal(fine.isError, false);
});

test('delivered and expect make no claim of cause; a failed check snapshot leaves verified null', async () => {
  const ws = new AgentWorkspace();
  let snaps = 0;
  const { send } = fakeHost({
    snapshot: (r) => {
      if (++snaps > 1) throw new Error('The remote computer did not answer in time.');
      return { ok: true, windowId: r.windowId, snapshotId: 'sa1', controls: [{ ref: '@sa1:e1', role: 'button', name: 'Go' }] };
    },
  });
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  const r = (await ws.run(engine({ op: 'click', ref: '@sa1:e1', expect: 'Go' }), send)) as any;
  assert.equal(r.delivered, true);
  assert.equal(r.verified, null);
  assert.match(r.next, /nothing was checked/);
});

test('a session change mid-call discards results and stops further steps', async () => {
  const ws = new AgentWorkspace();
  const { sent, send } = fakeHost({
    snapshot: (r) => {
      ws.reset();
      return { ok: true, windowId: r.windowId, snapshotId: 'sx1', controls: [] };
    },
  });
  await assert.rejects(ws.run(engine({ op: 'snapshot', windowIds: ['w1', 'w2'] }), send), /session changed/i);
  assert.equal(sent.length, 1);
  // reset forgot the snapshot -> window mapping, so verify refuses before acting.
  const r = await refused(ws.run(engine({ op: 'click', ref: '@sx1:e1', verify: true }), send));
  assert.equal(r.error.code, 'VERIFY_WINDOW_UNKNOWN');
});

test('MCP tools send old requests unchanged and new options when given', () => {
  const tool = (name: string) => TOOLS.find((t) => t.name === name)!;
  assert.deepEqual(tool('remote_window').toRequest({action:'restore', windowId:'w-1'}), {kind:'engine',request:{op:'window',action:'restore',windowId:'w-1'}});
  assert.deepEqual(tool('local_history').toRequest({offset:100}), {kind:'history',offset:100});
  assert.deepEqual(parseCliArgs(['launch','Gaurav','POS','Hub']),tool('remote_launch').toRequest({app:'Gaurav POS Hub'}));
  assert.deepEqual(parseCliArgs(['scroll','ref','down','2']),tool('remote_scroll').toRequest({ref:'ref',direction:'down',amount:2}));
  assert.deepEqual(parseCliArgs(['press','w1','ctrl+f']),tool('remote_press').toRequest({windowId:'w1',key:'ctrl+f'}));
  assert.deepEqual(tool('remote_snapshot').toRequest({ windowId: 'w1' }), engine({ op: 'snapshot', windowId: 'w1' }));
  assert.deepEqual(tool('remote_windows').toRequest({}), engine({ op: 'windows' }));
  assert.deepEqual(tool('remote_click').toRequest({ ref: 'r', verify: true }), engine({ op: 'click', ref: 'r', verify: true }));
  assert.deepEqual(tool('remote_set_value').toRequest({ ref: 'r', text: '' }), engine({ op: 'setValue', ref: 'r', text: '' }));
});

test('CLI options', () => {
  assert.deepEqual(parseCliArgs(['snapshot', 'w1']), engine({ op: 'snapshot', windowId: 'w1' }));
  assert.deepEqual(parseCliArgs(['snapshot', 'w1', 'w2', '--interactive']), engine({ op: 'snapshot', windowIds: ['w1', 'w2'], interactive: true }));
  assert.deepEqual(parseCliArgs(['snapshot', '--app=Mail', '--title', 'Inbox']), engine({ op: 'snapshot', app: 'Mail', title: 'Inbox' }));
  assert.deepEqual(parseCliArgs(['windows', '--group']), engine({ op: 'windows', group: true }));
  assert.deepEqual(parseCliArgs(['click', '@s123:e1', '--verify']), engine({ op: 'click', ref: '@s123:e1', verify: true }));
  assert.deepEqual(
    parseCliArgs(['set-value', '--expect', 'ok', 'r', '--verify', 'me']),
    engine({ op: 'setValue', ref: 'r', text: '--verify me', expect: 'ok' }),
  );
  assert.deepEqual(parseCliArgs(['type', 'w-1', 'Trip', 'Plan']), engine({ op: 'press', windowId: 'w-1', text: 'Trip Plan' }));
  // Several lines and tabs are typed as such, and never as keys that could send something.
  const lines = (block: string) => ({ op: 'press', windowId: 'w-1', block, as: 'lines' });
  assert.deepEqual(parseEngineRequest({ op: 'press', windowId: 'w-1', text: 'a\r\nb' }), lines('a\nb'));
  assert.deepEqual(parseEngineRequest({ op: 'press', windowId: 'w-1', text: 'Mon\tFish' }), lines('Mon\tFish'));
  assert.throws(() => parseEngineRequest({ op: 'press', windowId: 'w-1', text: 'a\u0007b' }), /one line/);
  // A file is pasted only while nothing else was copied since.
  const paste = { op: 'press', windowId: 'w-1', key: 'cmd+v', copies: 7 };
  assert.deepEqual(parseEngineRequest(paste), paste);
  assert.throws(() => parseEngineRequest({ ...paste, copies: 'x' }), /number of copies/);
  assert.throws(() => parseEngineRequest({ op: 'press', windowId: 'w-1', text: 'a', key: 'return' }), /one line/);
  assert.deepEqual(parseCliArgs(['terminal', 'ls', '--all']), engine({ op: 'terminal', command: 'ls --all' }));
  assert.throws(() => parseCliArgs(['windows', '--bogus']), /Unknown option/);
  assert.throws(() => parseCliArgs(['snapshot', '--interactive']), /Missing/);
});

test('CLI and MCP launch reach the host, preserving name validation and refusing filters', async () => {
  const { send, sent } = fakeHost();
  const ws = new AgentWorkspace();
  const launch = TOOLS.find(t => t.name === 'remote_launch')!;
  const args = parseCliArgs(['launch', 'Gaurav', 'POS', 'Hub']);
  assert.ok(args.kind === 'engine');
  await ws.run(args, send);
  await ws.run(launch.toRequest({app:'Calculator'}), send);
  await assert.rejects(ws.run(engine({ op:'launch', app:'Calculator', query:'x' }),send), /no extra/);
  await assert.rejects(ws.run(engine({ op:'launch', app:'../Calculator' }),send), /installed application/);
  assert.deepEqual(sent, [{op:'launch',app:'Gaurav POS Hub'}, {op:'launch',app:'Calculator'}]);
});

test('tidy closes only for the agent that asks, leaves what others use, and frees its own windows', async () => {
  const { send, sent } = fakeHost();
  const ws = new AgentWorkspace();
  const as = (agent: string, request: Record<string, unknown>) => ws.run({ kind: 'engine', request: { agent, ...request } } as never, send);
  await as('ann', { op: 'launch', app: 'Notes' });
  await as('ann', { op: 'window', windowId: 'w-1', action: 'focus' });
  await as('bob', { op: 'window', windowId: 'w-2', action: 'minimize' });
  await as('ann', { op: 'tidy', action: 'close', keep: 'Trip', for: 'bob' });
  const [open, , , tidy] = sent as Record<string, unknown>[];
  assert.equal(open.for, 'ann');
  assert.equal(tidy.for, 'ann');
  assert.equal(tidy.keep, 'Trip');
  assert.ok((tidy.skip as string[]).includes('w-2') && !(tidy.skip as string[]).includes('w-1'));
  assert.deepEqual(tidy.shared, ['w-2']);
  await as('bob', { op: 'window', windowId: 'w-1', action: 'minimize' });
});

test('writing down where a window came from does not take it from the agent that uses it', async () => {
  const { sent, send } = fakeHost();
  const ws = new AgentWorkspace();
  const as = (agent: string, request: Record<string, unknown>) => ws.run({ kind: 'engine', request: { agent, ...request } } as never, send);
  await as('ann', { op: 'tidy', action: 'note', windowId: 'w-7', maybe: true });
  await as('bob', { op: 'window', windowId: 'w-7', action: 'focus' });
  await as('ann', { op: 'tidy', action: 'note', windowId: 'w-7', maybe: true });
  // All that the engine is told about it gets there.
  await as('ann', { op: 'tidy', action: 'note', windowId: 'w-8', asked: true });
  assert.deepEqual(sent.at(-1), { op: 'tidy', action: 'note', windowId: 'w-8', asked: true, for: 'ann' });
});

test('multi-window reads overlap up to three at a time, preserving input order', async () => {
  const ids = ['w1', 'w2', 'w3', 'w4', 'w5'];
  const complete = new Map<string, () => void>();
  let peak = 0;
  const { send } = fakeHost({snapshot: ({windowId}) => new Promise(resolve => {
    complete.set(windowId, () => {
      complete.delete(windowId);
      resolve({ok:true,windowId,snapshotId:'snap'+windowId,controls:[]});
    });
    peak=Math.max(peak,complete.size);
  })});
  const pending = new AgentWorkspace().run(engine({op:'snapshot',windowIds:ids}),send);
  assert.deepEqual([...complete.keys()],ids.slice(0,3));
  complete.get('w3')!();
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual([...complete.keys()],['w1','w2','w4']);
  for(const id of ['w1','w2']) complete.get(id)!();
  await new Promise(resolve=>setImmediate(resolve));
  assert.deepEqual([...complete.keys()],ids.slice(3));
  for(const id of ['w5','w4']) complete.get(id)!();
  const output=await pending as {snapshots:{windowId:string}[]};
  assert.deepEqual(output.snapshots.map(s=>s.windowId),ids);
  assert.equal(peak,3);
});

test('a batch uses one transport request and returns refs usable by verify',async()=>{
  const steps=[{op:'press',key:'enter',windowId:'w1'},{op:'snapshot',windowId:'w1'}];
  const ws=new AgentWorkspace();
  const cli=parseCliArgs(['batch',JSON.stringify(steps),'--wait-for','Results']);
  assert.deepEqual(cli,TOOLS.find(t=>t.name==='remote_batch')!.toRequest({steps,waitFor:'Results'}));
  assert.ok(cli.kind==='engine');
  const {sent,send}=fakeHost({batch:()=>({ok:true,results:[{ok:true},{ok:true,windowId:'w1',snapshotId:'snapA',controls:[]} ]})});
  await ws.run(cli,send);
  assert.equal(sent.length,1);
  assert.deepEqual(sent[0],{op:'batch',steps:[{...steps[0],key:'return'},steps[1]],waitFor:'Results'});
  await ws.run(engine({op:'click',ref:'@snapA:e1',verify:true}),send);
  assert.deepEqual(sent.at(-1),{op:'snapshot',windowId:'w1'});
});

test('Windows line endings verify, incomplete reads remain inconclusive',async()=>{
  const ws=new AgentWorkspace();
  const {send}=fakeHost({snapshot:()=>({ok:true,complete:false,windowId:'w1',snapshotId:'snapA',
    controls:[{value:'first\r\nsecond'}]})});
  await ws.run(engine({op:'snapshot',windowId:'w1'}),send);
  for(const [expect,verified] of [['first\nsecond',true],['inaccessible',null]]) {
    const result=await ws.run(engine({op:'setValue',text:'demo',ref:'@snapA:e1',expect}),send);
    assert.equal((result as {verified:unknown}).verified,verified);
  }
});

test('short batches validate up front and use a single transport call on either target',async()=>{
  const args=['batch','focus','w-1','press','w-1','ctrl+l','find','w-1','Address'];
  const expected={op:'batch',steps:[
    {op:'window',windowId:'w-1',action:'focus'},
    {op:'press',windowId:'w-1',key:'ctrl+l'},
    {op:'snapshot',windowId:'w-1',query:'Address'},
  ]};
  const command=parseCliArgs(args);
  assert.ok(command.kind==='engine');
  assert.deepEqual(parseCliArgs(['local',...args]),{kind:'device',action:'run',command});
  const {send,sent}=fakeHost();
  await new AgentWorkspace().run(command,send);
  assert.deepEqual(sent,[expected]);
  const value='press w-2 enter';
  assert.deepEqual(parseCliArgs(['batch','set-value','@abc:e4',value,'wait-for','w-1','Done']),engine({
    op:'batch',steps:[{op:'setValue',ref:'@abc:e4',text:value},{op:'snapshot',windowId:'w-1'}],waitFor:'Done',
  }));
  for (const invalid of [
    ['focus','w-1','terminal','pwd'], ['press','w-1'],['snapshot','w-1','click','@abc:e1'],
    ['click','@abc:e1','wait-for','w-1'], ['press','w-1','bad-key'],
    Array(13).fill(['focus','w-1']).flat(),
  ]) assert.throws(()=>parseCliArgs(['batch',...invalid]));
});

test('ambiguous action recovers named alternatives from one deep read without replaying input',async()=>{
  const ws=new AgentWorkspace();
  const {send,sent}=fakeHost({
    snapshot:r=>({ok:true,windowId:r.windowId,snapshotId:r.deep?'new':'old',controls:r.deep?[
      {role:'group',name:'Header',depth:1},{role:'button',name:'Save',ref:'@new:e3',depth:2},
      {role:'group',name:'Footer',depth:1},{role:'button',name:'Save',ref:'@new:e4',depth:2},
      {role:'link',name:'Save',ref:'@new:e5',depth:2}]:[{role:'button',name:'Save',ref:'@old:e1'}]}),
    click:()=>{throw engineError('Not unique','AMBIGUOUS_TARGET');}
  });
  await ws.run(engine({op:'snapshot',windowId:'w1'}),send);
  const result=await refused(ws.run(engine({op:'click',ref:'@old:e1',verify:true}),send));
  assert.equal(result.delivered,'unknown');
  assert.deepEqual(result.candidates.map((c:any)=>[c.ref,c.within[0].name]),[['@new:e3','Header'],['@new:e4','Footer']]);
  assert.deepEqual(sent.map(r=>r.op),['snapshot','click','snapshot']);
  assert.deepEqual(sent.at(-1),{op:'snapshot',windowId:'w1',deep:true});
  ws.reset();
  await assert.rejects(ws.run(engine({op:'click',ref:'@old:e1'}),send),/AMBIGUOUS_TARGET/);
  assert.equal(sent.at(-1)?.op,'click');
});
test('one foreground snapshot uses a photo only when requested and needed, respects handoff',async()=>{
  const ws=new AgentWorkspace();
  let photos=0;
  const photo=async(windowId:string)=>{photos++;return {ok:true,windowId,jpeg:'abc'};};
  const {send}=fakeHost();
  const single={op:'snapshot',windowId:'w-1',visualFallback:true};
  const cli=parseCliArgs(['snapshot','w-1','--visual-fallback']);
  assert.deepEqual(cli,engine({...single,savePhoto:true}));
  assert.deepEqual(TOOLS.find(t=>t.name==='remote_snapshot')!.toRequest(single),engine(single));
  await ws.run(engine(single),send,photo);
  await ws.run(engine({op:'snapshot',windowId:'w-1',query:'missing'}),send,photo);
  assert.equal(photos,0);
  const fallback=engine({...single,query:'missing'});
  const privateHost=fakeHost({snapshot:()=>({ok:true,ownerInputRequired:true,controls:[]})});
  for(const result of [await ws.run(fallback,privateHost.send,photo),
      await ws.run(engine({...single,query:'Verification code'}),send,photo)]){
    assert.match((result as any).visualUnavailable,/take control/);
  }
  assert.equal(photos,0);
  const huge=fakeHost({snapshot:()=>({ok:true,searched:true,contentMissing:true,controls:[]})});
  assert.match((await ws.run(fallback,huge.send,photo) as any).visualUnavailable,/too large/);
  assert.equal(photos,0);
  assert.equal((await ws.run(fallback,send,photo) as any).mode,'visual');
  assert.equal(photos,1);
  const wrong=await ws.run(fallback,send,()=>photo('w-2')) as any;
  assert.equal(wrong.jpeg,undefined);
  assert.match(wrong.visualUnavailable,/Foreground/);
  await assert.rejects(ws.run(fallback,send,async()=>{ws.reset();return photo('w-1');}),/session changed/);
  await assert.rejects(ws.run(engine({op:'snapshot',windowIds:['w-1','w-2'],visualFallback:true}),send,photo),/one foreground/);
  const denied=async()=>{throw Error('View is off');};
  await assert.rejects(ws.run(fallback,denied,photo),/View is off/);
  assert.equal(photos,3);
});

test('new hosts verify in one trip, never retry an action after a failed final read',async()=>{
  const ws=new AgentWorkspace();
  const snap=(id:string)=>({ok:true,batchVerify:true,snapshotId:id,windowId:'w1',controls:controls('w1',id)});
  let fail=false;
  const {send,sent}=fakeHost({snapshot:()=>snap('before'),batch:()=>{
    if(fail)throw Error('Step 2 failed after 1 completed. Later steps skipped. (STALE_REF)');
    return {ok:true,results:[{ok:true},snap('after')]};
  }});
  await ws.run(engine({op:'snapshot',windowId:'w1'}),send);
  const result=await ws.run(engine({op:'click',ref:'@before:e1',expect:'Body'}),send) as any;
  assert.equal(result.verified,true);
  assert.deepEqual(sent[1],{op:'batch',steps:[{op:'click',ref:'@before:e1'},{op:'snapshot',windowId:'w1'}]});
  fail=true;
  const error=await refused(ws.run(engine({op:'setValue',ref:'@after:e2',text:'new',verify:true}),send));
  assert.equal(error.delivered,true);
  assert.equal(error.verified,null);
  assert.deepEqual(sent.map(r=>r.op),['snapshot','batch','batch']);
});

test('MCP sends fallback photo as an image and never includes the jpeg in JSON',async()=>{
  const ws=new AgentWorkspace();
  const {send}=fakeHost({snapshot:()=>({ok:true,toolbarOnly:true,controls:[{name:'Close'}]})});
  const handler=createMcpHandler(req=>ws.run(req,send,async windowId=>({windowId,jpeg:'data64'})),'0');
  const response=await handler({jsonrpc:'2.0',id:1,method:'tools/call',params:{name:'remote_snapshot',arguments:{windowId:'w-1',visualFallback:true}}}) as any;
  assert.equal(response.result.content[1].data,'data64');
  assert.ok(!response.result.content[0].text.includes('data64'));
});

test('plain ambiguous or stale actions recover only by reading their original window', async () => {
  for (const code of ['STALE_REF','UNKNOWN_REF']) {
    const ws = new AgentWorkspace();
    const {send,sent} = fakeHost({click:()=>{throw engineError('uncertain', code)}});
    await ws.run(engine({op:'snapshot', windowId:'w2'}), send);
    const problem = await refused(ws.run(engine({op:'click', ref:'@snap1:e1'}),send));
    assert.equal(problem.candidates.windowId,'w2');
    assert.equal(problem.candidates.controls[0].ref,'@snap2:e1');
    assert.deepEqual(sent.map(r=>r.op),['snapshot','click','snapshot']);
    ws.reset();
    await assert.rejects(ws.run(engine({op:'click',ref:'@snap1:e1'}),send));
    assert.equal(sent.length,4);
  }
});
test('Mac quit requires an exact app on CLI and MCP and cannot hide inside a batch',async()=>{
  const ws=new AgentWorkspace();
  const {sent,send}=fakeHost();
  const request={op:'window',action:'quit',windowId:'w-123',expectedApp:'Test Editor'};
  assert.deepEqual(parseCliArgs(['window','quit','w-123','Test Editor']),engine(request));
  const tool=TOOLS.find(t=>t.name==='remote_window')!;
  assert.deepEqual(tool.toRequest(request),engine(request));
  await assert.rejects(ws.run(engine({...request,expectedApp:''}),send));
  await assert.rejects(ws.run(engine({op:'batch',steps:[request]}),send));
  await assert.rejects(ws.run(engine({op:'press',key:'cmd+q',windowId:'w-123'}),send));
  for(const args of [['--force','cmd+q'],['cmd+q','--force'],['cmd+q'],['option+cmd+q']])
    assert.throws(()=>parseCliArgs(['press','w-123',...args]));
  assert.equal(sent.length,0);
});
test('focus then stale click is rejected before any side effect',async()=>{
  const ws=new AgentWorkspace();
  const {sent,send}=fakeHost();
  await ws.run(engine({op:'snapshot',windowId:'w1'}),send);
  await assert.rejects(ws.run(engine({op:'batch',steps:[
    {op:'window',windowId:'w1',action:'focus'},{op:'click',ref:'@snap1:e1'}
  ]}),send),/Nothing was sent/);
  assert.equal(sent.length,1);
});

test('protected snapshots survive filtering without any fallback capture, including older host shapes',async()=>{
  const ws=new AgentWorkspace();
  let photos=0;
  const photo=async()=>{photos++;};
  for(const snapshot of [
    {controls:[],ownerInputRequired:true},
    {controls:[{role:'protected',depth:1},{role:'text',value:'fixture-sensitive',depth:2}]},
    {controls:[{role:'textfield',name:'Password',value:'fixture-sensitive',ref:'@snap:e1',depth:1}]},
    {controls:[{role:'AXTextField',subrole:'AXSecureTextField',value:'fixture-sensitive',depth:0}]},
  ]){
    const {send}=fakeHost({snapshot:()=>({ok:true,windowId:'w-1',...snapshot})});
    for(const filter of [{query:'missing'},{interactive:true},{role:'button'},{}]){
      const out=await ws.run(engine({op:'snapshot',windowId:'w-1',visualFallback:true,...filter}),send,photo) as any;
      assert.equal(out.ownerInputRequired,true);
      assert.match(out.next,/owner take control/);
      assert.doesNotMatch(JSON.stringify(out),/fixture-sensitive|@snap:e1/);
    }
  }
  assert.equal(photos,0);
});

test('credential searches cannot trigger photos on empty or failed browser reads',async()=>{
  const ws=new AgentWorkspace();
  let photos=0;
  const photo=async()=>{photos++;};
  const empty=fakeHost({snapshot:()=>({ok:true,controls:[]})});
  const thin=fakeHost({snapshot:()=>{throw engineError('Chromium tree is still thin','ACTION_FAILED');}});
  for(const search of [{role:'securetext'},...['password','one-time code','OTP','verification code','PIN','code'].map(query=>({query}))]){
    const req=engine({op:'snapshot',windowId:'w-1',visualFallback:true,...search});
    assert.equal((await ws.run(req,empty.send,photo) as any).ownerInputRequired,true);
    const failure=await refused(ws.run(req,thin.send,photo));
    assert.equal(failure.ownerInputRequired,true);
  }
  assert.equal(photos,0);
});

test('changes looks without issuing refs and lists only rows new since this agent last saw the window', async () => {
  const ws = new AgentWorkspace();
  let seq = 0;
  let subject = 'Hi';
  let order = ['Alice', 'Bob'];
  const { sent, send } = fakeHost({
    snapshot: (r) => {
      const look = r.observe === true;
      const snap = `snap${++seq}`;
      let n = 0;
      const ref = () => ({ ref: `@${snap}:e${++n}` });
      const list: any[] = [
        { ...ref(), role: 'button', name: 'Send', depth: 2 },
        { role: 'text', name: `Body of ${r.windowId}`, depth: 3 },
        { ...ref(), role: 'textfield', name: 'Subject', value: subject, depth: 2 },
        ...order.map(name => ({ role: 'text', name, depth: 3 })),
      ];
      // Like the engine: choose actionable rows, then a look drops their refs.
      const shown = (r.interactive ? list.filter(c => c.ref) : list).map(({ ref: _r, ...c }) => (look ? c : { ...(_r ? { ref: _r } : {}), ...c }));
      return { ok: true, windowId: r.windowId, title: 't', app: 'a', snapshotId: look ? null : snap, complete: true, controls: shown, ...(look ? { observed: true } : {}) };
    },
  });
  // Nothing seen yet: everything is listed, and no refs are issued.
  const first = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true }), send)) as any;
  assert.deepEqual(sent.at(-1), { op: 'snapshot', windowId: 'w1', observe: true });
  assert.equal(first.controls.length, 5);
  assert.equal(first.changes, undefined);
  // A plain read counts as seen: a later reversal is still reported.
  subject = 'Approved';
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  subject = 'Hi';
  const back = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true }), send)) as any;
  assert.deepEqual(back.controls, [{ role: 'textfield', name: 'Subject', value: 'Hi', depth: 2 }]);
  assert.deepEqual(back.changes, { added: 1, removed: 1, unchanged: 4 });
  // The look issued no refs: the plain read's refs are sent as they are.
  await ws.run(engine({ op: 'click', ref: '@snap2:e1' }), send);
  assert.deepEqual(sent.at(-1), { op: 'click', ref: '@snap2:e1' });
  const same = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true }), send)) as any;
  assert.deepEqual(same.controls, []);
  assert.match(same.next, /Nothing changed/);
  // A new order is a change.
  order = ['Bob', 'Alice'];
  const moved = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true }), send)) as any;
  assert.equal(moved.controls.length, 1);
  // Interactive looks keep the engine's actionable rows.
  await ws.run(engine({ op: 'snapshot', windowId: 'w1', interactive: true }), send);
  const buttons = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', interactive: true, changes: true }), send)) as any;
  assert.deepEqual(buttons.changes, { added: 0, removed: 0, unchanged: 2 });
  // Other limits are compared separately.
  const other = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true, limit: 2 }), send)) as any;
  assert.equal(other.controls.length, 2);
  assert.equal(other.changes, undefined);
  await assert.rejects(ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true, menu: true }), send), /changes/);
  // An older host ignores the look flag: a full read, said so.
  const old = new AgentWorkspace();
  const h = fakeHost();
  const full = (await old.run(engine({ op: 'snapshot', windowId: 'w1', changes: true }), h.send)) as any;
  assert.equal(full.controls.length, 3);
  assert.match(full.next, /full read/);
});

test('after a batch, the next look lists everything instead of comparing', async () => {
  const ws = new AgentWorkspace();
  const { send } = fakeHost({
    snapshot: (r) => ({ ok: true, windowId: r.windowId, snapshotId: r.observe ? null : 's1', complete: true, ...(r.observe ? { observed: true } : {}),
      controls: [{ ...(r.observe ? {} : { ref: '@s1:e1' }), role: 'button', name: 'Send', depth: 1 }] }),
    batch: () => ({ ok: true, results: [{ ok: true }] }),
  });
  await ws.run(engine({ op: 'snapshot', windowId: 'w1' }), send);
  const same = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true }), send)) as any;
  assert.deepEqual(same.controls, []);
  await ws.run(engine({ op: 'batch', steps: [{ op: 'click', ref: '@s1:e1' }] }), send);
  const after = (await ws.run(engine({ op: 'snapshot', windowId: 'w1', changes: true }), send)) as any;
  assert.equal(after.controls.length, 1);
  assert.match(after.next, /No earlier read/);
});

test('a read may say what is inside what, but a filtered one leaves it out', async () => {
  const nested = { op: 'snapshot', windowId: 'w1', nested: true };
  assert.deepEqual(parseEngineRequest({ ...nested, other: 1 }), nested);
  const { sent, send } = fakeHost({
    snapshot: (r) => ({ ok: true, windowId: r.windowId, snapshotId: 's1', complete: true, controls: [
      { ref: '@s1:e1', role: 'button', name: 'Seven', depth: 1, inside: 1 }, { role: 'text', name: '7', depth: 2 }] }),
  });
  const ws = new AgentWorkspace();
  const whole = (await ws.run(engine(nested), send)) as any;
  assert.deepEqual(sent.at(-1), nested);
  assert.equal(whole.controls[0].inside, 1);
  const found = (await ws.run(engine({ ...nested, query: 'Seven' }), send)) as any;
  assert.deepEqual(found.controls, [{ ref: '@s1:e1', role: 'button', name: 'Seven' }]);
});

test('a page with a private field still says where it ends', async () => {
  const page = (field: any[]) => {
    const inside = 1 + field.length;
    return [{ role: 'window', name: 'Join', depth: 0, inside: inside + 2 }, { role: 'webarea', name: 'Join', depth: 1, inside },
      ...field, { ref: '@s1:e2', role: 'button', name: 'Join', depth: 2 }, { ref: '@s1:e3', role: 'button', name: 'Reload', depth: 1 }];
  };
  const read = async (field: any[]) => {
    const { send } = fakeHost({ snapshot: (r) => ({ ok: true, windowId: r.windowId, snapshotId: 's1', complete: true, controls: page(field) }) });
    const got = (await new AgentWorkspace().run(engine({ op: 'snapshot', windowId: 'w1', nested: true }), send)) as any;
    assert.equal(got.ownerInputRequired, true);
    return got.controls.map((c: any) => [c.role, c.inside]);
  };
  const is = [['window', 4], ['webarea', 2], ['protected', undefined], ['button', undefined], ['button', undefined]];
  assert.deepEqual(await read([{ role: 'protected', name: 'Owner input required', depth: 2 }]), is);
  // An older host tells of the field and of what is in it. That is left out, and not counted.
  assert.deepEqual(await read([{ role: 'securetextfield', name: 'Password', depth: 2, inside: 1 }, { role: 'text', name: 'dots', depth: 3 }]), is);
});
