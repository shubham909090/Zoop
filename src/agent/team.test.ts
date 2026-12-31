import assert from 'node:assert/strict';
import {test} from 'node:test';
import {AgentWorkspace} from './workspace';
import {Team} from './team';
import {parseCliArgs} from './cli';
import {TOOLS} from './tools';
import {createMcpHandler} from './mcpServer';
import type {EngineRequest} from '../shared/protocol';

function setup(){
  const ws=new AgentWorkspace();
  const sent:EngineRequest[]=[];
  const send=async(r:EngineRequest)=>{
    sent.push(r);
    if(r.op==='windows')return {ok:true,windows:[{windowId:'w-1',app:'Browser',title:'Help'},{windowId:'w-2',app:'Mail',title:'Inbox'}]};
    if(r.op==='snapshot')return {ok:true,snapshotId:'sid'+sent.length,windowId:r.windowId,controls:[]};
    return {ok:true};
  };
  const run=(agent:string|undefined,op:string,fields:Record<string,unknown>={})=>ws.run({kind:'engine',request:{agent,op,...fields}},send);
  return {ws,sent,send,run};
}
test('parent assigns work over MCP, CLI sees ownership and waits without a network call',async()=>{
  const {ws,send,sent,run}=setup();
  const mcp=createMcpHandler(req=>ws.run(req,send),'test');
  const claim={agent:'web',team:'claim',resources:['w-1'],task:'Inspect layout'};
  const req=TOOLS.find(t=>t.name==='remote_session')!.toRequest(claim);
  assert.deepEqual(parseCliArgs(['--agent','web','team','claim','w-1','--task','Inspect layout']),req);
  await mcp({id:1,method:'tools/call',params:{name:'remote_session',arguments:claim}});
  for(const agent of ['mail',undefined]){
    await assert.rejects(run(agent,'snapshot',{windowId:'w-1'}),/RESOURCE_BUSY.*web.*Inspect layout/);
    await assert.rejects(run(agent,'batch',{steps:[{op:'window',action:'focus',windowId:'w-2'},{op:'press',windowId:'w-1',key:'return'}]}),/RESOURCE_BUSY/);
  }
  assert.equal(sent.length,0);
  const waiting=run('mail','team',{team:'claim',resources:['w-1'],waitMs:1000});
  await run('web','team',{team:'release'});
  await waiting;
  const inventory=await run('web','windows') as any;
  assert.equal(inventory.windows[0].claim.agent,'mail');
  assert.equal(inventory.windows[1].claim,undefined);
  assert.deepEqual(sent,[{op:'windows',for:'web'}]);
});
test('target resolution, automatic ownership, old refs and pointer handoff',async()=>{
  const {ws,run,sent}=setup();
  await run('web','snapshot',{app:'Browser'});
  await assert.rejects(run('qa','snapshot',{title:'Help'}),/RESOURCE_BUSY/);
  await assert.rejects(run('qa','click',{ref:'@sid2:e1',verify:true}),/FOREIGN_REF/);
  await run('web','team',{team:'release'});
  await assert.rejects(run('qa','click',{ref:'@sid2:e1'}),/FOREIGN_REF/);
  await ws.visual({agent:'qa',action:'photo'},async()=>({frame:'pic',windowId:'w-1'}));
  await assert.rejects(ws.visual({agent:'web',action:'point',frame:'pic'},async()=>assert.fail()),/fresh photo/);
  await assert.rejects(run('web','launch',{app:'Mail'}),/RESOURCE_BUSY/);
  await ws.visual({agent:'qa',action:'point',frame:'pic'},async()=>({ok:true}));
  assert.equal(sent.length,3);
});
test('claims expire together, pin while busy, refuse partial claims, reset cancels waiting agents',async()=>{
  let now=0;
  const team=new Team(()=>now);
  const claim={team:'claim',resources:['w-1','job:checkout']};
  await team.command('a',claim);
  await assert.rejects(team.command('b',{...claim,resources:['w-2','job:checkout']}),/RESOURCE_BUSY/);
  const s=team.scope('a');s.use(['w-1']);
  now=100000;
  assert.equal(team.owner('w-2'),undefined);
  assert.equal(team.owner('w-1')?.busy,true);
  assert.equal(team.owner('job:checkout'),undefined);
  await assert.rejects(team.command('a',{team:'release'}),/outstanding/);
  s.done();
  const pending=team.command('b',{...claim,waitMs:1000});
  team.reset();
  await assert.rejects(pending,/cancelled/);
  assert.equal(team.owner('w-1'),undefined);
  const next=team.scope('b'); next.use(['w-1']);next.done();
  now+=20001;
  assert.equal(team.owner('w-1'),undefined);
});
test('different filters share one in-flight inventory, never one after a mutation',async()=>{
  const {run,sent}=setup();
  const [a,b]=await Promise.all([run('a','windows',{app:'Mail'}),run('a','windows',{app:'Browser'})]) as any[];
  assert.equal(a.windows[0].windowId,'w-2');assert.equal(b.windows[0].windowId,'w-1');
  assert.equal(sent.length,1);
  await Promise.all([run('a','windows'),run('b','press',{windowId:'w-1',key:'return'}),run('b','windows')]);
  assert.equal(sent.length,4);
  // Each agent is told which windows are its own, so another one's answer is no answer.
  await Promise.all([run('a','windows'),run('b','windows')]);
  assert.deepEqual(sent.slice(4).map((r:any)=>r.for),['a','b']);
});
test('shell lane only comes from the worker name, never a caller supplied lane',async()=>{
  const {run,sent}=setup();
  await run('web','shell',{action:'open',lane:'db'});
  assert.deepEqual(sent,[{op:'shell',action:'open',lane:'web',waitMs:400}]);
  await assert.rejects(run('bad\nlabel','shell',{action:'open'}),/agent name/);
});

