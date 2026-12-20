// One focused proof per risk. A fake agent-desktop stands in for the real binary,
// so these tests never read or change this machine's desktop or permissions.
import { after, afterEach, before, describe, test } from "node:test";
import assert from "node:assert/strict";
import { chmodSync, existsSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createEngine, sensitiveWindow, type Engine } from "./engine.js";

const posix = process.platform !== "win32";
const windows = process.platform === "win32";
const work = mkdtempSync(join(tmpdir(), "engine-test-"));
const log = join(work, "calls.jsonl");
const fake = join(work, "fake-agent-desktop");

// The fake records every call (argv, state root, inherited session, stdin) and
// answers with agent-desktop 1.4.1 envelope shapes.
const FAKE_SOURCE = `#!${process.execPath}
const fs = require("node:fs");
const path = require("node:path");
const argv = process.argv.slice(2);
const home = process.env.AGENT_DESKTOP_HOME || "";
let stdin = null;
if (argv.includes("--stdin")) stdin = fs.readFileSync(0, "utf8");
fs.appendFileSync(process.env.FAKE_AD_LOG, JSON.stringify({ argv, home, session: process.env.AGENT_DESKTOP_SESSION ?? null, stdin, pid: process.pid }) + "\\n");
if (home) fs.writeFileSync(path.join(home, "last_refmap.json"), "{}");
const out = (data) => process.stdout.write(JSON.stringify({ version: "2.7", ok: true, command: argv[0], data }));
const mode = process.env.FAKE_AD_MODE || "";
if (mode === "hang") { setInterval(() => {}, 1000); return; }
if (mode === "huge") { process.stdout.write("x".repeat(9 * 1024 * 1024)); return; }
switch (argv[0]) {
  case "batch": out({results:JSON.parse(argv[1]).map((cmd,index)=>({command:cmd.command,index,ok:true,execution:"completed",data:{}}))});break;
  case "status": out({ platform: "macos", version: "1.4.1", permissions: { accessibility: "granted" } }); break;
  case "restore": out({disposition:{delivery:"delivered_verified"}});break;
  case "focus-window": fs.writeFileSync(home+"/focused","yes");out({disposition:{delivery:"delivered_verified"}});break;
  case "list-windows": out([
    ...(mode === "parallel" ? ["a","b","c","d"].map(id => ({id, pid: 4444, title: id, app_name: id})) : []),
    { id: "w-host", title: "WindowHarbor", app_name: "WindowHarbor", pid: Number(process.env.FAKE_HOST_PID) },
    { id: mode==="mac-quit"?"w-789":"w-pos", title: "Register", app_name: mode==="toolbar"?"chrome.exe":"POS", pid: mode==="focus-swap"&&fs.existsSync(home+"/focused")?9000:4242, state: { is_focused: !mode.startsWith("focus-")|| (mode!=="focus-blocked" && fs.existsSync(home+"/focused")), minimized: mode==="mac-restore"?undefined:false, accessible: true } },
  ]); break;
  case "snapshot": {
    if (argv.includes("--surface=notification-center")) {
      out({ app: mode === "changed-panel" ? "Other" : "Panels", snapshot_id: "panel01", complete: true,
        window: { id: "w-panel", title: "Panel" },
        tree: { role: "button", ref_id: "@panel01:e1", name: "Expand" } });
      break;
    }
    const counter = path.join(home, "counter");
    const n = fs.existsSync(counter) ? Number(fs.readFileSync(counter, "utf8")) + 1 : 1;
    fs.writeFileSync(counter, String(n));
    const target = argv.find(a => a.startsWith("--window-id=")).slice(12);
    const id = "snap" + (mode === "parallel" ? target : "") + n;
    if (mode === "parallel" && n === 1) {
      const gate = process.env.FAKE_AD_LOG + ".release";
      const until = Date.now() + 5000;
      while (!fs.existsSync(gate) && Date.now() < until) Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 10);
    }
    const forced = argv.includes("--force-electron-a11y");
    if (mode.startsWith("thin") && !forced) {
      process.stdout.write(JSON.stringify({ version: "2.7", ok: false, command: "snapshot", error: { code: "ACTION_FAILED", message: "The Chromium tree is still thin after its accessibility build settled", suggestion: "Pass --force-electron-a11y to read the tree as the application publishes it, or raise --timeout-ms if the application is still building it" } }));
      break;
    }
    if (mode === "thin-empty-shell" || (mode === "thin-reload" && n >= 3)) {
      out({ app: "Shell", snapshot_id: id, complete: true, window: { id: argv.find((a) => a.startsWith("--window-id=")).slice(12), title: "Shell" },
        tree: { role: "window", name: "Shell", children: [
          { ref_id: "@" + id + ":e1", role: "button", name: "Close" },
          { role: "group", children: [{ role: "document", name: "Shell", children: [{ role: "group" }] }] },
        ] } });
      break;
    }
    if(mode==="late-button"){
      const children=Array.from({length:650},(_,i)=>({role:"text",name:"Row "+i}));
      children.push({role:"button",ref_id:"@"+id+":e651",name:"Next"},{role:"password",value:"hidden-value-651"});
      out({snapshot_id:id,complete:true,window:{id:target},tree:{children}});break;
    }
    if (mode === "long") {
      out({snapshot_id:id,complete:true,window:{id:target},tree:{children:Array.from({length:710},(_,i)=>({
        role:"button",ref_id:"@"+id+":e"+i,name:"Order "+i
      }))}}); break;
    }
    if (mode === "toolbar" && !forced) {
      out({snapshot_id:id,complete:false,window:{id:target},tree:{role:"toolbar",name:"Bookmarks"}});break;
    }
    if (mode === "thin-accessible" || mode === "thin-reload" || mode==="toolbar") {
      out({ app: "Fixture", snapshot_id: id, complete: true, window: { id: argv.find((a) => a.startsWith("--window-id=")).slice(12), title: "Fixture" },
        tree: { role: "window", name: "Fixture", children: [{ role: "group", children: [{ role: "document", name: "Fixture", children: [
          { ref_id: "@" + id + ":e1", role: "button", name: "Pay" },
          { ref_id: "@" + id + ":e2", role: "textfield", name: "Amount", value: "0" },
        ] }] }] } });
      break;
    }
    out({ app: "POS", snapshot_id: id, complete: true, window: { id: argv.find((a) => a.startsWith("--window-id=")).slice(12), title: "Register" },
      tree: { role: "window", name: "Register", children: [
        ...(mode==="secure" ? [
          {role:"textfield",subrole:"AXSecureTextField",ref_id:"@"+id+":e3",value:"fixture-secret",children:[{name:"fixture-secret"}]},
          {role:"edit",states:["protected"],ref_id:"@"+id+":e4",description:"fixture-secret"},
          {role:"textbox",name:"Password",value:"fixture-secret",ref_id:"@"+id+":e5"}
        ]:[]),
        { ref_id: "@" + id + ":e1", role: "button", name: "Pay", available_actions: ["Click"] },
        { ref_id: "@" + id + ":e2", role: "textfield", name: "Amount", value: "0" },
      ] } });
    break;
  }
  case "open-system-surface":
    out({ window: { id:"w-panel", app_name:"Panels", pid:mode === "private-panel" ? Number(process.env.FAKE_HOST_PID) : 4848 },
      disposition: { delivery: "delivered_verified" } });
    break;
  case "check": case "uncheck": case "select": case "toggle": case "expand": case "collapse":
    out({steps:[{label:"Click",mechanism:"physical_synthetic",outcome:"skipped"},
      {label:argv[0]==='select'?'SelectionItemPattern.Select':'AXValue',mechanism:"semantic_api",outcome:"succeeded"}],
      disposition:{delivery:"delivered_verified"}});break;
  case "right-click":
    if(mode==="foreground" || mode==="uncertain"){
      if(!argv.includes("--headed"))process.stdout.write(JSON.stringify({ok:false,error:{code:"POLICY_DENIED",message:"cursor",
        details:{effect:"focus_steal"},disposition:{delivery:mode==="foreground"?"not_delivered":"unknown",retry:"safe"}}}));
      else out({steps:[{label:"PhysicalClick",mechanism:"physical_synthetic",outcome:"succeeded"}],disposition:{delivery:"delivered_unverified"}});
      break;
    }
  case "press": case "scroll": case "click":
  case "set-value": out({ action: argv[0], disposition: { delivery: "delivered_verified", retry: "unsafe" } }); break;
  default: process.stdout.write(JSON.stringify({ version: "2.7", ok: false, command: argv[0], error: { code: "INVALID_ARGS", message: "unexpected", disposition: { delivery: "not_delivered", retry: "safe" } } }));
}
`;

