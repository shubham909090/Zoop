// Called from an isolated Rust test. No application or native desktop is started.
import { strict as assert } from 'node:assert';
import { execFileSync, spawnSync } from 'node:child_process';
import { writeFileSync, readFileSync, mkdirSync, cpSync, unlinkSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { createRequire } from 'node:module';
import { build } from 'esbuild';
const [home,native]=process.argv.slice(2);
const [,version]=readFileSync(new URL('Cargo.toml',import.meta.url),'utf8').match(/^version="([^"]+)"/m);
const lab=join(home,'Library/Application Support/Zoop Lab');
const legacy=join(home,'Library/Application Support/WindowHarbor');
const mode=m=>writeFileSync(join(home,'mode'),m);
const profile=dir=>({...process.env,PAIRKITE_PROFILE:dir});
const released=join(process.env.ZOOP_BASELINE,'pairkite-cli-0.6.3.tgz');
const clients=[native];
for (const [name,pkg] of [['legacy',released],['current',process.env.ZOOP_CURRENT_CLI||resolve(`../release/zoop-lab/zoophq-cli-${version}.tgz`)]]){
  const dest=join(home,name);
  mkdirSync(dest);
  execFileSync('npm',['install','--offline','--ignore-scripts','--no-fund','--no-audit','--cache',join(home,'cache'),pkg],{cwd:dest});
  for(const alias of name==='legacy'?['pairkite','zoop']:['zoop']){
    clients.push(join(dest,'node_modules/.bin',alias));
  }
}
function run(bin,args,env=profile(lab),ok=true,input){
  const p=spawnSync(bin,args,{env,encoding:'utf8',timeout:15000,input,cwd:home});
  assert.equal(p.status,ok?0:1,bin+' '+args.join(' ')+' '+p.stderr);
  return p.stdout;
}
mode('echo');
const vectors=[
  'session','status','wait','windows --group --app Text','snapshot w-1 w-2','snapshot w-1 --query Name --visual-fallback',
  'click --verify @abc:e1','right-click @abc:e1','scroll @abc:e1 down 2','set-value --verify @abc:e1 --literal',
  'press w-1 ctrl+l','window focus w-1','launch Text Edit','surface notification-center','terminal echo Fixture',
  'batch focus w-1 press w-1 ctrl+l find w-1 Address','batch click @abc:e1 wait-for w-1 Ready',
  'batch [{"op":"windows"}]','local start','local stop','local session','local windows','local snapshot w-1',
  'history 100','shell open','shell line abc echo fixture','shell read abc','shell interrupt abc','shell close abc',
  'record start','record stop','record status','photo','clip 2','point abc 3 4 hi'
];
for(const v of vectors){
 const args=v.split(' ');
 assert.deepEqual(JSON.parse(run(native,args)),JSON.parse(run(clients[1],args)),v);
}
for(const invalid of ['record start junk','history -3','local local windows','snapshot','click','window focus','batch focus w-1 press w-1','clip 16','guide unexpected','scroll @abc:e1 up 31','scroll @abc:e1 bad 1','shell invalid','unknown']){
 run(native,invalid.split(' '),profile(lab),false);
}
const mcp=(bin,messages,env=profile(lab))=>run(bin,['mcp'],env,true,messages.map((m,i)=>JSON.stringify({jsonrpc:'2.0',id:i+1,...m})).join('\n')+'\n').trim().split('\n').map(s=>JSON.parse(s)).sort((a,b)=>a.id-b.id);
const tools=bin=>mcp(bin,[{method:'tools/list'}])[0].result.tools;
const schema=tools(clients[1]);
const current=tools(clients.at(-1));
assert.deepEqual(tools(native),current);
const oldWindow=schema.find(t=>t.name==='remote_window');
const newWindow=current.find(t=>t.name==='remote_window');
assert.deepEqual(newWindow.inputSchema.properties.action.enum,[...oldWindow.inputSchema.properties.action.enum,'quit']);
assert.equal(newWindow.inputSchema.properties.expectedApp.type,'string');
for(const before of schema){
 const next=current.find(t=>t.name===before.name);
 const props=next.inputSchema.properties;
 if(before.name!=='local_history')assert.equal(props.agent.type,'string');
 for(const [key,value] of Object.entries(before.inputSchema.properties)){
   if(before.name==='remote_batch' && key==='steps'){
     const expected=structuredClone(value);
     const p=expected.items.properties;
     p.action.enum.push('check','uncheck','toggle','expand','collapse','select');
     p.op.enum.splice(p.op.enum.indexOf('click')+1,0,'control');
     p.option={type:'string'};
     assert.deepEqual(props[key],expected);
   }else if(before.name==='remote_visual' && key==='action'){
     assert.deepEqual(props[key],{...value,enum:[...value.enum.slice(0,3),'gesture',...value.enum.slice(3)]});
   }else if(before.name==='remote_snapshot' && key==='visualFallback'){
     assert.deepEqual(props[key],{...value,description:value.description+' Disabled for detected private fields and credential searches.'});
   }else if(before.name!=='remote_window'||key!=='action')assert.deepEqual(props[key],value);
 }
 // remote_press also types a line (text), so key became optional; old calls still send it.
 if(before.name==='remote_press')assert.deepEqual(next.inputSchema.required,['windowId']);
 else assert.deepEqual(next.inputSchema.required,before.inputSchema.required);
}
const teamCalls=[
 {name:'remote_session',arguments:{team:'claim',agent:'web',resources:['w-1'],task:'Check',waitMs:100}},
 {name:'remote_snapshot',arguments:{windowId:'w-1',agent:'web'}},
 {name:'remote_session',arguments:{team:'release',agent:'web'}},
];
for(const bin of [native,clients.at(-1)]){
 const replies=mcp(bin,teamCalls.map(params=>({method:'tools/call',params}))).map(m=>JSON.parse(m.result.content[0].text));
 assert.deepEqual(replies[0],JSON.parse(run(bin,['--agent','web','team','claim','w-1','--task','Check','--wait','100'])));
 assert.deepEqual(replies[1],JSON.parse(run(bin,['--agent','web','snapshot','w-1'])));
 assert.deepEqual(replies[2].request,{op:'team',agent:'web',team:'release'});
 assert.deepEqual(JSON.parse(run(bin,['local','--agent','web','photo','w-1'])).command.request,{op:'visual',action:'photo',agent:'web',windowId:'w-1',savePhoto:true});
 mode('parallel');
 const overlapping=mcp(bin,[{name:'remote_session',arguments:{team:'claim',resources:['w-1'],waitMs:1000}},{name:'remote_session',arguments:{team:'release'}}].map(params=>({method:'tools/call',params})));
 assert.ok(overlapping.every(m=>!m.result.isError));
 const ids=overlapping.map(m=>JSON.parse(m.result.content[0].text).request.agent);
 assert.match(ids[0],/^mcp-[0-9a-f]{12}$/);
 assert.equal(ids[0],ids[1]);
 mode('echo');
}
const quit=['window','quit','w-123','Exact App'];
const qr={kind:'engine',request:{op:'window',action:'quit',windowId:'w-123',expectedApp:'Exact App'}};
for(const bin of [native,clients.at(-1)]){
 assert.deepEqual(JSON.parse(run(bin,quit)),qr);
 assert.deepEqual(JSON.parse(mcp(bin,[{method:'tools/call',params:{name:'remote_window',arguments:{action:'quit',windowId:'w-123',expectedApp:'Exact App',agent:'web'}}}])[0].result.content[0].text),{...qr,request:{...qr.request,agent:'web'}});
 run(bin,quit.slice(0,3),profile(lab),false);
 for(const key of ['cmd+q','cmd+cmd+q','option+cmd+q'])run(bin,['press','w-123',key],profile(lab),false);
 run(bin,[...quit,'--force'],profile(lab),false);
}
const calls=schema.map(t=>{
 const args={};
 for(const [key,field] of Object.entries(t.inputSchema.properties))args[key]=({boolean:true,string:'test',array:[],integer:1,number:1})[field.type]??'test';
 return {method:'tools/call',params:{name:t.name,arguments:args}};
});
const wire=bin=>mcp(bin,calls).map(m=>{
 const req=JSON.parse(m.result.content[0].text);
 if(bin===native && req.kind==='engine'){
  assert.match(req.request.agent,/^mcp-[0-9a-f]{12}$/);
  delete req.request.agent;
 }
 return req;
});
assert.deepEqual(wire(native),wire(clients[1]));
console.log(vectors.length,'CLI request pairs and',schema.length,'MCP request pairs matched, current quit extension confirmed');
for (const bin of clients) {
  for (const state of ['deny','allow','hold','offline','allow','deny']){
    mode(state);
    const allow=state==='allow';
    for (const prefix of [[],['local']]){
      const text=run(bin,[...prefix,'windows'],profile(lab),allow);
      if(allow)assert.equal(JSON.parse(text).windows[0].title,'Fixture');
    }
    const result=mcp(bin,[{method:'tools/call',params:{name:'remote_windows',arguments:{}}}])[0].result;
    assert.equal(!!result.isError,!allow);
  }
}
mode('allow');
for(const name of ['legacy','current']){
 process.env.PAIRKITE_PROFILE=lab;
 const sdk=createRequire(join(home,name,'index.cjs'))(name==='legacy'?'@pairkite/cli':'@zoophq/cli');
 assert.equal((await sdk.run('windows')).windows.length,1);
 mode('hold');
 await assert.rejects(sdk.run('windows'));
 mode('allow');
 delete process.env.PAIRKITE_PROFILE;
}
for (const bin of [native,clients.at(-1)])assert.ok(JSON.parse(run(bin,['session'],process.env)).connected);
mkdirSync(legacy);
cpSync(join(lab,'agent-endpoint.json'),join(legacy,'agent-endpoint.json'));
run(native,['session'],process.env,false);
unlinkSync(join(legacy,'agent-endpoint.json'));
run(native,['session'],profile(legacy),false);
assert.equal(JSON.parse(run(native,['doctor'],profile(legacy),false)).running,false);
console.log('Native aliases, npm aliases, SDK, MCP, default and explicit profiles, denial, hold, reconnect and revocation passed');
