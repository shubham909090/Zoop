// File copies allowed by the host's Share files switch. The host only lists,
// reads chunks and writes chunks. The helper drives fetch and send, so a host
// never opens a path it was not asked for, and nothing waits for a prompt.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value as V, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::fs::File;
use std::future::Future;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, UNIX_EPOCH};
use tempfile::NamedTempFile;

pub const CHUNK: u64 = 196608;
pub const LIMIT: u64 = 1 << 30;
/// Still allowed to finish: session, grant and deadline unchanged.
pub type Live = Arc<dyn Fn() -> bool + Send + Sync>;

/// Open while Share files stays on in this session. Dropping it stops copies in flight.
pub struct Gate(Arc<AtomicBool>);
impl Default for Gate {
    fn default() -> Gate {
        Gate(Arc::new(AtomicBool::new(true)))
    }
}
impl Drop for Gate {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst)
    }
}
impl Gate {
    pub fn live(&self) -> Live {
        let open = self.0.clone();
        Arc::new(move || open.load(Ordering::SeqCst))
    }
}

/// Zoop's own settings (pairings, local consent, history) are never copied in or out.
fn guard(p: &Path) -> Result<()> {
    let real = |p: &Path| p.ancestors().find_map(|a| a.canonicalize().ok());
    let Some(path) = real(p) else { return Ok(()) };
    let config = dirs::config_dir();
    let own = crate::profile().ok().into_iter().chain(
        ["Zoop", "Zoop Lab", "Pairkite", "WindowHarbor"]
            .iter()
            .filter_map(|n| config.as_ref().map(|c| c.join(n))),
    );
    for dir in own {
        if dir.exists() && real(&dir).is_some_and(|d| path.starts_with(d)) {
            bail!("Zoop's own settings folder is off limits.");
        }
    }
    Ok(())
}

fn s(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}

/// `~`, `~/x` or an absolute path. Relative paths have no meaning across computers.
pub fn resolve(raw: &str) -> Result<PathBuf> {
    ensure!(
        !raw.trim().is_empty() && raw.len() <= 4096 && !raw.contains('\0'),
        "Give a file path."
    );
    let home = || dirs::home_dir().context("No home folder");
    let p = if raw == "~" {
        home()?
    } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        home()?.join(rest)
    } else {
        PathBuf::from(raw)
    };
    ensure!(
        p.is_absolute(),
        "Use a full path (or one starting with ~/) on that computer."
    );
    Ok(p)
}

/// The last part of a path from either system.
pub fn base_name(raw: &str) -> Result<String> {
    let name = raw
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    valid_name(name)?;
    Ok(name.to_owned())
}

fn valid_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.len() <= 255
            && name != "."
            && name != ".."
            && !name.contains(['/', '\\'])
            && !name.chars().any(char::is_control)
            && !(name.starts_with(".zoop-") && name.ends_with(".part")),
        "Invalid file name."
    );
    Ok(())
}

fn modified(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis() as u64)
}

