// App names are labels, never a path, command or argument list.
// The one address allowed is a plain web page: no other scheme, spaces, quotes or sign-in part.
const WEB_ADDRESS = /^https?:\/\/[A-Za-z0-9.\-[\]:]+(?:[/?#][!#$%&()*+,\-./0-9:;=?@A-Z_a-z~[\]]*)?$/;
// A page of Windows Settings, like ms-settings:colors. Only its name, nothing that goes with it.
const SETTINGS_PAGE = /^ms-settings:[a-z0-9-]{0,60}$/i;
// The same on a Mac: x-apple.systempreferences:com.apple.Appearance-Settings.extension.
const SETTINGS_PANE = /^x-apple\.systempreferences:[A-Za-z0-9._?=&-]{1,160}$/;
export const controlActions = ['toggle','check','uncheck','expand','collapse','select','focus'] as const;
type ControlAction = typeof controlActions[number];

/** Next to some words: a box after its label, an empty cell. */
type Beside = 'left' | 'right' | 'above' | 'below' | 'before' | 'after';
/** row: all that was in their row, to tell one "Delete" from the next. */
// part: they are only a part of what is written there.
type Words = { text: string; row?: string; x: number; y: number; place?: Beside; texts?: true; part?: true };
export type Navigation =
  | { op: 'control'; ref: string; action: ControlAction; option?: string }
  | { op: 'window'; windowId: string; action: 'focus' | 'restore' | 'minimize' }
  | { op: 'window'; windowId: string; action:'quit'; expectedApp:string }
  // One that the agent opened itself, before its task is done.
  | { op: 'window'; windowId: string; action:'close'; for?: string; skip?: string[]; shared?: string[] }
  // show: in front of the person, because they want to see it. for: the agent it is opened for.
  // windowId: in the same tab of that browser window of the agent. Then app can be back, forward or reload too.
  | { op: 'launch'; app: string; browser?: string; show?: true; own?: true; windowId?: string; for?: string }
  // Closes what this agent opened. note: a window that came up with one of its steps.
  | { op: 'tidy'; action: 'close'; keep?: string; for?: string; skip?: string[]; shared?: string[] }
  // show: the user has it now.
  // asked: it has the name of the file that was opened.
  | { op: 'tidy'; action: 'note'; windowId: string; maybe?: true; asked?: true; show?: true; for?: string }
  // The words that can be seen in a window, read from its picture on that computer.
  // texts: also what the window says is written there, where its picture could not be read.
  | { op: 'look'; windowId: string; texts?: true }
  // The pointer goes to such words, where they are now. x and y: where they were.
  | { op: 'point'; windowId: string; gesture?: 'double' | 'right'; to?: Words } & Words
  | { op: 'surface'; surface: string }
  | { op: 'rightClick'; ref: string }
  | { op: 'drag'; ref: string; to: string; place?: 'before' | 'after' }
  | { op: 'scroll'; ref: string; direction: string; amount: number }
  | { op: 'scroll'; ref: string; to: string }
  // part: words in that text box, which are selected first. What is typed takes their place.
  | { op: 'press'; windowId: string; key: string; into?: string; part?: string; picked?: string; copies?: number }
  // end: the cursor goes behind all of its text first, or nothing is typed.
  | { op: 'press'; windowId: string; text: string; into?: string; part?: string; end?: true }
  // A table cell by cell, or several lines, where nothing takes them in one go.
  // over: what is in the box goes first.
  | { op: 'press'; windowId: string; block: string; as: 'cells' | 'lines'; into?: string; part?: string; over?: true; end?: true };

// Only group navigation that doesn't type, submit, close a tab or open another window.
export function isTabNavigation(key: string): boolean {
  return /^(?:(?:ctrl|cmd)\+[1-9]|pageup|pagedown)$/.test(key);
}

export const surfaces = ['start-menu', 'taskbar', 'system-tray', 'system-tray-overflow', 'action-center', 'notification-center'];
export const directions = ['up', 'down', 'left', 'right'];

// Windows other agents use. What else they hold means nothing here.
function others(r: Record<string, unknown>): { skip?: string[]; shared?: string[] } {
  const list = (v: unknown[]) => v.filter((w): w is string => typeof w === 'string' && /^w-\d{1,20}$/.test(w)).slice(0, 64);
  return { ...(Array.isArray(r.skip) ? { skip: list(r.skip) } : {}), ...(Array.isArray(r.shared) ? { shared: list(r.shared) } : {}) };
}

export function navigation(r: Record<string, unknown>): Navigation {
  function field(k: string): string {
    const value = r[k];
    if (typeof value !== 'string' || value.length > 256 || !value || /[\p{Cc}\p{Cf}]/u.test(value)) throw new Error('Invalid ' + k);
    return value;
  }
  switch (r.op) {
    case 'window': {
      const action = field('action');
      if(action==='quit'){
        if(Object.keys(r).some(k=>!['op','action','windowId','expectedApp'].includes(k)))throw Error('Quit takes only a window ID and exact app name.');
        return {op:'window',windowId:field('windowId'),action,expectedApp:field('expectedApp')};
      }
      if (action === 'close') return {op:'window', windowId:field('windowId'), action, ...others(r), ...(r.for === undefined ? {} : { for: field('for') })};
      if (action !== 'focus' && action !== 'restore' && action !== 'minimize') throw Error('A window can only be focused, restored, minimized or quit this way, and closed when you opened it. Nothing was done. For anything else click the button of that window, e.g. Maximize or Close.');
      return {op:'window', windowId:field('windowId'), action};
    }
    case 'launch': {
      const own = r.for === undefined ? {} : { for: field('for') };
      // A web address opens in the default browser, or in the one named. Same rule as rust/src/validation.rs.
      const show = r.show === true ? { show: true as const } : {};
      if (r.windowId !== undefined) {
        const windowId = field('windowId');
        if (!/^w-\d{1,20}$/.test(windowId) || typeof r.app !== 'string' || r.app.length > 2000 || !(/^(?:back|forward|reload)$/.test(r.app) || WEB_ADDRESS.test(r.app)))
          throw new Error('Give the window of your browser page, like w-123, and a full web address starting with https://, or back, forward or reload.');
        return { op: 'launch', app: r.app, windowId, ...own };
      }
      if (typeof r.app === 'string' && r.app.length <= 2000 && WEB_ADDRESS.test(r.app))
        return { op: 'launch', app: r.app, ...(r.browser === undefined ? {} : { browser: field('browser') }), ...show, ...own };
      // A folder of a Windows computer, or the folder of a file: it is shown, never run.
      if (typeof r.app === 'string' && r.app.length <= 1000 && /^[A-Za-z]:\\[^\p{Cc}\p{Cf}<>:"/|?*]*$/u.test(r.app))
        return { op: 'launch', app: r.app, ...(r.own === true ? { own: true as const } : {}), ...own };
      if (typeof r.app === 'string' && (SETTINGS_PAGE.test(r.app) || SETTINGS_PANE.test(r.app))) return { op: 'launch', app: r.app, ...show, ...own };
      const app = field('app').trim();
      if (!/^[\p{L}\p{N}][\p{L}\p{N} ._+&()'-]{0,95}$/u.test(app) || /\.\.|\.(exe|com|lnk|bat|cmd|ps1|app)$|^(pairkite|windowharbor)$/i.test(app))
        throw new Error('Use an installed application name without a path or arguments, or a full web address starting with https://.');
      // One more window of an app that is open, beside those of another agent.
      return { op: 'launch', app, ...show, ...(r.own === true ? { own: true as const } : {}), ...own };
    }
    case 'tidy': {
      const own = r.for === undefined ? {} : { for: field('for') };
      if (r.action === 'note') return { op: 'tidy', action: 'note', windowId: field('windowId'), ...(r.maybe === true ? { maybe: true as const } : {}), ...(r.asked === true ? { asked: true as const } : {}), ...(r.show === true ? { show: true as const } : {}), ...own };
      return { op: 'tidy', action: 'close', ...(r.keep === undefined ? {} : { keep: field('keep') }), ...others(r), ...own };
    }
    case 'look': return { op: 'look', windowId: field('windowId'), ...(r.texts === true ? { texts: true as const } : {}) };
    case 'point': {
      const places = ['left', 'right', 'above', 'below', 'before', 'after'];
      const spot = (v: unknown) => {
        const { text, row, x, y, place, texts, part } = (v ?? {}) as Record<string, unknown>;
        if (typeof text !== 'string' || !text.trim() || text.length > 256 || ![x, y].every(n => Number.isInteger(n) && Math.abs(n as number) <= 32768))
          throw new Error('Give words that were seen in the window, and where.');
        if (place !== undefined && !places.includes(place as string)) throw Error('Place is ' + places.join(', ') + '.');
        if (row !== undefined && (typeof row !== 'string' || row.length > 1000)) throw Error('Invalid row');
        return { text, ...(row ? { row } : {}), x: x as number, y: y as number, ...(place ? { place: place as Beside } : {}), ...(texts === true ? { texts: true as const } : {}), ...(part === true ? { part: true as const } : {}) };
      };
      if (r.gesture !== undefined && r.gesture !== 'double' && r.gesture !== 'right') throw Error('Gesture is double or right.');
      return { op: 'point', windowId: field('windowId'), ...spot(r), ...(r.gesture ? { gesture: r.gesture } : {}), ...(r.to === undefined ? {} : { to: spot(r.to) }) };
    }
    case 'surface': {
      const surface = field('surface');
      if (!surfaces.includes(surface)) throw new Error('Unsupported system surface.');
      return { op: 'surface', surface };
    }
    case 'control': {
      const action = field('action') as ControlAction;
      if (!controlActions.includes(action)) throw Error('Unknown native control action.');
      const ref = field('ref');
      if (action === 'select') {
        const option = field('option');
        if (!option.trim() || option.startsWith('-')) throw Error('Choose a plain option label.');
        return {op:'control', ref, action, option};
      }
      if (r.option !== undefined) throw Error('Only select takes an option.');
      return {op:'control', ref, action};
    }
    case 'rightClick': return { op: 'rightClick', ref: field('ref') };
    case 'drag': {
      const ref = field('ref'), to = field('to');
      // Both as they were in one and the same read.
      if (ref === to || ref.split(':e')[0] !== to.split(':e')[0]) throw Error('Drag from one ref to another of the same snapshot.');
      if (r.place !== undefined && r.place !== 'before' && r.place !== 'after') throw Error('Place is before or after.');
      return { op: 'drag', ref, to, ...(r.place ? { place: r.place } : {}) };
    }
    case 'scroll': {
      if (r.to !== undefined) {
        const to = field('to');
        if (!to.trim() || to.length > 200 || r.direction !== undefined || r.amount !== undefined) throw new Error('Give the text to scroll to, or a direction.');
        return { op: 'scroll', ref: field('ref'), to };
      }
      const direction = field('direction');
      const amount = r.amount === undefined ? 3 : r.amount;
      if (!directions.includes(direction) || typeof amount !== 'number' || !Number.isInteger(amount) || amount < 1 || amount > 30)
        throw new Error('Use up, down, left or right and 1 to 30 units.');
      return { op: 'scroll', ref: field('ref'), direction, amount };
    }
    case 'press': {
      if(r.force!==undefined)throw Error('Force is not supported.');
      // The cursor goes to this text box first.
      const inBox:{into?:string;part?:string}=r.into===undefined ? {} : {into:field('into')};
      const end=r.end===true && inBox.into ? {end:true as const} : {};
      if(r.part!==undefined){
        if(typeof r.part!=='string' || !r.part.trim() || r.part.length>2000 || r.part.split('\n').some(l=>/[\p{Cc}\p{Zl}\p{Zp}]/u.test(l)) || !inBox.into)
          throw new Error('Give words that are in the text box.');
        inBox.part=r.part;
      }
      // Several lines or tabs are a block, whatever it was called.
      if(typeof r.text==='string' && /[\t\n]/.test(r.text) && r.key===undefined && r.block===undefined){
        const {text,...rest}=r;
        return navigation({...rest,block:(text as string).replace(/\r\n/g,'\n'),as:'lines'});
      }
      // Text goes to the proven keyboard focus; Return and Tab stay explicit keys.
      if(r.text!==undefined){
        const text=r.text;
        if(r.key!==undefined || typeof text!=='string' || !text || text.length>2000 || /[\p{C}\p{Zl}\p{Zp}]/u.test(text))
          throw new Error('Type one line of printable text (up to 2000 characters). Press return or tab separately.');
        return { op: 'press', windowId: field('windowId'), text, ...inBox, ...end };
      }
      if(r.block!==undefined){
        // A table: tabs between its cells, new lines between its rows. Or several lines of text.
        const block=r.block;
        const parts=typeof block==='string'?block.split(/[\t\n]/):[];
        if(r.key!==undefined || typeof block!=='string' || !block.trim() || block.length>20000 || parts.length>600 ||
          parts.some(p=>p.length>2000 || /[\p{C}\p{Zl}\p{Zp}]/u.test(p)) || (r.as!=='cells' && r.as!=='lines'))
          throw new Error('Give a block of printable text as cells or lines (up to 600 parts of 2000 characters).');
        return { op: 'press', windowId: field('windowId'), block, as: r.as, ...inBox, ...end, ...(r.over === true ? { over: true as const } : {}) };
      }
      const key = field('key').toLowerCase().replace(/(^|\+)enter$/, '$1return');
      if(key.endsWith('+q') && key.split('+').includes('cmd'))throw Error('For a requested Mac app quit use window quit <windowId> "<exact app name>". Never force quit.');
      if (!/^(?:(?:ctrl|cmd|alt|shift|option)\+){0,3}(?:[a-z0-9\[\],./;'=`\\-]|f(?:[1-9]|1[0-2])|return|escape|tab|space|backspace|delete|up|down|left|right|home|end|pageup|pagedown)$/.test(key))
        throw new Error('Give a single shortcut such as ctrl+f, cmd+f or escape.');
      // Only while this file is the one that is selected.
      const picked = r.picked === undefined ? {} : { picked: r.picked };
      if (r.picked !== undefined && (typeof r.picked !== 'string' || !r.picked || r.picked.length > 2000 || /\p{Cc}/u.test(r.picked)))
        throw new Error('Give the full path of the file that is selected.');
      // Only while nothing else was copied since.
      if (r.copies !== undefined && !Number.isSafeInteger(r.copies)) throw new Error('Give the number of copies.');
      const copies = r.copies === undefined ? {} : { copies: r.copies as number };
      return { op: 'press', windowId: field('windowId'), key, ...inBox, ...picked as { picked?: string }, ...copies };
    }
    default: throw new Error('Unknown navigation action.');
  }
}
