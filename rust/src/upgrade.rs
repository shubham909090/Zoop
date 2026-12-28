// A release is an immutable, signed tree. The original installation remains
// the launcher and fallback. No package-supplied commands or installer scripts.
use crate::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
const TARGET: &str = if cfg!(windows) {
    "win32-x64"
} else {
    "darwin-arm64"
};
const EXE: &str = if cfg!(windows) {
    "zoop.exe"
} else {
    if cfg!(feature = "distribution") {
        "Pairkite.app/Contents/MacOS/Pairkite"
    } else {
        "Zoop.app/Contents/MacOS/zoop"
    }
};
const PRODUCT: &str = if cfg!(feature = "distribution") {
    "app.windowharbor.desktop"
} else {
    "com.pairkite.zoop.lab"
};
const MANIFEST: &str = "zoop-release.json";
fn key() -> Result<VerifyingKey> {
    let k: V = serde_json::from_str(include_str!("../../src/main/updatePublicKey.json"))?;
    let der = STANDARD.decode(string(&k["pem"]).lines().nth(1).context("Key")?)?;
    Ok(VerifyingKey::from_bytes(der[12..].try_into()?)?)
}
fn version(v: &str) -> Result<semver::Version> {
    let n = semver::Version::parse(v)?;
    // Lab ships numbered previews (0.7.0-dev.7); the public channel never does.
    ensure!(
        (n.pre.is_empty() || !cfg!(feature = "distribution"))
            && n.build.is_empty()
            && n.to_string() == v
    );
    Ok(n)
}
fn authenticate(signed: &V, key: &VerifyingKey) -> Result<V> {
    let payload = string(&signed["payload"]);
    key.verify_strict(
        payload.as_bytes(),
        &Signature::from_slice(&STANDARD.decode(string(&signed["signature"]))?)?,
    )?;
    let body: V = serde_json::from_str(payload)?;
    ensure!(body["product"] == PRODUCT && body["target"] == TARGET && body["schema"] == 1);
    Ok(body)
}
fn verify(root: &Path, key: &VerifyingKey) -> Result<String> {
    ensure!(root.symlink_metadata()?.is_dir());
    let m = root.join(MANIFEST);
    let meta = m.symlink_metadata()?;
    ensure!(meta.is_file() && meta.len() <= 131072);
    let signed: V = serde_json::from_slice(&fs::read(&m)?)?;
    let body = authenticate(&signed, key)?;
    let ver = string(&body["version"]);
    version(ver)?;
    let files = body["files"].as_object().context("Inventory")?;
    ensure!(files.contains_key(EXE) && files.len() <= 512);
    let mut seen = std::collections::HashSet::new();
    let mut dirs = vec![root.to_owned()];
    let mut count = 0;
    let mut total = 0;
    let mut budget = 1024;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir)? {
            budget -= 1;
            ensure!(budget >= 0);
            let entry = entry?;
            let path = entry.path();
            if path == m {
                continue;
            }
            let meta = path.symlink_metadata()?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(meta.file_attributes() & 0x400 == 0);
            }
            if meta.is_dir() {
                dirs.push(path);
                continue;
            }
            ensure!(meta.is_file());
            let name = path
                .strip_prefix(root)?
                .to_str()
                .context("Path")?
                .replace('\\', "/");
            ensure!(seen.insert(name.clone()), "Duplicate inventory entry");
            let row = files.get(&name).context("Unexpected file")?;
            ensure!(row["size"] == meta.len() && meta.len() <= 300_000_000);
            total += meta.len();
            ensure!(total <= 600_000_000);
            let mut hash = Sha256::new();
            ensure!(std::io::copy(&mut fs::File::open(path)?, &mut hash)? == meta.len());
            ensure!(
                hex::encode(hash.finalize()) == row["sha256"],
                "Artifact modified"
            );
            count += 1;
        }
    }
    ensure!(count == files.len());
    Ok(ver.to_owned())
}
fn platform(root: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let app = root.join(EXE.split('/').next().unwrap());
        // Same signer as the running app, so macOS keeps its permissions.
        let running = std::env::current_exe()?
            .ancestors()
            .nth(3)
            .context("App")?
            .to_owned();
        let out = std::process::Command::new("/usr/bin/codesign")
            .args(["-d", "-r-"])
            .arg(&running)
            .output()?;
        let requirement = String::from_utf8(out.stdout)?
            .lines()
            .find_map(|l| l.strip_prefix("designated => "))
            .context("Requirement")?
            .to_owned();
        ensure!(requirement.starts_with(&format!("identifier \"{PRODUCT}\" and anchor apple")));
        ensure!(
            std::process::Command::new("/usr/bin/codesign")
                .args(["--verify", "--deep", "--strict"])
                .arg(format!("-R={requirement}"))
                .arg(&app)
                .status()?
                .success()
        );
        if cfg!(feature = "distribution") {
            ensure!(
                std::process::Command::new("/usr/sbin/spctl")
                    .args(["--assess", "--type", "execute"])
                    .arg(app)
                    .status()?
                    .success()
            );
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let valid = |exe: &Path| -> Result<bool> {
            Ok(std::process::Command::new(windows::powershell()?).creation_flags(0x08000000)
                .args(["-NoLogo","-NoProfile","-NonInteractive","-Command",
                    "if ((Get-AuthenticodeSignature -LiteralPath $env:ZOOP_PACKAGE).Status -ne 'Valid') { exit 1 }"])
                .env("ZOOP_PACKAGE",exe).status()?.success())
        };
        // Never accept an update less trusted than the running app. Unsigned Lab
        // builds rely on the signed inventory alone.
        ensure!(
            (!cfg!(feature = "distribution") && !valid(&std::env::current_exe()?)?)
                || valid(&root.join(EXE))?
        );
    }
    Ok(())
}
fn check(tree: &Path, expected: Option<&str>) -> Result<String> {
    let version = verify(tree, &key()?)?;
    ensure!(expected.is_none_or(|s| s == version));
    platform(tree)?;
    Ok(version)
}
fn root(dir: &Path) -> Result<PathBuf> {
    let updates = dir.join("Updates");
    if !updates.try_exists()? {
        fs::create_dir(&updates)?
    }
    ensure!(updates.symlink_metadata()?.is_dir());
    Ok(updates)
}
fn newer(s: &str) -> bool {
    version(s).is_ok_and(|v| v > semver::Version::parse(VERSION).unwrap())
}
const ROLLED_BACK: &str = "The update couldn’t start. This version will be skipped.";
const OFFLINE: &str = "Custom network. Use an offline update.";
const UNAVAILABLE: &str = "The update service is unavailable. Try again later.";
const INTERRUPTED: &str = "Download interrupted. Check your connection and try again.";

