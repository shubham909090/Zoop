import {COMMAND,validReason,validRequest,receipt,result as repairResult,type Repair} from '../shared/repairs';
import {runRepair,runCommand} from './repair';
import {WebLanes} from './web';
import {ParcelSink} from './parcel';
import { LocalDesktop } from './localDesktop';
import { Internet } from './internet';
import { OwnerPresence } from './ownerPresence';
import { pathToFileURL } from 'node:url';
import { Recording } from './recording';
import { History } from './history';
import { randomUUID } from 'node:crypto';
import {worker} from '../agent/team';
import { Terminals } from './interactive';
import { ControlOverlay } from './controlOverlay';
import { Visual } from './visual';
import { receiveCapture } from './receive';
import { launchInstalled } from './launch';
// Electron main process. Two ways to start:
//   Pairkite                      the window (get help / give help)
//   Pairkite --mcp | --cli        agent entry points that talk to the running window over private local IPC

import { BrowserWindow, Menu, Tray, desktopCapturer, dialog, app, clipboard, ipcMain, powerMonitor, safeStorage, screen, session, shell, systemPreferences } from 'electron';
import type { IpcMainInvokeEvent, WebContents } from 'electron';
import path from 'node:path';
import { lstatSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { type CliCommand, type DeviceRequest, parseCliArgs } from '../agent/cli';
import { GUIDE_URI, guideMarkdown } from '../agent/guide';
import { serveStdio } from '../agent/mcpServer';
import { openStdin } from '../agent/stdin';
import type { LocalRequest } from '../agent/tools';
import { AgentWorkspace } from '../agent/workspace';
import { createEngine } from '../engine';
import { type HelperStage, helperStageHint, parseHelperStage } from '../shared/helperStage';
import {
  type AgentResponse,
  type EngineRequest,
  type Grants, type ScreenState, parseScreenState,
  NO_GRANTS,
  cleanName,
  describeRequest,
  grantsReduced,
  parseEngineRequest,
  parseGrants,
} from '../shared/protocol';
import { createAccessibility } from './accessibility';
import { AgentIpcServer, callAgentIpc, readEndpoint } from './agentIpc';
import { HostInvite, InviteKey, newPairSecret } from './auth';
import { BANNER_SIZE, type BannerMode, type Rect, clampToArea, defaultBannerBounds, resizeAnchored, sameRect } from './bannerGeometry';
import { CommandPrompt, commandPromptPaths, isTrustedSender } from './commandPrompt';
import { DeviceStore, isDeviceId, isPairSecret } from './deviceStore';
import { HostSession } from './hostSession';
import { migrateForOwner } from './migration';
import { launchRefusal } from './launchGuard';
import { locateNativeBinary, nativeBinDir } from './nativeBinary';
import { type NetworkConfigResult, loadNetworkConfig } from './networkConfig';
import { keepLegacyProfile } from './profile';
import { buildAgentCommand } from './setup';
import { setupHandler } from './setupIpc';
import { createAppUpdates } from './updateElectron';

const argv = process.argv.slice(1);
// Started by the CLI for a local agent: keep the window hidden. The top bar still shows activity.
const background = argv.includes('--background');
const agentMode = argv.includes('--mcp') ? 'mcp' : argv.includes('--cli') ? 'cli' : undefined;

// First, before ready: the installed app never starts with a remote debugging endpoint.
const refusal = launchRefusal({
  isPackaged: app.isPackaged,
  argv,
  platform: process.platform,
  hasSwitch: (name) => app.commandLine.hasSwitch(name),
});
if (refusal) {
  try {
    process.stderr.write(`${refusal}\n`);
  } catch {
    // No stderr (e.g. started from Finder): exit anyway.
  }
  app.exit(1);
} else {
  if (agentMode) runAgentEntry(agentMode);
  else {
    selectProfile();
    runDesktopApp();
  }
}

function selectProfile(): void {
  // Dev GUI, CLI and MCP must agree on one profile without ever opening
  // the installed app's device store. Explicit QA profiles remain isolated.
  if (!app.isPackaged) {
    app.setName('Pairkite Development');
    if (!app.commandLine.hasSwitch('user-data-dir')) {
      const profile = path.join(app.getPath('appData'), 'Pairkite Development');
      mkdirSync(profile, { recursive: true, mode: 0o700 });
      app.setPath('userData', profile);
      app.setPath('sessionData', profile);
    }
  } else {
    keepLegacyProfile(app);
  }
}

// ---------------------------------------------------------------- agent entry

function runAgentEntry(mode: 'mcp' | 'cli'): void {
  app.dock?.hide();
  // The agent shares the window's user-data dir (the IPC endpoint lives there) but never
  // renders or fetches anything. Keep Chromium off the HTTP and GPU disk caches, which the
  // running window holds locked: on Windows the collision logs cache errors to stderr.
  // These switches only take effect before ready, and this runs at module load.
  app.disableHardwareAcceleration();
  app.commandLine.appendSwitch('disable-http-cache');
  app.commandLine.appendSwitch('disable-gpu-shader-disk-cache');
  // A headless agent process must never show Electron's modal error dialog (it
  // blocks the CLI forever on macOS). Report on stderr and exit instead.
  const fatal = (error: unknown) => {
    const text = error instanceof Error ? error.message : String(error);
    try {
      process.stderr.write(`${text}\n`, () => app.exit(1));
    } catch {
      app.exit(1);
    }
  };
  process.on('uncaughtException', fatal);
  process.on('unhandledRejection', fatal);
  // Resolve profiles after installing the error handlers. A failed profile
  // lookup must be reported on stderr, never via a blocking native dialog.
  selectProfile();
  const userData = app.getPath('userData');
  // The endpoint is read per call so an agent started before the window still works.
  // async: a missing endpoint becomes a rejected promise, never a synchronous throw.
  const call = async (request: LocalRequest | DeviceRequest) => callAgentIpc(readEndpoint(userData), request);

  if (mode === 'mcp') {
    // Not process.stdin: on Windows Electron replaces it with a stream already at EOF.
    const stdin = openStdin();
    serveStdio(call, app.getVersion(), stdin.stream, process.stdout).then(() => {
      process.stderr.write(`Pairkite --mcp: stdin (${stdin.kind}) closed, exiting\n`, () => app.exit(0));
    }, fatal);
    return;
  }
  const args = argv.slice(argv.indexOf('--cli') + 1);
  let request: CliCommand;
  try {
    request = parseCliArgs(args);
  } catch (error) {
    process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
    app.exit(args.length === 0 || args[0] === 'help' ? 0 : 2);
    return;
  }
  // Bundled into the app: answered without the window, the IPC endpoint or a network.
  if (request.kind === 'guide') {
    process.stdout.write(guideMarkdown(), () => app.exit(0));
    return;
  }
  call(request).then(
    (result) => {
      if(request.kind==='engine' && ['visual','snapshot'].includes(String(request.request.op)) && result && typeof result==='object') Reflect.deleteProperty(result,'jpeg');
      process.stdout.write(`${JSON.stringify(result, null, 2)}\n`, () => app.exit(0));
    },
    (error: unknown) => {
      process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`, () => app.exit(1));
    },
  );
}

// ---------------------------------------------------------------- desktop app

// Shown to the local agent while no session is connected. Generic steps only: never an invite,
// name, address or connection detail, which the agent has no need for.
const DISCONNECTED_HINT =
  'Not connected. If paired, the host chooses Get help in Saved and the helper chooses Help. Wait for Allow. For a new pairing, the host chooses "Create invite" and sends it to the user privately. ' +
  'Then the user pastes it in "Give help" and presses Join (pasting alone does nothing), compares the six-digit code with them and waits for them to select Allow. ' +
  'Call remote_session again once the user says it is done; do not poll. If it cannot reach the other computer, try another network or a fresh invite. ' +
  'Never ask for or share the invite code.';

// Brief connection drop on an approved session (helper side).
const RECONNECTING_ERROR =
  'The connection to the other computer was interrupted. Pairkite paused all work and is reconnecting; nothing was sent. Call remote_session to check.';
const INTERRUPTED_ERROR =
  'The connection was interrupted. Pairkite stopped this request; it may not have finished on the other computer. Check before repeating it.';

function runDesktopApp(): void {
  if (!app.requestSingleInstanceLock()) {
    app.quit();
    return;
  }

  let mainWindow: BrowserWindow | undefined;
  let banner: BrowserWindow | undefined;
  const controlOverlay = new ControlOverlay();
  const presence = new OwnerPresence(() => changeControl(true), available => send('host:presence',available), () => banner);
  // Bar or pill. Every new session starts as the full bar; only the last spot carries over.
  let bannerMode: BannerMode = 'expanded';
  let bannerLast: Rect | undefined;
  let bannerDisplaysWatched = false;
  const mainPage = path.join(__dirname, 'renderer', 'index.html');
  const bannerPage = path.join(__dirname, 'renderer', 'banner.html');
  let agentIpc: AgentIpcServer | undefined;
  let history:History|undefined;
  const recording=new Recording(state=>send('video:state',state));
  function archive(fn:(store:History)=>void){
    try {
      if(!history)throw Error('Storage unavailable');
      fn(history);
    }catch{send('history:warning');}
  }
  // Declared up here: the updater reads network.json while the app is being set up.
  let network: NetworkConfigResult | undefined;

  // ---- host state (this computer is being helped)
  let hostInvite: HostInvite | undefined;
  // Remembered device behind the pending reconnect invite, then behind the active session.
  let hostInviteDevice: string | undefined;
  let hostSessionDevice: string | undefined;
  const terminal = new Terminals();
  // A shortcut for the current consent only. Never put a selection in saved devices.
  let projectFolder: string | undefined;
  let folderEpoch=0;
  let pickingFolder=false;
  let repairing=false;
  function clearProject(){folderEpoch++;projectFolder=undefined;}
  let running='';
  let internet:Internet|undefined;
  handle('internet:start',(role:unknown,id:unknown)=>{
    if((role!=='host'&&role!=='helper')||typeof id!=='string'||!publicNetwork())return false;
    const seed=role==='host'?hostInvite?.internetSeed(id):helperKey?.internetSeed(id);
    if(!seed)return false;
    internet?.close();
    internet=new Internet(id,event=>send('internet:event',event));
    void internet.run(role,seed).catch(()=>console.warn('Internet fallback unavailable'));
    return true;
  });
  function publicNetwork(){
    const net=networkConfig();
    return !net.error && !!net.config && !net.config.peerServer && !net.config.iceServers;
  }
  handle('internet:write',(id:string,data:string)=>{if(internet&&id===internet.id)internet.write(data)});
  handle('internet:close',(id:string)=>{if(internet&&id===internet.id)internet.close()});
  const web=new WebLanes();
  const parcels=new ParcelSink();
  app.on("will-quit",()=>{web.stop();parcels.cancel()});
  let hostTurn: string | undefined;
  let repairStatus:{ticket:string;repair:string;command?:string;result:string;exitCode?:number;output?:string}|undefined;
  // A handoff acknowledged after the 4 s wait can still reach the owner's panel, which stays open for 2 minutes.
  let repairLateUntil=0;
  let helperTurn: string | undefined;
  let ownerHasControl = false;
  let lastScreen:ScreenState='off';
  const visual:Visual = new Visual({
    allowed:()=>hostSession.isActive && !hostSession.ownerControl && !hostSession.isPaused && hostSession.currentGrants.view,
    contents:()=>mainWindow?.webContents,
    canPoint:()=>hostSession.currentGrants.interact,
    changed:()=>{
      updateBanner();
      const state=visual.consent;
      if(device && recording.status().paused && state!=='recording')recording.interrupt();
      if (lastScreen!==state) {
        lastScreen=state;
        send('host:screen',state);
      }
    },
    windows:async()=>{
      const result=await hostSession.handle({op:'windows'});
      if(!result.ok)throw Error(result.error);
      return (result.result as any).windows;
    }
  });
  const hostSession:HostSession = new HostSession({
    extra:async req=>req.op==='web'?web.run(req):req.op==='shell'?terminal.run(req,projectFolder):visual.run(req),
    resetExtra:handoff=>{
      if(handoff!=='return'){web.stop();send('host:webOff');}
    parcels.cancel();
      running='';
      terminal.close();
      send('host:running','');
      if(!handoff)visual.stop();
      else if(handoff!=='held')visual.handoff(handoff==='hold');
    },
    running:summary=>{running=summary;send('host:running',summary);updateBanner();},
    createEngine: (allowForeground) => {
      const native = locateNativeBinary({
        platform: process.platform,
        arch: process.arch,
        binDir: nativeBinDir(app.isPackaged, process.resourcesPath, app.getAppPath()),
      });
      Object.assign(process.env, native.env);
      // Pairkite's own windows (approval, permissions, banner) must never be driven remotely.
      const protectedPids = app.getAppMetrics().map((metric) => metric.pid);
      return createEngine({ allowForeground, launchInstalled, project:()=>projectFolder,
        quitHelper:process.platform==='darwin'?path.join(__dirname.replace(/app\.asar([\\/])/,'app.asar.unpacked$1'),'PairkitePoint'):undefined, binary: native.binary, confirmCommand, protectedPids });
    },
    onActivity: (activity) => send('host:activity', activity),
  });

  // ---- helper state (this computer gives help; its local agent drives the remote one)
  // The local agent's multi-step work. Reset whenever the session, its grants or its connection changes.
  const workspace = new AgentWorkspace();
  let device:LocalDesktop|undefined;
  let deviceTimer:NodeJS.Timeout|undefined;
  let asking=false;
  let lifetime=0;
  // The owner chose "Always allow" for agents on this computer.
  const trustFile=()=>path.join(app.getPath('userData'),'local-trust.json');
  // Registers the app with macOS (no thumbnails or stream), then opens Settings if still needed.
  async function requestScreen(){
    if(systemPreferences.getMediaAccessStatus('screen')==='not-determined'){
      await desktopCapturer.getSources({types:['screen'],thumbnailSize:{width:0,height:0}}).catch(()=>{});
    }
    if(systemPreferences.getMediaAccessStatus('screen')!=='granted')
      await shell.openExternal('x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture');
  }
  function localTrusted(){
    try{return JSON.parse(readFileSync(trustFile(),'utf8')).on===true}catch{return false}
  }
  function setLocalTrust(on:boolean){
    writeFileSync(trustFile(),JSON.stringify({on}),{mode:0o600});
    send('app:localTrust',on);
  }
  async function localDesktop(raw:DeviceRequest):Promise<unknown> {
    if(raw.action==='run'&&!device&&raw.command?.kind!=='session'&&localTrusted())
      await localDesktop({kind:'device',action:'start'});
    if(raw.action==='stop'){
      if(device)endHostSession(true);
      else lifetime++;
      return {target:'local',connected:false};
    }
    if(raw.action==='start'){
      if(device)return device.run({kind:'session'});
      // A background launch finishes loading the window shortly after the endpoint opens.
      // A Stop in the meantime changes the lifetime, so this start is dropped.
      const generation=lifetime;
      for(let i=0;i<100&&mainWindow?.webContents.isLoadingMainFrame();i++)await new Promise(r=>setTimeout(r,50));
      const win=mainWindow;
      if(!win||win.webContents.isLoadingMainFrame()||asking||device||generation!==lifetime||sessionInProgress()||updates.installing)throw Error('Finish the active session or update first.');
      const trusted=localTrusted();
      asking=true;
      try{
        let response=2;
        const hidden=!win.isVisible();
        if(!trusted){
          win.show();
          // One question, asked once. "Allow" is remembered (response 3).
          response=(await dialog.showMessageBox(win,{
            title:'Zoop',message:'Let your agents use this computer?',
            detail:'Agents you run can see and use your apps in the background. Zoop won\u2019t ask again. Turn it off anytime in Zoop Settings.',
            buttons:['Allow','Not now'],defaultId:0,cancelId:1,noLink:true
          })).response===0?3:0;
        }
        if(![1,2,3].includes(response)||generation!==lifetime||win.isDestroyed()||sessionInProgress()||updates.installing)
          throw Error('Local access was not started.');
        if(response===3){
          setLocalTrust(true);
          if(hidden)hideMain();
        }
        // Always allow: no bar, no pause on owner input, no window.
        const quiet=trusted||response===3;
        try{
          const grants=hostSession.start('Local agent',{view:true,interact:response>=2,terminal:false});
          // Windows can have no Downloads known folder (e.g. a fresh test account).
          // Resolve it only when the user explicitly requests a file.
          recording.clear();
          device=new LocalDesktop(hostSession,()=>{
            let downloads:string;
            try{downloads=app.getPath('downloads')}catch{downloads=path.join(homedir(),'Downloads')}
            return path.join(downloads,'Zoop');
          },(step,ok,result,elapsed,agent)=>{
            if(history?.current)archive(h=>h.record(h.current,step,ok,result,elapsed,agent));
          },()=>visual.screenState);
          if(!trusted&&response!==3)deviceTimer=setTimeout(()=>endHostSession(true),30*60*1000);
          if(!quiet)showBanner();
          send('host:device',grants);
          updates.busyChanged();
          const status=await device.run({kind:'session'});
          // First setup, or macOS dropped a grant after an update: ask for everything
          // local control needs at once, instead of failing commands one by one.
          const missing:string[]=[],extra:Record<string,boolean>={};
          if(!accessibility.status()){void accessibility.open();missing.push('Accessibility');extra.accessibility=false}
          if(process.platform==='darwin'&&systemPreferences.getMediaAccessStatus('screen')!=='granted'){void requestScreen();missing.push('Screen Recording');extra.screenRecording=false}
          if(!missing.length)return status;
          return {...(status as object),...extra,next:`macOS is asking the owner to allow Zoop in ${missing.join(' and ')}. This is needed once. Wait until they confirm, then continue.`};
        }catch(error){
          endHostSession(true);
          throw error;
        }
      }finally{asking=false}
    }
    if(raw.action!=='run')throw Error('Invalid local action.');
    if(!device){
      if(raw.command?.kind==='session')return {target:'local',connected:false};
      throw Error('Local access is off. Run zoop local start and approve on this computer.');
    }
    if(raw.command.kind==='engine'&&raw.command.request.op==='visual'){
      const action=raw.command.request.action;
      if(action==='record-status')return recording.status();
      if(action==='record-stop')return recording.stop();
      if(action==='record-start'){
        const target=device;
        return recording.start(getHistory(),true,async step=>{
          if(device!==target)throw Error('Local session ended.');
          const reply=await hostSession.handle(step);
          if(!reply.ok)throw Error(reply.error);
          return reply.result;
        });
      }
    }
    const result=await device.run(raw.command);
    if(raw.command.kind==='engine'&&['visual','snapshot'].includes(String(raw.command.request.op))&&result&&typeof result==='object')
      Reflect.deleteProperty(result,'jpeg');
    return result;
  }
  // Bumped with every workspace reset: work started before it can never send afterwards.
  const handbackWaiters = new Set<() => void>();
  let helperEpoch = 0;
  let helperKey: InviteKey | undefined;
  // Remembered host behind helperKey (a reconnect). Its local name and record win over anything the peer claims.
  let helperKeyDevice: { id: string; name: string } | undefined;
  // `reconnecting`: approved, but the connection dropped briefly. Nothing is sent until it resyncs.
  let helper: { screen?: ScreenState; connected: boolean; reconnecting: boolean; hostName: string; grants: Grants } = {
    connected: false,
    reconnecting: false,
    hostName: '',
    grants: { ...NO_GRANTS },
  };
  // Advisory join progress reported by the main window's page; never decides connected or grants.
  let helperStage: HelperStage | undefined;
  let requestSeq = 0;
  const pending = new Map<number, { resolve: (r: AgentResponse) => void; timer: NodeJS.Timeout }>();

  function send(channel: string, payload?: unknown): void {
    if (mainWindow && !mainWindow.isDestroyed()) mainWindow.webContents.send(channel, payload);
  }

  // Terminal consent: a separate review window showing the exact command, defaulting to "Don't run".
  // It closes (declining) the moment the session ends or the terminal permission is withdrawn.
  const commandPrompt = new CommandPrompt({
    ...commandPromptPaths(__dirname),
    devTools: !app.isPackaged,
    onEndSession: () => endHostSession(true),
  });

  async function confirmCommand(command: string): Promise<boolean> {
    if (!hostSession.isActive || !hostSession.currentGrants.terminal) return false;
    // The host allowed the terminal for this whole approved session: no per-command review.
    const granted = hostSession.currentGrants;
    if (granted.terminal && granted.terminalSession === true) return true;
    const helperName = hostSession.helperName;
    const approved = await commandPrompt.ask(helperName, command);
    return approved && hostSession.isActive && !hostSession.isPaused && hostSession.currentGrants.terminal && hostSession.helperName === helperName;
  }

  function endHostSession(notifyRenderer: boolean): void {
    clearProject();
    lifetime++;
    clearTimeout(deviceTimer);
    deviceTimer=undefined;
    if(device)recording.clear();
    device?.reset();
    device=undefined;
    const wasActive = hostSession.isActive;
    internet?.close();
    hostTurn = undefined;
    parcels.cancel();
    hostSession.end();
    commandPrompt.cancel();
    hostInvite?.cancel();
    hostInvite = undefined;
    hostInviteDevice = undefined;
    hostSessionDevice = undefined;
    closeBanner();
    if (wasActive && notifyRenderer) send('host:forceEnd');
    updates.busyChanged();
  }

  function sessionInProgress(): boolean {
    return hostSession.isActive || hostInvite !== undefined || helper.connected || helperKey !== undefined;
  }

  // Fail closed when the person can no longer see or stop the session (screen
  // locked, computer suspended, main window's renderer gone): tear everything
  // down right away, then quit cleanly. Nothing in progress: leave the app alone.
  function interruptSessions(reason: string): void {
    lifetime++;
    history?.revoke();
    if (!sessionInProgress()) return;
    console.error(`Pairkite: ending session (${reason}).`);
    endHostSession(false);
    endHelperSession();
    app.quit();
  }

  // The main window's page reloaded or navigated: the renderer that held the peer
  // connection and the consent UI is gone, so nothing in progress may outlive it.
  function dropSessions(reason: string): void {
    lifetime++;
    history?.revoke();
    if (!sessionInProgress()) return;
    console.error(`Pairkite: ending session (${reason}).`);
    endHostSession(false);
    endHelperSession();
  }

  function endHelperSession(): void {
    internet?.close();
    if(helper.connected){
      recording.clear();
      archive(store=>store.end());
    }
    helperTurn = undefined;
    repairStatus=undefined;
    repairLateUntil=0;
    parcels.cancel();
    ownerHasControl = false;
    helperKey = undefined;
    helperKeyDevice = undefined;
    helperStage = undefined;
    helper = { connected: false, reconnecting: false, hostName: '', grants: { ...NO_GRANTS } };
    failPending('The session ended.');
    resetHelperWork();
    updates.busyChanged();
  }

  /** Every request still waiting for the other computer is answered now; a late reply is dropped. */
  function failPending(error: string): void {
    for (const [id, entry] of pending) {
      clearTimeout(entry.timer);
      entry.resolve({ ok: false, error });
      pending.delete(id);
    }
  }

  function resetHelperWork(keepRecording=false): void {
    if(helper.connected && !keepRecording)recording.interrupt();
    helperEpoch += 1;
    for (const release of handbackWaiters) release();
    workspace.reset();
  }

  // Updates: no network in dev, with a custom network.json, or while anything is in progress;
  // a running download stops the moment a session starts. Installs only on an explicit click.
  const updates = createAppUpdates({
    busy: sessionInProgress,
    async confirmTransition() {
      const win = mainWindow;
      if (!win || win.isDestroyed() || sessionInProgress()) return false;
      const epoch = lifetime;
      const confirmed = await migrateForOwner(path.join(app.getPath('userData'),'devices.bin'),safeStorage,dialog,
        () => win.webContents.executeJavaScript("({sounds:localStorage.getItem('session-sounds')!=='off',remember:localStorage.getItem('helperRemember')!=='off'})"), true);
      return confirmed && epoch === lifetime && !win.isDestroyed() && !sessionInProgress();
    },
    emit: (status) => send('updates:changed', status),
    customNetwork: () => {
      const result = networkConfig();
      return !!result.error || Object.keys(result.config ?? {}).length > 0;
    },
  });

  // ---- requests arriving from the local agent (helper side)
  async function handleLocalAgent(raw: unknown): Promise<unknown> {
    if((raw as DeviceRequest)?.kind==='device')return localDesktop(raw as DeviceRequest);
    const local = raw as LocalRequest;
    const guide = `${GUIDE_URI} (or --cli guide)`;
    if(local?.kind==='history')return getHistory().forAgent(local.offset);
    if (local?.kind === 'session') {
      const yielding=local.handoff===true;
      if((local.repair!==undefined||local.command!==undefined) && (!yielding||!validRequest(local.repair,local.command)||!validReason(local.reason)||!helper.grants.terminal||
         ownerHasControl||handbackWaiters.size))throw Error('Choose one listed repair, or command with the exact command, plus a short reason during a session with Run commands.');
      if(local.repair!==undefined&&(repairStatus?.result==='requested'||Date.now()<repairLateUntil))
        throw Error('An earlier admin request is still with the owner. Check remote_session().repair. Nothing new was sent.');
      if(yielding && (!helper.connected || helper.reconnecting || local.waitMs!==undefined))
        throw Error('Handoff needs an active remote session. Check remote_session.');
      const ms = yielding ? 4000 : local.waitMs ?? 0;
      if (!Number.isInteger(ms) || ms < 0 || ms > 60000) throw Error('Wait must be 0–60000 ms.');
      if (ms && helper.connected && !helper.reconnecting && ownerHasControl!==yielding) {
        if (handbackWaiters.size >= 16) throw Error('Too many waiting agents.');
        await new Promise<void>(resolve => {
          function release() {
            clearTimeout(timer);
            handbackWaiters.delete(release);
            resolve();
          }
          const timer = setTimeout(release, ms);
          handbackWaiters.add(release);
          if(yielding){
            if(local.repair)repairStatus={ticket:randomUUID(),repair:local.repair,...(local.command!==undefined?{command:local.command}:{}),result:'requested'};
            send('helper:handoff',{turn:helperTurn,repair:local.repair,command:local.command,reason:local.reason,ticket:local.repair?repairStatus?.ticket:undefined});
          }
        });
        if(yielding && (!ownerHasControl || !helper.connected || helper.reconnecting))
        {
          if(local.repair!==undefined&&repairStatus?.result==='requested'&&!ownerHasControl){
            repairStatus.result='unconfirmed';
            repairLateUntil=Date.now()+125000;
          }
          throw Error(local.repair!==undefined
            ? 'Handoff not confirmed yet. The owner may still see the request for 2 minutes, so check remote_session().repair before asking again.'+
              (local.repair===COMMAND?' An older Zoop on the other computer cannot show admin commands. It needs Zoop 0.6.5 or Zoop Lab 0.7.0-dev.3.':'')
            : 'Handoff unconfirmed. Check the session and ask the owner to use Take control before private work.');
        }
      }
      if (helper.connected && helper.reconnecting) {
        return { connected: false, stage: 'reconnecting', hint: helperStageHint('reconnecting'), guide };
      }
      if (helper.connected && ownerHasControl) return {
        connected:true, repair:repairStatus, stage:'owner-control', grants:{...NO_GRANTS}, helping:helper.hostName,
        hint:'The owner has control. Wait until they give it back. Recheck permissions, then take fresh snapshots. Never replay actions.'
      };
      return helper.connected
        ? { connected: true, repair:repairStatus, helping: helper.hostName, grants: helper.grants, screen: helper.screen }
        : helperStage
          ? { connected: false, stage: helperStage, hint: helperStageHint(helperStage), guide }
          : { connected: false, hint: DISCONNECTED_HINT, guide };
    }
    if (!helper.connected) throw new Error(`Pairkite is not connected to anyone yet. Nothing was sent. ${DISCONNECTED_HINT}`);
    if (helper.reconnecting) throw new Error(RECONNECTING_ERROR);
    if (ownerHasControl) throw new Error('The owner has control. Nothing was sent. Wait for them to give control back.');
    const agent=worker(local.kind==='engine'?local.request.agent:undefined);
    const epoch = helperEpoch;
    const sessionId = history?.current;
    // Checked per request: a multi-step run stops the moment the session, grants or connection change.
    async function sendEngineRequest(request: EngineRequest): Promise<unknown> {
      if (!helper.connected) throw new Error('The session ended. Nothing was sent.');
      if (helper.reconnecting) throw new Error(RECONNECTING_ERROR);
      const continuingVideo=request.op==='visual' && (request.action==='readVideo'||request.action==='endVideo') &&
        sessionId!==undefined && sessionId===history?.current && recording.status().recording;
      if (epoch !== helperEpoch && !continuingVideo) throw new Error('The session changed (connection or permissions). Nothing was sent; check state and try again.');
      const parsed = parseEngineRequest(request);
      const id = ++requestSeq;
      const start=performance.now();
      const stream=parsed.op==='visual' && parsed.action.endsWith('Video');
      if(!stream)send('helper:activity', { at: Date.now(), summary: (agent?agent+' · ':'')+describeRequest(parsed), outcome: 'sent' });
      const response = await new Promise<AgentResponse>((resolve) => {
        const timer = setTimeout(() => {
          pending.delete(id);
          resolve({ ok: false, error: 'The remote computer did not answer in time.' });
        }, stream ? 12000 : 15 * 60 * 1000);
        pending.set(id, { resolve, timer });
        send('helper:request', { id, request: parsed, turn: helperTurn });
      });
      if(parsed.op!=='visual'||(parsed.action==='point'||parsed.action==='gesture')||!response.ok)
        archive(store=>store.record(sessionId,parsed,response.ok,response.ok?response.result:undefined,Math.round(performance.now()-start),agent));
      if (!response.ok) throw new Error(response.error);
      return response.result;
    }
    async function capture(raw:Record<string,unknown>){
      const request=parseEngineRequest({...raw,format:'mp4'});
      if(request.op!=='visual'||!['photo','point','gesture','clip'].includes(request.action))throw Error('Invalid capture request');
      const response=await sendEngineRequest(request);
      if(epoch!==helperEpoch)throw Error('Session changed. Capture discarded.');
      const stored=await receiveCapture(request,response,()=>getHistory().mediaDir(sessionId),async step=>{
        const result=await sendEngineRequest(step);
        if(epoch!==helperEpoch)throw Error('Session changed. Capture discarded.');
        return result;
      },true);
      if(request.action!=='point'&&request.action!=='gesture')archive(store=>store.record(sessionId,request,true,undefined,undefined,agent));
      if(request.action==='photo'&&raw.savePhoto!==true&&stored&&typeof stored==='object')
        Reflect.deleteProperty(stored,'path');
      return stored;
    }
    if(local?.kind==='engine'&&local.request?.op==='visual'){
      if(local.request.action==='record-status')return recording.status();
      if(local.request.action==='record-stop')return recording.stop();
      if(local.request.action==='record-start')return recording.start(getHistory(),false,sendEngineRequest);
      return workspace.visual(local.request,capture);
    }
    return workspace.run(local, sendEngineRequest,windowId=>{
      if(!helper.screen||helper.screen==='off')throw Error('Screen sharing is off. Use accessible controls or shortcuts.');
      return capture({op:'visual',action:'photo',windowId,savePhoto:local.kind==='engine'&&local.request.savePhoto===true});
    });
  }

  // ---- renderer IPC. Only the main window's own page (top frame) may call these; a few also the banner's.
  function from(event: IpcMainInvokeEvent, window: BrowserWindow | undefined, page: string): boolean {
    return !!window && !window.isDestroyed() && isTrustedSender(event, window.webContents, page);
  }
  function handle(channel: string, fn: (...args: any[]) => unknown, allowBanner = false): void {
    ipcMain.handle(channel, (event: IpcMainInvokeEvent, ...args: unknown[]) => {
      const ok = from(event, mainWindow, mainPage) || (allowBanner && from(event, banner, bannerPage));
      if (!ok) throw new Error('Not allowed');
      if((device||asking)&&(channel==='host:invite'||channel==='helper:join'))throw Error('End local testing first.');
      if (updates.installing && (channel === 'host:invite' || channel === 'helper:join'))
        throw new Error('Pairkite is restarting to update.');
      try {
        return fn(...args);
      } finally {
        // Session state changes only through these handlers and the end* functions.
        updates.busyChanged();
      }
    });
  }

  // No arguments reach these: a silent reading, the one fixed Settings pane, a guarded relaunch.
  const accessibility = createAccessibility({
    platform: process.platform,
    isTrusted: (prompt) => systemPreferences.isTrustedAccessibilityClient(prompt),
    openUrl: (url) => shell.openExternal(url),
    busy: sessionInProgress,
    relaunch: () => {
      app.relaunch();
      app.quit();
    },
  });
  handle('app:config', () => ({
    platform: process.platform,
    version: app.getVersion(),
    network: networkConfig().config ?? {},
    networkError: networkConfig().error,
    agentCommand: agentCommand(),
  }));
  handle('app:copy', (text: unknown) => clipboard.writeText(String(text)));
  handle('app:localTrust', (on: unknown) => {
    if (typeof on === 'boolean') {
      setLocalTrust(on);
      if (!on && device && !deviceTimer) endHostSession(true);
    }
    return localTrusted();
  });
  handle('app:accessibility', () => accessibility.status());
  handle('app:accessibility:open', () => accessibility.open());
  handle('app:screenPermission',()=>process.platform==='darwin' ? systemPreferences.getMediaAccessStatus('screen') : 'granted');
  handle('app:screenSettings',async()=>{
    if(process.platform==='darwin')await requestScreen();
  });
  handle('app:micPermission',()=>process.platform==='darwin' ? systemPreferences.getMediaAccessStatus('microphone') : 'granted');
  // Ask macOS the first time; after a refusal only Settings can turn it on.
  handle('app:micSettings',async()=>{
    if(process.platform!=='darwin')return;
    if(systemPreferences.getMediaAccessStatus('microphone')==='not-determined'&&await systemPreferences.askForMediaAccess('microphone'))return;
    if(systemPreferences.getMediaAccessStatus('microphone')!=='granted')
      await shell.openExternal('x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone');
  });
  handle('app:relaunch', () => accessibility.relaunch());
  // Agent setup: read-only status, or an explicit, natively confirmed registration via the agent's official CLI.
  // One-click registration only in the installed app, so a dev checkout never writes its own path into agent configs.
  handle('app:setup', setupHandler(() => mainWindow, agentCommand, app.isPackaged));
  // No arguments: the source, the URL and the installer are all fixed in main.
  handle('updates:status', async () => updates.status());
  handle('updates:check', () => updates.check());
  handle('updates:apply', () => updates.apply());

  // Remembered devices. Only on the person's own click: never listens or connects by itself.
  // Created on first use, which is always after ready (safeStorage needs it).
  let deviceStore: DeviceStore | undefined;
  function devices(): DeviceStore {
    deviceStore ??= new DeviceStore(path.join(app.getPath('userData'), 'devices.bin'), {
      // Linux without a keyring falls back to a hard-coded key: treat that as unavailable.
      available: () =>
        safeStorage.isEncryptionAvailable() && !(process.platform === 'linux' && safeStorage.getSelectedStorageBackend() === 'basic_text'),
      encrypt: (text) => safeStorage.encryptString(text),
      decrypt: (data) => safeStorage.decryptString(data),
    });
    return deviceStore;
  }
  function tryRemember(fn: () => void): boolean {
    try {
      fn();
      return true;
    } catch (error) {
      console.error('Pairkite: could not save remembered devices:', error instanceof Error ? error.message : error);
      return false;
    }
  }
  // Public fields only: the pairing secrets never cross IPC.
  handle('devices:home', (unlock?: unknown) => devices().home(process.platform === 'darwin', unlock === true));
  handle('devices:forget', (id: unknown) => {
    if (!isDeviceId(id)) return false;
    let forgotten = false;
    tryRemember(() => {
      forgotten = devices().forget(id);
    });
    if (!forgotten) return false;
    // A pending reconnect for it stops; a running session continues but is no longer recorded.
    if (hostInviteDevice === id && !hostSession.isActive) endHostSession(false);
    if (hostSessionDevice === id) hostSessionDevice = undefined;
    if (helperKeyDevice?.id === id) endHelperSession();
    return true;
  });

  handle('host:invite', (deviceId?: unknown) => {
    endHostSession(false);
    if (deviceId !== undefined && deviceId !== null) {
      // Reconnect: the same one-shot, expiring, fresh-transcript invite, keyed from the stored pairing secret.
      const record = devices().get(deviceId, 'host');
      if (!record) throw new Error('That device is no longer remembered.');
      const key = InviteKey.fromPairSecret(record.secret);
      hostInvite = new HostInvite(key);
      hostInviteDevice = record.id;
      return { invite: '', peerId: key.peerId, expiresAt: hostInvite.expiresAt };
    }
    const { key, invite } = InviteKey.generate();
    hostInvite = new HostInvite(key);
    return { invite, peerId: key.peerId, expiresAt: hostInvite.expiresAt };
  });
  handle('host:cancel', () => endHostSession(false));
  handle('host:check', (transcript: string, proof: unknown) => {
    if (!hostInvite) return { ok: false, reason: 'Not sharing right now.', inviteClosed: true };
    clearProject();
    const checked = hostInvite.checkHelper(String(transcript), proof);
    if (!checked.ok || !hostInviteDevice) return checked;
    const record = devices().get(hostInviteDevice, 'host');
    return record ? { ...checked, saved: { name: record.name, grants: parseGrants(record.grants) } } : checked;
  });
  handle('host:project', async (clear:boolean) => {
    const win=mainWindow;
    const allowed=()=>!!hostInvite || (hostSession.isActive && hostSession.currentGrants.terminal);
    if(process.platform!=='darwin' || !win || !allowed())return;
    if(clear===true){clearProject();return;}
    if(pickingFolder || (hostSession.isActive && !hostSession.ownerControl))throw Error('Take control to choose a folder.');
    const token=++folderEpoch;
    pickingFolder=true;
    const selection=await dialog.showOpenDialog(win,{
      title:'Choose a project for this session',properties:['openDirectory'],buttonLabel:'Use folder',
      message:'New commands can use this path as ZOOP_PROJECT. This does not limit access to this folder.'
    }).finally(()=>{pickingFolder=false;});
    if(token!==folderEpoch || !allowed())return;
    if(!selection.canceled && selection.filePaths[0])projectFolder=selection.filePaths[0];
    return projectFolder && (path.basename(projectFolder)||'/');
  });
  // Every connection, remembered or not, needs a verified proof and this explicit approval.
  handle('host:approve', (transcript: string, helperName: unknown, grants: unknown, remember?: unknown) => {
    if(pickingFolder)throw Error('Finish choosing a folder first.');
    if (!hostInvite) throw new Error('Not sharing right now.');
    const proof = hostInvite.approve(String(transcript));
    const deviceId = hostInviteDevice;
    hostInvite = undefined;
    hostInviteDevice = undefined;
    // On reconnect the helper is named by our own record, never by what it claims now.
    const record = deviceId ? devices().get(deviceId, 'host') : undefined;
    const name = record ? record.name : cleanName(helperName, 'Helper');
    const granted = hostSession.start(name, grants);
    folderEpoch++;
    if(!granted.terminal)clearProject();
    showBanner();
    if (record) {
      hostSessionDevice = record.id;
      const saved = tryRemember(() => devices().touch(record.id, granted));
      return saved ? { proof, grants: granted, deviceId: record.id } : { proof, grants: granted, saveFailed: true, deviceId: record.id };
    }
    if (remember !== true || deviceId) return { proof, grants: granted };
    // First pairing the host opted to remember: a new device-specific secret, sent once in the welcome.
    const pairSecret = newPairSecret();
    let id = '';
    if (!tryRemember(() => (id = devices().add({ role: 'host', name, secret: pairSecret, grants: granted })))) {
      return { proof, grants: granted, saveFailed: true };
    }
    hostSessionDevice = id;
    return { proof, grants: granted, pairSecret, deviceId: id };
  });
  handle('host:grants', (grants: unknown) => {
    const before = hostSession.currentGrants;
    const updated = hostSession.setGrants(grants);
    if(!updated.terminal)clearProject();
    // Any withdrawn permission invalidates host work, including a command awaiting review.
    if (grantsReduced(before, updated)) { device?.reset(); commandPrompt.cancel(); }
    if (hostSessionDevice) {
      const id = hostSessionDevice;
      tryRemember(() => devices().touch(id, updated));
    }
    updateBanner();
    return updated;
  });
  // The approved session's connection dropped ('reconnecting') or proved live and resynced ('live').
  // Paused: running and queued work and any command review stop; grants, banner and End stay.
  handle('host:connection', (state: unknown) => {
    if (!hostSession.isActive) return undefined;
    if (state === 'reconnecting') {
      if (hostSession.pause()) commandPrompt.cancel();
    } else if (state === 'live') hostSession.resume();
    else throw new Error('Unknown state');
    updateBanner();
    return hostSession.currentGrants;
  });
  handle('host:end', () => endHostSession(false));
  function getHistory(){
    if(!history)throw Error('History unavailable. Check storage permissions.');
    return history;
  }
  handle('files:save',(data:unknown,turn:unknown)=>{
    const allowed=(hostSession.isActive && hostSession.ownerControl && !hostSession.isPaused && turn===hostTurn) ||
      (helper.connected && !helper.reconnecting && ownerHasControl && turn===helperTurn);
    if(!allowed || typeof turn!=='string'||turn.length!==36){
      parcels.cancel();
      throw Error('Transfer unavailable');
    }
    return parcels.write(data,turn,app.getPath('downloads'));
  });
  handle('history:list',()=>getHistory().list());
  // The standalone CLI owns its own archive and lock. Only offer a folder
  // shortcut when it exists, never claim or clean up that profile here.
  function cliArchive(){
    try{
      let dir=app.getPath('appData');
      for(const part of ['Zoop CLI','peer','history']){
        dir=path.join(dir,part);
        if(!lstatSync(dir).isDirectory())return;
      }
      return dir;
    }catch{return undefined;}
  }
  handle('history:library',()=>({visits:getHistory().library(),cli:!!cliArchive()}));
  handle('history:folder',async(id?:string)=>{
    const dir=id==='cli'?cliArchive():getHistory().folder(id);
    if(!dir || await shell.openPath(dir))throw Error('Could not open folder.');
  });
  handle('history:read',(id:string,offset:number)=>getHistory().read(id,offset));
  handle('history:allow',(id:string,enabled:boolean)=>getHistory().allow(id,enabled));
  handle('history:open',(id:string,name:string)=>shell.openPath(getHistory().openFile(id,name)));
  handle('history:deleteRecording',(id:string,name:string)=>getHistory().deleteRecording(id,name));
  handle('history:clear',(id:string)=>getHistory().clear(id));
  handle('history:play',(id:string,name:string)=>{
    if(typeof name!=='string'||!/\.(webm|mp4)$/.test(name))throw Error('Invalid video.');
    return pathToFileURL(getHistory().openFile(id,name)).href;
  });
  handle('history:reveal',(id:string,name:string)=>shell.showItemInFolder(getHistory().openFile(id,name)));
  handle('visual:allowVideo',(on:boolean)=>visual.allowVideo(on===true));
  handle('visual:videoData',(id:string,data:unknown)=>visual.videoData(id,data));
  handle('video:command',(action:unknown)=>{
    if(action!=='start'&&action!=='stop'&&action!=='status')throw Error('Invalid recording command.');
    return handleLocalAgent({kind:'engine',request:{op:'visual',action:'record-'+action}});
  });
  handle('visual:watchEpoch',()=>visual.watchEpoch);
  handle('visual:armMic',()=>visual.armMic());
  handle('visual:micOff',()=>{visual.micEnabled=false;updateBanner();});
  handle('visual:armSound',()=>visual.armSound());
  handle('visual:arm',()=>visual.arm());
  handle('visual:started',()=>visual.started());
  handle('visual:stop',()=>visual.stop(),true);
  handle('visual:deliver',(id:string,data:unknown)=>visual.deliver(id,data));
  handle('host:request', (request: unknown, turn?: string) => !device && turn === hostTurn
    ? hostSession.handle(request)
    : {ok:false, error:'Control changed. Nothing was sent. Update both apps and check the session.'});
  function changeControl(local:unknown) {
    if (!hostSession.isActive || typeof local!=='boolean' || hostSession.ownerControl===local) return;
    if (!local && (hostSession.isPaused || pickingFolder || repairing)) return;
    hostTurn = randomUUID();
    parcels.cancel();
    hostSession.takeControl(local);
    if(device){
      if(visual.consent==='recording')recording.handoff(local);
      else recording.interrupt();
    }
    device?.reset();
    commandPrompt.cancel();
    updateBanner();
    send('host:controlChanged', {local,turn:hostTurn,screen:visual.consent});
  }
  handle('helper:receipt',(ticket:string,repair:string,result:unknown,turn:string,exitCode?:unknown,output?:unknown)=>{
    if(!helper.connected||!ownerHasControl||turn!==helperTurn||!repairStatus||repairStatus.ticket!==ticket||
       repairStatus.repair!==repair||!repairResult(result)||
       !(repairStatus.result==='requested'||repairStatus.result==='unconfirmed'&&Date.now()<repairLateUntil))return;
    repairLateUntil=0;
    Object.assign(repairStatus,receipt(repair,result,exitCode,output));
    getHistory().repair(repair,repairStatus.result,repairStatus.output,repairStatus.command,repairStatus.exitCode);
  });
  handle('host:repair',async(id:unknown,token:string,command?:unknown)=>{
    if(!validRequest(id,command)||token!==hostTurn||!hostSession.currentGrants.terminal)throw Error('Repair unavailable.');
    if(!hostSession.ownerControl||hostSession.isPaused||repairing||!mainWindow?.isFocused())throw Error('Take control first.');
    const turn=hostTurn;
    repairing=true;
    try{
      if(id===COMMAND)return await runCommand(command as string);
      await runRepair(id as Exclude<Repair,typeof COMMAND>);
      if(turn!==hostTurn||!hostSession.ownerControl)throw Error('Control changed.');
      return true;
    }finally{repairing=false}
  });
  handle('host:web',(site:unknown)=>{
    if(!mainWindow?.isFocused()||!hostSession.ownerControl||hostSession.isPaused||!hostSession.currentGrants.interact)throw Error('Take control and enable Use your apps first.');
    web.enable(site);
    return true;
  });
  handle('host:control',changeControl,true);
  handle('helper:control', (local:unknown, turn:unknown, screen:unknown) => {
    if (!helper.connected || typeof local!=='boolean' || typeof turn!=='string' || turn.length!==36) return;
    if(!local&&repairStatus?.result==='requested')repairStatus.result='unconfirmed';
    if(!local)repairLateUntil=0;
    helperTurn = turn;
    parcels.cancel();
    ownerHasControl = local;
    const state=parseScreenState(screen);
    helper.screen=local || helper.reconnecting ? 'off' : state;
    const continuing=state==='recording' && !helper.reconnecting && helper.grants.view;
    // Cancel the old turn before resuming. Otherwise failPending also
    // cancels the first video pull of the new turn.
    failPending('Control changed. Check the result before taking any further action.');
    resetHelperWork(continuing);
    if(continuing)recording.handoff(local);
  });
  handle('banner:end', () => endHostSession(true), true);
  handle(
    'banner:focus',
    (sharing:unknown) => {
      if (!mainWindow || mainWindow.isDestroyed()) return;
      if (mainWindow.isMinimized()) mainWindow.restore();
      mainWindow.show();
      mainWindow.focus();
      if(sharing===true && hostSession.isActive) send('host:showSharing',true);
    },
    true,
  );
  // Only a strict `true` collapses; anything else expands.
  handle('banner:collapse', (collapsed: unknown) => setBannerMode(collapsed === true ? 'collapsed' : 'expanded'), true);

  handle('helper:join', (invite: unknown, deviceId?: unknown) => {
    endHelperSession();
    if (deviceId !== undefined && deviceId !== null) {
      const record = devices().get(deviceId, 'helper');
      if (!record) throw new Error('That computer is no longer remembered.');
      helperKey = InviteKey.fromPairSecret(record.secret);
      helperKeyDevice = { id: record.id, name: record.name };
      return { peerId: helperKey.peerId, name: record.name };
    }
    helperKey = InviteKey.fromInvite(String(invite));
    return { peerId: helperKey.peerId };
  });
  handle('helper:proof', (transcript: string) => {
    if (!helperKey) throw new Error('No invite');
    return { proof: helperKey.proof('helper', String(transcript)), code: helperKey.verificationCode(String(transcript)) };
  });
  handle(
    'helper:verifyHost',
    (transcript: string, proof: unknown, hostName: unknown, grants: unknown, pairSecret?: unknown, remember?: unknown) => {
      if (!helperKey || !helperKey.verify('host', String(transcript), proof)) {
        endHelperSession();
        return false;
      }
      const device = helperKeyDevice;
      helperKey = undefined;
      helperKeyDevice = undefined;
      helperStage = undefined;
      const name = device ? device.name : cleanName(hostName, 'Remote computer');
      helper = { connected: true, reconnecting: false, hostName: name, grants: parseGrants(grants) };
      resetHelperWork();
      // Saving never fails the pairing; problems show on the home screen.
      // The saved id (if any) lets the window offer Reconnect if this connection is lost.
      let deviceId: string | undefined;
      if (device) {
        tryRemember(() => devices().touch(device.id));
        deviceId = device.id;
      }
      // A pairing secret is taken only with the first valid host proof of a fresh invite, and only if this person opted in.
      else if (remember === true && isPairSecret(pairSecret)) {
        tryRemember(() => (deviceId = devices().add({ role: 'helper', name, secret: pairSecret })));
      }
      recording.clear();
      archive(store=>store.begin(name,deviceId));
      return { deviceId };
    },
  );
  handle('helper:screen', (raw:unknown) => {
    if (!helper.connected || helper.reconnecting) return;
    const state=parseScreenState(raw);
    if(ownerHasControl){
      if(state && state!=='recording')recording.interrupt();
    }else if(state)helper.screen=state;
  });
  handle('helper:grants', (grants: unknown) => {
    if (!helper.connected) return;
    const next = parseGrants(grants);
    if (JSON.stringify(next) !== JSON.stringify(helper.grants)) {
      // Expire pending actions even on new grants. A running video may continue
      // on the same session only when nothing has been revoked.
      if (grantsReduced(helper.grants,next)) resetHelperWork(ownerHasControl && next.view);
      else { helperEpoch++; workspace.reset(true); }
    }
    helper.grants = next;
  });
  // 'reconnecting': the connection dropped. Pending requests fail now and the agent's work resets.
  // 'live': the same channel proved live and the host resent its current grants.
  handle('helper:connection', (state: unknown, grants?: unknown) => {
    if (!helper.connected) return false;
    if (state === 'reconnecting') {
      if (!helper.reconnecting) {
        helper.reconnecting = true;
        if(helper.screen) helper.screen='off';
        failPending(INTERRUPTED_ERROR);
        resetHelperWork();
      }
      return true;
    }
    if (state !== 'live') return false;
    helper = { ...helper, reconnecting: false, grants: parseGrants(grants) };
    resetHelperWork();
    return true;
  });
  handle('helper:respond', (id: number, response: AgentResponse) => {
    const entry = pending.get(id);
    if (!entry) return;
    clearTimeout(entry.timer);
    pending.delete(id);
    entry.resolve(response && typeof response === 'object' && 'ok' in response ? response : { ok: false, error: 'Malformed response' });
  });
  handle('helper:end', () => endHelperSession());
  // Only an allowlisted code; anything else clears it. Ignored once connected.
  // 'reconnecting' is main's own state and never taken from the page.
  handle('helper:stage', (stage: unknown) => {
    const parsed = parseHelperStage(stage);
    helperStage = helper.connected || parsed === 'reconnecting' ? undefined : parsed;
  });

  let quitting = false;
  let tray: Tray | undefined;
  /** Hides the window and, on a Mac, the Dock icon. Zoop keeps running for local agents. */
  function hideMain(): void {
    mainWindow?.hide();
    app.dock?.hide();
  }
  /** Windows has no Dock: a background start keeps a tray icon to reopen or quit Zoop. */
  async function ensureTray(): Promise<void> {
    if (process.platform !== 'win32' || tray) return;
    const icon = await app.getFileIcon(process.execPath, { size: 'small' });
    if (tray || quitting) return;
    tray = new Tray(icon);
    tray.setToolTip('Zoop');
    tray.setContextMenu(Menu.buildFromTemplate([
      { label: 'Open Zoop', click: () => mainWindow?.show() },
      { type: 'separator' },
      { label: 'Quit Zoop', click: () => app.quit() },
    ]));
    tray.on('click', () => mainWindow?.show());
  }
  // ---- windows
  function createMainWindow(): void {
    mainWindow = new BrowserWindow({
      width: 920,
      height: 640,
      minWidth: 760,
      minHeight: 540,
      show: false,
      title: 'Zoop',
      backgroundColor: '#00000000',
      titleBarStyle: process.platform === 'darwin' ? 'hiddenInset' : 'default',
      vibrancy: process.platform === 'darwin' ? 'sidebar' : undefined,
      backgroundMaterial: process.platform === 'win32' ? 'mica' : undefined,
      autoHideMenuBar: true,
      webPreferences: secureWebPreferences(),
    });
    mainWindow.loadFile(mainPage);
    if (background) {
      app.dock?.hide();
      void ensureTray().catch(() => mainWindow?.show());
    } else mainWindow.once('ready-to-show', () => mainWindow?.show());
    mainWindow.on('show', () => void app.dock?.show());
    // On a Mac, or on Windows with a tray icon, closing the window keeps Zoop running
    // for local agents. Quit ends it.
    mainWindow.on('close', (event) => {
      if ((process.platform === 'darwin' || tray) && !quitting) {
        event.preventDefault();
        hideMain();
      }
    });
    mainWindow.on('closed', () => {
      mainWindow = undefined;
      app.quit();
    });
    // The renderer holds the peer connection and the consent UI; without it the person cannot see or stop anything.
    mainWindow.webContents.on('render-process-gone', (_event, details) => {
      helperStage = undefined;
      interruptSessions(`window ${details.reason}`);
    });
    // A reload (any newly committed document) or a failed load discards that renderer state just the same.
    // Blocked navigations never commit, so they don't end anything.
    mainWindow.webContents.on('did-navigate', () => {
      helperStage = undefined;
      dropSessions('window reloaded');
    });
    mainWindow.webContents.on('did-fail-load', (_event, code, _desc, _url, isMainFrame) => {
      if (!isMainFrame || code === ERR_ABORTED) return;
      helperStage = undefined;
      dropSessions('window failed to load');
    });
  }

  function showBanner(): void {
    if (banner && !banner.isDestroyed()) {
      updateBanner();
      return;
    }
    watchBannerDisplays();
    bannerMode = 'expanded';
    const bounds = bannerLast
      ? resizeAnchored(bannerLast, 'expanded', screen.getDisplayMatching(bannerLast).workArea)
      : defaultBannerBounds(screen.getPrimaryDisplay().workArea);
    bannerLast = bounds;
    const b = new BrowserWindow({
      ...bounds,
      frame: false,
      resizable: false,
      movable: true,
      minimizable: false,
      maximizable: false,
      fullscreenable: false,
      skipTaskbar: true,
      alwaysOnTop: true,
      show: false,
      transparent: true,
      backgroundColor: '#00000000',
      hasShadow: true,
      // Never takes keyboard focus or activates the app; clicks and drags still work.
      // On macOS a non-activating panel also floats over full-screen apps.
      focusable: false,
      acceptFirstMouse: true,
      type: process.platform === 'darwin' ? 'panel' : undefined,
      webPreferences: secureWebPreferences(),
    });
    banner = b;
    b.setAlwaysOnTop(true, 'screen-saver');
    b.setVisibleOnAllWorkspaces(true, { visibleOnFullScreen: true });
    // A banner that cannot show its page is an invisible session: end it like a closed banner.
    // Only for the current banner, so a replaced one can never end a newer session.
    const failed = () => {
      if (banner === b && hostSession.isActive) endHostSession(true);
    };
    b.loadFile(bannerPage).then(
      () => {
        // After the first load, a reload (newly committed document) blanks the banner's state.
        b.webContents.on('did-navigate', failed);
      },
      failed,
    );
    b.webContents.on('did-fail-load', (_event, code, _desc, _url, isMainFrame) => {
      if (isMainFrame && code !== ERR_ABORTED) failed();
    });
    // showInactive: the banner must never take the keyboard away from the person.
    b.once('ready-to-show', () => {
      if (b.isDestroyed()) return;
      b.showInactive();
      updateBanner();
    });
    // Dragged natively (the page's drag regions): once it comes to rest, pull it wholly
    // back onto the display it mostly sits on, so End can always be reached.
    let settle: NodeJS.Timeout | undefined;
    b.on('move', () => {
      clearTimeout(settle);
      settle = setTimeout(() => settleBanner(b), 250);
    });
    b.webContents.on('render-process-gone', failed);
    b.on('closed', () => {
      clearTimeout(settle);
      if (banner !== b) return;
      banner = undefined;
      // Closing the banner any other way still ends the session: no invisible sessions.
      if (hostSession.isActive) endHostSession(true);
    });
  }

  function syncOverlay(refresh = false): void {
    const grants = hostSession.currentGrants;
    const remote = Boolean(banner && hostSession.isActive && !hostSession.isPaused &&
      !hostSession.ownerControl && (grants.interact || grants.terminalSession));
    controlOverlay.setActive(remote,refresh);
    // A local operator may be typing the next CLI command. Keep manual pause available.
    presence.setActive(remote && !device);
  }

  function updateBanner(): void {
    syncOverlay();
    if (banner && !banner.isDestroyed()) {
      banner.webContents.send('banner:state', {
        helperName: hostSession.helperName,
        grants: hostSession.currentGrants,
        mic: visual.micEnabled,
        capture: visual.status,
        resumeScreen: visual.consent,
        running: !!running,
        collapsed: bannerMode === 'collapsed',
        reconnecting: hostSession.isPaused,
        local: hostSession.ownerControl,
      });
    }
  }

  /** Bar <-> pill: the window itself resizes, keeping the edge nearest the screen edge in place. */
  function setBannerMode(mode: BannerMode): void {
    const b = banner;
    if (!b || b.isDestroyed()) return;
    if (mode === bannerMode) return updateBanner();
    const current = b.getBounds();
    const next = resizeAnchored(current, mode, screen.getDisplayMatching(current).workArea);
    bannerMode = mode;
    updateBanner();
    b.setBounds(next);
    bannerLast = next;
  }

  /** Keeps the current banner at its mode's size, wholly inside the work area of its display. */
  function settleBanner(b: BrowserWindow): void {
    if (b !== banner || b.isDestroyed()) return;
    const current = b.getBounds();
    const next = clampToArea({ ...current, ...BANNER_SIZE[bannerMode] }, screen.getDisplayMatching(current).workArea);
    if (!sameRect(current, next)) b.setBounds(next);
    bannerLast = next;
  }

  // Resolution, scaling, Dock/taskbar or arrangement changes, and a display unplugged under the banner.
  function watchBannerDisplays(): void {
    if (bannerDisplaysWatched) return;
    bannerDisplaysWatched = true;
    const resettle = () => {
      if (banner) {
        settleBanner(banner);
        syncOverlay(true);
      }
    };
    screen.on('display-metrics-changed', resettle);
    screen.on('display-removed', resettle);
    screen.on('display-added', resettle);
  }

  function closeBanner(): void {
    presence.setActive(false);
    controlOverlay.setActive(false);
    const b = banner;
    banner = undefined;
    if (b && !b.isDestroyed()) b.destroy();
  }

  app.on('second-instance', () => {
    if (mainWindow) {
      if (mainWindow.isMinimized()) mainWindow.restore();
      mainWindow.show();
      mainWindow.focus();
    }
  });

  app.on('web-contents-created', (_event, contents: WebContents) => {
    contents.setWindowOpenHandler(() => ({ action: 'deny' }));
    contents.on('will-navigate', (event) => event.preventDefault());
    contents.on('will-attach-webview', (event) => event.preventDefault());
  });

  app.on('window-all-closed', () => { if (!argv.includes('--prepare-zoop-migration')) app.quit(); });
  app.on('activate', () => {
    mainWindow?.show();
  });
  app.on('before-quit', () => {
    quitting = true;
    tray?.destroy();
    tray = undefined;
    endHostSession(false);
    endHelperSession();
    updates.stop();
    agentIpc?.stop();
  });

  app.whenReady().then(async () => {
    if(argv.includes('--prepare-zoop-migration')){
      try {
        await migrateForOwner(path.join(app.getPath('userData'),'devices.bin'),safeStorage,dialog,async()=>{
          const page=new BrowserWindow({show:false,webPreferences:{sandbox:true,contextIsolation:true,nodeIntegration:false,devTools:false}});
          try {
            await page.loadFile(bannerPage);
            return await page.webContents.executeJavaScript("({sounds:localStorage.getItem('session-sounds')!=='off',remember:localStorage.getItem('helperRemember')!=='off'})");
          } finally {page.destroy();}
        });
      }catch{dialog.showErrorBox('Zoop migration','Migration failed. The original profile was retained. Choose a new file and check secure storage.');}
      app.quit();
      return;
    }
    session.defaultSession.setPermissionRequestHandler((wc, permission, callback, details) => {
      if(permission==='media'){
        const types='mediaTypes' in details?details.mediaTypes:undefined;
        return callback(details.isMainFrame && types?.length===1 && types[0]==='audio' && visual.microphone(wc,true));
      }
      callback(visual.mayCapture(wc,permission));
    });
    session.defaultSession.setPermissionCheckHandler((wc,permission,_origin,details) =>
      permission==='media' ? details.mediaType==='audio' && visual.microphone(wc,false) : visual.mayCapture(wc,permission));
    visual.install(session.defaultSession);
    try{history=new History(path.join(app.getPath('userData'),'History-v1'));}catch{console.error('Local history unavailable.');}
    agentIpc = new AgentIpcServer(app.getPath('userData'), handleLocalAgent);
    try {
      await agentIpc.start();
    } catch (error) {
      console.error('Pairkite: local agent channel unavailable:', error);
    }
    createMainWindow();
    powerMonitor.on('lock-screen', () => interruptSessions('screen locked'));
    powerMonitor.on('suspend', () => interruptSessions('system suspend'));
    updates.start();
  });

  // An explicit --user-data-dir is passed on as one argument, so agents reach this window's
  // profile (its IPC endpoint) and never the default one. No environment variables involved.
  function agentCommand(): { command: string; args: string[] } {
    return buildAgentCommand({
      execPath: process.execPath,
      appPath: app.isPackaged ? undefined : app.getAppPath(),
      userDataDir: app.commandLine.hasSwitch('user-data-dir') ? path.resolve(app.getPath('userData')) : undefined,
    });
  }

  // Read once: a broken network.json blocks sharing and joining until it is fixed and the app restarts.
  function networkConfig(): NetworkConfigResult {
    if (!network) {
      network = loadNetworkConfig(path.join(app.getPath('userData'), 'network.json'));
      if (network.error) console.error('Pairkite: network.json is invalid:', network.error);
    }
    return network;
  }
}

// A blocked or superseded navigation; the current document stays as it was.
const ERR_ABORTED = -3;

function secureWebPreferences(): Electron.WebPreferences {
  return {
    preload: path.join(__dirname, 'preload.js'),
    contextIsolation: true,
    sandbox: true,
    nodeIntegration: false,
    webSecurity: true,
    spellcheck: false,
    devTools: !app.isPackaged,
  };
}
