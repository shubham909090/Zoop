import {test} from 'node:test';
import assert from 'node:assert/strict';
import {errorJson} from './nodeClient';
test('CLI errors are one JSON document with a code agents can branch on',()=>{
  assert.equal(errorJson('Needs Accessibility. (PERMISSION_NEEDED)\n\nusage').error?.code,'PERMISSION_NEEDED');
  const verify=errorJson(JSON.stringify({ok:false,delivered:true,verified:null,error:{message:'Step 2 failed (TREE_TOO_LARGE)'}},null,2)) as Record<string,unknown>&{error:{code:string}};
  assert.deepEqual([verify.error.code,verify.delivered],['TREE_TOO_LARGE',true]);
  const flow=errorJson(JSON.stringify({ok:false,step:2,completed:1,observed:'No match'})) as Record<string,unknown>&{error:{code:string}};
  assert.deepEqual([flow.error.code,flow.completed],['STOPPED',1]);
  assert.equal(errorJson(JSON.stringify({ok:false,error:{code:'STALE_REF'},candidates:{}})).error?.code,'STALE_REF');
  assert.equal(errorJson('plain').error?.code,'FAILED');
});