pub fn message(error: &anyhow::Error) -> &'static str {
    for safe in [ROLLED_BACK, OFFLINE, UNAVAILABLE, INTERRUPTED] {
        if error.to_string() == safe {
            return safe;
        }
    }
    if error.is::<reqwest::Error>() {
        return UNAVAILABLE;
    }
    if let Some(e) = error.downcast_ref::<std::io::Error>() {
        match e.kind() {
            std::io::ErrorKind::StorageFull => return "Free some disk space and try again.",
            std::io::ErrorKind::PermissionDenied => return "Zoop can’t write to the update folder.",
            _ => {}
        }
    }
    "Couldn’t verify this update. Your current version is safe."
}

fn eligible(base: &Path, v: &str) -> Result<()> {
    ensure!(newer(v), "Release must be newer than this version.");
    ensure!(
        pointer(base, "failed.json").as_deref() != Some(v),
        ROLLED_BACK
    );
    Ok(())
}

pub fn prepare(
    dir: &Path,
    allow_fetch: bool,
    mut progress: impl FnMut(&str, u64) -> Result<()>,
) -> Result<String> {
    let updates = root(dir)?;
    let incoming = updates.join("incoming");
    if !allow_fetch || !incoming.try_exists()? {
        if let Some(v) = pointer(&updates, "staged.json")
            && eligible(&updates, &v).is_ok()
            && check(&updates.join(&v), Some(&v)).is_ok()
        {
            return Ok(v);
        }
        if !allow_fetch {
            if pointer(&updates, "failed.json").is_some() {
                bail!(ROLLED_BACK);
            }
            bail!("No staged package");
        }
        // Custom network profiles never contact the public service.
        if dir.join("network.json").try_exists()? {
            ensure!(
                fs::read(dir.join("network.json"))
                    .ok()
                    .and_then(|b| serde_json::from_slice::<V>(&b).ok())
                    == Some(json!({})),
                OFFLINE
            );
        }
        progress("", 0)?;
        return download(&updates, &key()?, FEED, platform, progress);
    }
    let v = check(&incoming, None)?;
    eligible(&updates, &v)?;
    let dest = updates.join(&v);
    ensure!(!dest.try_exists()?, "Version already staged");
    fs::rename(&incoming, &dest)?;
    check(&dest, Some(&v))?;
    ipc::save(&updates.join("staged.json"), &json!(v))?;
    Ok(v)
}
pub fn apply(dir: &Path, v: &str) -> Result<()> {
    let base = root(dir)?;
    eligible(&base, v)?;
    ensure!(
        pointer(&base, "staged.json").as_deref() == Some(v),
        "Update selection changed"
    );
    check(&base.join(v), Some(v))?;
    Ok(())
}
pub fn commit(dir: &Path, v: &str) -> Result<()> {
    let base = root(dir)?;
    eligible(&base, v)?;
    ensure!(
        pointer(&base, "staged.json").as_deref() == Some(v),
        "Update selection changed"
    );
    ipc::save(&base.join("pending.json"), &json!(v))
}
pub fn staged(dir: &Path) -> bool {
    pointer(&dir.join("Updates"), "staged.json")
        .as_deref()
        .is_some_and(newer)
}

