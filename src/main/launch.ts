import {guestSlot,openGuest} from './guest';
import { readdirSync, realpathSync, existsSync, statSync } from 'node:fs';
import { join, sep, basename, extname } from 'node:path';
import { homedir } from 'node:os';
import { shell } from 'electron';

// Resolve locally on demand. Never accept a path, shortcut arguments or a protocol from the peer.
export function launchInstalled(name: string): Promise<string> {
  if(guestSlot(name))return openGuest(name);
  const win = process.platform === 'win32';
  const env = process.env;
  const aliases: Record<string,string> = win
    ? { chrome: 'Google Chrome', edge: 'Microsoft Edge' }
    : { chrome: 'Google Chrome', safari: 'Safari' };
  const target = Object.hasOwn(aliases, name.toLowerCase()) ? aliases[name.toLowerCase()] : name;
  const candidates = new Set<string>();
  const suffix = win ? '.lnk' : '.app';
  const roots = win ? [env.APPDATA, env.ProgramData].filter(Boolean).map(base => join(base!, 'Microsoft','Windows','Start Menu','Programs'))
    : ['/Applications','/System/Applications',join(homedir(),'Applications')];
  const programs = [env.ProgramFiles, env['ProgramFiles(x86)'], env.LOCALAPPDATA && join(env.LOCALAPPDATA,'Programs')]
    .filter(Boolean).map(p => p!.toLowerCase() + sep);
  let budget = 4000;
  function scan(dir: string, depth: number) {
    let entries;
    try { entries = readdirSync(dir, {withFileTypes:true}); } catch { return; }
    for (const entry of entries) {
      if (--budget < 0) return;
      const file = join(dir, entry.name);
      if (entry.isSymbolicLink()) {
        // Safari is a link into the sealed system volume (/System/Cryptexes) since macOS 13.
        try {
          const real = realpathSync(file);
          if (!win && entry.name.toLowerCase() === target.toLowerCase() + suffix && real.startsWith('/System/') && statSync(real).isDirectory()) candidates.add(real);
        } catch { /* skip a broken link */ }
        continue;
      }
      if (entry.name.toLowerCase() === target.toLowerCase() + suffix) {
        try {
          if (win) {
            const details = shell.readShortcutLink(file);
            const exe = realpathSync(details.target);
            if (extname(exe).toLowerCase() === '.exe' && programs.some(root => exe.toLowerCase().startsWith(root))) candidates.add(exe);
          } else if (entry.isDirectory()) candidates.add(realpathSync(file));
        } catch { /* skip a broken link */ }
      } else if (depth && entry.isDirectory() && !entry.name.endsWith('.app')) scan(file, depth - 1);
    }
  }
  for (const root of roots) scan(root, 3);
  if (win && /^(notepad|calculator|paint)$/i.test(name)) {
    const apps: Record<string,string> = {notepad:'notepad', calculator:'calc', paint:'mspaint'};
    const file = join(env.SystemRoot ?? 'C:\\Windows','System32',apps[name.toLowerCase()]+'.exe');
    if (existsSync(file)) candidates.add(file);
  }
  if (candidates.size !== 1) return Promise.resolve(candidates.size ? 'Several installations match. Ask the owner to open the intended copy.' : 'No installed app matched. Use its full application name.');
  const [file] = candidates;
  if (/^(zoop|zoop lab|pairkite|windowharbor)(\.app|\.exe)$/i.test(basename(file))) return Promise.resolve('Pairkite cannot open itself.');
  return shell.openPath(file);
}
