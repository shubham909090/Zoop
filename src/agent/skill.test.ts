import {createHash} from 'node:crypto';
import {test} from 'node:test';
import assert from 'node:assert/strict';
import {mkdtempSync,rmSync,writeFileSync,readFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {installSkill} from './skill';
test('skill installation is opt in, offline, scoped and never overwrites user changes',()=>{
  const home=mkdtempSync(join(tmpdir(),'zoop-skill-'));
  try{
    for(const target of ['agents','codex','claude']){
      const file=join(home,'.'+target,'skills','zoop','SKILL.md');
      assert.match(installSkill(target,home,{}),/Installed/);
      assert.match(readFileSync(file,'utf8'),/zoop local start/);
      assert.match(installSkill(target,home,{}),/Already/);
      // One of another version, that nobody changed, makes place for this one.
      const now=readFileSync(file,'utf8');
      writeFileSync(file,'old\n<!-- zoop '+createHash('sha256').update('old\n').digest('hex').slice(0,16)+' -->\n');
      assert.match(installSkill(target,home,{}),/Installed/);
      assert.equal(readFileSync(file,'utf8'),now);
      writeFileSync(file,'mine');
      assert.throws(()=>installSkill(target,home,{}),/Kept/);
      assert.equal(readFileSync(file,'utf8'),'mine');
    }
    assert.throws(()=>installSkill('../bad',home,{}));
  }finally{rmSync(home,{recursive:true,force:true})}
});