fn pointer(root: &Path, name: &str) -> Option<String> {
    let v: String = serde_json::from_slice(&ipc::private(&root.join(name)).ok()?).ok()?;
    version(&v).ok()?;
    Some(v)
}
// Scope startup health to the exact spawned PID and its authenticated endpoint.
// A second launch while the profile is in use must never roll back a live app.
fn launch(dir: &Path, tree: &Path, version: &str) -> Result<()> {
    let mut cmd = std::process::Command::new(tree.join(EXE));
    cmd.arg(format!("--user-data-dir={}", dir.display()));
    // An agent cold start, or an automatic install while no window was open,
    // stays hidden after it hands over to the update.
    let quiet = fs::remove_file(dir.join("Updates").join("hidden")).is_ok();
    if quiet || std::env::args().skip(1).any(|a| a == "--background") {
        cmd.arg("--background");
    }
    // Settings saved in other apps must name the installed app, never this versioned copy.
    let exe = std::env::current_exe()?;
    if !cli::updated(&exe) {
        cmd.env(cli::LAUNCHER, exe);
    }
    let child = cmd.spawn()?;
    health(dir, child, version)
}

fn health(dir: &Path, mut child: std::process::Child, version: &str) -> Result<()> {
    let ready = (|| -> Result<()> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(100));
            ensure!(child.try_wait()?.is_none(), "Updated app exited");
            let Ok(bytes) = ipc::private(&dir.join("agent-endpoint.json")) else {
                continue;
            };
            let info: V = serde_json::from_slice(&bytes)?;
            if info["pid"] != child.id() {
                continue;
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let Ok(Ok(state)) = rt.block_on(async {
                tokio::time::timeout(
                    remaining.min(Duration::from_secs(2)),
                    zoop_client::call(dir, json!({"kind":"session"})),
                )
                .await
            }) else {
                continue;
            };
            // A replaced endpoint must never validate the wrong process.
            ensure!(ipc::private(&dir.join("agent-endpoint.json"))? == bytes);
            ensure!(child.try_wait()?.is_none(), "Updated app exited");
            ensure!(state["appVersion"] == version, "Unexpected release version");
            if state["uiReady"] == true && state["barReady"] == true {
                return Ok(());
            }
        }
        bail!("Updated UI unavailable")
    })();
    if ready.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    ready
}
fn select(base: &Path, run: impl FnMut(&str) -> Result<()>) -> Result<bool> {
    select_from(base, VERSION, run)
}

