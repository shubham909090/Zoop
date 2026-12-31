// Exercise real clients against an echo endpoint. No windows, screen or shell
// operations are performed. Keep every client on the same disposable profile.
import assert from 'node:assert/strict';
import { execFile } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { AgentIpcServer } from '../../src/main/agentIpc.ts';

const paths = process.argv.slice(2).map(file => resolve(file));
if (paths.length < 3) {
  throw Error('Pass the Electron executable, native console client and one or more Node zoop.cjs files.');
}
const [electron, native, ...packages] = paths;
const home = mkdtempSync(join(tmpdir(), 'zoop-check-'));
const env = { ...process.env, HOME: home, CFFIXED_USER_HOME: home, PAIRKITE_PROFILE: home };
delete env.ELECTRON_RUN_AS_NODE;
const server = new AgentIpcServer(home, async request => request);
const clients = [
  { file: electron, args: ['--user-data-dir=' + home], embedded: true },
  { file: native, args: [] },
  ...packages.map(file => ({ file: process.execPath, args: [file] })),
];

async function invoke(client, command, params) {
  const args = [...client.args];
  if (command) {
    if (client.embedded) args.push('--cli');
    args.push(...command.split(' '));
  } else {
    args.push(client.embedded ? '--mcp' : 'mcp');
  }
  const output = await new Promise((done, fail) => {
    const child = execFile(client.file, args, { env, timeout: 15000, cwd: home }, (err, stdout) => {
      if (err) fail(err);
      else done(stdout);
    });
    child.stdin.on('error', fail);
    const method = params ? 'tools/call' : 'tools/list';
    child.stdin.end(command ? '' : JSON.stringify({jsonrpc:'2.0',id:1,method,params})+'\n');
  });
  const reply = JSON.parse(output);
  if (params) {
    assert(!reply.error && !reply.result.isError, JSON.stringify(reply));
    return JSON.parse(reply.result.content[0].text);
  }
  return command ? reply : reply.result.tools;
}

const commands = [
  'session',
  'status',
  'wait',
  'handoff',
  'windows --group --app Text',
  'snapshot w-1 w-2',
  'snapshot w-1 --query Name --visual-fallback',
  'click --verify @abc:e1',
  'control check @abc:e1',
  'control select @abc:e1 Paris',
  'flow [{"op":"click","windowId":"w-1","name":"File"}]',
  'batch control expand @abc:e1 snapshot w-1',
  'right-click @abc:e1',
  'scroll @abc:e1 down 2',
  'set-value --verify @abc:e1 --literal',
  'press w-1 ctrl+l',
  'window focus w-1',
  'window quit w-1 Test',
  'launch Text Edit',
  'surface notification-center',
  'terminal echo Fixture',
  'batch focus w-1 press w-1 ctrl+l find w-1 Address',
  'batch click @abc:e1 wait-for w-1 Ready',
  'batch [{"op":"windows"}]',
  'local start',
  'local stop',
  'local session',
  'local windows',
  'local snapshot w-1',
  'history 100',
  'admin start-printing Start printing',
  'admin stop-printing Pause printing',
  'admin flush-dns Check stale addresses',
  'web 2 open',
  'web 2 fill b1234567890abcdef12345678 draft',
  'gesture drop 44444444444444444444444444444444 1 2 20 30 w-4',
  'shell open',
  'shell line abc echo fixture',
  'shell read abc',
  'shell interrupt abc',
  'shell close abc',
  'record start',
  'record stop',
  'record status',
  'photo',
  'clip 2',
  'point abc 3 4 hi',
  'tab w-1 cmd 2 Report',
  'desk w-1 w-2 w-3',
  '--agent layout gesture drag aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 12 5 76 60',
  'local gesture hover aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 12 5',
  'gesture right aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 50 50',
  'gesture double aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa 50 50',
  'launch Chrome guest 2',
  '--agent web team claim w-1 --task Check --wait 100',
  '--agent web team release',
  '--agent web snapshot w-1',
  'local --agent web photo w-1',
];

try {
  await server.start();
  const schemas = await invoke(clients[0]);
  assert(schemas.length > 0);
  for (const client of clients.slice(1)) assert.deepEqual(await invoke(client), schemas);
  // Exercise actual MCP dispatch too. Matching schemas alone miss template bugs.
  for (const client of clients) {
    const select={action:'select',ref:'@abc:e1',option:'Two words',agent:'qa'};
    assert.deepEqual(await invoke(client,undefined,{name:'remote_control',arguments:select}),
      {kind:'engine',request:{op:'control',...select}});
    const plan={steps:[{op:'waitFor',windowId:'w-1',name:'File'}],agent:'qa'};
    assert.deepEqual(await invoke(client,undefined,{name:'remote_flow',arguments:plan}),
      {kind:'engine',request:{op:'flow',...plan}});
    const maintenance={repair:'start-printing',reason:'Fixture only'};
    assert.deepEqual(await invoke(client,undefined,{name:'remote_admin',arguments:maintenance}),
      {kind:'session',handoff:true,...maintenance});
  }
  for (const command of commands) {
    const request = await invoke(clients[0], command);
    assert.ok(request.kind, command);
    for (const client of clients.slice(1)) {
      assert.deepEqual(await invoke(client, command), request, command);
    }
  }
  console.log(`PASS · ${clients.length} clients, ${schemas.length} MCP schemas and ${commands.length} CLI requests matched`);
} finally {
  server.stop();
  rmSync(home, { recursive: true, force: true });
}
