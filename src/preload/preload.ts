// The only bridge between the sandboxed pages and the main process.
import { contextBridge, ipcRenderer } from 'electron';
import { type HelperStage, parseHelperStage } from '../shared/helperStage';
import type { Grants, ScreenState } from '../shared/protocol';
import type { UpdateStatus } from '../shared/updates';
import type { Lets } from '../shared/computers';

const invoke = (channel: string, ...args: unknown[]) => ipcRenderer.invoke(channel, ...args);
const on = (channel: string, callback: (payload: any) => void) => {
  const listener = (_event: unknown, payload: unknown) => callback(payload);
  ipcRenderer.on(channel, listener);
  return () => { ipcRenderer.removeListener(channel, listener); };
};

type VideoStatus={recording:boolean;paused?:boolean;elapsedMs:number;bytes:number;path?:string;interrupted?:boolean};
const api = {
  saveParcel:(data:unknown,turn:string)=>invoke('files:save',data,turn) as Promise<string>,
  internet:{
    start:(role:string,id:string)=>invoke('internet:start',role,id),
    write:(id:string,data:string)=>invoke('internet:write',id,data),
    close:(id:string)=>invoke('internet:close',id),
    listen:(cb:(event:{id:string;transcript?:string;route?:string;data?:string;closed?:boolean})=>void)=>on('internet:event',cb)
  },
  config: () => invoke('app:config'),
  copy: (text: string) => invoke('app:copy', text),
  /** Local agents start without asking while on. Pass a value to change it; returns the current value. */
  localTrust: (on?: boolean) => invoke('app:localTrust', on) as Promise<boolean>,
  onLocalTrust: (cb: (on: boolean) => void) => on('app:localTrust', cb),
  accessibility: {
    /** Silent reading; never prompts. */
    status: () => invoke('app:accessibility') as Promise<boolean | 'some'>,
    /** Click only: lists the app in Settings once and opens the Accessibility pane. */
    open: () => invoke('app:accessibility:open') as Promise<boolean | 'some'>,
    screen:()=>invoke('app:screenPermission') as Promise<string>,
    screenSettings:()=>invoke('app:screenSettings'),
    mic:()=>invoke('app:micPermission') as Promise<string>,
    micSettings:()=>invoke('app:micSettings'),
    /** Refused while a session or invite is in progress. */
    relaunch: () => invoke('app:relaunch') as Promise<boolean>,
  },
  setup: {
    status: () => invoke('app:setup', 'status'),
    register: (client: 'claude' | 'codex') => invoke('app:setup', 'register', client),
  },
  host: {
    repair:(id:string,turn:string,command?:string)=>invoke('host:repair',id,turn,command) as Promise<true|{result:'done';exitCode:number;output:string}|{result:'unconfirmed';note:string}>,
    web:(site:string)=>invoke('host:web',site),
    webOff:(cb:()=>void)=>on('host:webOff',cb),
    /** With a remembered device id: a reconnect invite (`invite` is empty; nothing to copy). */
    createInvite: (deviceId?: string) => invoke('host:invite', deviceId),
    cancel: () => invoke('host:cancel'),
    /** With `link` the helper says which computer it is; the app checks its signature. */
    check: (transcript: string, proof: unknown, link?: unknown) => invoke('host:check', transcript, proof, link),
    approve: (transcript: string, helperName: string, grants: unknown, remember?: boolean) =>
      invoke('host:approve', transcript, helperName, grants, remember) as Promise<{
        proof: string;
        grants: Grants;
        pairSecret?: string;
        saveFailed?: boolean;
        /** The saved helper behind this session, if any: lets a lost connection offer Reconnect. */
        deviceId?: string;
        /** Which computer this is, for the welcome. With `lets` the two are linked now. */
        link?: { lets?: Lets };
      }>,
    project: (clear=false) => invoke('host:project',clear) as Promise<string|undefined>,
    setGrants: (grants: unknown) => invoke('host:grants', grants),
    /** The approved session's connection: 'reconnecting' pauses all work, 'live' resumes it. Returns current grants. */
    connection: (state: 'reconnecting' | 'live') => invoke('host:connection', state) as Promise<Grants | undefined>,
    end: () => invoke('host:end'),
    request: (request: unknown, turn?:string) => invoke('host:request', request, turn),
    control: (local:boolean) => invoke('host:control', local),
    onPresence:(cb:(available:boolean)=>void)=>on('host:presence',cb),
    onDevice:(cb:(local:{grants:Grants;quiet:boolean})=>void)=>on('host:device',cb),
    onScreen:(cb:(state:ScreenState)=>void)=>on('host:screen',cb),
    onShowSharing:(cb:()=>void)=>on('host:showSharing',cb),
    onControl:(cb:(s:{local:boolean;turn:string;screen:ScreenState})=>void)=>on('host:controlChanged',cb),
    onActivity: (cb: (a: any) => void) => on('host:activity', cb),
    onForceEnd: (cb: () => void) => on('host:forceEnd', cb),
  },
  helper: {
    /** With a remembered device id the invite is ignored and `name` is the locally remembered name. */
    join: (invite: string, deviceId?: string) => invoke('helper:join', invite, deviceId) as Promise<{ peerId: string; name?: string }>,
    proof: (transcript: string) => invoke('helper:proof', transcript),
    verifyHost: (transcript: string, proof: unknown, hostName: unknown, grants: unknown, pairSecret?: unknown, remember?: boolean, link?: unknown) =>
      invoke('helper:verifyHost', transcript, proof, hostName, grants, pairSecret, remember, link) as Promise<false | { deviceId?: string; linked?: boolean }>,
    screen:(state:ScreenState)=>invoke('helper:screen',state),
    setGrants: (grants: unknown) => invoke('helper:grants', grants),
    /** 'reconnecting' fails pending requests and pauses the agent; 'live' resumes with the host's resent grants. */
    connection: (state: 'reconnecting' | 'live', grants?: unknown) => invoke('helper:connection', state, grants) as Promise<boolean>,
    respond: (id: number, response: unknown) => invoke('helper:respond', id, response),
    end: () => invoke('helper:end'),
    /** Advisory join progress for the local agent: an allowlisted code, or null to clear. */
    stage: (stage: HelperStage | null) => invoke('helper:stage', parseHelperStage(stage) ?? null),
    control: (local:boolean,turn:string,screen?:ScreenState) => invoke('helper:control', local, turn,screen),
    receipt:(ticket:string,repair:string,result:string,turn:string,exitCode?:number,output?:string)=>invoke('helper:receipt',ticket,repair,result,turn,exitCode,output),
    onHandoff:(cb:(s:{turn?:string|null;repair?:string;command?:string;reason?:string;ticket?:string})=>void)=>on('helper:handoff',cb),
    onRequest: (cb: (r: { id: number; request: unknown; turn?:string }) => void) => on('helper:request', cb),
    onActivity: (cb: (a: any) => void) => on('helper:activity', cb),
    /** Opens the window that shows their screen. */
    watch: (open = true) => invoke('helper:watch', open),
    /** That window asks for the next piece. */
    onLook: (cb: (r: { id: number; ask: import('../shared/live').Ask }) => void) => on('helper:look', cb),
    looked: (id: number, frame: import('../shared/live').Frame | null, error?: string) => invoke('answer', id, frame, error),
  },
  devices: {
    /** Remembered devices, most recent first. `role` is this computer's role. Never includes secrets. */
    home: (unlock = false) => invoke('devices:home', unlock) as Promise<{
      locked: boolean;
      devices: Array<{ id: string; role: 'host' | 'helper'; name: string; lastUsed: number }>;
      warning: string;
    }>,
    forget: (id: string) => invoke('devices:forget', id) as Promise<boolean>,
  },
  /** Computers linked for good. What they may do here is only ever changed from this window. */
  links: {
    list: (look = false) => invoke('links:list', look),
    code: () => invoke('links:code'),
    hide: () => invoke('links:hide'),
    reply: (lets: (Lets & { start: boolean }) | null) => invoke('links:reply', lets),
    add: (code: string) => invoke('links:add', code),
    change: (id: string, to: { name?: string; lets?: Lets }) => invoke('links:change', id, to),
    forget: (id: string) => invoke('links:forget', id),
    /** Opens a window that shows its screen live. */
    watch: (id: string, control = false) => invoke('links:watch', id, control),
    startup: (on: boolean) => invoke('links:startup', on) as Promise<boolean>,
    awake: (on: boolean) => invoke('links:awake', on) as Promise<boolean>,
    onChanged: (cb: () => void) => on('links:changed', cb),
    onAsks: (cb: (asks: unknown) => void) => on('links:asks', cb),
    onDone: (cb: (done: { linked?: string; id?: string; failed?: string }) => void) => on('links:done', cb),
  },
  /** What the user showed once, done again, and the rules that start it. */
  routines: {
    list: () => invoke('routines:list'),
    run: (name: string) => invoke('routines:run', name),
    stop: () => invoke('routines:stop'),
    delete: (name: string) => invoke('routines:delete', name),
    rule: (id: string, set: 'on' | 'off' | 'delete') => invoke('routines:rule', id, set),
    onChanged: (cb: () => void) => on('routines:changed', cb),
  },
  updates: {
    status: () => invoke('updates:status') as Promise<UpdateStatus>,
    /** Click only. */
    check: () => invoke('updates:check') as Promise<UpdateStatus>,
    /** Click only: 'available' opens the downloads page, 'ready' restarts into the update. */
    apply: () => invoke('updates:apply') as Promise<UpdateStatus>,
    onChanged: (cb: (s: UpdateStatus) => void) => on('updates:changed', cb),
  },
  history: {
    library:()=>invoke('history:library') as Promise<{visits:import('../main/history').Visit[];cli:boolean}>,
    folder:(id?:string)=>invoke('history:folder',id) as Promise<void>,
    list:()=>invoke('history:list') as Promise<import('../main/history').Summary[]>,
    read:(id:string,offset=0)=>invoke('history:read',id,offset) as Promise<import('../main/history').HistoryPage>,
    allow:(id:string,on:boolean)=>invoke('history:allow',id,on) as Promise<import('../main/history').HistoryPage>,
    play:(id:string,name:string)=>invoke('history:play',id,name) as Promise<string>,
    reveal:(id:string,name:string)=>invoke('history:reveal',id,name),
    open:(id:string,name:string)=>invoke('history:open',id,name) as Promise<string>,
    deleteRecording:(id:string,name:string)=>invoke('history:deleteRecording',id,name) as Promise<void>,
    clear:(id:string)=>invoke('history:clear',id),
    onWarning:(fn:()=>void)=>on('history:warning',fn),
  },
  visual: {
    micPermission:()=>invoke('visual:micPermission'),
    sources:(computer:boolean,mic:boolean)=>invoke('visual:sources',computer,mic),
    allowVideo:(on:boolean,audio=false)=>invoke('visual:allowVideo',on,audio),
    videoData:(id:string,data:unknown)=>invoke('visual:videoData',id,data) as Promise<boolean>,
    onVideo:(fn:(event:{id:string;format?:'avc1'|'mp4';action:'start'|'stop'|'reset'|'finished'})=>void)=>on('visual:video',fn),
    command:(action:'start'|'stop'|'status')=>invoke('video:command',action) as Promise<VideoStatus>,
    onStatus:(fn:(state:VideoStatus)=>void)=>on('video:state',fn),
    watchEpoch:()=>invoke('visual:watchEpoch') as Promise<number|null>,
    arm:()=>invoke('visual:arm') as Promise<import('../shared/screens').ScreenLayout>,
    started:()=>invoke('visual:started'),
    stop:()=>invoke('visual:stop'),
    deliver:(id:string,data:unknown)=>invoke('visual:deliver',id,data),
    onTake:(fn:(r:any)=>void)=>on('visual:take',fn),
    onHold:(fn:(held:boolean)=>void)=>on('visual:hold',fn),
    onEnded:(fn:()=>void)=>on('visual:ended',fn),
    /** The person said yes to showing the screen. */
    onAuto:(fn:()=>void)=>on('visual:auto',fn),
    look:(ask:unknown)=>invoke('visual:look',ask) as Promise<import('../shared/live').Frame>,
    onRunning:(fn:(text:string)=>void)=>on('host:running',fn),
  },
  banner: {
    end: () => invoke('banner:end'),
    focus: (sharing = false) => invoke('banner:focus',sharing),
    /** Shrinks the session bar to a small pill (true) or restores the full bar (false). */
    collapse: (collapsed: boolean) => invoke('banner:collapse', collapsed === true),
    onState: (cb: (s: any) => void) => on('banner:state', cb),
  },
};

contextBridge.exposeInMainWorld('harbor', api);

export type HarborApi = typeof api;
