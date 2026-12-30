// Two Zoops on one throwaway computer, each with its own profile: one uses the computer, the other
// lets it. On Windows they are linked the way people do it: Show code, type it in, Allow. A Mac
// starts out linked, because nobody there can press Allow for the test.
// Never on a computer somebody uses: it writes the list of linked computers and presses Allow.
//   node rust/qa-two.mjs APP CLI --disposable
import { execFileSync, spawn } from 'node:child_process';
import { createHash, createPrivateKey, createPublicKey, randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { homedir, tmpdir } from 'node:os';
import { join } from 'node:path';

const [app, cli, flag] = process.argv.slice(2);
if (flag !== '--disposable') throw Error('Only on a throwaway computer: add --disposable');
const win = process.platform === 'win32';
const usual = win ? join(process.env.APPDATA, 'Zoop Lab') : join(homedir(), 'Library/Application Support/Zoop Lab');
const box = mkdtempSync(join(realpathSync.native(tmpdir()), 'zoop-two-'));
const mine = join(box, 'mine');
const pause = (ms) => new Promise((r) => setTimeout(r, ms));
const results = [];
const need = (yes, what) => { if (!yes) throw Error(what); };
async function job(name, run) {
  const t = Date.now();
  let problem = '';
  try { await run(); } catch (e) { problem = String(e.message ?? e).slice(0, 600); }
  results.push(problem);
  console.log(`${problem ? 'NOT OK ' : 'ok     '} ${name}  [${Date.now() - t} ms]${problem ? `\n        ${problem}` : ''}`);
}
/** The Zoop that uses the other one. */
const env = { ...process.env, PAIRKITE_PROFILE: mine, ZOOP_AGENT: 'two' };
const zoop = (...args) => run(env, 'zoop', args);
/** The other way round: the one that lets it, and was allowed nothing itself. */
const { PAIRKITE_PROFILE: _, ...back } = env;
const zoopBack = (...args) => run(back, 'zoop (back)', args);
function run(env, as, args, by = [cli]) {
  const t = Date.now();
  try {
    const out = execFileSync(by[0], [...by.slice(1), ...args], { env, encoding: 'utf8', timeout: 100_000, stdio: ['ignore', 'pipe', 'pipe'] });
    console.log(`  $ ${as} ${args.join(' ').slice(0, 110)}  [${Date.now() - t} ms]\n    ${out.trim().slice(0, 500).replaceAll('\n', '\n    ')}`);
    return out;
  } catch (e) {
    const out = `${e.stdout ?? ''}${e.stderr ?? ''}` || String(e);
    console.log(`  $ ${as} ${args.join(' ').slice(0, 110)}  [${Date.now() - t} ms, refused]\n    ${out.trim().slice(0, 500)}`);
    return Object.assign(new String(out), { refused: true });
  }
}
const start = (...args) => (win || args.length > 1
  ? spawn(app, args, { detached: true, stdio: 'ignore' }).unref()
  : execFileSync('open', ['-n', '-g', '-a', '/Applications/Zoop.app', '--args', ...args]));
const stopUsual = () => (win
  ? execFileSync('powershell', ['-NoProfile', '-Command', `Get-CimInstance Win32_Process -Filter "Name='zoop.exe'" | ? { $_.CommandLine -notmatch 'user-data-dir|mcp' } | % { Stop-Process -Id $_.ProcessId -Force }`])
  : execFileSync('sh', ['-c', `ps -axo pid=,command= | grep -E '^ *[0-9]+ /Applications/Zoop[.]app/Contents/MacOS/zoop( |$)' | grep -v user-data-dir | awk '{print $1}' | xargs kill`]));
async function until(check, seconds, what) {
  for (let t = Date.now(); Date.now() - t < seconds * 1000; await pause(500)) { const v = await check(); if (v) return v; }
  throw Error(what);
}
function person(seed) {
  const key = createPrivateKey({ key: Buffer.concat([Buffer.from('302e020100300506032b657004220420', 'hex'), seed]), format: 'der', type: 'pkcs8' });
  return createPublicKey(key).export({ format: 'der', type: 'spki' }).subarray(-32).toString('hex');
}
/** Presses a button in the window of Zoop, or reads the code there, like a person does. An invite is
 *  handed over in the environment, so that no error message can show it. */
function hand(script, { other = false, invite = '' } = {}) {
  return execFileSync('powershell', ['-NoProfile', '-Command', `
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]; $T = [System.Windows.Automation.TreeScope]; $C = [System.Windows.Automation.Condition]::TrueCondition
$ids = Get-CimInstance Win32_Process -Filter "Name='zoop.exe'" | ? { ${other ? "$_.CommandLine -match 'user-data-dir'" : "$_.CommandLine -notmatch 'user-data-dir'"} -and $_.CommandLine -notmatch 'mcp' } | % ProcessId
function All { $A::RootElement.FindAll($T::Children, $C) | ? { $ids -contains $_.Current.ProcessId } | % { $_.FindAll($T::Descendants, $C) } }
function Press($name) { $b = All | ? { $_.Current.Name -eq $name -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' } | select -First 1
  if ($b) { $b.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke(); 'pressed' } }
${script}`], { encoding: 'utf8', timeout: 60_000, env: { ...process.env, ZOOP_QA_INVITE: invite } }).trim();
}
/** One session of the small-model tools, or of the tools for other computers. */
function session(...args) {
  const p = spawn(cli, args, { env: session.env ?? env, stdio: ['pipe', 'pipe', 'inherit'] });
  let buf = '', n = 0;
  const waiting = new Map();
  p.stdout.on('data', (d) => { buf += d; for (let i; (i = buf.indexOf('\n')) >= 0;) { const m = JSON.parse(buf.slice(0, i)); buf = buf.slice(i + 1); waiting.get(m.id)?.(m); } });
  const rpc = (method, params) => new Promise((ok, no) => {
    const id = ++n, late = setTimeout(() => no(Error(`${method} took over 100 s`)), 100_000);
    waiting.set(id, (m) => { clearTimeout(late); ok(m.result ?? m.error); });
    p.stdin.write(JSON.stringify({ jsonrpc: '2.0', id, method, params }) + '\n');
  });
  return {
    rpc,
    end: () => p.stdin.end(),
    async call(name, args = {}) {
      const t = Date.now(), r = await rpc('tools/call', { name, arguments: args });
      const text = r?.content?.[0]?.text ?? JSON.stringify(r);
      console.log(`  > ${name} ${JSON.stringify(args)}  [${Date.now() - t} ms${r?.isError ? ', error' : ''}]\n    ${text.slice(0, 400).replaceAll('\n', '\n    ')}`);
      return Object.assign(new String(text), { failed: !!r?.isError });
    },
  };
}

// ---- link them
let there = '';
if (win) {
  start(`--user-data-dir=${mine}`, '--background');
  await until(() => existsSync(join(mine, 'preferences.json')) || /"ok"/.test(zoop('computers')), 40, 'the second Zoop does not start');
  let linking;
  await job('one computer shows a code', async () => {
    start();
    await pause(4000);
    await until(() => hand(`Press 'Show code'`) === 'pressed', 40, 'no button Show code');
    const code = await until(() => hand(`All | % { $_.Current.Name } | ? { $_ -cmatch '^[0-9A-Z]{4}-[0-9A-Z]{4}$' } | select -First 1`), 40, 'no code on the screen');
    linking = new Promise((ok) => {
      const p = spawn(cli, ['computers', 'add', code], { env });
      let out = '';
      p.stdout.on('data', (d) => (out += d)); p.stderr.on('data', (d) => (out += d));
      p.on('close', () => ok(out));
    });
  });
  await job('the other one types it, and one Allow links them', async () => {
    await until(() => hand(`Press 'Allow'`) === 'pressed', 60, 'no Allow on the screen');
    const said = await linking;
    console.log('   ', said.trim());
    there = JSON.parse(said).linked;
    need(there, 'not linked');
  });
} else {
  // Both keep the key of the other already.
  const [a, b] = [randomBytes(32), randomBytes(32)];
  const all = { see: true, apps: true, files: true, commands: true, ask: false };
  const row = (seed, name, more) => ({ id: person(seed), name, platform: 'darwin', version: '', linked: Date.now(), seen: Date.now(), uses: null, lets: null, ...more });
  const write = (dir, v) => { mkdirSync(dir, { recursive: true, mode: 0o700 }); writeFileSync(join(dir, 'computers.json'), JSON.stringify(v), { mode: 0o600 }); };
  write(usual, { key: a.toString('hex'), computers: [row(b, 'Desk', { lets: all })] });
  write(mine, { key: b.toString('hex'), computers: [row(a, 'Studio', { uses: all })] });
  there = 'Studio';
  stopUsual();
  await pause(1500);
  start('--background');
  start(`--user-data-dir=${mine}`, '--background');
  // macOS asks each of them about the local network, in front of everything else.
  for (let i = 0; i < 12; i++) {
    await pause(1000);
    try { execFileSync('osascript', ['-e', 'tell application "System Events" to tell process "UserNotificationCenter" to click button "Allow" of window 1'], { stdio: 'ignore', timeout: 10_000 }); console.log('  allowed the local network'); } catch { /* No question on the screen. */ }
  }
}

// ---- use it
await job('it is in the list, and online', () => until(() => {
  const v = JSON.parse(zoop('computers'));
  return v.computers?.some((c) => c.name === there && c.state === 'online');
}, 90, 'not online'));
const editor = win ? 'Notepad' : 'TextEdit';
let id = '';
await job('its windows, an app, typing and reading back', async () => {
  need(!zoop('on', there, 'windows', '--group').refused, 'no windows');
  zoop('on', there, 'launch', editor);
  id = await until(() => zoop('on', there, 'windows', '--app', editor).match(/w-\d+/)?.[0], 30, 'the app did not open');
  if (!win) {
    // A Mac may start with the panel to open a file.
    if (/New Document/.test(zoop('on', there, 'snapshot', id))) {
      const ref = zoop('on', there, 'snapshot', id, '--query', 'New Document').match(/@\S+/)[0];
      zoop('on', there, 'click', ref);
      await pause(1500);
      id = zoop('on', there, 'windows', '--app', editor).match(/w-\d+/)[0];
    }
  }
  zoop('on', there, 'type', id, 'hello from the other computer\nand a second line');
  await until(() => /hello from the other computer[\s\S]{1,6}and a second line/i.test(zoop('on', there, 'snapshot', id)), 20, 'the text is not there');
});
/** What the whole screen looks like now, for the person who reads the results. */
function picture(name) {
  const file = join(process.cwd(), 'raw', `${name}.png`);
  mkdirSync(join(process.cwd(), 'raw'), { recursive: true });
  try {
    if (!win) return execFileSync('screencapture', ['-x', file]);
    execFileSync('powershell', ['-NoProfile', '-Command', `Add-Type -AssemblyName System.Windows.Forms, System.Drawing
$b = [System.Windows.Forms.SystemInformation]::VirtualScreen; $i = New-Object System.Drawing.Bitmap $b.Width, $b.Height
[System.Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size); $i.Save('${file}')`]);
  } catch (e) { console.log('  no picture', String(e).slice(0, 200)); }
}
/** The live window says so as soon as it has a picture. */
const live = (name) => hand(`All | % { $_.Current.Name } | ? { $_ -eq 'The screen of ${name}, live' } | select -First 1`, { other: true });
await job('a picture of the screen there, and the next step still works', async () => {
  // The agent of the jobs before keeps its window for 20 seconds, and nobody takes a picture meanwhile.
  const photo = await until(() => { const p = zoop('on', there, 'photo'); return !/RESOURCE_BUSY/.test(p) && p; }, 40, 'another agent still has a window');
  need(!photo.refused && existsSync(JSON.parse(photo).path), 'no picture');
  // The question that macOS itself asks once a month, for the person at the computer.
  if (!win) await until(() => {
    try {
      const who = execFileSync('osascript', ['-e', `tell application "System Events"
set found to ""
repeat with p in (every process)
  try
    if exists (button "Allow" of window 1 of p) then
      set found to found & (name of p) & " / " & (bundle identifier of p)
      click button "Allow" of window 1 of p
    end if
  end try
end repeat
return found
end tell`], { encoding: 'utf8', timeout: 30_000 }).trim();
      if (who) console.log(`  allowed what macOS asked in ${who}`);
      return who;
    } catch (e) { console.log(String(e).slice(0, 200)); }
  }, 8, '').catch(() => console.log('  macOS asked nothing'));
  need(!zoop('on', there, 'type', id, ' after a picture').refused, 'typing is refused after a picture');
  await until(() => /after a picture/i.test(zoop('on', there, 'snapshot', id)), 20, 'the text is not there');
});
await job('its screen is shown live to the user here, without a question', async () => {
  const t = Date.now(), said = zoop('on', there, 'watch');
  need(!said.refused && JSON.parse(said).watching === there, 'no window');
  if (win) await until(() => live(there), 30, 'no picture in the window');
  console.log(`  a picture after ${Date.now() - t} ms`);
  await pause(4000);
  picture('live');
  // Here the live window is on the same screen and has the keyboard now.
  zoop('on', there, 'window', 'focus', id);
  await pause(1000);
  if (win) console.log(`  the keyboard goes to: ${hand(`1..3 | % { $e = $A::FocusedElement; "$($e.Current.ControlType.ProgrammaticName) '$($e.Current.Name)' $($e.Current.ClassName) of $((Get-Process -Id $e.Current.ProcessId).ProcessName)"; Start-Sleep -Milliseconds 500 }`)}`);
  need(!zoop('on', there, 'type', id, ' while it is watched').refused, 'typing is refused while it is shown');
  await pause(1500);
  picture('live-typed');
  need(JSON.parse(zoop('on', there, 'watch', '--stop')).closed === true, 'the window was not there any more');
  if (win) await until(() => !live(there), 10, 'the window is still there');
});
if (win) await job('a page of Windows Settings opens by its address, and its dropdown takes one step', async () => {
  const opened = zoop('on', there, 'launch', 'ms-settings:colors');
  const at = !opened.refused && opened.match(/w-\d+/)?.[0];
  need(at, 'the page did not open');
  const mode = () => zoop('on', there, 'snapshot', at, '--query', 'mode').match(/(@\S+) combobox [^"]*"([^"]*mode[^"]*)"[^\n]{0,140}/i);
  const [line, ref] = await until(mode, 20, 'no dropdown for the mode');
  const wanted = /Dark/.test(line) ? 'Light' : 'Dark';
  picture('settings');
  const chosen = zoop('on', there, 'control', 'select', ref, wanted);
  picture('settings-chosen');
  need(!chosen.refused, 'it was not chosen');
  await until(() => mode()?.[0].includes(wanted), 10, 'the dropdown shows something else');
});
const data = randomBytes(3_000_000), sum = (b) => createHash('sha256').update(b).digest('hex');
await job('a file goes there and comes back the same', async () => {
  const file = join(box, 'data.bin'), far = join(box, 'far'), back = join(box, 'back');
  for (const d of [far, back]) mkdirSync(d);
  writeFileSync(file, data);
  need(!zoop('on', there, 'files', 'send', file, join(far, 'data.bin')).refused, 'not sent');
  need(sum(readFileSync(join(far, 'data.bin'))) === sum(data), 'not the same there');
  need(!zoop('on', there, 'files', 'fetch', join(far, 'data.bin'), join(back, 'data.bin')).refused, 'not fetched');
  need(sum(readFileSync(join(back, 'data.bin'))) === sum(data), 'not the same here');
});
await job(win ? 'a command that was not allowed is refused' : 'a command that was allowed runs', async () => {
  const out = zoop('on', there, 'terminal', 'echo zoop-$((40+2))');
  if (win) need(out.refused && /NOT_ALLOWED/.test(out), 'it was not refused');
  else need(/zoop-42/.test(out), 'no answer');
});
await job('the other way round nothing works: no windows, apps, typing, files or commands', async () => {
  const list = JSON.parse(zoopBack('computers')).computers;
  need(list.length === 1, 'does not know the first one');
  const first = list[0].name, secret = join(box, 'secret.txt'), got = join(box, 'got.txt'), left = join(box, 'left.txt');
  writeFileSync(secret, 'only for this side');
  writeFileSync(got + '.src', 'from the other side');
  const tries = [
    ['windows'], ['snapshot', id], ['launch', editor], ['type', id, 'typed back'], ['tidy'],
    ['files', 'ls', box], ['files', 'fetch', secret, got], ['files', 'send', got + '.src', left],
    ['terminal', `echo hi > "${left}"`],
  ];
  // Its own book says it may do all of this. Only what the other side wrote down counts.
  const book = join(usual, 'computers.json'), was = readFileSync(book, 'utf8'), lie = JSON.parse(was);
  lie.computers[0].uses = { see: true, apps: true, files: true, commands: true, ask: false };
  for (const text of [was, JSON.stringify(lie)]) {
    writeFileSync(book, text, { mode: 0o600 });
    for (const what of tries) {
      const out = zoopBack('on', first, ...what);
      need(out.refused && /does not let this computer use it.*NOT_ALLOWED/s.test(out), `${what.slice(0, 2).join(' ')} was not refused: ${String(out).slice(0, 200)}`);
    }
  }
  writeFileSync(book, was, { mode: 0o600 });
  need(!existsSync(got) && !existsSync(left), 'a file was copied or written');
  need(!/typed back/.test(zoop('on', there, 'snapshot', id)), 'it typed');
});
await job('the simple tools work on both computers', async () => {
  const s = session('mcp', 'local');
  await s.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'qa', version: '1' } });
  const names = (await s.rpc('tools/list', {})).tools.map((t) => t.name);
  need(names.includes('use_computer') && names.includes('copy_file') && names.includes('show_screen'), 'no tools for other computers');
  need(!(await s.call('use_computer', { name: there })).failed, 'cannot go there');
  need(/hello from the other computer/i.test(await s.call('read_window', { window: id })), 'does not read there');
  need(!(await s.call('use_computer', { name: 'this computer' })).failed, 'cannot come back');
  const [no, then] = await Promise.all([s.call('use_computer', { name: 'Nowhere' }), s.call('open_app', { name: editor })]);
  need(no.failed && then.failed && /Not done/.test(then), 'went on after it could not go there');
  s.end();
});
await job('the tools for other computers want its name', async () => {
  const s = session('mcp');
  await s.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'qa', version: '1' } });
  need(new RegExp(there).test(await s.call('remote_computers')), 'not in the list');
  need(/"connected": ?true/.test(await s.call('remote_session', { computer: there })), 'not connected');
  need(/WHICH_COMPUTER/.test(await s.call('remote_windows', {})), 'took one by itself');
  need(/w-\d+/.test(await s.call('remote_windows', { computer: there })), 'no windows by name');
  s.end();
});
const fromNpm = process.env.ZOOP_NPM_CLI;
if (fromNpm) await job('the command line from npm knows the other computer too', async () => {
  const npm = (...args) => run(env, 'zoop (npm)', args, [process.execPath, fromNpm]);
  need(JSON.parse(npm('computers')).computers?.some((c) => c.name === there), 'not in the list');
  need(/w-\d+/.test(npm('on', there, 'windows', '--group')), 'no windows');
  need(/hello from the other computer/i.test(npm('on', there, 'snapshot', id)), 'does not read there');
  const no = npm('on', 'Nowhere', 'windows');
  need(no.refused && /NO_COMPUTER/.test(no), 'a wrong name is no error');
  const ask = '{"jsonrpc":"2.0","id":1,"method":"tools/list"}\n';
  need(/"remote_computers"/.test(execFileSync(process.execPath, [fromNpm, 'mcp'], { env, input: ask, encoding: 'utf8', timeout: 30_000 })), 'no tool for the list');
});
await job('it is as before after Zoop there was closed and opened: nobody has to allow anything', async () => {
  stopUsual();
  await pause(1500);
  start('--background');
  await until(() => !zoop('on', there, 'windows').refused, 60, 'not back');
});
await job('what was opened there is closed again', async () => {
  const out = zoop('on', there, 'tidy');
  need(!out.refused, 'refused');
});
await job('unlinked means gone, on both sides', async () => {
  need(!zoop('computers', 'forget', there).refused, 'refused');
  need(/NO_COMPUTER/.test(zoop('on', there, 'windows')), 'still there');
  await until(() => !JSON.parse(readFileSync(join(usual, 'computers.json'), 'utf8')).computers.length, 30, 'the other side still knows this one');
});
if (win) {
  // The other way in: somebody asks for help with an invite. Allowed once means never asked again.
  const press = (name, other) => hand(`Press '${name}'`, { other }) === 'pressed';
  let before = '';
  const join = async () => {
    await until(() => press('Create an invite'), 40, 'no button Create an invite');
    const invite = await until(() => press('Copy invite') && hand('Get-Clipboard -Raw').match(/^WH2-\S+$/)?.[0].replace(before || ' ', ''), 60, 'no invite');
    before = invite;
    await until(() => hand(`$f = All | ? { $_.Current.Name -eq 'Code or invite from the other computer' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Edit' } | select -First 1
if ($f) { $f.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue($env:ZOOP_QA_INVITE); 'typed' }`, { other: true, invite }) === 'typed', 40, 'no field for the invite');
    await until(() => press('Join', true), 20, 'cannot join');
  };
  const seen = (name) => hand(`if (All | ? { $_.Current.Name -eq '${name}' }) { 'yes' }`) === 'yes';
  const end = async () => {
    need(press('End session'), 'cannot end it');
    for (const other of [false, true]) await until(() => press('Done', other), 30, 'the end is not shown');
  };
  await job('help with an invite: one Allow, and it is remembered', async () => {
    execFileSync('powershell', ['-NoProfile', '-Command', `Get-CimInstance Win32_Process -Filter "Name='zoop.exe'" | ? { $_.CommandLine -match 'user-data-dir' } | % { Stop-Process -Id $_.ProcessId -Force }`]);
    await pause(1500);
    // The person here let agents use this computer before.
    const kept = `${mine}\\preferences.json`;
    writeFileSync(kept, JSON.stringify({ ...(existsSync(kept) ? JSON.parse(readFileSync(kept, 'utf8')) : { sounds: true, remember: true }), localTrust: true }));
    start(`--user-data-dir=${mine}`);
    start();
    await pause(4000);
    await join();
    await until(() => press('Allow'), 90, 'no Allow on the screen');
    await until(() => seen('End session'), 60, 'not connected');
    // An agent shows the screen: the person here is asked once, then it goes on by itself.
    const said = zoop('watch');
    need(!said.refused, 'no live window');
    const name = JSON.parse(said).watching;
    // Pressed once. The number of the button tells whether it is still the same question.
    console.log(await until(() => {
      const out = hand(`$f = { All | ? { $_.Current.Name -eq 'Share screen' -and $_.Current.ControlType.ProgrammaticName -eq 'ControlType.Button' } | select -First 1 }
$b = & $f; if (!$b) { exit }
"button $($b.GetRuntimeId() -join '.') enabled $($b.Current.IsEnabled) offscreen $($b.Current.IsOffscreen) at $($b.Current.BoundingRectangle)"
$b.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
1..6 | % { Start-Sleep -Milliseconds 500; $n = & $f; if ($n) { "after $($_ * 500) ms: $($n.GetRuntimeId() -join '.')" } else { "after $($_ * 500) ms: gone" } }`);
      return out;
    }, 30, 'nobody was asked to share the screen'));
    const words = (other) => hand(`(All | % { $_.Current.Name } | ? { $_ -match 'screen|shar|moment|control|picture' } | select -Unique) -join ' | '`, { other });
    await until(() => live(name) || console.log(`    here: ${words(false)}\n    there: ${words(true)}`), 25, 'no picture in the live window');
    await pause(3000);
    picture('live-help');
    need(!zoop('photo').refused, 'no picture');
    need(!zoop('windows').refused, 'nothing works after a picture');
    need(JSON.parse(zoop('watch', '--stop')).closed === true, 'the live window was gone');
    // Meanwhile agents use the computer of the helper as ever, and neither work disturbs the other.
    const own = JSON.parse(zoop('local', 'windows')).windows?.[0]?.windowId;
    need(own && !zoop('local', 'snapshot', own).refused, 'the own computer cannot be used while helping');
    need(!zoop('windows').refused && !zoop('local', 'snapshot', own).refused, 'one of the two stopped');
    await end();
    need(!zoop('local', 'windows').refused, 'the own computer cannot be used after helping');
    const v = await until(() => { const v = JSON.parse(zoop('computers')); return v.computers?.length === 1 && v; }, 30, 'not remembered');
    there = v.computers[0].name;
    await until(() => !zoop('on', there, 'windows').refused, 60, 'cannot use it without an invite');
  });
  await job('the second time nobody is asked', async () => {
    await join();
    await until(() => { need(!seen('Allow'), 'it asked again'); return seen('End session'); }, 90, 'not connected');
    // Two live screens at once lie side by side.
    need(!zoop('watch').refused, 'no live window');
    const all = zoop('on', 'all', 'watch');
    need(!all.refused && JSON.parse(all).watching.length === 1, 'not all of them are shown');
    await pause(3000);
    picture('live-two');
    need(JSON.parse(zoop('on', 'all', 'watch', '--stop')).closed === 2, 'two windows were expected');
    press('Not now');
    await pause(1000);
    await end();
  });
}
/** Writes a line each time another app or window is in front, as the window server tells it. */
const WATCH = String.raw`#import <Cocoa/Cocoa.h>
#import <dlfcn.h>
int main(int c, char **v) { @autoreleasepool {
  OSStatus (*get)(ProcessSerialNumber *) = (OSStatus (*)(ProcessSerialNumber *))dlsym(RTLD_DEFAULT, "_SLPSGetFrontProcess");
  for (int d = 1; d >= 0; d--) { CGEventRef e = CGEventCreateKeyboardEvent(0, 79, d); CGEventPost(kCGHIDEventTap, e); CFRelease(e); }
  NSString *was = @""; double t0 = CFAbsoluteTimeGetCurrent();
  while (CFAbsoluteTimeGetCurrent() - t0 < atof(v[1])) { @autoreleasepool {
    ProcessSerialNumber s; pid_t p = 0; get(&s); GetProcessPID(&s, &p);
    NSString *top = @"";
    for (NSDictionary *w in (NSArray *)CFBridgingRelease(CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements, 0)))
      if ([w[@"kCGWindowLayer"] intValue] == 0 && [w[@"kCGWindowBounds"][@"Height"] doubleValue] > 100) { top = [NSString stringWithFormat:@"%@ %@", w[@"kCGWindowOwnerName"], w[@"kCGWindowNumber"]]; break; }
    NSString *now = [NSString stringWithFormat:@"%@ | %@", [NSRunningApplication runningApplicationWithProcessIdentifier:p].localizedName, top];
    if (![now isEqual:was]) { printf("%.0f %s\n", (CFAbsoluteTimeGetCurrent() - t0) * 1000, now.UTF8String); fflush(stdout); was = now; }
    usleep(2000);
  } }
} return 0; }`;
const WATCH_WINDOWS = `Add-Type @'
using System; using System.Text; using System.Threading; using System.Diagnostics; using System.Runtime.InteropServices;
public static class Watch {
  [DllImport("user32")] static extern IntPtr GetForegroundWindow();
  [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int n);
  [DllImport("user32")] static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
  public static void Run(int ms) {
    keybd_event(0x87, 0, 0, UIntPtr.Zero); keybd_event(0x87, 0, 2, UIntPtr.Zero);
    var t = Stopwatch.StartNew(); var was = IntPtr.Zero;
    while (t.ElapsedMilliseconds < ms) {
      var h = GetForegroundWindow();
      if (h != was && h != IntPtr.Zero) { var b = new StringBuilder(200); GetClassName(h, b, 200); Console.WriteLine(t.ElapsedMilliseconds + " " + h + " " + b); Console.Out.Flush(); was = h; }
      Thread.Sleep(2);
    }
  }
}
'@
[Watch]::Run(90000)`;
{
  const watch = join(box, 'watch');
  const chrome = 'Google Chrome';
  session.env = back;
  const local = session('mcp', 'local');
  await local.rpc('initialize', { protocolVersion: '2025-06-18', capabilities: {}, clientInfo: { name: 'qa', version: '1' } });
  /** How long something else than the window of the person was to be seen meanwhile. */
  const away = async (act) => {
    const p = win ? spawn('powershell', ['-NoProfile', '-Command', WATCH_WINDOWS]) : spawn(watch, ['90']);
    let out = '';
    p.stdout.on('data', (d) => (out += d));
    const over = new Promise((ok) => p.on('close', ok));
    await until(() => out, 30, 'the watch does not start');
    const since = Date.now();
    await pause(2500);
    try { await act(); } finally { p.kill(); await over; }
    const lines = out.trim().split(/\r?\n/).map((l) => [+l.split(' ')[0], l.slice(l.indexOf(' ') + 1)]);
    console.log(`    ${out.trim().replaceAll('\n', '\n    ')}`);
    const last = lines.at(-1)[1] === lines[0][1];
    return { last, ms: lines.reduce((sum, [t, who], i) => sum + (who === lines[0][1] ? 0 : (lines[i + 1]?.[0] ?? Date.now() - since) - t), 0) };
  };
  // An app started just now has the front, on both.
  // Nothing to write to: an app keeps that open, and this would wait for its end.
  const show = (what, ...args) => (win ? execFileSync('cmd', ['/c', 'start', '', what, ...args], { stdio: 'ignore', timeout: 20_000 }) : execFileSync('open', ['-a', what, ...args]));
  const [notes, browser] = win ? ['notepad', 'chrome'] : ['TextEdit', chrome];
  const pages = [['another app', () => show(notes), chrome], ['the same browser', () => show(browser, 'https://example.com/?of-the-person'), chrome]];
  // Safari gets a window of the agent's own from its menu.
  if (!win) pages.push(['the same Safari', () => show('Safari', 'https://example.com/?of-the-person'), 'Safari']);
  for (const [who, before, within] of pages)
    await job(`a page opens, and the person goes on in ${who}`, async () => {
      if (!existsSync(`${watch}.m`)) {
        writeFileSync(`${watch}.m`, WATCH);
        // Not the page that asks a new user to sign in.
        const profile = win ? join(process.env.LOCALAPPDATA, 'Google/Chrome/User Data') : join(homedir(), 'Library/Application Support/Google/Chrome');
        mkdirSync(profile, { recursive: true });
        if (!existsSync(join(profile, 'First Run'))) writeFileSync(join(profile, 'First Run'), '');
        if (!win) execFileSync('clang', ['-w', '-fobjc-arc', '-framework', 'Cocoa', '-framework', 'Carbon', `${watch}.m`, '-o', watch]);
        show(browser, 'https://example.com/?first');
        await pause(10_000);
      }
      const times = [];
      // Its first window takes a while.
      if (within === 'Safari') { before(); await pause(6000); }
      for (let i = 0; i < 4; i++) {
        before();
        await pause(1500);
        // On a slow Mac the app comes to the front and its window stays under the browser's.
        if (!win && who === 'another app') execFileSync('osascript', ['-e', 'tell application "System Events" to tell process "TextEdit" to perform action "AXRaise" of window 1'], { timeout: 20_000 });
        await pause(1000);
        times.push(await away(async () => {
          need(!(await local.call('open_website', { url: `https://example.com/?${who.length}-${i}`, browser: within })).failed, 'the page did not open');
          await pause(5000);
        }));
      }
      console.log(`  something else was in front for ${times.map((t) => `${t.ms} ms`).join(', ')}`);
      need(times.every((t) => t.last), 'their window did not come back');
      // Safari makes the agent's window itself, in front of the person's.
      need(times.every((t) => t.ms < (within === 'Safari' ? 5000 : 400)), 'the page was in front for too long');
    });
  await job('an app opens, and the person goes on in another app', async () => {
    const app = 'Calculator';
    show(notes);
    await pause(2500);
    const seen = await away(async () => {
      const done = zoopBack('local', 'launch', app);
      need(!done.refused, `it did not open: ${done}`);
      await pause(3000);
      const w = JSON.parse(zoopBack('local', 'windows')).windows.find((w) => w.app.includes(app) || w.title.includes(app))?.windowId;
      need(w && /button/.test(zoopBack('local', 'snapshot', w)), 'it is not there');
    });
    console.log(`  something else was in front for ${seen.ms} ms`);
    need(seen.last, 'their window did not come back');
    need(seen.ms < 400, 'the app was in front for too long');
  });
  await job('an agent types and uses shortcuts, and the person goes on in another app', async () => {
    const own = (...args) => zoopBack('local', ...args);
    const script = join(box, 'a.applescript');
    if (!win) {
      writeFileSync(script, '-- one\n');
      show('Script Editor', script);
      await pause(4000);
    }
    const all = JSON.parse(own('windows')).windows;
    const of = (app) => all.find((w) => w.app === app)?.windowId;
    const [text, page] = [of('Script Editor'), of(win ? 'chrome.exe' : chrome)];
    show(notes);
    await pause(2500);
    const cmd = win ? 'ctrl' : 'cmd';
    const seen = await away(async () => {
      if (!win) {
        need(!own('type', text, 'typed behind ').refused, 'cannot type');
        need(/"selected": "typed behind/.test(own('press', text, 'cmd+a')), 'the shortcut did not come');
        own('type', text, 'all new');
        need(/"script source[^\n]*all new/.test(own('snapshot', text)), 'the text is not there');
      }
      need(!own('press', page, `${cmd}+l`).refused, 'cannot go to the address');
      need(!own('type', page, 'example.com/?typed-behind').refused, 'cannot type the address');
      need(!own('press', page, 'return').refused, 'no return');
      await until(() => /typed-behind/.test(own('snapshot', page, '--query', 'Address')) && /Example Domain/.test(own('snapshot', page, '--query', 'Example Domain')), 15, 'the page did not open');
      await pause(2000);
    });
    console.log(`  something else was in front for ${seen.ms} ms`);
    need(seen.last, 'their window did not come back');
    need(win || seen.ms < 50, 'their window went away');
  });
  // What the person has the cursor in must not count, neither for yes nor for no.
  if (!win) await job('typing behind looks at its own window: a list in front, a code in the page', async () => {
    const own = (...args) => zoopBack('local', ...args);
    writeFileSync(join(box, 'code.html'), '<!doctype html><title>Code page</title><input id=c aria-label="Verification code" size=40><script>c.focus()</script>');
    show(browser, join(box, 'code.html'));
    await pause(4000);
    const page = JSON.parse(own('windows', '--app', chrome)).windows.find((w) => /Code page/.test(w.title))?.windowId;
    const text = JSON.parse(own('windows', '--app', 'Script Editor')).windows[0]?.windowId;
    show('Finder', box);
    await pause(2500);
    const seen = await away(async () => {
      need(!own('type', text, ' from behind a list').refused, 'cannot type behind a list');
      need(/behind a list/.test(own('snapshot', text)), 'the text is not there');
      // The cursor is in that field since the page opened. A page with a code is not even read.
      show(notes);
      await pause(1500);
      const no = own('type', page, '123456');
      need(no.refused && /OWNER_INPUT_REQUIRED/.test(no), 'it typed a code');
    });
    console.log(`  away: ${seen.ms} ms`);
  });
  // Then the other windows are on another Space, and bringing one here slides the whole screen away.
  if (!win) await job('an agent types, and the person has an app over the whole screen', async () => {
    const full = (on) => execFileSync('osascript', ['-e', `tell application "System Events" to tell process "TextEdit" to set value of attribute "AXFullScreen" of window 1 to ${on}`], { timeout: 20_000 });
    const text = JSON.parse(zoopBack('local', 'windows', '--app', 'Script Editor')).windows[0]?.windowId;
    show(notes);
    await pause(1500);
    full(true);
    await pause(3000);
    const seen = await away(async () => {
      need(!zoopBack('local', 'type', text, ' and more').refused, 'cannot type');
      need(/and more/.test(zoopBack('local', 'snapshot', text)), 'the text is not there');
    });
    full(false);
    await pause(2000);
    console.log(`  something else was in front for ${seen.ms} ms`);
    need(seen.last && seen.ms < 50, 'their window went away');
  });
  local.end();
}
const bad = results.filter(Boolean).length;
console.log(`\n=== ${process.platform}: ${results.length - bad} of ${results.length} ok`);
process.exit(bad ? 1 : 0);
