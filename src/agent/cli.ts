import {COMMAND,isRepair,validCommand,validReason} from '../shared/repairs';
import {webRequest} from '../shared/web';
// `Pairkite --cli <command> [args]` for agents and people who prefer a shell
// over MCP. Prints JSON on stdout (markdown for `guide`); exits non-zero on failure.

import { parseEngineRequest } from '../shared/protocol';
import type { LocalRequest } from './tools';

/** `guide` is answered locally (no connection needed); everything else goes to the window. */
export type DeviceRequest={kind:'device';action:'start'|'stop'}|{kind:'device';action:'permissions';waitMs:number}|{kind:'device';action:'run';command:LocalRequest};
export type CliCommand = DeviceRequest | LocalRequest | { kind: 'guide'; more?: true };

/** `zoop local help`: one screen, enough to do a whole task. Shown wherever --help follows a command. */
export const LOCAL_HELP = `Zoop · use the apps on this computer

  zoop local windows --group              open windows and their ids (w-1, w-2...)
  zoop local launch "Notes"               open an app, or a page: launch https://example.com
        --show  first, when the user wants to look at it
  zoop local go w-1 https://...           another page in the same tab of your browser window   (or back, forward, reload)
  zoop local snapshot w-1                 read a window: one control per line, each with a ref
        --query TEXT  --role button  --interactive  --limit 40    keep it short
        --menu  Mac menu bar      --popover  an open picker      --deep  a long page
  zoop local click REF                    click      (--verify shows the window afterwards)
  zoop local set-value REF "text"         fill a field          (--verify goes before REF)
  zoop local type w-1 "text"              type where the cursor is
  zoop local press w-1 cmd+s              key or shortcut: return, escape, tab, ctrl+c...
  zoop local control select REF "Option"  dropdowns; also check, uncheck, expand
  zoop local right-click REF | double-click REF | scroll REF down
  zoop local drag REF REF [before|after]  drag one thing onto, before or after another
  zoop local wait-for w-1 "Done" 60       wait until text appears
  zoop local photo [w-1]                  picture of the screen, or of one window that others may cover (deleted by itself after some minutes)
  zoop local tidy                         last step: close what you opened   (--keep NAME leaves one open)
  zoop local window close w-1             close one window you opened, before that
  zoop local permissions                  what macOS still needs

  zoop local follow [--until "clicks Save"]   what the user does with their own hands, as text   (--stop when done)
  zoop local routine save "Report"        keep what they did, to do it again: routine run "Report" [--set "Amount=500"]
  zoop local routine when "I click Save in Excel" do "Report"     it starts by itself   (routine list | show | change | delete)

  zoop computers                          other computers of this user, linked for good
  zoop on "Office PC" windows --group     every command above also works there: "on", its name, the command
  zoop on "Office PC" watch               show its screen live to the user here   (--stop closes it)
  zoop on "Office PC" watch --control     and the user uses it there with their own mouse and keyboard
  zoop on "Office PC" files send FILE [FOLDER THERE] | files fetch FILE [FOLDER HERE] | terminal "dir"

Take REF from the newest read of that window: a new read replaces the old refs.
How to work well: zoop guide   ·   all commands: zoop help
A model without a shell: connect it to "zoop mcp local" instead.
`;
/** True for `local`, `local help`, `local click --help`, `click --help`... Later words can be text to type. */
export function asksForHelp(args: string[]): boolean {
  const help = (a?: string) => a === '--help' || a === '-h' || a === 'help';
  const inner = args[0] === 'local' ? args.slice(1) : args;
  if (args[0] === 'on' && args.length > 2) return asksForHelp(['local', ...args.slice(2)]);
  return (args[0] === 'local' && (!inner.length || help(inner[0]))) || (inner.length === 2 && inner[1] !== 'help' && help(inner[1]));
}