const calls = (): { argv: string[]; home: string; session: string | null; stdin: string | null; pid: number }[] =>
  existsSync(log) ? readFileSync(log, "utf8").trim().split("\n").filter(Boolean).map((l) => JSON.parse(l)) : [];

const alive = (pid: number) => {
  try { process.kill(pid, 0); return true; } catch { return false; }
};

const waitFor = async (check: () => boolean, ms = 3000) => {
  const end = Date.now() + ms;
  while (!check()) {
    if (Date.now() > end) throw new Error("condition not met");
    await new Promise((r) => setTimeout(r, 20));
  }
};

const engines: Engine[] = [];
function engine(confirm: (c: string) => Promise<boolean> = async () => false, extra: { terminalTimeoutMs?: number; project?:()=>string|undefined; quitHelper?:string } = {}) {
  const e = createEngine({ binary: fake, confirmCommand: confirm, ...extra });
  engines.push(e);
  return e;
}

before(() => {
  writeFileSync(fake, FAKE_SOURCE);
  chmodSync(fake, 0o700);
  process.env.FAKE_AD_LOG = log;
  process.env.FAKE_HOST_PID = String(process.pid);
});
afterEach(() => {
  for (const e of engines.splice(0)) e.close();
});
after(() => {
  delete process.env.FAKE_AD_MODE;
  rmSync(work, { recursive: true, force: true });
});

