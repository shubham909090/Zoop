import {COMMAND,recipe,isRepair,validReason,validRequest,cleanOutput,result as repairResult,type Repair,type RepairResult} from '../shared/repairs';
import {exchangeUI} from './fileExchange';
import {dial} from './dial';
// Window UI and the WebRTC side of both roles. Invite proofs and grant enforcement live in the
// main process; this page moves messages and shows people what is happening.
import { Peer } from 'peerjs';
import type { HarborApi } from '../preload/preload';
import { type Grants, type ScreenState, parseScreenState, HELLO_TIMEOUT_MS, PROTOCOL_VERSION, checkHello, cleanName, isInviteCode, parseGrants } from '../shared/protocol';
import { WatchHost } from '../shared/watch';
import { LookFar, LookHost } from '../shared/live';
import { initVisual } from './visual';
import { AccessWatch, type AxReading, axRow } from './accessWatch';
import { computersView } from './computers';
import { routinesView } from './routines';
import { linkCode } from '../shared/computers';
import { Attempt, JOIN_REFUSED_TEXT, type WaitStage, joinControl, waitTimeoutText } from './joinFlow';
import { Link, type LinkState } from './link';
import { importRelay } from './relay';
import { noConnectionText, peerOptions, usesRelay } from './network';
import { type NoticeMark, Recovery, lostNotice, pausedCopy } from './recovery';
import { type SavedDevice, deviceTag, grantLabels, savedRows, sessionNote } from './saved';
import { updateLine } from './updateLine';
import type { HelperStage } from '../shared/helperStage';
import type { UpdateStatus } from '../shared/updates';
import type { Lets } from '../shared/computers';

declare global {
  interface Window {
    harbor: HarborApi;
  }
}

interface AppConfig {
  platform: string;
  version: string;
  network: { peerServer?: Record<string, unknown>; iceServers?: RTCIceServer[] };
  /** Set when network.json exists but cannot be used. Sharing and joining stay off until restart. */
  networkError?: string;
  /** What agents of this computer may do, when one was at work before this window loaded. */
  local?: { grants: Grants; quiet: boolean } | null;
  agentCommand: { command: string; args: string[] };
  /** What to do in System Settings of this macOS, so that Zoop may use apps. */
  accessSteps?: string;
}

const api = window.harbor;
const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
let config: AppConfig;
let peer: Peer | undefined;
let link: Link | undefined;
/** Same-channel recovery of the approved session, while there is one. */
let recovery: Recovery | undefined;
/** The invite or join in progress. Ending it clears its wait and silences its late events. */
let attempt: Attempt | undefined;
/** True while main is checking a pasted invite, so Join and Enter cannot start a second join. */
let joinPending = false;
let view = 'home';
let teardown: (() => void) | undefined;
let setupReturn = 'home';

type ClientId = 'claude' | 'codex';
interface ClientStatus {
  id: ClientId;
  name: string;
  scope: string;
  registration: 'registered' | 'not-registered' | 'unknown';
  canRegister: boolean;
  reason?: string;
  manualCommand: string;
  removeCommand: string;
  cliPath?: string;
}
interface SetupStatus {
  clients: ClientStatus[];
  t3Prompt: string;
  agentPrompt: string;
  jsonSnippet: string;
  localSnippet?: string;
  rawCommand: string;
}
type RegisterResult = { outcome: 'added' | 'cancelled' | 'exists' | 'unavailable' | 'failed'; message?: string; status: ClientStatus };

// ---------------------------------------------------------------- view helpers

import { historyView } from './history';
let historyPage: ReturnType<typeof historyView>;
let computers: ReturnType<typeof computersView>;
let routines: ReturnType<typeof routinesView>;
/** Agents of this computer work without asking. Their page is there, and home stays home. */
let quietLocal = false;

// No audio files, recording or network. Short rising/falling intervals complement the visible state.
let sound: AudioContext | undefined;
const sounds = $<HTMLInputElement>('sounds');
try { sounds.checked = localStorage.getItem('session-sounds') !== 'off'; } catch {}
sounds.onchange = () => {
  try { localStorage.setItem('session-sounds',sounds.checked?'on':'off'); } catch {}
  if (sounds.checked) cue(true);
};
function cue(rising:boolean) {
  if (!sounds.checked) return;
  try {
    const ctx = sound ??= new AudioContext();
    if (ctx.state !== 'running') void ctx.resume().catch(()=>{});
    for (const [i,freq] of (rising?[494,740]:[740,494]).entries()) {
      const t = ctx.currentTime + i*.075;
      const note = ctx.createOscillator(), gain = ctx.createGain();
      note.frequency.value = freq;
      gain.gain.setValueAtTime(0,t);
      gain.gain.linearRampToValueAtTime(.036,t+.009);
      gain.gain.exponentialRampToValueAtTime(.0001,t+.16);
      note.connect(gain).connect(ctx.destination);
      note.start(t);
      note.stop(t+.165);
    }
  } catch { /* Visual feedback always remains available. */ }
}

function show(name: string): void {
  if (view !== name) {
    if (name.endsWith('-active')) cue(true);
    else if (view?.endsWith('-active')) cue(false);
  }
  if (view === 'history' && name !== 'history') historyPage.close();
  $('home-tools').hidden = name !== 'home';
  view = name;
  document.querySelectorAll<HTMLElement>('main > [data-view]').forEach((el) => {
    el.hidden = el.dataset.view !== name;
  });
  document.body.dataset.view = name;
  $('back').hidden = !['agent-setup', 'history', 'computer', 'routine'].includes(name) && !(name === 'host-active' && quietLocal);
  if ($('names').matches(':popover-open')) $('names').hidePopover();
  // Every view starts at its top; focus below must not scroll it away again.
  document.querySelector('main')!.scrollTop = 0;
  syncAccessWatch();
  clearTimeout(screenPoll);
  screenRead++;
  if(name==='host-active'){
    $('pick-status').hidden=true;
    syncSharingControls();
  }
  if(name==='host-active'||name==='host-approve'){
    const prefix=name==='host-active'?'a':'g';
    $(prefix+'-screen-permission').hidden=config.platform!=='darwin';
    $(prefix+'-screen-settings').querySelector('small')!.textContent='Allow screen access in macOS first.';
  }
  if(name==='host-invite'||name==='host-active'||name==='host-approve')void checkScreenPermission();
  if (name === 'home') {
    updateInviteHint();
    void refreshSaved();
    void computers.look();
    void routines.look();
    if (focusOnHome) $(focusOnHome).focus({ preventScroll: true });
    focusOnHome = undefined;
    return;
  }
  if (name === 'history') {
    void historyPage.home();
    $('back').focus({ preventScroll: true });
    return;
  }
  if (name === 'computer') {
    void computers.look();
    $('back').focus({ preventScroll: true });
    return;
  }
  if (name === 'routine') {
    $('back').focus({ preventScroll: true });
    return;
  }
  // Never start on Allow: a stray Enter must not grant access.
  if (name === 'link-allow') {
    $('link-no').focus({ preventScroll: true });
    return;
  }
  if (name === 'host-approve') {
    $('approve-deny').focus({ preventScroll: true });
    return;
  }
  if (name === 'agent-setup') {
    const copy = $<HTMLButtonElement>('setup-agent-copy');
    (copy.disabled ? $('back') : copy).focus({ preventScroll: true });
    return;
  }
  const first = document.querySelector<HTMLElement>(`[data-view="${name}"] .primary:not(:disabled):not([hidden]), [data-view="${name}"] input`);
  first?.focus({ preventScroll: true });
}

/** Set before show('home') to return keyboard focus where the person left home. */
let focusOnHome: string | undefined;

function leaveSetup(): void {
  if (setupReturn === 'home') focusOnHome = 'choose-setup';
  show(setupReturn);
}

/** A section opened by the person scrolls just enough to show its contents. */
function revealOpenedDetails(): void {
  let opening: HTMLDetailsElement | undefined;
  const main = document.querySelector('main')!;
  main.addEventListener('click', (event) => {
    const summary = (event.target as Element).closest('summary');
    const details = summary?.parentElement;
    opening = details instanceof HTMLDetailsElement && !details.open ? details : undefined;
  });
  main.addEventListener(
    'toggle',
    (event) => {
      const details = event.target;
      if (details !== opening || !(details instanceof HTMLDetailsElement) || !details.open) return;
      opening = undefined;
      const tall = details.getBoundingClientRect().height > main.clientHeight - 72;
      const smooth = !matchMedia('(prefers-reduced-motion: reduce)').matches;
      details.scrollIntoView({ block: tall ? 'start' : 'nearest', behavior: smooth ? 'smooth' : 'auto' });
    },
    true,
  );
}

/** The one retry the notice offers, for failures a second try can fix. Never after a denial. */
let retryAction: (() => void) | undefined;

function notice(title: string, text: string, retry?: () => void, retryLabel = 'Try again', mark?: NoticeMark): void {
  retryAction = retry;
  $('notice-title').textContent = title;
  $('notice-text').textContent = text;
  // A retryable failure shows a retry mark, a final failure an alert, never a success check.
  $('notice-mark').dataset.kind = mark ?? (retry ? 'retry' : 'done');
  const retryButton = $<HTMLButtonElement>('notice-retry');
  retryButton.hidden = !retry;
  retryButton.disabled = false;
  retryButton.textContent = retryLabel;
  const done = $('notice-home');
  done.className = `${retry ? 'secondary' : 'primary'} big`;
  done.textContent = retry ? 'Not now' : 'Done';
  show('notice');
}

function runRetry(): void {
  const retry = retryAction;
  retryAction = undefined;
  $<HTMLButtonElement>('notice-retry').disabled = true;
  if (!retry || view !== 'notice') return;
  // Whatever the failed try left behind goes first, so the new one starts clean.
  stopNetwork();
  retry();
}

let repairRequest:{repair:Repair;command?:string;reason:string;ticket:string}|undefined;
let reviewDeadline=0;
let repairExpiry:ReturnType<typeof setTimeout>|undefined;
function clearRepair() {
  clearTimeout(repairExpiry);
  repairRequest=undefined;
  $('repair-panel').hidden=true;
}
let handoffAvailable=false;
let adminAvailable=false;
let controlTurn:string|undefined;
let files: ReturnType<typeof exchangeUI> | undefined;
function connectFiles(role:'host'|'helper',current:Link){
  files=exchangeUI(role,m=>{if(link===current && recovery?.state==='live')current.send(m)},api.saveParcel);
  files.enable(false);
  $('files-hold').hidden=role!=='host';
  $('files-hold').onclick=()=>api.host.control(true);
}
function stopNetwork(): void {
  clearRepair();
  handoffAvailable=false;
  adminAvailable=false;
  controlTurn=undefined;
  files?.enable(false);
  files=undefined;
  $('files-hold').hidden=true;
  far.disconnect();
  lookHost = undefined;
  $('watch-live').hidden = true;
  watchHost?.cancel();
  watchHost = undefined;
  recovery?.end();
  recovery = undefined;
  attempt?.end();
  attempt = undefined;
  teardown?.();
  teardown = undefined;
  link?.close();
  link = undefined;
  peer?.destroy();
  peer = undefined;
}

function peerErrorText(type: string): string {
  switch (type) {
    case 'peer-unavailable':
      return 'That invite is no longer active. Ask for a new one.';
    case 'network':
    case 'server-error':
    case 'socket-error':
    case 'socket-closed':
      return 'Could not reach the connection service. Check your internet and try again.';
    case 'browser-incompatible':
      return 'This system does not support peer-to-peer connections.';
    default:
      return `Connection problem (${type}).`;
  }
}

/**
 * Shows the approved session's connection on its active view. While reconnecting, End and
 * Disconnect stay where they are and keep working.
 */
