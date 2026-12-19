"""Inspect both packages on macOS. Requires 7zz and a local 0.6.3 directory."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

if not __debug__:
    raise SystemExit("Run with assertions enabled")
base = Path(sys.argv[1]).resolve()
out = Path("release/zoop-lab").resolve()
seven = os.getenv("SEVENZIP", "7zz")
installer = out / "Zoop-Lab-Setup-x64.exe"
dmg = out / "Zoop-Lab-arm64.dmg"


def run(*args):
    return subprocess.check_output(args, timeout=90, stderr=subprocess.STDOUT).decode()


def info(file):
    with file.open("rb") as f:
        digest = hashlib.file_digest(f, "sha256").hexdigest()
    return dict(bytes=file.stat().st_size, sha256=digest)


def total(directory):
    return sum(p.stat().st_size for p in directory.rglob("*") if p.is_file() and not p.is_symlink())


with tempfile.TemporaryDirectory(prefix="zoop-check-") as name:
    root = Path(name)
    mount = root / "image"
    mount.mkdir()
    run("hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", mount, dmg)
    try:
        app = mount / "Zoop Lab.app"
        run("codesign", "--verify", "--deep", "--strict", app)
        run("ditto", app, root / app.name)
        assert total(app) == total(root / app.name)
    finally:
        run("hdiutil", "detach", mount)

    exe = root / app.name / "Contents/MacOS/zoop"
    assert run(exe, "--version").strip() == "0.7.0-dev.6"
    old = root / "copy"
    migrated = root / "imported"
    sid = "11111111-1111-4111-8111-111111111111"
    history = Path("History-v1") / sid
    (old / history).mkdir(parents=True)
    (old / history / "session.json").write_text(json.dumps(dict(id=sid, name="Fixture", started=1, ended=2)))
    (old / history / "activity.jsonl").write_text('{"at":1,"text":"snapshot"}\n')
    (old / "network.json").write_text("{}")
    (old / "devices.bin").write_text("opaque")
    run(exe, "import-backup", old, migrated)
    for file in ["network.json", history / "session.json", history / "activity.jsonl"]:
        assert info(old / file) == info(migrated / file)
    assert (old / "devices.bin").is_file() and not (migrated / "devices.bin").exists()
    assert subprocess.run([exe, "import-backup", old, migrated], capture_output=True).returncode != 0

    run(seven, "t", installer)
    extracted = root / "windows"
    run(seven, "x", "-o" + str(extracted), installer)
    for tree, target in [(extracted, "win32-x64"), (root / "mac-release", "darwin-arm64")]:
        if target == "darwin-arm64":
            tree.mkdir()
            run("ditto", "-x", "-k", out / "Zoop-Lab-arm64.zip", tree)
        def inventory():
            return subprocess.check_output(["node", "rust/release-inventory.mjs", tree, target, "1.0.0"])
        payload = inventory()
        assert inventory() == payload
        feed = root / target
        command = ["node","rust/prepare-feed.mjs",tree,target,"1.0.0"]
        run(*command,feed)
        assert (feed/"inventory.payload").read_bytes()==payload
        assert not list(feed.glob("*.json"))
        bad = root / "invalid-signature"
        bad.write_text("YWJj")
        assert subprocess.run([*command,root/"invalid","--signature-file="+str(bad)],capture_output=True).returncode!=0
        assert not (root/"invalid").exists()
        for name, entry in json.loads(payload)["files"].items():
            assert entry["sha256"] == info(tree / name)["sha256"]
            assert info(feed / ("zoop-"+entry["sha256"]+".bin"))["sha256"] == entry["sha256"]
            assert entry["size"] == (tree / name).stat().st_size
    files = {}
    for file in ["cli/zoop.exe", "zoop.exe", "PairkitePoint.exe", "agent-desktop-win32-x64.exe", "WebView2Loader.dll",
                 "RUST-NOTICES.txt", "LICENSE", "THIRD_PARTY_NOTICES.md", "SKILL.md"]:
        files[file] = info(extracted / file)
    for file in ["cli/zoop.exe", "PairkitePoint.exe", "zoop.exe", "agent-desktop-win32-x64.exe", "WebView2Loader.dll"]:
        assert "x86-64" in run("file", extracted / file)
    for target, suffix, packaged in [
            ("win32-x64", ".exe", extracted / "cli/zoop.exe"),
            ("darwin-arm64", "", root / "mac-release/Zoop Lab.app/Contents/MacOS/zoop-cli")]:
        directory=root / ("clients-"+target)
        run("ditto","-x","-k",out / ("zoop-cli-"+target+".zip"),directory)
        for alias in ["zoop","pairkite","windowharbor"]:
            assert info(directory / (alias+suffix)) == info(packaged)
        for notice in ["CLIENTS.md","RUST-NOTICES.txt","SKILL.md","LICENSE","THIRD_PARTY_NOTICES.md"]:
            assert (directory / notice).stat().st_size
    print("Console archives, all aliases and bundled client bytes match on both targets")
    assert files["PairkitePoint.exe"] == info(Path("rust/bin/PairkitePoint.exe"))
    assert files["agent-desktop-win32-x64.exe"] == info(Path("rust/bin/agent-desktop-win32-x64.exe"))
    electron = base / "Pairkite-Setup-0.6.3-x64.exe"
    assert info(electron)["sha256"] == "acbabb3fe680dfd3963923cec64c4793bc3fbd6c014bae6eda820a39b3392390"
    run(seven, "e", "-o" + str(root), electron, "$PLUGINSDIR/app-64.7z")
    run(seven, "x", "-o" + str(root / "old"), root / "app-64.7z")
    report = {
        "electron": {"dmg": info(base / "Pairkite-0.6.3-arm64.dmg"), "nsis": info(electron),
                     "windowsArchiveFilesBytes": total(root / "old")},
        "rust": {"dmg": info(dmg), "nsis": info(installer),
                 "windowsArchiveFilesBytes": sum(v["bytes"] for v in files.values()),
                 "windowsFiles": files},
        "scope": "Archive file sizes exclude generated uninstallers and system runtimes. Windows binaries were not run.",
    }
    (out / "artifacts.json").write_text(json.dumps(report, indent=2) + "\n")
    print("Mac image copy, signature, import, Windows package contents passed")
