//! The live picture of a screen, and the window that shows another computer's. Only what changed
//! is sent. What stands still is as sharp as the screen itself. When much moves at once a rough
//! draft comes first, and the sharp pieces follow as soon as they stand still.
use crate::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{RgbImage, codecs::jpeg::JpegEncoder};
use std::time::Instant;
use tokio::sync::Mutex as AsyncMutex;
use xcap::Monitor;

/// Pieces of the picture. A multiple of 8, so no seam is seen between two of them.
const PIECE: u32 = 128;
/// So many beside each other go as one.
const RUN: usize = 8;
const SHARP: u8 = 88;
const DRAFT: u8 = 55;
/// A request waits this long for something to change.
const LONG: Duration = Duration::from_millis(900);
const QUICK: Duration = Duration::from_millis(70);
const SLOW: Duration = Duration::from_millis(450);
/// Making the picture takes no longer than about this, also on a slow computer.
const WORK_MS: f64 = 160.;

#[derive(Clone, Copy, Default)]
struct Piece {
    mark: u64,
    sent: bool,
    sharp: bool,
}
/// What one viewer has of this screen.
#[derive(Default)]
pub struct Live {
    size: (u32, u32),
    pieces: Vec<Piece>,
    /// The answers are counted, so the viewer puts them together in order.
    n: u64,
    /// The viewer began anew with this number. What it asked for before that is not for it any more.
    run: V,
    /// The marks of the whole screen as it was read.
    raw: u64,
    pointer: Option<(i32, i32)>,
    /// What a sharp piece takes: bytes, and milliseconds.
    bytes: f64,
    work: f64,
    gap: Duration,
    took: Duration,
    last: Option<Instant>,
}
/// Where each screen is in the picture, and on the desktop: left, top, width and height.
#[derive(Default)]
struct Map {
    size: (u32, u32),
    screens: Vec<([f64; 4], [f64; 4])>,
}
#[derive(Default)]
pub struct View {
    live: Arc<AsyncMutex<Live>>,
    map: std::sync::Mutex<Map>,
    /// The person at the other computer did something: what it changed is wanted now.
    pub hurry: tokio::sync::Notify,
}
pub type Shared = Arc<View>;
impl View {
    /// A place in the picture, as parts of its width and height, on the desktop.
    pub fn spot(&self, x: f64, y: f64) -> Result<(f64, f64)> {
        let map = self.map.lock().unwrap();
        let (px, py) = (x * map.size.0 as f64, y * map.size.1 as f64);
        let near = |p: &[f64; 4]| (p[0] - px).max(px - p[0] - p[2]).max(0.);
        let (p, m) = map
            .screens
            .iter()
            .min_by(|a, b| near(&a.0).total_cmp(&near(&b.0)))
            .context("There is no picture of the screen yet. (WAIT)")?;
        // The last line of a screen still belongs to it.
        let on = |at: f64, from: f64, size: f64| ((at - from) / size).clamp(0., 1.);
        let to = |part: f64, from: f64, size: f64| from + (part * size).min(size - 1.);
        Ok((
            to(on(px, p[0], p[2]), m[0], m[2]),
            to(on(py, p[1], p[3]), m[1], m[3]),
        ))
    }
}

fn mix(h: u64, v: u64) -> u64 {
    (h.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95)
}
/// Tells two pictures apart, quickly. Any one change gives another mark.
fn mark(mut h: u64, bytes: &[u8]) -> u64 {
    let (words, rest) = bytes.as_chunks::<8>();
    for w in words {
        h = mix(h, u64::from_le_bytes(*w));
    }
    for b in rest {
        h = mix(h, *b as u64);
    }
    h
}
type Area = (u32, u32, u32, u32);
fn row(img: &RgbImage, (x, _, w, _): Area, y: u32) -> &[u8] {
    let at = 3 * (y as usize * img.width() as usize + x as usize);
    &img.as_raw()[at..][..3 * w as usize]
}
fn jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut data = vec![];
    JpegEncoder::new_with_quality(&mut data, quality).encode_image(img)?;
    Ok(data)
}
fn cut(img: &RgbImage, area: Area) -> Result<RgbImage> {
    let (_, y, w, h) = area;
    let mut out = Vec::with_capacity(3 * (w * h) as usize);
    for j in y..y + h {
        out.extend_from_slice(row(img, area, j));
    }
    RgbImage::from_raw(w, h, out).context("Invalid picture")
}