function renderConnection(role: 'host' | 'helper', state: LinkState, log = true): void {
  const section = document.querySelector<HTMLElement>(`[data-view="${role}-active"]`)!;
  if (section.dataset.conn === state && log) return;
  section.dataset.conn = state;
  if(role==='host')syncSharingControls();
  if(role==='helper')$('helper-handoff').hidden=state!=='live'||!handoffAvailable||!$('helper-note').hidden;
  if(state!=='live'){
    files?.enable(false);
    clearRepair();
  }
  else if(files)files.enable(!$(role==='host'?'owner-note':'helper-note').hidden);
  const prefix = role === 'host' ? 'active' : 'helper';
  const copy = pausedCopy(role, state);
  $(`${prefix}-live-label`).textContent = copy.label;
  // Paused never says "is connected": the heading says it is reconnecting instead.
  $(role === 'host' ? 'active-verb' : 'helping-verb').textContent = copy.heading;
  const line = $(`${prefix}-conn`);
  line.hidden = state === 'live';
  line.textContent = copy.line;
  if (!log) return;
  addActivity(`${role}-activity`, {
    at: Date.now(),
    summary: state === 'reconnecting' ? 'Connection interrupted · work paused' : 'Reconnected',
    outcome: state === 'reconnecting' ? 'refused' : 'done',
  });
}

function addActivity(listId: string, entry: { at: number; summary: string; outcome: string; detail?: string }): void {
  const list = $(listId);
  list.querySelector('.empty')?.remove();
  const item = document.createElement('li');
  item.className = `outcome-${entry.outcome}`;
  const time = document.createElement('time');
  time.textContent = new Date(entry.at).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
  const text = document.createElement('span');
  text.textContent = entry.summary;
  item.append(time, text);
  if (entry.detail) {
    const detail = document.createElement('small');
    detail.textContent = entry.detail;
    item.append(detail);
  }
  list.prepend(item);
  while (list.children.length > 200) list.lastElementChild?.remove();
}

function resetActivity(listId: string, emptyText: string): void {
  const list = $(listId);
  list.replaceChildren();
  const empty = document.createElement('li');
  empty.className = 'empty';
  empty.textContent = emptyText;
  list.append(empty);
}

/** terminalSession is added only when commands are on and "For this session" is chosen. */
let beginSharing: ReturnType<typeof initVisual>;
const far = new LookFar();
let lookHost: LookHost | undefined;
let watchHost: WatchHost | undefined;
function readGrants(prefix: string): Grants {
  const grants = parseGrants({
    view: $<HTMLInputElement>(`${prefix}-view`).checked,
    interact: $<HTMLInputElement>(`${prefix}-interact`).checked,
    terminal: $<HTMLInputElement>(`${prefix}-terminal`).checked,
    files: $<HTMLInputElement>(`${prefix}-files`).checked,
  });
  delete grants.terminalSession;
  if (grants.terminal && $<HTMLInputElement>(`${prefix}-session`).checked) grants.terminalSession = true;
  return grants;
}

/** True only for an explicit terminalSession: true alongside terminal. */
function hasSession(grants: unknown, terminal: boolean): boolean {
  return terminal && (grants as { terminalSession?: unknown } | null)?.terminalSession === true;
}

function writeGrants(prefix: string, raw: unknown): void {
  const grants = parseGrants(raw);
  $<HTMLInputElement>(`${prefix}-view`).checked = grants.view;
  $<HTMLInputElement>(`${prefix}-interact`).checked = grants.interact;
  $<HTMLInputElement>(`${prefix}-terminal`).checked = grants.terminal;
  $<HTMLInputElement>(`${prefix}-files`).checked = grants.files === true;
  // With commands off, the switch rests on "For this session" so turning them on starts there.
  $<HTMLInputElement>(`${prefix}-session`).checked = grants.terminal ? hasSession(raw, true) : true;
  syncTerminalRows(prefix);
}

let selectedProject:string|undefined;
function renderMacRows(){
  if(config?.platform!=='darwin')return;
  for(const prefix of ['g','a']){
    $(prefix+'-access').hidden=accessWatch.current!=='off' || !$<HTMLInputElement>(prefix+'-view').checked;
    $(prefix+'-folder-help').hidden=!$<HTMLInputElement>(prefix+'-terminal').checked;
    $(prefix+'-folder').hidden=!$<HTMLInputElement>(prefix+'-terminal').checked;
    $(prefix+'-folder-name').textContent=selectedProject?'Project · '+selectedProject:'Project folder · Optional';
    const takeFirst=prefix==='a' && $('owner-note').hidden;
    $(prefix+'-choose').textContent=takeFirst?'Take control to edit':selectedProject?'Clear path':'Choose folder';
  }
}
let screenRead=0;
let screenPoll:number|undefined;
async function checkScreenPermission(){
  clearTimeout(screenPoll);
  const token=++screenRead;
  if(config?.platform!=='darwin' || !['host-invite','host-active','host-approve'].includes(view))return;
  const granted=await api.accessibility.screen().catch(()=>'unknown')==='granted';
  if(token!==screenRead)return;
  if(view==='host-invite'){
    $('prepare-screen').hidden=granted;
    refreshPreparation();
  }else{
    const prefix=view==='host-active'?'a':'g';
    const row=$(prefix+'-screen-permission');
    const focusSwitch=row.contains(document.activeElement);
    if(!granted && prefix==='g'){
      $<HTMLInputElement>('g-share').checked=false;
      $<HTMLInputElement>('g-video').checked=false;
      approvalAudio(false);
    }
    row.hidden=granted;
    if(granted && focusSwitch)$<HTMLInputElement>(prefix+'-share').focus({preventScroll:true});
  }
  // Only observe permission. A grant never starts sharing or recording.
  if(!granted && document.visibilityState==='visible')
    screenPoll=window.setTimeout(checkScreenPermission,1500);
}

function syncTerminalRows(prefix: string): void {
  renderMacRows();
  const terminal = $<HTMLInputElement>(`${prefix}-terminal`).checked;
  const session = $<HTMLInputElement>(`${prefix}-session`).checked;
  if(prefix==='g')$('approve-allow').textContent=terminal&&session?'Allow session commands':'Allow';
  $(`${prefix}-session-row`).hidden = !terminal;
  $(`${prefix}-session-note`).textContent = sessionNote(session);
}

/** Interact needs view; turning view off turns interact off. Commands start "for this session". */
  function approvalAudio(show:boolean){
    $('g-audio-row').hidden=$('g-mic-row').hidden=!show;
    if(!show)for(const id of ['g-audio','g-mic'])$<HTMLInputElement>(id).checked=false;
  }

function linkGrantBoxes(prefix: string, onChange?: () => void): void {
  const viewBox = $<HTMLInputElement>(`${prefix}-view`);
  const interactBox = $<HTMLInputElement>(`${prefix}-interact`);
  const terminalBox = $<HTMLInputElement>(`${prefix}-terminal`);
  const sessionBox = $<HTMLInputElement>(`${prefix}-session`);
  for(const box of [viewBox,interactBox,terminalBox])box.addEventListener('change',()=>queueMicrotask(renderMacRows));
  viewBox.addEventListener('change', () => {
    if (!viewBox.checked) {
      if(prefix==='g'){
        $<HTMLInputElement>('g-mic').checked=$<HTMLInputElement>('g-audio').checked=false;
        $('g-mic-row').hidden=$('g-audio-row').hidden=true;
      }
      interactBox.checked = false;
      $<HTMLInputElement>(`${prefix}-share`).checked = false;
      $<HTMLInputElement>(`${prefix}-video`).checked = false;
    }
    onChange?.();
  });
  interactBox.addEventListener('change', () => {
    if (interactBox.checked) viewBox.checked = true;
    onChange?.();
  });
  terminalBox.addEventListener('change', () => {
    if (terminalBox.checked) sessionBox.checked = true;
    else {
      selectedProject=undefined;
      if(config.platform==='darwin')void api.host.project(true).catch(()=>{});
    }
    syncTerminalRows(prefix);
    onChange?.();
  });
  sessionBox.addEventListener('change', () => {
    syncTerminalRows(prefix);
    onChange?.();
  });
  $<HTMLInputElement>(`${prefix}-files`).addEventListener('change', () => onChange?.());
}

// ---------------------------------------------------------------- host role

/**
 * Starts an invite, or with a saved helper's id, listens for only that helper (no invite to
 * share: main returns an empty one). `savedName` is our own saved name for them.
 */