fn select_from(
    base: &Path,
    running: &str,
    mut run: impl FnMut(&str) -> Result<()>,
) -> Result<bool> {
    let current = semver::Version::parse(running)?;
    let above = |v: &str| version(v).is_ok_and(|n| n > current);
    let active = pointer(base, "active.json");
    let previous = pointer(base, "previous.json");
    if let Some(next) = pointer(base, "pending.json") {
        fs::remove_file(base.join("pending.json"))?;
        if above(&next)
            && pointer(base, "failed.json").as_ref() != Some(&next)
            && active
                .as_ref()
                .is_none_or(|v| version(&next).unwrap() > version(v).unwrap())
        {
            if run(&next).is_ok() {
                if let Some(old) = &active
                    && version(old)? >= current
                {
                    ipc::save(&base.join("previous.json"), &json!(old))?;
                }
                ipc::save(&base.join("active.json"), &json!(next))?;
                return Ok(true);
            }
            ipc::save(&base.join("failed.json"), &json!(next))?;
        }
    }
    if let Some(v) = active.filter(|v| above(v)) {
        if run(&v).is_ok() {
            return Ok(true);
        }
        ipc::save(&base.join("failed.json"), &json!(v))?;
        fs::remove_file(base.join("active.json"))?;
        if let Some(previous) = previous
            && above(&previous)
            && version(&previous)? < version(&v)?
            && run(&previous).is_ok()
        {
            ipc::save(&base.join("active.json"), &json!(previous))?;
            return Ok(true);
        }
    }
    Ok(false)
}
/// Each update is a whole copy of the app. Keep the ones still in use and newer than the
/// installed app; remove the rest, and copies that were set aside as damaged.
fn sweep(base: &Path, installed: &str) -> Result<()> {
    let installed = semver::Version::parse(installed)?;
    let mut keep = vec![];
    for name in [
        "active.json",
        "previous.json",
        "pending.json",
        "staged.json",
    ] {
        match pointer(base, name) {
            Some(v) if version(&v)? > installed => keep.push(v),
            Some(_) => {}
            // Never decide on a list that could not be read.
            None => ensure!(!base.join(name).try_exists()?, "Unreadable pointer"),
        }
    }
    for entry in fs::read_dir(base)?.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let damaged = name
            .strip_prefix(".damaged-")
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok());
        let unused = version(name).is_ok()
            && !keep.iter().any(|v| v == name)
            && entry.path().join(MANIFEST).is_file();
        if (damaged || unused) && entry.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}
