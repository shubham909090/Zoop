import {createHash} from 'node:crypto';
import {homedir} from 'node:os';
import {join,isAbsolute} from 'node:path';
import {mkdirSync,readFileSync,writeFileSync} from 'node:fs';
import {guideMarkdown} from './guide';

/** The page, and a line that tells later whether somebody changed it. The app reads it too (rust/src/skill.rs),
 *  and brings its own page after an update. */
const page=(text:string)=>`${text}<!-- zoop ${createHash('sha256').update(text).digest('hex').slice(0,16)} -->\n`;
const ours=(text:string)=>{const at=text.lastIndexOf('<!-- zoop ');return at>=0&&text===page(text.slice(0,at))};

export function installSkill(target='agents',home=homedir(),env=process.env){
  const root=target==='codex'?env.CODEX_HOME||join(home,'.codex'):
    target==='claude'?env.CLAUDE_CONFIG_DIR||join(home,'.claude'):
    target==='agents'?join(home,'.agents'):undefined;
  if(!root||!isAbsolute(root))throw Error('Use codex, claude or agents and an absolute config directory.');
  const dir=join(root,'skills','zoop');
  const file=join(dir,'SKILL.md');
  const text=page(guideMarkdown());
  mkdirSync(dir,{recursive:true,mode:0o700});
  try{writeFileSync(file,text,{flag:'wx',mode:0o600})}
  catch(e){
    if((e as NodeJS.ErrnoException).code!=='EEXIST')throw e;
    const is=readFileSync(file,'utf8');
    if(is===text)return 'Already installed at '+file;
    if(!ours(is))throw Error('Kept existing skill at '+file+'. Review it before replacing it.');
    writeFileSync(file,text);
  }
  return 'Installed '+file+'. Start a new agent session.';
}
