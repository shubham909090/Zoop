use crate::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{RgbImage, RgbaImage, codecs::jpeg::JpegEncoder};
use xcap::Monitor;

#[derive(Default)]
pub struct Capture {
    pub layout: V,
    pub ready: bool,
    pub recording: bool,
    pub audio: audio::Audio,
    pub clip: bool,
    pub allowed: bool,
    stopping: bool,
    pub frame: Option<(String, u64, V, Vec<V>)>,
    pub generation: u64,
    watch_at: Option<std::time::Instant>,
    watch_busy: Option<(u64, u64)>,
}
impl Capture {
    pub fn watching(&self) -> bool {
        self.watch_at.is_some() && self.ready
    }
    pub fn expire_watch(&mut self) -> bool {
        if self
            .watch_at
            .is_some_and(|t| t.elapsed() >= Duration::from_millis(1500))
            && self.watch_busy.is_none()
        {
            self.watch_at = None;
            self.audio.release(true);
            return true;
        }
        false
    }
    pub fn state(&self) -> &'static str {
        if !self.ready {
            "off"
        } else if self.recording {
            "recording"
        } else if self.allowed {
            "recording-allowed"
        } else {
            "sharing"
        }
    }
    pub fn stop(&mut self, app: &App) {
        if self.layout.is_null() {
            return;
        }
        *self = Self {
            generation: self.generation + 1,
            ..Default::default()
        };
        emit(app, "visual:ended", V::Null);
        emit(app, "host:screen", json!("off"))
    }
    pub fn handoff(&mut self, app: &App, held: bool) {
        self.watch_at = None;
        self.audio.stop();
        self.clip = false;
        self.generation += 1;
        self.frame = None;
        if self.ready {
            emit(app, "visual:hold", json!(held))
        } else {
            self.stop(app)
        }
    }
    fn complete(&mut self, clean: bool) {
        self.audio.release(false);
        self.allowed = clean && self.stopping && self.ready && self.recording;
        self.stopping = false;
        self.recording = false;
    }
    pub fn authorize(&mut self, r: &V, interact: bool) -> Result<()> {
        ensure!(self.ready, "Share screens first");
        match string(&r["action"]) {
            "beginVideo" => {
                ensure!(self.allowed && !self.recording, "Allow recording first");
                self.allowed = false;
                self.stopping = false;
                self.recording = true
            }
            "readVideo" => ensure!(self.recording, "Recording inactive"),
            "endVideo" => {
                ensure!(self.recording && !self.stopping, "Recording inactive");
                self.stopping = true;
            }
            "clip" => {
                ensure!(!self.recording && (1..=15).contains(&r["seconds"].as_u64().unwrap_or(5)))
            }
            "point" | "gesture" => {
                ensure!(interact, "App control required");
                ensure!(r["gesture"] == "drop" || r.get("targetWindowId").is_none());
                if r["action"] == "gesture" {
                    ensure!(
                        matches!(
                            string(&r["gesture"]),
                            "hover" | "right" | "double" | "drag" | "drop"
                        ) && r.get("text").is_none(),
                        "Invalid gesture"
                    );
                    for k in ["x", "y"] {
                        ensure!(r[k].as_u64().is_some_and(|n| n < 4096));
                    }
                    if r["gesture"] == "drag" || r["gesture"] == "drop" {
                        for k in ["toX", "toY"] {
                            ensure!(r[k].as_u64().is_some_and(|n| n < 4096));
                        }
                        ensure!(r["x"] != r["toX"] || r["y"] != r["toY"]);
                    } else {
                        ensure!(r.get("toX").is_none() && r.get("toY").is_none());
                    }
                } else {
                    ensure!(
                        r.get("gesture").is_none()
                            && r.get("toX").is_none()
                            && r.get("toY").is_none()
                    );
                }
            }
            "photo" | "part" => {}
            _ => bail!("Invalid capture"),
        }
        Ok(())
    }
}
fn displays() -> Result<(Vec<Monitor>, V)> {
    let monitors = Monitor::all()?;
    ensure!((1..=16).contains(&monitors.len()));
    let mut total = 0u32;
    let mut height = 0;
    let mut tiles = vec![];
    for m in &monitors {
        let (w, h) = (m.width()?, m.height()?);
        ensure!((1..=32768).contains(&w) && (1..=32768).contains(&h));
        tiles.push(json!({"id":m.id()?,"scale":m.scale_factor()?,"rotation":m.rotation()?,"bounds":{"x":m.x()?,"y":m.y()?,"width":w,"height":h}}));
        total += w;
        height = height.max(h);
    }
    let scale = (1920. / total as f64).min(1080. / height as f64).min(1.);
    let scaled = |n: u64| (n as f64 * scale).round() as u32;
    let mut x = 0;
    for t in &mut tiles {
        let left = scaled(x);
        t["x"] = json!(left);
        x += t["bounds"]["width"].as_u64().unwrap();
        t["width"] = json!(scaled(x) - left);
        t["height"] = json!(scaled(t["bounds"]["height"].as_u64().unwrap()))
    }
    Ok((
        monitors,
        json!({"tiles":tiles,"width":scaled(x),"height":scaled(height as u64)}),
    ))
}
#[cfg(target_os = "macos")]
pub fn screen_access() -> bool {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGPreflightScreenCaptureAccess() -> bool;
    }
    unsafe { CGPreflightScreenCaptureAccess() }
}
pub fn arm() -> Result<V> {
    #[cfg(target_os = "macos")]
    ensure!(screen_access(), "Screen Recording permission is required");
    Ok(displays()?.1)
}
// Sample the center of each destination pixel directly into the final RGB
// image. Source images can be Retina-sized and must not survive this call.
fn draw_tile(img: &mut RgbImage, src: &RgbaImage, t: &V) -> Result<()> {
    let x = usize::try_from(t["x"].as_u64().context("Tile position")?)?;
    let w = usize::try_from(t["width"].as_u64().context("Tile width")?)?;
    let h = usize::try_from(t["height"].as_u64().context("Tile height")?)?;
    let stride = img.width() as usize;
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    ensure!(
        w > 0
            && h > 0
            && x.checked_add(w).is_some_and(|n| n <= stride)
            && h <= img.height() as usize
            && sw > 0
            && sh > 0
    );
    let offsets: Vec<usize> = (0..w).map(|i| 4 * ((2 * i + 1) * sw / (2 * w))).collect();
    for (j, line) in img
        .as_mut()
        .chunks_exact_mut(stride * 3)
        .take(h)
        .enumerate()
    {
        let sy = (2 * j + 1) * sh / (2 * h);
        let source = &src.as_raw()[sy * sw * 4..][..sw * 4];
        for (pixel, &offset) in line[x * 3..][..w * 3]
            .as_chunks_mut::<3>()
            .0
            .iter_mut()
            .zip(&offsets)
        {
            pixel.copy_from_slice(&source[offset..offset + 3]);
        }
    }
    Ok(())
}
pub async fn pixels(app: &App) -> Result<V> {
    render(app, None).await
}
fn encode_watch(img: &RgbImage, width: u32) -> Result<Vec<u8>> {
    ensure!(matches!(width, 640 | 960 | 1280));
    for (size, quality) in [(width, 64), (width, 36), (640, 28), (480, 22)] {
        let w = size.min(img.width());
        let h = (img.height() * w / img.width()).clamp(1, 1080);
        let small = image::imageops::resize(img, w, h, image::imageops::FilterType::Nearest);
        let mut data = vec![];
        JpegEncoder::new_with_quality(&mut data, quality).encode_image(&small)?;
        if data.len() <= 98304 {
            return Ok(data);
        }
    }
    bail!("Live frame too large")
}
fn watch_allowed(session: &Session, capture: &Capture, visible: bool) -> bool {
    session.authorize(Role::Host, "windows").is_ok() && capture.ready && visible
}
// Command priority is bounded by the link. A pending review or running
// terminal does not suspend an otherwise authorized share.
fn watch_ready(session: &Session, capture: &Capture, visible: bool) -> Result<bool> {
    if !watch_allowed(session, capture, visible) {
        return Ok(false);
    }
    ensure!(
        capture.watch_busy.is_none()
            && !capture
                .watch_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(100))
    );
    Ok(true)
}
pub async fn watch(app: &App, width: u32) -> Result<V> {
    ensure!(matches!(width, 640 | 960 | 1280));
    let state = app.state::<State>();
    let key = {
        let mut c = state.lock().unwrap();
        if !watch_ready(&c.s, &c.capture, c.banner_ready)? {
            return Ok(V::Null);
        }
        if !app
            .get_webview_window("banner")
            .is_some_and(|b| b.is_visible().unwrap_or(false))
        {
            return Ok(V::Null);
        }
        let new = !c.capture.watching();
        c.capture.watch_at = Some(std::time::Instant::now());
        if new && c.banner(app).is_err() {
            c.capture.watch_at = None;
            return Ok(V::Null);
        }
        c.capture.watch_busy = Some((c.epoch, c.capture.generation));
        (c.epoch, c.capture.generation)
    };
    let frame = render(app, Some((key, width))).await;
    let mut c = state.lock().unwrap();
    if c.capture.watch_busy != Some(key) {
        return Ok(V::Null);
    }
    c.capture.watch_busy = None;
    if !watch_allowed(&c.s, &c.capture, c.banner_ready) || key != (c.epoch, c.capture.generation) {
        return Ok(V::Null);
    }
    frame
}
async fn render(app: &App, watch: Option<((u64, u64), u32)>) -> Result<V> {
    let state = app.state::<State>();
    let (layout, generation, epoch) = {
        let c = state.lock().unwrap();
        c.s.authorize(c.s.role, "windows")?;
        if let Some((key, _)) = watch {
            ensure!(
                watch_allowed(&c.s, &c.capture, c.banner_ready)
                    && (c.epoch, c.capture.generation) == key
            )
        }
        ensure!(!c.capture.layout.is_null() && matches!(c.s.role, Role::Local | Role::Host));
        (c.capture.layout.clone(), c.capture.generation, c.epoch)
    };
    let app2 = app.clone();
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>> {
        let (ms, actual) = displays()?;
        ensure!(actual == layout, "Displays changed");
        let mut img = RgbImage::new(
            layout["width"].as_u64().unwrap() as u32,
            layout["height"].as_u64().unwrap() as u32,
        );
        for (m, t) in ms.iter().zip(layout["tiles"].as_array().unwrap()) {
            {
                let s = app2.state::<State>();
                let c = s.lock().unwrap();
                ensure!(system::safe() && c.epoch == epoch && c.capture.generation == generation)
            }
            let src = m.capture_image()?;
            draw_tile(&mut img, &src, t)?;
        }
        ensure!(arm()? == layout);
        let mut data = vec![];
        if let Some((_, width)) = watch {
            return encode_watch(&img, width);
        }
        JpegEncoder::new_with_quality(&mut data, 86).encode_image(&img)?;
        Ok(data)
    })
    .await??;
    let c = state.lock().unwrap();
    ensure!(system::safe() && c.epoch == epoch && generation == c.capture.generation);
    Ok(json!(STANDARD.encode(bytes)))
}
fn foreground(windows: &[V], target: Option<&V>) -> Result<V> {
    let mut focused = windows.iter().filter(|w| w["focused"] == true);
    let win = focused.next();
    let unique = focused.next().is_none();
    ensure!(
        win.is_none_or(|w| !engine::protected(w)),
        "Protected prompt. Hand control to the owner."
    );
    if let Some(target) = target {
        ensure!(
            target
                .as_str()
                .is_some_and(|s| s.starts_with("w-") && s.len() <= 22)
                && unique
                && win.is_some_and(|w| w["windowId"] == *target
                    && !string(&w["app"]).is_empty()
                    && w["pid"].as_u64().is_some_and(|n| n > 0))
                && windows.iter().filter(|w| w["windowId"] == *target).count() == 1,
            "Visual fallback needs the intended foreground window"
        );
    }
    Ok(if unique {
        win.cloned().unwrap_or_default()
    } else {
        V::Null
    })
}
pub async fn host(app: &App, r: &V, epoch: u64, engine: &engine::Engine) -> Result<V> {
    let state = app.state::<State>();
    let action = string(&r["action"]);
    let _input = if matches!(action, "point" | "gesture" | "photo") {
        Some(engine.exclusive().await)
    } else {
        None
    };
    // Only a still photo starts sharing on its own; clips and recordings stay
    // behind the owner's own Share screens and Allow recording choices.
    if action == "photo" {
        state.lock().unwrap().share_local(app)?;
    }
    for _ in 0..40 {
        if state.lock().unwrap().capture.ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    {
        let c = state.lock().unwrap();
        ensure!(c.epoch == epoch, "Session changed. Do not replay.");
        ensure!(
            c.capture.ready,
            "Share screens is off. Ask the owner to turn it on in Zoop."
        );
    }
    engine.check_photo(r)?;
    if matches!(action, "point" | "gesture") {
        engine.pause().await?;
    }
    let windows = if matches!(action, "point" | "gesture" | "photo") {
        engine.live_windows().await?
    } else {
        vec![]
    };
    let mut destination = None;
    let win = if matches!(action, "point" | "gesture" | "photo") {
        foreground(&windows, r.get("windowId"))?
    } else {
        V::Null
    };
    if matches!(action, "point" | "gesture") {
        ensure!(!win.is_null(), "Foreground changed");
    }
    let (pending, generation, layout, interact) = {
        let mut c = state.lock().unwrap();
        ensure!(c.epoch == epoch);
        let interact = c.s.grants["interact"] == true;
        c.capture.authorize(r, interact)?;
        if matches!(action, "point" | "gesture") {
            let (id, at, old, original) = c.capture.frame.take().context("Fresh photo required")?;
            if r["gesture"] == "drop" {
                let target = &r["targetWindowId"];
                ensure!(
                    target != &win["windowId"]
                        && regex::Regex::new("^w-[1-9][0-9]{0,19}$")?.is_match(string(target))
                );
                let w = windows
                    .iter()
                    .find(|w| &w["windowId"] == target)
                    .context("Destination missing")?;
                ensure!(
                    original.iter().any(|a| &a["windowId"] == target
                        && a["pid"] == w["pid"]
                        && a["app"] == w["app"]),
                    "Destination changed"
                );
                destination = Some((
                    string(target)[2..].parse::<u64>()?,
                    w["pid"].as_u64().context("Destination owner")?,
                ));
            }
            ensure!(
                !win.is_null()
                    && win == old
                    && now().saturating_sub(at) < 30000
                    && r["frame"] == id,
                "Foreground changed"
            )
        }
        if action == "photo" {
            c.capture.frame = None
        }
        let pending = c.ask(app, "capture", json!({"request":r}))?;
        if action == "clip" {
            c.capture.clip = true;
        }
        (
            pending,
            c.capture.generation,
            c.capture.layout.clone(),
            interact,
        )
    };
    let reply = wait(app, pending, 22).await;
    {
        let mut c = state.lock().unwrap();
        ensure!(
            c.epoch == epoch && generation == c.capture.generation && system::safe(),
            "Sharing changed"
        );
        if action == "clip" {
            c.capture.clip = false;
            c.capture.audio.release(false);
        }
        if matches!(action, "beginVideo" | "readVideo" | "endVideo") {
            let finished = reply.is_err() || reply.as_ref().is_ok_and(|v| v["done"] == true);
            if finished {
                c.capture.complete(
                    reply
                        .as_ref()
                        .is_ok_and(|v| v["done"] == true && v["clean"] == true),
                );
            }
            if finished || action == "beginVideo" {
                c.sync_screen(app)?;
            }
        }
    }
    let mut v = reply?;
    if action == "photo" {
        if let Some(target) = r.get("windowId") {
            let after = foreground(&engine.live_windows().await?, Some(target))?;
            ensure!(after == win, "Foreground changed during capture");
        }
        let mut c = state.lock().unwrap();
        ensure!(system::safe() && c.epoch == epoch && c.capture.generation == generation);
        ensure!(v["width"] == layout["width"] && v["height"] == layout["height"]);
        v["clickable"] = json!(interact && !win.is_null());
        v["windowId"] = win["windowId"].clone();
        c.capture.frame = Some((string(&v["frame"]).into(), now(), win.clone(), windows))
    }
    if matches!(action, "point" | "gesture") {
        ensure!(v["match"] == true, "Point not verified");
        let x = r["x"].as_i64().context("x")?;
        let y = r["y"].as_i64().context("y")?;
        let t = layout["tiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| {
                let left = t["x"].as_i64().unwrap();
                (left..left + t["width"].as_i64().unwrap()).contains(&x)
                    && (0..t["height"].as_i64().unwrap()).contains(&y)
            })
            .context("Point outside display")?;
        let pos = |axis: &str, dim: &str, n: i64| {
            t["bounds"][axis].as_i64().unwrap()
                + (2 * n + 1) * t["bounds"][dim].as_i64().unwrap() / (2 * t[dim].as_i64().unwrap())
        };
        let id = string(&win["windowId"])
            .strip_prefix("w-")
            .context("Invalid window")?
            .parse::<u64>()?;
        let text = string(&r["text"]);
        ensure!(
            text.encode_utf16().count() <= 256
                && !regex::Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]")?.is_match(text)
        );
        let mut cmd = tokio::process::Command::new(std::env::current_exe()?.with_file_name(
            if cfg!(windows) {
                "PairkitePoint.exe"
            } else {
                "PairkitePoint"
            },
        ));
        cmd.args([
            id.to_string(),
            win["pid"].to_string(),
            pos("x", "width", x - t["x"].as_i64().unwrap()).to_string(),
            pos("y", "height", y).to_string(),
        ]);
        if action == "gesture" {
            cmd.arg(string(&r["gesture"]));
            if r["gesture"] == "drag" || r["gesture"] == "drop" {
                let dx = r["toX"].as_i64().context("Drop x")? - t["x"].as_i64().unwrap();
                let dy = r["toY"].as_i64().context("Drop y")?;
                ensure!(
                    (0..t["width"].as_i64().unwrap()).contains(&dx)
                        && (0..t["height"].as_i64().unwrap()).contains(&dy),
                    "Drag within one display"
                );
                cmd.arg(pos("x", "width", dx).to_string())
                    .arg(pos("y", "height", dy).to_string());
                if let Some((dest, pid)) = destination {
                    cmd.arg(dest.to_string()).arg(pid.to_string());
                }
            }
        } else if !text.is_empty() {
            cmd.arg("1");
        }
        // The pointer is the person's. It goes where the click is, and back. The picture was
        // compared after the wait above. When they did something since, it may be another place.
        ensure!(
            !engine.pause().await?,
            "The user was typing or clicking just now, so nothing was clicked. Take a new picture first."
        );
        let id = string(&win["windowId"]);
        engine.tabs_before(id).await?;
        let at = crate::tidy::native::pointer();
        let own = crate::tidy::Own::new();
        let result = engine.process(cmd, text, true).await;
        if r["gesture"] != "hover" && crate::tidy::at_work() {
            crate::tidy::native::pointer_back(at.0, at.1);
        }
        drop(own);
        let result = result?;
        ensure!(
            result["exitCode"] == 0,
            "Input unconfirmed. Inspect before continuing."
        );
        return Ok(json!({"ok":true,"typed":!text.is_empty()}));
    }
    Ok(v)
}
#[test]
fn live_view_needs_host_consent_and_status() {
    let mut session = Session {
        role: Role::Host,
        grants: json!({"view":true}),
        ..Default::default()
    };
    let mut cap = Capture::default();
    assert!(!watch_allowed(&session, &cap, true));
    cap.ready = true;
    assert!(watch_allowed(&session, &cap, true));
    session.running.insert(1, "Terminal");
    assert!(watch_ready(&session, &cap, true).unwrap());
    cap.watch_busy = Some((1, 1));
    assert!(watch_ready(&session, &cap, true).is_err());
    cap.watch_busy = None;
    assert!(!watch_allowed(&session, &cap, false));
    cap.recording = true;
    cap.watch_at = Some(std::time::Instant::now() - Duration::from_secs(2));
    assert!(cap.expire_watch() && !cap.watching() && cap.recording);
    session.owner = true;
    assert!(!watch_ready(&session, &cap, true).unwrap());
    session.owner = false;
    session.paused = true;
    assert!(!watch_allowed(&session, &cap, true));
    session.paused = false;
    for role in [Role::Local, Role::Inviting, Role::Helper, Role::Idle] {
        session.role = role;
        assert!(!watch_allowed(&session, &cap, true));
    }
    session.role = Role::Host;
    session.grants = json!({"view":false});
    assert!(!watch_allowed(&session, &cap, true));
}
#[test]
fn bounded_live_jpeg() -> Result<()> {
    let mut seed = 19u32;
    let img = RgbImage::from_fn(1920, 1080, |_, _| {
        image::Rgb(std::array::from_fn(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 24) as u8
        }))
    });
    assert!(encode_watch(&img, 4096).is_err());
    for width in [640, 960, 1280] {
        let data = encode_watch(&img, width)?;
        assert!(STANDARD.encode(&data).len() <= 131072);
        let decoded = image::load_from_memory(&data)?;
        assert!(decoded.width() <= width && decoded.height() <= 1080);
    }
    Ok(())
}
#[test]
fn permissions() {
    let mut c = Capture::default();
    assert!(c.authorize(&json!({"action":"photo"}), true).is_err());
    c.ready = true;
    assert!(c.authorize(&json!({"action":"point"}), false).is_err());
    let drag = json!({"action":"gesture","gesture":"drag","x":3,"y":6,"toX":10,"toY":3});
    assert!(c.authorize(&drag, false).is_err());
    assert!(c.authorize(&drag, true).is_ok());
    for (key, value) in [
        ("gesture", json!("double")),
        ("text", json!("test")),
        ("toY", json!(-1)),
        ("action", json!("point")),
    ] {
        let mut invalid = drag.clone();
        invalid[key] = value;
        assert!(c.authorize(&invalid, true).is_err());
    }
    let start = json!({"action":"beginVideo"});
    assert!(c.authorize(&start, true).is_err());
    c.allowed = true;
    assert!(c.authorize(&start, true).is_ok());
    assert!(c.authorize(&start, true).is_err());
    let stop = json!({"action":"endVideo"});
    c.authorize(&stop, true).unwrap();
    c.complete(true);
    assert_eq!(c.state(), "recording-allowed");
    c.authorize(&start, true).unwrap();
    c.complete(true); // unsolicited completion
    assert!(c.authorize(&start, true).is_err());
    c.allowed = true;
    c.authorize(&start, true).unwrap();
    c.authorize(&stop, true).unwrap();
    c.recording = false; // revoke during drain
    c.complete(true);
    assert!(!c.allowed);
}
#[test]
fn fallback_target() -> Result<()> {
    let target = json!("w-1");
    let intended = json!({"windowId":"w-1","focused":true,"app":"Browser","pid":42});
    assert_eq!(
        foreground(std::slice::from_ref(&intended), Some(&target))?,
        intended
    );
    for wrong in [
        json!([]),
        json!([intended, intended]),
        json!([intended,{"windowId":"w-2","focused":true}]),
        json!([{"windowId":"w-2","focused":true,"app":"Browser","pid":42}]),
        json!([{"windowId":"w-1","focused":true,"app":"Browser"}]),
        json!([{"windowId":"w-1","focused":true,"app":"SecurityAgent","pid":42}]),
    ] {
        assert!(foreground(wrong.as_array().unwrap(), Some(&target)).is_err());
    }
    Ok(())
}