#[test]
fn old_copies_are_removed() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let base = tmp.path();
    let damaged = format!(".damaged-{}", uuid::Uuid::new_v4());
    let all = [
        "1.0.0", "2.0.0", "2.1.0", "2.2.0", "2.3.0", "incoming", "notes", &damaged,
    ];
    for d in all {
        fs::create_dir(base.join(d))?;
        fs::write(base.join(d).join(MANIFEST), "{}")?;
    }
    fs::create_dir(base.join("1.5.0"))?;
    ipc::save(&base.join("active.json"), &json!("2.2.0"))?;
    ipc::save(&base.join("previous.json"), &json!("2.1.0"))?;
    ipc::save(&base.join("staged.json"), &json!("1.0.0"))?;
    let left = || -> Vec<&str> {
        all.into_iter()
            .chain(["1.5.0"])
            .filter(|d| base.join(d).exists())
            .collect()
    };
    // A pointer that cannot be read stops the cleanup.
    fs::write(base.join("pending.json"), "?")?;
    assert!(sweep(base, "2.0.0").is_err());
    assert_eq!(left().len(), 9);
    fs::remove_file(base.join("pending.json"))?;
    sweep(base, "2.0.0")?;
    // Unknown folders, and ones that are not a release, stay.
    assert_eq!(left(), ["2.1.0", "2.2.0", "incoming", "notes", "1.5.0"]);
    Ok(())
}
pub fn bootstrap(dir: &Path) -> Result<bool> {
    let base = dir.join("Updates");
    if !base.try_exists()?
        // Both sides canonical: Windows adds a \\?\ prefix to only one of them.
        || (std::env::current_exe()?
            .canonicalize()?
            .starts_with(base.canonicalize()?)
            && !base.join("pending.json").exists())
    {
        return Ok(false);
    }
    ensure!(base.symlink_metadata()?.is_dir());
    let gate = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(base.join("launch.lock"))?;
    gate.try_lock().context("Another startup in progress")?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("zoop.lock"))?;
    // Zoop is already running: let the normal start hand over to it (Windows
    // single instance), never fail here.
    if lock.try_lock().is_err() {
        return Ok(false);
    }
    // Both launcher and profile are locked. Only remove abandoned downloads
    // created by tempfile with our exact prefix, never incoming or installed trees.
    for entry in fs::read_dir(&base)?.flatten() {
        let name = entry.file_name();
        if name
            .to_str()
            .and_then(|s| s.strip_prefix(".fetch-"))
            .is_some_and(|suffix| {
                suffix.len() == 6 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            })
            && entry.file_type().is_ok_and(|t| t.is_dir())
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    if !cli::updated(&std::env::current_exe()?) {
        let _ = sweep(&base, VERSION);
    }
    drop(lock);
    select(&base, |v| {
        let tree = base.join(v);
        check(&tree, Some(v))?;
        launch(dir, &tree, v)
    })
}
#[test]
fn signed_inventory_and_rollback() -> Result<()> {
    use ed25519_dalek::{Signer, SigningKey};
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let tree = dir.join("incoming");
    let exe = tree.join(EXE);
    fs::create_dir_all(exe.parent().unwrap())?;
    fs::write(&exe, b"fixture")?;
    let secret = SigningKey::from_bytes(&rand::random());
    let payload = json!({"schema":1,"product":PRODUCT,"version":"9.1.0","target":TARGET,
        "files":{(EXE):{"size":7,"sha256":hex::encode(Sha256::digest(b"fixture"))}}})
    .to_string();
    ipc::save(
        &tree.join(MANIFEST),
        &json!({"payload":payload,"signature":STANDARD.encode(secret.sign(payload.as_bytes()).to_bytes())}),
    )?;
    assert_eq!(verify(&tree, &secret.verifying_key())?, "9.1.0");
    if !cfg!(feature = "distribution") {
        assert!(version("0.7.0-dev.10")? > version("0.7.0-dev.9")?);
        assert!(version("0.7.0")? > version("0.7.0-dev.10")?);
    }
    assert!(version("0.7.0+x").is_err() && version("0.7").is_err());
    assert!(verify(&tree, &key()?).is_err());
    fs::write(&exe, b"changed")?;
    assert!(verify(&tree, &secret.verifying_key()).is_err());
    ipc::save(&dir.join("active.json"), &json!("9.0.0"))?;
    ipc::save(&dir.join("pending.json"), &json!("9.1.0"))?;
    let mut attempts = vec![];
    assert!(select(dir, |v| {
        attempts.push(v.to_owned());
        ensure!(v == "9.0.0");
        Ok(())
    })?);
    assert_eq!(attempts, ["9.1.0", "9.0.0"]);
    assert!(!dir.join("pending.json").exists());
    assert!(!select(dir, |_| bail!("unhealthy"))?);
    assert!(!dir.join("active.json").exists());
    ipc::save(&dir.join("active.json"), &json!("8.1.0"))?;
    ipc::save(&dir.join("pending.json"), &json!("9.0.0"))?;
    // Even an accidentally re-queued broken build must not be started again.
    assert!(select(dir, |v| {
        assert_eq!(v, "8.1.0");
        Ok(())
    })?);
    assert_eq!(message(&eligible(dir, "9.0.0").unwrap_err()), ROLLED_BACK);
    ipc::save(&dir.join("pending.json"), &json!("9.2.0"))?;
    // On the second update Tauri restarts the active binary, not the base launcher.
    assert!(select_from(dir, "8.1.0", |v| {
        assert_eq!(v, "9.2.0");
        Ok(())
    })?);
    assert_eq!(pointer(dir, "active.json").as_deref(), Some("9.2.0"));
    assert_eq!(pointer(dir, "previous.json").as_deref(), Some("8.1.0"));
    assert!(select(dir, |v| {
        ensure!(v == "8.1.0");
        Ok(())
    })?);
    assert_eq!(pointer(dir, "active.json").as_deref(), Some("8.1.0"));
    Ok(())
}

