import { Media } from './media';
import { AgentWorkspace } from '../src/agent/workspace';
import { parseEngineRequest, cleanName } from '../src/shared/protocol';
import { validate } from '../src/shared/validateNetwork';

const tauri = (window as any).__TAURI__;
const call = (channel: string, ...args: any[]) => tauri.core.invoke('bridge', { channel, args });
const listeners = new Map<string, Set<Function>>();
const emit = (ch: string, data: unknown) => {
  for (const fn of listeners.get(ch) ?? []) fn(null, data);
};
const media = new Media(emit, () => {});
const ws = new AgentWorkspace();
let epoch = -1;
// Agents on this computer while its user helps somebody else.
const beside = new AgentWorkspace();
let lane = -1;
/** The last choice is the primary action. Commands are shown verbatim; prose is not. */
function ask(question: string, detail: string, choices: string[], code = false) {
  const dialog = document.createElement('dialog');
  const title = document.createElement('h2'),
    body = document.createElement(code ? 'pre' : 'p'),
    actions = document.createElement('div');
  title.textContent = question;
  body.textContent = detail;
  actions.className = 'native-actions';
  dialog.className = 'native-review';
  dialog.append(title, body, actions);
  return new Promise<number>((resolve) => {
    // The answer counts at once: a covered window gets the event that the dialog closed only later.
    const done = (answer: number) => {
      clearTimeout(timer);
      dialog.onclose = null;
      dialog.close();
      dialog.remove();
      resolve(answer);
    };
    const timer = setTimeout(() => done(0), 90000);
    choices.forEach((text, index) => {
      const button = document.createElement('button');
      button.textContent = text;
      if (index === choices.length - 1) button.className = 'primary';
      button.onclick = (e) => {
        if (e.isTrusted) done(index);
      };
      actions.append(button);
    });
    dialog.onclose = () => done(0);
    document.body.append(dialog);
    dialog.showModal();
  });
}
// Each window hears only what is for it. By default it hears all: the bar would ask what the main
// window asks, and an answer given there does not count.
const { label } = tauri.webviewWindow.getCurrentWebviewWindow();
const ready = tauri.event.listen('zoop', async ({ payload: { channel, data } }: any) => {
  if(channel==='visual:pulse'){window.dispatchEvent(new Event('zoop-frame'));return;}
  if (channel === 'locked') {
    location.reload();
    return;
  }
  if (channel === 'visual:hold') media.hold(data);
  if (channel === 'visual:ended') media.stop();
  if (channel === 'capture') {
    try {
      await call('answer', data.id, await media.run(data.request));
    } catch (e) {
      await call('answer', data.id, null, String(e));
    }
  } else if (channel === 'review') {
    // Local access: one question, asked once. "Allow" is remembered (answer 3).
    // A linked computer whose user chose to be asked: nothing, for good, or for now.
    const response = data.command
      ? await ask('Run this command once?', data.command, ['Cancel', 'Run once'], true)
      : data.share
      ? await ask(
          data.share + ' wants to see your screen live',
          'They see all your screens until you turn it off or the session ends.',
          ['Not now', 'Share screen'],
        )
      : data.from
      ? [0, 3, 2][await ask(
          data.from + ' wants to use this computer',
          'You chose to be asked each time.',
          ['No', 'Always allow', 'Allow for now'],
        )]
      : (await ask(
          'Let your agents use this computer?',
          'Agents you run can see and use your apps in the background. Zoop won\u2019t ask again. Turn it off anytime in Zoop Settings.',
          ['Not now', 'Allow'],
        )) === 1
        ? 3
        : 0;
    await call('answer', data.id, response);
  } else if (channel === 'reset') {
    ws.reset();
    document.querySelectorAll<HTMLDialogElement>('dialog.native-review').forEach((d) => d.close());
  } else if (channel === 'workspace' || channel === 'here') {
    const work = channel === 'here' ? beside : ws;
    if (work === beside && lane !== data.lane) {
      beside.reset();
      lane = data.lane;
    } else if (work === ws && epoch !== data.epoch) {
      ws.reset();
      epoch = data.epoch;
    }
    try {
      const request = data.request.request;
      const dispatch = async (step: unknown) => {
        try {
          return await call('step', data.id, step, request.agent);
        } catch (error) {
          throw Error(String(error));
        }
      };
      const result = request.op === 'visual'
        ? await work.visual(request, dispatch)
        : await work.run(data.request, dispatch, (windowId) =>
            dispatch({op: 'visual', action: 'photo', windowId, savePhoto: request.savePhoto === true}),
          );
      await call('answer', data.id, result);
    } catch (e) {
      // Preserve machine-readable conflicts for CLI and MCP.
      await call('answer', data.id, null, e instanceof Error ? e.message : String(e));
    }
  } else for (const fn of listeners.get(channel) ?? []) fn(null, data);
}, { target: { kind: 'WebviewWindow', label } });
if (document.querySelector('.bar')) {
  document.addEventListener('mousedown', (e) => {
    if (e.button === 0 && !(e.target as Element).closest('button')) void call('banner:drag');
  });
  ready.then(() => call('banner:ready'));
}
export const contextBridge = {
  exposeInMainWorld: (name: string, api: unknown) => {
    (api as any).visual.nativeWatch = (width:number) => call('visual:watch',width);
    (api as any).visual.nativeAudio = (live=false) => call('visual:audio',live);
    (api as any).visual.nativeFrame = () => call('visual:pixels');
    Object.defineProperty(window, name, { value: api });
  },
};
export const ipcRenderer = {
  on(channel: string, fn: Function) {
    if (!listeners.has(channel)) listeners.set(channel, new Set());
    listeners.get(channel)!.add(fn);
  },
  removeListener(channel: string, fn: Function) {
    listeners.get(channel)?.delete(fn);
  },
  async invoke(channel: string, ...args: any[]) {
    await ready;
    if (channel === 'history:play') {
      const parts: Uint8Array<ArrayBuffer>[] = [];
      let offset = 0;
      while (offset <= 512 * 1024 * 1024) {
        const chunk = await call(channel, ...args, offset);
        if (!chunk) break;
        const data = Uint8Array.from(atob(chunk), (c) => c.charCodeAt(0));
        parts.push(data);
        offset += data.length;
      }
      return URL.createObjectURL(new Blob(parts, { type: String(args[1]).endsWith('.mp4') ? 'video/mp4' : 'video/webm' }));
    }
    if (channel === 'visual:deliver') return media.deliver(args[0], args[1]);
    if (channel === 'visual:videoData') return media.push(args[0], args[1]);
    if (channel === 'visual:sources') {
      await call(channel,...args);
      media.sources(args[0]===true || args[1]===true);
      return;
    }
    if (channel === 'visual:allowVideo') {
      await call(channel, ...args);
      return media.allow(args[0],args[1]===true);
    }
    if (channel === 'host:approve') args[1] = cleanName(args[1], 'Helper');
    if (channel === 'helper:verifyHost') args[2] = cleanName(args[2], 'Remote computer');
    if (channel === 'host:request') {
      try {
        const request = parseEngineRequest(args[0]);
        // What agents from elsewhere opened is never mixed up with what agents here opened.
        if (request.op === 'launch' || request.op === 'tidy') request.for = `remote ${request.for ?? ''}`;
        return { ok: true, result: await call(channel, request, args[1]) };
      } catch (e) {
        return { ok: false, error: String(e) };
      }
    }
    const result = await call(channel, ...args);
    if (channel==='app:config' && result.prefs) {
      const sound=document.querySelector<HTMLInputElement>('#sounds');
      const box=document.querySelector<HTMLInputElement>('#helper-remember');
      if(sound&&box){
        sound.checked=result.prefs.sounds;
        box.checked=result.prefs.remember;
        try{localStorage.setItem('helperRemember',result.prefs.remember?'on':'off');}catch{}
        const persist=()=>void call('app:preferences',{sounds:sound.checked,remember:box.checked});
        for(const field of [sound,box])field.addEventListener('change',persist);
      }
    }
    if (channel === 'app:config' && !result.networkError) result.networkError = validate(result.network);
    return result;
  },
};