async function startHosting(deviceId?: string, savedName?: string): Promise<void> {
  // A saved helper that shares its name with another is named with its short id, as on home.
  const savedTag = deviceId === undefined ? undefined : savedTags.get(deviceId);
  stopNetwork();
  const hostName = $<HTMLInputElement>('host-name').value.trim() || 'Remote computer';
  const start = $<HTMLButtonElement>('host-start');
  if (config.networkError) return;
  const reconnect = deviceId !== undefined;
  const retry = () => void startHosting(deviceId, savedName);
  const savedLabel = savedName ? labelWithTag(savedName, savedTag) : 'your helper';
  start.disabled = true;
  let created: { invite: string; peerId: string; expiresAt: number };
  try {
    created = (await api.host.createInvite(deviceId)) as typeof created;
  } catch (error) {
    console.error(error);
    notice(reconnect ? 'Could not reconnect' : 'Could not create an invite', 'Something went wrong. Try again.', retry);
    return;
  } finally {
    start.disabled = false;
  }
  const { invite, peerId, expiresAt } = created;
  const span = reconnect ? 'Stops waiting in' : 'Expires in';
  const suffix = reconnect ? '' : ' · Works once';
  $('invite-code').textContent = reconnect ? '' : invite;
  setInviteRevealed(false);
  $('invite-box').hidden = reconnect;
  $('invite-copy').hidden = reconnect;
  $('invite-copy').textContent = 'Copy invite';
  $('host-invite-title').textContent = reconnect ? `Waiting for ${savedLabel}` : 'Invite ready';
  $('host-invite-lead').textContent = reconnect ? 'Ask them to tap Help next to your name. Only that device can connect.' : 'Send it only to someone you trust.';
  $('host-wait-text').textContent = 'Getting ready…';
  $('invite-expiry').textContent = `${span} 15 min${suffix}`;
  show('host-invite');

  const expiryTimer = setInterval(() => {
    const left = expiresAt - Date.now();
    if (left <= 0) {
      stopNetwork();
      api.host.cancel();
      if (reconnect) notice('Stopped waiting', `${savedName ? savedLabel : 'Your helper'} did not connect in time.`, retry);
      else notice('Invite expired', 'Create a new one when your helper is ready.');
      return;
    }
    const minutes = Math.ceil(left / 60_000);
    $('invite-expiry').textContent = `${span} ${minutes} min${suffix}`;
  }, 1000);
  teardown = () => clearInterval(expiryTimer);

  // Only reaching the connection service is timed. Once listening, the invite's own expiry
  // bounds the wait for a helper, and the approval prompt waits for the person.
  const a = new Attempt((stage) => {
    if (attempt !== a) return;
    stopNetwork();
    api.host.cancel();
    const { title, text } = waitTimeoutText('host', stage, config.network);
    notice(title, text, retry);
  });
  attempt = a;
  a.wait('signal');

  const p = new Peer(peerId, peerOptions(config.network));
  peer = p;
  p.on('open', a.guard(() => {
    a.settle();
    $('host-wait-text').textContent = reconnect ? `Waiting for ${savedLabel} to connect…` : 'Waiting for your helper to connect…';
  }));
  p.on('error', a.guard((error) => {
    if (link) return; // errors after a helper connected are handled by the link
    stopNetwork();
    api.host.cancel();
    notice('Could not start sharing', peerErrorText(error.type), retry);
  }));
  p.on('connection', a.guard((conn) => {
    if (link) {
      conn.on('open', () => conn.close());
      return;
    }
    const nonce=conn.metadata?.zoop;
    const fallback=!config.network.peerServer&&!config.network.iceServers&&typeof nonce==='string'&&/^[a-f0-9]{32}$/.test(nonce);
    const current = new Link(fallback?dial(conn,'host',nonce,api.internet):conn);
    link = current;
    let transcript = '';
    let approved = false;
    let lastRequestId = -1;
    let helperName = '';
    /** The other side said bye: an explicit end, never followed by a reconnect offer. */
    let byeSeen = false;
    /** The saved helper behind this session, if any. */
    let sessionDevice: string | undefined;
    // A connection that never says hello is dropped, so it cannot hold the invite open.
    // The timer stops at the hello: the approval prompt waits as long as the person reads it.
    const helloWait = current.deadline(HELLO_TIMEOUT_MS);

    current.onClose(() => {
      if (link !== current) return;
      link = undefined;
      if (approved && byeSeen) {
        stopNetwork();
        api.host.end();
        notice('Session ended', `${helperName} is no longer connected.`);
      } else if (approved) {
        // The path died (or recovery gave up). The session ends here; only a person's click
        // opens a fresh connection, and the host always approves it again.
        stopNetwork();
        api.host.end();
        const device = sessionDevice;
        const lost = lostNotice('host', helperName, device !== undefined);
        notice(lost.title, lost.text, device !== undefined ? () => void startHosting(device, helperName) : () => void startHosting(), lost.retryLabel, lost.mark);
      } else if (view === 'host-approve') {
        show('host-invite');
      }
    });

    current.onMessage(async (message) => {
      if (message.t === 'hello' && !transcript) {
        helloWait();
        const hello = checkHello(message);
        if (!hello.ok) {
          current.send({ t: 'deny', reason: hello.reason });
          current.close(true);
          return;
        }
        try {
          transcript = current.transcript('host');
        } catch {
          current.close();
          return;
        }
        let result: {
          ok: boolean; code?: string; reason?: string; inviteClosed?: boolean; saved?: { name: string; grants: Grants };
          /** The helper proved which computer it is. `lets` is what this one allowed it before. */
          link?: { name: string; lets: Lets | null; grants: Grants };
        };
        try {
          result = (await api.host.check(transcript, hello.proof, message.link)) as typeof result;
        } catch (error) {
          console.error(error);
          current.close();
          return;
        }
        if (!result.ok) {
          current.send({ t: 'deny', reason: result.reason ?? 'Not allowed' });
          current.close(true);
          if (result.inviteClosed && peer === p) {
            stopNetwork();
            notice('Sharing stopped', 'This invite no longer works. Create a new one to try again.');
          }
          return;
        }
        // The helper may have left while the proof was checked.
        if (link !== current) return;
        // Main returns `saved` only after the helper proved it is the saved device. Only then are
        // its saved name and permissions used; the name it sends now is never trusted.
        const saved = reconnect && result.saved ? result.saved : undefined;
        helperName = saved ? cleanName(saved.name, 'Helper') : cleanName(hello.name, 'Helper');
        $('approve-name').textContent = helperName;
        $('approve-code').textContent = saved ? '' : (result.code ?? '');
        $('approve-code').hidden = Boolean(saved);
        $('approve-remembered').hidden = !saved;
        // The approval always names which saved device this is.
        const approveTag = saved && deviceId !== undefined ? (savedTag ?? deviceTag(deviceId)) : undefined;
        $('approve-tag').textContent = approveTag ?? '';
        $('approve-tag').hidden = !approveTag;
        $('approve-lead').textContent = saved ? 'Review previous access. Enable control or commands again if needed.' : 'Allow only if their code matches.';
        // Saving must be a joint choice. A helper who opts out cannot use a stored
        // connection, so don't create an unusable record on the host either.
        const canRemember = message.remember === true && (Boolean(result.link) || !saved);
        $('g-remember-row').hidden = !canRemember;
        $('g-remember-title').textContent = result.link ? 'Remember this computer' : 'Remember this helper';
        $('g-remember-note').hidden = !result.link;
        const known = result.link?.lets ?? undefined;
        $<HTMLInputElement>('g-remember').checked = true;
        // Least privilege by default: only "see". Using apps and running commands are opt-in.
        $<HTMLInputElement>('g-share').checked=false;
        $<HTMLInputElement>('g-video').checked=false;
        $<HTMLInputElement>('g-audio').checked=false;
        approvalAudio(false);
        selectedProject=undefined;
        // What was allowed to this very computer before is what is allowed now.
        writeGrants('g', known ? result.link!.grants : saved ? {view:saved.grants?.view===true,interact:false,terminal:false} : { view: true, interact: false, terminal: false });
        const allow = $<HTMLButtonElement>('approve-allow');
        const deny = $<HTMLButtonElement>('approve-deny');
        allow.disabled = false;
        deny.disabled = false;
        // The person allowed it once and wanted that remembered: no second question.
        const again = known !== undefined && !known.ask;
        if (!again) show('host-approve');
        const approve = async () => {
          if (allow.disabled || link !== current) return;
          // One approval at a time: a second click would fail in main and tear down the first.
          allow.disabled = true;
          deny.disabled = true;
          const share=$<HTMLInputElement>('g-share').checked;
          const record=$<HTMLInputElement>('g-video').checked;
          const mic=share && $<HTMLInputElement>('g-mic').checked;
          const audio=share && $<HTMLInputElement>('g-audio').checked;
          let granted: Awaited<ReturnType<typeof api.host.approve>>;
          // First pairing: the person's choice. A saved helper is already remembered.
          const remember = canRemember && !again && $<HTMLInputElement>('g-remember').checked;
          try {
            granted = await api.host.approve(transcript, helperName, readGrants('g'), remember);
          } catch (error) {
            console.error(error);
            // Usually the invite expired while the prompt was open. Only clean up if
            // nothing newer replaced this invite, so a later session is left alone.
            if (peer !== p) return;
            current.send({ t: 'deny', reason: 'The invite expired or was already used.' });
            current.close(true);
            stopNetwork();
            api.host.cancel();
            notice('Session not started', 'The invite expired or was already used. Nothing was shared. Create a new one to try again.');
            return;
          } finally {
            allow.disabled = false;
            deny.disabled = false;
          }
          // Main started a session, but this window moved on (cancelled, expired or a new
          // invite): whoever moved on already ended it in main, after this approval.
          if (peer !== p) return;
          if (link !== current || current.isClosed) {
            // The helper left while approval was in flight: end the session main just started.
            stopNetwork();
            api.host.end();
            notice('Session ended', `${helperName} disconnected before the session started. Nothing was shared.`);
            return;
          }
          approved = true;
          sessionDevice = typeof granted.deviceId === 'string' ? granted.deviceId : undefined;
          const r = new Recovery({
            role: 'host',
            send: (m) => current.send(m),
            pause: () => {watchHost?.cancel();void api.host.connection('reconnecting').catch(() => {});},
            resume: async () => (await api.host.connection('live')) ?? undefined,
            giveUp: () => current.close(),
            render: (state) => renderConnection('host', state),
          });
          recovery = r;
          current.onState((state) => {
            if (recovery === r) r.linkState(state);
          });
          // The pairing secret travels only inside the verified, encrypted welcome. Never shown or logged.
          const welcome: { t: 'welcome'; handoff:1; admin:1; files?:2; look?:1; liveView?:1; liveAudio?:1; screen: ScreenState; name: string; grants: Grants; proof: string; pairSecret?: string; link?: unknown } = {
            t: 'welcome', handoff:1, admin:1, screen:'off',
            name: hostName,
            grants: granted.grants,
            proof: granted.proof,
          };
          if (typeof granted.pairSecret === 'string' && granted.pairSecret) welcome.pairSecret = granted.pairSecret;
          if (granted.link) welcome.link = granted.link;
          if(message.liveView===1){
            watchHost=new WatchHost(beginSharing.watch,()=>current.deferWatch,message.liveAudio===1?beginSharing.watchSound:undefined);
            if(message.liveAudio===1)welcome.liveAudio=1;
            welcome.liveView=1;
          }
          if(message.look===1){
            lookHost=new LookHost(api.visual.look,()=>current.deferWatch,message.liveAudio===1?beginSharing.watchSound:undefined);
            welcome.look=1;
          }
          if(message.files===2){welcome.files=2;connectFiles('host',current);}
          current.send(welcome);
          // Stop listening for anyone else; the direct connection stays up.
          p.disconnect();
          teardown?.();
          teardown = undefined;
          $('video-note').textContent='This share · Videos of all displays in their History';
          $('share-destination').textContent='Live view · Photos and clips stay on their computer';
          $('active-name').textContent = helperName;
          writeGrants('a', granted.grants);
          showOwner(false);
          $('local-trust-off').hidden = true;
          const savedNote = $('active-saved-note');
          savedNote.hidden = !(remember || granted.saveFailed);
          savedNote.classList.toggle('warn', Boolean(granted.saveFailed));
          savedNote.textContent = granted.saveFailed
            ? `Couldn’t save ${helperName} on this computer. This session still works.`
            : granted.link?.lets ? 'Remembered. It connects by itself from now on. Change it on the home screen.'
            : remember ? 'Saved for next time. Forget it on the home screen.' : '';
          resetActivity('host-activity', 'Nothing yet.');
          renderConnection('host', 'live', false);
          show('host-active');
          if (share && granted.grants.view && $<HTMLInputElement>('g-share').checked) {
            void beginSharing(record && $<HTMLInputElement>('g-video').checked,audio && $<HTMLInputElement>('g-audio').checked,mic && $<HTMLInputElement>('g-mic').checked);
          }
        };
        allow.onclick = () => void approve();
        if (again) void approve();
        deny.onclick = () => {
          if (deny.disabled) return;
          current.send({ t: 'deny', reason: 'The other person declined.' });
          current.close(true);
          stopNetwork();
          api.host.cancel();
          notice('Request declined', 'Nobody is connected.');
        };
        return;
      }
      if (approved && recovery?.message(message)) return;
      if(message.t==='handoff' && approved && link===current && recovery?.state==='live' &&
         message.turn===controlTurn && $('owner-note').hidden){
        if(isRepair(message.repair)&&validRequest(message.repair,message.command)&&validReason(message.reason)&&typeof message.ticket==='string'&&
           /^[0-9a-f-]{36}$/.test(message.ticket)&&!repairRequest&&$<HTMLInputElement>('a-terminal').checked)
          repairRequest={repair:message.repair,...(message.repair===COMMAND?{command:message.command as string}:{}),reason:message.reason,ticket:message.ticket};
        // Never read the new owner from a packet. This message can only pause.
        await api.host.control(true);
        return;
      }
      if(message.t==='parcel' && approved && link===current && recovery?.state==='live')return files?.receive(message);
      if(message.t==='watch' && approved && link===current && watchHost && recovery?.state==='live'){
        const source=watchHost;
        const reply=await source.answer(message);
        if(reply && link===current && source===watchHost && recovery?.state==='live')current.send(reply);
        return;
      }
      if(message.t==='look' && approved && link===current && lookHost && recovery?.state==='live'){
        const source=lookHost;
        const reply=await source.answer(message);
        if(reply && link===current && source===lookHost && recovery?.state==='live')current.send(reply);
        return;
      }
      if (message.t === 'req' && approved && typeof message.id === 'number') {
        // The ordered connection owns this counter through resync and handoff.
        // Advance before awaiting so two overlapping frames cannot both act.
        if (!Number.isSafeInteger(message.id) || message.id <= lastRequestId) return;
        lastRequestId = message.id;
        if ((message.request as {op?:unknown}|undefined)?.op !== 'visual') current.prioritizeCommand();
        const response = await api.host.request(message.request, typeof message.turn==='string'?message.turn:undefined);
        current.send({ t: 'res', id: message.id, response: response as never });
        return;
      }
      if (message.t === 'bye') {
        byeSeen = true;
        current.close();
      }
    });
  }));
}

