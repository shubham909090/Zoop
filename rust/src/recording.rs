use crate::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::io::Write;
use tempfile::NamedTempFile;
fn tick() -> u64 {
    static ORIGIN: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    ORIGIN
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
}
const WEBM: &[u8] = &[0x1a, 0x45, 0xdf, 0xa3];
const PHOTO: &[u8] = &[0xff, 0xd8, 0xff];
fn video_extension(header: &[u8]) -> Result<&'static str> {
    if header.starts_with(WEBM) {
        return Ok("webm");
    }
    ensure!(
        header.len() >= 16
            && (16..=header.len())
                .contains(&(u32::from_be_bytes(header[..4].try_into()?) as usize))
            && &header[4..8] == b"ftyp"
            && (matches!(&header[8..12], b"isom" | b"mp41" | b"mp42" | b"avc1")
                || (&header[8..11] == b"iso" && (b'2'..=b'9').contains(&header[11]))),
        "Unexpected video format"
    );
    Ok("mp4")
}
pub(super) fn partial(dir: &Path) -> Result<NamedTempFile> {
    Ok(tempfile::Builder::new()
        .prefix(".zoop-transfer-")
        .suffix(".part")
        .rand_bytes(24)
        .tempfile_in(dir)?)
}
fn handle(v: &V) -> Result<String> {
    let id = string(v);
    ensure!(
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid media handle"
    );
    Ok(id.into())
}
fn chunk(v: &V, limit: usize) -> Result<Vec<u8>> {
    let data = v["data"].as_str().context("Missing capture")?;
    ensure!(data.len() <= limit);
    Ok(STANDARD.decode(data)?)
}
async fn send(app: &App, epoch: u64, r: V) -> Result<V> {
    let state = app.state::<State>();
    let (remote, engine) = {
        let mut c = state.lock().unwrap();
        ensure!(c.epoch == epoch, "Session changed");
        let role = c.s.role;
        ensure!(matches!(role, Role::Local | Role::Helper));
        c.s.authorize(role, "visual")?;
        let turn = c.s.turn.clone();
        let p = if role == Role::Helper {
            Some(c.ask(app, "helper:request", json!({"request":r,"turn":turn}))?)
        } else {
            None
        };
        (p, c.engine.clone())
    };
    let v = if let Some(p) = remote {
        wait(app, p, if r["action"] == "clip" { 25 } else { 12 }).await?
    } else {
        capture::host(app, &r, epoch, &engine).await?
    };
    ensure!(state.lock().unwrap().epoch == epoch);
    Ok(v)
}
pub async fn receive(app: &App, role: Role, r: &V) -> Result<V> {
    let state = app.state::<State>();
    let epoch = {
        let c = state.lock().unwrap();
        c.s.authorize(role, "visual")?;
        c.epoch
    };
    let action = string(&r["action"]);
    if let Some(cmd) = action.strip_prefix("record-") {
        return command(app, role, cmd).await;
    }
    ensure!(matches!(action, "point" | "gesture" | "photo" | "clip"));
    let mut clean = r.clone();
    clean.as_object_mut().unwrap().remove("savePhoto");
    clean.as_object_mut().unwrap().remove("agent");
    let name = string(&r["agent"]);
    let label = if name.is_empty() {
        action.to_owned()
    } else {
        format!("{name} · {action}")
    };
    if action == "clip" {
        clean["format"] = json!("mp4");
        clean["avcSamples"] = json!(true);
    }
    let first = send(app, epoch, clean).await?;
    let samples = action == "clip" && first["format"] == "avc1";
    if matches!(action, "point" | "gesture") {
        let c = state.lock().unwrap();
        ensure!(
            c.epoch == epoch,
            "Session changed. Inspect before continuing."
        );
        let _ = c.history.log(&label, true, c.recorder.marker());
        return Ok(first);
    }
    let id = handle(&first["frame"])?;
    let photo = action == "photo";
    let mut bytes = chunk(&first, if photo { 800000 } else { 262144 })?;
    let mut result = json!({"ok":true});
    if photo {
        ensure!(
            r.get("windowId").is_none() || first["windowId"] == r["windowId"],
            "Foreground changed"
        );
        ensure!(
            bytes.starts_with(PHOTO)
                && ["width", "height"]
                    .iter()
                    .all(|k| (1..=1920).contains(&first[*k].as_u64().unwrap_or(0)))
        );
        result = json!({"ok":true,"frame":id,"width":first["width"],"height":first["height"],"clickable":first["clickable"]==true,"windowId":first["windowId"],"jpeg":first["data"]});
        if let Some(note) = first["note"].as_str() {
            result["note"] = json!(note);
        }
    } else {
        let count = first["parts"].as_u64().context("Missing clip length")?;
        ensure!((1..=22).contains(&count) && (samples || video_extension(&bytes).is_ok()));
        for i in 1..count {
            let next = send(
                app,
                epoch,
                json!({"op":"visual","action":"part","frame":id,"index":i}),
            )
            .await?;
            bytes.extend(chunk(&next, 262144)?);
            ensure!(bytes.len() <= 4194304)
        }
    }
    result["bytes"] = json!(bytes.len());
    let c = state.lock().unwrap();
    ensure!(epoch == c.epoch);
    if !photo || r["savePhoto"] == true {
        // A picture an agent takes to see the screen is of no use to anybody a little later.
        let dir = if role == Role::Local && photo {
            pictures()
        } else {
            c.history.media()?
        };
        fs::create_dir_all(&dir)?;
        ensure!(dir.symlink_metadata()?.is_dir());
        if role == Role::Local && photo {
            forget_pictures(&dir, Duration::from_secs(600));
        }
        let path = dir.join(format!(
            "Zoop-{}.{}",
            uuid::Uuid::new_v4(),
            if photo {
                "jpg"
            } else if samples {
                "mp4"
            } else {
                video_extension(&bytes)?
            }
        ));
        let mut file = if role == Role::Local && photo {
            NamedTempFile::new_in(dir)?
        } else {
            partial(&dir)?
        };
        if samples {
            let mut mux = movie::Mux::new(file.reopen()?)?;
            mux.push(&bytes)?;
            let ms = mux.finish()?;
            ensure!(ms <= 19_000, "Invalid clip duration");
            result["elapsedMs"] = json!(ms);
            result["bytes"] = json!(file.as_file().metadata()?.len());
        } else {
            file.write_all(&bytes)?;
        }
        file.persist_noclobber(&path)?;
        result["path"] = json!(path);
        if let Some(o) = result.as_object_mut() {
            o.remove("jpeg");
        }
    }
    let _ = c.history.log(&label, true, c.recorder.marker());
    Ok(result)
}
/// Where the pictures of this computer's screen are kept for a few minutes.
pub fn pictures() -> PathBuf {
    std::env::temp_dir().join("Zoop pictures")
}
/// Deletes the ones that are older. Only files Zoop named itself.
pub fn forget_pictures(dir: &Path, age: Duration) {
    let own = |name: &str| history::media_id(name).is_some() && name.ends_with(".jpg");
    for f in fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = f.metadata().is_ok_and(|m| {
            m.is_file()
                && m.modified()
                    .is_ok_and(|at| at.elapsed().is_ok_and(|t| t >= age))
        });
        if old && own(&f.file_name().to_string_lossy()) {
            let _ = fs::remove_file(f.path());
        }
    }
}
struct Movie {
    id: u64,
    frame: String,
    path: PathBuf,
    file: NamedTempFile,
    mux: Option<movie::Mux>,
    bytes: usize,
    start: u64,
    paused: Option<u64>,
    held: u64,
    stop: Option<u64>,
    next: u64,
}
#[derive(Default)]
pub struct Recorder {
    active: Option<Movie>,
    last: V,
}
impl Recorder {
    pub fn marker(&self) -> V {
        let Some(m) = self
            .active
            .as_ref()
            .filter(|m| !m.frame.is_empty() && m.stop.is_none() && m.paused.is_none())
        else {
            return V::Null;
        };
        json!({"base":m.path.file_stem().and_then(|s|s.to_str()),"offsetMs":tick().saturating_sub(m.start+m.held)})
    }
    fn status(&self) -> V {
        if let Some(m) = &self.active {
            return json!({"recording":true,"paused":m.paused.is_some(),"bytes":m.bytes,"elapsedMs":m.stop.or(m.paused).unwrap_or_else(tick).saturating_sub(m.start+m.held)});
        }
        if self.last.is_object() {
            self.last.clone()
        } else {
            json!({"recording":false,"bytes":0,"elapsedMs":0})
        }
    }
    pub fn handoff(&mut self, app: &App, held: bool) {
        let Some(m) = &mut self.active else { return };
        if m.frame.is_empty() || m.stop.is_some() {
            self.finish(app, true);
            return;
        }
        if held {
            m.paused.get_or_insert_with(tick);
        } else if let Some(t) = m.paused.take() {
            m.held += tick().saturating_sub(t)
        }
        emit(app, "video:state", self.status())
    }
    pub fn finish(&mut self, app: &App, interrupted: bool) {
        if self.finalize(interrupted) {
            emit(app, "video:state", self.last.clone())
        }
    }
    fn finalize(&mut self, interrupted: bool) -> bool {
        let mut status = self.status();
        let Some(mut m) = self.active.take() else {
            return false;
        };
        let valid = if interrupted || m.bytes == 0 {
            false
        } else if let Some(mux) = m.mux.take() {
            if let Ok(ms) = mux.finish() {
                status["elapsedMs"] = json!(ms);
                status["bytes"] = json!(
                    m.file
                        .as_file()
                        .metadata()
                        .map(|meta| meta.len())
                        .unwrap_or(0)
                );
                true
            } else {
                false
            }
        } else {
            true
        };
        let saved = valid && m.file.persist_noclobber(&m.path).is_ok();
        if saved {
            status["path"] = json!(m.path)
        }
        status["recording"] = json!(false);
        status["paused"] = json!(false);
        status["interrupted"] = json!(interrupted || !saved);
        self.last = status;
        true
    }
    fn append(&mut self, v: &V) -> Result<bool> {
        let m = self.active.as_mut().context("Recording stopped")?;
        ensure!(m.next <= 100000 && v["index"] == m.next && v["done"].is_boolean());
        let data = chunk(v, 262144)?;
        if m.mux.is_none() && m.bytes == 0 && !data.is_empty() {
            m.path.set_extension(video_extension(&data)?);
        }
        ensure!(m.bytes + data.len() <= 512 * 1024 * 1024);
        if let Some(mux) = &mut m.mux {
            mux.push(&data)?
        } else {
            m.file.write_all(&data)?
        }
        m.bytes += data.len();
        m.next += 1;
        Ok(v["done"] == true)
    }
}
pub async fn command(app: &App, role: Role, action: &str) -> Result<V> {
    let state = app.state::<State>();
    let (epoch, id, req) = {
        let mut c = state.lock().unwrap();
        ensure!(matches!(role, Role::Local | Role::Helper));
        c.s.authorize(role, "visual")?;
        match action {
            "status" => return Ok(c.recorder.status()),
            "start" => {
                ensure!(c.recorder.active.is_none(), "Already recording");
                let dir = c.history.media()?;
                c.seq += 1;
                let id = c.seq;
                c.recorder.active = Some(Movie {
                    id,
                    frame: String::new(),
                    path: dir.join(format!("Zoop-{}.webm", uuid::Uuid::new_v4())),
                    file: partial(&dir)?,
                    mux: None,
                    bytes: 0,
                    start: tick(),
                    paused: None,
                    held: 0,
                    stop: None,
                    next: 0,
                });
                (
                    c.epoch,
                    id,
                    json!({"op":"visual","action":"beginVideo","format":"mp4","avcSamples":true}),
                )
            }
            "stop" => {
                let epoch = c.epoch;
                let Some(m) = &mut c.recorder.active else {
                    return Ok(c.recorder.status());
                };
                ensure!(m.stop.is_none() && !m.frame.is_empty());
                m.stop = Some(tick());
                (
                    epoch,
                    m.id,
                    json!({"op":"visual","action":"endVideo","frame":m.frame}),
                )
            }
            _ => bail!("Invalid recording command"),
        }
    };
    let result = send(app, epoch, req).await;
    {
        let mut c = state.lock().unwrap();
        if c.recorder.active.as_ref().is_none_or(|m| m.id != id) {
            ensure!(action == "stop");
            return Ok(c.recorder.status());
        }
        let result = result.and_then(|v| {
            if action == "start" {
                let frame = handle(&v["frame"])?;
                if v["format"] == "avc1" {
                    let m = c.recorder.active.as_mut().context("Recording ended")?;
                    m.path.set_extension("mp4");
                    m.mux = Some(movie::Mux::new(m.file.reopen()?)?);
                }
                Ok(frame)
            } else {
                Ok(String::new())
            }
        });
        let frame = match result {
            Ok(v) => v,
            Err(e) => {
                c.recorder.finish(app, true);
                return Err(e);
            }
        };
        if action == "start" {
            let m = c.recorder.active.as_mut().unwrap();
            m.frame = frame;
            m.start = tick();
            emit(app, "video:state", c.recorder.status());
            tokio::spawn(pull(app.clone(), id));
            return Ok(c.recorder.status());
        }
    }
    for _ in 0..150 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let c = state.lock().unwrap();
        if c.recorder.active.as_ref().is_none_or(|m| m.id != id) {
            return Ok(c.recorder.status());
        }
    }
    let mut c = state.lock().unwrap();
    if c.recorder.active.as_ref().is_some_and(|m| m.id == id) {
        c.recorder.finish(app, true)
    }
    Ok(c.recorder.status())
}
async fn pull(app: App, id: u64) {
    let state = app.state::<State>();
    loop {
        tokio::time::sleep(Duration::from_millis(40)).await;
        let (epoch, r) = {
            let mut c = state.lock().unwrap();
            let Some(m) = c.recorder.active.as_ref().filter(|m| m.id == id) else {
                return;
            };
            if tick().saturating_sub(m.start) > 3610000 {
                c.recorder.finish(&app, true);
                return;
            }
            if m.paused.is_some() {
                continue;
            }
            (
                c.epoch,
                json!({"op":"visual","action":"readVideo","frame":m.frame,"index":m.next}),
            )
        };
        let result = send(&app, epoch, r).await;
        let mut c = state.lock().unwrap();
        if c.recorder.active.as_ref().is_none_or(|m| m.id != id) {
            return;
        }
        if c.epoch != epoch {
            continue;
        }
        match result.and_then(|v| c.recorder.append(&v)) {
            Ok(false) => {}
            r => {
                let interrupted =
                    r.is_err() || c.recorder.active.as_ref().is_none_or(|m| m.stop.is_none());
                c.recorder.finish(&app, interrupted);
                return;
            }
        }
    }
}