/// Which source lines make each line of a smaller picture: the first one, and the parts of 256.
fn shares(from: usize, to: usize) -> Vec<(usize, Vec<u32>)> {
    let step = from as f64 / to as f64;
    let one = |i: usize| {
        let (a, b) = (i as f64 * step, (i + 1) as f64 * step);
        let first = (a as usize).min(from - 1);
        let last = (b.ceil() as usize).clamp(first + 1, from);
        let part = |s: usize| (b.min(s as f64 + 1.) - a.max(s as f64)).max(0.) / step;
        let mut parts: Vec<u32> = (first..last)
            .map(|s| (part(s) * 256.).round() as u32)
            .collect();
        // Together they are the whole, so white stays white.
        let sum = parts.iter().sum::<u32>();
        let most = (0..parts.len()).max_by_key(|i| parts[*i]).unwrap_or(0);
        parts[most] = (parts[most] + 256).saturating_sub(sum);
        (first, parts)
    };
    (0..to).map(one).collect()
}
/// Puts a picture into `img` at `x`, made smaller. Every pixel of the source counts, so small text
/// stays readable. `D` is the bytes of one source pixel.
pub fn shrink<const D: usize>(
    src: &[u8],
    (sw, sh): (u32, u32),
    img: &mut RgbImage,
    (x, w, h): (u32, u32, u32),
) -> Result<()> {
    let size = |n: u32| n as usize;
    let (sw, sh, w, h, x) = (size(sw), size(sh), size(w), size(h), size(x));
    let stride = img.width() as usize;
    ensure!(
        w > 0
            && h > 0
            && x.checked_add(w).is_some_and(|n| n <= stride)
            && h <= img.height() as usize
            && sw >= w
            && sh >= h
            && src.len() == sw * sh * D,
        "Invalid picture"
    );
    let source = |y: usize| src[y * sw * D..][..sw * D].as_chunks::<D>().0;
    let lines = img.as_mut().chunks_exact_mut(3 * stride).take(h);
    let lines = lines.map(|l| l[3 * x..][..3 * w].as_chunks_mut::<3>().0);
    if (sw, sh) == (w, h) {
        for (y, line) in lines.enumerate() {
            for (to, p) in line.iter_mut().zip(source(y)) {
                *to = [p[0], p[1], p[2]];
            }
        }
        return Ok(());
    }
    let down = shares(sh, h);
    let (mut starts, mut parts) = (vec![], vec![]);
    for (first, some) in shares(sw, w) {
        starts.push((first, some.len()));
        parts.extend(some);
    }
    let mut sum = vec![[0u32; 3]; w];
    let mut narrow = vec![[0u32; 3]; w];
    let mut have = usize::MAX;
    for (line, (top, shares)) in lines.zip(&down) {
        sum.fill([0; 3]);
        for (k, share) in shares.iter().enumerate() {
            // Two lines of the picture can share one of the source.
            if have != top + k {
                have = top + k;
                let from = source(have);
                let mut parts = parts.as_slice();
                for (to, (first, many)) in narrow.iter_mut().zip(&starts) {
                    let (mine, rest) = parts.split_at(*many);
                    parts = rest;
                    let mut c = [0u32; 3];
                    for (p, part) in from[*first..][..*many].iter().zip(mine) {
                        c[0] += p[0] as u32 * part;
                        c[1] += p[1] as u32 * part;
                        c[2] += p[2] as u32 * part;
                    }
                    *to = c;
                }
            }
            for (to, c) in sum.as_flattened_mut().iter_mut().zip(narrow.as_flattened()) {
                *to += c * share;
            }
        }
        for (to, v) in line.as_flattened_mut().iter_mut().zip(sum.as_flattened()) {
            *to = ((v + 32768) >> 16) as u8;
        }
    }
    Ok(())
}

