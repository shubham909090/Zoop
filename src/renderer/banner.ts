// Always-on-top session bar shown on the helped computer for the whole session.
// Main owns the window (size, position, bar or pill); this page only draws state and
// forwards clicks. Collapsing shrinks the native window itself, never just the content.
import type { HarborApi } from '../preload/preload';
import type { Grants } from '../shared/protocol';

// Guarded so tests can import the pure helpers outside a page.
const api = (globalThis as { harbor?: HarborApi }).harbor;
const SVG = 'http://www.w3.org/2000/svg';

// Fixed, local icon paths (16x16, stroked). Nothing from the peer is ever drawn as markup.
const ICONS = {
  view: ['M1.75 8S4.25 3.25 8 3.25 14.25 8 14.25 8 11.75 12.75 8 12.75 1.75 8 1.75 8z', 'M8 6.25a1.75 1.75 0 1 0 0 3.5 1.75 1.75 0 1 0 0-3.5z'],
  interact: ['M3.5 2.5l9 4.25-3.75 1.25-1.25 3.75z', 'M8.75 8l3.5 3.5'],
  terminal: ['M2.5 3.5h11v9h-11z', 'M5 6.5l2 1.5-2 1.5', 'M8.5 10h2.5'],
  files: ['M4 1.75h5.5L12.5 4.75v9.5h-8.5z', 'M9.5 1.75v3h3'],
} as const;

type Chip = { key: keyof typeof ICONS; label: string; sentence: string };

/** What the helper may do right now: a short chip and a full sentence each. Pure. */
export function grantChips(grants: Partial<Grants> | undefined): Chip[] {
  const g = grants ?? {};
  const chips: Chip[] = [];
  if (g.view === true) chips.push({ key: 'view', label: 'See', sentence: 'see your windows' });
  if (g.interact === true) chips.push({ key: 'interact', label: 'Use apps', sentence: 'click and type in your apps' });
  if (g.files === true) chips.push({ key: 'files', label: 'Files', sentence: 'copy files to and from this computer' });
  if (g.terminal === true) {
    // A terminal session runs commands without a per-command review, so never say "asks" for it.
    chips.push(
      g.terminalSession === true
        ? { key: 'terminal', label: 'Terminal', sentence: 'run commands in a terminal session without asking each time' }
        : { key: 'terminal', label: 'Commands (asks)', sentence: 'ask to run commands (you approve each one)' },
    );
  }
  return chips;
}

function icon(paths: readonly string[]): SVGSVGElement {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('width', '12');
  svg.setAttribute('height', '12');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.6');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  svg.setAttribute('aria-hidden', 'true');
  for (const d of paths) {
    const path = document.createElementNS(SVG, 'path');
    path.setAttribute('d', d);
    svg.append(path);
  }
  return svg;
}

// One line only: drop invisible, control and line-break characters and fold whitespace.
function oneLineName(name: unknown): string {
  const clean = String(name ?? '')
    .replace(/[\p{C}\p{Zl}\p{Zp}]/gu, '')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 60);
  return clean || 'Helper';
}

const $ = (id: string) => document.getElementById(id)!;

/**
 * The bar's status word, verb and whether grant chips show. Paused shows no chips: nothing
 * runs until the connection is back, and End still ends everything. Pure.
 */
export function bannerStatus(reconnecting: boolean): { live: string; verb: string; chips: boolean } {
  return reconnecting ? { live: 'Paused', verb: 'is reconnecting…', chips: false } : { live: 'Live', verb: 'can', chips: true };
}

/** The bar's full sentence, for its tooltip and screen readers. Pure. */
export function bannerSentence(helper: string, grants: Partial<Grants> | undefined, reconnecting: boolean): string {
  if (reconnecting) return `Paused: ${helper} is reconnecting. End stops the session.`;
  const allowed = grantChips(grants);
  return allowed.length
    ? `${helper} is connected and may ${allowed.map((chip) => chip.sentence).join(', ')}.`
    : `${helper} is connected but may not do anything right now.`;
}

/** A linked computer works here for a moment. A help session has the full bar. */
function renderGuest(name: string, activity: string, mild: boolean): void {
  document.body.className = 'guest';
  // An agent of this computer, or a routine: Stop ends what it does now, and nothing else changes.
  const after = mild ? 'Stop ends it.' : 'Stop ends it, and it has to ask you next time.';
  const sentence = mild ? `${name} · ${activity}. ${after}` : `${name} is using this computer${activity ? ` · ${activity}` : ''}. ${after}`;
  $('name').hidden = false;
  $('name').textContent = name;
  $('verb').textContent = activity ? `· ${activity}` : 'is using this computer';
  $('grants').hidden = true;
  $('summary').title = sentence;
  document.querySelector('.bar')!.setAttribute('aria-label', sentence);
  $('end-text').textContent = 'Stop';
  $('end').title = mild ? 'Stop this now' : `Stop ${name} now. It has to ask you next time.`;
}