// The Lab channel is deliberately separate from Pairkite's Electron manifests.
const FEED: &str = if cfg!(feature = "distribution") {
    "https://github.com/shubham909090/Zoop/releases/download/zoop-stable"
} else {
    "https://github.com/shubham909090/Zoop/releases/download/zoop-lab"
};
fn safe_relative(name: &str) -> bool {
    name.len() <= 512
        && name.split('/').all(|s| {
            let stem = s.split('.').next().unwrap_or("").to_ascii_uppercase();
            !s.is_empty()
                && !s.ends_with([' ', '.'])
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-. ()+".contains(&b))
                && !matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit())
        })
}
fn download(
    base: &Path,
    key: &VerifyingKey,
    feed: &str,
    trust: fn(&Path) -> Result<()>,
    mut progress: impl FnMut(&str, u64) -> Result<()>,
) -> Result<String> {
    use std::io::{Read, Write};
    // Match the provider already linked by iroh on both cross-compile targets.
    #[expect(
        deprecated,
        reason = "rustls 0.23 marks the ring provider deprecated for lack of PQ support"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();
    let local = cfg!(test) && feed.starts_with("http://127.0.0.1:");
    let client = reqwest::blocking::Client::builder()
        .https_only(!local)
        .no_proxy()
        .user_agent("Zoop-Desktop-Updater")
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(90))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            let url = attempt.url();
            if attempt.previous().len() < 4
                && url.scheme() == "https"
                && url.port().is_none()
                && matches!(
                    url.host_str(),
                    Some(
                        "github.com"
                            | "release-assets.githubusercontent.com"
                            | "objects.githubusercontent.com"
                    )
                )
            {
                attempt.follow()
            } else {
                attempt.stop()
            }
        }))
        .build()?;
    let get = |name: &str| -> Result<reqwest::blocking::Response> {
        let response = client
            .get(format!("{feed}/{name}"))
            .send()
            .context(UNAVAILABLE)?;
        ensure!(response.status() == reqwest::StatusCode::OK, UNAVAILABLE);
        Ok(response)
    };
    let mut bytes = vec![];
    get(&format!("zoop-{TARGET}.json"))?
        .take(131073)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 131072);
    let body = authenticate(&serde_json::from_slice(&bytes)?, key)?;
    let v = string(&body["version"]);
    version(v)?;
    if !newer(v) {
        return Ok(String::new());
    }
    eligible(base, v)?;
    let files = body["files"].as_object().context("Inventory")?;
    ensure!(files.contains_key(EXE) && files.len() <= 512);
    let mut total = 0;
    for (path, row) in files {
        let n = row["size"].as_u64().context("Size")?;
        let digest = string(&row["sha256"]);
        ensure!(
            safe_relative(path)
                && path != MANIFEST
                && n <= 300_000_000
                && digest.len() == 64
                && digest.bytes().all(|c| c.is_ascii_hexdigit())
        );
        total += n;
        ensure!(total <= 600_000_000);
    }
    let mut received = 0u64;
    let mut buffer = vec![0; 65536];
    progress(v, 0)?;
    let temp = tempfile::Builder::new()
        .prefix(".fetch-")
        .tempdir_in(base)?;
    let start = std::time::Instant::now();
    for (path, row) in files {
        ensure!(
            start.elapsed() < Duration::from_secs(300),
            "Download expired"
        );
        let file = temp.path().join(path);
        fs::create_dir_all(file.parent().unwrap())?;
        let mut output = fs::File::create_new(file)?;
        let hash = string(&row["sha256"]);
        let n = row["size"].as_u64().unwrap();
        progress(v, (received * 100 / total.max(1)).min(99))?;
        let stream = get(&format!("zoop-{hash}.bin"))?;
        ensure!(stream.content_length().is_none_or(|s| s == n));
        let mut stream = stream.take(n + 1);
        let mut written = 0u64;
        loop {
            let count = stream.read(&mut buffer).context(INTERRUPTED)?;
            if count == 0 {
                break;
            }
            written += count as u64;
            ensure!(written <= n, "Oversized update");
            received += count as u64;
            progress(v, (received * 100 / total.max(1)).min(99))?;
            output.write_all(&buffer[..count])?;
        }
        ensure!(written == n, INTERRUPTED);
        output.flush()?;
        output.sync_all()?;
        #[cfg(unix)]
        if Path::new(path).parent() == Path::new(EXE).parent() {
            use std::os::unix::fs::PermissionsExt;
            output.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
    }
    fs::write(temp.path().join(MANIFEST), &bytes)?;
    ensure!(verify(temp.path(), key)? == v);
    progress(v, 99)?;
    trust(temp.path())?;
    progress(v, 99)?;
    let dest = base.join(v);
    // A corrupt staged copy must not block every future retry. Never move
    // active, previous, pending, unsigned or unrecognized local directories.
    if dest.try_exists()?
        && pointer(base, "staged.json").as_deref() == Some(v)
        && ["active.json", "previous.json", "pending.json"]
            .iter()
            .all(|n| pointer(base, n).as_deref() != Some(v))
        && dest.symlink_metadata()?.is_dir()
        && fs::read(dest.join(MANIFEST)).is_ok_and(|manifest| manifest == bytes)
        && verify(&dest, key).is_err()
    {
        let damaged = base.join(format!(".damaged-{}", uuid::Uuid::new_v4()));
        fs::rename(&dest, &damaged)?;
        if let Err(error) = fs::rename(temp.path(), &dest) {
            let _ = fs::rename(&damaged, &dest);
            return Err(error.into());
        }
    } else if dest.try_exists()? {
        ensure!(verify(&dest, key)? == v && fs::read(dest.join(MANIFEST))? == bytes);
        trust(&dest)?;
    } else {
        fs::rename(temp.path(), &dest)?
    }
    ipc::save(&base.join("staged.json"), &json!(v))?;
    Ok(v.into())
}