export const CLI_USAGE = `Zoop agent CLI

  --cli [local] --agent <name> <command>   one name per worker (or ZOOP_AGENT)
  --cli team status                  show window and job assignments
  --cli --agent web team claim w-1 [--task "Test login"] [--wait 15000]
  --cli --agent web team release [w-1]    omit resources to release all
  --cli local start | stop          approve local desktop testing or end it
  --cli local permissions [--wait]  what macOS still needs; --wait blocks until the owner allows it
  --cli local <command>             only this computer, e.g. local windows --group
  --cli computers                   the computers linked with this one: online, locked, what each allows
  --cli computers add CODE          link one for good, with the code Zoop shows there; its user presses Allow once
  --cli computers forget NAME       unlink it
  --cli on NAME <command>           any local command on a linked computer, e.g. on "Office PC" windows --group
  --cli history [offset]            local session shared in History, even after disconnect
  --cli record start|status|stop     background video in History (also --cli local record)
  --cli gesture hover|right|double <frame> <x> <y> | gesture drag <frame> <x> <y> <toX> <toY>\n  --cli gesture drop <frame> <x> <y> <toX> <toY> <destination-window-id>
  --cli watch [--control|--stop]     show the other screen live to your user, in a window here; --control: they use it by hand
  --cli local follow [--until "clicks Save in Notes"] [--wait SECONDS] [--app NAME] [--all] [--stop]   what the user does, as text
  --cli local routine save NAME [--from 2 --to 6]   keep the steps the user did last; also run|show|delete NAME, list
  --cli local routine run NAME [--set "Box=text"]   do it again, with other texts this time
  --cli local routine change NAME STEP '{"text":"Hello"}' [--insert] | change NAME STEP --remove
  --cli local routine when "I click Save in Notes" do NAME   a rule; rule ID on|off|delete
  --cli photo [windowId] | clip [seconds] | point <frame> <x> <y> [text]   Share screens required
  --cli shell open | shell <line|read|interrupt|close> <id> [text]
  --cli launch [--show] <installed app name>  open an app, then list windows (or a web page: https://...)
  --cli go <windowId> <address|back|forward|reload>   another page in the same tab of a browser window you opened
  --cli tidy [--keep NAME]           last step: close the windows, tabs and apps this agent opened, nothing else
  --cli window quit <windowId> "<exact app name>"  Mac only, check confirmed before reporting success
  --cli window <action> <windowId>  focus, minimize or restore one window, or close one you opened
  --cli surface <name>              open start-menu, taskbar or notification-center
  --cli web 1..4 open|read|close|click ELEMENT|fill ELEMENT TEXT   isolated Chrome\n  --cli desk <focus-id> [minimize-id...]   organize explicit windows, then list them
  --cli tab <browser-id> <cmd|ctrl> <1-9> [expected text]   switch and inspect in one trip
  --cli wait-for <windowId> "TEXT" [seconds]   wait (reads only, default 120, max 300) until TEXT shows, e.g. a deploy's "Success"
  --cli flow '<JSON array>'         resolve labels on the device, 1–12 scoped steps\n  --cli batch focus w-1 press w-1 ctrl+l find w-1 Address   one trip, up to 12 steps
  --cli batch click REF wait-for w-1 "Ready"   repeat reads only, never actions
  --cli batch '<JSON array>' [--wait-for TEXT]   same queue, optional final snapshot
  --cli press <windowId> <combo>    send a shortcut to one app instance
  --cli type <windowId> <text>      type into the focused field (rename boxes, fields set-value can't fill)
  --cli scroll <ref> <direction> [amount]   up/down/left/right, 1–30
  --cli scroll <list ref> to <text>         bring a row of a long list into view
  --cli control toggle|check|uncheck|expand|collapse|select REF [OPTION]   native control\n  --cli right-click <ref>           open a control's context menu\n  --cli double-click <ref>          open a file or folder
  --cli guide                       how to use this computer's apps (one page; offline)
  --cli guide more                  the full guide: another computer, teams, recording, flows
  --cli wait                       wait up to 25 seconds for handback
  --cli admin flush-dns|start-printing|stop-printing|restart-printing|check-disk REASON    ask the owner once
  --cli admin command "EXACT COMMAND" REASON    owner approves this exact admin command once
  --cli handoff                     pause all agents and return control to the owner
  --cli session                     connection, remote person and granted permissions
  --cli status                      remote desktop status              (view)
  --cli windows [--app A] [--title T] [--group]
                                    list remote windows, filtered or per app (view)
  --cli snapshot <windowId...>      accessibility tree of one window, or of up
                                    to 5 listed windows in one call      (view)
  --cli snapshot --app A [--title T]
                                    the one matching window; if several match,
                                    nothing is read and candidates are listed
        --deep for partial pages     allow extra time to identify controls
        --menu  (Mac) the app's menu bar (File, Edit, Insert...) instead of the
                window; clicking a menu item brings that app to the front
        --popover  (Mac) the popover this window opened (a chart or color
                picker, a toolbar drop-down) when the window read misses it
        --visual-fallback: save an all-display photo if one foreground window lacks matching controls (Share screens required)
        snapshot filters: --interactive (only controls with refs)
                          --query TEXT  --role ROLE  --limit N (first N)
                          --changes (a look: only what is new or changed since
                          your last read; issues no refs, keeps your refs)
  --cli click [--verify] [--expect TEXT] <ref>
                                    press an element                   (interact)
  --cli set-value [--verify] [--expect TEXT] <ref> <text>
                                    set an element's text              (interact)
        --verify: act once, then return a fresh snapshot of its window
        (snapshot filters apply); --expect TEXT also reports verified
  --cli files ls [path]             list a folder on the other computer (Share files)
  --cli files fetch <path there> [dest here] [--replace]   copy a file here (default Downloads/Zoop)
  --cli files send <path here> [dest there] [--replace]    copy a file there (default its Downloads/Zoop)
                                    full paths or ~/ on the other computer; up to 1 GB,
                                    checked end to end; no prompts once Share files is on
  --cli terminal <command...>       run a shell command                (terminal)
                                    off unless the person enabled it; each command
                                    needs their approval unless they allowed
                                    commands for the whole current session

  Options take --name value or --name=value; -- ends options. For set-value they
  must come before the ref, as the text is used verbatim. terminal takes none.

  --mcp                             run as a stdio MCP server instead (another computer)
  --mcp local [--vision]            MCP server for this computer: few, plain tools for any model
`;

