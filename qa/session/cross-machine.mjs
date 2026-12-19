// Manual integration test. Only a disposable GitHub Windows runner can be the host.
// Never put an invite, comparison code, or private key in logs or workflow inputs.
import { observeRoute, verifyRoute } from './route.mjs';
import { _electron } from 'playwright-core';
import { createRequire } from 'node:module';
import { createHmac, createPublicKey, privateDecrypt, publicEncrypt } from 'node:crypto';
import { execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { tmpdir } from 'node:os';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, renameSync } from 'node:fs';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import assert from 'node:assert/strict';

const host = process.argv[2] === 'host';
const dir = process.argv[3];
const exe = createRequire(import.meta.url)('electron');
const profile = mkdtempSync(join(tmpdir(), 'wh-test-'));
const env = { ...process.env, HOME: profile, USERPROFILE: profile, CODEX_HOME: profile, CLAUDE_CONFIG_DIR: profile };
for (const k of ['NODE_OPTIONS','ELECTRON_RUN_AS_NODE','DEBUG','WH_PUBLIC_KEY','GITHUB_TOKEN','GH_TOKEN']) delete env[k];
const args = ['.', '--user-data-dir=' + profile, '--use-mock-keychain', '--disable-background-networking'];
const digest = (invite, value) => createHmac('sha256', invite).update(value).digest('hex');
let stage = 'initialization', app;
function mark(name) {
  stage = name;
  if (host) writeFileSync(join(dir, 'stage'), name);
  console.log(name);
}
function save(file, data) {
  writeFileSync(join(dir, file + '.tmp'), data, {mode: 0o600});
  renameSync(join(dir, file + '.tmp'), join(dir, file));
}
async function cli(command) {
  const result = await promisify(execFile)(exe, [...args, '--cli', command], {env, timeout: 16000});
  return JSON.parse(result.stdout);
}
async function run() {
  if (host) {
    assert.equal(process.platform,'win32');
    assert.equal(process.env.RUNNER_ENVIRONMENT,'github-hosted');
    assert.equal(process.env.GITHUB_EVENT_NAME,'workflow_dispatch');
  } else {
    assert.equal(process.platform,'darwin');
    assert.equal(process.argv[2], 'helper');
  }
  if (!host && process.env.WH_QA_ICE_FILE) {
    // A relay may be supplied on the Mac only. Never send its credentials to the workflow.
    const { iceServers } = JSON.parse(readFileSync(process.env.WH_QA_ICE_FILE, 'utf8'));
    assert.ok(Array.isArray(iceServers) && iceServers.length);
    writeFileSync(join(profile, 'network.json'), JSON.stringify({iceServers}), {mode:0o600});
    delete env.WH_QA_ICE_FILE;
  }
  app = await _electron.launch({ executablePath:exe, args, env, timeout:25000 });
  const page = await app.firstWindow();
  page.setDefaultTimeout(25000);
  await page.locator('#host-start').waitFor();
  if (host) {
    const key = createPublicKey({key:Buffer.from(process.env.WH_PUBLIC_KEY,'base64'),format:'der',type:'spki'});
    assert.equal(key.asymmetricKeyType,'rsa');
    assert.ok(key.asymmetricKeyDetails.modulusLength >= 3072);
    mark('waiting for public signaling');
    page.on('websocket', socket => {
      socket.on('close', () => { if (stage === 'waiting for Mac helper') mark('signal socket closed before pairing'); });
      socket.on('framereceived', event => {
        try {
          if (JSON.parse(event.payload).type === 'OFFER') mark('offer arrived, waiting for secure WebRTC');
        } catch { /* Do not log frames. */ }
      });
    });
    await page.click('#host-start');
    await page.locator('#host-wait-text').filter({hasText:/waiting/i}).waitFor();
    const invite = (await page.textContent('#invite-code')).trim();
    assert.ok(/^WH2-[A-Za-z0-9_-]{22}$/.test(invite));
    save('invitation.bin', publicEncrypt({key,oaepHash:'sha256'},Buffer.from(invite)));
    mark('waiting for Mac helper');
    await Promise.race([
      page.locator('#approve-allow').waitFor({timeout:180000}),
      page.locator('#notice-home').waitFor({timeout:185000}).then(() => {throw Error('Host stopped')}),
    ]);
    mark('verifying Mac identity');
    assert.ok(await page.textContent('#approve-name') === digest(invite, 'Mac QA').slice(0,32));
    const code = (await page.textContent('#approve-code')).trim();
    assert.ok(/^\d{3}\s?\d{3}$/.test(code));
    save('comparison.txt', digest(invite,code));
    // Only the holder of the per-run private key can produce the expected name and invite proof.
    for (const id of ['terminal','interact']) assert.equal(await page.isChecked('#g-'+id),false);
    assert.equal(await page.isChecked('#g-view'),true);
    mark('allowing read-only status on the disposable Windows account');
    await page.click('#approve-allow');
    await page.locator('#host-activity').filter({hasText:/Checked desktop status/}).waitFor({timeout:90000});
    mark('revoking view');
    await page.uncheck('#a-view');
    await page.locator('#notice-home').waitFor({timeout:50000});
    mark('PASS Windows received status, revoked view and observed disconnect');
    // Set up once: the next visit starts from the saved Mac, with no invite and no code to compare.
    await page.click('#notice-home');
    const saved = page.locator('.saved-go').first();
    await saved.waitFor();
    await saved.click();
    await page.locator('#host-wait-text').filter({hasText:/waiting/i}).waitFor();
    mark('waiting for the saved Mac');
    await page.locator('#approve-allow').waitFor({timeout:180000});
    assert.ok(await page.textContent('#approve-name') === digest(invite, 'Mac QA').slice(0,32));
    assert.equal(await page.isVisible('#approve-code'), false);
    if (!await page.isChecked('#g-view')) await page.check('#g-view');
    for (const id of ['terminal','interact']) if (await page.isChecked('#g-'+id)) await page.uncheck('#g-'+id);
    mark('allowing the saved Mac');
    await page.click('#approve-allow');
    await page.locator('#notice-home').waitFor({timeout:120000});
    mark('PASS saved Mac reconnected without an invite');
    return;
  }
  const forced = process.env.WH_QA_FORCE_RELAY === '1';
  if (forced) assert.ok(process.env.WH_QA_ICE_FILE, 'Provide a relay config to force TURN');
  await observeRoute(page, forced);
  const key = readFileSync(join(dir,'private.pem'));
  const invite = privateDecrypt({key,oaepHash:'sha256'},readFileSync(join(dir,'invitation.bin'))).toString();
  assert.ok(/^WH2-[A-Za-z0-9_-]{22}$/.test(invite));
  assert.equal((await cli('session')).connected,false);
  mark('joining from macOS over public signaling');
  await page.click('#edit-names');
  await page.fill('#helper-name',digest(invite,'Mac QA').slice(0,32));
  await page.click('#edit-names');
  await page.fill('#helper-invite',invite);
  await page.press('#helper-invite','Enter');
  // Classify only the first outcome. A later intentional disconnect also
  // displays #notice-home and must not overwrite a successful test result.
  const joined = await Promise.race([
    page.locator('#helper-end').waitFor({timeout:65000}).then(() => true),
    page.locator('#notice-home').waitFor({timeout:66000}).then(() => false),
  ]);
  if (!joined) {
    const reason = await page.textContent('#notice-text');
    // Only emit fixed classifications, never the actual UI text, invite or signaling data.
    const reasonClass = [
      [/no longer active/i, 'signaling could not find the Windows invite'],
      [/connection service/i, 'connection service unavailable'],
      [/direct connection|both apps updated/i, 'direct connection failed before comparison'],
      [/through your relay/i, 'configured relay path failed before comparison'],
      [/secure check|could not be secured/i, 'secure check failed'],
    ].find(([test]) => test.test(reason));
    mark(reasonClass?.[1] ?? 'connection ended before approval');
    throw Error('Could not join');
  }
  const code=(await page.textContent('#helper-code')).trim();
  mark('checking both comparison codes');
  let match=false;
  for(let i=0;i<60;i++){
    try {match=readFileSync(join(dir,'comparison.txt'),'utf8')===digest(invite,code);break;}
    catch(e){if(e.code!=='ENOENT')throw e;await delay(1000);}
  }
  assert.ok(match);
  assert.deepEqual((await cli('session')).grants,{view:true,interact:false,terminal:false});
  mark('PASS matched codes and view-only grants');
  const route=await page.evaluate(()=>document.documentElement.dataset.transport);
  if(!forced && ['iroh','iroh-relay'].includes(route))console.log('[route] selected',route);
  else await verifyRoute(page, forced ? 'relay' : undefined);
  const status=await cli('status');
  assert.ok(/^win/i.test(status.platform));
  mark('PASS real Windows native status over verified transport');
  await page.locator('#helper-grants').filter({hasText:/No access/}).waitFor();
  await assert.rejects(cli('status'),e=>/permission|allowed/i.test(e.stderr||''));
  await page.click('#helper-end');
  assert.equal((await cli('session')).connected,false);
  mark('PASS permission withdrawal and disconnect on Mac');
  mark('reconnecting to the saved Windows host');
  if (await page.isVisible('#notice-home')) await page.click('#notice-home');
  if (await page.isVisible('#saved-unlock')) await page.click('#saved-unlock');
  await page.locator('.saved-go').first().click();
  // The host may not be waiting yet. Retry the saved device only, never an invite.
  for (const until = Date.now() + 180000;;) {
    await page.locator('#helper-end:visible, #notice-retry:visible').first().waitFor({timeout:60000});
    if (await page.isVisible('#helper-end')) break;
    assert.ok(Date.now() < until);
    await delay(3000);
    await page.click('#notice-retry');
  }
  assert.equal((await cli('session')).connected, true);
  assert.ok(/^win/i.test((await cli('status')).platform));
  await page.click('#helper-end');
  mark('PASS saved Windows host reconnected without an invite');
}
try { await run(); }
catch {
  mark('FAILED at '+stage);
  process.exitCode=1;
} finally {
  if (app) await app.close().catch(()=>app.process().kill());
  rmSync(profile,{recursive:true,force:true,maxRetries:3});
  if (host) save('result',process.exitCode?'fail':'pass');
}
