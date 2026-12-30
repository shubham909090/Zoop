use crate::*;
use std::io::Write;
#[derive(Default)]
pub struct History {
    current: Option<V>,
    share: Option<(String, u64)>,
}
fn root() -> Result<PathBuf> {
    let path = profile()?.join("History-v1");
    if !path.try_exists()? {
        fs::create_dir(&path)?
    }
    ensure!(path.symlink_metadata()?.is_dir());
    Ok(path)
}
fn dir(id: &str) -> Result<PathBuf> {
    ensure!(uuid::Uuid::parse_str(id)?.to_string() == id);
    let path = root()?.join(id);
    ensure!(path.symlink_metadata()?.is_dir());
    Ok(path)
}
fn cli_archive() -> Option<PathBuf> {
    let mut path = dirs::config_dir()?;
    for part in ["Zoop CLI", "peer", "history"] {
        path.push(part);
        if !path.symlink_metadata().ok()?.is_dir() {
            return None;
        }
    }
    Some(path)
}
fn media_files(path: &Path) -> Result<Vec<V>> {
    let mut media = vec![];
    for f in fs::read_dir(path)?.flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if let Some(id) = name.strip_prefix("Pairkite-").and_then(|v| {
            v.strip_suffix(".jpg")
                .or_else(|| v.strip_suffix(".mp4"))
                .or_else(|| v.strip_suffix(".webm"))
        }) && uuid::Uuid::parse_str(id).is_ok_and(|u| u.to_string() == id)
            && let Ok(meta) = f.path().symlink_metadata()
            && meta.is_file()
        {
            let at = meta
                .modified()?
                .duration_since(std::time::UNIX_EPOCH)?
                .as_millis();
            media.push(json!({"name":name,"at":at,"path":f.path(),"bytes":meta.len()}));
        }
    }
    Ok(media)
}
fn header(id: &str) -> Result<V> {
    let p = dir(id)?.join("session.json");
    ensure!(p.symlink_metadata()?.is_file());
    let mut s: V = serde_json::from_slice(&fs::read(p)?)?;
    ensure!(s["id"] == id && s["name"].is_string() && s["started"].is_number());
    if string(&s["device"]).is_empty() {
        s["device"] = json!(id);
    }
    s["interrupted"] = json!(s["ended"].is_null());
    Ok(s)
}
// Called only after acquiring the exclusive profile lock. Do not follow
// links, remove arbitrary temporary files, or touch exports outside History.
pub fn recover_transfers() -> Result<()> {
    let partial = regex::Regex::new(r"^\.zoop-transfer-[A-Za-z0-9]{24}\.part$")?;
    for entry in fs::read_dir(root()?)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() || header(&entry.file_name().to_string_lossy()).is_err() {
            continue;
        }
        for f in fs::read_dir(entry.path())? {
            let f = f?;
            if f.file_type()?.is_file() && partial.is_match(&f.file_name().to_string_lossy()) {
                fs::remove_file(f.path())?;
            }
        }
    }
    Ok(())
}
impl History {
    pub fn media(&self) -> Result<PathBuf> {
        dir(string(
            &self.current.as_ref().context("History unavailable")?["id"],
        ))
    }
    pub fn open(&self) -> bool {
        self.current.is_some()
    }
    pub fn begin(&mut self, name: &str, device: Option<&str>) -> Result<()> {
        self.end()?;
        let id = uuid::Uuid::new_v4().to_string();
        let path = root()?.join(&id);
        fs::create_dir(&path)?;
        let v = json!({"id":id,"name":name,"device":device.unwrap_or(&id),"started":now()});
        ipc::save(&path.join("session.json"), &v)?;
        self.current = Some(v);
        Ok(())
    }
    pub fn end(&mut self) -> Result<()> {
        if let Some(mut v) = self.current.take() {
            v["ended"] = json!(now());
            ipc::save(&dir(string(&v["id"]))?.join("session.json"), &v)?
        }
        Ok(())
    }
    pub fn log(&self, op: &str, ok: bool, marker: V) -> Result<()> {
        self.entry(op, if ok { "done" } else { "failed" }, marker, None)
    }
    pub fn activity(&self, r: &V, result: &Result<V>, ms: u64, marker: V) -> Result<()> {
        let name = string(&r["agent"]);
        let attributed = |op: &str| {
            if name.is_empty() {
                op.to_owned()
            } else {
                format!("{name} · {op}")
            }
        };
        let outcome = if result.as_ref().is_ok_and(|v| v["ok"] != false) {
            "done"
        } else {
            "failed"
        };
        if r["op"] != "batch" {
            return self.entry(&attributed(string(&r["op"])), outcome, marker, Some(ms));
        }
        let failed = result.as_ref().err().and_then(|e| {
            e.to_string()
                .strip_prefix("Step ")?
                .split_whitespace()
                .next()?
                .parse::<usize>()
                .ok()
        });
        let Some(steps) = r["steps"]
            .as_array()
            .filter(|s| !s.is_empty() && s.len() <= 12)
        else {
            return self.entry(&attributed("batch"), outcome, marker, Some(ms));
        };
        self.entry(&attributed("batch"), outcome, marker.clone(), Some(ms))?;
        let timing = match result {
            Ok(reply) => Some(reply),
            Err(e) => e.downcast_ref::<engine::BatchFailure>().map(|e| &e.timing),
        };
        for (i, s) in steps.iter().enumerate() {
            let n = i + 1;
            let row = timing.map(|v| &v["results"][i]);
            let state = match failed {
                Some(j) if j < n => "skipped",
                Some(j) if j == n && row.is_some_and(|v| v["uncertain"] == true) => "unknown",
                Some(j) if j == n => "failed",
                Some(_) => "done",
                None if row.is_none_or(|v| v["delivery"] == "unknown" || v["ok"] != true) => {
                    "unknown"
                }
                _ => "done",
            };
            let elapsed = row
                .and_then(|v| v["elapsedMs"].as_u64())
                .filter(|v| *v <= 900000);
            let mut point = marker.clone();
            if state == "skipped" {
                point = V::Null
            } else if let Some(end) = point["offsetMs"].as_u64()
                && let Some(reply) = timing
                && let (Some(total), Some(pos)) = (
                    reply["hostMs"].as_u64(),
                    reply["results"][i]["completedMs"].as_u64(),
                )
                && pos <= total
                && total <= ms + 5
            {
                point["offsetMs"] = json!(end.saturating_sub(total - pos))
            }
            let label = match string(&s["op"]) {
                op @ ("control" | "click" | "rightClick" | "scroll" | "setValue" | "press"
                | "window" | "windows" | "snapshot") => op,
                _ => "invalid",
            };
            self.entry(&attributed(&format!("{n}. {label}")), state, point, elapsed)?;
        }
        Ok(())
    }
    fn entry(&self, op: &str, outcome: &str, marker: V, elapsed: Option<u64>) -> Result<()> {
        if let Some(v) = &self.current {
            let path = dir(string(&v["id"]))?.join("activity.jsonl");
            let mut opts = fs::OpenOptions::new();
            opts.create(true).append(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
            }
            if path.try_exists()? {
                ensure!(path.symlink_metadata()?.is_file())
            }
            writeln!(
                opts.open(path)?,
                "{}",
                json!({"at":now(),"marker":marker,"outcome":outcome,"elapsedMs":elapsed,"text":if outcome=="done"{op.to_owned()}else{format!("{outcome} · {op}")}})
            )?
        }
        Ok(())
    }
    pub fn revoke(&mut self) {
        self.share = None
    }
    pub fn agent(&self, offset: u64) -> Result<V> {
        let (id, until) = self
            .share
            .as_ref()
            .context("Choose a past session in History and enable Share with agent")?;
        ensure!(now() < *until, "History approval expired");
        self.read(id, offset)
    }
    fn read(&self, id: &str, offset: u64) -> Result<V> {
        let s = header(id)?;
        let path = dir(id)?;
        let f = path.join("activity.jsonl");
        let mut entries = vec![];
        if f.try_exists()? {
            ensure!(f.symlink_metadata()?.is_file() && f.metadata()?.len() <= 16 * 1024 * 1024);
            entries = fs::read_to_string(f)?
                .lines()
                .filter_map(|line| serde_json::from_str::<V>(line).ok())
                .collect()
        }
        let mut media = media_files(&path)?;
        // Only finalized movies in this session may back a seek link.
        let videos: HashMap<_, _> = media
            .iter()
            .filter_map(|m| {
                let file = string(&m["name"]);
                Some((
                    file.strip_suffix(".mp4")
                        .or_else(|| file.strip_suffix(".webm"))?,
                    file,
                ))
            })
            .collect();
        for row in entries.iter_mut().filter_map(V::as_object_mut) {
            row.remove("playback");
            if let Some(name) = row.get("video").and_then(V::as_str)
                && videos
                    .get(name.split('.').next().unwrap_or_default())
                    .copied()
                    != Some(name)
            {
                row.remove("video");
            }
            if let Some(marker) = row.remove("marker")
                && let Some(file) = videos.get(string(&marker["base"]))
                && let Some(ms) = marker["offsetMs"].as_u64().filter(|n| *n <= 3_610_000)
            {
                row.insert("playback".into(), json!({"file":file,"offsetMs":ms}));
            }
        }
        for rows in [&mut entries, &mut media] {
            rows.sort_by_key(|r| r["at"].as_u64())
        }
        let shared = self
            .share
            .as_ref()
            .filter(|(k, t)| k == id && *t > now())
            .map_or(0, |s| s.1);
        let next = offset.saturating_add(100);
        let more = next < entries.len().max(media.len()) as u64;
        let page = |rows: Vec<V>| {
            rows.into_iter()
                .skip(offset as usize)
                .take(100)
                .collect::<Vec<_>>()
        };
        Ok(
            json!({"session":s,"entries":page(entries),"media":page(media),"next":more.then_some(next),"sharedUntil":shared}),
        )
    }
    pub fn handle(&mut self, ch: &str, a: &V) -> Result<V> {
        let current = self.current.as_ref().map(|v| string(&v["id"]));
        if ch == "history:folder" {
            let path = match &a[0] {
                V::Null => root()?,
                V::String(id) if id == "cli" => cli_archive().context("CLI archive unavailable")?,
                V::String(id) => {
                    ensure!(Some(id.as_str()) != current, "Finish the session first");
                    header(id)?;
                    dir(id)?
                }
                _ => bail!("Invalid folder"),
            };
            #[cfg(unix)]
            std::process::Command::new("/usr/bin/open")
                .arg(path)
                .spawn()?;
            #[cfg(windows)]
            windows::open(&path.to_string_lossy(), "")?;
            return Ok(V::Null);
        }
        if matches!(ch, "history:list" | "history:library") {
            let mut rows = vec![];
            for entry in fs::read_dir(root()?)?.flatten() {
                let id = entry.file_name().to_string_lossy().into_owned();
                if Some(id.as_str()) != current
                    && let Ok(v) = header(&id)
                {
                    rows.push(v)
                }
            }
            rows.sort_by_key(|r| std::cmp::Reverse(r["started"].as_u64()));
            if ch == "history:library" {
                for visit in &mut rows {
                    let mut media = media_files(&dir(string(&visit["id"]))?)?;
                    visit["bytes"] = json!(
                        media
                            .iter()
                            .filter_map(|m| m["bytes"].as_u64())
                            .sum::<u64>()
                    );
                    media.retain(|m| !string(&m["name"]).ends_with(".jpg"));
                    for movie in &mut media {
                        if let Some(fields) = movie.as_object_mut() {
                            fields.remove("path");
                        }
                    }
                    media.sort_by_key(|m| std::cmp::Reverse(m["at"].as_u64()));
                    visit["videos"] = json!(media);
                }
                return Ok(json!({"visits":rows,"cli":cli_archive().is_some()}));
            }
            return Ok(json!(rows));
        }
        let id = string(&a[0]);
        ensure!(Some(id) != current, "Finish the session first");
        header(id)?;
        match ch {
            "history:allow" => {
                self.share = (a[1] == true).then(|| (id.into(), now() + 1800000));
                self.read(id, 0)
            }
            "history:read" => self.read(id, a[1].as_u64().unwrap_or(0)),
            "history:clear" => {
                if self.share.as_ref().is_some_and(|(shared, _)| shared == id) {
                    self.revoke();
                }
                let trash = root()?.join(format!("deleting-{id}"));
                fs::rename(dir(id)?, &trash)?;
                fs::remove_dir_all(trash)?;
                Ok(V::Null)
            }
            "history:open" | "history:reveal" | "history:play" | "history:deleteRecording" => {
                let name = string(&a[1]);
                let ext = if name.ends_with(".jpg") {
                    ".jpg"
                } else if name.ends_with(".mp4") {
                    ".mp4"
                } else {
                    ".webm"
                };
                let media = name
                    .strip_prefix("Pairkite-")
                    .and_then(|v| v.strip_suffix(ext))
                    .context("Invalid media")?;
                ensure!(uuid::Uuid::parse_str(media)?.to_string() == media);
                let path = dir(id)?.join(name);
                ensure!(path.symlink_metadata()?.is_file());
                if ch == "history:deleteRecording" {
                    ensure!(matches!(ext, ".webm" | ".mp4"), "Invalid recording");
                    fs::remove_file(path)?;
                    return Ok(V::Null);
                }
                if ch == "history:play" {
                    use base64::{Engine, engine::general_purpose::STANDARD};
                    use std::io::{Read, Seek, SeekFrom};
                    let mut file = fs::File::open(path)?;
                    let offset = a[2].as_u64().context("Missing offset")?;
                    ensure!(
                        matches!(ext, ".webm" | ".mp4")
                            && file.metadata()?.len() <= 512 * 1024 * 1024
                            && offset <= file.metadata()?.len()
                    );
                    file.seek(SeekFrom::Start(offset))?;
                    let mut data = vec![];
                    file.take(512 * 1024).read_to_end(&mut data)?;
                    return Ok(json!(STANDARD.encode(data)));
                }
                #[cfg(unix)]
                {
                    let mut cmd = std::process::Command::new("/usr/bin/open");
                    if ch == "history:reveal" {
                        cmd.arg("-R");
                    }
                    cmd.arg(path).spawn()?;
                }
                #[cfg(windows)]
                {
                    let mut cmd = std::process::Command::new("explorer.exe");
                    if ch == "history:reveal" {
                        cmd.arg("/select,");
                    }
                    cmd.arg(path).spawn()?;
                }
                Ok(json!(""))
            }
            _ => bail!("Unknown history action"),
        }
    }
}
#[test]
fn paired_sessions() -> Result<()> {
    let mut h = History::default();
    let mut ids = vec![];
    for device in [Some("a"), Some("a"), Some("b"), None, None] {
        h.begin("Same name", device)?;
        let request = json!({"op":"batch","agent":"editor","steps":[{"op":"click"},{"op":"setValue","text":"private"},{"op":"snapshot"}]});
        h.activity(
            &request,
            &Err(anyhow!("Step 2 failed after 1 completed. password")),
            91,
            V::Null,
        )?;
        ids.push(h.current.as_ref().unwrap()["id"].clone());
        h.end()?;
    }
    let rows = h.handle("history:list", &json!([]))?;
    assert_eq!(
        rows.as_array()
            .unwrap()
            .iter()
            .filter(|r| r["device"] == "a")
            .count(),
        2
    );
    for i in [3, 4] {
        assert_eq!(header(string(&ids[i]))?["device"], ids[i]);
    }
    h.handle("history:allow", &json!([ids[1], true]))?;
    let page = h.agent(0)?;
    assert!(!page.to_string().contains("password") && !page.to_string().contains("private"));
    assert_eq!(page["entries"][0]["elapsedMs"], 91);
    for (i, k) in ["failed", "done", "failed", "skipped"].iter().enumerate() {
        assert_eq!(page["entries"][i]["outcome"], *k);
        assert!(string(&page["entries"][i]["text"]).contains("editor · "));
    }
    h.handle("history:clear", &json!([ids[0]]))?;
    assert!(h.read(string(&ids[0]), 0).is_err());
    assert!(h.agent(0).is_ok());
    h.handle("history:clear", &json!([ids[1]]))?;
    assert!(h.agent(0).is_err());
    Ok(())
}

