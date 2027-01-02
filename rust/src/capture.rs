use crate::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{RgbImage, RgbaImage, codecs::jpeg::JpegEncoder};
use xcap::Monitor;

/// The last picture an agent got. A click by its place counts only while the place looks the same.
pub struct Photo {
    id: String,
    at: u64,
    win: V,
    /// All windows, each with its place. A window that moved has something else under the point.
    windows: Vec<(V, V)>,
    layout: V,
    img: RgbImage,
}
impl Photo {
    fn there(&self, win: &V, place: &V) -> bool {
        let same = |a: &V| ["windowId", "pid", "app"].iter().all(|k| a[k] == win[k]);
        self.windows.iter().any(|(a, at)| same(a) && at == place)
    }
}

#[derive(Default)]
pub struct Capture {
    pub layout: V,
    pub ready: bool,
    pub recording: bool,
    pub audio: audio::Audio,
    pub clip: bool,
    pub allowed: bool,
    stopping: bool,
    pub frame: Option<Photo>,
    pub generation: u64,
    /// What the helper has of this screen, and whether the person was asked to show it.
    live: live::Shared,
    hand: hand::Shared,
    asked: Option<std::time::Instant>,
    /// They said yes: never the same question again, only another try to start it.
    agreed: bool,
    pub refused: bool,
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
        let shared = !self.layout.is_null();
        *self = Self {
            generation: self.generation + 1,
            ..Default::default()
        };
        if !shared {
            return;
        }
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
        self.check(r, interact)
    }
    fn check(&mut self, r: &V, interact: bool) -> Result<()> {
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
/// One picture for a helper whose Zoop knows only whole ones.
pub fn whole(img: &RgbImage, width: u32) -> Result<Vec<u8>> {
    ensure!(matches!(width, 640 | 960 | 1280));
    for (size, quality) in [(width, 64), (width, 36), (640, 28), (480, 22)] {
        let w = size.min(img.width());
        let h = (img.height() * w / img.width()).clamp(1, 1080);
        let mut small = RgbImage::new(w, h);
        live::shrink::<3>(img.as_raw(), img.dimensions(), &mut small, (0, w, h))?;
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
        let img = picture(&layout, false, || {
            let s = app2.state::<State>();
            let c = s.lock().unwrap();
            ensure!(system::safe() && c.epoch == epoch && c.capture.generation == generation);
            Ok(())
        })?;
        let mut data = vec![];
        if let Some((_, width)) = watch {
            return whole(&img, width);
        }
        JpegEncoder::new_with_quality(&mut data, 86).encode_image(&img)?;
        Ok(data)
    })
    .await??;
    let c = state.lock().unwrap();
    ensure!(system::safe() && c.epoch == epoch && generation == c.capture.generation);
    Ok(json!(STANDARD.encode(bytes)))
}
/// All screens side by side, as `layout` says. `fine` keeps small text readable and takes longer.
fn picture(layout: &V, fine: bool, ok: impl Fn() -> Result<()>) -> Result<RgbImage> {
    let (ms, actual) = displays()?;
    ensure!(actual == *layout, "Displays changed");
    let side = |k: &str| layout[k].as_u64().map(|n| n as u32).context("Layout");
    let mut img = RgbImage::new(side("width")?, side("height")?);
    for (m, t) in ms.iter().zip(layout["tiles"].as_array().context("Layout")?) {
        ok()?;
        let src = m.capture_image()?;
        let at = |k: &str| t[k].as_u64().map(|n| n as u32).context("Tile");
        let (x, w, h) = (at("x")?, at("width")?, at("height")?);
        if fine && src.width() >= w && src.height() >= h {
            live::shrink::<4>(src.as_raw(), src.dimensions(), &mut img, (x, w, h))?;
        } else {
            draw_tile(&mut img, &src, t)?;
        }
    }
    ensure!(displays()?.1 == *layout, "Displays changed");
    Ok(img)
}
/// The picture an agent gets, no larger than a slow line takes in a moment.
fn encode_photo(img: &RgbImage) -> Result<Vec<u8>> {
    for quality in [86, 70, 50, 34] {
        let mut data = vec![];
        JpegEncoder::new_with_quality(&mut data, quality).encode_image(img)?;
        if data.len() <= 600_000 {
            return Ok(data);
        }
    }
    bail!("The picture is too large")
}
/// Does the place still look as it did in the picture?
fn same(before: &RgbImage, after: &RgbImage, x: &V, y: &V) -> bool {
    let (Some(x), Some(y)) = (x.as_u64(), y.as_u64()) else {
        return false;
    };
    let (w, h) = before.dimensions();
    if after.dimensions() != (w, h) || x >= w as u64 || y >= h as u64 {
        return false;
    }
    let around = |n: u64, end: u32| (n as u32).saturating_sub(20)..(n as u32 + 21).min(end);
    let mut other = 0;
    for (i, j) in around(x, w).flat_map(|i| around(y, h).map(move |j| (i, j))) {
        let (a, b) = (before[(i, j)], after[(i, j)]);
        let off: u32 = (0..3).map(|k| a[k].abs_diff(b[k]) as u32).sum();
        other += usize::from(off > 36);
    }
    other < 34
}
/// The helper of a session uses the mouse and keyboard here by hand, in the live picture. That can
/// do everything, so both have to be allowed: using apps, and commands.
async fn by_hand(app: &App, v: &V) -> Result<V> {
    let state = app.state::<State>();
    let may = |c: &Core| {
        let both = ["point", "terminal"];
        let both = both.map(|op| c.s.authorize(Role::Host, op).is_ok());
        ensure!(both == [true; 2], "(NOT_ALLOWED)");
        ensure!(
            system::safe() && watch_allowed(&c.s, &c.capture, c.banner_ready),
            "(WAIT)"
        );
        Ok(())
    };
    #[cfg(target_os = "macos")]
    ensure!(accessible(), "(PERMISSION_NEEDED)");
    if v["end"] == true {
        // To let go is always allowed.
        hand::over(&state.lock().unwrap().capture.hand, &v["run"]);
        return Ok(json!({}));
    }
    let (key, view, hand) = {
        let c = state.lock().unwrap();
        may(&c)?;
        let (view, hand) = (c.capture.live.clone(), c.capture.hand.clone());
        ((c.epoch, c.capture.generation), view, hand)
    };
    let ok = || {
        let c = state.lock().unwrap();
        may(&c)?;
        ensure!(key == (c.epoch, c.capture.generation), "(WAIT)");
        Ok(())
    };
    hand::work(hand, view, v, ok).await
}
/// The live picture for the helper of a session. The person here is asked once to show it.
pub async fn look(app: &App, v: &V) -> Result<V> {
    if v["hand"].is_object() {
        return by_hand(app, &v["hand"]).await;
    }
    let state = app.state::<State>();
    let (key, live) = {
        let mut c = state.lock().unwrap();
        c.s.authorize(Role::Host, "windows")?;
        if !c.capture.ready {
            if c.capture
                .asked
                .is_some_and(|t| t > std::time::Instant::now())
            {
                bail!(if c.capture.agreed {
                    "(WAIT)"
                } else {
                    "(ASKING)"
                })
            }
            let end = |secs| Some(std::time::Instant::now() + Duration::from_secs(secs));
            if c.capture.agreed {
                c.capture.asked = end(8);
                emit(app, "visual:auto", V::Null);
                bail!("(WAIT)")
            }
            ensure!(!c.capture.refused || v["again"] == true, "(DECLINED)");
            let name = c.s.name.clone();
            let question = c.ask(app, "review", json!({"share":name}));
            let question = question.map_err(|_| anyhow!("(ASKING)"))?;
            c.capture.asked = end(95);
            let (app, epoch) = (app.clone(), c.epoch);
            tokio::spawn(async move {
                let yes = wait(&app, question, 90).await.is_ok_and(|v| v == 1);
                let state = app.state::<State>();
                let mut c = state.lock().unwrap();
                if c.epoch == epoch {
                    // The window needs a moment to start it.
                    c.capture.asked = if yes { end(8) } else { None };
                    (c.capture.agreed, c.capture.refused) = (yes, !yes);
                    if yes {
                        emit(&app, "visual:auto", V::Null);
                    }
                }
            });
            bail!("(ASKING)")
        }
        c.capture.asked = None;
        let shown = app
            .get_webview_window("banner")
            .is_some_and(|b| b.is_visible().unwrap_or(false));
        ensure!(shown && c.banner_ready, "(WAIT)");
        let new = !c.capture.watching();
        c.capture.watch_at = Some(std::time::Instant::now());
        if new {
            c.banner(app)?;
        }
        ((c.epoch, c.capture.generation), c.capture.live.clone())
    };
    let ok = || {
        let mut c = state.lock().unwrap();
        ensure!(
            system::safe()
                && watch_allowed(&c.s, &c.capture, c.banner_ready)
                && key == (c.epoch, c.capture.generation),
            "(WAIT)"
        );
        c.capture.watch_at = Some(std::time::Instant::now());
        Ok(())
    };
    live::look(live, v, ok).await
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
/// The window that a picture is wanted of, where it is not the one in front.
fn behind<'a>(windows: &'a [V], target: Option<&V>) -> Result<Option<&'a V>> {
    let Some(target) = target else {
        return Ok(None);
    };
    let win = windows
        .iter()
        .find(|w| w["windowId"] == *target)
        .context("That window is not open any more. List the windows again.")?;
    ensure!(
        !engine::protected(win),
        "Protected prompt. Hand control to the owner."
    );
    Ok((win["focused"] != true).then_some(win))
}
/// A picture of one window that others may cover. It comes without bringing the window to the front,
/// so nobody is disturbed, and nothing can be clicked by it.
async fn alone(app: &App, win: &V, epoch: u64) -> Result<V> {
    let id = string(&win["windowId"])
        .strip_prefix("w-")
        .context("Invalid window")?
        .parse::<u32>()?;
    let pid = win["pid"].as_u64().context("Window owner")?;
    let (size, data) = tokio::task::spawn_blocking(move || {
        let all = xcap::Window::all()?;
        let win = all
            .iter()
            .find(|w| w.id().is_ok_and(|n| n == id) && w.pid().is_ok_and(|n| n as u64 == pid))
            .context(
                "This window is minimized or on another desktop, so there is no picture of it. Its text can still be read with snapshot.",
            )?;
        let src = win.capture_image()?;
        let (w, h) = src.dimensions();
        ensure!(w > 1 && h > 1, "An empty window");
        let less = (1600.0 / w.max(h) as f64).min(1.0);
        let side = |n: u32| ((n as f64 * less) as u32).max(1);
        let mut img = RgbImage::new(side(w), side(h));
        let to = (0, img.width(), img.height());
        live::shrink::<4>(src.as_raw(), (w, h), &mut img, to)?;
        anyhow::Ok((img.dimensions(), encode_photo(&img)?))
    })
    .await??;
    let state = app.state::<State>();
    let c = state.lock().unwrap();
    ensure!(system::safe() && c.epoch == epoch, "Sharing changed");
    Ok(
        json!({"ok":true,"width":size.0,"height":size.1,"frame":uuid::Uuid::new_v4().simple().to_string(),"data":STANDARD.encode(data),"clickable":false,"windowId":win["windowId"],"note":"Only this window, which is not in front. To look at, not to click by place: use its refs."}),
    )
}
pub async fn host(app: &App, r: &V, epoch: u64, engine: &engine::Engine) -> Result<V> {
    let state = app.state::<State>();
    let action = string(&r["action"]);
    let _input = if matches!(action, "point" | "gesture" | "photo") {
        Some(engine.exclusive().await)
    } else {
        None
    };
    let still = matches!(action, "point" | "gesture" | "photo");
    // On this computer the Screen Recording permission is the consent for a still picture. Clips
    // and recordings stay behind the owner's own Share screens and Allow recording choices.
    let own = still && state.lock().unwrap().s.role == Role::Local;
    if own {
        let missing = missing_permissions(true, true);
        if !missing.is_empty() {
            return Err(permission_error(&missing, true, true));
        }
    }
    for _ in 0..40 {
        if own || state.lock().unwrap().capture.ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    {
        let c = state.lock().unwrap();
        ensure!(c.epoch == epoch, "Session changed. Do not replay.");
        ensure!(
            if own {
                !c.s.screen_stopped
            } else {
                c.capture.ready
            },
            "Share screens is off. Ask the owner to turn it on in Zoop."
        );
    }
    engine.check_photo(r)?;
    if matches!(action, "point" | "gesture") {
        engine.pause().await?;
    }
    let windows = if still {
        engine.live_windows().await?
    } else {
        vec![]
    };
    let place = |w: &V| engine.place(&w["windowId"]);
    let mut destination = None;
    if own
        && action == "photo"
        && let Some(target) = behind(&windows, r.get("windowId"))?
    {
        state.lock().unwrap().capture.frame = None;
        return alone(app, target, epoch).await;
    }
    let win = if still {
        foreground(&windows, r.get("windowId"))?
    } else {
        V::Null
    };
    if matches!(action, "point" | "gesture") {
        ensure!(!win.is_null(), "Foreground changed");
    }
    let (generation, interact, before) = {
        let mut c = state.lock().unwrap();
        ensure!(c.epoch == epoch);
        let interact = c.s.grants["interact"] == true;
        if own {
            c.capture.check(r, interact)?;
        } else {
            c.capture.authorize(r, interact)?;
        }
        let mut before = None;
        if matches!(action, "point" | "gesture") {
            let photo = c.capture.frame.take().context("Fresh photo required")?;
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
                ensure!(photo.there(w, &place(w)), "Destination changed");
                destination = Some((
                    string(target)[2..].parse::<u64>()?,
                    w["pid"].as_u64().context("Destination owner")?,
                ));
            }
            ensure!(
                !win.is_null()
                    && win == photo.win
                    && photo.there(&win, &place(&win))
                    && now().saturating_sub(photo.at) < 30000
                    && r["frame"] == photo.id,
                "Foreground changed"
            );
            before = Some(photo);
        }
        if action == "photo" {
            c.capture.frame = None
        }
        (c.capture.generation, interact, before)
    };
    if still {
        return photo(
            app,
            r,
            Still {
                engine,
                epoch,
                generation,
                win,
                windows: windows
                    .into_iter()
                    .map(|w| (place(&w), w))
                    .map(|(at, w)| (w, at))
                    .collect(),
                interact,
                before,
                destination,
            },
        )
        .await;
    }
    let pending = {
        let mut c = state.lock().unwrap();
        ensure!(c.epoch == epoch && c.capture.generation == generation);
        if action == "clip" {
            c.capture.clip = true;
        }
        c.ask(app, "capture", json!({"request":r}))?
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
    reply
}
/// What was found out before a picture is taken.
struct Still<'a> {
    engine: &'a engine::Engine,
    epoch: u64,
    generation: u64,
    win: V,
    windows: Vec<(V, V)>,
    interact: bool,
    /// The picture that a click goes by.
    before: Option<Photo>,
    /// The window to drop on, and its app.
    destination: Option<(u64, u64)>,
}
async fn photo(app: &App, r: &V, s: Still<'_>) -> Result<V> {
    let state = app.state::<State>();
    let action = string(&r["action"]);
    let (epoch, generation, engine, win) = (s.epoch, s.generation, s.engine, s.win);
    let ok = move |app: &App| {
        let state = app.state::<State>();
        let c = state.lock().unwrap();
        ensure!(
            system::safe() && c.epoch == epoch && c.capture.generation == generation,
            "Sharing changed"
        );
        Ok(c.capture.layout.clone())
    };
    let shared = ok(app)?;
    let own = app.clone();
    let (layout, img) = tokio::task::spawn_blocking(move || {
        let layout = if shared.is_null() { arm()? } else { shared };
        let img = picture(&layout, true, || ok(&own).map(|_| ()))?;
        anyhow::Ok((layout, img))
    })
    .await??;
    ok(app)?;
    if action == "photo" {
        if let Some(target) = r.get("windowId") {
            let after = foreground(&engine.live_windows().await?, Some(target))?;
            ensure!(after == win, "Foreground changed during capture");
        }
        let (img, data) =
            tokio::task::spawn_blocking(move || encode_photo(&img).map(|data| (img, data)))
                .await??;
        ok(app)?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let v = json!({"ok":true,"width":img.width(),"height":img.height(),"frame":id,"data":STANDARD.encode(data),"clickable":s.interact && !win.is_null(),"windowId":win["windowId"]});
        state.lock().unwrap().capture.frame = Some(Photo {
            id,
            at: now(),
            win,
            windows: s.windows,
            layout,
            img,
        });
        return Ok(v);
    }
    let before = s.before.context("Fresh photo required")?;
    let drags = matches!(string(&r["gesture"]), "drag" | "drop");
    ensure!(
        before.layout == layout
            && same(&before.img, &img, &r["x"], &r["y"])
            && (!drags || same(&before.img, &img, &r["toX"], &r["toY"])),
        "Point not verified"
    );
    {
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
        let from = (
            pos("x", "width", x - t["x"].as_i64().unwrap()),
            pos("y", "height", y),
        );
        cmd.args([
            id.to_string(),
            win["pid"].to_string(),
            from.0.to_string(),
            from.1.to_string(),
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
                if let Some((dest, pid)) = s.destination {
                    cmd.arg(dest.to_string()).arg(pid.to_string());
                }
            }
        } else if !text.is_empty() {
            cmd.arg("1");
        }
        let held = (action == "gesture" && drags).then_some(from);
        // The pointer is the person's. It goes where the click is, and back. The picture was
        // compared after the wait above. When they did something since, it may be another place.
        ensure!(
            !engine.pause().await?,
            "The user was typing or clicking just now, so nothing was clicked. Take a new picture first."
        );
        let id = string(&win["windowId"]);
        engine.tabs_before(id).await?;
        let result = engine
            .with_pointer(cmd, text, held, r["gesture"] != "hover")
            .await?;
        ensure!(
            result["exitCode"] == 0,
            "Input unconfirmed. Inspect before continuing."
        );
        Ok(json!({"ok":true,"typed":!text.is_empty()}))
    }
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
    assert!(whole(&img, 4096).is_err());
    for width in [640, 960, 1280] {
        let data = whole(&img, width)?;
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
    // One that others cover has a picture of its own, and a protected one or none has not.
    let rows = [
        json!({"windowId":"w-1","app":"Browser","pid":42}),
        json!({"windowId":"w-2","focused":true,"app":"Notes","pid":7}),
        json!({"windowId":"w-3","app":"SecurityAgent","pid":9}),
    ];
    assert_eq!(behind(&rows, Some(&target))?, Some(&rows[0]));
    assert_eq!(behind(&rows, Some(&json!("w-2")))?, None);
    assert_eq!(behind(&rows, None)?, None);
    assert!(behind(&rows, Some(&json!("w-3"))).is_err());
    assert!(behind(&rows, Some(&json!("w-4"))).is_err());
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

#[test]
fn a_place_is_the_same_only_when_it_looks_so() {
    let img = RgbImage::from_fn(100, 60, |x, y| image::Rgb([x as u8, y as u8, 90]));
    let at =
        |img: &RgbImage, other: &RgbImage, x: i64, y: i64| same(img, other, &json!(x), &json!(y));
    assert!(at(&img, &img, 50, 30) && at(&img, &img, 0, 0) && at(&img, &img, 99, 59));
    // A blinking caret is no change. Another button is one.
    let mut caret = img.clone();
    (20..36).for_each(|y| caret[(50, y)] = image::Rgb([0, 0, 0]));
    assert!(at(&img, &caret, 50, 30));
    let mut button = img.clone();
    for (x, y) in (45..55).flat_map(|x| (25..35).map(move |y| (x, y))) {
        button[(x, y)] = image::Rgb([255, 255, 255]);
    }
    assert!(!at(&img, &button, 50, 30) && at(&img, &button, 5, 30));
    assert!(!at(&img, &img, 100, 30) && !at(&img, &img, 5, 60) && !at(&img, &img, -1, 3));
    assert!(!at(&img, &RgbImage::new(99, 60), 5, 5));
    assert!(!same(&img, &img, &V::Null, &json!(1)));
}