describe("desktop", { skip: !posix && "fake binary uses a shebang" }, () => {
  test("protected controls cannot be searched, read or used by guessing their refs",async()=>{
    process.env.FAKE_AD_MODE='secure';
    try{
      const e=engine();
      const read={op:'snapshot',windowId:'w-pos'};
      const result=await e.run(read) as any;
      assert.equal(result.controls.filter((c:any)=>c.role==='protected').length,3);
      assert.doesNotMatch(JSON.stringify(result),/fixture-secret/);
      assert.equal((await e.run({op:'setValue',ref:'@'+result.snapshotId+':e3',text:'test'}) as any).ok,false);
      const filtered=await e.run({...read,query:'fixture-secret'}) as any;
      assert.deepEqual(filtered.controls,[]);
      assert.equal(filtered.ownerInputRequired,true);
      assert.equal(result.ownerInputRequired,true);
    }finally{delete process.env.FAKE_AD_MODE;}
  });
  test("Mac quit rechecks the actual target and distinguishes pending from confirmed",async()=>{
    process.env.FAKE_AD_MODE='mac-quit';
    try{
      const quitHelper=join(work,'quit-test');
      const e=engine(undefined,{quitHelper});
      const request={op:'window',windowId:'w-789',action:'quit',expectedApp:'POS'};
      assert.equal((await e.run({...request,expectedApp:'Other'}) as any).error.code,'TARGET_MISMATCH');
      for(const status of ['pending','confirmed']){
        writeFileSync(quitHelper,'#!/bin/sh\n[ "$*" = "--quit 789 4242 POS" ] || exit 2\necho '+status+'\n',{mode:0o700});
        assert.deepEqual(await e.run(request),{ok:true,windowId:'w-789',action:'quit',app:'POS',confirmed:status==='confirmed',pending:status==='pending'});
      }
    }finally{delete process.env.FAKE_AD_MODE;}
  });
  test("Mac restore accepts a focused matching window with no minimized flag",{skip:process.platform!=='darwin'},async()=>{
    process.env.FAKE_AD_MODE='mac-restore';
    try{assert.equal((await engine().run({op:'window',windowId:'w-pos',action:'restore'}) as any).ok,true);}
    finally{delete process.env.FAKE_AD_MODE;}
  });
  test("the session project is available only for new approved commands",async()=>{
    let project:string|undefined='/sample/project folder';
    const e=engine(async()=>true,{project:()=>project});
    const req={op:'terminal',command:'printf "%s" "$ZOOP_PROJECT"'};
    assert.equal((await e.run(req) as any).stdout,project);
    project=undefined;
    assert.equal((await e.run(req) as any).stdout,'');
  });
  test("host windows are hidden and cannot be observed", async () => {
    rmSync(log, { force: true });
    const e = engine();
    const listed = (await e.run({ op: "windows" })) as { ok: boolean; windows: Record<string, unknown>[]; hiddenWindows: number };
    assert.equal(listed.ok, true);
    assert.deepEqual(listed.windows.map((w) => w.windowId), ["w-pos"]);
    // agent-desktop's WindowState { is_focused, minimized, accessible } surfaces as plain flags.
    assert.equal(listed.windows[0].focused, true);
    assert.equal(listed.windows[0].minimized, false);
    assert.equal(listed.windows[0].accessible, true);
    assert.equal(listed.hiddenWindows, 1);
    const snap = (await e.run({ op: "snapshot", windowId: "w-host" })) as { ok: boolean; error: { code: string } };
    assert.equal(snap.error.code, "WINDOW_NOT_AVAILABLE");
    assert.ok(!calls().some((c) => c.argv[0] === "snapshot"), "no snapshot of the host window reached agent-desktop");
  });

  test("only current-snapshot refs act; injected or old refs never reach the binary", async () => {
    rmSync(log, { force: true });
    const e = engine();
    const first = (await e.run({ op: "snapshot", windowId: "w-pos" })) as { controls: { ref?: string; name?: string }[] };
    const pay = first.controls.find((c) => c.name === "Pay")!.ref!;
    assert.match(pay, /^@snap\d+:e1$/);
    assert.equal(((await e.run({ op: "click", ref: pay })) as { ok: boolean }).ok, true);

    const second = (await e.run({ op: "snapshot", windowId: "w-pos" })) as { snapshotId: string }; // supersedes the first
    for (const ref of [pay, "--headed", "@snapX:e1 --headed", "@nosuch:e1", `@${second.snapshotId}:e99`]) {
      const r = (await e.run({ op: "click", ref })) as { ok: boolean };
      assert.equal(r.ok, false, ref);
    }
    assert.equal(((await e.run({ op: "snapshot", windowId: "--headed" })) as { error: { code: string } }).error.code, "INVALID_WINDOW_ID");
    const clicks = calls().filter((c) => c.argv[0] === "click");
    assert.equal(clicks.length, 1);
    assert.ok(calls().every((c) => !c.argv.includes("--headed")));
  });

  test("explicit native controls run without activation and only successful mechanisms count",async()=>{
    rmSync(log,{force:true});
    const e=engine();
    await e.run({op:"snapshot",windowId:"w-pos"});
    for(const action of ["check","uncheck","toggle","expand","collapse","select"]){
      const res=await e.run({op:"control",action,ref:"@snap1:e1",...(action==="select"?{option:"Two words"}:{})}) as any;
      assert.equal(res.inputPath,"accessibility",JSON.stringify(res));
      assert.equal(res.method,action==="select"?"SelectionItemPattern.Select":"AXValue");
    }
    assert.ok(calls().every(c=>!c.argv.includes("--headed") && c.argv[0]!=="focus-window"));
    const n=calls().length;
    for(const action of ["--headed","press","select"])assert.equal((await e.run({op:"control",action,ref:"@snap1:e1",option:"--force"}) as any).ok,false);
    assert.equal(calls().length,n);
  });

  test("only a confirmed unsent pointer operation can request the foreground",async()=>{
    for(const mode of ["foreground","uncertain"]){
      rmSync(log,{force:true});
      process.env.FAKE_AD_MODE=mode;
      const e=engine();
      delete process.env.FAKE_AD_MODE;
      await e.run({op:"snapshot",windowId:"w-pos"});
      const res=await e.run({op:"rightClick",ref:"@snap1:e1"}) as any;
      const sent=calls().filter(c=>c.argv.includes("--headed"));
      assert.equal(sent.length,mode==="foreground"?1:0);
      if(mode==="foreground"){
        assert.equal(res.inputPath,"synthetic");
        assert.equal(res.foregroundRequested,true);
      }else assert.equal(res.ok,false);
    }
  });

  test("setValue text travels on stdin, never as an argument", async () => {
    rmSync(log, { force: true });
    const e = engine();
    const snap = (await e.run({ op: "snapshot", windowId: "w-pos" })) as { controls: { ref?: string; name?: string }[] };
    const field = snap.controls.find((c) => c.name === "Amount")!.ref!;
    const text = "--headed --force 12.50";
    assert.equal(((await e.run({ op: "setValue", ref: field, text })) as { ok: boolean }).ok, true);
    const call = calls().find((c) => c.argv[0] === "set-value")!;
    assert.equal(call.stdin, text);
    assert.deepEqual(call.argv, ["set-value", field, "--stdin", "--timeout-ms=5000"]);
  });

  test("known browser navigation uses one bounded native batch, never arbitrary keys",async()=>{
    rmSync(log,{force:true});
    process.env.FAKE_AD_MODE="toolbar";
    const e=engine();
    delete process.env.FAKE_AD_MODE;
    const req={op:"press",windowId:"w-pos",key:"ctrl+1"};
    const keys=["ctrl+1","ctrl+2","pagedown"];
    const result=await e.run(req,keys) as any;
    assert.equal(result.navigationResults.length,3);
    const batch=calls().at(-1)!.argv;
    assert.equal(batch[0],"batch");
    assert.ok(batch.includes("--stop-on-error"));
    assert.deepEqual(JSON.parse(batch[1]),keys.map(combo=>({command:"press",args:{window_id:"w-pos",combo}})));
    await e.run(req,["ctrl+1","return"]);
    assert.equal(calls().at(-1)!.argv[0],"press");
  });

  test("host filters before the response cap and still suppresses private fallback",async()=>{
    process.env.FAKE_AD_MODE="late-button";
    const e=engine();
    try{
      const read=await e.run({op:"snapshot",windowId:"w-pos",interactive:true,role:"BUTTON"}) as any;
      assert.equal(read.controls.length,1);
      assert.equal(read.controls[0].name,"Next");
      assert.equal(read.ownerInputRequired,true);
      assert.ok(!JSON.stringify(read).includes("hidden-value-651"));
    }finally{e.close();delete process.env.FAKE_AD_MODE;}
  });

  test("browser toolbar-only reads refresh once without reloading, and search precedes the cap", async () => {
    for (const mode of ["toolbar","long"]) {
      process.env.FAKE_AD_MODE = mode;
      const e = engine();
      delete process.env.FAKE_AD_MODE;
      const snap = await e.run({op:"snapshot",windowId:"w-pos",query:mode==="toolbar"?"Pay":"Order 708",deep:true}) as any;
      assert.equal(snap.controls.length,1);
      assert.equal(snap.controls[0].name,mode==="toolbar"?"Pay":"Order 708");
      assert.equal((await e.run({op:"click",ref:snap.controls[0].ref}) as any).ok,true);
      assert.ok(calls().at(-1)?.argv.includes("--timeout-ms=12000"));
    }
  });

  test("a falsely thin Chromium tree is re-read once with --force-electron-a11y; an empty shell still fails", async () => {
    const snapshotCalls = () => calls().filter((c) => c.argv[0] === "snapshot").map((c) => c.argv);
    const normal = ["snapshot", "--window-id=w-pos", "--max-depth=30", "--timeout-ms=8000"];

    rmSync(log, { force: true });
    process.env.FAKE_AD_MODE = "thin-accessible";
    const ok = engine();
    delete process.env.FAKE_AD_MODE;
    const snap = (await ok.run({ op: "snapshot", windowId: "w-pos" })) as { ok: boolean; controls: { ref?: string; role: string; name?: string }[] };
    assert.equal(snap.ok, true);
    assert.deepEqual(snap.controls.filter((c) => c.ref).map((c) => c.role), ["button", "textfield"]);
    // Normal (activating) snapshot first, then exactly one forced re-read; never headed.
    assert.deepEqual(snapshotCalls(), [normal, [...normal, "--force-electron-a11y"]]);
    const pay = snap.controls.find((c) => c.name === "Pay")!.ref!;
    assert.equal(((await ok.run({ op: "click", ref: pay })) as { ok: boolean }).ok, true);

    const fresh = await ok.run({op:"snapshot",windowId:"w-pos"}) as {snapshotId:string};
    assert.equal(fresh.snapshotId,"snap3");
    assert.deepEqual(snapshotCalls().slice(2), [[...normal, "--force-electron-a11y"]]);
    assert.equal(((await ok.run({op:"click",ref:pay})) as {error:{code:string}}).error.code, "STALE_REF");

    rmSync(log, {force:true});
    process.env.FAKE_AD_MODE = "thin-reload";
    const reload = engine();
    delete process.env.FAKE_AD_MODE;
    await reload.run({op:"snapshot",windowId:"w-pos"});
    const empty = await reload.run({op:"snapshot",windowId:"w-pos"}) as {ok:boolean};
    assert.equal(empty.ok,false);
    assert.deepEqual(snapshotCalls().slice(2), [[...normal, "--force-electron-a11y"], normal, [...normal, "--force-electron-a11y"]]);

    rmSync(log, { force: true });
    process.env.FAKE_AD_MODE = "thin-empty-shell";
    const shell = engine();
    delete process.env.FAKE_AD_MODE;
    const failed = (await shell.run({ op: "snapshot", windowId: "w-pos" })) as { ok: boolean; error: { code: string; message: string } };
    assert.equal(failed.ok, false);
    assert.equal(failed.error.code, "ACTION_FAILED");
    assert.match(failed.error.message, /still thin/);
    assert.equal(snapshotCalls().length, 2, "bounded: one forced re-read only");
    assert.equal(((await shell.run({ op: "click", ref: "@snap2:e1" })) as { error: { code: string } }).error.code, "STALE_REF");
    assert.ok(calls().every((c) => !c.argv.includes("--headed")));
  });

  test("only an explicit system panel requests foreground mode", async () => {
    rmSync(log, {force:true});
    const e = engine();
    assert.equal((await e.run({op:"surface", surface:"notification-center"}) as {ok:boolean}).ok, true);
    await e.run({op:"surface",surface:"notification-center --force"});
    await e.run({op:"snapshot",windowId:"w-pos"});
    assert.deepEqual(calls().filter(c => c.argv.includes("--headed")).map(c => c.argv), [
      ["open-system-surface","--surface","notification-center","--headed"]
    ]);
  });

  test("an unlisted panel requires an explicit open and matching native owner", async () => {
    const openPanel = {op:"surface", surface:"notification-center"};
    const readPanel = {op:"snapshot", windowId:"w-panel"};
    const e = engine();
    assert.partialDeepStrictEqual(await e.run(readPanel), {ok:false});
    assert.partialDeepStrictEqual(await e.run(openPanel), {ok:true, windowId:"w-panel"});
    assert.partialDeepStrictEqual(await e.run(readPanel), {ok:true});
    assert.partialDeepStrictEqual(await e.run({op:"click", ref:"@panel01:e1"}), {ok:true});
    try {
      process.env.FAKE_AD_MODE = "changed-panel";
      const changed = engine();
      assert.partialDeepStrictEqual(await changed.run(openPanel), {ok:true});
      assert.partialDeepStrictEqual(await changed.run(readPanel), {ok:false, error:{code:"WINDOW_NOT_AVAILABLE"}});
      process.env.FAKE_AD_MODE = "private-panel";
      const hidden = engine();
      assert.partialDeepStrictEqual(await hidden.run(openPanel), {ok:false, error:{code:"WINDOW_NOT_AVAILABLE"}});
      assert.partialDeepStrictEqual(await hidden.run(readPanel), {ok:false});
    } finally { delete process.env.FAKE_AD_MODE; }
  });

  test("agent-desktop state is private, unshared and removed on close", async () => {
    rmSync(log, { force: true });
    process.env.AGENT_DESKTOP_SESSION = "inherited-session";
    const e = engine();
    delete process.env.AGENT_DESKTOP_SESSION;
    await e.run({ op: "status" });
    const [call] = calls();
    assert.equal(call.session, null);
    assert.ok(call.home.length > 0 && existsSync(join(call.home, "last_refmap.json")));
    assert.equal(statSync(call.home).mode & 0o077, 0, "state root is owner-only");
    e.close();
    assert.equal(existsSync(call.home), false);
  });

  test("oversized agent-desktop output is refused", async () => {
    process.env.FAKE_AD_MODE = "huge";
    const e = engine();
    delete process.env.FAKE_AD_MODE;
    const r = (await e.run({ op: "windows" })) as { error: { code: string } };
    assert.equal(r.error.code, "DESKTOP_OUTPUT_TOO_LARGE");
  });

  test("navigation targets the selected window or current ref without physical input", async () => {
    rmSync(log,{force:true});
    const e=engine();
    await e.run({op:"snapshot",windowId:"w-pos"});
    assert.equal(e.windowForRef("@snap1:e1"), "w-pos");
    assert.equal((await e.run({op:"press",windowId:"w-pos",key:"ctrl+f"}) as {ok:boolean}).ok,true);
    assert.equal(e.windowForRef("@snap1:e1"), undefined);
    assert.equal((await e.run({op:"click",ref:"@snap1:e1"}) as any).error.code,"STALE_REF");
    await e.run({op:"snapshot",windowId:"w-pos"});
    for(const request of [{op:"rightClick",ref:"@snap2:e1"},{op:"scroll",ref:"@snap2:e1",direction:"down",amount:4}]) {
      assert.equal((await e.run(request) as {ok:boolean}).ok,true);
    }
    await e.run({op:"press",windowId:"w-host",key:"return"});
    assert.deepEqual(calls().filter(c=>["press","right-click","scroll"].includes(c.argv[0])).map(c=>c.argv),[
      ["press","ctrl+f","--window-id=w-pos"],["right-click","@snap2:e1"],["scroll","@snap2:e1","--direction","down","--amount","4"]
    ]);
    e.close();
  });

  test("three distinct windows run together, share no refmaps and preserve same-window order", async () => {
    rmSync(log, { force: true });
    const gate = log + ".release";
    process.env.FAKE_AD_MODE = "parallel";
    const e = engine();
    delete process.env.FAKE_AD_MODE;
    const launched = () => calls().filter(c => c.argv[0] === "snapshot");
    try {
      const work = ["a", "a", "b", "c", "d"].map(windowId => e.run({ op: "snapshot", windowId }));
      await waitFor(() => launched().length >= 3);
      assert.equal(calls().filter(c=>c.argv[0]==="list-windows").length,1);
      assert.deepEqual(launched().map(c => c.argv[1]).sort(), ["--window-id=a", "--window-id=b", "--window-id=c"]);
      assert.equal(new Set(launched().map(c => c.home)).size, 3);
      writeFileSync(gate, "ok");
      const results = await Promise.all(work) as { snapshotId: string }[];
      assert.deepEqual(results.map(r => r.snapshotId), ["snapa1", "snapa2", "snapb1", "snapc1", "snapd1"]);
      const refresh = e.run({ op: "snapshot", windowId: "a" });
      const old = e.run({ op: "click", ref: "@snapa2:e1" });
      const other = e.run({ op: "click", ref: "@snapb1:e1" });
      await refresh;
      assert.equal((await old as {error: {code: string}}).error.code, "STALE_REF");
      assert.equal((await other as {ok: boolean}).ok, true);
      assert.deepEqual(calls().filter(c => c.argv[0] === "click").map(c => c.home),
        [launched().find(c => c.argv[1] === "--window-id=b")!.home]);
    } finally {
      e.close();
      rmSync(gate, { force: true });
    }
  });

  test("a targeted key focuses once, verifies identity and stops on a blocked or replaced window",async()=>{
    for (const mode of ["focus-ok","focus-blocked","focus-swap"]) {
      rmSync(log,{force:true});
      process.env.FAKE_AD_MODE=mode;
      const e=engine();
      delete process.env.FAKE_AD_MODE;
      try {
        const result=await e.run({op:"press",windowId:"w-pos",key:"ctrl+2"});
        assert.equal((result as {ok:boolean}).ok,mode==="focus-ok");
        const commands=calls().map(c=>c.argv[0]);
        assert.equal(commands.filter(c=>c==="focus-window").length,1);
        assert.equal(commands.filter(c=>c==="press").length,mode==="focus-ok"?1:0);
      } finally {e.close();}
    }
  });

  test("close ends an in-flight agent-desktop call", async () => {
    rmSync(log, { force: true });
    process.env.FAKE_AD_MODE = "hang";
    const e = engine();
    delete process.env.FAKE_AD_MODE;
    const pending = e.run({ op: "status" });
    await waitFor(() => calls().length === 1);
    const { pid } = calls()[0];
    e.close();
    assert.equal(((await pending) as { error: { code: string } }).error.code, "ENGINE_CLOSED");
    await waitFor(() => !alive(pid));
    assert.equal(((await e.run({ op: "windows" })) as { error: { code: string } }).error.code, "ENGINE_CLOSED");
  });

  test("close never launches queued desktop work", async () => {
    rmSync(log, { force: true });
    process.env.FAKE_AD_MODE = "hang";
    const e = engine();
    delete process.env.FAKE_AD_MODE;
    const first = e.run({ op: "status" });
    await waitFor(() => calls().length === 1);
    const queued = [e.run({ op: "windows" }), e.run({ op: "snapshot", windowId: "w-pos" }), e.run({ op: "status" })];
    e.close();
    const results = (await Promise.all([first, ...queued])) as { error: { code: string } }[];
    assert.deepEqual(results.map((r) => r.error.code), ["ENGINE_CLOSED", "ENGINE_CLOSED", "ENGINE_CLOSED", "ENGINE_CLOSED"]);
    await new Promise((r) => setTimeout(r, 300));
    assert.equal(calls().length, 1, "nothing queued started after close");
  });
});