#[test]
fn tile_boundaries() -> Result<()> {
    let src = RgbaImage::from_fn(4, 4, |x, y| image::Rgba([x as u8, y as u8, 7, 255]));
    let mut dest = RgbImage::new(5, 3);
    draw_tile(&mut dest, &src, &json!({"x":2,"width":2,"height":2}))?;
    assert_eq!(dest[(1, 0)].0, [0; 3]);
    assert_eq!(dest[(2, 0)].0, [1, 1, 7]);
    assert_eq!(dest[(3, 1)].0, [3, 3, 7]);
    assert_eq!(dest[(3, 2)].0, [0; 3]);
    assert_eq!(dest[(4, 1)].0, [0; 3]);
    assert!(draw_tile(&mut dest, &src, &json!({"x":4,"width":2,"height":2})).is_err());
    Ok(())
}

#[test]
#[ignore = "synthetic frame cost in the optimized binary"]
fn frame_cost() -> Result<()> {
    use image::imageops;
    let output = std::env::var_os("ZOOP_COST").context("Set ZOOP_COST")?;
    let src = RgbaImage::from_fn(3840, 2160, |x, y| {
        image::Rgba([(x / 4) as u8, (y / 4) as u8, ((x ^ y) / 8) as u8, 255])
    });
    let tiles = [
        json!({"x":0,"width":960,"height":540}),
        json!({"x":960,"width":960,"height":540}),
    ];
    let mut rows = vec![];
    for i in 0..13 {
        let mut old = None;
        for fused in [i % 2 == 1, i % 2 == 0] {
            let t = std::time::Instant::now();
            let mut dest = RgbImage::new(1920, 540);
            for tile in &tiles {
                if fused {
                    draw_tile(&mut dest, &src, tile)?
                } else {
                    let scaled = imageops::resize(&src, 960, 540, imageops::FilterType::Nearest);
                    imageops::replace(
                        &mut dest,
                        &image::DynamicImage::ImageRgba8(scaled).into_rgb8(),
                        tile["x"].as_i64().unwrap(),
                        0,
                    );
                }
            }
            let draw = t.elapsed().as_micros();
            let mut bytes = vec![];
            JpegEncoder::new_with_quality(&mut bytes, 86).encode_image(&dest)?;
            let text = STANDARD.encode(&bytes);
            let total = t.elapsed().as_micros();
            if let Some(previous) = &old {
                ensure!(previous == &text, "Frame mismatch")
            } else {
                old = Some(text)
            }
            if i > 0 {
                rows.push(
                    json!({"fused":fused,"drawUs":draw,"totalUs":total,"jpegBytes":bytes.len()}),
                )
            }
        }
    }
    fs::write(output, serde_json::to_vec_pretty(&rows)?)?;
    Ok(())
}