function endHosting(reason = 'The session has ended.'): void {
  // Detached first, so its close is never read as a lost connection.
  const current = link;
  link = undefined;
  current?.send({ t: 'bye', reason });
  current?.close(true);
  stopNetwork();
  api.host.end();
  notice('Session ended', 'Nobody is connected to this computer.');
}

// ---------------------------------------------------------------- helper role

/** Checks the pasted invite locally (either invite format) so Join is only offered for a complete code. */
function inviteLooksValid(text: string): boolean {
  try {
    return isInviteCode(text);
  } catch {
    return false;
  }
}

function updateInviteHint(): void {
  const text = $<HTMLInputElement>('helper-invite').value;
  const code = linkCode(text) !== undefined;
  // An invite is a secret. A short code is read off the other screen, so it has to be seen.
  $('helper-invite').classList.toggle('plain', !/^\s*wh/i.test(text) && text.trim().length <= 12);
  const valid = code || inviteLooksValid(text);
  const control = joinControl({ valid, empty: !text.trim(), busy: joinPending, blocked: Boolean(config.networkError) });
  const hint = $('helper-invite-hint');
  const button = $<HTMLButtonElement>('helper-connect');
  button.disabled = control.disabled;
  button.dataset.ready = String(valid && !control.disabled);
  $('helper-connect-label').textContent = code && !joinPending ? 'Link' : control.label;
  hint.classList.toggle('ok', control.tone === 'ok');
  hint.classList.toggle('warn', control.tone === 'warn');
  hint.textContent = code && !joinPending ? 'Ready. Press Link or Enter.' : control.hint;
}

/** Updates the helper wait screen. Nothing here names servers, codes or credentials. */
function helperWaitText(title: string, text: string): void {
  $('helper-wait-title').textContent = title;
  $('helper-wait-text').textContent = text;
}

/** Advisory progress for the local agent: a fixed code only, never text, invites or names. */
function reportStage(stage: HelperStage | null): void {
  api.helper.stage(stage).catch(() => {});
}

const TIMEOUT_STAGE: Record<WaitStage, HelperStage> = { signal: 'failed_signaling', direct: 'failed_direct', proof: 'failed_proof' };

function peerErrorStage(type: string): HelperStage {
  if (type === 'peer-unavailable') return 'failed_invite';
  return ['network', 'server-error', 'socket-error', 'socket-closed'].includes(type) ? 'failed_signaling' : 'failed';
}

/**
 * Joins with a pasted invite, or with a saved host's id (no invite). `retryOf` carries the
 * earlier try's invite when Try again is pressed; it is kept in memory only, never shown.
 */
async function startHelping(saved?: { id: string; tag?: string }, retryOf?: string): Promise<void> {
  const reconnect = saved !== undefined;
  const invite = reconnect ? '' : (retryOf ?? $<HTMLInputElement>('helper-invite').value);
  const from = view;
  if (!reconnect && retryOf === undefined && from === 'home' && !joinPending && computers.typeCode(invite)) return;
  if (joinPending || (!reconnect && !inviteLooksValid(invite)) || (from !== 'home' && from !== 'notice') || config.networkError) return;
  const name = $<HTMLInputElement>('helper-name').value.trim() || 'Helper';
  const remember = $<HTMLInputElement>('helper-remember').checked;
  const errorBox = $('helper-join-error');
  errorBox.hidden = true;
  joinPending = true;
  updateInviteHint();
  renderSavedBusy(true);
  let peerId: string;
  /** Our own saved name for the host. On reconnect it replaces whatever the host sends. */
  let savedName: string | undefined;
  try {
    const joined = await api.helper.join(invite, saved?.id);
    peerId = joined.peerId;
    if (reconnect) savedName = labelWithTag(cleanName(joined.name, 'Remote computer'), saved.tag);
  } catch {
    // Main's error text is not shown or logged: it could quote the pasted invite.
    reportStage('failed_invite');
    if (reconnect) notice('Could not reconnect', 'This saved computer can’t be used now. Forget it and pair again with a new invite.', undefined, undefined, 'alert');
    else if (from === 'notice') notice('Could not connect', JOIN_REFUSED_TEXT);
    else {
      errorBox.textContent = JOIN_REFUSED_TEXT;
      errorBox.hidden = false;
    }
    return;
  } finally {
    joinPending = false;
    updateInviteHint();
    renderSavedBusy(false);
  }
  // The person moved on (e.g. opened Agent setup) while main checked the invite.
  if (view !== from) {
    api.helper.end();
    return;
  }
  stopNetwork();
  helperWaitText(reconnect ? `Reconnecting to ${savedName}…` : 'Connecting…', 'Reaching the connection service.');
  $('helper-code-panel').hidden = true;
  show('helper-wait');
  reportStage('signaling');

  // Every handler below belongs to this attempt. Cancel, a failure or a newer join ends it,
  // which clears its timer and makes its late events do nothing.
  const a = new Attempt((stage) => {
    const { title, text } = waitTimeoutText('helper', stage, config.network);
    fail(title, text, TIMEOUT_STAGE[stage], true);
  });
  attempt = a;
  const retry = () => void startHelping(saved, reconnect ? undefined : invite);
  /** `canRetry` only for connection trouble; a denial or a failed trust check never retries. */
  const fail = (title: string, text: string, stage: HelperStage | null = 'failed', canRetry = false) => {
    if (attempt !== a) return;
    stopNetwork();
    api.helper.end();
    if (stage) reportStage(stage);
    notice(title, text, canRetry ? retry : undefined);
  };
  const failNoConnection = () => {
    const { title, text } = noConnectionText(config.network);
    fail(title, text, 'failed_direct', true);
  };
  a.wait('signal');

  const p = new Peer(peerOptions(config.network));
  peer = p;
  p.on('error', a.guard((error) => {
    if (link && view === 'helper-active') return;
    if (reconnect && error.type === 'peer-unavailable') {
      fail('Not available yet', `${savedName} isn’t waiting for you. Ask them to tap Get help next to your name, then try again.`, 'saved_offline', true);
      return;
    }
    // A used or expired invite will not work again; only connection trouble retries.
    fail('Could not connect', peerErrorText(error.type), peerErrorStage(error.type), error.type !== 'peer-unavailable');
  }));
  p.on('open', a.guard(() => {
    a.wait('direct');
    reportStage('contacting');
    helperWaitText(reconnect ? `Reconnecting to ${savedName}…` : 'Connecting…', 'Reaching the other computer.');
    const nonce=crypto.randomUUID().replaceAll('-','');
    const fallback=!config.network.peerServer&&!config.network.iceServers;
    const direct = p.connect(peerId, { serialization: 'raw', reliable: true,metadata:fallback?{zoop:nonce}:undefined });
    const conn=fallback?dial(direct,'helper',nonce,api.internet,a.guard(()=>helperWaitText('Connecting…','Trying an encrypted fallback.'))):direct;
    const current = new Link(conn);
    link = current;
    let transcript = '';
    let connected = false;
    // Capture can start while the authenticated welcome is still being checked.
    let screens: ScreenState | undefined;
    function showScreens(state:ScreenState|undefined,notify=true) {
      screens=state;
      const note=$('screen-status');
      note.hidden=!state;
      note.textContent=state==='recording'?'Recording all screens':state==='recording-allowed'?'Screens shared · Recording allowed':
        state==='sharing'?'Screens shared · Photos and short clips':'Screens off · Ask them to choose Share screens on the top bar';
      if(state && notify)void api.helper.screen(state);
    }
    let byeSeen = false;
    /** The saved host behind this session, if any: a lost connection then offers Reconnect. */
    let sessionDevice: string | undefined;

    conn.on('open', a.guard(async () => {
      a.wait('proof');
      reportStage('verifying');
      helperWaitText(reconnect ? `Reconnecting to ${savedName}…` : 'Connecting…', 'Securing the connection.');
      try {
        transcript = current.transcript('helper');
      } catch {
        fail('Could not connect', 'The connection could not be secured.', 'failed_proof', true);
        return;
      }
      let proof: string;
      let code: string;
      let mine: unknown;
      try {
        ({ proof, code, link: mine } = (await api.helper.proof(transcript)) as { proof: string; code: string; link?: unknown });
      } catch {
        fail('Could not connect', 'The connection could not be secured.', 'failed_proof', true);
        return;
      }
      if (!a.active || link !== current || current.isClosed) return;
      // From here the other person decides; that wait is never timed.
      a.settle();
      // A saved pair already proved itself; the six digits are only for a first pairing.
      $('helper-code').textContent = reconnect ? '' : code;
      $('helper-code-panel').hidden = reconnect;
      if (reconnect) helperWaitText(`Waiting for ${savedName}`, 'They choose whether to let you in.');
      else helperWaitText('Waiting for approval', 'They choose whether to let you in.');
      current.send({ t: 'hello', files:2, look:1, liveView:1, liveAudio:1, v: PROTOCOL_VERSION, name, proof, remember, ...(mine ? { link: mine } : {}) });
      reportStage('approval');
    }));

    current.onClose(a.guard(() => {
      if (link !== current) return;
      link = undefined;
      if (connected && byeSeen) fail('Session ended', 'You are no longer connected.', null);
      else if (connected) {
        if (attempt !== a) return;
        // Never reconnects by itself: Reconnect (saved) or a fresh invite, and the host approves again.
        stopNetwork();
        api.helper.end();
        reportStage('lost');
        const device = sessionDevice;
        const lost = lostNotice('helper', $('helping-name').textContent || 'the other computer', device !== undefined);
        if (device === undefined) focusOnHome = 'helper-invite';
        notice(lost.title, lost.text, device !== undefined ? () => void startHelping({ id: device, tag: savedTags.get(device) }) : undefined, lost.retryLabel, lost.mark);
      }
      // Closed before the channel ever opened: the computers never reached each other.
      else if (view === 'helper-wait' && !transcript) failNoConnection();
      else if (view === 'helper-wait') fail('Could not connect', 'The connection closed before it was approved.', 'failed', true);
    }));

    current.onMessage(async (message) => {
      if (!a.active) return;
      if (connected && recovery?.message(message)) return;
      if(message.t==='repair'&&connected&&link===current&&message.turn===controlTurn&&typeof message.turn==='string'&&
          typeof message.ticket==='string'&&isRepair(message.repair)&&repairResult(message.result)){
        await api.helper.receipt(message.ticket,message.repair,message.result,message.turn,message.exitCode as number|undefined,message.output as string|undefined);
        return;
      }
      if(message.t==='parcel' && connected && link===current && recovery?.state==='live')return files?.receive(message);
      switch (message.t) {
        case 'watched':
        case 'looked':
          if(connected && link===current)far.receive(message);
          return;
        case 'screen': {
          const state=parseScreenState(message.state);
          if(state){
            if(connected)showScreens(state);
            else screens=state;
          }
          return;
        }
        case 'welcome': {
          if (connected) return;
          // The pairing secret goes straight to main; it is never shown or logged here.
          const ok = await api.helper.verifyHost(
            transcript,
            message.proof,
            message.name,
            message.grants,
            reconnect ? undefined : message.pairSecret,
            reconnect ? undefined : remember,
            message.link,
          );
          if (!a.active || link !== current) return; // cancelled or replaced while checking
          if (!ok) {
            fail('Connection not trusted', 'The other computer could not prove it holds the invite. Nothing was shared.');
            return;
          }
          connected = true;
          handoffAvailable=message.handoff===1;
          adminAvailable=message.admin===1;
          if(message.files===2)connectFiles('helper',current);
          if(message.look===1 || message.liveView===1){
            far.connect(m=>current.send(m),message.look===1,message.liveAudio===1);
            $('watch-live').hidden=false;
          }
          showScreens(screens ?? parseScreenState(message.screen));
          // A linked computer needs no saved device any more, so there is none to go back to.
          sessionDevice = ok.linked ? undefined : reconnect ? saved.id : ok.deviceId;
          a.settle();
          const r = new Recovery({
            role: 'helper',
            send: (m) => current.send(m),
            pause: () => {
              if(screens)showScreens('off');
              void api.helper.connection('reconnecting').catch(() => {});
            },
            resume: async (grants) => {
              if (!(await api.helper.connection('live', grants))) return undefined;
              renderHelperGrants(grants);
              return grants;
            },
            giveUp: () => current.close(),
            render: (state) => renderConnection('helper', state),
          });
          recovery = r;
          current.onState((state) => {
            if (recovery === r) r.linkState(state);
          });
          // Stop listening on the connection service; the direct channel stays up.
          p.disconnect();
          $<HTMLInputElement>('helper-invite').value = ''; // single use
          $('helping-name').textContent = savedName ?? cleanName(message.name, 'Remote computer');
          showHelperHold(false);
          renderHelperGrants(message.grants);
          resetActivity('helper-activity', 'Waiting for your agent.');
          if (ok.linked) addActivity('helper-activity', { at: Date.now(), summary: 'Remembered. From now on it connects by itself.', outcome: 'done' });
          renderConnection('helper', 'live', false);
          show('helper-active');
          return;
        }
        case 'deny':
          fail('Not connected', typeof message.reason === 'string' ? message.reason : 'The request was declined.');
          return;
        case 'control':
          if (!connected || typeof message.local !== 'boolean' || typeof message.turn !== 'string' || message.turn.length!==36) return;
          cue(!message.local);
          controlTurn=message.turn;
          files?.enable(message.local,message.turn);
          const restored=parseScreenState(message.screen);
          const update=api.helper.control(message.local,message.turn,restored);
          showScreens(message.local?'off':restored,false);
          showHelperHold(message.local);
          await update;
          return;
        case 'grants':
          if (!connected) return;
          await api.helper.setGrants(message.grants);
          renderHelperGrants(message.grants);
          addActivity('helper-activity', { at: Date.now(), summary: 'Permissions changed', outcome: 'done' });
          return;
        case 'res':
          if (connected && typeof message.id === 'number') {
            const response = message.response as { ok: boolean; error?: string };
            await api.helper.respond(message.id, response);
            if (response && !response.ok) addActivity('helper-activity', { at: Date.now(), summary: 'Refused', outcome: 'refused', detail: response.error });
          }
          return;
        case 'bye':
          byeSeen = true;
          current.close();
          return;
      }
    });
  }));
}

