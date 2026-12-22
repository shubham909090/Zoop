"""Run on macOS arm64 with the directory holding the signed 0.6.3 files as argv[1]."""
import hashlib, json, os, shutil, socket, subprocess, sys, tempfile, time
from pathlib import Path

base=Path(sys.argv[1]).resolve()
out=Path("release/zoop-lab").resolve()
lab=out/"Zoop-arm64.zip"
old=base/"Pairkite-0.6.3-arm64-mac.zip"
if not __debug__:
    raise SystemExit("Run with assertions enabled")
assert hashlib.sha256(old.read_bytes()).hexdigest() == "034075cfad6ad814e4d81707e4a6dbc8540013e5b2735dc2975ddef9ada9717c"
tarball = base / "pairkite-cli-0.6.3.tgz"
assert hashlib.sha256(tarball.read_bytes()).hexdigest() == "50c5cc3c6ef39fe8a082c68f2eb56210d96414f56160eb2d4b8e724457840b7b"
clock=time.monotonic
def size(root):
    return sum(f.stat().st_size for f in root.rglob('*') if f.is_file() and not f.is_symlink())
def run(exe,*args,ok=True):
    p=subprocess.run([exe,flag,*args],env=env,capture_output=True,timeout=12)
    assert (p.returncode==0)==ok, (args,p.returncode,p.stderr[:300])
    return p.stdout
def request(endpoint,token,req):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(3)
        s.connect(endpoint["path"])
        s.sendall(json.dumps(dict(id=7,token=token,request=req)).encode()+b"\n")
        return json.loads(s.makefile("rb").readline())
def sample(pid):
    lines=subprocess.check_output(["ps","-axo","pid=,ppid=,rss=,%cpu="],text=True).splitlines()
    rows=[row.split() for row in lines if len(row.split())==4]
    pids={str(pid)}
    for _ in range(5):
        pids.update(r[0] for r in rows if r[1] in pids)
    live=[r for r in rows if r[0] in pids]
    return dict(processes=len(live),rssKiB=sum(int(r[2]) for r in live),cpuPercent=sum(float(r[3]) for r in live))