const VALUE_OPTIONS = new Set(['app', 'title', 'query', 'role', 'expect', 'limit']);
const FLAG_OPTIONS = new Set(['group', 'interactive', 'verify', 'deep','visual-fallback','menu','popover','changes']);
const ALLOWED: Record<string, string[]> = {
  windows: ['app', 'title', 'group'],
  snapshot: ['visual-fallback','app', 'title', 'deep', 'interactive', 'query', 'role', 'limit', 'menu', 'popover', 'changes'],
  click: ['verify', 'expect', 'interactive', 'query', 'role', 'limit'],
  'set-value': ['verify', 'expect', 'interactive', 'query', 'role', 'limit'],
};

/** Splits options from positionals. With `leadingOnly`, options end at the first positional (text stays verbatim). */
function splitOptions(command: string, args: string[], leadingOnly: boolean): { options: Record<string, unknown>; rest: string[] } {
  const options: Record<string, unknown> = {};
  const rest: string[] = [];
  const allowed = ALLOWED[command] ?? [];
  let ended = false;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (ended || !arg.startsWith('--') || arg === '--') {
      if (arg === '--' && !ended) { ended = true; continue; }
      rest.push(arg);
      if (leadingOnly) ended = true;
      continue;
    }
    const eq = arg.indexOf('=');
    const name = arg.slice(2, eq < 0 ? undefined : eq);
    if (!allowed.includes(name)) throw new Error(`Unknown option --${name} for ${command}.\n\n${CLI_USAGE}`);
    if (FLAG_OPTIONS.has(name)) {
      if (eq >= 0) throw new Error(`--${name} takes no value.`);
      if(name==='visual-fallback'){options.visualFallback=true;options.savePhoto=true;}
      else options[name] = true;
    } else if (VALUE_OPTIONS.has(name)) {
      const value = eq >= 0 ? arg.slice(eq + 1) : args[++i];
      if (value === undefined) throw new Error(`--${name} needs a value.`);
      options[name] = value;
    }
  }
  return { options, rest };
}