#[test]
fn recording_library() -> Result<()> {
    let mut h = History::default();
    h.begin("Laptop", Some("work"))?;
    let folder = h.media()?;
    let id = h.current.as_ref().unwrap()["id"].clone();
    for ext in ["mp4", "webm", "jpg", "webm.part"] {
        fs::write(
            folder.join(format!("Pairkite-{}.{ext}", uuid::Uuid::new_v4())),
            b"demo",
        )?;
    }
    assert!(h.handle("history:folder", &json!([id])).is_err());
    assert!(h.handle("history:folder", &json!(["../"])).is_err());
    assert_eq!(
        h.handle("history:library", &json!([]))?["visits"],
        json!([])
    );
    h.end()?;
    let library = h.handle("history:library", &json!([]))?;
    let visit = &library["visits"][0];
    assert_eq!(visit["bytes"], 12);
    let movies = visit["videos"].as_array().unwrap();
    assert_eq!(movies.len(), 2);
    assert!(
        movies
            .iter()
            .all(|v| v.get("path").is_none() && v["bytes"] == 4)
    );
    h.handle("history:clear", &json!([id]))?;
    assert!(!folder.exists());
    assert_eq!(
        h.handle("history:library", &json!([]))?["visits"],
        json!([])
    );
    Ok(())
}

