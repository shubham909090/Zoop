import type { Flow, FlowStep } from '../shared/flow';
import type { EngineRequest, AgentResponse } from '../shared/protocol';

type Row = { name?: string; value?: string; role?: string; description?: string; ref?: string };
type View = {
  windowId: string;
  app: string;
  title: string;
  controls: Row[];
  complete?: boolean;
  identityUnproven?: boolean;
  ownerInputRequired?: boolean;
  omittedControls?: number;
};
const compact = (v: View) => ({
  ...v,
  controls: v.controls.slice(0, 20),
  omittedControls: (v.omittedControls ?? 0) + Math.max(0, v.controls.length - 20),
});
const labels = (v?: View) => new Set(v?.controls.flatMap((c) => (c.name ? [c.name.slice(0, 100)] : [])));
const diff = (a: Set<string>, b: Set<string>) => [...a].filter((k) => !b.has(k)).slice(0, 12);

// Called with the host input queue held. Every native operation still goes
// through process() with the original generation. Only reads may repeat.
export async function runFlow(
  flow: Flow,
  send: (r: EngineRequest) => Promise<AgentResponse>,
  cancel: Promise<unknown>,
  stale: () => boolean,
  onTimeout: () => void,
) {
  // This host reads only document windows: a menu step would click a same-named document control.
  if (flow.steps.some((s) => s.menu))
    throw Error('This Zoop host cannot run menu steps. Read the menu with snapshot --menu and click its ref. (UNSUPPORTED)');
  const start = performance.now(),
    end = start + 15000;
  const before = new Map<string, View>();
  let expire!: () => void;
  const expired = new Promise<never>((_, reject) => {
    expire = () => reject(Error('Flow expired. Check state before continuing.'));
  });
  const timer = setTimeout(() => {
    if (!stale()) onTimeout();
    expire();
  }, 15000);
  let view: View | undefined,
    index = 0,
    acting = false;
  const check = () => {
    if (stale() || performance.now() >= end) throw Error('Session changed or flow expired');
  };
  const read = async (r: EngineRequest) => {
    check();
    const res = await Promise.race([send(r), expired]);
    check();
    if (!res.ok) throw Error(res.error);
    return res.result;
  };
  const observe = async (s: FlowStep) => {
    view = undefined;
    if (s.gone || (!s.name && !s.text && s.op === 'waitFor') || !s.windowId) {
      const { windows } = (await read({ op: 'windows' })) as { windows: View[] };
      const candidates = windows.filter(
        (w) =>
          (!s.windowId || w.windowId === s.windowId) &&
          (!s.app || w.app === s.app) &&
          (!s.title || w.title === s.title),
      );
      if (candidates.length > 1) throw Error('Ambiguous window');
      if (!candidates.length) return false;
      if (s.gone && !s.name && !s.text) return true;
      s = { ...s, windowId: candidates[0].windowId };
    }
    const v = (await read({ op: 'snapshot', windowId: s.windowId! })) as View;
    if (v.windowId !== s.windowId || v.ownerInputRequired || v.identityUnproven)
      throw Error('Protected or unproven window');
    view = v;
    if (!v.complete || v.omittedControls) throw Error('Incomplete accessibility tree');
    before.set(v.windowId, before.get(v.windowId) ?? v);
    if (
      (s.app && v.app !== s.app) ||
      (s.title && v.title !== s.title) ||
      (s.expect?.app && v.app !== s.expect.app) ||
      (s.expect?.title && v.title !== s.expect.title)
    )
      throw Error('Window changed');
    return true;
  };
  try {
    for (const s of flow.steps) {
      const deadline = Math.min(end, performance.now() + (s.timeoutMs ?? (s.op === 'waitFor' ? 1500 : 0)));
      let target: Row | undefined;
      for (let poll = 0; ; poll++) {
        const found = await observe(s);
        const matches =
          found && view && (s.name || s.text)
            ? view.controls.filter(
                (c) =>
                  (!s.role || c.role === s.role) &&
                  (s.name ? c.name === s.name : [c.name, c.value, c.description].includes(s.text)),
              )
            : [];
        if (matches.length > 1) throw Error('Ambiguous control');
        target = matches[0];
        const hit = s.name || s.text ? !!target : found;
        if (target && s.expect?.value !== undefined && target.value !== s.expect.value)
          throw Error('Value changed');
        if (hit !== !!s.gone) break;
        if (poll >= 20 || performance.now() >= deadline) throw Error('Condition not met');
        await Promise.race([
          cancel,
          new Promise((resolve) =>
            setTimeout(resolve, Math.min(40 + poll * 30, 180, deadline - performance.now())),
          ),
        ]);
      }
      if (s.op !== 'waitFor') {
        if (s.op !== 'press' && !target?.ref) throw Error('No actionable reference');
        const action: EngineRequest =
          s.op === 'press'
            ? { op: 'press', windowId: view!.windowId, key: s.key! }
            : s.op === 'click'
              ? { op: 'click', ref: target!.ref! }
              : { op: 'setValue', ref: target!.ref!, text: s.value! };
        acting = true;
        const out = (await read(action)) as { delivery?: string; identityChanged?: boolean };
        if (
          out.identityChanged ||
          ['unknown', 'not_delivered', 'delivery_uncertain'].includes(out.delivery ?? '')
        )
          throw Error('Delivery uncertain');
        acting = false;
      }
      index++;
    }
    if (flow.steps.at(-1)!.op !== 'waitFor') {
      const windowId = view!.windowId;
      try {
        await observe({ op: 'waitFor', windowId, name: 'refresh' });
      } catch (e) {
        if (!String(e).includes('(WINDOW_NOT_AVAILABLE)')) throw e;
        const { windows } = (await read({ op: 'windows' })) as { windows: View[] };
        if (windows.some((w) => w.windowId === windowId)) throw e;
        view = undefined;
      }
    }
    const initial = view && before.get(view.windowId);
    const now = labels(view),
      old = labels(initial);
    const changed =
      view?.controls
        .flatMap((c, i) => {
          const prev = initial?.controls[i];
          return c.name && prev?.name === c.name && prev.role === c.role && prev.value !== c.value
            ? [c.name.slice(0, 100)]
            : [];
        })
        .slice(0, 12) ?? [];
    return {
      ok: true,
      completed: index,
      hostMs: Math.round(performance.now() - start),
      snapshot: view && compact(view),
      delta: { changed, added: diff(now, old), removed: diff(old, now), windowClosed: !view },
    };
  } catch (e) {
    const { value: _input, ...expected } = flow.steps[index] ?? { op: 'finalRead' };
    return {
      ok: false,
      step: index + 1,
      completed: index,
      expected,
      observed: String((e as Error).message).slice(0, 300),
      ...(view && !stale() ? { snapshot: compact(view), snapshotBeforeAction: acting } : {}),
      next: 'Inspect state. Do not replay this flow.',
    };
  } finally {
    clearTimeout(timer);
  }
}