def measure(exe,client,rust):
    start=clock()
    p=subprocess.Popen([exe,flag],env=env,stdout=subprocess.DEVNULL,stderr=subprocess.PIPE)
    endpoint=None
    try:
        path=profile/"agent-endpoint.json"
        while clock()-start<15 and not path.exists():
            if p.poll() is not None: raise RuntimeError(p.stderr.read()[:500])
            time.sleep(.005)
        ep=json.loads(path.read_bytes())
        assert ep["pid"]==p.pid
        endpoint=ep["path"]
        assert request(ep,ep["token"],{"kind":"session"})["result"]["connected"] is False
        ready=(clock()-start)*1000
        assert request(ep,"bad",{"kind":"session"})["ok"] is False
        for req in [{"kind":"engine","request":{"op":"windows"}},{"kind":"history"},
                    {"kind":"device","action":"run","command":{"kind":"engine","request":{"op":"windows"}}}]:
            assert request(ep,ep["token"],req)["ok"] is False
        time.sleep(3)
        stats=sample(p.pid)
        times=[]
        for i in range(5):
            then=clock()
            assert not json.loads(run(exe,"--cli","session"))["connected"]
            times.append(round((clock()-then)*1000,2))
        assert not json.loads(run(client,"--cli","session"))["connected"]
        for alias in ("zoop","pairkite","windowharbor"):
            console = root / "native" / alias
            assert not json.loads(run(console,"session"))["connected"]
            run(console,"local","windows",ok=False)
            run(console,"history",ok=False)
        sdk_env = {**env, "PAIRKITE_PROFILE": str(profile)}
        for alias in ("zoop", "pairkite"):
            output = subprocess.check_output(
                [root / "node_modules/.bin" / alias, "session"], env=sdk_env, cwd=root, timeout=10
            )
            assert json.loads(output)["connected"] is False
        script = """
        const {run} = require('@pairkite/cli');
        (async () => {
          const checks = await Promise.allSettled([run('session'), run('local','windows'), run('history')]);
          if (checks[0].value.connected !== false || checks.slice(1).some(r=>r.status!=='rejected')) process.exit(1);
        })().catch(()=>process.exit(1));
        """
        subprocess.run(["node", "-e", script], env=sdk_env, cwd=root, timeout=10, check=True)
        subprocess.run(["node", "-e", script.replace("@pairkite/cli", "@zoophq/cli")], env=sdk_env, cwd=root/"current", timeout=10, check=True)
        lines = [
            {"jsonrpc":"2.0","id":1,"method":"tools/list"},
            {"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"remote_windows","arguments":{}}},
            {"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"local_history","arguments":{}}}
        ]
        # 0.6.3 shipped 17 tools; 0.7.0 adds the flow, admin, right-click, set-value and files tools.
        for bridge,tools in [(root/"native/zoop",22),(root/"node_modules/.bin/zoop",17),(root/"current/node_modules/.bin/zoop",22)]:
            text = subprocess.check_output([bridge,"mcp"],env=sdk_env,input="".join(json.dumps(m)+"\n" for m in lines),text=True,timeout=10)
            results = {v["id"]:v["result"] for v in map(json.loads,text.splitlines())}
            assert len(results[1]["tools"])==tools and results[2]["isError"] and results[3]["isError"]
        run(exe,"--cli","local","windows",ok=False)
        run(exe,"--cli","history",ok=False)
        if rust:
            run(exe,"--remote-debugging-port=9222",ok=False)
            assert run(exe,"--cli","guide")==Path("skills/pairkite/SKILL.md").read_bytes()
            msgs=[{"id":i+1,"method":m} for i,m in enumerate(["initialize","tools/list","resources/list"])]
            msgs.append({"id":4,"method":"resources/read","params":{"uri":"windowharbor://guide"}})
            for i,(name,arguments) in enumerate([
                ("remote_snapshot",{"windowId":"w-1","visualFallback":True}),
                ("remote_batch",{"steps":[{"op":"window","action":"focus","windowId":"w-1"}]}),
                ("remote_visual",{"action":"record-start"}),("local_history",{})]):
                msgs.append({"id":i+5,"method":"tools/call","params":{"name":name,"arguments":arguments}})
            replies=subprocess.check_output([exe,flag,"--mcp"],input=b''.join(json.dumps(m).encode()+b'\n' for m in msgs),env=env,timeout=5)
            values=[json.loads(v)["result"] for v in replies.splitlines()]
            assert len(values[1]["tools"])>=16 and values[3]["contents"][0]["text"].startswith("---")
            specs={tool["name"]: tool["inputSchema"] for tool in values[1]["tools"]}
            assert "visualFallback" in specs["remote_snapshot"]["properties"]
            assert len(values)==8 and all(r["isError"] for r in values[4:])
            for args in [["snapshot","w-1","--visual-fallback"],["batch","focus","w-1","press","w-1","ctrl+l","find","w-1","Address"]]:
                run(exe,"--cli",*args,ok=False)
        if rust:
            status=request(ep,ep["token"],{"kind":"session"})["result"]
            assert status["barReady"] and status["uiReady"],status
        assert p.poll() is None
        return {"firstStatusMs":round(ready,2),"cliSessionMs":times,**stats}
    finally:
        if p.poll() is None:
            p.terminate()
            try:p.wait(timeout=5)
            except subprocess.TimeoutExpired:p.kill();p.wait()
        if endpoint and endpoint.startswith("/tmp/windowharbor-") and Path(endpoint).is_socket():
            Path(endpoint).unlink()
with tempfile.TemporaryDirectory(prefix="zoop-test-") as d:
    root=Path(d)
    env={**os.environ,"HOME":d,"CFFIXED_USER_HOME":d,"TMPDIR":d,"CODEX_HOME":d+"/codex","CLAUDE_CONFIG_DIR":d+"/claude"}
    profile=root/"unused"
    flag="--user-data-dir="+str(profile)
    subprocess.run(
        ["npm", "install", "--offline", "--ignore-scripts", "--no-audit", "--no-fund",
         "--prefix", root, "--cache", root / ".npm", tarball],
        env=env, cwd=root, check=True, timeout=30, capture_output=True
    )
    subprocess.run(["ditto","-x","-k",out / "zoop-cli-darwin-arm64.zip",root / "native"],check=True)
    subprocess.run(["npm","install","--offline","--ignore-scripts","--no-audit","--no-fund",
        "--prefix",root/"current","--cache",root/".npm",out/"zoophq-cli-0.7.0.tgz"],
        env=env,cwd=root,check=True,timeout=30,capture_output=True)
    bins=[]
    report={}
    for name,z,app,binary in [("rust",lab,"Zoop.app","zoop"),("electron",old,"Pairkite.app","Pairkite")]:
        subprocess.run(["ditto","-x","-k",z,root],check=True)
        exe=root/app/"Contents/MacOS"/binary
        bins.append(exe)
        report[name]=dict(zipBytes=z.stat().st_size,filesBytes=size(root/app),sha256=hashlib.sha256(z.read_bytes()).hexdigest(),samples=[])
    subprocess.run(["codesign","--verify","--deep","--strict",root/"Zoop.app"],check=True)
    for pkg in [old,base/"Pairkite-Setup-0.6.3-x64.exe"]:
        run(bins[0],"verify-package",base/"pairkite-update.json","0.6.3",pkg)
    bad=root/"tampered.json"
    bad.write_text((base/"pairkite-update.json").read_text().replace("0.6.3","0.6.4"))
    run(bins[0],"verify-package",bad,"0.6.4",old,ok=False)
    fake=root/old.name
    with fake.open("wb") as f:f.truncate(old.stat().st_size)
    run(bins[0],"verify-package",base/"pairkite-update.json","0.6.3",fake,ok=False)
    for target in ["agents","claude","codex"]:
        run(bins[0],"skill","install",target)
        run(bins[0],"skill","install",target)
    # A corrupted, untrusted pending tree must be consumed once and bypassed.
    profile=root/"failed-update"
    flag="--user-data-dir="+str(profile)
    updates=profile/"Updates"
    tree=updates/"9.9.9"
    tree.mkdir(parents=True)
    (tree/"zoop-release.json").write_text('{"payload":"bad","signature":"bad"}')
    abandoned=updates/".fetch-abc123"
    abandoned.mkdir()
    (abandoned/"partial").write_bytes(b"incomplete")
    pending=updates/"pending.json"
    pending.write_text('"9.9.9"')
    pending.chmod(0o600)
    measure(bins[0],bins[1],True)
    assert not abandoned.exists()
    assert not pending.exists() and json.loads((updates/"failed.json").read_text())=="9.9.9"
    assert not (updates/"active.json").exists()
    for i in range(3):
        for idx in ([0,1] if i%2==0 else [1,0]):
            profile=root/f'p-{i}-{idx}'
            profile.mkdir(mode=0o700)
            flag="--user-data-dir="+str(profile)
            result=measure(bins[idx],bins[1-idx],idx==0)
            print(idx,result,flush=True)
            report["electron" if idx else "rust"]["samples"].append(result)
    shutil.rmtree(root/"Zoop.app")
    assert not (root/"Zoop.app").exists() and (root/"Pairkite.app").exists()
    (out/"measurements.json").write_text(json.dumps(report,indent=2)+"\n")