/// Default folder for copies: Downloads/Zoop, made on first use.
pub fn inbox() -> Result<PathBuf> {
    let dir = dirs::download_dir()
        .context("No Downloads folder")?
        .join("Zoop");
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Where a copy lands: `to` (a folder or a file path), else Downloads/Zoop.
pub fn target(to: Option<&str>, name: &str, replace: bool) -> Result<PathBuf> {
    on("that", to, name, replace)
}
fn on(which: &str, to: Option<&str>, name: &str, replace: bool) -> Result<PathBuf> {
    valid_name(name)?;
    let path = match to {
        None => inbox()?.join(name),
        Some(raw) => {
            let p = resolve(raw)?;
            if p.is_dir() || raw.ends_with(['/', '\\']) {
                p.join(name)
            } else {
                p
            }
        }
    };
    valid_name(
        &path
            .file_name()
            .context("Invalid destination")?
            .to_string_lossy(),
    )?;
    guard(&path)?;
    let parent = path.parent().context("Invalid destination")?;
    ensure!(
        parent.is_dir(),
        "Folder {} does not exist on {which} computer.",
        parent.display()
    );
    match std::fs::symlink_metadata(&path) {
        Ok(m) if m.is_dir() => bail!("{} is a folder.", path.display()),
        Ok(_) if !replace => bail!(
            "{} already exists. Choose another name, or replace it (--replace).",
            path.display()
        ),
        _ => {}
    }
    Ok(path)
}

pub fn list(r: &V) -> Result<V> {
    let dir = match r.get("path") {
        Some(p) => resolve(s(p))?,
        None => dirs::home_dir().context("No home folder")?,
    };
    ensure!(dir.is_dir(), "{} is not a folder.", dir.display());
    guard(&dir)?;
    let mut entries = Vec::new();
    for e in std::fs::read_dir(&dir)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(m) = e.metadata() else { continue };
        let kind = if e.file_type().is_ok_and(|t| t.is_symlink()) {
            "link"
        } else if m.is_dir() {
            "folder"
        } else if m.is_file() {
            "file"
        } else {
            "other"
        };
        let mut item = json!({"name":name,"kind":kind,"modified":modified(&m)});
        if kind == "file" {
            item["size"] = json!(m.len());
        }
        entries.push(item);
    }
    entries.sort_by(|a, b| {
        s(&a["name"])
            .to_lowercase()
            .cmp(&s(&b["name"]).to_lowercase())
    });
    let more = entries.len().saturating_sub(500);
    entries.truncate(500);
    let mut v = json!({"ok":true,"path":dir,"entries":entries});
    if more > 0 {
        v["more"] = json!(more);
    }
    Ok(v)
}