#[test]
fn delete_just_one_video() -> Result<()> {
    let mut h = History::default();
    h.begin("Desk", None)?;
    let folder = h.media()?;
    let id = h.current.as_ref().unwrap()["id"].clone();
    let base = format!("Pairkite-{}", uuid::Uuid::new_v4());
    let movie = format!("{base}.mp4");
    let other = format!("Pairkite-{}.webm", uuid::Uuid::new_v4());
    let photo = format!("Pairkite-{}.jpg", uuid::Uuid::new_v4());
    for file in [&movie, &other, &photo] {
        fs::write(folder.join(file), b"fixture")?;
    }
    h.log("click", true, json!({"base":base,"offsetMs":120}))?;
    let delete = "history:deleteRecording";
    assert!(h.handle(delete, &json!([id, movie])).is_err());
    h.end()?;
    h.handle("history:allow", &json!([id, true]))?;
    let before = h.agent(0)?;
    assert_eq!(before["entries"][0]["playback"]["file"], movie);
    for bad in [
        photo.clone(),
        "session.json".into(),
        format!("../{movie}"),
        format!("{movie}.part"),
    ] {
        assert!(h.handle(delete, &json!([id, bad])).is_err());
    }
    h.handle(delete, &json!([id, movie]))?;
    assert!(!folder.join(&movie).exists());
    assert!(folder.join(&photo).exists() && folder.join(&other).exists());
    let after = h.agent(0)?;
    assert_eq!(after["sharedUntil"], before["sharedUntil"]);
    assert_eq!(after["entries"][0]["text"], "click");
    assert!(after["entries"][0].get("playback").is_none());
    assert_eq!(after["media"].as_array().unwrap().len(), 2);
    h.handle(delete, &json!([id, other]))?;
    let library = h.handle("history:library", &json!([]))?;
    assert_eq!(library["visits"][0]["videos"], json!([]));
    assert_eq!(library["visits"][0]["bytes"], 7);
    Ok(())
}