let owner=false;
let sharing=false;
function render(state: { guest?:boolean; mild?:boolean; mic?:boolean; watching?:boolean; local?: boolean; helperName: string; grants: Grants; collapsed?: boolean; reconnecting?: boolean; capture?: string; resumeScreen?: string; running?: boolean; activity?: string }): void {
  const helper = oneLineName(state.helperName);
  if (state.guest) return renderGuest(helper, state.activity ? oneLineName(state.activity) : '', state.mild === true);
  document.body.classList.remove('guest');
  $('end-text').textContent = 'End';
  const allowed = grantChips(state.grants);
  const reconnecting = state.reconnecting === true;
  owner=state.local===true;
  const resumes=state.resumeScreen==='recording'?'recording':state.capture?'sharing':'';
  const status = owner ? {live:'You', verb:resumes?('· '+resumes+' paused'):'is paused',chips:false} : bannerStatus(reconnecting);
  document.body.classList.toggle('owner',owner);
  $('handoff').textContent=owner?'Give back':'Take control';
  $('handoff').title=owner && resumes?'Give back and resume '+resumes:$('handoff').textContent;
  ($('handoff') as HTMLButtonElement).disabled=owner&&reconnecting;
  document.body.classList.toggle('collapsed', state.collapsed === true);
  document.body.classList.toggle('reconnecting', reconnecting);

  $('name').textContent = helper;
  sharing=!!state.capture;
  const compact=state.collapsed===true;
  const live=$('live');
  const stopping=state.capture==='Capturing' ? (compact?'REC':'REC · Stop') : (compact?'Stop':'Stop sharing');
  $('live-text').textContent = owner ? 'You' : reconnecting ? status.live : sharing ? stopping : compact?'Share':'Share screens';
  live.classList.toggle('sharing',sharing);
  live.toggleAttribute('disabled',owner||reconnecting);
  const mic=sharing && !owner && !reconnecting && state.mic===true;
  $('mic-grant').hidden=!mic;
  live.title=mic?'Microphone enabled · Stop sharing':sharing?'Stop screen sharing':'Open screen sharing and recording permissions';
  live.setAttribute('aria-label',owner||reconnecting ? status.live : live.title);
  // "<name> can [See] [Use apps]": the live dot already says someone is connected.
  // Paused: "<name> is reconnecting…" with no chips, so nothing claims access is live.
  const activity=status.chips && state.activity ? oneLineName(state.activity) : '';
  $('verb').textContent = (state.watching && status.chips ? 'Watching · ' : '') + (activity || (state.running && status.chips ? '· Shell' : status.verb));
  $('grants').hidden = !status.chips || !!activity;
  $('name').hidden=!!activity;
  $('verb').setAttribute('aria-live','polite');
  $('grants').replaceChildren(
    ...(!status.chips
      ? []
      : allowed.length
        ? allowed.map(({ key, label, sentence }) => {
            const el = document.createElement('span');
            el.className = 'chip';
            el.title = `${helper} may ${sentence}`;
            // Several grants show as icons only (CSS); the word stays for one grant and for screen readers.
            const word = Object.assign(document.createElement('span'), { className: 'chip-label', textContent: label });
            el.append(icon(ICONS[key]), word);
            return el;
          })
        : [Object.assign(document.createElement('span'), { className: 'chip none', textContent: 'No access', title: `${helper} may not do anything right now` })]),
  );

  const sentence = owner ? 'You have control. Remote access is paused.'+(resumes?' Give back resumes '+resumes+'.':'') : bannerSentence(helper, state.grants, reconnecting);
  $('summary').title = sentence;
  if(owner||reconnecting) live.title = sentence;
  document.querySelector('.bar')!.setAttribute('aria-label', sentence);
  $('end').title = `End the session: ${helper} loses all access now`;
}

if (api?.banner) {
  api.banner.onState(render);
  $('handoff').onclick=()=>void api.host.control(!owner);
  $('live').onclick=()=>sharing ? void api.visual.stop() : void api.banner.focus(true);
  $('end').addEventListener('click', () => api.banner.end());
  $('open').addEventListener('click', () => api.banner.focus(sharing));
  $('collapse').addEventListener('click', () => api.banner.collapse(true));
  $('expand').addEventListener('click', () => api.banner.collapse(false));
}