function showOwner(local:boolean){
  $('owner-note').hidden=!local;
  $('owner-tools').hidden=!local;
  $('repair-note').textContent='';
  if(!local)($('owner-tools') as HTMLDetailsElement).open=false;
  if(local)$('yield-note').hidden=true;
  renderMacRows();
  $('active-control').textContent=local?'Give back':'Take control';
  $('active-control').closest('section')!.classList.toggle('holding',local);
  syncSharingControls();
}

function syncSharingControls(){
  const local=!$('owner-note').hidden;
  const offline=$('active-control').closest('section')!.dataset.conn==='reconnecting';
  $('sharing-paused').hidden=!local&&!offline;
  $('sharing-handback').hidden=offline;
  $('sharing-paused-note').textContent=offline?'Sharing is paused while reconnecting.'
    :local?'You have control. Give it back before enabling sharing or recording.':'';
  // During a private turn the owner may still withdraw existing permission.
  for(const id of ['a-share','a-video','a-audio','a-mic']){
    const input=$<HTMLInputElement>(id);
    input.disabled=(local||offline)&&!input.checked;
  }
}

function showHelperHold(local:boolean){
  $('helper-note').hidden=!local;
  $('helper-handoff').hidden=local || !handoffAvailable;
  $<HTMLButtonElement>('helper-handoff').disabled=false;
  $('helper-handoff').textContent='Give control';
  $('video-control').hidden=local;
  $('helper-grants').hidden=local;
  $('helper-grants').closest('section')!.classList.toggle('holding',local);
}

function renderHelperGrants(raw: unknown): void {
  const grants = parseGrants(raw);
  $<HTMLButtonElement>('watch-live').disabled=!grants.view;
  const box = $('helper-grants');
  box.replaceChildren();
  // Only what is allowed, in plain words.
  const labels = grantLabels({ ...grants, terminalSession: hasSession(raw, grants.terminal) });
  for (const label of labels.length ? labels : ['No access']) {
    const pill = document.createElement('span');
    pill.className = `pill ${labels.length ? 'on' : 'off'}`;
    pill.textContent = label;
    box.append(pill);
  }
}

// ---------------------------------------------------------------- saved devices

const SAVED_ICON = {
  // Someone who helped this computer.
  host: '<svg viewBox="0 0 16 16"><circle cx="8" cy="5.5" r="2.6"/><path d="M3 13.5c.6-2.4 2.6-3.7 5-3.7s4.4 1.3 5 3.7"/></svg>',
  // A computer this one helped.
  helper: '<svg viewBox="0 0 16 16"><rect x="2" y="3" width="12" height="8" rx="1.5"/><path d="M6 13.5h4"/></svg>',
};
let savedLoad = 0;

/** Reads saved devices and storage warnings; shows the list only when there is something saved. */
async function refreshSaved(unlock = false): Promise<void> {
  const load = ++savedLoad;
  const button = $<HTMLButtonElement>('saved-unlock');
  button.disabled = true;
  try {
    const result = await api.devices.home(unlock);
    if (load !== savedLoad) return;
    button.hidden = !result.locked;
    $('saved-title').hidden = result.locked;
    if (result.locked) {
      renderSaved([], result.warning ? 'Saved devices are locked. Allow Keychain access to reconnect.' : '');
      button.textContent = result.warning ? 'Unlock saved devices' : 'Show saved devices';
      $('saved').hidden = false;
    } else {
      renderSaved(result.devices, result.warning);
    }
  } catch (error) {
    if (load !== savedLoad) return;
    console.error(error);
    renderSaved([], 'Could not load saved devices.');
  } finally {
    if (load === savedLoad) button.disabled = false;
  }
}

/** Short ids of saved devices that share a name, as last shown on home. */
const savedTags = new Map<string, string>();

/** A saved device's name with its short id when it has one, e.g. "Helper · 3F9A". */
function labelWithTag(name: string, tag: string | undefined): string {
  return tag ? `${name} · ${tag}` : name;
}

/** Local date and time a saved device was last used: "Today, 3:42 PM", "Mon 12 Dec, 9:05 AM". */
function lastUsedText(lastUsed: number, now = Date.now()): { short: string; full: string } | undefined {
  if (!Number.isFinite(lastUsed) || lastUsed <= 0) return undefined;
  const when = new Date(lastUsed);
  const time = when.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  const today = new Date(now);
  today.setHours(0, 0, 0, 0);
  const t0 = today.getTime();
  const day =
    lastUsed >= t0 && lastUsed < t0 + 86_400_000
      ? 'Today'
      : lastUsed >= t0 - 86_400_000 && lastUsed < t0
        ? 'Yesterday'
        : when.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric', ...(when.getFullYear() !== today.getFullYear() ? { year: 'numeric' } : {}) });
  return { short: `${day}, ${time}`, full: when.toLocaleString([], { dateStyle: 'full', timeStyle: 'short' }) };
}

function renderSaved(devices: SavedDevice[], warning: string): void {
  const list = $('saved-list');
  // A bad timestamp sorts last instead of scrambling the most-recent-first order.
  const lastUsed = new Map(devices.map((d) => [d.id, Number.isFinite(d.lastUsed) ? d.lastUsed : 0]));
  const rows = savedRows(devices.map((d) => ({ ...d, lastUsed: lastUsed.get(d.id) ?? 0 })));
  savedTags.clear();
  for (const row of rows) if (row.tag) savedTags.set(row.id, row.tag);
  list.replaceChildren();
  for (const row of rows) {
    const item = document.createElement('li');
    item.className = 'saved-row';
    item.dataset.id = row.id;
    item.dataset.role = row.role;
    const mark = document.createElement('span');
    mark.className = 'saved-mark';
    mark.setAttribute('aria-hidden', 'true');
    mark.innerHTML = SAVED_ICON[row.role];
    const text = document.createElement('span');
    text.className = 'saved-text';
    const nameLine = document.createElement('span');
    nameLine.className = 'saved-name';
    const name = document.createElement('span');
    name.className = 'peer-name';
    name.textContent = row.name;
    name.title = row.name;
    nameLine.append(name);
    if (row.tag) {
      const tag = document.createElement('span');
      tag.className = 'saved-tag';
      tag.textContent = row.tag;
      tag.title = 'Device ID: another saved device has this name';
      nameLine.append(tag);
    }
    const meta = document.createElement('small');
    const used = lastUsedText(lastUsed.get(row.id) ?? 0);
    if (used) {
      const stamp = document.createElement('time');
      stamp.dateTime = new Date(lastUsed.get(row.id) ?? 0).toISOString();
      stamp.textContent = used.short;
      meta.append(`${row.role === 'host' ? 'Helped you' : 'You helped'} · `, stamp);
      meta.title = `Last used ${used.full}`;
    } else {
      meta.textContent = row.meta;
    }
    text.append(nameLine, meta);
    const go = document.createElement('button');
    go.className = 'primary saved-go';
    go.textContent = row.action;
    go.setAttribute('aria-label', row.actionLabel);
    go.disabled = Boolean(config?.networkError) || joinPending;
    go.onclick = () => {
      if (view !== 'home' || joinPending) return;
      if (row.role === 'host') void startHosting(row.id, row.name);
      else void startHelping({ id: row.id, tag: row.tag });
    };
    const forget = document.createElement('button');
    forget.className = 'saved-forget';
    forget.textContent = 'Forget';
    forget.setAttribute('aria-label', `Forget ${row.name}${row.tag ? ` (${row.tag})` : ''}`);
    let confirmTimer: ReturnType<typeof setTimeout> | undefined;
    forget.onclick = async () => {
      // Two taps: the first asks, the second forgets.
      if (forget.dataset.confirm === undefined) {
        forget.dataset.confirm = '';
        forget.textContent = 'Forget?';
        confirmTimer = setTimeout(() => {
          delete forget.dataset.confirm;
          forget.textContent = 'Forget';
        }, 3000);
        return;
      }
      clearTimeout(confirmTimer);
      forget.disabled = true;
      try {
        await api.devices.forget(row.id);
      } catch (error) {
        console.error(error);
      }
      await refreshSaved();
      const next = $('saved-list').querySelector<HTMLElement>('.saved-go') ?? $('host-start');
      next.focus({ preventScroll: true });
    };
    item.append(mark, text, go, forget);
    list.append(item);
  }
  $('saved').hidden = rows.length === 0 && !warning;
  list.hidden = rows.length === 0;
  const warn = $('saved-warning');
  warn.hidden = !warning;
  warn.textContent = warning;
  syncSavedScroll();
}

function renderSavedBusy(busy: boolean): void {
  document.querySelectorAll<HTMLButtonElement>('#saved-list .saved-go').forEach((b) => (b.disabled = busy || Boolean(config?.networkError)));
}