impl Live {
    fn area(&self, i: usize) -> Area {
        let (w, h) = self.size;
        let cols = w.div_ceil(PIECE);
        let (x, y) = (i as u32 % cols * PIECE, i as u32 / cols * PIECE);
        (x, y, PIECE.min(w - x), PIECE.min(h - y))
    }
    /// Neighbours in a row become one area.
    fn runs(&self, list: &[usize]) -> Vec<(Vec<usize>, Area)> {
        let mut out: Vec<(Vec<usize>, Area)> = vec![];
        for &i in list {
            let a = self.area(i);
            if let Some((all, last)) = out.last_mut()
                && all.len() < RUN
                && last.1 == a.1
                && last.0 + last.2 == a.0
            {
                all.push(i);
                last.2 += a.2;
            } else {
                out.push((vec![i], a));
            }
        }
        out
    }
    /// What the viewer needs to have this picture, in about `budget` bytes. Nothing when it has it.
    fn step(&mut self, img: &RgbImage, budget: usize) -> Result<Option<V>> {
        if self.size != img.dimensions() {
            self.size = img.dimensions();
            let (w, h) = self.size;
            let many = w.div_ceil(PIECE) * h.div_ceil(PIECE);
            self.pieces = vec![Piece::default(); many as usize];
        }
        let (mut changed, mut rough) = (vec![], vec![]);
        for i in 0..self.pieces.len() {
            let area = self.area(i);
            let now = (area.1..area.1 + area.3).fold(1, |h, y| mark(h, row(img, area, y)));
            let p = &mut self.pieces[i];
            if p.mark != now || !p.sent {
                *p = Piece {
                    mark: now,
                    ..Default::default()
                };
                changed.push(i);
            } else if !p.sharp {
                rough.push(i);
            }
        }
        if changed.is_empty() && rough.is_empty() {
            return Ok(None);
        }
        if self.bytes == 0. {
            (self.bytes, self.work) = (0.35 * (PIECE * PIECE) as f64, 1.);
        }
        let many = changed.len() as f64;
        let at_once = many * self.bytes <= budget as f64 && many * self.work <= WORK_MS;
        let mut out = json!({"w":self.size.0,"h":self.size.1});
        let (mut used, mut spent) = (0, 0.);
        if !at_once {
            let parts: Vec<Area> = self.runs(&changed).into_iter().map(|r| r.1).collect();
            let left = parts.iter().map(|a| a.0).min().unwrap_or(0);
            let top = parts.iter().map(|a| a.1).min().unwrap_or(0);
            let right = parts.iter().map(|a| a.0 + a.2).max().unwrap_or(0);
            let end = parts.iter().map(|a| a.1 + a.3).max().unwrap_or(0);
            let area = (left, top, right - left, end - top);
            let whole = cut(img, area)?;
            let small = (area.2.div_ceil(2), area.3.div_ceil(2));
            let mut draft = RgbImage::new(small.0, small.1);
            shrink::<3>(
                whole.as_raw(),
                whole.dimensions(),
                &mut draft,
                (0, small.0, small.1),
            )?;
            let data = jpeg(&draft, DRAFT)?;
            used += data.len();
            out["draft"] = json!({"at":area,"parts":parts,"jpeg":STANDARD.encode(data)});
            for i in &changed {
                self.pieces[*i].sent = true;
            }
        }
        // What came as a draft just now may move on. It gets sharp when it stands still.
        let must = if at_once { changed.len() } else { 0 };
        let mut list = if at_once { changed } else { vec![] };
        list.extend(rough);
        let mut tiles = vec![];
        let mut done = 0;
        for (all, area) in self.runs(&list) {
            if done >= must && (used >= budget || spent >= WORK_MS) && done > 0 {
                break;
            }
            let began = Instant::now();
            let data = jpeg(&cut(img, area)?, SHARP)?;
            let ms = began.elapsed().as_secs_f64() * 1000.;
            let n = all.len() as f64;
            self.bytes += (data.len() as f64 / n - self.bytes) * 0.2;
            self.work += (ms / n - self.work) * 0.2;
            used += data.len();
            spent += ms;
            done += all.len();
            tiles.push(json!({"x":area.0,"y":area.1,"jpeg":STANDARD.encode(data)}));
            for i in all {
                (self.pieces[i].sent, self.pieces[i].sharp) = (true, true);
            }
        }
        out["tiles"] = json!(tiles);
        Ok(Some(out))
    }
    /// Reads the screen and says what is new on it.
    fn take(&mut self, v: &V, map: &std::sync::Mutex<Map>) -> Result<Option<V>> {
        const NO: &str = "The screen there cannot be read right now. (SCREEN_UNAVAILABLE)";
        let mut all = Monitor::all().context(NO)?;
        all.sort_by_key(|m| !m.is_primary().unwrap_or(false));
        let many = all.len();
        ensure!((1..=16).contains(&many), NO);
        if v["screen"] != "all" {
            let i = v["screen"].as_u64().unwrap_or(0) as usize;
            all = vec![all.swap_remove(if i < many { i } else { 0 })];
        }
        let shots = all.iter().map(|m| m.capture_image());
        let shots = shots.collect::<Result<Vec<_>, _>>().context(NO)?;
        let full = (
            shots.iter().map(|s| s.width()).sum::<u32>(),
            shots.iter().map(|s| s.height()).max().unwrap_or(0),
        );
        ensure!(full.0 > 0 && full.1 > 0, NO);
        let side = |i: usize| (v["fit"][i].as_u64().unwrap_or(1280) as f64).clamp(320., 8192.);
        let scale = (side(0) / full.0 as f64)
            .min(side(1) / full.1 as f64)
            .min(1.);
        let scaled = |n: u32| (n as f64 * scale).round() as u32;
        let mut places = vec![];
        let mut x = 0;
        for s in &shots {
            let left = scaled(x);
            x += s.width();
            places.push((left, scaled(x) - left, scaled(s.height())));
        }
        let mut screens = vec![];
        for (m, (left, w, h)) in all.iter().zip(&places) {
            screens.push((
                [*left as f64, 0., *w as f64, *h as f64],
                [
                    m.x()? as f64,
                    m.y()? as f64,
                    m.width()? as f64,
                    m.height()? as f64,
                ],
            ));
        }
        let pointer = pointer().and_then(|(px, py)| {
            screens.iter().find_map(|(p, m)| {
                let (dx, dy) = (px - m[0], py - m[1]);
                ((0. ..m[2]).contains(&dx) && (0. ..m[3]).contains(&dy))
                    .then_some(((p[0] + dx / m[2] * p[2]) as i32, (dy / m[3] * p[3]) as i32))
            })
        });
        *map.lock().unwrap() = Map {
            size: (scaled(full.0), scaled(full.1)),
            screens,
        };
        let mut raw = mark(1, &[places.len() as u8]);
        for (s, p) in shots.iter().zip(&places) {
            raw = mix(raw, (p.1 as u64) << 32 | p.2 as u64);
            raw = mark(raw, s.as_raw());
        }
        let still = raw == self.raw && self.pieces.iter().all(|p| p.sharp);
        let moved = pointer != self.pointer;
        if still && !moved {
            return Ok(None);
        }
        let mut out = json!({});
        if !still {
            let mut img = RgbImage::new(scaled(full.0), scaled(full.1));
            for (s, p) in shots.iter().zip(&places) {
                shrink::<4>(s.as_raw(), s.dimensions(), &mut img, *p)?;
            }
            let budget = v["budget"].as_u64().unwrap_or(0).clamp(32 << 10, 2 << 20);
            match self.step(&img, budget as usize)? {
                Some(v) => out = v,
                None if !moved => {
                    self.raw = raw;
                    return Ok(None);
                }
                None => {}
            }
        }
        (self.raw, self.pointer) = (raw, pointer);
        out["full"] = json!(full);
        out["screens"] = json!(many);
        out["pointer"] = json!(pointer);
        Ok(Some(out))
    }
}
/// Where the mouse pointer is. It is in no picture of the screen.
fn pointer() -> Option<(f64, f64)> {
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        struct Point {
            x: f64,
            y: f64,
        }
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGEventCreate(source: *const std::ffi::c_void) -> *mut std::ffi::c_void;
            fn CGEventGetLocation(event: *mut std::ffi::c_void) -> Point;
        }
        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            fn CFRelease(v: *mut std::ffi::c_void);
        }
        unsafe {
            let event = CGEventCreate(std::ptr::null());
            if event.is_null() {
                return None;
            }
            let p = CGEventGetLocation(event);
            CFRelease(event);
            Some((p.x, p.y))
        }
    }
    #[cfg(windows)]
    {
        let mut p = ::windows::Win32::Foundation::POINT::default();
        unsafe { ::windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut p) }.ok()?;
        Some((p.x as f64, p.y as f64))
    }
}
/// Answers one request of a viewer: what is new on the screen, as soon as there is something.
/// `ok` says whether it may still see it.
pub async fn look(view: Shared, v: &V, ok: impl Fn() -> Result<()>) -> Result<V> {
    startup::in_use();
    let came = Instant::now();
    let mut live = view.live.clone().lock_owned().await;
    let first = v["first"] == true || live.n == 0;
    if first {
        *live = Default::default();
        live.run = v["run"].clone();
    }
    ensure!(live.run == v["run"], "An older request. (WAIT)");
    // Sound cannot wait for something to move.
    let long = if v["listen"] == true { LONG / 4 } else { LONG };
    let mut out = V::Null;
    loop {
        ok()?;
        if let Some(last) = live.last {
            let rest = live.gap.saturating_sub(last.elapsed());
            if tokio::time::timeout(rest, view.hurry.notified())
                .await
                .is_ok()
            {
                // An app needs a moment to show what it was told.
                live.gap = live.took.max(QUICK / 2);
                tokio::time::sleep(live.gap.saturating_sub(last.elapsed())).await;
            }
            ok()?;
        }
        let began = Instant::now();
        let (ask, seen) = (v.clone(), view.clone());
        let (back, new) = tokio::task::spawn_blocking(move || {
            let new = live.take(&ask, &seen.map);
            (live, new)
        })
        .await?;
        live = back;
        live.last = Some(began);
        // Never more than half of the time.
        live.took = began.elapsed();
        let took = live.took * 2;
        if let Some(new) = new? {
            live.gap = QUICK.max(took);
            out = new;
            break;
        }
        live.gap = (live.gap.max(QUICK).mul_f32(1.5)).min(SLOW).max(took);
        if came.elapsed() > long {
            break;
        }
    }
    // The person may have said no in the meantime.
    ok()?;
    live.n += 1;
    if out.is_null() {
        out = json!({});
    }
    out["n"] = json!(live.n);
    if first {
        out["first"] = json!(true);
    }
    out["ms"] = json!(came.elapsed().as_millis() as u64);
    Ok(out)
}