describe("terminal", { skip: !posix && "POSIX shell commands" }, () => {
  test("denied by default: false, throw or a truthy non-true answer never runs", async () => {
    const marker = join(work, "should-not-exist");
    for (const confirm of [async () => false, async () => { throw new Error("ui gone"); }, async () => "yes" as unknown as boolean]) {
      const r = (await engine(confirm).run({ op: "terminal", command: `touch '${marker}'` })) as { error: { code: string } };
      assert.equal(r.error.code, "COMMAND_DENIED");
    }
    assert.equal(existsSync(marker), false);
  });

  test("approved command: exact text confirmed, exit status and bounded output returned", async () => {
    const seen: string[] = [];
    const e = engine(async (c) => { seen.push(c); return true; });
    const command = `printf 'a%.0s' $(seq 1 100000); echo oops >&2; exit 3`;
    const r = (await e.run({ op: "terminal", command })) as Record<string, unknown>;
    assert.deepEqual(seen, [command]);
    assert.equal(r.exitCode, 3);
    assert.equal(r.stderr, "oops\n");
    assert.equal((r.stdout as string).length, 64 * 1024);
    assert.equal(r.stdoutTruncated, true);
  });

  test("timeout kills the command", async () => {
    const e = engine(async () => true, { terminalTimeoutMs: 1000 });
    const r = (await e.run({ op: "terminal", command: "sleep 30" })) as Record<string, unknown>;
    assert.equal(r.timedOut, true);
    assert.ok((r.durationMs as number) < 5000);
  });

  test("a command that exits returns at once and its background jobs die with it", async () => {
    const pidFile = join(work, "late.pid");
    const marker = join(work, "late-marker");
    const e = engine(async () => true, { terminalTimeoutMs: 1000 });
    // Regression: the shell exited at once but a background job held the pipes, so the
    // call waited for it (2 s) and the job survived the call.
    const r = (await e.run({ op: "terminal", command: `(sleep 2 && printf late; touch '${marker}') & echo $! > '${pidFile}'; exit 0` })) as Record<string, unknown>;
    assert.equal(r.exitCode, 0);
    assert.equal(r.stdout, "");
    assert.ok((r.durationMs as number) < 900, `returned in ${r.durationMs} ms`);
    assert.match(r.note as string, /background processes/);
    const bg = Number(readFileSync(pidFile, "utf8"));
    await waitFor(() => !alive(bg), 1000);
    await new Promise((res) => setTimeout(res, 2300));
    assert.equal(existsSync(marker), false, "the background job never finished");
  });

  test("close kills the running command and its background children", async () => {
    const pidFile = join(work, "bg.pid");
    const e = engine(async () => true);
    const pending = e.run({ op: "terminal", command: `sleep 30 & echo $! > '${pidFile}'; wait` });
    await waitFor(() => existsSync(pidFile) && readFileSync(pidFile, "utf8").trim() !== "");
    const bg = Number(readFileSync(pidFile, "utf8"));
    e.close();
    await waitFor(() => !alive(bg));
    assert.equal(((await pending) as { error: { code: string } }).error.code, "ENGINE_CLOSED");
  });
});