fn hash_file(file: &mut File) -> Result<String> {
    file.seek(SeekFrom::Start(0))?;
    let mut h = Sha256::new();
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn hash_path(path: &Path) -> Result<String> {
    hash_file(&mut File::open(path)?)
}

/// One chunk at `offset`, or at the end the whole file's checksum.
pub fn read(r: &V) -> Result<V> {
    let path = resolve(s(&r["path"]))?;
    let offset = r["offset"].as_u64().context("Invalid offset")?;
    guard(&path)?;
    // Check the type first: opening a pipe would wait for a writer.
    let meta =
        std::fs::metadata(&path).with_context(|| format!("Cannot open {}.", path.display()))?;
    ensure!(meta.is_file(), "{} is not a file.", path.display());
    let mut file = File::open(&path).with_context(|| format!("Cannot open {}.", path.display()))?;
    let m = file.metadata()?;
    ensure!(m.is_file(), "{} is not a file.", path.display());
    let size = m.len();
    ensure!(size <= LIMIT, "Files up to 1 GB.");
    ensure!(
        offset == size || (offset.is_multiple_of(CHUNK) && offset < size),
        "Invalid offset."
    );
    let mut v = json!({"ok":true,"size":size,"modified":modified(&m)});
    if offset == size {
        v["sha256"] = json!(hash_file(&mut file)?);
        v["data"] = json!("");
        return Ok(v);
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut buf = vec![0; (size - offset).min(CHUNK) as usize];
    file.read_exact(&mut buf)?;
    v["data"] = json!(STANDARD.encode(buf));
    Ok(v)
}

/// A file being assembled from chunks that may arrive in any order.
pub struct Part {
    path: PathBuf,
    size: u64,
    pub sha256: String,
    replace: bool,
    file: NamedTempFile,
    got: BTreeSet<u64>,
    updated: Instant,
}
impl Part {
    pub fn new(path: PathBuf, size: u64, sha256: &str, replace: bool) -> Result<Part> {
        let file = tempfile::Builder::new()
            .prefix(".zoop-")
            .suffix(".part")
            .tempfile_in(path.parent().context("Invalid destination")?)?;
        file.as_file().set_len(size)?;
        Ok(Part {
            path,
            size,
            sha256: sha256.into(),
            replace,
            file,
            got: BTreeSet::new(),
            updated: Instant::now(),
        })
    }
    pub fn chunks(&self) -> u64 {
        self.size.div_ceil(CHUNK).max(1)
    }
    /// Writes one chunk. True once every chunk is in.
    pub fn put(&mut self, offset: u64, bytes: &[u8]) -> Result<bool> {
        ensure!(
            offset.is_multiple_of(CHUNK)
                && (offset < self.size || (self.size == 0 && offset == 0))
                && bytes.len() as u64 == (self.size - offset).min(CHUNK),
            "Invalid chunk."
        );
        let f = self.file.as_file_mut();
        f.seek(SeekFrom::Start(offset))?;
        f.write_all(bytes)?;
        self.got.insert(offset);
        self.updated = Instant::now();
        Ok(self.got.len() as u64 == self.chunks())
    }
    /// Checks the whole file, then moves it into place.
    pub fn finish(mut self, live: &Live) -> Result<PathBuf> {
        self.file.as_file_mut().flush()?;
        ensure!(
            hash_file(self.file.as_file_mut())? == self.sha256,
            "The copy did not match the original. Nothing was saved."
        );
        ensure!(live(), "{STOPPED} Nothing was saved.");
        if self.replace {
            self.file.persist(&self.path)?;
        } else {
            self.file
                .persist_noclobber(&self.path)
                .map_err(|_| anyhow::anyhow!("{} already exists.", self.path.display()))?;
        }
        Ok(self.path)
    }
}

/// Files the helper is sending here, by transfer id, and those that are complete.
#[derive(Default)]
pub struct Uploads(HashMap<String, Part>, HashMap<String, (V, Instant)>);

pub fn write(ups: &mut Uploads, r: &V, live: &Live) -> Result<V> {
    // One piece can take minutes over a very slow line.
    ups.0.retain(|_, p| p.updated.elapsed().as_secs() < 600);
    // The sender notices a lost line only after up to ten minutes, and then asks once more.
    ups.1.retain(|_, (_, at)| at.elapsed().as_secs() < 900);
    let id = s(&r["id"]);
    ensure!(uuid::Uuid::parse_str(id).is_ok(), "Invalid transfer id.");
    // The answer to the last piece was lost on the way, and the piece came again.
    if let Some((saved, _)) = ups.1.get(id) {
        return Ok(saved.clone());
    }
    let offset = r["offset"].as_u64().context("Invalid offset")?;
    let bytes = STANDARD.decode(s(&r["data"]))?;
    if !ups.0.contains_key(id) {
        let size = r["size"].as_u64().context("Invalid size")?;
        let sha = s(&r["sha256"]);
        ensure!(size <= LIMIT, "Files up to 1 GB.");
        ensure!(
            sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "Invalid checksum."
        );
        ensure!(
            ups.0.len() < 4,
            "Too many copies at once. Try again shortly."
        );
        let replace = r["replace"] == true;
        let path = target(r.get("path").map(s), s(&r["name"]), replace)?;
        ups.0
            .insert(id.into(), Part::new(path, size, sha, replace)?);
    }
    let part = ups.0.get_mut(id).context("Copy expired")?;
    ensure!(
        r["size"].as_u64() == Some(part.size) && s(&r["sha256"]) == part.sha256,
        "Copy changed. Start again."
    );
    let done = match part.put(offset, &bytes) {
        Ok(d) => d,
        Err(e) => {
            ups.0.remove(id);
            return Err(e);
        }
    };
    if !done {
        return Ok(json!({"ok":true,"received":part.got.len()}));
    }
    let part = ups.0.remove(id).context("Copy expired")?;
    let size = part.size;
    let path = part.finish(live)?;
    let saved = json!({"ok":true,"saved":true,"path":path,"size":size});
    ups.1.insert(id.into(), (saved.clone(), Instant::now()));
    Ok(saved)
}

/// Up to four chunks in flight; hands each reply back with its offset. On a slow line only one, so
/// that other steps get through.
async fn chunks<F, Fut>(
    remote: &F,
    offsets: impl Iterator<Item = u64>,
    request: impl Fn(u64) -> Result<V>,
    live: &Live,
    mut each: impl FnMut(u64, V) -> Result<()>,
) -> Result<()>
where
    F: Fn(V) -> Fut,
    Fut: Future<Output = Result<V>> + Send + 'static,
{
    let mut offsets = offsets.peekable();
    let mut set = tokio::task::JoinSet::new();
    let mut most = 2;
    loop {
        while set.len() < most
            && let Some(off) = offsets.next()
        {
            ensure!(live(), STOPPED);
            let reply = remote(request(off)?);
            set.spawn(async move {
                let sent = Instant::now();
                (off, reply.await, sent.elapsed())
            });
        }
        let Some(done) = set.join_next().await else {
            return Ok(());
        };
        let (off, v, took) = done?;
        most = if took.as_secs() < 2 { 4 } else { 1 };
        each(off, v?)?;
    }
}

/// Fetch or send one file through `remote`, which carries one request to the other computer.
const STOPPED: &str =
    "Copy stopped: Share files was turned off, the session changed or time ran out.";

pub async fn copy<F, Fut>(r: &V, remote: F, live: Live) -> Result<V>
where
    F: Fn(V) -> Fut,
    Fut: Future<Output = Result<V>> + Send + 'static,
{
    let src = s(&r["path"]).to_owned();
    let replace = r["replace"] == true;
    let to = r.get("to").map(|v| s(v).to_owned());
    let started = Instant::now();
    if r["action"] == "fetch" {
        let dest = on("this", to.as_deref(), &base_name(&src)?, replace)?;
        let read = |off: u64| json!({"op":"files","action":"read","path":src,"offset":off});
        let first = remote(read(0)).await?;
        let size = first["size"].as_u64().context("Invalid reply")?;
        ensure!(size <= LIMIT, "Files up to 1 GB.");
        let stamp = (first["size"].clone(), first["modified"].clone());
        let same = |v: &V| {
            ensure!(
                (v["size"].clone(), v["modified"].clone()) == stamp,
                "{src} changed while copying. Nothing was saved."
            );
            Ok(())
        };
        let mut part = Part::new(dest, size, "", replace)?;
        let put = |part: &mut Part, off: u64, v: &V| -> Result<()> {
            same(v)?;
            part.put(off, &STANDARD.decode(s(&v["data"]))?)?;
            Ok(())
        };
        put(&mut part, 0, &first)?;
        let rest = (1..part.chunks()).map(|i| i * CHUNK);
        chunks(
            &remote,
            rest,
            |off| Ok(read(off)),
            &live,
            |off, v| put(&mut part, off, &v),
        )
        .await?;
        let end = remote(read(size)).await?;
        same(&end)?;
        part.sha256 = s(&end["sha256"]).to_owned();
        let sha = part.sha256.clone();
        let path = tokio::task::spawn_blocking(move || part.finish(&live)).await??;
        return Ok(
            json!({"ok":true,"path":path,"from":src,"size":size,"sha256":sha,"ms":started.elapsed().as_millis() as u64}),
        );
    }
    let local = resolve(&src)?;
    let meta = std::fs::metadata(&local).with_context(|| format!("Cannot open {src}."))?;
    ensure!(meta.is_file(), "{src} is not a file.");
    let size = meta.len();
    ensure!(size <= LIMIT, "Files up to 1 GB.");
    let sha = {
        let local = local.clone();
        tokio::task::spawn_blocking(move || hash_path(&local)).await??
    };
    let mut base = json!({"op":"files","action":"write","name":base_name(&src)?,"id":uuid::Uuid::new_v4().to_string(),"size":size,"sha256":sha});
    if let Some(to) = to {
        base["path"] = json!(to);
    }
    if replace {
        base["replace"] = json!(true);
    }
    let write = |off: u64| -> Result<V> {
        let mut f = File::open(&local)?;
        f.seek(SeekFrom::Start(off))?;
        let mut buf = vec![0; (size - off).min(CHUNK) as usize];
        f.read_exact(&mut buf)?;
        let mut v = base.clone();
        v["offset"] = json!(off);
        v["data"] = json!(STANDARD.encode(buf));
        Ok(v)
    };
    let mut saved = V::Null;
    let all = (0..size.div_ceil(CHUNK).max(1)).map(|i| i * CHUNK);
    chunks(&remote, all, write, &live, |_, v| {
        if v["saved"] == true {
            saved = v
        }
        Ok(())
    })
    .await?;
    ensure!(
        saved["saved"] == true,
        "The other computer did not confirm the copy."
    );
    Ok(
        json!({"ok":true,"path":saved["path"],"from":src,"size":size,"sha256":sha,"ms":started.elapsed().as_millis() as u64}),
    )
}

/// macOS asks once per protected folder. Ask while the person is choosing Share files,
/// not later when an agent touches the folder and nobody is watching.
pub fn prime() {
    #[cfg(target_os = "macos")]
    std::thread::spawn(|| {
        for dir in [
            dirs::desktop_dir(),
            dirs::document_dir(),
            dirs::download_dir(),
        ]
        .into_iter()
        .flatten()
        {
            let _ = std::fs::read_dir(dir);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn w(ups: &mut Uploads, r: &V) -> Result<V> {
        write(ups, r, &Gate::default().live())
    }
    #[test]
    fn chunks_in_any_order_and_checked() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let data: Vec<u8> = (0..CHUNK * 2 + 77).map(|i| (i % 251) as u8).collect();
        let sha = hex::encode(Sha256::digest(&data));
        let to = dir.path().to_str().unwrap().to_owned();
        let id = uuid::Uuid::new_v4().to_string();
        let mut ups = Uploads::default();
        let mut last = V::Null;
        for off in [CHUNK * 2, 0, CHUNK] {
            let end = (off + CHUNK).min(data.len() as u64);
            last = w(
                &mut ups,
                &json!({"id":id,"path":to,"name":"r.bin","offset":off,"size":data.len(),"sha256":sha,
                    "data":STANDARD.encode(&data[off as usize..end as usize])}),
            )?;
        }
        assert_eq!(last["saved"], true);
        // Its answer was lost on the way: the same piece once more gets the same answer.
        let piece = STANDARD.encode(&data[CHUNK as usize..][..CHUNK as usize]);
        let lost = json!({"id":id,"path":to,"name":"r.bin","offset":CHUNK,"size":data.len(),"sha256":sha,"data":piece});
        assert_eq!(w(&mut ups, &lost)?, last);
        assert_eq!(std::fs::read(dir.path().join("r.bin"))?, data);
        // Never overwrite without replace; a bad checksum saves nothing.
        let again = json!({"id":uuid::Uuid::new_v4().to_string(),"path":to,"name":"r.bin","offset":0,"size":1,"sha256":sha,"data":"AA=="});
        assert!(w(&mut ups, &again).is_err());
        let mut bad = again.clone();
        bad["name"] = json!("s.bin");
        assert!(w(&mut ups, &bad).is_err());
        assert!(!dir.path().join("s.bin").exists());
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
        // Reads come back in chunks, then the checksum.
        let path = dir.path().join("r.bin");
        let p = path.to_str().unwrap();
        let first = read(&json!({"path":p,"offset":0}))?;
        assert_eq!(STANDARD.decode(s(&first["data"]))?, data[..CHUNK as usize]);
        assert_eq!(read(&json!({"path":p,"offset":data.len()}))?["sha256"], sha);
        assert!(
            read(&json!({"path":p,"offset":5})).is_err()
                && read(&json!({"path":"rel","offset":0})).is_err()
        );
        let listed = list(&json!({"path":to}))?;
        assert_eq!(listed["entries"][0]["size"], data.len());
        Ok(())
    }
    /// The other computer, minus the wire: its chunk reads and writes run in-process.
    fn host(
        ups: std::sync::Arc<std::sync::Mutex<Uploads>>,
    ) -> impl Fn(V) -> std::pin::Pin<Box<dyn Future<Output = Result<V>> + Send>> {
        move |req: V| {
            let ups = ups.clone();
            Box::pin(async move {
                match s(&req["action"]) {
                    "read" => read(&req),
                    _ => w(&mut ups.lock().unwrap(), &req),
                }
            })
        }
    }
    #[tokio::test(flavor = "multi_thread")]
    async fn fetch_and_send_whole_files() -> Result<()> {
        let (there, here) = (tempfile::tempdir()?, tempfile::tempdir()?);
        let data: Vec<u8> = (0..CHUNK * 5 + 3).map(|i| (i * 7 % 256) as u8).collect();
        let src = there.path().join("results.csv");
        std::fs::write(&src, &data)?;
        let remote = host(Default::default());
        let (src_s, here_s) = (src.to_str().unwrap(), here.path().to_str().unwrap());
        let got = copy(
            &json!({"action":"fetch","path":src_s,"to":here_s}),
            &remote,
            Gate::default().live(),
        )
        .await?;
        assert_eq!(std::fs::read(here.path().join("results.csv"))?, data);
        assert_eq!(got["sha256"], hex::encode(Sha256::digest(&data)));
        // Never overwrite unless asked; replace swaps it whole.
        assert!(
            copy(
                &json!({"action":"fetch","path":src_s,"to":here_s}),
                &remote,
                Gate::default().live()
            )
            .await
            .is_err()
        );
        std::fs::write(&src, b"new")?;
        copy(
            &json!({"action":"fetch","path":src_s,"to":here_s,"replace":true}),
            &remote,
            Gate::default().live(),
        )
        .await?;
        assert_eq!(std::fs::read(here.path().join("results.csv"))?, b"new");
        // Send back under a new name, then an empty file.
        let back = there.path().join("copy.csv");
        let sent = copy(&json!({"action":"send","path":here.path().join("results.csv").to_str().unwrap(),"to":back.to_str().unwrap()}), &remote, Gate::default().live()).await?;
        assert_eq!(sent["path"], json!(back));
        assert_eq!(std::fs::read(&back)?, b"new");
        let empty = here.path().join("empty.txt");
        std::fs::write(&empty, b"")?;
        copy(&json!({"action":"send","path":empty.to_str().unwrap(),"to":there.path().to_str().unwrap()}), &remote, Gate::default().live()).await?;
        assert_eq!(std::fs::read(there.path().join("empty.txt"))?, b"");
        // Turning Share files off stops the copy before anything is saved.
        let gate = Gate::default();
        let live = gate.live();
        drop(gate);
        let stopped = copy(&json!({"action":"fetch","path":src_s,"to":here.path().join("late.csv").to_str().unwrap()}), &remote, live).await;
        assert!(stopped.is_err() && !here.path().join("late.csv").exists());
        // Zoop's own settings and its temporary pieces are off limits.
        let prof = crate::profile()?;
        std::fs::create_dir_all(&prof)?;
        assert!(
            target(
                Some(prof.join("preferences.json").to_str().unwrap()),
                "x",
                true
            )
            .is_err()
        );
        assert!(
            read(&json!({"path":prof.join("preferences.json").to_str().unwrap(),"offset":0}))
                .is_err()
        );
        assert!(
            target(
                Some(there.path().join(".zoop-abc.part").to_str().unwrap()),
                "x",
                true
            )
            .is_err()
        );
        // No leftover partial files on either side.
        for d in [&there, &here] {
            assert!(
                std::fs::read_dir(d.path())?
                    .flatten()
                    .all(|e| !e.file_name().to_string_lossy().ends_with(".part"))
            );
        }
        Ok(())
    }
    #[test]
    fn names_from_either_system() {
        assert_eq!(base_name("C:\\Users\\a\\out.csv").unwrap(), "out.csv");
        assert_eq!(base_name("/tmp/results/").unwrap(), "results");
        assert!(base_name("/").is_err());
    }
}
