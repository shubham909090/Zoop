import {execFileSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {join} from 'node:path';
import {writeFileSync} from 'node:fs';
// Bundles main, preload and renderer with esbuild and copies static files into dist/.
import { build } from 'esbuild';
import { chmodSync, cpSync, mkdirSync, readFileSync, rmSync } from 'node:fs';
import { isBuiltin } from 'node:module';

const production = process.env.NODE_ENV === 'production' || process.argv.includes('--production');
rmSync('dist', { recursive: true, force: true });
mkdirSync('dist/renderer', { recursive: true });
mkdirSync('dist/command', { recursive: true });

// The agent guide has one source, skills/pairkite/SKILL.md. It is inlined into the main
// bundle (served by `--cli guide` and MCP pairkite://guide without any file lookup) and
// shipped beside app.asar by electron-builder.yml for direct reading.
const guide = readFileSync('skills/pairkite/SKILL.md', 'utf8');
if (!/^---\r?\nname: pairkite\r?\n/.test(guide)) throw new Error('skills/pairkite/SKILL.md must start with its frontmatter');

let jobHash = '';
if (process.platform === 'win32' && production) {
  const cs = readFileSync('src/engine.ts','utf8').split("Add-Type -ErrorAction Stop -TypeDefinition @'")[1].split("'@")[0];
  writeFileSync('dist/Pairkite.Job.cs',cs);
  execFileSync(join(process.env.SystemRoot, 'Microsoft.NET','Framework64','v4.0.30319','csc.exe'),
    ['/nologo','/target:library','/optimize+','/out:'+join('dist','Pairkite.Job.dll'),join('dist','Pairkite.Job.cs')], {stdio:'inherit'});
  rmSync('dist/Pairkite.Job.cs');
  jobHash = createHash('sha256').update(readFileSync('dist/Pairkite.Job.dll')).digest('hex');
}

// Only the current target's N-API modules and worker code. No npm install on end user devices.
const nativeTarget=process.platform+'-'+process.arch;
const irohTarget=process.platform==='win32'?nativeTarget+'-msvc':nativeTarget;
if(['win32-x64-msvc','darwin-arm64'].includes(irohTarget)){
  cpSync('node_modules/@number0/iroh-'+irohTarget+'/iroh.'+irohTarget+'.node','dist/iroh.node');
}
const ptyDir='dist/pty/prebuilds/'+nativeTarget;
if (['win32','darwin'].includes(process.platform)) {
  mkdirSync(ptyDir,{recursive:true});
  cpSync('node_modules/node-pty/lib','dist/pty/lib',{recursive:true,filter:file=>!file.endsWith('.map')&&!file.includes('.test.')});
  cpSync('node_modules/node-pty/LICENSE','dist/pty/LICENSE');
  for(const name of process.platform==='darwin'?['pty.node','spawn-helper']:['conpty.node','conpty/conpty.dll','conpty/OpenConsole.exe']){
    cpSync('node_modules/node-pty/prebuilds/'+nativeTarget+'/'+name,ptyDir+'/'+name);
  }
  if(process.platform==='darwin') chmodSync(ptyDir+'/spawn-helper',0o755);
  if(process.platform==='win32'){
    // node-pty 1.1.0 only disposes this worker on explicit kill. Closing
    // its one-shot listener after the bridge connects leaves the existing
    // pipe intact and lets the worker exit when PowerShell exits normally.
    const worker='dist/pty/lib/worker/conoutSocketWorker.js';
    const source=readFileSync(worker,'utf8');
    const marker='conoutSocket.pipe(workerSocket);';
    if(source.split(marker).length!==2)throw Error('Recheck node-pty worker lifecycle before upgrading.');
    writeFileSync(worker,source.replace(marker,'server.close(); '+marker));
  }
}

if (process.platform==='darwin') {
  execFileSync('xcrun',['swiftc','-O','-target','arm64-apple-macos13','native/Point.swift','-o','dist/PairkitePoint'],{stdio:'inherit'});
} else if(process.platform==='win32') {
  execFileSync(join(process.env.SystemRoot,'Microsoft.NET','Framework64','v4.0.30319','csc.exe'),
    ['/nologo','/target:winexe','/platform:x64','/reference:System.Windows.Forms.dll',
     ...['UIAutomationClient','UIAutomationTypes','WindowsBase'].map(name=>'/reference:'+join(process.env.SystemRoot,'Microsoft.NET','Framework64','v4.0.30319','WPF',name+'.dll')),
     '/out:'+join('dist','PairkitePoint.exe'),join('native','Point.cs')],{stdio:'inherit'});
}

const common = { metafile:true, bundle: true, sourcemap: !production, minify: production, logLevel: 'info', target: 'es2023' };

const bundles=await Promise.all([
  build({
    ...common,
    entryPoints: ['src/main/main.ts'],
    outfile: 'dist/main.js',
    platform: 'node',
    format: 'cjs',
    external: ['electron'],
    define: {'process.env.WS_NO_BUFFER_UTIL':'true','process.env.WS_NO_UTF_8_VALIDATE':'true', WINDOWS_JOB_HASH: JSON.stringify(jobHash), PAIRKITE_GUIDE: JSON.stringify(guide), ZOOP_GUIDE_MORE: JSON.stringify(readFileSync('skills/pairkite/more.md', 'utf8')) },
  }),
  build({ ...common, entryPoints: ['src/preload/preload.ts'], outfile: 'dist/preload.js', platform: 'node', format: 'cjs', external: ['electron'] }),
  build({ ...common, entryPoints: ['src/command/preload.ts'], outfile: 'dist/commandPreload.js', platform: 'node', format: 'cjs', external: ['electron'] }),
  build({ ...common, entryPoints: ['src/command/command.ts'], outfile: 'dist/command/command.js', platform: 'browser', format: 'iife' }),
  build({
    ...common,
    entryPoints: { renderer: 'src/renderer/renderer.ts', banner: 'src/renderer/banner.ts' },
    outdir: 'dist/renderer',
    platform: 'browser',
    format: 'iife',
  }),
]);

// No node_modules ship in app.asar, so the Node-side bundles may load only Electron and Node
// built-ins at run time. Fails the build if, say, electron-updater was left unbundled.
// Use the bundler's parsed dependency graph. Generated JS strings can
// themselves contain text resembling a dynamic import.
for(const {metafile} of bundles)for(const [file,output] of Object.entries(metafile.outputs)){
  const loose=output.imports.filter(i=>i.external).map(i=>i.path)
    .filter(name=>name!=='electron'&&!isBuiltin(name));
  if(loose.length)throw Error(file+' loads modules that are not bundled: '+loose.join(', '));
}

for (const file of ['index.html', 'styles.css', 'banner.html', 'banner.css']) {
  cpSync(`src/renderer/${file}`, `dist/renderer/${file}`);
}
// The app icon doubles as the home screen's centerpiece.
cpSync('build/icon.png', 'dist/renderer/icon.png');
for (const file of ['command.html', 'command.css']) {
  cpSync(`src/command/${file}`, `dist/command/${file}`);
}