test("commands that could look different in the approval dialog are refused before it opens", async () => {
  let asked = 0;
  const e = engine(async () => { asked++; return true; });
  const spoofs = [
    "echo safe \u202E;txt.exe",   // RLO override
    "echo \u2066safe\u2069",      // isolates
    "rm\u200B -rf x",              // zero-width space
    "echo ok\rrm -rf x",           // carriage return overprint
    "echo \u001b[2Kok",            // terminal escape
    "echo a\u00A0b",               // no-break space
    "echo a\u2028rm x",            // line separator
    "echo \u{E0041}",              // tag character
    `echo ok${" ".repeat(40)}; rm x`,
    "echo ok\n\n\n\nrm x",
  ];
  for (const command of spoofs) {
    const r = (await e.run({ op: "terminal", command })) as { error: { code: string } };
    assert.equal(r.error.code, "UNSAFE_COMMAND_TEXT", JSON.stringify(command));
  }
  assert.equal(asked, 0);
});

describe("terminal on Windows", { skip: !windows && "Windows PowerShell" }, () => {
  const run = async (command: string, extra: { terminalTimeoutMs?: number } = {}) =>
    (await engine(async () => true, extra).run({ op: "terminal", command })) as Record<string, unknown>;

  test("denied commands never start PowerShell", async () => {
    const marker = join(work, "win-should-not-exist");
    const r = (await engine(async () => false).run({ op: "terminal", command: `New-Item -ItemType File -Path '${marker}'` })) as { error: { code: string } };
    assert.equal(r.error.code, "COMMAND_DENIED");
    assert.equal(existsSync(marker), false);
  });

  test("output is UTF-8 and exit codes are truthful", { timeout: 120_000 }, async () => {
    const text = "h\u00e9llo \u2713 \u65e5\u672c";
    const r = await run(`Write-Output '${text}'`);
    assert.equal((r.stdout as string).trim(), text);
    assert.equal(r.exitCode, 0);
    assert.equal(r.note, undefined, "the job object was created");
    assert.equal((await run("cmd.exe /d /c exit 7")).exitCode, 7);
    assert.equal((await run("exit 4")).exitCode, 4);
    assert.equal((await run("Write-Error boom")).exitCode, 1);
    assert.equal((await run("throw 'boom'")).exitCode, 1);
    assert.equal((await run("cmd.exe /d /c \"echo warn 1>&2\"")).exitCode, 0, "native stderr alone is not a failure");
  });

  test("processes started in the background end with the command", { timeout: 60_000 }, async () => {
    const pidFile = join(work, "win-bg.pid");
    const r = await run(
      `$p = Start-Process -PassThru -WindowStyle Hidden -FilePath powershell.exe -ArgumentList '-NoProfile','-Command','Start-Sleep 120'; Set-Content -LiteralPath '${pidFile}' -Value $p.Id`,
    );
    assert.equal(r.exitCode, 0);
    const bg = Number(readFileSync(pidFile, "utf8").trim());
    assert.ok(bg > 0);
    await waitFor(() => !alive(bg), 10_000);
  });

  test("timeout stops the command within a bounded time", { timeout: 60_000 }, async () => {
    const r = await run("Start-Sleep 120", { terminalTimeoutMs: 10_000 });
    assert.equal(r.timedOut, true);
    assert.ok((r.durationMs as number) < 15_000);
  });
});