test('an older peer cannot mix up shell handles, and status exposes labels only',async()=>{
  const ws=new AgentWorkspace();
  const id='d'.repeat(32);
  let calls=0;
  const run=(agent:string,action:string)=>ws.run({kind:'engine',request:{agent,op:'shell',action,id}},async()=>{
    calls++;return {ok:true,id};
  });
  await run('build','open');
  await assert.rejects(run('test','read'),/FOREIGN_SHELL/);
  const state=await ws.run({kind:'engine',request:{op:'team',team:'status'}},async()=>assert.fail()) as any;
  assert.deepEqual(state.terminals,['build']);
  assert.ok(!JSON.stringify(state).includes(id));
  await run('build','close');
  await assert.rejects(run('build','read'),/FOREIGN_SHELL/);
  assert.equal(calls,2);
});

test('a busy teammate only blocks its own read and a timeout never takes ownership',async()=>{
  const {run}=setup();
  await run('a','team',{team:'claim',resources:['w-1']});
  const result=await run('b','snapshot',{windowIds:['w-1','w-2','w-3','w-4']}) as any;
  assert.equal(result.snapshots[0].error.code,'RESOURCE_BUSY');
  assert.ok(result.snapshots.slice(1).every((s:any)=>s.ok));
  await assert.rejects(run('b','team',{team:'claim',resources:['w-1'],waitMs:5}),/RESOURCE_BUSY/);
  await run('a','team',{team:'release'});
  const state=await run('a','team',{team:'status'}) as any;
  assert.ok(!state.claims.some((c:any)=>c.resource==='w-1'));
});
test('a rule of the user does not wait for an agent that rests in the window',async()=>{
  const {run}=setup();
  await run('web','snapshot',{windowId:'w-1'});
  await assert.rejects(run('mail','snapshot',{windowId:'w-1'}),/RESOURCE_BUSY/);
  await run('routine','snapshot',{windowId:'w-1'});
  // And now the window is with the rule.
  await assert.rejects(run('web','snapshot',{windowId:'w-1'}),/RESOURCE_BUSY.*routine/);
  await run('web','team',{team:'claim',resources:['w-2']});
  await assert.rejects(run('Office-PC.a1b.routine','snapshot',{windowId:'w-2'}),/RESOURCE_BUSY/);
  await run('web','snapshot',{windowId:'w-4'});
  await assert.rejects(run('my-routine','snapshot',{windowId:'w-4'}),/RESOURCE_BUSY/);
  await run('Office-PC.a1b.routine','snapshot',{windowId:'w-4'});
  const team=new Team(), busy=team.scope('web'), rule=team.scope('routine');
  busy.use(['w-3']);
  assert.throws(()=>rule.use(['w-3']),/RESOURCE_BUSY/);
  busy.done();
  rule.use(['w-3']);
  assert.equal(team.owner('w-3')?.agent,'routine');
});