/** A soft fade at the bottom while more rows are below. */
function syncSavedScroll(): void {
  const list = $('saved-list');
  const scrolls = list.scrollHeight > list.clientHeight + 1;
  list.classList.toggle('scrolls', scrolls);
  list.classList.toggle('at-end', !scrolls || list.scrollTop + list.clientHeight >= list.scrollHeight - 2);
}

const HELPER_REMEMBER_KEY = 'helperRemember';

function initLocalTrust(): void {
  const box = $<HTMLInputElement>('local-trust');
  void api.localTrust().then((on) => (box.checked = on === true), () => (box.disabled = true));
  api.onLocalTrust((on) => (box.checked = on === true));
  // Show the saved value, never the click, so a failed save cannot look like a revocation.
  const reread = () => void api.localTrust().then((on) => (box.checked = on === true), () => undefined);
  box.addEventListener('change', () => {
    void api.localTrust(box.checked).then((on) => (box.checked = on === true), reread);
  });
  $('local-trust-off').addEventListener('click', () => {
    void api.localTrust(false).then(reread, reread);
  });
}

function initHelperRemember(): void {
  const box = $<HTMLInputElement>('helper-remember');
  try {
    box.checked = localStorage.getItem(HELPER_REMEMBER_KEY) !== 'off';
  } catch {
    box.checked = true;
  }
  box.addEventListener('change', () => {
    try {
      localStorage.setItem(HELPER_REMEMBER_KEY, box.checked ? 'on' : 'off');
    } catch {
      // Not saved: the switch still applies to this run.
    }
  });
}

// ---------------------------------------------------------------- agent setup

/** Found on this computer (or already set up), so it belongs with the main choices. */
function isDetected(status: ClientStatus): boolean {
  return status.registration === 'registered' || status.canRegister || !!status.cliPath;
}

function renderClient(status: ClientStatus): void {
  const id = status.id;
  const statusText = $(`setup-${id}-status`);
  const add = $<HTMLButtonElement>(`setup-${id}-add`);
  const registered = status.registration === 'registered';
  statusText.textContent = registered ? 'Ready' : status.canRegister ? 'Not added yet' : (status.reason ?? 'Not added yet');
  statusText.classList.toggle('ok', registered);
  add.hidden = !status.canRegister;
  add.disabled = false;
  $(`setup-${id}-scope`).textContent = registered
    ? `To remove: ${status.removeCommand}`
    : status.canRegister
      ? `Adds one entry to ${status.scope}. You confirm first.`
      : 'Run this in a terminal, then restart the agent.';
  $(`setup-${id}-cmd`).textContent = status.manualCommand;
  const manual = $<HTMLDetailsElement>(`setup-${id}-manual`);
  manual.hidden = registered;
  // Without a one-click option the command is the only way, so show it.
  if (!status.canRegister) manual.open = true;
  // Agents not found on this computer move under manual setup, before the generic MCP entry.
  const card = $(`setup-${id}`);
  const home = isDetected(status) ? $('setup-detected') : $('setup-manual-list');
  if (card.parentElement !== home) home.insertBefore(card, home.id === 'setup-detected' ? $('setup-t3-card') : home.firstElementChild);
}

function renderSetup(status: SetupStatus): void {
  for (const client of status.clients) renderClient(client);
  $('setup-none').hidden = status.clients.some(isDetected);
  $('setup-t3').textContent = status.t3Prompt;
  $('setup-json').textContent = status.jsonSnippet;
  $('setup-local-card').hidden = !status.localSnippet;
  $('setup-local-json').textContent = status.localSnippet ?? '';
  // "Copy for agent": static text from main (this app's path only), never remote names or codes.
  agentPrompt = status.agentPrompt;
  $('setup-agent-prompt').textContent = agentPrompt;
  for (const id of ['setup-agent-copy', 'helper-agent-copy']) $<HTMLButtonElement>(id).disabled = !agentPrompt;
  const [claude, codex] = status.clients;
  $('snip-claude').textContent = claude.manualCommand;
  $('snip-codex').textContent = codex.manualCommand;
  $('snip-raw').textContent = status.rawCommand;
  const ready = status.clients.filter((c) => c.registration === 'registered').map((c) => c.name);
  helperAgentText = trial
    ? TRIAL_AGENT_HINT
    : ready.length
      ? `Ready in ${ready.join(' and ')}. Or paste into any agent.`
      : "Paste into your agent's chat.";
  $('helper-agent-status').textContent = helperAgentText;
  const devOnly = status.clients.every((c) => c.reason === 'One-click setup is available in the installed app.');
  $('setup-note').hidden = !devOnly;
  $('setup-note').textContent = devOnly ? 'Development build: one-click setup is off.' : '';
  // The note already says why; each card only needs its own state.
  if (devOnly) for (const c of status.clients) if (c.registration !== 'registered') $(`setup-${c.id}-status`).textContent = 'Not added yet';
}

async function refreshSetup(): Promise<void> {
  try {
    renderSetup((await api.setup.status()) as SetupStatus);
  } catch (error) {
    for (const id of ['claude', 'codex'] as const) $(`setup-${id}-status`).textContent = 'Could not check setup.';
    console.error(error);
  }
}

/** Runs one-click setup. Main shows a confirmation dialog first; nothing changes without it. */
async function registerAgent(id: ClientId, trigger: HTMLButtonElement): Promise<void> {
  const message = $(`setup-${id}-msg`);
  trigger.disabled = true;
  message.textContent = '';
  message.classList.remove('error');
  let text = '';
  let failed = false;
  try {
    const result = (await api.setup.register(id)) as RegisterResult;
    renderClient(result.status);
    text = result.outcome === 'added' ? `Added. Restart ${result.status.name} if it is already running.` : result.outcome === 'cancelled' ? '' : (result.message ?? '');
    failed = result.outcome === 'failed';
  } catch (error) {
    text = 'Setup did not run. Use the terminal command in Agent setup.';
    failed = true;
    console.error(error);
  } finally {
    trigger.disabled = false;
  }
  message.textContent = text;
  message.classList.toggle('error', failed);
  await refreshSetup();
}

let agentPrompt = '';
let helperAgentText = "Paste into your agent's chat.";
const SETUP_AGENT_HINT = "Paste into your agent's chat. No setup needed.";
const TRIAL_AGENT_HINT = 'For this test, paste the prompt into your agent.';

/** An isolated trial profile (--user-data-dir=…pk-trial-…): one-time setup would outlive the test. */
function isTrialProfile(command: AppConfig['agentCommand'] | undefined): boolean {
  return !!command?.args.some((arg) => arg.startsWith('--user-data-dir=') && arg.includes('pk-trial-'));
}
let trial = false;

/** Copies the one-paste agent prompt and says where it goes; the line returns to its usual text. */
function wireAgentCopy(buttonId: string, lineId: string, usual: () => string): void {
  const button = $<HTMLButtonElement>(buttonId);
  let timer: ReturnType<typeof setTimeout> | undefined;
  button.onclick = () => {
    if (!agentPrompt) return;
    api.copy(agentPrompt);
    button.textContent = 'Copied';
    $(lineId).textContent = "Copied. Paste it into your agent's chat.";
    clearTimeout(timer);
    timer = setTimeout(() => {
      button.textContent = 'Copy for agent';
      $(lineId).textContent = usual();
    }, 2000);
  };
}

function openSetup(): void {
  setupReturn = view === 'agent-setup' ? setupReturn : view;
  for (const id of ['claude', 'codex'] as const) $(`setup-${id}-msg`).textContent = '';
  show('agent-setup');
  void refreshSetup();
}

// ---------------------------------------------------------------- wiring