#[test]
fn loopback_feed() -> Result<()> {
    use ed25519_dalek::{Signer, SigningKey};
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let secret = SigningKey::from_bytes(&rand::random());
    let hash = hex::encode(Sha256::digest(b"fixture"));
    for case in [
        "success",
        "repair",
        "corrupt",
        "interrupted",
        "session-started",
        "traversal",
        "wrong-target",
        "wrong-product",
        "untrusted",
        "wrong-key",
        "current",
    ] {
        let tmp = tempfile::tempdir()?;
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let url = format!("http://{}", listener.local_addr()?);
        let mut body = json!({"schema":1,"product":PRODUCT,"target":TARGET,"version":"9.2.0","files":{(EXE):{"size":7,"sha256":hash}}});
        match case {
            "traversal" => body["files"]["../escape"] = body["files"][EXE].clone(),
            "wrong-product" => body["product"] = json!("other"),
            "wrong-target" => body["target"] = json!("other"),
            "current" => body["version"] = json!("0.6.3"),
            _ => {}
        }
        let payload = body.to_string();
        let manifest=json!({"payload":payload,"signature":STANDARD.encode(secret.sign(payload.as_bytes()).to_bytes())}).to_string();
        if case == "repair" {
            let dir = tmp.path().join("9.2.0");
            fs::create_dir_all(dir.join(EXE).parent().unwrap())?;
            fs::write(dir.join(EXE), b"damaged")?;
            fs::write(dir.join(MANIFEST), &manifest)?;
            ipc::save(&tmp.path().join("staged.json"), &json!("9.2.0"))?;
        }
        let parts = match case {
            "wrong-product" | "current" | "traversal" | "wrong-target" | "wrong-key" => {
                vec![manifest]
            }
            "interrupted" => vec![manifest, "fix".into()],
            "corrupt" => vec![manifest, "corrupt".into()],
            _ => vec![manifest, "fixture".into()],
        };
        let server = std::thread::spawn(move || {
            for (i, part) in parts.iter().enumerate() {
                let (mut s, _) = listener.accept().unwrap();
                let mut request = [0; 2048];
                let _n = s.read(&mut request).unwrap();
                let size = if i == 0 { part.len() } else { 7 };
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {size}\r\nConnection: close\r\n\r\n{part}"
                )
                .unwrap()
            }
        });
        let k = if case == "wrong-key" {
            key()?
        } else {
            secret.verifying_key()
        };
        let mut reports = vec![];
        let result = download(
            tmp.path(),
            &k,
            &url,
            if case == "untrusted" {
                |_| bail!("untrusted")
            } else {
                |_| Ok(())
            },
            |v, p| {
                assert_eq!(v, "9.2.0");
                reports.push(p);
                ensure!(case != "session-started" || p == 0, "Paused");
                Ok(())
            },
        );
        server.join().unwrap();
        if matches!(case, "success" | "repair") {
            assert_eq!(fs::read(tmp.path().join("9.2.0").join(EXE))?, b"fixture");
            assert_eq!(result?, "9.2.0");
            assert_eq!(reports.first(), Some(&0));
            assert_eq!(reports.last(), Some(&99));
            assert!(reports.windows(2).all(|w| w[0] <= w[1]));
            assert_eq!(pointer(tmp.path(), "staged.json").as_deref(), Some("9.2.0"));
            assert!(!tmp.path().join("pending.json").exists());
        } else {
            if case == "current" {
                assert_eq!(result?, "")
            } else {
                if case == "interrupted" {
                    assert_eq!(message(result.as_ref().unwrap_err()), INTERRUPTED);
                }
                if case == "session-started" {
                    assert_eq!(result.as_ref().unwrap_err().to_string(), "Paused");
                }
                assert!(result.is_err(), "{case}")
            }
            assert_eq!(fs::read_dir(tmp.path())?.count(), 0)
        }
    }
    Ok(())
}