#[test]
fn ordered_transfer() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut recorder = Recorder {
        active: Some(Movie {
            id: 1,
            frame: "f".into(),
            path: tmp.path().join("test.webm"),
            file: NamedTempFile::new_in(tmp.path())?,
            mux: None,
            bytes: 0,
            start: tick(),
            paused: None,
            held: 0,
            stop: None,
            next: 0,
        }),
        last: V::Null,
    };
    assert!(
        recorder
            .append(&json!({"index":1,"data":"AAAA","done":false}))
            .is_err()
    );
    assert!(
        recorder
            .append(&json!({"index":0,"data":"AAAA","done":false}))
            .is_err()
    );
    let bytes = if let Some(path) = std::env::var_os("ZOOP_TEST_WEBM") {
        fs::read(path)?
    } else {
        WEBM.to_vec()
    };
    let chunks = bytes.chunks(192 * 1024);
    let total = chunks.len();
    for (i, part) in chunks.enumerate() {
        let last = i + 1 == total;
        let packet = json!({"index":i,"data":STANDARD.encode(part),"done":last});
        assert_eq!(recorder.append(&packet)?, last);
        assert!(recorder.append(&packet).is_err())
    }
    let m = recorder.active.take().unwrap();
    ensure!(fs::read(m.file.path())? == bytes);
    if std::env::var_os("ZOOP_TEST_WEBM").is_some() {
        let status = std::process::Command::new("ffmpeg")
            .args(["-nostdin", "-v", "error", "-xerror", "-i"])
            .arg(m.file.path())
            .args(["-f", "null", "-"])
            .status()?;
        ensure!(status.success(), "Playback decode failed");
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn fixture_transfer(bytes: &[u8], path: &Path) -> Result<()> {
    let file = partial(path.parent().context("output")?)?;
    let mux = Some(movie::Mux::new(file.reopen()?)?);
    let mut recorder = Recorder {
        active: Some(Movie {
            id: 1,
            frame: "fixture".into(),
            path: path.to_owned(),
            file,
            mux,
            bytes: 0,
            start: tick(),
            paused: None,
            held: 0,
            stop: None,
            next: 0,
        }),
        last: V::Null,
    };
    assert!(recorder.marker()["offsetMs"].is_number());
    let chunks = bytes.chunks(113);
    let count = chunks.len();
    for (i, data) in chunks.enumerate() {
        let last = i + 1 == count;
        if last {
            recorder.active.as_mut().unwrap().stop = Some(tick());
        }
        let v = json!({"index":i,"data":STANDARD.encode(data),"done":last});
        assert_eq!(recorder.append(&v)?, last);
        assert!(recorder.append(&v).is_err());
    }
    assert!(recorder.marker().is_null());
    assert!(recorder.finalize(false));
    assert_eq!(recorder.status()["interrupted"], false);
    assert_eq!(recorder.status()["path"], json!(path));
    println!(
        "Transferred {count} fragments, duration {} ms",
        recorder.status()["elapsedMs"]
    );
    Ok(())
}

#[test]
fn actual_container_and_hold_clock() -> Result<()> {
    assert_eq!(video_extension(WEBM)?, "webm");
    assert_eq!(video_extension(b"\x00\x00\x00\x10ftypisom0000")?, "mp4");
    assert!(video_extension(b"fake").is_err());
    assert!(video_extension(b"\x00\x00\x00\x10ftypfake0000").is_err());
    assert!(video_extension(b"\x00\x00\x00\x18ftypisom0000").is_err());
    let dir = tempfile::tempdir()?;
    let file = partial(dir.path())?;
    let mut recorder = Recorder {
        active: Some(Movie {
            id: 1,
            frame: "fixture".into(),
            path: dir.path().join("movie.webm"),
            file,
            mux: None,
            bytes: 0,
            start: 100,
            paused: Some(400),
            held: 50,
            stop: None,
            next: 0,
        }),
        last: V::Null,
    };
    assert!(recorder.marker().is_null());
    assert_eq!(recorder.status()["elapsedMs"], 250);
    let m = recorder.active.as_mut().unwrap();
    m.paused = None;
    m.held += 200;
    m.stop = Some(800);
    assert!(recorder.marker().is_null());
    assert_eq!(recorder.status()["elapsedMs"], 450);
    recorder.append(
        &json!({"index":0,"data":STANDARD.encode(b"\x00\x00\x00\x10ftypisom0000"),"done":false}),
    )?;
    assert!(
        recorder
            .active
            .as_ref()
            .unwrap()
            .path
            .ends_with("movie.mp4")
    );
    assert!(recorder.finalize(true));
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    Ok(())
}

#[test]
#[ignore = "run via qa-transfer.mjs with synthetic Electron packets"]
fn legacy_transfer() -> Result<()> {
    let root = PathBuf::from(std::env::var_os("ZOOP_TRANSFER").context("fixture")?);
    for ext in ["mp4", "webm"] {
        let dir = tempfile::tempdir()?;
        let bytes = fs::read(root.join(format!("movie.{ext}")))?;
        let packets: Vec<V> =
            serde_json::from_slice(&fs::read(root.join(format!("movie.{ext}.json")))?)?;
        for interrupted in [true, false] {
            let mut receiver = Recorder {
                active: Some(Movie {
                    id: 1,
                    frame: "fixture".into(),
                    path: dir.path().join("received.unknown"),
                    file: partial(dir.path())?,
                    mux: None,
                    bytes: 0,
                    start: tick(),
                    paused: None,
                    held: 0,
                    stop: None,
                    next: 0,
                }),
                last: V::Null,
            };
            for (i, p) in packets.iter().enumerate() {
                assert_eq!(receiver.append(p)?, i + 1 == packets.len());
                assert!(receiver.append(p).is_err());
                if interrupted {
                    break;
                }
            }
            assert!(receiver.finalize(interrupted));
            if interrupted {
                assert_eq!(fs::read_dir(dir.path())?.count(), 0)
            } else {
                ensure!(fs::read(dir.path().join(format!("received.{ext}")))? == bytes)
            }
        }
    }
    Ok(())
}
