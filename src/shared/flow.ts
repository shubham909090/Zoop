import { navigation } from './navigation';

export type FlowStep = {
  op: 'click' | 'setValue' | 'press' | 'waitFor';
  windowId?: string;
  app?: string;
  title?: string;
  name?: string;
  role?: string;
  text?: string;
  value?: string;
  key?: string;
  gone?: boolean;
  menu?: boolean;
  timeoutMs?: number;
  expect?: { app?: string; title?: string; value?: string };
};
export type Flow = { op: 'flow'; steps: FlowStep[] };

export function parseFlow(steps: unknown): Flow {
  const valid = (v: unknown, empty = false) => typeof v === 'string' && (empty || !!v.trim()) && v.length <= 256;
  const bad = () => {
    throw Error('Invalid flow. Use 1–12 scoped steps and exact labels.');
  };
  if (!Array.isArray(steps) || !steps.length || steps.length > 12 || JSON.stringify(steps).length > 32768)
    return bad();
  const clean = steps.map((s) => ({ ...s }));
  for (const s of clean) {
    if (!s || typeof s !== 'object' || !['click', 'setValue', 'waitFor', 'press'].includes(s.op)) return bad();
    if (!s.windowId && !s.app) return bad();
    for (const [k, v] of Object.entries(s)) {
      switch (k) {
        case 'windowId':
        case 'app':
        case 'title':
        case 'op':
          if (!valid(v)) return bad();
          break;
        case 'role':
        case 'name':
        case 'text':
          if (s.op === 'press' || !valid(v)) return bad();
          break;
        case 'key':
          if (s.op !== 'press' || !valid(v)) return bad();
          break;
        case 'value':
          if (s.op !== 'setValue' || typeof v !== 'string' || v.length > 4096) return bad();
          break;
        case 'gone':
          if (s.op !== 'waitFor' || typeof v !== 'boolean') return bad();
          break;
        case 'menu':
          if (s.op !== 'click' || typeof v !== 'boolean' || !(s.name || s.text)) return bad();
          break;
        case 'timeoutMs':
          if (typeof v !== 'number' || !Number.isInteger(v) || v < 0 || v > 3000) return bad();
          break;
        case 'expect':
          if (
            !v ||
            typeof v !== 'object' ||
            Array.isArray(v) ||
            Object.entries(v).some(
              ([k, t]) =>
                !['app', 'title', 'value'].includes(k) ||
                !valid(t, k === 'value') ||
                (k === 'value' && !s.name && !s.text),
            )
          )
            return bad();
          break;
        default:
          return bad();
      }
    }
    if (s.op === 'press')
      s.key = (navigation({ op: 'press', key: s.key, windowId: 'flow' }) as { key: string }).key;
    else if ((!s.name && !s.text && (s.op !== 'waitFor' || s.role)) || (s.name && s.text)) return bad();
    if (s.op === 'setValue' && typeof s.value !== 'string') return bad();
  }
  return { op: 'flow', steps: clean };
}