async function init(): Promise<void> {
  config = (await api.config()) as AppConfig;
  const originalNetwork=config.network;
  const button=$<HTMLButtonElement>('relay-change');
  const file=$<HTMLInputElement>('relay-file');
  const relayLabel=$('relay-status');
  const updateRelay=()=>{
    const temporary=config.network!==originalNetwork;
    button.textContent=temporary?'Remove':'Add relay';
    relayLabel.textContent=temporary?'Relay until quit':usesRelay(config.network)?'Relay configured':'Direct connection';
    button.disabled=Boolean(config.networkError)||!!originalNetwork.iceServers;
    button.hidden=button.disabled;
  };
  updateRelay();
  button.onclick=()=>{
    if(view!=='home'||button.disabled)return;
    if(config.network!==originalNetwork){config.network=originalNetwork;updateRelay();return;}
    file.click();
  };
  file.onchange=async()=>{
    const selected=file.files?.[0];
    file.value='';
    if(!selected||view!=='home'||button.disabled)return;
    try{
      if(selected.size>32768)throw Error();
      const iceServers=importRelay(await selected.text());
      if(view!=='home'||joinPending)return;
      config.network={...originalNetwork,iceServers};
      updateRelay();
    }catch{relayLabel.textContent='Choose a valid relay JSON file.';}
  };
  document.body.dataset.platform = config.platform;
  trial = isTrialProfile(config.agentCommand);
  document.body.toggleAttribute('data-trial', trial);
  if (trial) {
    $('setup-agent-hint').textContent = TRIAL_AGENT_HINT;
    helperAgentText = TRIAL_AGENT_HINT;
    $('helper-agent-status').textContent = TRIAL_AGENT_HINT;
  }

  void refreshSetup();
  document.querySelectorAll<HTMLButtonElement>('[data-copy]').forEach((button) => {
    const label = button.textContent ?? 'Copy';
    let timer: ReturnType<typeof setTimeout> | undefined;
    button.addEventListener('click', () => {
      api.copy($(button.dataset.copy!).textContent ?? '');
      button.textContent = button.dataset.copied ?? 'Copied';
      clearTimeout(timer);
      timer = setTimeout(() => (button.textContent = label), 1500);
    });
  });

  $('app-version').textContent = `Version ${config.version}`;
  initUpdates();
  beginSharing = initVisual(api);
  $('watch-live').onclick = () => void api.helper.watch().catch(console.error);
  api.helper.onLook(({ id, ask }) => {
    far.look(ask).then(
      (frame) => api.helper.looked(id, frame),
      (error) => api.helper.looked(id, null, String(error)),
    );
  });
  historyPage = historyView(api);
  computers = computersView(api, {
    view: () => view,
    show,
    notice: (title, text) => notice(title, text, undefined, undefined, 'alert'),
    whenText: (at) => lastUsedText(at)?.short,
    home: (focus) => {
      focusOnHome = focus;
      show('home');
    },
  });
  routines = routinesView(api, {
    view: () => view,
    show,
    whenText: (at) => lastUsedText(at)?.short,
    home: () => show('home'),
  });
  $('history-open').onclick = () => show('history');
  api.history.onWarning(() => { $('history-warning').hidden = false; });
  // Helping another computer never requires this Mac's Accessibility grant.
  $('ax-row').hidden = $('perm-rows').hidden = config.platform !== 'darwin';
  $('names').addEventListener('toggle', () => {
    if ($('names').matches(':popover-open')) $('names').scrollTop = 0;
    syncAccessWatch();
  });
  $('saved-unlock').onclick = event => {
    if (event.isTrusted && view === 'home') void refreshSaved(true);
  };
  if (config.networkError) {
    $('network-error-text').textContent = `${config.networkError} Fix or delete the file, then restart. Sharing and joining are off until then.`;
    $('network-error').hidden = false;
    $<HTMLButtonElement>('host-start').disabled = true;
    $<HTMLButtonElement>('helper-connect').disabled = true;
  }
  $('choose-setup').onclick = () => openSetup();
  wireAgentCopy('setup-agent-copy', 'setup-agent-hint', () => (trial ? TRIAL_AGENT_HINT : SETUP_AGENT_HINT));
  wireAgentCopy('helper-agent-copy', 'helper-agent-status', () => helperAgentText);
  $('setup-claude-add').onclick = () => void registerAgent('claude', $<HTMLButtonElement>('setup-claude-add'));
  $('setup-codex-add').onclick = () => void registerAgent('codex', $<HTMLButtonElement>('setup-codex-add'));
  function goBack() {
    if (['computer', 'routine', 'host-active'].includes(view)) return show('home');
    if (view !== 'history') return leaveSetup();
    if (!historyPage.back()) {
      focusOnHome = 'history-open';
      show('home');
    }
  }
  $('back').onclick = goBack;
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && ['agent-setup', 'history', 'computer', 'routine'].includes(view) && !event.defaultPrevented) goBack();
  });
  revealOpenedDetails();
  $('notice-home').onclick = () => {
    retryAction = undefined;
    show('home');
  };
  $('notice-retry').onclick = () => runRetry();
  $('saved-list').addEventListener('scroll', () => syncSavedScroll(), { passive: true });
  window.addEventListener('resize', () => syncSavedScroll());
  initHelperRemember();
  initLocalTrust();
  for(const p of ['g','a']){
    $(p+'-ax').onclick=event=>void openAccessibilitySettings(event);
    const button=$<HTMLButtonElement>(p+'-choose');
    button.onclick=async event=>{
      if(!event.isTrusted || config.platform!=='darwin')return;
      if(p==='a' && $('owner-note').hidden){
        await api.host.control(true);
        return;
      }
      const current=link;
      const screen=view;
      button.disabled=true;
      try{
        const folder=await api.host.project(!!selectedProject);
        if(current!==link || view!==screen)return;
        selectedProject=folder;
        renderMacRows();
      }catch{ $(p+'-folder-name').textContent='Could not open folder picker.'; }
      finally{button.disabled=false;}
    };
  }
  $('prepare-ax').onclick=e=>void openAccessibilitySettings(e);
  $('ax-button').onclick = (event) => void openAccessibilitySettings(event);
  $('ax-relaunch').onclick = (event) => void relaunchForAccessibility(event);
  for (const [id, open] of [['screen-perm-button', () => api.accessibility.screenSettings()], ['mic-perm-button', () => api.accessibility.micSettings()]] as const) {
    const button = $<HTMLButtonElement>(id);
    button.onclick = async (event) => {
      if (!event.isTrusted || button.disabled) return;
      button.disabled = true;
      try { await open(); } catch (error) { console.error(error); } finally { button.disabled = false; }
      void renderMediaPermissions();
    };
  }
  for(const id of ['g-screen-settings','a-screen-settings','prepare-screen']){
    const button=$<HTMLButtonElement>(id);
    button.onclick=async event=>{
      if(!event.isTrusted || config.platform!=='darwin'||button.disabled)return;
      const detail=button.querySelector('small');
      button.disabled=true;
      const app='Zoop';
      if(detail)detail.textContent='Opening macOS screen recording settings…';
      try{
        await api.accessibility.screenSettings();
        if(detail)detail.textContent='Enable '+app+' in Screen & System Audio Recording. Reopen the app if macOS asks.';
      }catch{
        if(detail)detail.textContent='Open System Settings → Privacy & Security → Screen & System Audio Recording.';
      }finally{
        button.disabled=false;
        void checkScreenPermission();
      }
    };
  }
  window.addEventListener('focus', () => {void accessWatch.check();void checkScreenPermission();});
  document.addEventListener('visibilitychange', () => {
    syncAccessWatch();
    void checkScreenPermission();
    void accessWatch.check();
  });

  $('host-start').onclick = () => void startHosting();
  let inviteCopyTimer: ReturnType<typeof setTimeout> | undefined;
  $('invite-copy').onclick = () => {
    api.copy($('invite-code').textContent ?? '');
    $('invite-copy').textContent = 'Copied';
    clearTimeout(inviteCopyTimer);
    inviteCopyTimer = setTimeout(() => ($('invite-copy').textContent = 'Copy invite'), 2000);
  };
  $('invite-reveal').onclick = () => setInviteRevealed($('invite-code').classList.contains('masked'));
  $('host-cancel').onclick = () => {
    stopNetwork();
    api.host.cancel();
    show('home');
  };
  api.host.webOff(()=>{
    $('test-running').hidden=true;
    $('test-note').textContent='';
    $<HTMLInputElement>('test-site').value='';
  });
  function declinePendingRepair(message:string) {
    const offer=repairRequest;
    if(!offer)return;
    clearRepair();
    $('repair-note').textContent=message;
    if(controlTurn && !$('owner-note').hidden && recovery?.state==='live'){
      link?.send({t:'repair',turn:controlTurn,ticket:offer.ticket,repair:offer.repair,result:'declined'});
      addActivity('host-activity',{at:Date.now(),summary:offer.repair+' · declined',outcome:'refused'});
    }
  }
  async function decideRepair(event:MouseEvent,allow:boolean){
    const offer=repairRequest,turn=controlTurn,active=link;
    if(!event.isTrusted||!offer||!turn||!active||$('owner-note').hidden||$('repair-panel').hidden)return;
    if(Date.now()>=reviewDeadline)return declinePendingRepair('Request expired. Nothing ran.');
    clearRepair();
    let result:RepairResult='declined',ran:{exitCode?:number;output?:string}={},note='Declined.';
    if(allow){
      $('repair-note').textContent='Waiting for system approval…';
      try{
        const done=await api.host.repair(offer.repair,turn,offer.command);
        if(done===true){result='done';note='Completed.'}
        else if(done.result==='done'){
          result='done';
          ran={exitCode:done.exitCode,output:cleanOutput(done.output)};
          note='Ran once · exit '+done.exitCode+'.';
        }else{result='unconfirmed';note=done.note}
      }catch{result='unconfirmed';note='Cancelled or not confirmed.'}
    }
    if(link!==active||turn!==controlTurn||$('owner-note').hidden)return;
    $('repair-note').textContent=note;
    active.send({t:'repair',turn,ticket:offer.ticket,repair:offer.repair,result,...ran});
    addActivity('host-activity',{at:Date.now(),summary:(offer.command!==undefined?'Admin command':offer.repair)+' · '+result+(ran.exitCode!==undefined?' · exit '+ran.exitCode:''),outcome:result==='done'?'done':'refused'});
  }
  $('repair-approve').onclick=e=>void decideRepair(e,true);
  $('repair-deny').onclick=e=>void decideRepair(e,false);
  $('test-enable').onclick=async event=>{
    if(!event.isTrusted||$('owner-tools').hidden)return;
    try{
      await api.host.web($<HTMLInputElement>('test-site').value);
      $('test-running').hidden=false;
      $('test-note').textContent='Ready. Give back control to start.';
    }catch(e){$('test-note').textContent=String(e).includes('Node.js')?'Install Node.js 22 or newer for test browsers.':'Enable Use your apps and enter an HTTPS site or localhost.'}
  };
  $('active-control').onclick = () => api.host.control($('owner-note').hidden);
  $('sharing-handback').onclick=event=>{
    if(event.isTrusted && !$('owner-note').hidden)void api.host.control(false).catch(()=>{
      $('sharing-paused-note').textContent='Could not give back control. Finish any open request and try again.';
    });
  };
  api.host.onPresence(available => {
    const note=$('yield-note');
    note.hidden=!$('owner-note').hidden;
    note.textContent=available?'Click or type outside Zoop to pause your helper.':'Use Take control before private input.';
  });
  const deviceStarted=({grants,quiet}:{grants:Grants;quiet:boolean})=>{
    if(joinPending||link||peer){void api.host.end();return}
    quietLocal=quiet;
    $('local-now').hidden=!quiet;
    $('active-name').textContent='Local agent';
    $('yield-note').hidden=true;
    selectedProject=undefined;
    $('share-destination').textContent='nativeFrame' in api.visual
      ? 'All displays · Clips in History'
      : 'All displays · Photos and clips go to Downloads/Zoop';
    $('video-note').textContent='This share · Videos of all displays in your History';
    writeGrants('a',grants);
    showOwner(false);
    const note=$('active-saved-note');
    note.hidden=false;
    note.classList.remove('warn');
    note.textContent='This computer only · 30 minutes · Pause with Take control';
    $('local-trust-off').hidden=true;
    void api.localTrust().then(on=>{
      if(on!==true||view!=='host-active')return;
      note.textContent='This computer only · Always allowed · Runs in the background with no bar';
      $('local-trust-off').hidden=false;
    },()=>undefined);
    resetActivity('host-activity','Nothing yet.');
    renderConnection('host','live',false);
    // Always allowed agents come and go in the background. They have a line on home.
    if(!quiet)show('host-active');
    else if(view==='host-active')$('back').hidden=false;
  };
  $('local-now').onclick=()=>show('host-active');
  api.host.onDevice(deviceStarted);
  api.host.onShowSharing(()=>{
    if(view!=='host-active')return;
    const share=$<HTMLInputElement>('a-share');
    if(!$('a-screen-permission').hidden && !share.checked){
      $('a-screen-settings').focus({preventScroll:true});
      $('a-screen-settings').scrollIntoView({block:'center'});
      return;
    }
    if(share.disabled){
      $('sharing-paused').scrollIntoView({block:'center'});
      $('sharing-handback').focus({preventScroll:true});
      return;
    }
    const target=share.checked?$('a-video'):share;
    target.focus({preventScroll:true});
    target.closest('label')!.scrollIntoView({block:'center'});
  });
  api.host.onScreen(state=>{
    if(state==='off')watchHost?.cancel();
    if(view==='host-active')link?.send({t:'screen',state});
  });
  api.host.onControl(({local,turn,screen})=>{
    if(view!=='host-active')return;
    cue(!local);
    if(local)watchHost?.cancel();
    controlTurn=turn;
    showOwner(local);
    if(!local)clearRepair();
    $('repair-panel').hidden=!repairRequest;
    if(local&&repairRequest){
      const pending=repairRequest;
      reviewDeadline=Date.now()+120000;
      clearTimeout(repairExpiry);
      repairExpiry=setTimeout(()=>{
        if(repairRequest===pending) declinePendingRepair('Request expired. Nothing ran.');
      },120000);
      void api.banner.focus().catch(()=>{});
      const item=recipe(repairRequest.repair,config.platform,repairRequest.command);
      const lines=repairRequest.command?.split('\n').length??1;
      // The whole command stays in the page above Approve, never in a clipped box.
      $('repair-title').textContent=item.title+(lines>1?' · '+lines+' lines':'');
      $('repair-reason').textContent=repairRequest.reason;
      $('repair-action').textContent=item.command;
      $('repair-risk').textContent=repairRequest.repair===COMMAND
        ? 'Runs exactly this, once, with full administrator rights. Approve only if you understand it. Its output goes to the helper.'
        : 'Runs once as administrator. The result goes into the helper’s history.';
      $<HTMLDetailsElement>('owner-tools').open=true;
      $('repair-deny').focus();
    }
    $('files-hold').hidden=!files||local;
    files?.enable(local,turn);
    link?.send({t:'control',local,turn,screen});
    addActivity('host-activity',{at:Date.now(),summary:local?'You took control':'Control returned to helper',outcome:'done'});
  });
  /** The app ended it itself: ending it again could hit what came after it, like a new invite. */
  const quietGone=()=>{
    quietLocal=false;
    $('local-now').hidden=true;
    if(view==='host-active')show('home');
  };
  $('active-end').onclick = () => {
    if(!quietLocal)return endHosting();
    void api.host.end();
    quietGone();
  };
  api.host.onForceEnd(() => quietLocal ? quietGone() : endHosting());
  $('g-share').onchange=()=>{
    approvalAudio($<HTMLInputElement>('g-share').checked);
    queueMicrotask(()=>{renderMacRows();void checkScreenPermission();});
    if ($<HTMLInputElement>('g-share').checked) $<HTMLInputElement>('g-view').checked=true;
    else {
      $<HTMLInputElement>('g-video').checked=false;
      $<HTMLInputElement>('g-audio').checked=false;
      approvalAudio(false);
    }
  };
  $('g-video').onchange=()=>{
    if($<HTMLInputElement>('g-video').checked)approvalAudio(true);
    queueMicrotask(()=>{renderMacRows();void checkScreenPermission();});
    if ($<HTMLInputElement>('g-video').checked) {
      $<HTMLInputElement>('g-share').checked=true;
      $<HTMLInputElement>('g-view').checked=true;
    }
  };
  linkGrantBoxes('g');
  linkGrantBoxes('a', async () => {
    const selected=readGrants('a');
    if(!selected.terminal)declinePendingRepair('Command access turned off. Nothing ran.');
    const grants = (await api.host.setGrants(selected)) as Grants;
    writeGrants('a', grants);
    link?.send({ t: 'grants', grants });
  });
  api.host.onActivity((entry) => addActivity('host-activity', entry));

  $('helper-connect').onclick = () => void startHelping();
  $('helper-invite').addEventListener('input', () => {
    $('helper-join-error').hidden = true;
    updateInviteHint();
    if (view === 'home' && !joinPending) reportStage(inviteLooksValid($<HTMLInputElement>('helper-invite').value) ? 'ready' : null);
  });
  $('helper-invite').addEventListener('keydown', (event) => {
    if (event.key === 'Enter' && !event.shiftKey) {
      event.preventDefault();
      void startHelping();
    }
  });
  $('helper-cancel').onclick = () => {
    stopNetwork();
    api.helper.end();
    show('home');
    $('helper-invite').focus();
  };
  $('helper-end').onclick = () => {
    // Detached first, so its close is never read as a lost connection.
    const current = link;
    link = undefined;
    current?.send({ t: 'bye', reason: 'The helper disconnected.' });
    current?.close(true);
    stopNetwork();
    api.helper.end();
    notice('Disconnected', 'You are no longer connected to the other computer.');
  };
  const giveControl=$<HTMLButtonElement>('helper-handoff');
  giveControl.onclick=()=>{
    const active=link,turn=controlTurn;
    if(!active || !handoffAvailable || recovery?.state!=='live' || !$('helper-note').hidden)return;
    giveControl.disabled=true;
    giveControl.textContent='Waiting for confirmation…';
    active.send({t:'handoff',turn});
    setTimeout(()=>{
      if(active!==link || controlTurn!==turn || !giveControl.disabled)return;
      giveControl.disabled=false;
      giveControl.textContent='Unconfirmed · Try again';
    },4000);
  };
  api.helper.onHandoff(({turn,repair,command,reason,ticket})=>{
    // An older host cannot show a command. Send nothing, so the agent is told to update.
    if(handoffAvailable && (repair!==COMMAND||adminAvailable) && view==='helper-active' && recovery?.state==='live' &&
       (turn??undefined)===controlTurn && $('helper-note').hidden)
      link?.send({t:'handoff',turn:controlTurn,repair,...(repair===COMMAND?{command}:{}),reason,ticket});
  });
  api.helper.onRequest(({ id, request, turn }) => {
    if (!link || view !== 'helper-active' || recovery?.state === 'reconnecting') {
      api.helper.respond(id, { ok: false, error: 'Not connected.' });
      return;
    }
    link.send({ t: 'req', id, request: request as never, turn });
  });
  api.helper.onActivity((entry) => addActivity('helper-activity', entry));
  // The OS noticed first: pause an approved session at once rather than waiting for missed pings.
  window.addEventListener('offline', () => {
    if (recovery) link?.suspect();
  });
  // Back online: ask for liveness proof now; the same channel resumes only if the peer answers.
  window.addEventListener('online', () => link?.probe());

  if (config.local) deviceStarted(config.local);
  if (!config.local || config.local.quiet) show('home');
}