// Fixed arity keeps quoted values opaque, including text that looks like more steps.
// Compile the whole sequence before sending anything. The host validates it again.
function shortBatch(args: string[]): LocalRequest {
  const steps: Record<string, unknown>[] = [];
  let waitFor: string | undefined;
  let index = 0;
  function take() {
    if (index >= args.length) throw Error('Incomplete batch step. Quote each text value as one argument.');
    return args[index++];
  }
  while (index < args.length) {
    const op = take();
    switch (op) {
      case 'focus': case 'restore': case 'minimize':
        steps.push({op:'window', action:op, windowId:take()}); break;
      case 'press': steps.push({op, windowId:take(), key:take()}); break;
      case 'type': steps.push({op:'press', windowId:take(), text:take()}); break;
      case 'control': {
        const action=take(),ref=take();
        steps.push({op,action,ref,...(action==='select'?{option:take()}:{})});
        break;
      }
      case 'click': case 'right-click': case 'double-click':
        steps.push({op:op === 'right-click' ? 'rightClick' : 'click', ref:take(), ...(op === 'double-click' ? {double:true} : {})}); break;
      case 'set-value': steps.push({op:'setValue', ref:take(), text:take()}); break;
      case 'scroll': steps.push({op, ref:take(), direction:take(), amount:Number(take())}); break;
      case 'windows': steps.push({op}); break;
      case 'snapshot': case 'find': case 'wait-for': {
        const windowId = take();
        if (op === 'wait-for') waitFor = take();
        steps.push({op:'snapshot', windowId, ...(op === 'find' ? {query:take()} : {})});
        break;
      }
      default: throw Error('Unknown batch step. Try batch focus w-1 press w-1 ctrl+l find w-1 Address.');
    }
  }
  return {kind:'engine', request:parseEngineRequest({op:'batch', steps, waitFor})};
}

export function parseCliArgs(args: string[]): CliCommand {
  const explicit=args[0]==='--agent';
  const agent=explicit?args[1]:process.env.ZOOP_AGENT;
  if(explicit && !agent)throw Error('Expected an agent name.');
  const req=parseCommand(explicit?args.slice(2):args);
  if(req.kind==='engine' && agent!==undefined)req.request.agent=agent;
  if(explicit && req.kind==='device')throw Error('Use local --agent NAME before a local command.');
  return req;
}

