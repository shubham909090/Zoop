import {test} from 'node:test';
import assert from 'node:assert/strict';
import {errorJson,forTheApp} from './nodeClient';
test('CLI errors are one JSON document with a code agents can branch on',()=>{
  assert.equal(errorJson('Needs Accessibility. (PERMISSION_NEEDED)\n\nusage').error?.code,'PERMISSION_NEEDED');
  const verify=errorJson(JSON.stringify({ok:false,delivered:true,verified:null,error:{message:'Step 2 failed (TREE_TOO_LARGE)'}},null,2)) as Record<string,unknown>&{error:{code:string}};
  assert.deepEqual([verify.error.code,verify.delivered],['TREE_TOO_LARGE',true]);
  const flow=errorJson(JSON.stringify({ok:false,step:2,completed:1,observed:'No match'})) as Record<string,unknown>&{error:{code:string}};
  assert.deepEqual([flow.error.code,flow.completed],['STOPPED',1]);
  assert.equal(errorJson(JSON.stringify({ok:false,error:{code:'STALE_REF'},candidates:{}})).error?.code,'STALE_REF');
  assert.equal(errorJson('plain').error?.code,'FAILED');
});
test('what is about the app goes to its own client, also commands this one never heard of',()=>{
  for(const c of ['local','on','computers','mcp','guide','windows','--agent','something-new'])assert.ok(forTheApp(c),c);
  for(const c of ['here','peer','join','skill','doctor','open','--version','help',undefined])assert.ok(!forTheApp(c),String(c));
});