// ---------------------------------------------------------------- accessibility (macOS)

const accessWatch = new AccessWatch({ read: () => api.accessibility.status(), onChange: () => renderAccessibility() });
/** Settings was opened from this screen and the reading has not turned on since. */
let axRequested = false;

/** Poll only while Settings is open on macOS; stop (and drop answers in flight) otherwise. */
function syncAccessWatch(): void {
  const hosting=view==='host-invite'||view==='host-approve'||view==='host-active';
  if (config?.platform === 'darwin' && (hosting || (view === 'home' && $('names').matches(':popover-open'))) && document.visibilityState === 'visible') accessWatch.start();
  else accessWatch.stop();
  syncMediaWatch(config?.platform === 'darwin' && $('names').matches(':popover-open') && document.visibilityState === 'visible');
}

// Screen Recording and Microphone have no change event: read them while Settings is open.
let mediaTimer: ReturnType<typeof setInterval> | undefined;
function syncMediaWatch(on: boolean): void {
  if (on && !mediaTimer) { void renderMediaPermissions(); mediaTimer = setInterval(() => void renderMediaPermissions(), 1500); }
  if (!on && mediaTimer) { clearInterval(mediaTimer); mediaTimer = undefined; }
}
async function renderMediaPermissions(): Promise<void> {
  if (config?.platform !== 'darwin') return;
  const [screen, mic] = await Promise.all([
    api.accessibility.screen().catch(() => 'unknown'),
    api.accessibility.mic().catch(() => 'unknown'),
  ]);
  const row = (key: string, on: boolean, text: string) => {
    const box = $(`${key}-row`);
    if (box.dataset.tone !== (on ? 'on' : 'off')) box.dataset.tone = on ? 'on' : 'off';
    if ($(`${key}-title`).textContent !== text) $(`${key}-title`).textContent = text;
    $(`${key}-button`).hidden = on;
  };
  row('screen-perm', screen === 'granted', screen === 'granted' ? 'Screen Recording on' : 'Screen Recording off · window titles and screenshots');
  row('mic-perm', mic === 'granted', mic === 'granted' ? 'Microphone on' : 'Microphone off · optional, for your voice in recordings');
}

function refreshPreparation(){
  $('prepare-ax').hidden=accessWatch.current!=='off';
  $('mac-prepare').hidden=$('prepare-ax').hidden && $('prepare-screen').hidden;
}
function renderAccessibility(): void {
  if(view==='host-invite')refreshPreparation();
  renderMacRows();
  const reading: AxReading = accessWatch.current;
  if (reading === 'on') axRequested = false;
  const row = axRow(reading, axRequested);
  const box = $('ax-row');
  if (box.dataset.tone !== row.tone) box.dataset.tone = row.tone;
  const title = $('ax-title');
  if (title.textContent !== row.text) title.textContent = row.text;
  $('ax-button').hidden = !row.open;
  $('ax-sep').hidden = !row.relaunch;
  $('ax-relaunch').hidden = !row.relaunch;
  const steps = config.accessSteps ?? 'turn on Zoop in the list';
  $('ax-text').textContent = !row.open ? ''
    : reading === 'some' ? `To allow all apps, select Zoop there, click −, and add it again: ${steps}.`
      : `There, ${steps}.`;
  for (const id of ['g-ax-steps', 'a-ax-steps']) $(id).textContent = `In Settings, ${steps}.`;
  box.title = row.relaunch ? 'Already on in Settings? Relaunch Zoop.' : '';
}

/** Only a real click opens Settings; main opens one fixed pane and takes no arguments. */
async function openAccessibilitySettings(event: MouseEvent): Promise<void> {
  if (!event.isTrusted || !['home','host-invite','host-approve','host-active'].includes(view)) return;
  const button = event.currentTarget as HTMLButtonElement;
  button.disabled = true;
  try {
    await api.accessibility.open();
    axRequested = true;
  } catch (error) {
    console.error(error);
  } finally {
    button.disabled = false;
  }
  renderAccessibility();
  void accessWatch.check();
}

async function relaunchForAccessibility(event: MouseEvent): Promise<void> {
  if (!event.isTrusted || view !== 'home') return;
  const button = $<HTMLButtonElement>('ax-relaunch');
  button.disabled = true;
  try {
    // Refused (false) while an invite or session is in progress.
    if (!(await api.accessibility.relaunch())) button.disabled = false;
  } catch (error) {
    console.error(error);
    button.disabled = false;
  }
}

// ---------------------------------------------------------------- updates

let updateStatus: UpdateStatus = { phase: 'idle' };

/** Read silently once, then follow main's changes. Checks and applies happen only on a click. */
function initUpdates(): void {
  renderUpdate();
  api.updates.onChanged((status) => setUpdate(status));
  api.updates.status().then(setUpdate, (error) => console.error(error));
  for (const id of ['update-action', 'quick-update']) {
    $(id).onclick = event => void runUpdateAction(event);
  }
}

function setUpdate(status: UpdateStatus | undefined): void {
  if (!status || typeof status !== 'object') return;
  updateStatus = status;
  renderUpdate();
}

function renderUpdate(): void {
  const line = updateLine(updateStatus);
  // Surface a real update immediately, without a permanent idle status.
  const quick = $<HTMLButtonElement>('quick-update');
  quick.hidden = line.action?.kind !== 'apply';
  quick.textContent = quick.hidden ? '' : line.phase === 'ready' ? 'Restart to update' : 'Download update';
  const box = $('update');
  if (box.dataset.phase !== line.phase) box.dataset.phase = line.phase;
  box.toggleAttribute('data-busy', line.busy);
  const status = $('update-status');
  if (status.textContent !== line.text) status.textContent = line.text;
  status.title = line.title ?? '';
  status.hidden = !line.text;
  const bar = $('update-bar');
  bar.hidden = line.progress === undefined;
  $('update-fill').style.width = `${line.progress ?? 0}%`;
  const button = $<HTMLButtonElement>('update-action');
  const hadFocus = document.activeElement === button;
  if (line.action) {
    if (button.textContent !== line.action.label) button.textContent = line.action.label;
    button.dataset.kind = line.action.kind;
    button.hidden = false;
    if (document.activeElement === status) button.focus();
  } else {
    button.hidden = true;
    delete button.dataset.kind;
    // Keep keyboard focus on this line while the action is away (e.g. during a check).
    if (hadFocus) status.focus();
  }
}

async function runUpdateAction(event: MouseEvent): Promise<void> {
  if (!event.isTrusted || view !== 'home') return;
  const button = $<HTMLButtonElement>('update-action');
  const kind = button.dataset.kind;
  const phase = updateStatus.phase;
  if (kind === 'apply' && phase !== 'available' && phase !== 'ready') return;
  if (kind !== 'apply' && kind !== 'check') return;
  const quick = $<HTMLButtonElement>('quick-update');
  if (button.disabled || (event.currentTarget === quick && kind !== 'apply')) return;
  if (event.currentTarget === quick && phase === 'available') $('names').showPopover();
  quick.disabled = button.disabled = true;
  try {
    setUpdate(await (kind === 'apply' ? api.updates.apply() : api.updates.check()));
  } catch (error) {
    console.error(error);
    setUpdate({ phase: 'error', message: kind === 'apply' ? 'Couldn’t start the update' : 'Couldn’t check for updates' });
  } finally {
    quick.disabled = button.disabled = false;
  }
}

/** The invite is a secret: masked on screen by default, but always copied exactly. */
function setInviteRevealed(revealed: boolean): void {
  $('invite-code').classList.toggle('masked', !revealed);
  const button = $('invite-reveal');
  button.textContent = revealed ? 'Hide' : 'Show';
  button.setAttribute('aria-pressed', String(revealed));
}

void init();