// ---------------------------------------------------------------- the window

/// The window for a help session. The others have the start of the computer's id in their label.
const SESSION: &str = "live-session";
pub fn is_window(label: &str) -> bool {
    label.starts_with("live-")
}
fn label(id: &str) -> String {
    format!("live-{}", id.chars().take(16).collect::<String>())
}
/// The windows for the screens of other computers, the oldest first.
fn windows(app: &App) -> Vec<tauri::WebviewWindow> {
    static OPENED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(vec![]);
    let mut all = app.webview_windows();
    let mut opened = OPENED.lock().unwrap();
    opened.retain(|l| all.contains_key(l));
    let new = all.keys().filter(|l| is_window(l) && !opened.contains(l));
    let new: Vec<_> = new.cloned().collect();
    opened.extend(new);
    opened.iter().filter_map(|l| all.remove(l)).collect()
}
/// How many next to each other, so that each screen is as large as it can be.
fn columns(n: usize, wide: f64, high: f64) -> usize {
    let size = |cols: usize| {
        let rows = n.div_ceil(cols);
        (wide / cols as f64 / 16.).min(high / rows as f64 / 10.)
    };
    (1..=n.max(1))
        .max_by(|a, b| size(*a).total_cmp(&size(*b)).then(b.cmp(a)))
        .unwrap_or(1)
}
/// Several screens lie side by side. One alone keeps its own size and place.
fn arrange(all: &[tauri::WebviewWindow]) -> Result<bool> {
    if all.len() < 2 {
        return Ok(false);
    }
    let on = match all[0].current_monitor()? {
        Some(m) => Some(m),
        None => all[0].primary_monitor()?,
    };
    let Some(m) = on else { return Ok(false) };
    let (area, gap) = (m.work_area(), 10. * m.scale_factor());
    let (wide, high) = (area.size.width as f64 - gap, area.size.height as f64 - gap);
    let cols = columns(all.len(), wide, high);
    let rows = all.len().div_ceil(cols);
    let (w, h) = (wide / cols as f64, high / rows as f64);
    for (i, one) in all.iter().enumerate() {
        let (outer, inner) = (one.outer_size()?, one.inner_size()?);
        let frame = |a: u32, b: u32| a.saturating_sub(b) as f64;
        let at = |n: usize, side: f64, from: i32| from + (gap + n as f64 * side).round() as i32;
        one.set_size(tauri::PhysicalSize::new(
            (w - gap - frame(outer.width, inner.width)).max(1.).round() as u32,
            (h - gap - frame(outer.height, inner.height))
                .max(1.)
                .round() as u32,
        ))?;
        one.set_position(tauri::PhysicalPosition::new(
            at(i % cols, w, area.position.x),
            at(i / cols, h, area.position.y),
        ))?;
    }
    Ok(true)
}
/// Opens the windows that show the screens of these linked computers, or of the one in the help
/// session (none).
pub fn show(app: &App, which: &[(Option<&str>, &str)]) -> Result<()> {
    let before = windows(app).len();
    let mut shown = vec![];
    for (id, name) in which {
        shown.push(made(app, *id, name)?);
    }
    let all = windows(app);
    if all.len() > before {
        arrange(&all)?;
    }
    for w in &shown {
        w.show()?;
        w.unminimize()?;
    }
    dock(app);
    // The front goes to one of them, once.
    shown.first().map_or(Ok(()), |w| Ok(w.set_focus()?))
}
type Place = (tauri::PhysicalPosition<i32>, tauri::PhysicalSize<u32>);
/// Where the person had the window of each computer when it was closed. It opens there again.
static PLACES: std::sync::Mutex<std::collections::BTreeMap<String, Place>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());
/// This window is about to close. Side by side with others it has no place of its own.
pub fn closing(app: &App, label: &str) {
    let Some(w) = app.get_webview_window(label) else {
        return;
    };
    let odd = [w.is_minimized(), w.is_maximized(), w.is_fullscreen()];
    if windows(app).len() > 1 || odd.into_iter().any(|o| o.unwrap_or(true)) {
        return;
    }
    if let (Ok(at), Ok(size)) = (w.outer_position(), w.inner_size()) {
        PLACES.lock().unwrap().insert(label.to_owned(), (at, size));
    }
}
/// Its place, unless the screen it was on is gone.
fn place_of(w: &tauri::WebviewWindow) -> Option<Place> {
    let place = PLACES.lock().unwrap().get(w.label()).copied()?;
    let on = |m: &tauri::Monitor| {
        let area = m.work_area();
        let there = |at: i32, from: i32, size: u32| at >= from - 8 && at + 200 < from + size as i32;
        there(place.0.x, area.position.x, area.size.width)
            && there(place.0.y, area.position.y, area.size.height)
    };
    let screens = w.available_monitors().ok()?;
    screens.iter().any(on).then_some(place)
}
fn made(app: &App, id: Option<&str>, name: &str) -> Result<tauri::WebviewWindow> {
    let label = id.map_or(SESSION.to_owned(), label);
    if app.get_webview_window(&label).is_none() {
        let page = tauri::WebviewUrl::App("live.html".into());
        let made = tauri::WebviewWindowBuilder::new(app, &label, page)
            .title(format!("{name} · Live"))
            .inner_size(1120., 660.)
            .min_inner_size(260., 170.)
            .center()
            .visible(false)
            .incognito(true)
            .build();
        match made {
            Ok(w) => {
                if let Some((at, size)) = place_of(&w) {
                    w.set_size(size)?;
                    w.set_position(at)?;
                }
            }
            // Two requests at once: the other one made it.
            Err(e) if app.get_webview_window(&label).is_none() => return Err(e.into()),
            Err(_) => {}
        }
    }
    app.get_webview_window(&label)
        .context("The window did not open")
}
/// Closes all of them. How many there were.
pub fn close_all(app: &App) -> usize {
    let all = windows(app);
    all.iter().for_each(|w| closing(app, w.label()));
    all.iter().filter(|w| w.destroy().is_ok()).count()
}
pub fn close(app: &App, id: Option<&str>) -> bool {
    let label = id.map_or(SESSION.to_owned(), label);
    closing(app, &label);
    let w = app.get_webview_window(&label);
    w.is_some_and(|w| w.destroy().is_ok())
}
/// The windows that have the mouse and keyboard of the other computer now, each with its number.
static HELD: std::sync::Mutex<Vec<(String, V)>> = std::sync::Mutex::new(vec![]);
/// This window was closed. Nothing stays held there.
pub fn gone(app: &App, label: &str) {
    dock(app);
    // The next one is only for looking, unless somebody asks for more again.
    WANTED.lock().unwrap().remove(label);
    let runs: Vec<V> = {
        let mut held = HELD.lock().unwrap();
        let its = held.extract_if(.., |(l, _)| l == label);
        its.map(|(_, run)| run).collect()
    };
    for run in runs {
        let (app, label) = (app.clone(), label.to_owned());
        tauri::async_runtime::spawn(async move {
            let v = json!({"run":run,"end":true});
            match label.strip_prefix("live-") {
                Some(id) if label != SESSION => drop(links::hand(&app, id, &v).await),
                _ => drop(in_session(&app, json!({"hand":v})).await),
            }
        });
    }
}
/// Windows that open with the mouse and keyboard of the other computer in hand.
static WANTED: std::sync::Mutex<std::collections::BTreeSet<String>> =
    std::sync::Mutex::new(std::collections::BTreeSet::new());