test("requests must match one exact shape", async () => {
  const e = engine(async () => true);
  const bad: unknown[] = [
    null,
    "status",
    { op: "launch", app: "Terminal", args: ["-c"] },
    { op: "launch", app: "../bad" },
    { op: "launch", app: "Pairkite" },
    { op: "press", windowId: "w1", key: "--headed" },
    { op: "scroll", ref: "@snap1:e1", direction: "down", amount: -1 },
    { op: "surface", surface: "all" },
    { op: "click", ref: "@snap1:e1", headed: true },
    { op: "terminal", command: "echo hi", cwd: "/" },
    { op: "setValue", ref: "@snap1:e1", text: 5 },
    Object.assign(Object.create({ inherited: 1 }), { op: "status" }),
  ];
  for (const request of bad) {
    const r = (await e.run(request)) as { ok: boolean; error: { code: string } };
    assert.equal(r.ok, false);
    assert.equal(r.error.code, "INVALID_REQUEST", JSON.stringify(request));
  }
});

test("System Settings: everyday panes are usable, privacy panes stay with the owner", () => {
  const w = (title: string) => ({ app: "System Settings", title });
  for (const t of ["Wi\u2011Fi", "General", "System Settings"]) assert.equal(sensitiveWindow(w(t)), false, t);
  for (const t of ["Privacy & Security", "Device Control and Data Access", "Users & Groups", "Sharing", ""]) assert.equal(sensitiveWindow(w(t)), true, t);
});
