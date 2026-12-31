//! The mouse and keyboard of a person at another computer, used on this one. Only the window that
//! shows the live screen sends it, never an agent, and it counts as a person at work here.
use crate::*;
use std::time::Instant;

pub const PLATFORM: &str = if cfg!(windows) { "win32" } else { "darwin" };
/// A button never stays down when nothing comes any more.
const SILENT: Duration = Duration::from_secs(2);
/// How long a step waits for the one before it.
const LATE: Duration = Duration::from_millis(1500);

#[derive(Default)]
struct Now {
    /// The window began anew with this number.
    run: V,
    next: u64,
    /// The button that is down, and where the pointer is.
    held: Option<(i32, f64, f64)>,
    last: Option<Instant>,
    /// Less than one notch of the wheel.
    #[cfg(windows)]
    rest: (f64, f64),
}
#[derive(Default)]
pub struct Hand {
    now: Mutex<Now>,
    turn: tokio::sync::Notify,
}
pub type Shared = Arc<Hand>;
impl Drop for Hand {
    fn drop(&mut self) {
        end(self);
    }
}

impl Now {
    fn let_go(&mut self) {
        if let Some((button, x, y)) = self.held.take() {
            let _ = native::mouse(2, x, y, button, -1, 1, 0);
        }
    }
}
/// Which part of the wheel's way is sent now, in whole notches, and what stays for later.
#[cfg(any(windows, test))]
fn notches(rest: &mut f64, pixels: f64) -> i32 {
    // A browser moves about 100 pixels for one notch.
    let all = *rest + pixels * 1.2;
    let sent = (all / 120.).trunc() * 120.;
    *rest = all - sent;
    sent as i32
}
/// One thing the person did. `spot` turns a place in the picture into one on the screen.
fn act(now: &mut Now, a: &V, spot: &impl Fn(f64, f64) -> Result<(f64, f64)>) -> Result<()> {
    let n = |i: usize| a[i].as_f64().filter(|n| n.is_finite());
    let at = || spot(n(1).context("Place")?, n(2).context("Place")?);
    let whole = |i: usize| n(i).unwrap_or(0.) as i32;
    match string(&a[0]) {
        "m" => {
            let (x, y) = at()?;
            let held = now.held.map_or(-1, |h| h.0);
            if let Some(h) = &mut now.held {
                (h.1, h.2) = (x, y);
            }
            native::mouse(0, x, y, 0, held, 0, 0)
        }
        // Without a picture the place is not known, and the button comes up where it is.
        "u" if at().is_err() => {
            now.let_go();
            Ok(())
        }
        kind @ ("d" | "u") => {
            let (x, y) = at()?;
            let (button, clicks, flags) = (whole(3), whole(4).clamp(1, 3), whole(5));
            ensure!((0..=2).contains(&button), "No such button");
            if kind == "d" {
                now.let_go();
                native::mouse(1, x, y, button, -1, clicks, flags)?;
                now.held = Some((button, x, y));
                return Ok(());
            }
            // It was let go already when nothing came for a while.
            if now.held.take().is_none_or(|h| h.0 != button) {
                return Ok(());
            }
            native::mouse(2, x, y, button, -1, clicks, flags)
        }
        "w" => {
            let (x, y) = at()?;
            native::mouse(0, x, y, 0, -1, 0, 0)?;
            let way = |i| n(i).unwrap_or(0.).clamp(-4000., 4000.);
            #[cfg(windows)]
            {
                let across = notches(&mut now.rest.0, way(3));
                let down = notches(&mut now.rest.1, way(4));
                if (across, down) == (0, 0) {
                    return Ok(());
                }
                native::wheel(across, -down, whole(5))
            }
            #[cfg(target_os = "macos")]
            native::wheel(-way(3) as i32, -way(4) as i32, whole(5))
        }
        "t" => {
            let text = string(&a[1]);
            ensure!(text.len() <= 16_000, "Too much at once");
            for (i, line) in text.split('\n').enumerate() {
                if i > 0 {
                    native::key("return")?;
                }
                let line = line.trim_end_matches('\r');
                if !line.is_empty() {
                    native::text(line)?;
                }
            }
            Ok(())
        }
        "k" => {
            let combo = string(&a[1]);
            ensure!(!combo.is_empty() && combo.len() <= 40, "No such key");
            native::key(combo)
        }
        // What was copied where the person is, and pasted here.
        "p" => {
            arboard::Clipboard::new()?.set_text(string(&a[1]))?;
            native::key(if cfg!(windows) { "ctrl+v" } else { "cmd+v" })
        }
        _ => bail!("Unknown step"),
    }
}
/// What was copied here just now, for the person's own computer.
fn copied(combo: &str, before: V) -> Result<V> {
    let copies = ["cmd+c", "cmd+x", "ctrl+c", "ctrl+x"].contains(&combo);
    if !copies {
        return Ok(V::Null);
    }
    #[cfg(target_os = "macos")]
    {
        // macOS asks its user before an app reads what was copied. What is selected needs no question.
        Ok(before)
    }
    #[cfg(windows)]
    {
        let changed = || before != native::copies();
        for _ in 0..20 {
            if changed() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        if !changed() {
            return Ok(V::Null);
        }
        // The app that copied it may still hold it.
        for _ in 0..10 {
            match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                Ok(text) if text.len() <= 1 << 20 => return Ok(json!(text)),
                Ok(_) | Err(arboard::Error::ContentNotAvailable) => return Ok(V::Null),
                Err(_) => std::thread::sleep(Duration::from_millis(30)),
            }
        }
        Ok(V::Null)
    }
}
fn before_copy(combo: &str) -> V {
    #[cfg(target_os = "macos")]
    return match combo {
        "cmd+c" | "cmd+x" => native::selected().map_or(V::Null, |s| json!(s)),
        _ => V::Null,
    };
    #[cfg(windows)]
    {
        let _ = combo;
        native::copies()
    }
}
/// Does what the person did, each step once and in order.
pub async fn work(
    hand: Shared,
    view: live::Shared,
    v: &V,
    ok: impl Fn() -> Result<()>,
) -> Result<V> {
    let n = v["n"].as_u64().context("Number")?;
    let steps = v["do"].as_array().context("Steps")?.clone();
    ensure!(steps.len() <= 128, "Too much at once");
    let until = tokio::time::Instant::now() + LATE;
    loop {
        let turn = hand.turn.notified();
        tokio::pin!(turn);
        turn.as_mut().enable();
        ok()?;
        {
            let mut now = hand.now.lock().unwrap();
            ensure!(!v["run"].is_null(), "Which window");
            if n == 0 && now.run != v["run"] {
                now.let_go();
                *now = Now {
                    run: v["run"].clone(),
                    ..Default::default()
                };
            }
            ensure!(now.run == v["run"], "The window began anew. (WAIT)");
            if n < now.next {
                return Ok(json!({"platform":PLATFORM}));
            }
            if n == now.next {
                break;
            }
        }
        tokio::time::timeout_at(until, turn)
            .await
            .context("A step was lost on the way. (WAIT)")?;
    }
    let (mine, seen, run) = (hand.clone(), view.clone(), v["run"].clone());
    let done = tokio::task::spawn_blocking(move || {
        let mut now = mine.now.lock().unwrap();
        // Stop can have come in between, and then nothing goes down any more.
        ensure!(now.run == run, "The window began anew. (WAIT)");
        now.next = n + 1;
        now.last = Some(Instant::now());
        let combo = steps
            .last()
            .filter(|a| a[0] == "k")
            .map(|a| string(&a[1]).to_owned())
            .unwrap_or_default();
        let before = before_copy(&combo);
        let mut done = Ok(());
        for a in &steps {
            done = act(&mut now, a, &|x, y| seen.spot(x, y));
            if done.is_err() {
                break;
            }
        }
        let held = now.held.is_some();
        drop(now);
        done.and_then(|()| copied(&combo, before))
            .map(|copied| (copied, held))
    })
    .await?;
    hand.turn.notify_waiters();
    // What it changed is looked at now, not a moment later.
    view.hurry.notify_one();
    let (copied, held) = done?;
    if held {
        watch(&hand);
    }
    Ok(match copied {
        // The first one tells which keys that computer has.
        V::Null if n == 0 => json!({"platform":PLATFORM}),
        V::Null => json!({}),
        text => json!({"copied":text}),
    })
}
/// Lets go of the button when the other computer is not heard any more.
fn watch(hand: &Shared) {
    let hand = Arc::downgrade(hand);
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let Some(hand) = hand.upgrade() else { return };
            let mut now = hand.now.lock().unwrap();
            if now.held.is_none() {
                return;
            }
            if now.last.is_none_or(|at| at.elapsed() > SILENT) {
                now.let_go();
                return;
            }
        }
    });
}
/// The window there gave the mouse back, or was closed. What of it is still on the way comes too late.
pub fn over(hand: &Hand, run: &V) {
    let mut now = hand.now.lock().unwrap();
    if !run.is_null() && now.run == *run {
        now.let_go();
        now.run = V::Null;
        drop(now);
        hand.turn.notify_waiters();
    }
}
/// It is over: nothing stays held here.
pub fn end(hand: &Hand) {
    hand.now.lock().unwrap().let_go();
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::ffi::{CStr, CString, c_char, c_int};
    unsafe extern "C" {
        fn zoop_hand_mouse(
            kind: c_int,
            x: f64,
            y: f64,
            button: c_int,
            held: c_int,
            clicks: c_int,
            flags: c_int,
        ) -> c_int;
        fn zoop_hand_wheel(dx: c_int, dy: c_int, flags: c_int) -> c_int;
        fn zoop_hand_text(text: *const c_char) -> c_int;
        fn zoop_hand_key(combo: *const c_char) -> c_int;
        fn zoop_hand_selected() -> *mut c_char;
        fn free(p: *mut std::ffi::c_void);
    }
    fn sent(done: c_int) -> Result<()> {
        ensure!(done == 1, "The Mac there did not take it.");
        Ok(())
    }
    pub fn mouse(
        kind: i32,
        x: f64,
        y: f64,
        button: i32,
        held: i32,
        clicks: i32,
        flags: i32,
    ) -> Result<()> {
        sent(unsafe { zoop_hand_mouse(kind, x, y, button, held, clicks, flags) })
    }
    pub fn wheel(dx: i32, dy: i32, flags: i32) -> Result<()> {
        sent(unsafe { zoop_hand_wheel(dx, dy, flags) })
    }
    pub fn text(text: &str) -> Result<()> {
        let text = CString::new(text)?;
        sent(unsafe { zoop_hand_text(text.as_ptr()) })
    }
    pub fn key(combo: &str) -> Result<()> {
        let c = CString::new(combo)?;
        ensure!(
            unsafe { zoop_hand_key(c.as_ptr()) } == 1,
            "The keyboard there has no such key."
        );
        Ok(())
    }
    pub fn selected() -> Option<String> {
        let p = unsafe { zoop_hand_selected() };
        if p.is_null() {
            return None;
        }
        let text = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
        unsafe { free(p.cast()) };
        Some(text).filter(|t| !t.is_empty() && t.len() <= 1 << 20)
    }
}
#[cfg(windows)]
mod native {
    use super::*;
    use crate::windows::person;
    pub fn mouse(
        kind: i32,
        x: f64,
        y: f64,
        button: i32,
        _held: i32,
        _clicks: i32,
        flags: i32,
    ) -> Result<()> {
        person::hand_mouse(kind, x, y, button, flags)
    }
    pub use person::{hand_key as key, hand_text as text, hand_wheel as wheel};
    /// Changes each time something is copied.
    pub fn copies() -> V {
        json!(unsafe { ::windows::Win32::System::DataExchange::GetClipboardSequenceNumber() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_goes_in_whole_notches() {
        let mut rest = 0.;
        assert_eq!(notches(&mut rest, 100.), 120);
        assert_eq!(
            [20., 30., 40., 20.].map(|p| notches(&mut rest, p)),
            [0, 0, 0, 120]
        );
        assert_eq!(notches(&mut rest, -120.), -120);
        assert!(rest.abs() < 120.);
    }
    /// Steps that come in the wrong order wait for each other, and none is done twice. Steps
    /// without anything in them touch nothing here.
    #[tokio::test]
    async fn each_step_once_and_in_order() {
        let hand = Shared::default();
        let go = |n: u64, run: u64| {
            let hand = hand.clone();
            let v = json!({"run":run,"n":n,"do":[]});
            async move { work(hand, Default::default(), &v, || Ok(())).await }
        };
        assert!(go(1, 7).await.is_err());
        let (second, first) = tokio::join!(go(1, 7), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            go(0, 7).await
        });
        assert!(second.is_err()); // It came before anybody knew of this window.
        assert!(first.is_ok());
        let (third, second) = tokio::join!(go(2, 7), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            go(1, 7).await
        });
        assert!(third.is_ok() && second.is_ok());
        assert!(go(1, 7).await.is_ok());
        assert_eq!(hand.now.lock().unwrap().next, 3);
        assert!(go(0, 8).await.is_ok());
        assert!(go(3, 7).await.is_err());
        let no = json!({"run":8,"n":1,"do":[["m",0.5,0.5]]});
        let done = work(hand.clone(), Default::default(), &no, || Ok(())).await;
        assert!(done.unwrap_err().to_string().contains("(WAIT)")); // No picture yet.
        // The window gives it back. Only that one can, and what comes after it is too late.
        over(&hand, &json!(7));
        assert!(go(2, 8).await.is_ok());
        over(&hand, &json!(8));
        assert!(go(3, 8).await.is_err());
        assert!(go(0, 9).await.is_ok());
    }
}