/// Opens the window, and the person uses that computer by hand in it.
pub fn control(app: &App, id: Option<&str>, name: &str) -> Result<()> {
    let label = id.map_or(SESSION.to_owned(), label);
    let open = app.get_webview_window(&label);
    // One that is open already does not ask again by itself.
    if open.is_none() {
        WANTED.lock().unwrap().insert(label);
    }
    show(app, &[(id, name)])?;
    if let Some(w) = open {
        w.eval("dispatchEvent(new Event('control'))")?;
    }
    Ok(())
}
/// The helper of a session may use everything there by hand only when both are allowed.
fn may_control(app: &App) -> Result<()> {
    let state = app.state::<State>();
    let c = state.lock().unwrap();
    ensure!(
        c.s.role == Role::Helper,
        "The help session has ended. (NO_SESSION)"
    );
    ensure!(
        c.s.grants["interact"] == true && c.s.grants["terminal"] == true || c.s.owner,
        "By hand you can do everything there, so the person has to allow both in Zoop: Use your apps, and Run commands. (NOT_ALLOWED)"
    );
    Ok(())
}
/// Asks the computer in the help session, for the window.
async fn in_session(app: &App, v: V) -> Result<V> {
    let asked = {
        let state = app.state::<State>();
        let mut c = state.lock().unwrap();
        ensure!(
            c.s.role == Role::Helper,
            "The help session has ended. (NO_SESSION)"
        );
        ensure!(
            !c.s.owner,
            "The person there has control now. The picture comes back when they give it to you. (PAUSED)"
        );
        ensure!(!c.s.paused, "The connection was lost. (CONNECTION_LOST)");
        c.s.authorize(Role::Helper, "visual")?;
        c.ask(app, "helper:look", json!({"ask":v}))?
    };
    // Without a reason in brackets it was cut off: control changed hands, for one.
    wait(app, asked, 20).await.map_err(|e| {
        let known = e.to_string().ends_with(')');
        if known { e } else { anyhow!("(WAIT)") }
    })
}
/// What the window asks for. It can do nothing else in Zoop.
pub async fn window(w: &tauri::WebviewWindow, ch: &str, a: &V) -> Result<V> {
    let app = w.app_handle();
    let id = w.label().strip_prefix("live-").unwrap_or_default();
    let session = w.label() == SESSION;
    match ch {
        "about" => {
            let name = if session {
                app.state::<State>().lock().unwrap().s.name.clone()
            } else {
                links::name_of(id)?
            };
            let control = WANTED.lock().unwrap().remove(w.label());
            Ok(json!({"name":name,"control":control,"platform":hand::PLATFORM}))
        }
        // The person wants to use that computer by hand.
        "control" if session => may_control(app).map(|()| V::Null),
        "control" => links::hand_ready(app, id).await.map(|()| V::Null),
        "hand" => {
            let mut v = json!({});
            for k in ["run", "n", "do", "end"] {
                v[k] = a[0][k].clone();
            }
            {
                let mut held = HELD.lock().unwrap();
                match v["end"] == true {
                    true => held.retain(|(l, run)| l != w.label() || *run != v["run"]),
                    false if held.iter().any(|(_, run)| *run == v["run"]) => {}
                    false => held.push((w.label().to_owned(), v["run"].clone())),
                }
            }
            let mut done = if session {
                may_control(app)?;
                in_session(app, json!({"hand":v})).await
            } else {
                links::hand(app, id, &v).await
            }?;
            // What was copied there can be pasted here.
            if let Some(text) = done["copied"].as_str().filter(|t| t.len() <= 1 << 20) {
                arboard::Clipboard::new()?.set_text(text)?;
                done = json!({"copied":true});
            }
            Ok(done)
        }
        "pull" => {
            let mut v = json!({});
            for k in ["run", "fit", "budget", "first", "screen", "listen", "again"] {
                if let Some(x) = a[0].get(k) {
                    v[k] = x.clone();
                }
            }
            if !session {
                return links::look(app, id, v).await;
            }
            in_session(app, v).await
        }
        // The window gets the shape of the screen in it, as large as there is room.
        "shape" => {
            if windows(app).len() > 1 {
                return Ok(V::Null);
            }
            let side = |i: usize| a[i].as_f64().filter(|n| (100. ..60000.).contains(n));
            let (wide, high) = (side(0).context("Width")?, side(1).context("Height")?);
            if let Some(m) = w.current_monitor()? {
                let area = m.work_area();
                let room = |n: u32| n as f64 * 0.86;
                let kept = place_of(w);
                let k = match kept {
                    Some((_, size)) => (size.width as f64 / wide)
                        .min(area.size.width as f64 / wide)
                        .min(area.size.height as f64 / high),
                    None => (room(area.size.width) / wide)
                        .min(room(area.size.height) / high)
                        .min(m.scale_factor().max(1.)),
                };
                w.set_size(tauri::PhysicalSize::new(
                    (wide * k).round() as u32,
                    (high * k).round() as u32,
                ))?;
                if kept.is_none() {
                    w.center()?;
                }
            }
            Ok(V::Null)
        }
        _ => bail!("Forbidden"),
    }
}
/// What an agent asks for: the window opens, to look or to use that computer by hand, or closes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wanted {
    Close,
    Look,
    Control,
}
pub fn wanted(request: &V) -> Option<Wanted> {
    (request["op"] == "visual" && request["action"] == "watch").then(|| {
        match (request["stop"] == true, request["control"] == true) {
            (true, _) => Wanted::Close,
            (_, true) => Wanted::Control,
            _ => Wanted::Look,
        }
    })
}
pub fn session(app: &App, want: Wanted) -> Result<V> {
    let open = want != Wanted::Close;
    let name = {
        let state = app.state::<State>();
        let c = state.lock().unwrap();
        if open {
            ensure!(
                c.s.role == Role::Helper,
                "There is no help session. For a linked computer use zoop on \"NAME\" watch. (NO_SESSION)"
            );
            ensure!(
                c.s.grants["view"] == true || c.s.owner,
                "The person there has not allowed you to see the windows. (NOT_ALLOWED)"
            );
        }
        c.s.name.clone()
    };
    if !open {
        return Ok(json!({"ok":true,"watching":false,"closed":close(app, None)}));
    }
    const ASKED: &str = "The person there is asked once to share the screen.";
    if want == Wanted::Control {
        may_control(app)?;
        control(app, None, &name)?;
        return Ok(in_hand(&name, ASKED));
    }
    show(app, &[(None, &name)])?;
    Ok(opened(&name, ASKED))
}
pub fn in_hand(name: &str, more: &str) -> V {
    json!({"ok":true,"watching":name,"control":true,"next":format!(
        "{more} A window on this computer shows the screen of {name}. Your user can use its mouse and keyboard there by hand now. Leave that computer alone until they are done."
    ).trim_start()})
}
pub fn opened(name: &str, more: &str) -> V {
    let mut next = format!(
        "A window on this computer shows the screen of {name} live, for your user to look at. Go on with the task as usual. Add --stop to close it (stop: true in remote_visual)."
    );
    if !more.is_empty() {
        next = format!("{more} {next}");
    }
    json!({"ok":true,"watching":name,"next":next})
}
/// On a Mac Zoop is in the Dock while one of its windows is open.
pub fn dock(app: &App) {
    #[cfg(target_os = "macos")]
    {
        let open = |(l, w): (&String, &tauri::WebviewWindow)| {
            l != "banner" && w.is_visible().unwrap_or(false)
        };
        let _ = app.set_activation_policy(if app.webview_windows().iter().any(open) {
            tauri::ActivationPolicy::Regular
        } else {
            tauri::ActivationPolicy::Accessory
        });
    }
    #[cfg(windows)]
    let _ = app;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn screens_side_by_side_are_as_large_as_they_can_be() {
        let on = |n| columns(n, 1512., 900.);
        assert_eq!([1, 2, 3, 4, 5, 6, 9].map(on), [1, 2, 2, 2, 3, 3, 3]);
        assert_eq!([1, 2, 3].map(|n| columns(n, 900., 1512.)), [1, 1, 1]);
        assert_eq!(columns(3, 3440., 1400.), 3);
    }

    /// Something like a page of text: dark strokes on white, thin as real letters.
    fn page(w: u32, h: u32, shift: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let y = y + shift;
            let letter = (x / 7).wrapping_mul(2654435761) ^ (y / 16).wrapping_mul(40503);
            let ink = y % 16 < 10 && x % 7 < 5 && letter.rotate_left(x % 7 + y % 16) & 3 == 0;
            image::Rgb(if ink { [20, 24, 30] } else { [255, 255, 255] })
        })
    }
    /// The window of the viewer, in short.
    struct Viewer(RgbImage);
    impl Viewer {
        fn put(&mut self, v: &V) -> Result<()> {
            let size = |k| v[k].as_u64().unwrap() as u32;
            if self.0.dimensions() != (size("w"), size("h")) {
                self.0 = RgbImage::new(size("w"), size("h"));
            }
            let open = |v: &V| -> Result<RgbImage> {
                Ok(image::load_from_memory(&STANDARD.decode(string(&v["jpeg"]))?)?.into_rgb8())
            };
            if v["draft"].is_object() {
                let at: Area = serde_json::from_value(v["draft"]["at"].clone())?;
                let small = open(&v["draft"])?;
                let parts: Vec<Area> = serde_json::from_value(v["draft"]["parts"].clone())?;
                for (x, y, w, h) in parts {
                    for (i, j) in (x..x + w).flat_map(|i| (y..y + h).map(move |j| (i, j))) {
                        let from = ((i - at.0) / 2, (j - at.1) / 2);
                        self.0[(i, j)] = small[from];
                    }
                }
            }
            for t in v["tiles"].as_array().unwrap() {
                let (x, y) = (
                    t["x"].as_u64().unwrap() as u32,
                    t["y"].as_u64().unwrap() as u32,
                );
                let tile = open(t)?;
                for (i, j, p) in tile.enumerate_pixels() {
                    self.0[(x + i, y + j)] = *p;
                }
            }
            Ok(())
        }
        /// The mean difference of a colour, of 255.
        fn off(&self, img: &RgbImage) -> f64 {
            let all = self.0.as_raw().iter().zip(img.as_raw());
            all.map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / img.as_raw().len() as f64
        }
    }
    fn bytes(v: &V) -> usize {
        let one = |v: &V| string(&v["jpeg"]).len() * 3 / 4;
        one(&v["draft"])
            + v["tiles"]
                .as_array()
                .unwrap()
                .iter()
                .map(one)
                .sum::<usize>()
    }

    #[test]
    fn a_still_screen_gets_sharp_and_then_costs_nothing() -> Result<()> {
        let img = page(1500, 900, 0);
        let mut live = Live::default();
        let mut viewer = Viewer(RgbImage::new(1, 1));
        let budget = 120_000;
        // The whole screen is there at once, rough. No answer is much larger than asked for.
        let first = live.step(&img, budget)?.context("Nothing")?;
        assert!(first["draft"].is_object());
        viewer.put(&first)?;
        let rough = viewer.off(&img);
        let mut turns = 0;
        while let Some(v) = live.step(&img, budget)? {
            assert!(
                v.get("draft").is_none() && bytes(&v) < 2 * budget,
                "{turns}"
            );
            viewer.put(&v)?;
            turns += 1;
            ensure!(turns < 60);
        }
        let sharp = viewer.off(&img);
        assert!(sharp < 3. && sharp * 3. < rough, "{sharp} of {rough}");
        assert!(live.step(&img, budget)?.is_none());
        Ok(())
    }
    #[test]
    fn a_small_change_is_one_small_sharp_answer() -> Result<()> {
        let mut img = page(1500, 900, 0);
        let mut live = Live::default();
        let mut viewer = Viewer(RgbImage::new(1, 1));
        while let Some(v) = live.step(&img, 2 << 20)? {
            viewer.put(&v)?;
        }
        // The last piece in the corner, which is no full one, and a letter somewhere.
        img[(1499, 899)] = image::Rgb([200, 0, 0]);
        for x in 300..306 {
            img[(x, 301)] = image::Rgb([0, 90, 0]);
        }
        let v = live.step(&img, 120_000)?.context("Nothing")?;
        assert!(v.get("draft").is_none());
        assert_eq!(v["tiles"].as_array().unwrap().len(), 2);
        assert!(bytes(&v) < 40_000);
        viewer.put(&v)?;
        assert!(viewer.0[(1499, 899)][0] > 120 && viewer.off(&img) < 3.);
        assert!(live.step(&img, 120_000)?.is_none());
        Ok(())
    }
    #[test]
    fn a_moving_page_comes_as_drafts_and_ends_sharp() -> Result<()> {
        let mut live = Live::default();
        let mut viewer = Viewer(RgbImage::new(1, 1));
        let budget = 100_000;
        for shift in 0..5 {
            let v = live.step(&page(1500, 900, shift * 9), budget)?;
            let v = v.context("Nothing")?;
            assert!(v["draft"].is_object() && bytes(&v) < 3 * budget);
            viewer.put(&v)?;
        }
        let end = page(1500, 900, 36);
        while let Some(v) = live.step(&end, budget)? {
            viewer.put(&v)?;
        }
        assert!(viewer.off(&end) < 3.);
        // Another size starts over.
        let v = live.step(&page(700, 420, 0), 2 << 20)?.context("Nothing")?;
        viewer.put(&v)?;
        assert_eq!(viewer.0.dimensions(), (700, 420));
        Ok(())
    }
    #[test]
    fn smaller_pictures_use_every_pixel() -> Result<()> {
        for (from, to) in [(1920, 1280), (3456, 1728), (1000, 999), (7, 1), (5, 5)] {
            let all = shares(from, to);
            assert_eq!(all.len(), to);
            for (first, parts) in &all {
                assert_eq!(parts.iter().sum::<u32>(), 256, "{from} {to}");
                assert!(first + parts.len() <= from);
            }
            let used: std::collections::BTreeSet<_> = all
                .iter()
                .flat_map(|(first, parts)| *first..first + parts.len())
                .collect();
            assert_eq!(used.len(), from);
        }
        // White stays white and a thin line is still seen.
        let mut src = vec![255u8; 9 * 9 * 4];
        for y in 0..9 {
            src[(y * 9 + 4) * 4..][..3].fill(0);
        }
        let mut img = RgbImage::new(4, 3);
        shrink::<4>(&src, (9, 9), &mut img, (1, 3, 3))?;
        assert_eq!(img[(0, 0)].0, [0; 3]);
        assert_eq!(img[(1, 1)].0, [255; 3]);
        assert_eq!(img[(3, 2)].0, [255; 3]);
        assert!((160..180).contains(&img[(2, 1)][0]));
        assert!(shrink::<4>(&src, (9, 9), &mut img, (2, 3, 3)).is_err());
        assert!(shrink::<4>(&src, (9, 8), &mut img, (0, 3, 3)).is_err());
        Ok(())
    }
    #[test]
    fn only_a_wish_to_watch_opens_the_window() {
        assert_eq!(
            wanted(&json!({"op":"visual","action":"watch"})),
            Some(Wanted::Look)
        );
        assert_eq!(
            wanted(&json!({"op":"visual","action":"watch","stop":true})),
            Some(Wanted::Close)
        );
        assert_eq!(wanted(&json!({"op":"visual","action":"photo"})), None);
        assert!(is_window(SESSION) && is_window(&label(&"a1".repeat(32))) && !is_window("main"));
    }
    /// The answers for the pictures in a folder, for the page to be looked at without a computer.
    #[test]
    #[ignore = "set ZOOP_FRAMES to a folder with 1.jpg, 2.jpg and so on"]
    fn frames() -> Result<()> {
        let dir = PathBuf::from(std::env::var_os("ZOOP_FRAMES").context("ZOOP_FRAMES")?);
        let mut live = Live::default();
        let mut all = vec![];
        for i in 1.. {
            let Ok(data) = fs::read(dir.join(format!("{i}.jpg"))) else {
                break;
            };
            let img = image::load_from_memory(&data)?.into_rgb8();
            fs::write(
                dir.join(format!("{i}.old.jpg")),
                capture::whole(&img, 1280)?,
            )?;
            while let Some(mut v) = live.step(&img, 200_000)? {
                (v["picture"], v["bytes"]) = (json!(i), json!(bytes(&v)));
                all.push(v);
            }
        }
        fs::write(dir.join("frames.json"), serde_json::to_vec(&all)?)?;
        Ok(())
    }
    #[test]
    #[ignore = "what a whole screen costs in the optimized program"]
    fn cost() -> Result<()> {
        let src = image::DynamicImage::ImageRgb8(page(3456, 2234, 0)).into_rgba8();
        for (name, w, h) in [
            ("half", 1728, 1117),
            ("near", 2600, 1681),
            ("same", 3456, 2234),
        ] {
            let t = Instant::now();
            let m = mark(1, src.as_raw());
            let marked = t.elapsed();
            let mut img = RgbImage::new(w, h);
            shrink::<4>(src.as_raw(), src.dimensions(), &mut img, (0, w, h))?;
            let shrunk = t.elapsed() - marked;
            let mut live = Live::default();
            let v = live.step(&img, 2 << 20)?.context("Nothing")?;
            let step = t.elapsed() - marked - shrunk;
            println!(
                "{name} {m:x}: marks {marked:?}, smaller {shrunk:?}, first {step:?}, {} KB, draft {}",
                bytes(&v) >> 10,
                v["draft"].is_object()
            );
            let t = Instant::now();
            let mut sum = 0;
            let mut turns = 0;
            while let Some(v) = live.step(&img, 2 << 20)? {
                sum += bytes(&v);
                turns += 1;
            }
            println!(
                "  sharp in {turns} turns, {:?}, {} KB",
                t.elapsed(),
                sum >> 10
            );
        }
        Ok(())
    }
}