function parseCommand(args:string[]):CliCommand {
  const [command, ...all] = args;
  const leadingOnly = command === 'set-value';
  const { options, rest } = command in ALLOWED ? splitOptions(command, all, leadingOnly) : { options: {}, rest: all };
  const need = (count: number) => {
    if (rest.length < count) throw new Error(`Missing arguments.\n\n${CLI_USAGE}`);
  };
  switch (command) {
    case 'web': {
      const [num,action,element,text]=rest;
      if(!/^[1-4]$/.test(num)||rest.length!==(action==='fill'?4:action==='click'?3:2))throw Error('Use web 1..4 open|read|close|click ELEMENT|fill ELEMENT TEXT');
      return {kind:'engine',request:webRequest({slot:Number(num),action,element,text})};
    }
    case 'desk': {
      if(!rest.length||rest.length>11||new Set(rest).size!==rest.length||
         rest.some(id=>!/^w-[0-9]{1,20}$/.test(id)))throw Error('Give a focus ID and up to ten other distinct window IDs to minimize.');
      return shortBatch([...rest.slice(1).flatMap(id=>['minimize',id]),'focus',rest[0],'windows']);
    }
    case 'tab': {
      const [id,mod,n,text]=rest;
      if((rest.length!==3 && rest.length!==4)||!/^w-[0-9]{1,20}$/.test(id)||!['cmd','ctrl'].includes(mod)||!(/^[1-9]$/.test(n)))
        throw Error('Use tab WINDOW cmd|ctrl 1-9 [expected text].');
      // The host already checks focus, PID and ambiguity before sending a shortcut.
      return shortBatch(['press',id,mod+'+'+n,...(text===undefined?['snapshot',id]:['wait-for',id,text])]);
    }
    case 'team': {
      const [team='status',...params]=all;
      const resources:string[]=[];
      const request:Record<string,unknown>={op:'team',team,resources};
      for(let i=0;i<params.length;i++){
        const arg=params[i];
        if(arg==='--task'||arg==='--wait'){
          const value=params[++i];
          if(!value)throw Error('Missing team option.');
          if(arg==='--task')request.task=value;
          else if(/^\d+$/.test(value))request.waitMs=Number(value);
          else throw Error('Invalid wait.');
        }else resources.push(arg);
      }
      return {kind:'engine',request};
    }
    case 'local': {
      if (all[0]==='start'||all[0]==='stop') {
        if(all.length!==1)throw Error('Use local start or local stop.');
        return {kind:'device',action:all[0]};
      }
      if (all[0]==='permissions') {
        // --wait blocks until macOS reports the grant (up to two minutes).
        if(all.length>2||(all.length===2&&all[1]!=='--wait'))throw Error('Use local permissions [--wait].');
        return {kind:'device',action:'permissions',waitMs:all.length===2?120000:0};
      }
      if(!all.length||['guide','local','history','handoff','admin','watch'].includes(all[0]))throw Error('Use local start, local session or a desktop command.');
      const inner=parseCliArgs(all);
      if(inner.kind!=='session'&&inner.kind!=='engine')throw Error('Invalid local command.');
      return {kind:'device',action:'run',command:inner};
    }
    case 'history':
      if(rest.length>1 || (rest.length && !/^\d+$/.test(rest[0])))throw Error('Use history [offset].');
      return {kind:'history',offset:Number(rest[0]||0)};
    case 'shell':
      return {kind:'engine',request:{op:'shell',action:rest[0],id:rest[1],line:rest.slice(2).join(' ')}};
    case 'record':
      if(rest.length!==1||!['start','status','stop'].includes(rest[0]))throw Error('Use record start, record status or record stop.');
      return {kind:'engine',request:{op:'visual',action:'record-'+rest[0]}};
    case 'watch':
      if(rest.length>1 || (rest.length && !['--stop','--control'].includes(rest[0])))throw Error('Use watch [--control|--stop].');
      return {kind:'engine',request:{op:'visual',action:'watch',...(rest[0]==='--stop'?{stop:true}:rest.length?{control:true}:{})}};
    case 'photo':
      if(rest.length>1 || (rest.length && !/^w-\d{1,20}$/.test(rest[0])))throw Error('Use photo [windowId].');
      return {kind:'engine',request:{op:'visual',action:'photo',savePhoto:true,...(rest.length?{windowId:rest[0]}:{})}};
    case 'clip':
      return {kind:'engine',request:{op:'visual',action:command,savePhoto:false,seconds:rest.length?Number(rest[0]):undefined}};
    case 'gesture': {
      const [gesture,frame,x,y,toX,toY,targetWindowId]=rest;
      if(!['hover','double','right','drag','drop'].includes(gesture)||rest.length!==(gesture==='drop'?7:gesture==='drag'?6:4)||
        (gesture==='drop'&&!/^w-[1-9]\d{0,19}$/.test(targetWindowId))||
        rest.slice(2,6).some(n=>!/^\d{1,4}$/.test(n)||Number(n)>4095))throw Error('Use gesture hover|right|double|drag FRAME X Y [TO_X TO_Y]');
      return {kind:'engine',request:{op:'visual',action:'gesture',gesture,frame,x:Number(x),y:Number(y),...(gesture==='drop'?{targetWindowId}:{}),...(gesture==='drag'||gesture==='drop'?{toX:Number(toX),toY:Number(toY)}:{})}};
    }
    case 'point':
      need(3);
      return {kind:'engine',request:{op:'visual',action:command,frame:rest[0],x:Number(rest[1]),y:Number(rest[2]),text:rest.length>3?rest.slice(3).join(" "):undefined}};
    case 'tidy':
      if(rest.length && (rest[0]!=='--keep' || rest.length<2))throw Error('Use tidy [--keep NAME].');
      return {kind:'engine',request:{op:'tidy',action:'close',...(rest.length?{keep:rest.slice(1).join(' ')}:{})}};
    case 'launch':
      need(1);
      if(rest[0]==='--show'){need(2);return {kind:'engine',request:{op:'launch',app:rest.slice(1).join(' '),show:true}};}
      return {kind:'engine',request:{op:'launch',app:rest.join(' ')}};
    case 'go':
      if(rest.length!==2)throw Error('Use go <windowId> <address|back|forward|reload>.');
      return {kind:'engine',request:parseEngineRequest({op:'launch',windowId:rest[0],app:rest[1]})};
    case 'window':
      need(2);
      if(rest[0]==='close')return {kind:'engine',request:parseEngineRequest({op:'window',action:'close',windowId:rest[1]})};
      if(rest[0]==='quit'){
        if(rest.length!==3 || rest[2].startsWith('--'))throw Error('Use window quit <windowId> "<exact app name>" on Mac.');
        return {kind:'engine',request:{op:'window',action:'quit',windowId:rest[1],expectedApp:rest[2]}};
      }
      if(rest.length!==2)throw Error('Use window <action> <windowId>.');
      return {kind:'engine',request:{op:'window',action:rest[0],windowId:rest[1]}};
    case 'surface':
      need(1);
      return {kind:'engine',request:{op:'surface',surface:rest[0]}};
    case 'flow':
      if(rest.length!==1)throw Error('Use flow with one JSON array.');
      return {kind:'engine',request:parseEngineRequest({op:'flow',steps:JSON.parse(rest[0])})};
    case 'batch':
      need(1);
      if (!rest[0].trimStart().startsWith('[')) return shortBatch(rest);
      if (rest.length!==1 && (rest.length!==3 || rest[1]!=='--wait-for')) throw Error('Use batch JSON [--wait-for TEXT].');
      return {kind:'engine', request:{op:'batch',steps:JSON.parse(rest[0]),waitFor:rest[2]}};
    case 'press':
      need(2);
      if(rest.length!==2 || rest.some(a=>a.startsWith('--')))throw Error('Use press <windowId> <combo>. Force is not supported.');
      if(rest[1].toLowerCase().endsWith('+q') && rest[1].toLowerCase().split('+').includes('cmd'))
        throw Error('Use window quit with the exact app name. Never force.');
      return {kind:'engine',request:{op:'press',windowId:rest[0],key:rest[1]}};
    case 'type':
      need(2);
      return {kind:'engine',request:parseEngineRequest({op:'press',windowId:rest[0],text:rest.slice(1).join(' ')})};
    case 'control': {
      if(rest.length!==(rest[0]==='select'?3:2))throw Error('Use control ACTION REF [OPTION]');
      return {kind:'engine',request:parseEngineRequest({op:'control',action:rest[0],ref:rest[1],option:rest[2]})};
    }
    case 'right-click':
      need(1);
      return {kind:'engine',request:{op:'rightClick',ref:rest[0]}};
    case 'drag':
      if(rest.length!==2&&rest.length!==3)throw Error('Use drag REF REF [before|after]');
      return {kind:'engine',request:parseEngineRequest({op:'drag',ref:rest[0],to:rest[1],place:rest[2]})};
    case 'double-click':
      need(1);
      return {kind:'engine',request:{op:'click',ref:rest[0],double:true}};
    case 'scroll':
      need(2);
      if (rest[1] === 'to') return {kind:'engine',request:{op:'scroll',ref:rest[0],to:rest.slice(2).join(' ')}};
      return {kind:'engine',request:{op:'scroll',ref:rest[0],direction:rest[1],amount:Number(rest[2] ?? 3)}};
    case 'wait-for': {
      const [windowId,text,seconds='120']=rest;
      if((rest.length!==2&&rest.length!==3)||!/^w-\d{1,20}$/.test(windowId)||!text||!/^\d{1,3}$/.test(seconds)||Number(seconds)<1||Number(seconds)>300)
        throw Error('Use wait-for WINDOW "TEXT" [SECONDS up to 300].');
      return {kind:'engine',request:{op:'snapshot',windowId,query:text,waitSeconds:Number(seconds)}};
    }
    case 'guide':
      if (rest.length > 1 || (rest.length && rest[0] !== 'more')) throw Error('Use guide or guide more.');
      return rest.length ? { kind: 'guide', more: true } : { kind: 'guide' };
    case 'admin': {
      // admin command "<exact command>" REASON…  or  admin REPAIR REASON…
      if(rest[0]===COMMAND){
        const [,command,...parts]=rest,reason=parts.join(' ');
        if(!validCommand(command)||!validReason(reason))throw Error('Use admin command "EXACT COMMAND" REASON');
        return {kind:'session',handoff:true,repair:COMMAND,command,reason};
      }
      const [repair,...parts]=rest,reason=parts.join(' ');
      if(!isRepair(repair)||!validReason(reason))throw Error('Choose a listed repair and a short reason, or use admin command "EXACT COMMAND" REASON');
      return {kind:'session',handoff:true,repair,reason};
    }
    case 'handoff':
      if(rest.length)throw Error('Use handoff with no arguments.');
      return {kind:'session',handoff:true};
    case 'wait': return {kind:'session', waitMs:25000};
    case 'session':
      return { kind: 'session' };
    case 'status':
      return { kind: 'engine', request: { op: command } };
    case 'windows':
      return { kind: 'engine', request: { op: command, ...options } };
    case 'snapshot':
      if (options.app === undefined && options.title === undefined) need(1);
      if (rest.length > 1) return { kind: 'engine', request: { op: 'snapshot', windowIds: rest, ...options } };
      return { kind: 'engine', request: { op: 'snapshot', ...(rest.length ? { windowId: rest[0] } : {}), ...options } };
    case 'click':
      need(1);
      return { kind: 'engine', request: { op: 'click', ref: rest[0], ...options } };
    case 'set-value':
      need(2);
      return { kind: 'engine', request: { op: 'setValue', ref: rest[0], text: rest.slice(1).join(' '), ...options } };
    case 'files': {
      const replace=rest.includes('--replace');
      const [action,path,to,...extra]=rest.filter(a=>a!=='--replace');
      const here=(p:string)=>/^(~|\/|[A-Za-z]:[\\/]|\\\\)/.test(p)?p:(globalThis.process?.cwd?.()??'')+'/'+p;
      if(action==='ls'&&to===undefined&&!replace)return {kind:'engine',request:{op:'files',action:'list',...(path?{path}:{})}};
      if((action!=='fetch'&&action!=='send')||!path||extra.length)throw Error('Use files ls [path], files fetch <path there> [dest here] or files send <path here> [dest there], optionally --replace.');
      const local=action==='fetch'?to:path, remote=action==='fetch'?path:to;
      const from=action==='fetch'?remote!:here(local!);
      const dest=action==='fetch'?(local===undefined?undefined:here(local)):remote;
      return {kind:'engine',request:{op:'files',action,path:from,...(dest!==undefined?{to:dest}:{}),...(replace?{replace:true}:{})}};
    }
    case 'terminal':
      need(1);
      return { kind: 'engine', request: { op: 'terminal', command: rest.join(' ') } };
    default:
      throw new Error(command ? `Unknown command "${command}". Run zoop local help for this computer, or zoop help for everything.` : CLI_USAGE);
  }
}