#[test]
fn offline_network_and_failed_stage_never_fetch() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let updates = root(dir)?;
    ipc::save(&dir.join("network.json"), &json!({"private":true}))?;
    assert_eq!(
        message(&prepare(dir, true, |_, _| panic!("Online check")).unwrap_err()),
        OFFLINE
    );
    ipc::save(&updates.join("staged.json"), &json!("9.1.0"))?;
    ipc::save(&updates.join("failed.json"), &json!("9.1.0"))?;
    assert!(staged(dir));
    assert_eq!(
        message(&prepare(dir, false, |_, _| panic!("Online check")).unwrap_err()),
        ROLLED_BACK
    );
    assert!(commit(dir, "9.1.0").is_err());
    assert!(commit(dir, "9.2.0").is_err());
    assert!(!updates.join("pending.json").exists());
    ipc::save(&updates.join("staged.json"), &json!("0.1.0"))?;
    assert!(!staged(dir));
    Ok(())
}

// The subprocess runs only this test, in a disposable profile. It starts the
// same authenticated endpoint as the app, without a WebView or any OS prompts.
#[test]
fn child_readiness() -> Result<()> {
    let Some(dir) = std::env::var_os("ZOOP_CHILD_TEST_DIR") else {
        return Ok(());
    };
    let dir = PathBuf::from(dir);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let endpoint = ipc::serve_with(dir.clone(), move |req| {
            let attempt = calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;

            async move {
                ensure!(req["kind"] == "session");
                Ok(json!({"appVersion":"9.3.0","barReady":attempt>=2,"uiReady":true}))
            }
        })
        .await?;
        for _ in 0..500 {
            if dir.join("end").exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        drop(endpoint);
        Ok(())
    })
}

#[test]
fn authenticate_real_child_before_promotion() -> Result<()> {
    for expected in ["9.2.0", "9.3.0"] {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let base = root(dir)?;
        ipc::save(&base.join("staged.json"), &json!(expected))?;
        commit(dir, expected)?;
        let promoted = select(&base, |v| {
            let child = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", "upgrade::child_readiness"])
                .env("ZOOP_CHILD_TEST_DIR", dir)
                .stdout(std::process::Stdio::null())
                .spawn()?;
            health(dir, child, v)
        })?;
        if promoted {
            fs::write(dir.join("end"), b"")?;
            for _ in 0..100 {
                if !dir.join("agent-endpoint.json").exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(!dir.join("agent-endpoint.json").exists());
        }
        #[cfg(unix)]
        if !promoted {
            let ep: V = serde_json::from_slice(&ipc::private(&dir.join("agent-endpoint.json"))?)?;
            let path = string(&ep["path"]);
            ensure!(path.starts_with("/tmp/windowharbor-") && path.ends_with(".sock"));
            fs::remove_file(path)?;
        }
        assert_eq!(promoted, expected == "9.3.0");
        let pointer_name = if promoted {
            "active.json"
        } else {
            "failed.json"
        };
        assert_eq!(pointer(&base, pointer_name).as_deref(), Some(expected));
        assert!(!base.join("pending.json").exists());
    }
    Ok(())
}
