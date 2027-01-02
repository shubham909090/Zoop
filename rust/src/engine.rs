#[path = "flow.rs"]
mod flow;
use crate::{validation::browser, *};
use regex::Regex;
use std::collections::{HashSet, VecDeque};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tempfile::TempDir;
/// agent-desktop refuses a state root that other users can read (PERM_DENIED),
/// and tempfile creates directories 0755 by default.
fn private_home() -> std::io::Result<TempDir> {
    let b = tempfile::Builder::new();
    #[cfg(unix)]
    let b = {
        use std::os::unix::fs::PermissionsExt;
        let mut b = b;
        b.permissions(std::fs::Permissions::from_mode(0o700));
        b
    };
    b.tempdir()
}
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::Command,
    sync::{Mutex as AsyncMutex, Semaphore, watch},
};

const ICON: &str = "Nothing was clicked: Finder takes no click on an icon that is out of view. Press cmd+2 to show the files as a list, then click it there.";

#[derive(Debug)]
struct InputRefusal(V);
impl std::fmt::Display for InputRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (says, code) = (string(&self.0["message"]), string(&self.0["code"]));
        // A step that ran out of time can have been done, so it is said when it was not begun.
        let sent = if code == "TIMEOUT" && self.0["disposition"]["delivery"] == "not_delivered" {
            ". Nothing was sent"
        } else {
            ""
        };
        write!(f, "{}{sent} ({code})", says.trim_end_matches('.'))
    }
}
impl std::error::Error for InputRefusal {}

/// What the desktop said when it refused, or null.
fn refused(done: &Result<V>) -> &V {
    let e = done.as_ref().err().and_then(|e| e.downcast_ref());
    e.map_or(&V::Null, |InputRefusal(v)| v)
}
/// The desktop could not tell this button from its twins, and did nothing. Its row can.
#[cfg(windows)]
async fn in_its_row(
    done: Result<V>,
    twins: &HashMap<String, rows::Twin>,
    reference: &str,
    id: &str,
    act: crate::windows::Act,
    cancel: watch::Receiver<bool>,
) -> Result<V> {
    let e = refused(&done);
    if e["code"] != "AMBIGUOUS_TARGET" || e["disposition"]["delivery"] != "not_delivered" {
        return done;
    }
    let (Some(twin), Some(wid)) = (twins.get(reference).cloned(), window_number(id)) else {
        return done;
    };
    let go = move || system::safe() && !*cancel.borrow();
    // What opens a menu can answer when that is closed again.
    let acted = system::answer(move || crate::windows::act_on_twin(wid, &twin, &act, &go)).await;
    match acted.unwrap_or(Ok(false)) {
        Ok(sent) => Ok(json!({
            "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"Row"}],
            "disposition": {"delivery": if sent { "delivered_unverified" } else { "unknown" }},
        })),
        // Nothing was done. The first refusal says so, and this one says why.
        Err(why) => done.map_err(|e| match e.downcast::<InputRefusal>() {
            Ok(InputRefusal(mut v)) => {
                v["message"] = json!(format!("{} ({why})", string(&v["message"])));
                InputRefusal(v).into()
            }
            Err(e) => e,
        }),
    }
}
/// The dropdown of a web page gets its list a moment after it opens. The desktop looks too early,
/// and calls everything off screen while the list is open. So this chooses, and closes the list.
#[cfg(windows)]
async fn choose(id: &str, option: &str, cancel: watch::Receiver<bool>) -> Result<V> {
    let (wid, wanted) = (
        window_number(id).context("Invalid window")?,
        option.to_owned(),
    );
    let go = move || system::safe() && !*cancel.borrow();
    let chosen = system::answer(move || crate::windows::choose(wid, &wanted, &go)).await?;
    chosen_or_why(chosen)
}
#[cfg(windows)]
fn chosen_or_why(chosen: Result<crate::windows::Choice>) -> Result<V> {
    let no = |code: &str, message: String| {
        Err(InputRefusal(json!({
            "code": code,
            "message": message,
            "disposition": {"delivery": "not_delivered", "retry": "safe"},
        }))
        .into())
    };
    match chosen {
        Ok(crate::windows::Choice::Made { seen }) => Ok(json!({
            "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"SelectionItem"}],
            "disposition": {"delivery": if seen { "delivered_verified" } else { "delivered_unverified" }},
        })),
        Ok(crate::windows::Choice::Missing { has, .. }) if has.is_empty() => no(
            "NO_LIST",
            "Nothing was chosen. No list came up. Read the window to see what opening it did."
                .into(),
        ),
        Ok(crate::windows::Choice::Missing { has, open }) => {
            let all: Vec<_> = has.iter().take(40).map(|o| clip(&json!(o))).collect();
            let all = all.join(", ");
            let next = match open {
                true => " Its list is still open: choose one of these, or press escape.",
                false => "",
            };
            let m = format!("Nothing was chosen. It has no such option. It has: {all}.{next}");
            no("ELEMENT_NOT_FOUND", m)
        }
        Ok(crate::windows::Choice::Kept { says, name }) => {
            not_chosen(&says, &name)?;
            Ok(json!({"disposition": {"delivery": "delivered_unverified"}}))
        }
        Err(e) => no(
            "ACTION_FAILED",
            format!("The option was not chosen: {e:#}."),
        ),
    }
}
/// Without Screen Recording the list of macOS has the name of the app where the title belongs. So
/// all windows of an app looked alike, and none was found by its title.
#[cfg(target_os = "macos")]
async fn titled(mut list: Vec<V>) -> Result<Vec<V>> {
    let app = |w: &V| string(w.get("app_name").unwrap_or(&w["app"])).to_owned();
    let bare = |w: &V| string(&w["title"]).is_empty() || string(&w["title"]) == app(w);
    let mut apps: Vec<_> = list
        .iter()
        .filter(|w| bare(w))
        .filter_map(|w| Some((u32::try_from(w["pid"].as_u64()?).ok()?, app(w))))
        .collect();
    apps.sort();
    apps.dedup();
    let known: HashMap<u32, String> = tokio::task::spawn_blocking(move || {
        let of = |(pid, app): &(u32, String)| system::titles(*pid, app);
        apps.iter().flat_map(of).collect()
    })
    .await?;
    for w in list.iter_mut().filter(|w| bare(w)) {
        let id = window_number(string(&w["id"])).and_then(|n| u32::try_from(n).ok());
        if let Some(title) = id.and_then(|id| known.get(&id)) {
            w["title"] = json!(title);
        }
    }
    Ok(list)
}
/// A cell was clicked, and it does not say whether it is chosen now. Called a failure, the same
/// click would be sent again.
fn chosen_unseen(e: anyhow::Error) -> Result<V> {
    let e = e.downcast::<InputRefusal>()?;
    if e.0["disposition"]["delivery"] == "delivered_unverified"
        && string(&e.0["message"]).starts_with("Selection was delivered")
    {
        return Ok(json!({
            "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"Selection"}],
            "disposition": e.0["disposition"],
        }));
    }
    Err(e.into())
}
#[test]
fn a_click_that_went_out_is_no_failure() {
    let refusal = |message: &str, delivery: &str| {
        let e =
            json!({"code":"ACTION_FAILED","message":message,"disposition":{"delivery":delivery}});
        chosen_unseen(InputRefusal(e).into())
    };
    let sent = "Selection was delivered but its effect could not be verified";
    assert!(refusal(sent, "delivered_unverified").is_ok());
    assert!(refusal(sent, "not_delivered").is_err());
    // Only the scrolling before the click was done.
    assert!(refusal("AXScrollToVisible completed", "delivered_unverified").is_err());
    assert!(chosen_unseen(anyhow::anyhow!("Session revoked")).is_err());
}
/// The whole of a Chrome window was read, and there is no page in it.
#[cfg(target_os = "macos")]
fn no_page(r: &V, v: &V) -> bool {
    let whole = ["query", "role"].iter().all(|k| string(&r[*k]).is_empty());
    let page = |c: &V| matches!(string(&c["role"]), "webarea" | "document");
    let all = v["controls"].as_array();
    whole
        && r["menu"] != true
        && r["popover"] != true
        && r["interactive"] != true
        && system::chromium(string(&v["app"]))
        && all.is_some_and(|a| !a.is_empty() && !a.iter().any(page))
}
fn window_number(id: &str) -> Option<usize> {
    id.strip_prefix("w-")?.parse().ok()
}
/// The same of a single click: whatever was done before it, like bringing it into view, the click
/// itself was not made.
fn no_click(e: &anyhow::Error) -> bool {
    not_begun(e)
        || e.downcast_ref::<InputRefusal>()
            .is_some_and(|e| e.0["details"]["physical_delivery_started"] == false)
}
fn not_begun(e: &anyhow::Error) -> bool {
    e.downcast_ref::<InputRefusal>().is_some_and(|e| {
        let sent = string(&e.0["disposition"]["delivery"]);
        sent == "not_delivered"
            // Something else was there when the pointer was about to click. Of a double click the
            // first one can have arrived.
            || !sent.starts_with("delivered") && e.0["details"]["physical_delivery_started"] == false
            // It was brought into view, and was no good to click then.
            || string(&e.0["message"]).starts_with("Target is not actionable")
    })
}
#[test]
fn a_click_that_was_refused_after_scrolling_did_not_begin() {
    let refusal = |message: &str| {
        let e = json!({"code":"ACTION_FAILED","message":message,"details":{"preparatory_scroll":"may_have_changed_view"},
            "disposition":{"delivery":"delivery_uncertain","retry":"unsafe"}});
        not_begun(&InputRefusal(e).into())
    };
    assert!(refusal(
        "Target is not actionable: visible (bounds are zero-sized)"
    ));
    assert!(!refusal("AXPress did not answer"));
    // The second click of two, or the only one after something was scrolled.
    let late = json!({"code":"ACTION_FAILED","message":"","details":{"physical_delivery_started":false},
        "disposition":{"delivery":"delivered_unverified","retry":"unsafe"}});
    let late = InputRefusal(late).into();
    assert!(no_click(&late) && !not_begun(&late));
}
/// A dropdown that still says something else did not take the choice, whatever the press said.
fn not_chosen(says: &str, name: &str) -> Result<()> {
    ensure!(
        says.is_empty() || rows::like(says, name),
        "\"{name}\" was pressed in the list, and the dropdown still says \"{}\". Read the window before you try again. (NOT_CHOSEN)",
        clip(&json!(says))
    );
    Ok(())
}
fn timed_out(e: &anyhow::Error) -> bool {
    e.downcast_ref::<InputRefusal>()
        .is_some_and(|e| e.0["code"] == "TIMEOUT")
}
#[cfg(target_os = "macos")]
async fn document(pid: u64, id: &str) -> Option<(String, bool)> {
    let (pid, wid) = (pid.try_into().ok()?, window_number(id)?.try_into().ok()?);
    tokio::task::spawn_blocking(move || system::document(pid, wid))
        .await
        .ok()?
}
/// Something else is where it should be, or it is further up or down the page. Nothing was sent.
fn elsewhere(e: &anyhow::Error) -> bool {
    not_begun(e)
        && e.downcast_ref::<InputRefusal>().is_some_and(|e| {
            let why = string(&e.0["message"]);
            why.contains("occluded by") || why.contains("offscreen state")
        })
}
/// Of the files that are chosen in this window, only the one at this place stays chosen.
#[cfg_attr(windows, allow(clippy::unused_async))]
async fn only_this(pid: u64, id: &str, at: (i64, i64)) -> Result<bool> {
    #[cfg(target_os = "macos")]
    {
        let (pid, wid) = (u32::try_from(pid)?, crate::tidy::number(id));
        let only = move || crate::tidy::native::only(pid, wid, at);
        Ok(!cfg!(test) && tokio::task::spawn_blocking(only).await?)
    }
    #[cfg(windows)]
    {
        let _ = (pid, id, at);
        Ok(false)
    }
}
/// A page of the browser itself about its new version.
pub fn news(url: &str) -> bool {
    let own = url.split_once("://");
    own.is_some_and(|(of, page)| {
        !of.starts_with("http") && ["whats-new", "welcome"].iter().any(|p| page.starts_with(p))
    })
}
#[test]
fn the_news_of_a_browser_are_not_the_page() {
    assert!(news("chrome://whats-new/") && news("edge://welcome"));
    assert!(!news("chrome://settings") && !news("https://welcome.example") && !news(""));
}
/// The app refused every way to press a control, and nothing happened.
fn untaken(e: &V) -> bool {
    e["code"] == "ACTION_FAILED"
        && e["details"]["steps_tried"].is_array()
        && e["disposition"]["delivery"] == "not_delivered"
        && e["disposition"]["retry"] == "safe"
}
fn foreground_needed(e: &V, action: &str) -> bool {
    let d = &e["details"];
    // A web page's dropdown took the option and did not change. Opening it is how a person
    // chooses, and choosing the same option again does no harm.
    if action == "select" && d["kind"] == "selected_value_not_observed" {
        return true;
    }
    if e["disposition"]["delivery"] != "not_delivered"
        || e["disposition"]["retry"] != "safe"
        || string(&e["message"]).contains("--force")
    {
        return false;
    }
    // Some apps switch their buttons off while they are behind.
    if d["kind"] == "target_disabled_app_inactive" {
        return true;
    }
    // It took none of the ways to press it from behind. It can take them in front.
    if action == "click" && untaken(e) {
        return true;
    }
    // The dropdowns of Windows' own apps open only in front.
    if matches!(action, "expand" | "select")
        && e["code"] == "POLICY_DENIED"
        && string(&e["message"]).contains("takes the foreground")
    {
        return true;
    }
    if action == "scroll" {
        return e["code"] == "ACTION_NOT_SUPPORTED" && d["kind"] == "scroll_advertised_but_inert";
    }
    // The text of an editor is no button: only the pointer puts the cursor in it.
    if cfg!(target_os = "macos")
        && action == "click"
        && e["code"] == "POLICY_DENIED"
        && string(&e["message"]).contains("physical fallback is denied")
    {
        return true;
    }
    e["code"] == "POLICY_DENIED"
        && ((action == "right-click"
            && matches!(string(&d["effect"]), "cursor_move" | "focus_steal"))
            || (d["foreground_effect"] == true
                && (matches!(
                    string(&d["kind"]),
                    "shows_menu" | "opens_dialog" | "popover_command"
                ) || d["mechanisms"].as_array().is_some_and(|a| !a.is_empty()))))
}

/// Nothing was sent, because the control is outside its window or in no window of its app.
#[cfg(target_os = "macos")]
fn out_of_reach(e: &anyhow::Error) -> bool {
    e.downcast_ref::<InputRefusal>().is_some_and(|e| {
        let m = string(&e.0["message"]);
        e.0["disposition"]["delivery"] == "not_delivered"
            && (m.contains("live offscreen state") || m.contains("no verified owning window"))
    })
}
/// What to do when a field takes no direct write.
fn unwritten(mut v: V, id: &str) -> V {
    let first = if v["disposition"]["delivery"] == "not_delivered" {
        "Click"
    } else {
        "Read the field first; only if it is unchanged, click"
    };
    let m = format!(
        "{} This field did not take a direct write. {first} it, then use type {id} <text> (and press {id} return if it commits on Enter).",
        string(&v["message"])
    );
    v["message"] = json!(m);
    v
}
fn input_result(d: &V, id: &str, reference: &str) -> V {
    let methods: Vec<_> = d["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|s| s["outcome"] == "succeeded")
        .collect();
    let path = if methods
        .iter()
        .any(|s| s["mechanism"] == "physical_synthetic")
    {
        "synthetic"
    } else if methods.iter().any(|s| s["mechanism"] == "semantic_api") {
        "accessibility"
    } else if d["disposition"]["delivery"] == "not_delivered" {
        "unchanged"
    } else {
        "unknown"
    };
    let mut result = json!({"ok":true,"ref":reference,"windowId":id,"delivery":d["disposition"]["delivery"],"effect":d["effect"],"inputPath":path,"filled":d["filled"],"filledTo":d["to"],"next":d["next"]});
    if d["foregroundRequested"] == true {
        result["foregroundRequested"] = json!(true);
    }
    // Short replies: leave out what says nothing.
    if let Some(o) = result.as_object_mut() {
        o.retain(|k, v| !v.is_null() && !(k == "ref" && v == ""));
    }
    if let Some(label) = methods.last().and_then(|s| s["label"].as_str())
        && label.len() <= 64
        && label.starts_with(|c: char| c.is_ascii_alphabetic())
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._ -".contains(&b))
    {
        result["method"] = json!(label);
    }
    result
}

/// What is on the slides of a window of PowerPoint, when it tells that in time.
#[cfg(windows)]
async fn deck(id: &str) -> Option<V> {
    let wid = window_number(id)?;
    let all = system::answer(move || crate::office::slides(wid)).await;
    all.ok()?.ok()
}

// Keep only timings on a failed sequence. Never retain the controls or text in an error.
#[derive(Debug)]
pub struct BatchFailure {
    message: String,
    pub timing: V,
}
impl std::fmt::Display for BatchFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for BatchFailure {}
// Independent of the 16-window ref cache. Eviction, partial reads, handoff
// and resync must never turn a protected read into an automatic photo.
#[derive(Default)]
pub struct PhotoGuard {
    blocked: HashSet<String>,
    full: bool,
}
impl PhotoGuard {
    fn observe(&mut self, id: &str, private: bool, complete: bool) {
        if private {
            if self.blocked.len() < 128 {
                self.blocked.insert(id.to_owned());
            } else if !self.blocked.contains(id) {
                self.full = true;
            }
        } else if complete {
            self.blocked.remove(id);
        }
    }
}
pub fn private_search(value: &str) -> bool {
    static SECRET: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?i)\b(pass(word|phrase|code)s?|verification[ _-]?code|security[ _-]?code|one[ _-]?time[ _-]?(code|password)|(2fa|mfa|auth(entication)?)[ _-]?code|otp|pin|\d+[ -]?digits?[ _-]?codes?|(?:six|four|eight)[ -]?digits?|(?:sms|text|email|login|sign[ _-]?in|confirmation|access|recovery|backup|two[ _-]?factor|2[ _-]?step)[ _-]?codes?|two[ _-]?factor|cvv|cvc|card[ _-]?number|(?:api|access|auth|secret)[ _-]?(?:key|token)s?|secret|codes?\s+(?:(?:that\s+)?(?:we|you)\b.{0,12}\b(?:sent|send|texted|emailed|received|got)|(?:was\s+|is\s+)?(?:sent|texted|emailed)|from\s+(?:your|the)\s+(?:phone|e-?mail|text|sms|authenticator|app)))\b|^((?:(?:enter|type|your|the)\s+)*code\s*[:*]?|(ax)?(protected|secure[ _-]?text([ _-]?field)?|password([ _-]?(field|text|box))?))$").unwrap()
    });
    SECRET.is_match(value.trim())
}
/// The window of each message, when it was seen last, and the window it belongs to.
type Messages = HashMap<usize, (Instant, Option<(usize, bool)>)>;
pub struct Engine {
    pub web: crate::web::Pool,
    pub fallback: Arc<Mutex<PhotoGuard>>,
    pub project: Option<PathBuf>,
    binary: PathBuf,
    pool: Semaphore,
    panels: Mutex<HashMap<String, V>>,
    scopes: Mutex<HashMap<String, String>>,
    inventory: tokio::sync::RwLock<()>,
    reads: AsyncMutex<Option<(Instant, Vec<V>)>>,
    list_home: std::sync::OnceLock<TempDir>,
    #[cfg(test)]
    keyboard: fn(u32, usize) -> bool,
    input: AsyncMutex<()>,
    /// The window of the person here, while a step needs the front.
    pub loan: Mutex<Option<crate::tidy::Loan>>,
    /// The window that takes keys behind the person's, and those that do not.
    #[cfg(target_os = "macos")]
    pub awake: Mutex<Option<crate::tidy::Awake>>,
    #[cfg(target_os = "macos")]
    waits_to_sleep: AtomicBool,
    #[cfg(target_os = "macos")]
    pub stubborn: Mutex<HashSet<String>>,
    /// The window that was brought in sight last for its page.
    #[cfg(target_os = "macos")]
    brought: Mutex<Option<(String, Instant)>>,
    /// When a request came or ended last, and whether the front is on its way back.
    pub last: Mutex<Instant>,
    /// When an agent opened a file last. Windows can ask then which app should show it.
    #[cfg(windows)]
    pub file: Mutex<Option<Instant>>,
    /// The window each file was opened in, by its path.
    #[cfg(windows)]
    shows: Mutex<HashMap<String, Shown>>,
    /// The shortcut that put the cursor in a box of a browser or the Explorer, and what was typed there.
    pub way: Mutex<HashMap<String, Way>>,
    /// What the step that is on now does in the page of a browser window.
    did: Mutex<Option<(String, crate::tidy::Did, String)>>,
    returning: AtomicBool,
    arrivals: Mutex<Arrivals>,
    /// The small windows of browsers: since when they are there, and the page of a message, or of
    /// what is only advice.
    messages: Arc<Mutex<Messages>>,
    /// Where the windows were when they were last listed.
    places: Arc<Mutex<HashMap<String, V>>>,
    /// The last step in a window of a browser that was made the one used last, by process. After it
    /// the one of before is that again.
    #[cfg(any(windows, target_os = "macos"))]
    leads: Arc<Mutex<HashMap<u32, Instant>>>,
    /// The message inside of a window that its last read showed. Windows keeps those in the page's
    /// window.
    #[cfg(windows)]
    shown: Mutex<HashMap<usize, String>>,
    /// By window.
    #[cfg(target_os = "macos")]
    menus: Mutex<HashMap<String, OpenMenu>>,
    #[cfg(target_os = "macos")]
    menu_waits: AtomicBool,
    terminal: AsyncMutex<()>,
    windows: Mutex<VecDeque<(String, Arc<AsyncMutex<Window>>)>>,
    cancel: watch::Sender<bool>,
    shell: Mutex<HashMap<String, crate::shell::Shell>>,
}
/// How the cursor got into the address box or the search box of a window. Such a box closes, or
/// forgets what was selected in it, when another window comes to the front. What the agent types
/// next would then go to the end of the old address, or to the list of files.
pub struct Way {
    pub window: String,
    key: String,
    typed: String,
    /// Another window was in front since then.
    pub left: bool,
    at: Instant,
}
impl Way {
    /// Pressing these again leads to the same place, in the apps where they lead to a box.
    pub(crate) fn leads(app: &str, key: &str) -> bool {
        let explorer = app.eq_ignore_ascii_case("explorer.exe");
        match key {
            "ctrl+l" | "cmd+l" | "alt+d" | "ctrl+f" | "cmd+f" => browser(app) || explorer,
            "ctrl+e" | "f4" => explorer,
            _ => false,
        }
    }
    /// The same after this step, which went well.
    fn after(old: Option<Self>, app: &str, r: &V) -> Option<Self> {
        let (window, key) = (string(&r["windowId"]), string(&r["key"]));
        if string(&r["op"]) != "press" || !string(&r["into"]).is_empty() || r["block"].is_string() {
            return None;
        }
        if Self::leads(app, key) {
            return Some(Self {
                window: window.to_owned(),
                key: key.to_owned(),
                typed: String::new(),
                left: false,
                at: Instant::now(),
            });
        }
        let mut way = old.filter(|w| w.window == window)?;
        way.typed += r["text"].as_str()?;
        (way.left, way.at) = (false, Instant::now());
        Some(way)
    }
    /// What has to be done again before this step, so that it goes where it was meant to go.
    fn again(&self, app: &str, r: &V) -> Vec<V> {
        let (window, key) = (string(&r["windowId"]), string(&r["key"]));
        let same = string(&r["op"]) == "press" && window == self.window;
        let meant = string(&r["into"]).is_empty() && !matches!(key, "escape" | "tab" | "shift+tab");
        if !same || !meant || Self::leads(app, key) || self.at.elapsed() > Duration::from_secs(120)
        {
            return vec![];
        }
        let mut steps = vec![json!({"op":"press","windowId":window,"key":self.key})];
        if !self.typed.is_empty() {
            steps.push(json!({"op":"press","windowId":window,"text":self.typed}));
        }
        for step in &mut steps {
            for who in ["for", "by"] {
                if r[who].is_string() {
                    step[who] = r[who].clone();
                }
            }
        }
        steps
    }
}
/// The window a file was opened in.
#[cfg(any(windows, test))]
struct Shown {
    window: String,
    /// It had changes that were not saved, and when the file was written last before that.
    changed: bool,
    written: Option<std::time::SystemTime>,
}
#[cfg(any(windows, test))]
impl Shown {
    fn new(window: &str, path: &str) -> Self {
        Self {
            window: window.to_owned(),
            changed: false,
            written: Self::written(path),
        }
    }
    fn written(path: &str) -> Option<std::time::SystemTime> {
        fs::metadata(path).and_then(|m| m.modified()).ok()
    }
    /// Its changes are saved now, and this file is as old as before: it was saved as another one, which
    /// can have the same name. False when the window no longer shows this file.
    fn still(&mut self, path: &str, title: &str) -> bool {
        if title.starts_with('*') {
            self.changed = true;
            return true;
        }
        let was = std::mem::replace(&mut self.written, Self::written(path));
        !std::mem::take(&mut self.changed) || was != self.written
    }
}
/// A menu that a step can have opened in a window.
#[cfg(target_os = "macos")]
struct OpenMenu {
    who: String,
    app: String,
    items: HashSet<String>,
    /// It was seen, or a right click asked for it.
    open: bool,
}
/// Which windows came up while no agent did anything. Those are the user's.
#[derive(Default)]
struct Arrivals {
    known: HashSet<String>,
    theirs: HashSet<String>,
    /// Steps on their way, when the last one began, and when it ended.
    steps: usize,
    began: Option<Instant>,
    ended: Option<Instant>,
    /// A step only waited until the user paused.
    waited: bool,
    /// Which agent did something in which app, from when until when.
    acts: Vec<Act>,
    /// When a window came up.
    came: HashMap<String, Instant>,
}
struct Act {
    who: String,
    pid: u64,
    from: Instant,
    to: Option<Instant>,
}
impl Arrivals {
    /// Another agent did something in this app when this window came up there, so it can be from
    /// that.
    fn of_two(&self, who: &str, id: &str, pid: u64) -> bool {
        let Some(came) = self.came.get(id) else {
            return false;
        };
        let near = |a: &&Act| {
            a.from <= *came && a.to.is_none_or(|to| to + Duration::from_secs(3) >= *came)
        };
        let mut acts = self.acts.iter().filter(near);
        acts.any(|a| a.pid == pid && a.who != who)
    }
    /// `age`: for how long the app of this window has been running.
    fn look<'a>(
        &mut self,
        now: impl Iterator<Item = &'a str>,
        age: impl Fn(&str) -> Option<Duration>,
    ) {
        let now: HashSet<String> = now.map(str::to_owned).collect();
        // Some apps take their time. Then it was the step only when the user did nothing since.
        let late = |t: Instant| {
            t.elapsed() < Duration::from_secs(1)
                || t.elapsed() < Duration::from_secs(3)
                    && crate::tidy::person().is_none_or(|p| p > t.elapsed())
        };
        let step = !self.waited && (self.steps > 0 || self.ended.is_some_and(late));
        // An app that the step started can take many seconds until its window is there.
        let starts = |id: &String| {
            let (Some(began), Some(ended)) = (self.began, self.ended) else {
                return false;
            };
            !self.waited
                && ended.elapsed() < Duration::from_secs(30)
                && crate::tidy::person().is_none_or(|p| p > began.elapsed())
                && age(id).is_some_and(|a| a < began.elapsed())
        };
        // At the first look nobody knows.
        if !step && !self.known.is_empty() {
            let new = now.difference(&self.known).filter(|id| !starts(id));
            let new: Vec<_> = new.cloned().collect();
            self.theirs.extend(new);
        }
        if !self.known.is_empty() {
            let new = now.difference(&self.known).cloned();
            self.came.extend(new.map(|id| (id, Instant::now())));
        }
        self.came.retain(|id, _| now.contains(id));
        self.theirs.retain(|id| now.contains(id));
        self.known = now;
    }
}
/// A step of an agent, as long as this lives.
pub struct Step<'a>(&'a Engine, Option<Instant>);
impl<'a> Step<'a> {
    fn new(engine: &'a Engine) -> Self {
        let mut a = engine.arrivals.lock().unwrap();
        a.steps += 1;
        a.began = Some(Instant::now());
        drop(a);
        Self(engine, None)
    }
    /// One in the window of this app.
    fn of(engine: &'a Engine, who: &str, pid: u64) -> Self {
        if who.is_empty() {
            return Self::new(engine);
        }
        let from = Instant::now();
        let mut a = engine.arrivals.lock().unwrap();
        a.steps += 1;
        a.began = Some(from);
        a.acts
            .retain(|a| a.to.is_none_or(|to| to.elapsed() < Duration::from_secs(60)));
        a.acts.push(Act {
            who: who.to_owned(),
            pid,
            from,
            to: None,
        });
        Self(engine, Some(from))
    }
}
impl Drop for Step<'_> {
    fn drop(&mut self) {
        let mut a = self.0.arrivals.lock().unwrap();
        a.steps -= 1;
        a.ended = Some(Instant::now());
        if let Some(from) = self.1 {
            let own = a.acts.iter_mut().filter(|a| a.from == from);
            own.for_each(|a| a.to = Some(Instant::now()));
        }
    }
}
#[derive(Default)]
struct Window {
    deep: bool,
    home: Option<TempDir>,
    refs: HashSet<String>,
    // Refs from the app's menu bar, with their item names from the top. Menus
    // change their enabled state when the app comes forward, so a click finds
    // the item again by these names after focus.
    menu: HashMap<String, Vec<String>>,
    /// The rows of equal buttons, by ref.
    #[cfg_attr(not(windows), allow(dead_code))]
    twins: HashMap<String, rows::Twin>,
    /// Files in a list on a Mac, by ref: only the pointer selects one without opening it.
    /// True for an icon out of view.
    files: HashMap<String, rows::File>,
    /// The buttons and links, by ref: one of them sends what was filled in.
    sends: HashSet<String>,
    /// Buttons that stay pressed, by ref. On Windows some of them do nothing at a click.
    switches: HashSet<String>,
    /// Those in a list that are chosen together with others of it.
    together: HashSet<String>,
    /// Items of a list and cells that Windows clicks twice, by ref, with what in them to press.
    twice: HashMap<String, Option<String>>,
    /// The text fields in combo boxes, by the ref of the box.
    fields: HashMap<String, String>,
    /// The boxes of a page that may only hear of keys, by ref, and whether that is sure.
    drawn: HashMap<String, bool>,
    /// The items of a list that were chosen when it was read, by ref.
    chosen: HashSet<String>,
    /// What can be clicked in a page on a Mac while the list of a box that is typed in is open.
    under_box: HashSet<String>,
    /// The box that a text was put into last, until anything else is done here. The cursor need not
    /// be in it, and a return that comes next is for it.
    wrote: Option<String>,
    /// The cells of a spreadsheet, by ref.
    cells: HashMap<String, rows::Cell>,
    /// The buttons of a filter in Excel, by ref, with their cells.
    #[cfg_attr(not(windows), allow(dead_code))]
    filters: HashMap<String, String>,
    /// The dropdowns and the buttons of menus, by ref.
    #[cfg(windows)]
    lists: HashMap<String, rows::Dropdown>,
    /// The box of Excel that says which cells are chosen, by ref.
    #[cfg_attr(not(windows), allow(dead_code))]
    name_box: Vec<String>,
    /// What is on a slide of PowerPoint, by ref: see `office::slides`.
    #[cfg_attr(not(windows), allow(dead_code))]
    slide: HashMap<String, [i32; 4]>,
    /// All of that as it was read.
    #[cfg_attr(not(windows), allow(dead_code))]
    deck: Option<V>,
    /// What says the name of the sheet that Excel showed.
    #[cfg_attr(not(windows), allow(dead_code))]
    shown_sheet: Vec<String>,
    /// The title of a new document that is in no file yet.
    #[cfg(target_os = "macos")]
    unnamed: Option<String>,
    /// What is in a panel on a Mac window, by ref.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    sheet: HashMap<String, rows::InSheet>,
    /// A page that is not in a Chrome kind of browser. There a value goes to the box with the
    /// cursor, whichever box it was meant for.
    webkit: bool,
    /// Its app shows a page: a browser, or one made from it.
    page: bool,
    /// The title it had when text was typed into it, until something else is done to it.
    typed: Option<String>,
    /// The title it had when it was too long to be read in one go.
    long: Option<String>,
    /// How deep the files are in the panel in front, when they are too many to read, and what was
    /// chosen in it then: another folder can have only a few.
    crowd: Option<(u64, Option<String>)>,
    /// Messages over it that a step was held back for, and when.
    told: HashMap<String, Instant>,
    /// The browser answers a question of this page by itself: another window of it is in use.
    unasked: bool,
    owner: Option<(u64, String)>,
}
/// A window of a browser that can be a message of its page, or a question over it.
fn small(w: &V, app: &str) -> bool {
    let size = |k: &str| w["bounds"][k].as_f64();
    browser(app)
        && !string(&w["title"]).is_empty()
        && size("width").is_some_and(|n| n <= 720.)
        && size("height").is_some_and(|n| (60. ..=520.).contains(&n))
}
impl Engine {
    pub fn new(binary: PathBuf) -> Self {
        Self {
            web: Default::default(),
            project: None,
            fallback: Default::default(),
            binary,
            pool: Semaphore::new(3),
            panels: Default::default(),
            scopes: Default::default(),
            inventory: Default::default(),
            reads: Default::default(),
            list_home: Default::default(),
            #[cfg(test)]
            keyboard: system::keyboard_target,
            input: AsyncMutex::new(()),
            loan: Mutex::default(),
            #[cfg(target_os = "macos")]
            awake: Mutex::default(),
            #[cfg(target_os = "macos")]
            waits_to_sleep: AtomicBool::default(),
            #[cfg(target_os = "macos")]
            stubborn: Mutex::default(),
            #[cfg(target_os = "macos")]
            brought: Mutex::default(),
            last: Mutex::new(Instant::now()),
            way: Mutex::default(),
            #[cfg(windows)]
            file: Mutex::default(),
            #[cfg(windows)]
            shows: Mutex::default(),
            did: Mutex::new(None),
            returning: AtomicBool::new(false),
            arrivals: Mutex::default(),
            messages: Default::default(),
            places: Default::default(),
            #[cfg(any(windows, target_os = "macos"))]
            leads: Default::default(),
            #[cfg(windows)]
            shown: Default::default(),
            #[cfg(target_os = "macos")]
            menus: Mutex::default(),
            #[cfg(target_os = "macos")]
            menu_waits: AtomicBool::new(false),
            terminal: AsyncMutex::new(()),
            windows: Mutex::default(),
            cancel: watch::channel(false).0,
            shell: Mutex::default(),
        }
    }
    pub fn check_photo(&self, request: &V) -> Result<()> {
        let target = match string(&request["action"]) {
            "photo" => request.get("windowId"),
            "gesture" if request["gesture"] == "drop" => request.get("targetWindowId"),
            _ => None,
        };
        if let Some(target) = target {
            let guard = self.fallback.lock().unwrap();
            ensure!(
                !guard.full && !guard.blocked.contains(string(target)),
                "Owner input required. Take control before private entry. No photo taken."
            );
        }
        Ok(())
    }
    /// The window that has this file open with changes that are not saved yet.
    #[cfg(windows)]
    fn not_saved(&self, path: &str, wins: &[V]) -> Option<V> {
        let shows = self.shows.lock().unwrap();
        let id = &shows.get(&path.to_lowercase())?.window;
        let w = wins.iter().find(|w| w["windowId"] == id.as_str())?;
        let title = string(&w["title"]);
        let same = title.starts_with('*') && w["minimized"] != true;
        (same && crate::validation::shows_file(title, last_of(path))).then(|| w.clone())
    }
    /// One window shows one file at a time: the last one that was opened there.
    #[cfg(windows)]
    fn shown_in(&self, path: &str, wins: &[V]) {
        let of_it = |w: &&V| crate::validation::shows_file(string(&w["title"]), last_of(path));
        let Some(w) = wins.iter().find(of_it) else {
            return;
        };
        let id = string(&w["windowId"]);
        let mut shows = self.shows.lock().unwrap();
        shows.retain(|_, w| w.window != id);
        shows.insert(path.to_lowercase(), Shown::new(id, path));
    }
    /// The words that can be seen in a window. The system's own reader finds them in its picture, in
    /// a process that ends with it. Nothing is kept.
    async fn words(&self, id: &str, pid: u64) -> Result<V> {
        self.public(id)?;
        ensure!(
            !no_pictures(),
            "Zoop has no Screen Recording, so this window has no picture. (PERM_DENIED)"
        );
        let reader = || -> Result<Command> {
            let mut cmd = if cfg!(windows) {
                Command::new(std::env::current_exe()?)
            } else {
                Command::new(self.binary.with_file_name("PairkitePoint"))
            };
            cmd.env_clear().envs(environment());
            Ok(cmd)
        };
        // Cut short, that preparation starts from the beginning the next time. So it goes on by
        // itself, whoever stops waiting for it.
        static READY: std::sync::OnceLock<watch::Receiver<bool>> = std::sync::OnceLock::new();
        let mut ready = match READY.get() {
            Some(ready) => ready.clone(),
            None => {
                let mut cmd = reader()?;
                cmd.arg("--words-ready")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .kill_on_drop(true);
                #[cfg(windows)]
                cmd.creation_flags(0x08000000);
                READY
                    .get_or_init(|| {
                        let (done, ready) = watch::channel(false);
                        tokio::spawn(async move {
                            let _ =
                                tokio::time::timeout(Duration::from_secs(300), cmd.status()).await;
                            done.send_replace(true);
                            // Nobody may be listening yet.
                            std::mem::forget(done);
                        });
                        ready
                    })
                    .clone()
            }
        };
        ready.wait_for(|r| *r).await?;
        // One after the other: it is heavy for a moment.
        static ONE: AsyncMutex<()> = AsyncMutex::const_new(());
        let _one = ONE.lock().await;
        let mut cmd = reader()?;
        cmd.args(["--words", &id[2..], &pid.to_string()]);
        let seen = self
            .process(cmd, "", false)
            .await
            .context("The picture of this window could not be read.")?;
        // The list of the window can have said so only just now.
        self.public(id)?;
        Ok(seen)
    }
    /// Nothing in this window is only for the user to see, as far as is known.
    fn public(&self, id: &str) -> Result<()> {
        let guard = self.fallback.lock().unwrap();
        ensure!(
            !guard.full && !guard.blocked.contains(id),
            "Owner input required. No picture was read."
        );
        Ok(())
    }
    /// The words that show in a window. `told`: also the texts it says are there, where its
    /// picture could not be read.
    async fn shown(&self, id: &str, owner: &(u64, String), told: bool) -> Result<V> {
        self.public(id)?;
        let picture = self.words(id, owner.0).await;
        // The window still says which texts it has, and where.
        let blind = told && picture.is_err() && no_pictures();
        let mut seen = match picture {
            Err(_) if blind => json!({"items":[]}),
            seen => seen?,
        };
        let page = page_area(&owner.1, owner.0, id).await;
        if told {
            let home = private_home()?;
            let window = format!("--window-id={id}");
            let ask = [
                "snapshot",
                &window,
                "--include-bounds",
                "--max-depth=60",
                "--timeout-ms=4000",
            ];
            // Too long a page to read whole: then only the picture says what is there.
            if let Ok(all) = self.desktop(home.path(), &ask, "").await {
                if blind {
                    for k in ["x", "y", "width", "height"] {
                        let at = all["tree"]["bounds"][k].as_f64();
                        seen[k] = json!(at.context("Missing window bounds")?.round() as i64);
                    }
                    seen["blind"] = json!(true);
                }
                let window = ["x", "y", "width", "height"].map(|k| seen[k].as_f64().unwrap_or(0.));
                crate::words::add_texts(&mut seen, &all["tree"], page.unwrap_or(window));
            }
        }
        if let Some(page) = page {
            only_page(&mut seen, page);
        }
        Ok(seen)
    }
    /// What only shows in the picture of a window: its words, and clicks and drags on them.
    async fn picture(&self, r: &V) -> Result<V> {
        let id = string(&r["windowId"]).to_owned();
        ensure!(valid_id(&id), "Invalid window");
        let find = |wins: &[V]| -> Result<V> {
            let win = unique(wins, &id)?;
            ensure!(
                !protected(win) && win["minimized"] != true,
                "Protected or minimized window. Nothing was read."
            );
            Ok(win.clone())
        };
        let wins = self.live_windows().await?;
        let win = find(&wins)?;
        let owner = (
            win["pid"].as_u64().context("Window owner")?,
            string(&win["app"]).to_owned(),
        );
        if r["op"] == "look" {
            self.check()?;
            let mut seen = self.shown(&id, &owner, r["texts"] == true).await?;
            seen["ok"] = json!(true);
            return Ok(seen);
        }
        let _step = Step::of(self, string(&r["for"]), owner.0);
        self.tabs_before(&id).await?;
        let home = private_home()?;
        let selector = format!("--window-id={id}");
        if focused(&wins, &win) {
            self.borrow(&wins, &id).await?;
        } else {
            self.to_front(home.path(), &selector, &id, &owner, &wins)
                .await?;
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        // Where the words are at this very moment, not where they were when they were read.
        let to = Some(&r["to"]).filter(|to| to.is_object());
        let ends = || std::iter::once(r).chain(to);
        let told = ends().any(|at| at["texts"] == true);
        let mut seen = self.shown(&id, &owner, told).await?;
        // It is further down, and the window can bring it here itself.
        let away = r["x"] == crate::words::Spot::AWAY && r["y"] == crate::words::Spot::AWAY;
        if away {
            let text = string(&r["text"]).to_owned();
            let (pid, wid) = (u32::try_from(owner.0)?, window_number(&id));
            if crate::words::places(&seen, &text).is_empty() {
                let wid = wid.context("Invalid window")?;
                // A busy browser takes a moment to scroll, and one more to say what is where now.
                let mut asked = false;
                for wait in [400, 300, 600, 900] {
                    self.check()?;
                    if !asked {
                        let text = text.clone();
                        let bring = move || crate::tidy::native::bring_text(pid, wid, &text);
                        asked = system::answer(bring).await?;
                    }
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    seen = self.shown(&id, &owner, true).await?;
                    let at = |k: &str| seen[k].as_i64().unwrap_or(0);
                    if let [spot] = &crate::words::places(&seen, &text)[..]
                        && reads(pid, (at("x") + spot.x, at("y") + spot.y), &text).await?
                    {
                        break;
                    }
                }
            }
        }
        let (left, top) = (
            seen["x"].as_i64().unwrap_or(0),
            seen["y"].as_i64().unwrap_or(0),
        );
        let find = |at: &V| {
            let n = |v: &V| v.as_i64().unwrap_or(0);
            let part = at["part"] == true;
            if away {
                let text = string(&at["text"]);
                let mut all = crate::words::places(&seen, text);
                ensure!(
                    all.len() == 1,
                    "\"{text}\" is in this window, further away than what can be seen, so nothing was clicked. Scroll to it first, then use it."
                );
                return Ok(all.remove(0));
            }
            crate::words::again(&seen, string(&at["text"]), string(&at["row"]), part, n(&at["x"]), n(&at["y"]))
                .context("These words are not at their place any more, so nothing was clicked. Read the window again.")
        };
        // The window said these are there, and its picture did not: something can be over them.
        for at in ends().filter(|at| at["texts"] == true) {
            let (spot, pid) = (find(at)?, u32::try_from(owner.0)?);
            let place = (left + spot.x, top + spot.y);
            ensure!(
                reads(pid, place, string(&at["text"])).await?,
                "\"{}\" is in this window, and something else is over it now. Nothing was clicked. Scroll, or close what is over it.",
                string(&at["text"])
            );
        }
        let spot = |at: &V| -> Result<(i64, i64)> {
            let (x, y) = find(at)?.beside(string(&at["place"]));
            Ok((left + x, top + y))
        };
        let from = spot(r)?;
        let to = to.map(spot).transpose()?;
        // The person did something since, so it may be another place now.
        ensure!(
            !self.pause().await?,
            "The user was typing or clicking just now, so nothing was clicked. Read the window again first."
        );
        self.check()?;
        #[cfg(target_os = "macos")]
        if r["gesture"] == "right" {
            let new = OpenMenu {
                who: string(&r["for"]).to_owned(),
                app: owner.1.clone(),
                items: HashSet::new(),
                open: true,
            };
            self.menus.lock().unwrap().insert(id.clone(), new);
        }
        for (key, slot) in self.windows.lock().unwrap().iter() {
            if *key == id
                && let Ok(mut w) = slot.try_lock()
            {
                w.refs.clear();
            }
        }
        ensure!(
            self.hand(&id, owner.0, from, to, string(&r["gesture"]))
                .await?,
            "Something else is in front of these words, so nothing was clicked."
        );
        Ok(json!({"ok":true,"windowId":id}))
    }
    /// Where a control is on the screen: left, top, width and height.
    async fn frame(&self, home: &std::path::Path, reference: &str) -> Result<[f64; 4]> {
        let ask = ["get", reference, "--property=bounds", "--timeout-ms=2000"];
        let at = self.desktop(home, &ask, "").await?["value"].take();
        let all = ["x", "y", "width", "height"].map(|k| at[k].as_f64());
        let [Some(x), Some(y), Some(wide), Some(high)] = all else {
            bail!("The place of a control could not be found. Nothing was done.");
        };
        Ok([x, y, wide, high])
    }
    /// It is still where it was. The person can scroll the list at that moment, and then another
    /// file is there.
    async fn stayed(&self, home: &Path, reference: &str, was: [f64; 4]) -> Result<()> {
        let now = self.frame(home, reference).await;
        let same = |now: [f64; 4]| now.iter().zip(was).all(|(a, b)| (a - b).abs() < 4.);
        ensure!(
            now.is_ok_and(same),
            "The list moved just now, and another file can be selected. Read the window again."
        );
        Ok(())
    }
    /// One click on the words of something that Windows would click twice (see `pressed_twice`),
    /// and only when these words are what is there.
    async fn click_words(
        &self,
        (home, selector, id): (&Path, &str, &str),
        owner: &(u64, String),
        wins: &[V],
        reference: &str,
    ) -> Result<()> {
        {
            let guard = self.fallback.lock().unwrap();
            ensure!(
                !guard.full && !guard.blocked.contains(id),
                "Only the mouse pointer can do this, and Zoop may not move it now. Nothing was clicked."
            );
        }
        if focused(wins, unique(wins, id)?) {
            Box::pin(self.borrow(wins, id)).await?;
        } else {
            Box::pin(self.to_front(home, selector, id, owner, wins)).await?;
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        let (root, pid) = (format!("--root={reference}"), u32::try_from(owner.0)?);
        // A slow browser says only a moment after it scrolled what is where.
        for (look, wait) in [0, 0, 300, 700].into_iter().enumerate() {
            if look == 1 && !Box::pin(self.bring_into_view(home, reference, true)).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(wait)).await;
            self.check()?;
            let ask = [
                "snapshot",
                selector,
                &root,
                "--include-bounds",
                "--timeout-ms=4000",
            ];
            let item = self.desktop(home, &ask, "").await?["tree"].take();
            let (words, place) = rows::words_in(&item).context(
                "There are only buttons, links or pictures in it, so nothing was clicked. Click the one you mean.",
            )?;
            let Some((x, y)) = place else {
                continue;
            };
            // A browser answers with a guess, and has the right answer a moment later.
            let there = system::answer(move || {
                let _ = crate::tidy::native::text_at(pid, x, y);
                std::thread::sleep(Duration::from_millis(100));
                crate::tidy::native::text_at(pid, x, y)
            });
            let there = there.await?.unwrap_or_default();
            let its = [&words, string(&item["name"])];
            if there.trim().is_empty() || !its.iter().any(|t| crate::words::same(&there, t)) {
                continue;
            }
            ensure!(
                !self.pause().await?,
                "The user was typing or clicking just now, so nothing was clicked. Read the window again first."
            );
            self.check()?;
            ensure!(
                self.hand(id, owner.0, (x, y), None, "").await?,
                "Something else is in front of it, so nothing was clicked."
            );
            return Ok(());
        }
        bail!(
            "Its words cannot be seen now, or something is over them, so nothing was clicked. Scroll to it, or close what is over it."
        )
    }
    /// Chooses in a dropdown of a page, whichever way the page makes its list.
    #[cfg(windows)]
    async fn pick(&self, (id, pid): (&str, u64), at: rows::Dropdown, option: &str) -> Result<V> {
        let wid = window_number(id).context("Invalid window")?;
        let option = option.split_whitespace().collect::<Vec<_>>().join(" ");
        let cancel = self.cancel.subscribe();
        let go = move || system::safe() && !*cancel.borrow() && system::still_wanted().is_ok();
        let may = {
            let guard = self.fallback.lock().unwrap();
            !guard.full && !guard.blocked.contains(id)
        };
        // Some options take only the real pointer, and that is moved from here.
        let (ask, mut asked) = tokio::sync::mpsc::channel(1);
        use crate::dropdown::Clicked;
        let click = move |at: (i64, i64)| -> Clicked {
            let (tell, told) = std::sync::mpsc::channel();
            if !may || ask.blocking_send((at, tell)).is_err() {
                return Clicked::No;
            }
            let told = told.recv_timeout(Duration::from_secs(8));
            told.unwrap_or(Clicked::Unsure)
        };
        let work = system::step(move || Ok(crate::dropdown::pick(wid, &at, &option, &go, &click)));
        tokio::pin!(work);
        loop {
            tokio::select! {
                chosen = &mut work => return chosen_or_why(chosen?),
                Some((at, tell)) = asked.recv() => {
                    // The person's own click or key at this moment: theirs comes first.
                    let quiet = tokio::time::timeout(Duration::from_secs(2), self.pause()).await;
                    let done = match quiet {
                        Ok(Ok(false)) => match self.point(id, pid, at, None, "", false).await {
                            Ok(true) => Clicked::Yes,
                            Ok(false) => Clicked::No,
                            Err(_) => Clicked::Unsure,
                        },
                        _ => Clicked::Stop,
                    };
                    let _ = tell.send(done);
                }
            }
        }
    }
    /// The pointer clicks at a place of a window, or takes what is there to another place, and
    /// goes back to where the person left it. Says whether the window was there to take it.
    async fn hand(
        &self,
        id: &str,
        pid: u64,
        from: (i64, i64),
        to: Option<(i64, i64)>,
        gesture: &str,
    ) -> Result<bool> {
        self.point(id, pid, from, to, gesture, true).await
    }
    /// `twice`: when another window was in front for a moment, it is tried once more at the same
    /// place. Not for an open list: that closes then, and something else is at this place.
    async fn point(
        &self,
        id: &str,
        pid: u64,
        from: (i64, i64),
        to: Option<(i64, i64)>,
        gesture: &str,
        twice: bool,
    ) -> Result<bool> {
        let helper = if cfg!(windows) {
            "PairkitePoint.exe"
        } else {
            "PairkitePoint"
        };
        let held = to.map(|_| from);
        for again in [true, false] {
            let mut cmd = Command::new(self.binary.with_file_name(helper));
            cmd.args([&id[2..], &pid.to_string()]);
            cmd.args([from.0.to_string(), from.1.to_string()]);
            match (to, gesture) {
                (Some((x, y)), _) => {
                    cmd.args(["take", &x.to_string(), &y.to_string()]);
                }
                (None, "") => {}
                (None, gesture) => {
                    cmd.arg(gesture);
                }
            }
            let code = self.with_pointer(cmd, "", held, true).await?["exitCode"].take();
            // On Windows these two say that no button was pressed.
            if code == 0 || !again || !twice || cfg!(not(windows)) || code != 5 && code != 6 {
                return Ok(code == 0);
            }
            // Another window can come to the front for a moment. If it was the person, it stays.
            let wins = self.live_windows().await?;
            let win = unique(&wins, id)?;
            if focused(&wins, win) || self.pause().await? {
                return Ok(false);
            }
            let (home, owner) = (private_home()?, (pid, string(&win["app"]).to_owned()));
            let selector = format!("--window-id={id}");
            Box::pin(self.to_front(home.path(), &selector, id, &owner, &wins)).await?;
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
        Ok(false)
    }
    /// The helper uses the pointer, which is the person's: it goes back to where they left it.
    /// Stopped on the way of a drag, it can still hold what it took. That goes back to its place.
    pub async fn with_pointer(
        &self,
        cmd: Command,
        input: &str,
        held: Option<(i64, i64)>,
        back: bool,
    ) -> Result<V> {
        let at = crate::tidy::native::pointer();
        let _own = crate::tidy::Own::new();
        let done = self.process(cmd, input, true).await;
        if done.is_err()
            && let Some(from) = held
        {
            crate::tidy::native::let_go(from.0, from.1);
        }
        if back && crate::tidy::at_work() {
            crate::tidy::native::pointer_back(at.0, at.1);
        }
        done
    }
    pub fn tick(&self) {
        system::ax_rest(system::REST);
        let Ok(mut s) = self.shell.try_lock() else {
            return;
        };
        s.retain(|_, session| !session.expired());
    }
    pub async fn browser(&self, r: &V) -> Result<V> {
        self.check()?;
        self.web.run(r, self.cancel.subscribe()).await
    }
    pub fn revoke(&self) {
        self.web.stop();
        self.cancel.send_replace(true);
        #[cfg(target_os = "macos")]
        self.sleep(None);
        if let Ok(mut s) = self.shell.try_lock() {
            s.clear();
        }
    }
    pub fn check(&self) -> Result<()> {
        ensure!(
            system::safe() && !*self.cancel.borrow(),
            "Session changed. Do not replay."
        );
        Ok(())
    }
    pub async fn process(&self, mut cmd: Command, input: &str, terminal: bool) -> Result<V> {
        let start = Instant::now();
        let cap = if terminal { 65536 } else { 8 * 1024 * 1024 };
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        cmd.creation_flags(0x08000000);
        let mut change = self.cancel.subscribe();
        let mut child = {
            let active = self.cancel.borrow();
            ensure!(system::safe() && !*active, "Session revoked");
            cmd.spawn()?
        };
        let pid = child.id().context("Missing child")?;
        #[cfg(windows)]
        let job = windows::contain(pid)?;
        let mut stdin = child.stdin.take().unwrap();
        let mut out = child.stdout.take().unwrap();
        let mut err = child.stderr.take().unwrap();
        async fn drain(
            reader: &mut (impl tokio::io::AsyncRead + Unpin),
            cap: usize,
        ) -> Result<(String, bool)> {
            let mut buf = [0; 8192];
            let mut bytes = vec![];
            let mut truncated = false;
            loop {
                let n = reader.read(&mut buf).await?;
                if n == 0 {
                    break;
                }
                let take = n.min(cap - bytes.len());
                truncated |= take < n;
                bytes.extend_from_slice(&buf[..take])
            }
            Ok((String::from_utf8_lossy(&bytes).to_string(), truncated))
        }
        let io = async {
            let (a, b, c) =
                tokio::join!(drain(&mut out, cap), drain(&mut err, 65536), async move {
                    stdin.write_all(input.as_bytes()).await
                });
            c?;
            Ok::<_, anyhow::Error>((a?, b?))
        };
        tokio::pin!(io);
        let deadline = tokio::time::sleep(Duration::from_secs(if terminal { 60 } else { 25 }));
        tokio::pin!(deadline);
        let mut output = None;
        let status = loop {
            tokio::select! {
            biased;
            _=change.changed()=>break None,
            _=&mut deadline=>break None,
            v=&mut io,if output.is_none()=>output=Some(v),
            status=child.wait()=>break Some(status)
            }
        };
        #[cfg(unix)]
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
        #[cfg(windows)]
        drop(job);
        if status.is_none() {
            let _ = child.kill().await;
            bail!("Stopped or timed out. Check state before continuing.")
        }
        let status = status.unwrap()?;
        let ((stdout, trunc), (stderr, errtrunc)) = match output {
            Some(v) => v?,
            None => match tokio::time::timeout(Duration::from_millis(350), io).await {
                Ok(v) => v?,
                Err(_) if terminal => {
                    return Ok(
                        json!({"ok":true,"exitCode":status.code(),"stdout":"","stderr":"","stdoutTruncated":true,"stderrTruncated":true,"pipesHeld":true,"next":"Output unavailable. Inspect first. Do not replay."}),
                    );
                }
                Err(_) => bail!("Output held open. Inspect state. Do not replay."),
            },
        };
        self.check()?;
        if terminal {
            let denied = cfg!(target_os = "macos")
                && ["operation not permitted", "permission denied"]
                    .iter()
                    .any(|p| stderr.to_lowercase().contains(p));
            let mut result = json!({"ok":true,"exitCode":status.code(),"stdout":stdout,"stderr":stderr,"stdoutTruncated":trunc,"stderrTruncated":errtrunc,"timedOut":false,"durationMs":start.elapsed().as_millis()});
            if denied {
                result["next"] = json!(
                    "Check the exact path and file permissions. Ask the owner to choose the project or review Files & Folders. Do not scan other folders or request broad access."
                );
            }
            return Ok(result);
        }
        ensure!(!trunc, "Desktop output limit exceeded");
        // A window of 60 levels (Numbers) is past the usual limit of 128 nested values.
        let mut read = serde_json::Deserializer::from_str(&stdout);
        read.disable_recursion_limit();
        let reply = <V as serde::Deserialize>::deserialize(&mut read)
            .context("Invalid desktop response")?;
        if reply["ok"] != true {
            let message = string(&reply["error"]["message"]);
            let code = string(&reply["error"]["code"]);
            if cfg!(target_os = "macos")
                && (code == "PERM_DENIED" || message.contains("AXFrontmost"))
            {
                // Name the permission macOS actually refused; it is not always Accessibility.
                let which = if message.to_lowercase().contains("screen") {
                    "Screen Recording"
                } else {
                    "Accessibility"
                };
                bail!(
                    "macOS denied {which} for this action ({code}: {message}). Session grants are separate. Ask the owner to turn on Zoop in Privacy & Security → {which}; after an app update the switch can look on but need turning off and on. Then inspect the exact window again. Do not replay or use --force."
                )
            }
            if message.contains("--force") {
                bail!(
                    "Action blocked by the desktop safety check. Do not force or substitute a shortcut. Inspect the target and ask the owner if needed."
                )
            }
        }
        if reply["ok"] != true {
            return Err(InputRefusal(reply["error"].clone()).into());
        }
        Ok(reply["data"].clone())
    }
    // Menu commands are disabled while their app is in the background: bring the
    // window forward, then find the same item again by its names and click it.
    async fn menu_click(
        &self,
        home: &Path,
        id: &str,
        owner: &(u64, String),
        wins: &[V],
        path: &[String],
        ref_timeout: &str,
    ) -> Result<V> {
        // Menus belong to app windows, never to panels.
        let selector = &format!("--window-id={id}");
        let foreground = wins
            .iter()
            .filter(|w| w["focused"] == true)
            .collect::<Vec<_>>();
        ensure!(
            foreground.len() <= 1 && foreground.iter().all(|w| !protected(w)),
            "Foreground ambiguous or protected. Nothing clicked."
        );
        self.to_front(home, selector, id, owner, wins).await?;
        self.check()?;
        let mut fresh = self
            .desktop(
                home,
                &[
                    "snapshot",
                    selector,
                    "--surface=menubar",
                    "--max-depth=30",
                    "--timeout-ms=8000",
                ],
                "",
            )
            .await?;
        ensure!(
            fresh["app"] == owner.1 && fresh["identity_unproven"] != true,
            "Unproven window identity"
        );
        prune_menu(&mut fresh["tree"], &owner.1);
        let mut now = HashMap::new();
        menu_paths(&fresh["tree"], &mut vec![], &mut now);
        let found: Vec<_> = now.iter().filter(|(_, p)| p.as_slice() == path).collect();
        ensure!(
            found.len() == 1,
            "Menu item changed. Read the menu again (STALE_REF)"
        );
        let item = found[0].0.clone();
        // A menu command (Paste, AutoFill, Emoji) acts on the focused field, which
        // the menu read never sees: keep private entry with the owner.
        #[cfg(target_os = "macos")]
        let field = {
            let app = owner.0;
            move || system::input_of(app)
        };
        #[cfg(windows)]
        let field = system::focused_input;
        let labels = system::answer(field).await?;
        ensure!(
            !labels.unwrap_or_default().lines().any(private_search),
            "A private field (password or code) has keyboard focus. Nothing clicked. Hand control to the owner. (OWNER_INPUT_REQUIRED)"
        );
        self.check()?;
        let done = self.desktop(home, &["click", &item, ref_timeout], "").await;
        match &done {
            // "Export as PDF…" opens a panel, and its app is in front already.
            Err(e)
                if e.downcast_ref::<InputRefusal>()
                    .is_some_and(|e| foreground_needed(&e.0, "click")) =>
            {
                self.check()?;
                self.desktop(home, &["click", &item, ref_timeout, "--headed"], "")
                    .await
            }
            _ => done,
        }
    }
    async fn desktop(&self, home: &Path, args: &[&str], input: &str) -> Result<V> {
        let ask = || {
            let mut cmd = Command::new(&self.binary);
            cmd.args(args)
                .env_clear()
                .envs(environment())
                .env("AGENT_DESKTOP_HOME", home)
                .current_dir(home);
            Box::pin(self.process(cmd, input, false))
        };
        // It can click or press keys for any of them, also where nothing was said of that.
        let reads = matches!(args[0], "snapshot" | "get" | "find") || args[0].starts_with("list-");
        let own = (!reads).then(crate::tidy::Own::new);
        #[cfg(windows)]
        if args[0] == "focus-window"
            && let Some(wid) = args.iter().find_map(|a| a.strip_prefix("--window-id=w-"))
            && let Ok(wid) = wid.parse()
            && system::answer(move || windows::come(wid)).await?
        {
            return Ok(json!({"focused":true}));
        }
        let mut done = match ask().await {
            Err(e) if args[0] == "click" => chosen_unseen(e),
            done => done,
        };
        // An app that is just starting, or busy, does not answer yet. Nothing was done so far.
        let silent = |e: &anyhow::Error| {
            e.to_string().contains("surface read failed") && (reads || not_begun(e))
        };
        for wait in [700, 1500] {
            if !done.as_ref().is_err_and(silent) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(wait)).await;
            self.check()?;
            done = ask().await;
        }
        // Most steps ask the app, and use no key or pointer.
        let asked = |s: &V| s["mechanism"] == "semantic_api" || s["outcome"] == "skipped";
        let steps = done.as_ref().ok().and_then(|d| d["steps"].as_array());
        match own {
            Some(own) if steps.is_some_and(|s| !s.is_empty() && s.iter().all(asked)) => own.quiet(),
            own => drop(own),
        }
        #[cfg(target_os = "macos")]
        if done
            .as_ref()
            .is_err_and(|e| e.to_string().contains("did not become frontmost"))
            && tokio::task::spawn_blocking(crate::tidy::native::system_asks).await?
        {
            bail!(
                "macOS is asking its user something, in front of everything else on that Mac, so nothing was sent. Only the person there can answer it. Tell your user, then try again. (OWNER_INPUT_REQUIRED)"
            );
        }
        done
    }
    /// Where a template for a new document is, once it can be seen. The list of them makes new ones
    /// while it scrolls, so it is found by its name again.
    #[cfg(target_os = "macos")]
    async fn template(&self, home: &Path, selector: &str, reference: &str) -> Result<(i64, i64)> {
        let ask = ["get", reference, "--property=title", "--timeout-ms=2000"];
        let name = self.desktop(home, &ask, "").await?["value"].take();
        ensure!(
            name.is_string(),
            "This template has no name. Nothing was clicked."
        );
        fn find(n: &V, name: &V) -> Option<(i64, i64)> {
            let hidden = |n: &V| {
                let states = n["states"].as_array();
                states.is_some_and(|a| a.iter().any(|s| s == "offscreen"))
            };
            if n["role"] == "button" && n["name"] == *name && !hidden(n) {
                let [x, y, wide, high] =
                    ["x", "y", "width", "height"].map(|k| n["bounds"][k].as_f64());
                return Some(((x? + wide? / 2.) as i64, (y? + high? / 2.) as i64));
            }
            let mut inside = n["children"].as_array().into_iter().flatten();
            inside.find_map(|c| find(c, name))
        }
        for again in [true, false] {
            let look = [
                "snapshot",
                selector,
                "--include-bounds",
                "--timeout-ms=4000",
            ];
            let all = self.desktop(home, &look, "").await?;
            if let Some(at) = find(&all["tree"], &name) {
                return Ok(at);
            }
            if again {
                let _ = self
                    .desktop(home, &["scroll-to", reference, "--timeout-ms=3000"], "")
                    .await;
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        }
        bail!("This template cannot be seen now, so nothing was clicked. Scroll to it first.")
    }
    /// Shows a control that is further up or down the page. Chrome gives a place at the edge for
    /// it, which looks like being there already. With the keyboard in it, it is shown for sure.
    async fn bring_into_view(&self, home: &Path, reference: &str, front: bool) -> bool {
        let there = ["scroll-to", reference, "--timeout-ms=3000"];
        let mut done = self.desktop(home, &there, "").await.is_ok();
        let mut focus = vec!["focus", reference, "--timeout-ms=2000"];
        if front {
            focus.push("--headed");
        }
        done |= self.desktop(home, &focus, "").await.is_ok();
        tokio::time::sleep(Duration::from_millis(300)).await;
        done
    }
    /// TextEdit and the like keep a new document in iCloud Drive, and give it a name of their own a
    /// few seconds later. An open Save panel holds that up. Once the document is saved it still
    /// comes, and moves the document from where it was saved to there. So the name has to be first.
    /// It can be the very one that the window had: then the document is in a file from now on.
    #[cfg(target_os = "macos")]
    async fn wait_for_name(&self, pid: u64, id: &str, was: &str) -> Result<()> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(8) {
            match document(pid, id).await {
                Some((title, _)) if title != was => break,
                Some((_, true)) => {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    break;
                }
                // It keeps nothing by itself here.
                Some((_, false)) if start.elapsed() > Duration::from_secs(2) => break,
                _ => tokio::time::sleep(Duration::from_millis(200)).await,
            }
            self.check()?;
        }
        Ok(())
    }
    /// Fills cells of a spreadsheet. The keyboard stays where it is.
    async fn fill(
        &self,
        home: &Path,
        (selector, app): (&str, &str),
        cells: &[(&str, rows::Cell, &str)],
    ) -> Result<V> {
        // A write takes 150 ms, and does not begin with less than 400 left. Then it waits for the
        // cell to say this very text. A heading never does, so it is not waited for: a look at the
        // window tells of them all. What is not there then gets more time.
        let mut left: Vec<_> = cells
            .iter()
            .map(|(cell, at, text)| (cell.to_string(), *at, *text))
            .collect();
        for wait in [560, 1500, 4000] {
            let mut unsure = vec![];
            for (cell, at, text) in &left {
                match Box::pin(self.fill_one(home, app, cell, text, wait)).await {
                    Ok(_) => {}
                    Err(e) if timed_out(&e) => unsure.push((*at, *text)),
                    Err(e) if cells.len() == 1 => return Err(e),
                    Err(e) => bail!(
                        "Not every cell was filled: {} was not. {e}",
                        rows::cell_name(*at)
                    ),
                }
            }
            left.clear();
            if unsure.is_empty() {
                break;
            }
            self.check()?;
            let look = ["snapshot", selector, "--max-depth=60", "--timeout-ms=5000"];
            let tree = self.desktop(home, &look, "").await?["tree"].take();
            let now: HashMap<_, _> = rows::cells(&tree)
                .into_iter()
                .map(|(r, a)| (a, r))
                .collect();
            for (at, text) in unsure {
                let cell = now.get(&at).context("The table changed meanwhile")?;
                if rows::name_of(&tree, cell).is_none_or(|name| cell_text(name) != text.trim()) {
                    left.push((cell.clone(), at, text));
                }
            }
        }
        ensure!(
            left.is_empty(),
            "Not every cell was filled: {} did not take the text for sure. Read the window.",
            rows::cell_name(left[0].1)
        );
        let last = cells.last().map_or(String::new(), |c| rows::cell_name(c.1));
        Ok(
            json!({"disposition":{"delivery":"delivered_unverified"},"filled":cells.len(),"to":last}),
        )
    }
    async fn fill_one(
        &self,
        home: &Path,
        app: &str,
        cell: &str,
        text: &str,
        wait: u32,
    ) -> Result<()> {
        self.check()?;
        // A click on the next cell while a formula is open would become a part of it.
        let wait = if text.starts_with('=') { 3000 } else { wait };
        let wait = format!("--timeout-ms={wait}");
        let write = ["set-value", cell, "--stdin", &wait];
        match self.desktop(home, &write, text).await {
            // A formula has a window of its own, and return is what it waits for.
            Err(e) if e.to_string().contains("moved the edit out of the cell") => {
                let app = format!("--app={app}");
                self.desktop(home, &["press", "return", &app], "").await?;
                tokio::time::sleep(Duration::from_millis(150)).await;
                Ok(())
            }
            other => other.map(|_| ()),
        }
    }
    /// Turns a box on or off by naming the state it should have. Once only: what a page shows can
    /// be older than what was done to it, and a second try would undo the first. None: it is no
    /// box, or nothing was done.
    async fn set_box(&self, home: &Path, reference: &str) -> Result<Option<V>> {
        self.check()?;
        let wait = "--timeout-ms=2000";
        let ask = ["is", reference, "--property", "checked", wait];
        let Ok(now) = self.desktop(home, &ask, "").await else {
            return Ok(None);
        };
        let Some(on) = now["result"]
            .as_bool()
            .filter(|_| now["applicable"] == true)
        else {
            return Ok(None);
        };
        let set = [if on { "uncheck" } else { "check" }, reference, wait];
        let error = match self.desktop(home, &set, "").await {
            Ok(done) => return Ok(Some(done)),
            Err(error) => error,
        };
        let refusal = error.downcast_ref::<InputRefusal>().map(|e| e.0.clone());
        let refusal = refusal.unwrap_or_default();
        if refusal["disposition"]["delivery"] == "not_delivered" {
            return Ok(None);
        }
        if refusal["details"]["kind"] == "post_action_verification" {
            return Ok(Some(
                json!({"disposition":{"delivery":"delivered_unverified"},"effect":"not_observed"}),
            ));
        }
        Err(error)
    }
    /// Puts a window in front, whatever was there.
    pub async fn raise(&self, selector: &str) -> Result<()> {
        let home = self.list_home.get().context("No window list yet")?.path();
        self.desktop(home, &["focus-window", selector, "--headed"], "")
            .await?;
        Ok(())
    }
    async fn list(&self, dir: &Path) -> Result<Vec<V>> {
        let data = self
            .desktop(dir, &["list-windows", "--timeout-ms=5000"], "")
            .await?;
        let list = data
            .as_array()
            .or_else(|| data["windows"].as_array())
            .context("Missing window list")?;
        #[cfg(target_os = "macos")]
        let named;
        #[cfg(target_os = "macos")]
        let list = if crate::capture::screen_access() {
            list
        } else {
            named = titled(list.clone()).await?;
            &named
        };
        let (mut wins, mut messages) = (vec![], vec![]);
        let mut places = HashMap::new();
        #[cfg(target_os = "macos")]
        let in_sight = |pid: u64| {
            let mut of_it = list.iter().filter(|w| w["pid"] == pid);
            of_it.any(|w| w["state"]["visible"] == true)
        };
        for w in list {
            let Some(pid) = w["pid"].as_u64() else {
                continue;
            };
            if pid == 0 || pid == std::process::id() as u64 {
                continue;
            }
            #[cfg(unix)]
            if pid == unsafe { libc::getppid() } as u64 {
                continue;
            }
            let id = string(&w["id"]);
            if !valid_id(id) {
                continue;
            }
            let app = w.get("app_name").unwrap_or(&w["app"]);
            if matches!(
                string(app).to_lowercase().as_str(),
                "zoop" | "zoop lab" | "pairkite" | "pairkite.exe" | "zoop.exe"
            ) {
                continue;
            }
            let flag = |names: [&str; 2]| {
                names
                    .iter()
                    .find_map(|&name| w["state"][name].as_bool().or_else(|| w[name].as_bool()))
            };
            // Windows keeps the menus and hints of an app in small windows of their own. What is in
            // them reads as a part of the app's window.
            if w["title"] == "PopupHost" && flag(["is_focused", "focused"]) != Some(true) {
                continue;
            }
            // So are the buttons that Office lets float next to a chart or a picture.
            let tiny = |k: &str| w["bounds"][k].as_f64().is_some_and(|n| n <= 80.0);
            if cfg!(windows)
                && w["title"] == ""
                && tiny("width")
                && tiny("height")
                && flag(["is_focused", "focused"]) != Some(true)
            {
                continue;
            }
            // The Writing Tools button and the word suggestions of a Mac float over the text in
            // windows of their own, named like the app. They are not where an app goes on.
            if cfg!(target_os = "macos")
                && w["title"] == *app
                && w["bounds"]["height"].as_f64().is_some_and(|h| h < 100.0)
                && flag(["is_focused", "focused"]) != Some(true)
            {
                continue;
            }
            let minimized = flag(["minimized", "is_minimized"]);
            // An app that is busy does not say which of its windows are real. Chrome keeps some that
            // it closed long ago.
            #[cfg(target_os = "macos")]
            if minimized != Some(true)
                && w["state"]["visible"] == false
                && in_sight(pid)
                && window_number(id).is_some_and(crate::tidy::native::unseen)
            {
                continue;
            }
            let mut readable = flag(["accessible", "is_accessible"]);
            // The app will come: until then there is nothing in this window to use.
            if empty_frame(string(app)) && minimized != Some(true) {
                readable = Some(false);
            }
            if small(w, string(app)) {
                messages.push((wins.len(), u32::try_from(pid)?, window_number(id)));
            }
            places.insert(id.to_owned(), w["bounds"].clone());
            wins.push(json!({
                "pid": pid, "windowId": id, "title": clip(&w["title"]), "app": clip(app),
                "focused": flag(["is_focused", "focused"]),
                "minimized": minimized,
                "accessible": readable
            }));
        }
        *self.places.lock().unwrap() = places;
        let (mut known, mut advice) = (std::mem::take(&mut *self.messages.lock().unwrap()), vec![]);
        known.retain(|wid, _| messages.iter().any(|(.., w)| *w == Some(*wid)));
        for (at, pid, wid) in messages {
            let Some(wid) = wid else { continue };
            // One that was no message at first does not become one.
            let (first, seen) = (!known.contains_key(&wid), known.get(&wid).copied());
            let (since, page) = seen.unwrap_or((Instant::now(), None));
            let look = move || {
                let over = crate::tidy::native::window_over(pid, wid);
                // Just made, it can still miss in the page.
                if first && over.is_none() {
                    std::thread::sleep(Duration::from_millis(150));
                    return crate::tidy::native::window_over(pid, wid);
                }
                over
            };
            let page = match page {
                None if since.elapsed() < Duration::from_secs(3) => system::answer(look).await?,
                known => known,
            };
            known.insert(wid, (since, page));
            match page {
                Some((_, true)) => advice.push(at),
                Some((page, _)) => wins[at]["over"] = json!(format!("w-{page}")),
                None => {}
            }
        }
        // "Make Chrome faster" and the like: that is read as a part of the page's window as well.
        for at in advice.into_iter().rev() {
            wins.remove(at);
        }
        self.messages.lock().unwrap().extend(known);
        #[cfg(windows)]
        self.shows.lock().unwrap().retain(|path, shown| {
            let w = wins.iter().find(|w| w["windowId"] == shown.window.as_str());
            w.is_none_or(|w| shown.still(path, string(&w["title"])))
        });
        let ids = wins.iter().map(|w| string(&w["windowId"]));
        let mut arrivals = self.arrivals.lock().unwrap();
        // A browser keeps windows that nobody sees, and shows them again now and then.
        let known = arrivals.known.iter().map(|id| json!({"windowId":id}));
        let known: Vec<V> = known.collect();
        let back = wins.iter().filter(|w| {
            browser(string(&w["app"]))
                && !arrivals.known.contains(string(&w["windowId"]))
                && !crate::tidy::made_since(&known, 0, w)
        });
        let back: Vec<String> = back.map(|w| string(&w["windowId"]).to_owned()).collect();
        arrivals.look(ids, |id| {
            let w = wins.iter().find(|w| w["windowId"] == id)?;
            crate::tidy::native::app_age(u32::try_from(w["pid"].as_u64()?).ok()?)
        });
        arrivals.theirs.extend(back);
        drop(arrivals);
        Ok(wins)
    }
    pub async fn exclusive(
        &self,
    ) -> (
        tokio::sync::MutexGuard<'_, ()>,
        tokio::sync::RwLockWriteGuard<'_, ()>,
    ) {
        let guard = self.input.lock().await;
        let exclusive = self.inventory.write().await;
        self.reads.lock().await.take();
        (guard, exclusive)
    }

    /// Where this window was a moment ago, when the windows were listed.
    pub fn place(&self, id: &V) -> V {
        let places = self.places.lock().unwrap();
        places.get(string(id)).cloned().unwrap_or_default()
    }
    pub async fn live_windows(&self) -> Result<Vec<V>> {
        self.check()?;
        if self.list_home.get().is_none() {
            let _ = self.list_home.set(private_home()?);
        }
        let home = self.list_home.get().unwrap().path();
        let wins = self.list(home).await?;
        #[cfg(target_os = "macos")]
        if self.question_down(&wins).await {
            return self.list(home).await;
        }
        Ok(wins)
    }

    // Share only an enumeration that was in flight when this read began.
    // Inputs always re-list independently, never through this path.
    async fn read_list(&self) -> Result<Vec<V>> {
        let requested = Instant::now();
        let mut current = self.reads.lock().await;
        self.check()?;
        if let Some((finished, rows)) = &*current
            && *finished > requested
        {
            return Ok(rows.clone());
        }
        let rows = self.live_windows().await?;
        *current = Some((Instant::now(), rows.clone()));
        Ok(rows)
    }
    /// Has something opened. A Mac can ask the person about an app from the internet first, and
    /// nothing goes on until they answered.
    #[cfg(unix)]
    async fn opened(&self, c: Command) -> Result<V> {
        let mut done = Box::pin(self.process(c, "", true));
        loop {
            tokio::select! {
                v = &mut done => return v,
                _ = tokio::time::sleep(Duration::from_millis(1500)) => {}
            }
            let wins = self.live_windows().await?;
            let asks = wins.iter().find(|w| w["app"] == "CoreServicesUIAgent");
            ensure!(
                asks.is_none(),
                "Nothing was opened yet: macOS asks the user something first, like whether to open an app that was downloaded. Tell them to answer it on the screen, then do this again."
            );
        }
    }
    /// A browser tells nothing of a new page while other windows cover it whole. In sight for a
    /// moment, it does. Says whether the page is there now.
    #[cfg(target_os = "macos")]
    async fn page_back(&self, id: &str) -> Result<bool> {
        let wid = window_number(id).context("Invalid window")?;
        let there = async |pid: u32, most: u64| -> Result<bool> {
            let start = Instant::now();
            loop {
                let page = move || crate::tidy::native::page(pid, wid).is_some();
                if tokio::task::spawn_blocking(page).await? {
                    return Ok(true);
                }
                if start.elapsed() > Duration::from_millis(most) {
                    return Ok(false);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        let wins = self.live_windows().await?;
        let win = unique(&wins, id)?;
        let owner = (
            win["pid"].as_u64().context("Window owner")?,
            string(&win["app"]).to_owned(),
        );
        let pid = u32::try_from(owner.0)?;
        // It can be on its way.
        if there(pid, 700).await? {
            return Ok(true);
        }
        {
            let mut last = self.brought.lock().unwrap();
            let now = Instant::now();
            let again = |(w, at): &(String, Instant)| w == id && at.elapsed().as_secs() < 15;
            if focused(&wins, win)
                || protected(win)
                || win["minimized"] == true
                || last.as_ref().is_some_and(again)
            {
                return Ok(false);
            }
            *last = Some((id.to_owned(), now));
        }
        let _turn = self.exclusive().await;
        self.check()?;
        let home = private_home()?;
        let selector = format!("--window-id={id}");
        Box::pin(self.to_front(home.path(), &selector, id, &owner, &wins)).await?;
        let back = there(pid, 2500).await;
        self.give_back().await;
        back
    }
    /// Opens a web address in the default browser without raising it, then reports
    /// the browser window whose title changed (or the new one).
    /// Brings one window to the front, and proves that it is this one that is there now.
    async fn to_front(
        &self,
        home: &Path,
        selector: &str,
        id: &str,
        owner: &(u64, String),
        wins: &[V],
    ) -> Result<()> {
        #[cfg(target_os = "macos")]
        self.sleep(None);
        // Another window can come up at that moment. Nothing was sent, so once more does no harm.
        for again in [true, false] {
            Box::pin(self.borrow(wins, id)).await?;
            self.check()?;
            let there = self
                .desktop(home, &["focus-window", selector, "--headed"], "")
                .await;
            let after = self.list(home).await?;
            let target = unique(&after, id)?;
            ensure!(
                target["pid"] == owner.0 && target["app"] == owner.1 && !protected(target),
                "Target changed during focus. Nothing was sent."
            );
            // Its dialog stands for it.
            #[cfg(windows)]
            let focused = |all: &[V], target: &V| {
                let wid = window_number(id).unwrap_or(0);
                focused(all, target)
                    || windows::modal(wid).is_some_and(|d| d == system::front_window())
            };
            if there.is_ok() && focused(&after, target) {
                return Ok(());
            }
            if !again {
                there?;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        bail!("Target changed during focus. Nothing was sent.")
    }
    /// A control in a panel, pressed without its place on the screen. None when it is not there.
    #[cfg(target_os = "macos")]
    async fn in_sheet(
        &self,
        w: &Window,
        id: &str,
        reference: &str,
        option: Option<&str>,
    ) -> Result<Option<V>> {
        let (Some(c), Some(owner), Some(wid)) = (
            w.sheet.get(reference).cloned(),
            w.owner.as_ref(),
            id.strip_prefix("w-").and_then(|n| n.parse::<u32>().ok()),
        ) else {
            return Ok(None);
        };
        let at = (u32::try_from(owner.0)?, wid);
        let option = option.map(str::to_owned);
        self.check()?;
        let done = tokio::task::spawn_blocking(move || system::in_sheet(at, &c, option.as_deref()))
            .await?;
        Ok(match done {
            None => None,
            Some(Ok(seen)) => Some(json!({
                "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"panel"}],
                "disposition": {"delivery": if seen { "delivered_verified" } else { "delivered_unverified" }},
            })),
            Some(Err(has)) => {
                return Err(InputRefusal(json!({
                    "code": "ELEMENT_NOT_FOUND",
                    "message": format!("It has no such option. It has: {}.", clip(&json!(has))),
                    "disposition": {"delivery": "not_delivered", "retry": "safe"},
                }))
                .into());
            }
        })
    }
    /// An app answers nothing else while a menu of it is open, and the user would find it there. So
    /// before a step that has nothing to do with it, and when no step comes, it is closed.
    #[cfg(target_os = "macos")]
    async fn menu_away(&self, r: &V) {
        let (op, who, app) = (string(&r["op"]), string(&r["for"]), string(&r["app"]));
        let in_it = |id: &str, m: &OpenMenu| match op {
            "press" => {
                let keys = [
                    "escape", "return", "space", "up", "down", "left", "right", "home", "end",
                ];
                r["windowId"] == id && keys.contains(&string(&r["key"]))
            }
            "click" | "rightClick" | "control" => m.items.contains(string(&r["ref"])),
            "batch" | "flow" => true,
            "tidy" => r["action"] == "note",
            _ => false,
        };
        let away: Vec<String> = {
            let mut all = self.menus.lock().unwrap();
            let of = |id: &str, m: &OpenMenu| {
                m.open && (op.is_empty() || m.who == who || m.app == app) && !in_it(id, m)
            };
            let ids: Vec<_> = all.iter().filter(|(id, m)| of(id, m)).collect();
            let ids: Vec<_> = ids.into_iter().map(|(id, _)| id.clone()).collect();
            let gone = ids.iter().filter_map(|id| all.remove(id));
            gone.map(|m| m.app).collect()
        };
        for app in away {
            let Ok(home) = private_home() else { return };
            let app = format!("--app={app}");
            let look = [
                "snapshot",
                &app,
                "--surface=menu",
                "--max-depth=2",
                "--timeout-ms=1500",
            ];
            // With no menu there any more, escape would go to something else.
            if self.desktop(home.path(), &look, "").await.is_ok() {
                let _own = crate::tidy::Own::new();
                let _ = self
                    .desktop(home.path(), &["press", "escape", &app], "")
                    .await;
            }
        }
    }
    /// The dropdown of a web page is a menu of the Mac around a list in the page. Only the list
    /// can be told what to choose, and only return in the menu keeps the choice. None when this
    /// is no such dropdown, and nothing was done but opening and closing it.
    #[cfg(target_os = "macos")]
    async fn choose(
        &self,
        home: &Path,
        selector: &str,
        reference: &str,
        option: &str,
        owner: &(u64, String),
    ) -> Result<Option<V>> {
        let root = format!("--root={reference}");
        let look = async |at: &str| -> Result<V> {
            let args = ["snapshot", selector, at, "--timeout-ms=2500"];
            Ok(self.desktop(home, &args, "").await?["tree"].take())
        };
        // Safari does not tell of the list in the page, and its menu keeps what is chosen in it.
        let list = if owner.1 == "Safari" {
            "--surface=menu"
        } else {
            &root
        };
        let says = rows::shows;
        let pid = u32::try_from(owner.0)?;
        // A menu takes the keyboard of the app in front, and nothing is sent when none is open.
        let key = async |k: &'static str| -> Result<()> {
            self.check()?;
            tokio::task::spawn_blocking(move || {
                let _own = crate::tidy::Own::new();
                system::in_front(pid) && system::real_key(pid, 0, k) == Some(true)
            })
            .await?;
            Ok(())
        };
        // A dropdown that the page makes by itself has its list anywhere in the page, and none of it
        // is there before. In a long page that takes a moment to read.
        let all = async || -> Result<V> {
            let args = [
                "snapshot",
                selector,
                "--include-bounds",
                "--timeout-ms=6000",
            ];
            Ok(self.desktop(home, &args, "").await?["tree"].take())
        };
        let closed = look(&root).await.unwrap_or_default();
        // Safari tells only once it is open which kind it is.
        let safari = owner.1 == "Safari";
        let made = !closed.is_null() && !rows::has_options(&closed);
        let before = match made {
            true => all().await.ok(),
            false => None,
        };
        self.check()?;
        let open = ["click", reference, "--timeout-ms=4000", "--headed"];
        let mut unsure = None;
        match self.desktop(home, &open, "").await {
            Ok(_) => {}
            Err(e) if no_click(&e) => {
                self.bring_into_view(home, reference, true).await;
                self.check()?;
                self.desktop(home, &open, "").await?;
            }
            // It can have been clicked all the same, and once more would close it again.
            Err(e) => unsure = Some(e),
        }
        let one = (reference, root.as_str(), option.trim());
        if !safari && let Some(before) = &before {
            return Box::pin(self.choose_drawn(home, selector, one, (before, &closed), &open))
                .await
                .map(Some);
        }
        let mut has: Vec<(String, String)> = vec![];
        // An item of a menu of the system has only its name. One that the page draws says with a
        // value whether it is chosen, and some Safaris tell of it here as well.
        let mut drawn = false;
        for _ in 0..10 {
            tokio::time::sleep(Duration::from_millis(120)).await;
            fn items(n: &V, says: &dyn Fn(&V) -> String, out: &mut Vec<(String, String)>) {
                for c in n["children"].as_array().into_iter().flatten() {
                    if matches!(string(&c["role"]), "menuitem" | "option")
                        && let Some(r) = c["ref_id"].as_str()
                    {
                        out.push((says(c), r.into()));
                    }
                    items(c, says, out);
                }
            }
            has.clear();
            let Ok(open) = look(list).await else {
                continue;
            };
            items(&open, &says, &mut has);
            drawn = safari && rows::drawn_items(&open);
            // A closed one has only its choice in it.
            if has.len() > 1 {
                break;
            }
        }
        if (has.is_empty() || drawn)
            && let Some(before) = &before
        {
            return Box::pin(self.choose_drawn(home, selector, one, (before, &closed), &open))
                .await
                .map(Some);
        }
        let same = |a: &str, b: &str| a.to_lowercase() == b.to_lowercase();
        let mut fits: Vec<_> = has
            .iter()
            .filter(|(name, _)| name == option.trim())
            .collect();
        if fits.is_empty() {
            fits = has
                .iter()
                .filter(|(name, _)| same(name, option.trim()))
                .collect();
        }
        let [(name, item)] = fits.as_slice() else {
            key("escape").await?;
            if has.len() < 2 {
                return unsure.map_or(Ok(None), Err);
            }
            let all: Vec<_> = has.iter().take(40).map(|(n, _)| clip(&json!(n))).collect();
            let all = all.join(", ");
            return Err(InputRefusal(json!({
                "code": "ELEMENT_NOT_FOUND",
                "message": format!("It has no such option, or more than one. It has: {all}."),
                "disposition": {"delivery": "not_delivered", "retry": "safe"},
            }))
            .into());
        };
        self.check()?;
        self.desktop(home, &["click", item, "--timeout-ms=3000"], "")
            .await?;
        let opened = |now: &V| {
            now["states"]
                .as_array()
                .is_some_and(|a| a.iter().any(|s| s == "expanded"))
        };
        // Chrome's list stays open until return. With the list closed, return would send the form.
        if owner.1 != "Safari" && opened(&look(&root).await?) {
            key("return").await?;
        }
        let mut seen = false;
        for _ in 0..8 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let now = look(&root).await?;
            seen = !opened(&now) && same(&says(&now), name);
            if seen {
                break;
            }
        }
        if !seen && let Ok(now) = look(&root).await {
            not_chosen(&rows::shows(&now), name)?;
        }
        Ok(Some(json!({
            "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"menu choice"}],
            "disposition": {"delivery": if seen { "delivered_verified" } else { "delivered_unverified" }},
        })))
    }
    /// A real click on these words, when they came up in the page just now and can be seen there.
    #[cfg(target_os = "macos")]
    async fn click_came(
        &self,
        home: &Path,
        selector: &str,
        before: &V,
        name: &str,
    ) -> Result<bool> {
        let args = [
            "snapshot",
            selector,
            "--include-bounds",
            "--timeout-ms=6000",
        ];
        let Ok(mut now) = self.desktop(home, &args, "").await else {
            return Ok(false);
        };
        let Some((x, y)) = rows::words_that_came(before, &now["tree"].take(), name) else {
            return Ok(false);
        };
        let id = selector.trim_start_matches("--window-id=");
        let wins = self.live_windows().await?;
        let win = unique(&wins, id)?;
        let pid = win["pid"].as_u64().context("Invalid window")?;
        // A browser answers with a guess, and has the right answer a moment later.
        let (own, there) = (u32::try_from(pid)?, name.to_owned());
        let there = tokio::task::spawn_blocking(move || {
            let _ = crate::tidy::native::text_at(own, x, y);
            std::thread::sleep(Duration::from_millis(100));
            let words = crate::tidy::native::text_at(own, x, y).unwrap_or_default();
            crate::words::same(&words, &there)
        });
        if !there.await? || !focused(&wins, win) || self.pause().await? {
            return Ok(false);
        }
        self.check()?;
        self.hand(id, pid, (x, y), None, "").await
    }
    /// The same in a list that the page draws: what came up in the page when it was opened with
    /// `open`. `closed`: the dropdown before that.
    #[cfg(target_os = "macos")]
    async fn choose_drawn(
        &self,
        home: &Path,
        selector: &str,
        one: (&str, &str, &str),
        (before, closed): (&V, &V),
        open: &[&str],
    ) -> Result<V> {
        let done = Box::pin(self.choose_open(home, selector, one, (before, closed))).await;
        // Many such lists close as soon as another window comes to the front, of the person or of
        // another agent.
        let again = done.as_ref().is_err_and(no_click) && !rows::takes_text(closed) && {
            let look = ["snapshot", selector, one.1, "--timeout-ms=2500"];
            let now = self.desktop(home, &look, "").await.unwrap_or_default();
            let states = now["tree"]["states"].as_array();
            states.is_some_and(|a| a.iter().any(|s| s == "collapsed"))
        };
        if !again {
            return done;
        }
        self.check()?;
        if self.desktop(home, open, "").await.is_err() {
            return done;
        }
        Box::pin(self.choose_open(home, selector, one, (before, closed))).await
    }
    #[cfg(target_os = "macos")]
    async fn choose_open(
        &self,
        home: &Path,
        selector: &str,
        (reference, root, option): (&str, &str, &str),
        (before, closed): (&V, &V),
    ) -> Result<V> {
        let all = async || -> Result<V> {
            let args = [
                "snapshot",
                selector,
                "--include-bounds",
                "--timeout-ms=6000",
            ];
            Ok(self.desktop(home, &args, "").await?["tree"].take())
        };
        let (mut start, mut looks) = (Instant::now(), 0);
        let mut typed = false;
        let mut has = vec![];
        let write = ["set-value", reference, "--stdin", "--timeout-ms=3000"];
        let boxed = rows::takes_text(closed);
        let one = loop {
            tokio::time::sleep(Duration::from_millis(150)).await;
            self.check()?;
            if let Ok(now) = all().await {
                has = rows::came(before, &now);
                looks += 1;
            }
            match rows::one_option(&has, option) {
                Ok(Some(one)) => break one,
                Ok(None) => {}
                Err(several) => bail!(
                    "Its list is open and has several like that: {}. Nothing was chosen. Give one of them in full.",
                    several.join(", ")
                ),
            }
            // One that fetches its list takes a moment, and on a busy computer one look can take all
            // of that time.
            let patience = Duration::from_millis(if typed { 1600 } else { 900 });
            let most = Duration::from_secs(8);
            if start.elapsed() < patience || looks < 3 && start.elapsed() < most {
                continue;
            }
            // Only what can be seen is there, and nothing says that it can be clicked.
            let name = option.to_owned();
            if boxed && Box::pin(self.click_came(home, selector, before, &name)).await? {
                let (at, menu) = (String::new(), false);
                let says = name;
                break rows::Came { says, at, menu };
            }
            // A box that is typed in shows only what fits what is typed.
            if !typed && boxed {
                typed = true;
                if self.desktop(home, &write, option).await.is_ok() {
                    (start, looks) = (Instant::now(), 0);
                    continue;
                }
            }
            let names: Vec<_> = has.iter().take(40).map(|c| c.says.as_str()).collect();
            let what = match names.is_empty() {
                true => "No list came up. Read the window to see what the click did.".to_owned(),
                false => format!(
                    "Its list is open now and does not have that. It has: {}. Choose one of these, or press escape.",
                    names.join(", ")
                ),
            };
            // What was in the box before the search is in it again.
            let was = string(&closed["value"]);
            let back = !typed || self.desktop(home, &write, was).await.is_ok();
            let (note, delivery, retry) = match back {
                true => ("", "not_delivered", "safe"),
                false => (
                    " The box has the words of the search in it now.",
                    "delivered_unverified",
                    "unsafe",
                ),
            };
            return Err(InputRefusal(json!({
                "code": "ELEMENT_NOT_FOUND",
                "message": format!("Nothing was chosen. {what}{note}"),
                "disposition": {"delivery": delivery, "retry": retry},
            }))
            .into());
        };
        self.check()?;
        let (name, item) = (one.says, one.at);
        // A press takes the keyboard to the option first. Under a box that is typed in, many lists
        // close as soon as it leaves the box, and nothing is clicked. A real click leaves it there.
        let press = ["click", &item, "--timeout-ms=3000", "--headed"];
        let (soft, hard) = (&press[..3], &press[..]);
        let mut pressed = false;
        let mut done = match boxed {
            _ if item.is_empty() => Ok(V::Null),
            true => self.desktop(home, hard, "").await,
            false => self.desktop(home, soft, "").await,
        };
        if done.as_ref().is_err_and(no_click) {
            self.check()?;
            // One without a size, for those who cannot see the list. The one that can be seen comes
            // up a moment later.
            let none = done
                .as_ref()
                .is_err_and(|e| e.to_string().contains("zero-sized"));
            let mut came = false;
            for _ in 0..if boxed && none { 5 } else { 0 } {
                came = Box::pin(self.click_came(home, selector, before, &name)).await?;
                if came {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
                self.check()?;
            }
            if came {
                done = Ok(V::Null);
            } else {
                self.bring_into_view(home, &item, true).await;
                self.check()?;
                done = self.desktop(home, hard, "").await;
                if boxed && done.as_ref().is_err_and(no_click) {
                    self.check()?;
                    pressed = true;
                    done = self.desktop(home, soft, "").await;
                }
            }
        }
        done?;
        // The dropdown says it now, or the page drew another one in its place that does, or writes it
        // somewhere beside it.
        let was = rows::shows(closed);
        let (mut seen, mut same) = (was == name, false);
        // The words of the search are in the box, whether the press has arrived or not.
        let search = typed && pressed;
        let mut still = was.clone();
        let start = Instant::now();
        for look in 1.. {
            if seen || look > 2 && start.elapsed() > Duration::from_millis(2000) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
            let args = ["snapshot", selector, root, "--timeout-ms=2500"];
            let now = self.desktop(home, &args, "").await;
            let now = now.map(|mut n| n["tree"].take()).unwrap_or_default();
            let closed_now = rows::has(&now, "states", "collapsed");
            let says = rows::shows(&now);
            // Another one of its options.
            let wrong =
                says != was && !rows::like(&says, &name) && has.iter().any(|c| c.says == says);
            // Nothing more will tell: the list is closed, and the box has these words either way.
            if search && closed_now && rows::like(&says, &name) {
                break;
            }
            if !says.is_empty() {
                seen = says != was && !search && rows::like(&says, &name);
                same = says == was || wrong;
                still.clone_from(&says);
            }
            if says.is_empty() || same && look > 2 {
                let Ok(now) = all().await else {
                    continue;
                };
                let count = |what: &str| {
                    let of = |tree| (rows::dropdown_says(tree, what), rows::told(tree, what));
                    (of(&now), of(before))
                };
                let (now_says, said) = count(&name);
                // The option itself has these words too, as long as the list is open.
                let other = |c: &rows::Came| c.says != name && has.iter().any(|h| h.says == c.says);
                let shut = match has.len() {
                    0 | 1 => closed_now,
                    _ => !rows::came(before, &now).iter().any(other),
                };
                seen = !search && (now_says.0 > said.0 || shut && now_says.1 > said.1);
                let (now_says, said) = count(&was);
                same = wrong || !was.is_empty() && now_says.0 >= said.0;
            }
        }
        // A menu does something, and its button goes on saying the same.
        if !seen && !one.menu && same {
            not_chosen(&still, &name)?;
        }
        Ok(json!({
            "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"list choice"}],
            "disposition": {"delivery": if seen { "delivered_verified" } else { "delivered_unverified" }},
        }))
    }
    /// The window a page was opened in, once the page is there.
    async fn page_shown(&self, address: &str, was: &V, own: bool) -> Result<V> {
        let w = was;
        let (url, loaded) = self.page_ready(w, own).await?;
        // It had no name yet when its window came up.
        let now = self.live_windows().await.unwrap_or_default();
        let w = now.iter().find(|n| n["windowId"] == w["windowId"]);
        let w = w.unwrap_or(was);
        Ok(
            json!({"ok":true,"app":address,"windows":[w],"window":w,"url":url,"loaded":loaded,
            "next":if loaded {"The page is open in this browser window. Read it."} else {"The page opened in this browser window and is still loading."}}),
        )
    }
    /// Another page in the same tab, in a window of this agent: an address, or back, forward and
    /// reload. Otherwise every page would be one more tab.
    async fn go(&self, r: &V) -> Result<V> {
        let (id, to) = (string(&r["windowId"]), string(&r["app"]));
        let keys = match (to, cfg!(target_os = "macos")) {
            ("back", true) => "cmd+[",
            ("back", false) => "alt+left",
            ("forward", true) => "cmd+]",
            ("forward", false) => "alt+right",
            ("reload", true) => "cmd+r",
            ("reload", false) => "ctrl+r",
            _ => "",
        };
        ensure!(
            !keys.is_empty() || crate::validation::web_address(to),
            "Give a full web address starting with https://, or back, forward or reload. Nothing was done."
        );
        let wins = self.read_list().await?;
        let w = unique(&wins, id)?;
        ensure!(
            browser(string(&w["app"])) && !protected(w),
            "That is not the window of a browser. Nothing was done."
        );
        let pid = u32::try_from(w["pid"].as_u64().unwrap_or(0))?;
        let wid = crate::tidy::number(id);
        // They can go to a page of theirs while this waits, so whose page it is comes after that.
        self.pause().await?;
        ensure!(
            self.shows_own(string(&r["for"]), id, pid).await?,
            "The page in that window is not yours: its user opened it, or another agent. Nothing was done. Open yours with launch, it gets a window of its own."
        );
        let page = async || {
            let at = system::answer(move || crate::tidy::native::page(pid, wid)).await;
            at.ok().flatten().unwrap_or_default()
        };
        let (was, _) = page().await;
        self.check()?;
        // Return is for the address now, and not for the box that was written in last.
        if let Some(slot) = self.slot(id) {
            slot.lock().await.wrote = None;
        }
        let went = match keys.is_empty() {
            false => crate::tidy::Went::Written,
            true => {
                let to = to.to_owned();
                let go = move || {
                    let _own = crate::tidy::Own::new();
                    crate::tidy::native::go_to(pid, wid, &to)
                };
                system::answer(go).await?
            }
        };
        ensure!(
            went != crate::tidy::Went::Not,
            "This browser does not let its address bar be written to. Nothing was done. Open the page with launch instead."
        );
        if went == crate::tidy::Went::Written {
            let mut press =
                json!({"op":"press","windowId":id,"key":if keys.is_empty() {"return"} else {keys}});
            if r["for"].is_string() {
                press["for"] = r["for"].clone();
            }
            Box::pin(self.one_inner(&press)).await?;
        }
        // The old page is there until the new one answers. One that is only loaded again keeps its
        // address, and can be there before anybody looks.
        let again = to == "reload" || keys.is_empty() && crate::tidy::same_page(&was, to);
        let most = Duration::from_millis(if again { 700 } else { 4000 });
        let start = Instant::now();
        let mut moved = false;
        while !moved && start.elapsed() < most {
            tokio::time::sleep(Duration::from_millis(80)).await;
            self.check()?;
            let (at, loaded) = page().await;
            moved = at != was || !loaded;
        }
        ensure!(
            moved || again || keys.is_empty(),
            "The window still shows {was}. There may be no page to go {to} to. (NOT_MOVED)"
        );
        ensure!(
            moved || again,
            "The window still shows {was}. Read it: it can ask something before it leaves the page. (NOT_MOVED)"
        );
        let mut done = self.page_shown(to, w, false).await?;
        if done["loaded"] == true {
            done["next"] = json!("The page is open in the same tab. Read the window.");
        }
        Ok(done)
    }
    async fn open_address(&self, address: &str, within: &str, r: &V) -> Result<V> {
        ensure!(
            within.is_empty() || browser(within),
            "That is not a browser."
        );
        let browsers = async || -> Result<Vec<V>> {
            Ok(self
                .read_list()
                .await?
                .into_iter()
                // A message or a question over a page is no page.
                .filter(|w| browser(string(&w["app"])) && w["over"].is_null() && !protected(w))
                .collect())
        };
        let theirs = r["show"] != true && crate::tidy::at_work();
        let mut all = self.read_list().await?;
        #[cfg_attr(windows, allow(unused_mut))]
        let mut before = browsers().await?;
        // The one it will open in, and its tabs of now, so that the new one is known for sure.
        let target = if within.is_empty() {
            tokio::task::spawn_blocking(crate::tidy::native::default_browser).await?
        } else {
            within.to_owned()
        };
        let mut pids: Vec<u32> = before
            .iter()
            .filter(|w| target.is_empty() || crate::validation::is_app(w, &target))
            .filter_map(|w| w["pid"].as_u64().and_then(|p| u32::try_from(p).ok()))
            .collect();
        pids.sort_unstable();
        pids.dedup();
        // An agent works in a window of its own: the tabs of the person stay as they are, and two
        // agents are never in the same one. Its next pages open in there too.
        let mut own = false;
        if let [pid] = pids.as_slice()
            && !target.is_empty()
            // A new window takes the person out of what fills their screen.
            && !(cfg!(target_os = "macos") && theirs && crate::tidy::native::full_screen())
        {
            let (pid, who) = (*pid, string(&r["for"]).to_owned());
            own = system::answer(move || {
                let last = crate::tidy::native::main_window(pid);
                !crate::tidy::owns(&who, &format!("w-{last}"))
            })
            .await?;
            if own && theirs {
                self.pause().await?;
                // They can have gone to another window before that.
                all = self.read_list().await?;
            }
        }
        let mut hold = theirs
            .then(|| crate::tidy::Hold::new(&all, &target))
            .flatten();
        #[cfg(target_os = "macos")]
        if own && !system::chromium(&target) {
            // These take no wish for a window with the page.
            own = false;
            match self.own_window(r, &target, pids[0]).await? {
                Some((w, true)) => {
                    self.keep_in_sight(&w).await?;
                    let shown = self.page_shown(address, &w, true).await;
                    if let Some(hold) = hold.take() {
                        hold.settle().await;
                    }
                    return shown;
                }
                Some((_, false)) => before = browsers().await?,
                None => {}
            }
        }
        let of = pids.clone();
        let chromium = system::chromium(&target);
        system::answer(move || {
            for pid in of {
                crate::tidy::native::tabs_remember(pid);
                // It describes its pages some seconds after it is asked: the page loads meanwhile.
                if chromium {
                    system::ax_ask(pid);
                }
            }
        })
        .await?;
        self.check()?;
        let since = crate::tidy::Since::now();
        #[cfg(windows)]
        {
            windows::awake::all();
            // Windows finds the program of a browser by this name wherever it is installed.
            let program = match target.to_lowercase().trim_end_matches(".exe") {
                "google chrome" | "chrome" => "chrome.exe",
                "microsoft edge" | "msedge" => "msedge.exe",
                "firefox" => "firefox.exe",
                "brave" | "brave browser" => "brave.exe",
                _ => "",
            };
            let address = address.to_owned();
            let page = match program {
                _ if !own => address.clone(),
                "firefox.exe" => format!("-new-window {address}"),
                _ => format!("--new-window {address}"),
            };
            let named = own || !within.is_empty();
            tokio::task::spawn_blocking(move || {
                if named && !program.is_empty() && windows::open(program, &page).is_ok() {
                    return Ok(());
                }
                windows::open(&address, "")
            })
            .await??;
        }
        #[cfg(unix)]
        {
            let mut c = Command::new("/usr/bin/open");
            if r["show"] != true {
                c.arg("-g");
            }
            if own {
                // It hands the page to the browser that is open, and ends.
                c.args(["-n", "-a", &target, "--args", "--new-window"]);
            } else if !within.is_empty() {
                c.args(["-a", within]);
            }
            c.arg(address).env_clear().envs(environment());
            let v = self.opened(c).await?;
            ensure!(v["exitCode"] == 0, "The page did not open.");
        }
        let started = Instant::now();
        let mut wins = vec![];
        let mut asked = vec![];
        // One without a window has to start first. Otherwise a page with the same title as the one
        // before changes nothing here.
        let starts = pids.is_empty();
        let named =
            !within.is_empty() || !starts || cfg!(target_os = "macos") && !target.is_empty();
        // On a slow computer that is a matter of many seconds, the first time of the day.
        let wait = if starts { 25_000 } else { 2500 };
        let mut first = None;
        while started.elapsed() < Duration::from_millis(wait) {
            tokio::time::sleep(Duration::from_millis(if own { 60 } else { 150 })).await;
            wins = browsers().await?;
            // What comes up in another browser that was open already is not from this step.
            if named {
                let there = |w: &V| before.iter().any(|b| b["pid"] == w["pid"]);
                wins.retain(|w| !there(w) || crate::validation::is_app(w, &target));
            }
            for w in &wins {
                let pid = w["pid"].as_u64().and_then(|p| u32::try_from(p).ok());
                if let Some(pid) = pid
                    && system::chromium(string(&w["app"]))
                    && !asked.contains(&pid)
                    && (!within.is_empty() || !pids.contains(&pid) || pids.len() == 1)
                {
                    asked.push(pid);
                    system::answer(move || system::ax_ask(pid)).await?;
                }
            }
            // Asked for a window of its own, it is no tab in one that was there: that one can be
            // closing at this moment, or the person opened the tab.
            let could = if own { &[] } else { pids.as_slice() };
            if let Some(w) = self.page_opened(r, &before, &wins, could, since).await? {
                #[cfg(target_os = "macos")]
                if own {
                    self.keep_in_sight(&w).await?;
                }
                if hold.as_ref().is_some_and(|h| h.watches()) {
                    // They go on where they were, also while the page still loads.
                    self.lend(&all, &w);
                    self.give_back().await;
                }
                let shown = self.page_shown(address, &w, own).await;
                if let Some(hold) = hold.take() {
                    hold.settle().await;
                }
                return shown;
            }
            // Safari opens no second tab for the page that it shows already.
            if !starts
                && !own
                && !system::chromium(&target)
                && started.elapsed() > Duration::from_millis(1000)
                && let Some(w) = self.page_there(r, &wins).await?
            {
                return self.page_shown(address, &w, false).await;
            }
            wins.retain(|w| {
                before
                    .iter()
                    .all(|b| b["windowId"] != w["windowId"] || b["title"] != w["title"])
            });
            // A browser can use the empty tab it had. Then only a title changes. One that was not
            // open shows the windows of the last time first.
            if wins.is_empty() {
                continue;
            }
            let (since, patience) = match (starts, own) {
                (true, _) => (*first.get_or_insert_with(Instant::now), 5000),
                (_, true) => (started, 2400),
                _ => (started, 1200),
            };
            if since.elapsed() > Duration::from_millis(patience) {
                break;
            }
        }
        // The browser shows something of its own first, or is slow. The person goes on all the same,
        // unless they went to it themselves.
        if hold.as_ref().is_some_and(|h| h.watches()) {
            let now = self.live_windows().await?;
            let new = |w: &&V| w["focused"] == true && browser(string(&w["app"]));
            if let Some(w) = now.iter().find(new)
                && !all
                    .iter()
                    .any(|a| a["focused"] == true && a["windowId"] == w["windowId"])
            {
                self.lend(&all, w);
                self.give_back().await;
            }
        }
        // A long page keeps the browser busy, and then it does not tell what it shows.
        if !own
            && !system::chromium(&target)
            && let Some(w) = self.page_there(r, &browsers().await?).await?
        {
            return self.page_shown(address, &w, false).await;
        }
        Ok(json!({"ok":true,"app":address,"windows":wins,
            "next":if wins.is_empty() {"Opened. No browser window changed its title yet: list windows and read the browser."} else {"The page opened in this browser window. Read it; it may still be loading."}}))
    }
    // The action state machine is large; keep it on the heap so callers stay small.
    pub async fn one(&self, r: &V) -> Result<V> {
        #[cfg(target_os = "macos")]
        let copies =
            (r["key"] == "cmd+c" && r["copies"].is_i64()).then(crate::tidy::native::copies);
        let mut done = Box::pin(self.one_inner(r)).await;
        if let Ok(v) = &done
            && let Some(reference) = v["byKeys"].as_str()
        {
            let typed = Box::pin(self.by_keys(r, string(&v["windowId"]), reference)).await;
            // When keys do not go there either, what the write said is what helps.
            done = match typed {
                Err(_) if v["why"].is_object() => {
                    let why = unwritten(v["why"].clone(), string(&v["windowId"]));
                    Err(InputRefusal(why).into())
                }
                typed => typed,
            };
        }
        if let Ok(v) = &done
            && let Some(key) = v["thenKey"].as_str()
        {
            let mut press = r.clone();
            press.as_object_mut().unwrap().remove("ref");
            press["op"] = json!("press");
            press["windowId"] = v["windowId"].clone();
            press["key"] = json!(key);
            done = Box::pin(self.one_inner(&press)).await;
        }
        // Finder takes a moment to copy. The paste after it is only for this copy.
        #[cfg(target_os = "macos")]
        if let (Some(before), Ok(v)) = (copies, &mut done) {
            let start = Instant::now();
            while crate::tidy::native::copies() == before {
                ensure!(
                    start.elapsed() < Duration::from_secs(4),
                    "Nothing was copied. Try again in a moment."
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            v["copies"] = json!(crate::tidy::native::copies());
        }
        if !matches!(string(&r["op"]), "status" | "windows" | "snapshot" | "look") {
            let did = self.did.lock().unwrap().take();
            if let Some((id, did, title)) = did.filter(|_| done.is_ok()) {
                crate::tidy::on_page(&id, did, &title);
            }
        }
        done
    }
    /// Types the text over all that is in the box, as a person does. The page hears of that. Its
    /// editor can move the cursor while the first words come in, and then some of them end up
    /// somewhere else. So the box is read afterwards, and what is wrong is typed once more, slowly.
    async fn by_keys(&self, r: &V, id: &str, reference: &str) -> Result<V> {
        let press = |more: V| {
            let mut p = r.clone();
            for k in ["ref", "text"] {
                p.as_object_mut().unwrap().remove(k);
            }
            p["op"] = json!("press");
            p["windowId"] = json!(id);
            for (k, v) in more.as_object().unwrap() {
                p[k] = v.clone();
            }
            p
        };
        let all = ["ctrl+a", "cmd+a"][usize::from(cfg!(target_os = "macos"))];
        let text = string(&r["text"]).replace("\r\n", "\n");
        let what = |t: &str| match t.contains('\n') {
            true => json!({"block":t,"as":"lines"}),
            false => json!({"text":t}),
        };
        let mut wrong = None;
        for slow in [false, true] {
            // Keys make old refs invalid for others. This is the box that was just read back.
            if slow {
                self.hold(id, reference).await;
            }
            self.one_inner(&press(json!({"key":all,"into":reference})))
                .await?;
            let mut done = if text.is_empty() {
                self.one_inner(&press(json!({"key":"backspace"}))).await?
            } else if let Some((first, rest)) = rows::first_words(&text).filter(|_| slow) {
                let mut first = what(first);
                first["slow"] = json!(true);
                let mut done = self.one_inner(&press(first)).await?;
                if done["ok"] != false && !rest.is_empty() {
                    tokio::time::sleep(Duration::from_millis(600)).await;
                    self.hold(id, reference).await;
                    let mut rest = what(rest);
                    (rest["into"], rest["end"]) = (json!(reference), json!(true));
                    done = self.one_inner(&press(rest)).await?;
                }
                done
            } else {
                self.one_inner(&press(what(&text))).await?
            };
            done["method"] = json!("keys");
            if done["ok"] == false || text.is_empty() {
                return Ok(done);
            }
            // The page can be at it for a moment.
            for wait in [60, 200, 500, 900] {
                tokio::time::sleep(Duration::from_millis(wait)).await;
                let Some(has) = self.box_says(id, reference).await else {
                    return Ok(done);
                };
                wrong = rows::differs(&text, &has);
                if wrong.is_none() {
                    done["delivery"] = json!("delivered_verified");
                    return Ok(done);
                }
            }
            self.check()?;
        }
        let (asked, has) = wrong.unwrap_or_default();
        Err(InputRefusal(json!({
            "code": "TEXT_DIFFERS",
            "message": format!("The text was typed, and the box does not hold exactly that. Asked: \"{asked}\". It has: \"{has}\". Read the box and correct it before you send or save."),
            "disposition": {"delivery": "delivered_unverified", "retry": "unsafe"},
        }))
        .into())
    }
    fn slot(&self, id: &str) -> Option<Arc<AsyncMutex<Window>>> {
        let slots = self.windows.lock().unwrap();
        Some(slots.iter().find(|(k, _)| k == id)?.1.clone())
    }
    /// The next step of Zoop's own may go to this box again.
    async fn hold(&self, id: &str, reference: &str) {
        if let Some(slot) = self.slot(id) {
            slot.lock().await.refs.insert(reference.to_owned());
        }
    }
    /// What is in this box of a page now. None when it does not tell.
    async fn box_says(&self, id: &str, reference: &str) -> Option<String> {
        let slot = self.slot(id)?;
        let w = slot.lock().await;
        let (selector, root) = (format!("--window-id={id}"), format!("--root={reference}"));
        let look = ["snapshot", &selector, &root, "--timeout-ms=2000"];
        let home = w.home.as_ref()?.path().to_owned();
        let tree = self.desktop(&home, &look, "").await.ok()?["tree"].take();
        Some(rows::box_text(&tree)).filter(|t| !t.is_empty())
    }
    pub fn step(&self) -> Step<'_> {
        Step::new(self)
    }
    /// The windows after a step had to wait. The new ones are not from it.
    pub async fn after_wait(&self) -> Result<Vec<V>> {
        self.arrivals.lock().unwrap().waited = true;
        let wins = self.live_windows().await;
        self.arrivals.lock().unwrap().waited = false;
        wins
    }
    /// The message of the page in this window of a browser. A step waits until it was read.
    #[cfg(windows)]
    pub async fn message_first(&self, id: &str, app: &str, step: bool) -> Result<Option<String>> {
        let Some(wid) = window_number(id).filter(|_| browser(app)) else {
            return Ok(None);
        };
        let look = move || crate::windows::beside::message(wid);
        let message = system::answer(look).await?;
        if step
            && let Some(said) = &message
            && self.shown.lock().unwrap().get(&wid) != Some(said)
        {
            bail!(
                "Nothing was done: \"{said}\" came up in this window before that. Read the window ({id}) and answer it first. (MESSAGE_FIRST)"
            );
        }
        Ok(message)
    }
    /// Before a step in this window of a browser that is not in front: what its page asks is asked,
    /// and not answered by the browser. False when that cannot be now.
    #[cfg(any(windows, target_os = "macos"))]
    async fn lead(&self, pid: u32, wid: usize) -> Result<bool> {
        use crate::tidy::{Lead, native};
        let before = match system::answer(move || native::lead(pid, wid)).await? {
            Lead::Not => return Ok(false),
            Lead::Is => None,
            Lead::Was(before) => Some(before),
        };
        let since = self.leads.clone();
        // A step has its window to itself as long as it goes on.
        let slot = self.slot(&format!("w-{wid}"));
        #[cfg(target_os = "macos")]
        let messages = self.messages.clone();
        let going = since.lock().unwrap().insert(pid, Instant::now()).is_some();
        if let (Some(before), false) = (before, going) {
            tokio::spawn(async move {
                // A page can take a moment to ask, and what it asks can only be read there.
                let (rest, most) = (Duration::from_millis(1500), Duration::from_secs(120));
                loop {
                    // A long step loses what it opened when its window loses the keyboard.
                    if slot.as_ref().is_some_and(|s| s.try_lock().is_err()) {
                        since.lock().unwrap().insert(pid, Instant::now());
                    }
                    let last = since.lock().unwrap().get(&pid).map(Instant::elapsed);
                    let last = last.unwrap_or(most);
                    #[cfg(target_os = "macos")]
                    let asks = {
                        let all = messages.lock().unwrap();
                        all.values().any(|(_, page)| *page == Some((wid, false)))
                    };
                    #[cfg(windows)]
                    let asks = {
                        let look = move || crate::windows::beside::message(wid).is_some();
                        system::answer(look).await.unwrap_or(false)
                    };
                    if last >= rest && !(asks && last < most) {
                        break;
                    }
                    let left = rest.saturating_sub(last);
                    tokio::time::sleep(left.max(Duration::from_millis(300))).await;
                }
                since.lock().unwrap().remove(&pid);
                let back = move || native::lead_back(pid, wid, before);
                let _ = system::answer(back).await;
            });
        } else if !going {
            since.lock().unwrap().remove(&pid);
        }
        Ok(true)
    }
    /// It came up while no agent did anything.
    pub fn by_itself(&self, id: &str) -> bool {
        self.arrivals.lock().unwrap().theirs.contains(id)
    }
    /// Another agent was at work in that app as well when this window came up.
    pub fn of_two(&self, who: &str, id: &str, pid: u32) -> bool {
        self.arrivals.lock().unwrap().of_two(who, id, pid.into())
    }
    /// It is known now that a step brought it up after all.
    pub fn not_by_itself(&self, id: &str) -> bool {
        self.arrivals.lock().unwrap().theirs.remove(id)
    }
    /// Opens an app, or a page in a browser.
    async fn launch(&self, r: &V) -> Result<V> {
        let app = string(&r["app"]);
        if r["windowId"].is_string() {
            return self.go(r).await;
        }
        if crate::validation::web_address(app) {
            let open = || Box::pin(self.open_address(app, string(&r["browser"]), r));
            let since = Instant::now();
            let mut done = open().await;
            // After an update a browser that starts shows its news in front of the page, or closes
            // the window of the page again. The person can have closed it as well.
            let again = match &done {
                Ok(d) if news(string(&d["url"])) => true,
                Ok(d) if d["window"].is_object() && d["loaded"] != true => {
                    // A browser that is busy is in no list for a while, with its window still there.
                    !crate::tidy::native::window_there(crate::tidy::number(string(
                        &d["window"]["windowId"],
                    ))) && crate::tidy::person().is_none_or(|p| p > since.elapsed())
                }
                _ => false,
            };
            if again && !news(app) {
                done = open().await;
            }
            if r["show"] != true
                && let Ok(d) = &done
            {
                self.page_beside(r, d).await?;
            }
            if r["show"] == true || done.as_ref().is_ok_and(|d| d["window"].is_object()) {
                self.pages_known().await;
            }
            return done;
        }
        let path = cfg!(windows) && crate::validation::windows_path(app);
        let page = crate::validation::settings_page(app);
        ensure!(
            cfg!(windows) || !page,
            "This is a page of Windows Settings, and this computer is a Mac. Open System Settings."
        );
        let pane = crate::validation::settings_pane(app);
        ensure!(
            cfg!(target_os = "macos") || !pane,
            "This is a page of a Mac's System Settings, and this computer is no Mac. On Windows use ms-settings:, e.g. ms-settings:colors."
        );
        ensure!(
            path || page
                || pane
                || Regex::new(r"^[\pL\pN][\pL\pN ._+&()'-]{0,95}$")?.is_match(app)
                    && !app.contains(".."),
            "Give the name of an app as it is installed, or a full web address starting with https://. Nothing was opened."
        );
        if let Some(slot) = app
            .to_ascii_lowercase()
            .strip_prefix("chrome guest ")
            .filter(|s| matches!(*s, "1" | "2" | "3" | "4"))
        {
            #[cfg(windows)]
            let candidates = ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
                .into_iter()
                .filter_map(std::env::var_os)
                .map(|p| PathBuf::from(p).join("Google/Chrome/Application/chrome.exe"))
                .collect::<Vec<_>>();
            #[cfg(unix)]
            let candidates = [
                PathBuf::from("/Applications"),
                dirs::home_dir()
                    .context("Missing home")?
                    .join("Applications"),
            ]
            .map(|p| p.join("Google Chrome.app/Contents/MacOS/Google Chrome"));
            let exe = candidates
                .into_iter()
                .find(|p| p.symlink_metadata().is_ok_and(|m| m.is_file()))
                .context("Install Google Chrome to use a guest workspace")?;
            let folder = dirs::cache_dir()
                .context("Missing cache")?
                .join(format!("Zoop-Guest-{slot}"));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.recursive(true).create(&folder)?;
            ensure!(
                folder.symlink_metadata()?.is_dir(),
                "Invalid workspace folder"
            );
            self.check()?;
            let mut child = std::process::Command::new(exe)
                .arg(format!("--user-data-dir={}", folder.display()))
                .args(["--guest", "--no-first-run", "--new-window", "about:blank"])
                .env_clear()
                .envs(environment())
                .current_dir(dirs::home_dir().context("Missing home")?)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()?;
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(
                json!({"ok":true,"app":app,"next":"Check and claim the new window before interacting."}),
            );
        }
        let name = match app.to_lowercase().as_str() {
            "chrome" => "Google Chrome",
            "zoop lab" | "zoop" | "pairkite" | "windowharbor" => bail!("Protected app"),
            _ if pane => "System Settings",
            _ => app,
        };
        #[cfg(windows)]
        {
            let before = self.read_list().await?;
            let wanted = name.to_owned();
            self.check()?;
            let behind = r["show"] != true && crate::tidy::at_work();
            if path && crate::validation::document(name) {
                // An editor like the older Notepad shows a file a second time, as it was saved,
                // next to what is not saved yet.
                if let Some(w) = self.not_saved(name, &before) {
                    return Ok(
                        json!({"ok":true,"app":w["app"],"windows":[w],"behind":behind,
                        "next":"It is open there already, with changes that are not saved yet."}),
                    );
                }
                self.pages_before(string(&r["for"]), "", &before).await?;
            }
            let since = crate::tidy::Since::now();
            // Which app shows a file is only known afterwards.
            let of = if path { "" } else { name };
            // Settings shows no page when it loses the front this early.
            let mut hold = (behind && !page)
                .then(|| crate::tidy::Hold::new(&before, of))
                .flatten();
            let app = tokio::task::spawn_blocking(move || {
                if path && crate::validation::document(&wanted) {
                    // Its app shows it, whichever that is.
                    return windows::open_document(&wanted);
                }
                if path {
                    windows::show_path(&wanted)?;
                    return Ok("File Explorer".to_owned());
                }
                if page {
                    return windows::settings(&wanted);
                }
                windows::launch(&wanted)
            })
            .await??;
            let stem = std::path::Path::new(name).file_stem();
            let stem = stem.unwrap_or_default().to_string_lossy().into_owned();
            let last = std::path::Path::new(name).file_name();
            let last = last.unwrap_or_default().to_string_lossy().into_owned();
            // Its new window, or the one it already had, brought to the front.
            let started = Instant::now();
            let document = path && crate::validation::document(name);
            if document {
                *self.file.lock().unwrap() = Some(started);
            }
            let mut asked = false;
            loop {
                if document && self.which_app().await? {
                    ensure!(!asked, "{}", windows::WHICH_APP);
                    asked = true;
                    let file = name.to_owned();
                    let open = move || windows::open_with_its_app(&file);
                    tokio::task::spawn_blocking(open).await??;
                }
                let mut wins = self.read_list().await?;
                wins.retain(|w| {
                    w["accessible"] != false
                        && if app.is_empty() {
                            let title = string(&w["title"]);
                            title.contains(&stem)
                                && (w["focused"] != true
                                    || before.iter().all(|b| b["windowId"] != w["windowId"])
                                    || crate::validation::shows_file(title, &last))
                        } else {
                            crate::validation::is_app(w, &app)
                        }
                        && !crate::tidy::native::unframed(crate::tidy::number(string(
                            &w["windowId"],
                        )))
                        && (w["focused"] == true && (r["own"] != true || app.is_empty())
                            // It has only one window, and that shows the page now.
                            || page
                            || before.iter().all(|b| b["windowId"] != w["windowId"]))
                });
                if !wins.is_empty() || started.elapsed() > Duration::from_secs(8) {
                    if document {
                        self.shown_in(name, &wins);
                    }
                    self.launched(r, &app, &before, &wins, since);
                    if behind && let Some(w) = wins.first() {
                        self.lend(&before, w);
                    }
                    if let Some(hold) = hold.take() {
                        hold.settle().await;
                    }
                    return Ok(json!({"ok":true,"app":app,"windows":wins,"behind":behind,
                        "next":if wins.is_empty() {"Opened, but no window yet: it may be loading or run without one. List windows again before acting."} else {"Use one of these window IDs."}}));
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
        #[cfg(unix)]
        {
            // Safari is a link into the sealed system volume (/System/Cryptexes) since
            // macOS 13; follow a link only when it lands there.
            let home = dirs::home_dir().context("Home unavailable")?;
            let mut paths: Vec<_> = [
                Path::new("/Applications"),
                Path::new("/Applications/Utilities"),
                Path::new("/System/Applications"),
                Path::new("/System/Applications/Utilities"),
                &home.join("Applications"),
                // Finder lives with the system's core services; nothing else there is opened.
                Path::new(if name == "Finder" {
                    "/System/Library/CoreServices"
                } else {
                    "/Applications"
                }),
            ]
            .iter()
            .map(|d| d.join(format!("{name}.app")))
            .filter_map(|p| {
                let link = p.symlink_metadata().ok()?.is_symlink();
                let real = p.canonicalize().ok()?;
                (real.is_dir() && (!link || real.starts_with("/System/"))).then_some(real)
            })
            .collect();
            paths.sort();
            paths.dedup();
            ensure!(
                !paths.is_empty(),
                "No installed app matched. Use its full application name."
            );
            ensure!(
                paths.len() == 1,
                "Several installations match. Ask the owner to open the intended copy."
            );
            let before = self.read_list().await?;
            // One more window of an app that is open, beside those of another agent.
            if r["own"] == true {
                let of_it = |w: &&V| string(&w["app"]).eq_ignore_ascii_case(name);
                let pid = before.iter().find(of_it).and_then(|w| w["pid"].as_u64());
                let one = match pid.and_then(|p| u32::try_from(p).ok()) {
                    Some(pid) => self.one_more(r, name, pid).await?,
                    None => None,
                };
                return Ok(
                    json!({"ok":true,"app":app,"windows":one.into_iter().collect::<Vec<_>>()}),
                );
            }
            // It opens behind what the person looks at, unless they asked to see it.
            let behind = r["show"] != true && crate::tidy::at_work();
            let open = |front: bool| {
                let mut c = Command::new("/usr/bin/open");
                if !front {
                    c.arg("-g");
                }
                match pane {
                    true => c.arg(app),
                    false => c.arg(&paths[0]),
                };
                c.env_clear().envs(environment());
                self.opened(c)
            };
            let since = crate::tidy::Since::now();
            #[cfg(target_os = "macos")]
            let mut hold = behind
                .then(|| crate::tidy::Hold::new(&before, name))
                .flatten();
            let v = open(r["show"] == true).await?;
            ensure!(
                v["exitCode"] == 0,
                "The app did not open. Ask the owner to open it."
            );
            // Return once the app shows a window, so agents need no sleep or retry.
            let started = Instant::now();
            let mut asked = r["show"] == true;
            let mut theirs = before.clone();
            #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
            let mut up: Option<Instant> = None;
            loop {
                let wins: Vec<V> = self
                    .read_list()
                    .await?
                    .into_iter()
                    .filter(|w| string(&w["app"]).eq_ignore_ascii_case(name))
                    .collect();
                if !wins.is_empty() || started.elapsed() > Duration::from_secs(8) {
                    self.launched(r, name, &before, &wins, since);
                    if behind && let Some(w) = wins.first() {
                        self.lend(&theirs, w);
                        self.give_back().await;
                    }
                    #[cfg(target_os = "macos")]
                    if let Some(hold) = hold.take() {
                        hold.settle().await;
                    }
                    return Ok(json!({"ok":true,"app":app,"windows":wins,"behind":behind,
                        "next":if wins.is_empty() {"Opened, but no window yet: it may be loading or run without one. List windows again before acting."} else {"Use one of these window IDs."}}));
                }
                // Some apps make their first window only when they come to the front. One that still
                // starts is only slow.
                #[cfg(target_os = "macos")]
                if up.is_none() && crate::tidy::native::started(&paths[0]) {
                    up = Some(Instant::now());
                }
                let waited = up.is_some_and(|up| up.elapsed() > Duration::from_millis(1500));
                if !asked && (waited || started.elapsed() > Duration::from_secs(6)) {
                    asked = true;
                    if self.pause().await.is_ok() {
                        theirs = self.read_list().await?;
                        #[cfg(target_os = "macos")]
                        drop(hold.take());
                        open(true).await?;
                    }
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
    async fn one_inner(&self, r: &V) -> Result<V> {
        self.check()?;
        let op = string(&r["op"]);
        ensure!(r.get("force").is_none(), "Force is not supported");
        if op == "press" {
            ensure!(
                !crate::validation::quit_shortcut(string(&r["key"])),
                "Use window quit with the exact Mac app name for a requested app quit. Never force."
            );
        }
        if matches!(op, "look" | "point") {
            return Box::pin(self.picture(r)).await;
        }
        if op == "launch" {
            let _step = self.step();
            let before = self.arrivals.lock().unwrap().known.clone();
            let _opening = crate::tidy::OpeningNow::new(r, before);
            return Box::pin(self.launch(r)).await;
        }
        let _permit = self.pool.acquire().await?;
        if matches!(op, "windows" | "status" | "surface") {
            if op == "windows" {
                let mut wins = self.read_list().await?;
                crate::tidy::forget_gone(&wins);
                wins.truncate(100);
                for w in &mut wins {
                    let (pid, app) = (w["pid"].as_u64(), string(&w["app"]).to_owned());
                    let wid = string(&w["windowId"])
                        .strip_prefix("w-")
                        .and_then(|n| n.parse().ok());
                    if let (Some(pid), Some(wid)) = (pid.and_then(|p| u32::try_from(p).ok()), wid)
                        && let Some(profile) = system::browser_profile(pid, wid, &app)
                    {
                        w["profile"] = json!(profile);
                    }
                    let id = &string(&w["windowId"]).to_owned();
                    let who = string(&r["for"]);
                    if crate::tidy::of_another(who, id) || crate::tidy::being_opened(who, w) {
                        w["byAgent"] = json!(true);
                    } else if self.by_itself(id) {
                        w["byUser"] = json!(true);
                    } else if let Some(pid) = pid {
                        if crate::tidy::has_there(who, id, pid) {
                            w["own"] = json!(true);
                        }
                        if crate::tidy::app_of_another(who, pid) {
                            w["ofAgent"] = json!(true);
                        }
                        if !crate::tidy::owns(who, id)
                            && self.arrivals.lock().unwrap().of_two(who, id, pid)
                        {
                            w["ofTwo"] = json!(true);
                        }
                    }
                }
                return Ok(json!({"ok":true,"windows":wins}));
            }
            let dir = private_home()?;
            if op == "surface" {
                let s = string(&r["surface"]);
                ensure!(matches!(
                    s,
                    "notification-center"
                        | "start-menu"
                        | "taskbar"
                        | "system-tray"
                        | "system-tray-overflow"
                        | "action-center"
                ));
                ensure!(
                    cfg!(windows) || s == "notification-center",
                    "Surface unavailable on this platform"
                );
                let d = self
                    .desktop(
                        dir.path(),
                        &["open-system-surface", "--surface", s, "--headed"],
                        "",
                    )
                    .await?;
                let id = string(&d["window"]["id"]);
                ensure!(
                    valid_id(id),
                    "Surface opened without a confirmed target. Inspect before continuing."
                );
                let pid = d["window"]["pid"].as_u64().context("No panel owner")?;
                let app = string(&d["window"]["app_name"]);
                let target = json!({"windowId":id,"app":app,"pid":pid,"surface":s});
                ensure!(
                    pid > 0
                        && pid != u64::from(std::process::id())
                        && !app.is_empty()
                        && !protected(&target),
                    "Untrusted panel"
                );
                let mut panels = self.panels.lock().unwrap();
                let mut slots = self.windows.lock().unwrap();
                slots.retain(|(wid, _)| {
                    wid != id && !panels.get(wid).is_some_and(|p| p["surface"] == s)
                });
                panels.retain(|_, p| p["surface"] != s);
                panels.insert(id.into(), target.clone());
                return Ok(json!({"ok":true,"windowId":id,"window":target,"surface":s}));
            }
            let d = self.desktop(dir.path(), &["status"], "").await?;
            return Ok(
                json!({"ok":true,"platform":d["platform"],"version":d["version"],"permissions":d["permissions"],"desktopSession":d["session"]["state"]}),
            );
        }
        let reference = string(&r["ref"]);
        let by_ref = matches!(
            op,
            "control" | "click" | "rightClick" | "drag" | "scroll" | "setValue"
        );
        let (id, slot) = {
            let mut slots = self.windows.lock().unwrap();
            if by_ref {
                let sid = reference
                    .strip_prefix('@')
                    .and_then(|v| v.split_once(":e"))
                    .context("Bad reference (STALE_REF)")?
                    .0;
                let scopes = self.scopes.lock().unwrap();
                let key = scopes
                    .get(sid)
                    .context("Take a fresh snapshot (STALE_REF)")?;
                ensure!(
                    !key.is_empty(),
                    "Conflicting snapshot IDs (AMBIGUOUS_TARGET)"
                );
                slots
                    .iter()
                    .find(|(k, _)| k == key)
                    .cloned()
                    .context("Take a fresh snapshot (STALE_REF)")?
            } else {
                let id = string(&r["windowId"]);
                ensure!(valid_id(id), "Invalid window");
                if let Some((_, s)) = slots.iter().find(|(k, _)| k == id) {
                    (id.to_string(), s.clone())
                } else {
                    if slots.len() >= 16 {
                        let index = slots
                            .iter()
                            .position(|(_, s)| Arc::strong_count(s) == 1)
                            .context("Desktop busy")?;
                        slots.remove(index);
                    }
                    let item = (id.to_string(), Arc::new(AsyncMutex::new(Window::default())));
                    slots.push_back(item.clone());
                    item
                }
            }
        };
        let mut w = slot.lock().await;
        if by_ref {
            w.typed = None;
        }
        let sensitive_search = op == "snapshot"
            && (private_search(string(&r["query"])) || private_search(string(&r["role"])));
        if sensitive_search {
            self.fallback.lock().unwrap().observe(&id, true, false);
        }
        let into = string(&r["into"]);
        if by_ref || op == "press" && !into.is_empty() {
            ensure!(
                w.refs.contains(if by_ref { reference } else { into }),
                "Take a fresh snapshot (STALE_REF)"
            )
        }
        let wrote = match op {
            "snapshot" => None,
            _ => w.wrote.take(),
        };
        let for_it = op == "press"
            && into.is_empty()
            && matches!(
                string(&r["key"]),
                "return" | "tab" | "shift+tab" | "down" | "up"
            );
        let wrote = wrote.filter(|_| for_it).unwrap_or_default();
        let (into, sure) = match wrote.is_empty() {
            true => (into, true),
            false => (wrote.as_str(), false),
        };
        if w.home.is_none() {
            w.home = Some(private_home()?)
        }
        let home = w.home.as_ref().unwrap().path().to_owned();
        let panel = self.panels.lock().unwrap().get(&id).cloned();
        if panel.is_some() {
            ensure!(
                by_ref || op == "snapshot",
                "Use a panel snapshot, never focus or type into an unlisted panel"
            );
        }
        let wins = if let Some(p) = &panel {
            vec![p.clone()]
        } else if op == "snapshot" {
            self.read_list().await?
        } else {
            self.list(&home).await?
        };
        let win = unique(&wins, &id)?;
        let owner = (
            win["pid"].as_u64().unwrap(),
            string(&win["app"]).to_string(),
        );
        ensure!(
            op != "snapshot" || !empty_frame(&owner.1),
            "This app is asleep or still opening. Restore its window, then read it again."
        );
        if w.owner.as_ref().is_some_and(|o| o != &owner) {
            w.refs.clear();
            // Reading it is how to find out what it is now. Nothing else goes on. The window of a
            // Store app changes hands when it is minimized: then it can only be brought back.
            let back = op == "window" && r["action"] == "restore" && empty_frame(&owner.1);
            ensure!(op == "snapshot" || back, "Window changed. Inspect again.");
        }
        if op != "snapshot" {
            ensure!(
                !protected(win),
                "Protected prompt. Hand control to the owner."
            );
        }
        // A page waits behind its message: what is clicked there does nothing, or something later.
        if !matches!(op, "snapshot" | "window")
            && let Some(m) = wins.iter().find(|m| m["over"] == id.as_str())
            // The same step in another way does not go through, but one that knows of it does.
            && w.told
                .entry(string(&m["windowId"]).to_owned())
                .or_insert_with(Instant::now)
                .elapsed()
                < Duration::from_secs(1)
        {
            bail!(
                "Nothing was done: \"{}\" came up over this window before that. Read it (window {}) and answer it first. (MESSAGE_FIRST)",
                string(&m["title"]),
                string(&m["windowId"])
            );
        }
        // A frozen app or an administrator window: say so now instead of timing out.
        #[cfg(windows)]
        if let Some(n) = id.strip_prefix("w-").and_then(|n| n.parse::<usize>().ok())
            && let Some(why) = crate::windows::input_blocked(owner.0 as u32, n, op != "snapshot")
        {
            bail!(why)
        }
        #[cfg(windows)]
        if window_number(&id).is_some_and(crate::windows::awake::window_needed) {
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        #[cfg(windows)]
        let message = match op {
            "window" => None,
            _ => self.message_first(&id, &owner.1, op != "snapshot").await?,
        };
        let _step = (op != "snapshot").then(|| Step::of(self, string(&r["for"]), owner.0));
        #[cfg(target_os = "macos")]
        if matches!(op, "click" | "rightClick" | "press" | "control") {
            let new = OpenMenu {
                who: string(&r["for"]).to_owned(),
                app: owner.1.clone(),
                items: HashSet::new(),
                open: op == "rightClick",
            };
            self.menus.lock().unwrap().insert(id.clone(), new);
        }
        // Escape opens no tab, and an app with a menu open can be silent until it comes.
        if matches!(op, "click" | "rightClick" | "drag" | "press" | "control")
            && r["key"] != "escape"
        {
            Box::pin(self.tabs_before(&id)).await?;
        }
        let opens = match op {
            "click" => true,
            "press" => {
                let key = string(&r["key"]);
                key == "return" || matches!(key, "cmd+o" | "cmd+down" | "ctrl+o" | "ctrl+return")
            }
            _ => false,
        };
        if opens {
            Box::pin(self.pages_before(string(&r["for"]), &owner.1, &wins)).await?;
        }
        if panel.is_none()
            && match op {
                "click" | "rightClick" | "control" => true,
                "press" => crate::tidy::makes_windows(string(&r["key"])),
                _ => false,
            }
        {
            self.windows_before(string(&r["for"]), owner.0, &wins);
        }
        if browser(&owner.1) {
            let sends = w.sends.contains(string(&r["ref"]));
            let title = string(&win["title"]).to_owned();
            let did = crate::tidy::Did::of(r, sends);
            *self.did.lock().unwrap() = did.map(|did| (id.clone(), did, title));
        }
        // Right before the step: until then, a window can still come to the front or go from it.
        #[cfg(any(windows, target_os = "macos"))]
        if !matches!(op, "snapshot" | "window")
            && (system::chromium(&owner.1)
                || cfg!(windows)
                    && browser(&owner.1)
                    && !owner.1.to_lowercase().contains("firefox"))
            && let (Ok(pid), Some(wid)) = (u32::try_from(owner.0), window_number(&id))
        {
            #[cfg(windows)]
            let free = message.is_none();
            #[cfg(target_os = "macos")]
            let free = true;
            w.unasked = win["focused"] != true && free && !self.lead(pid, wid).await?;
        }
        w.owner = Some(owner.clone());
        let selector = if let Some(p) = &panel {
            format!("--surface={}", string(&p["surface"]))
        } else {
            format!("--window-id={id}")
        };
        if panel.is_some() && by_ref {
            // A panel can disappear or be replaced without a list-windows change.
            // Prove the owner again in a separate reference store, without reopening it.
            let probe = private_home()?;
            let observed = self
                .desktop(
                    probe.path(),
                    &["snapshot", &selector, "--max-depth=2", "--timeout-ms=1600"],
                    "",
                )
                .await;
            if !observed.is_ok_and(|d| {
                d["window"]["id"] == id
                    && d["window"]["pid"] == owner.0
                    && d["app"] == owner.1
                    && d["identity_unproven"] != true
            }) {
                w.refs.clear();
                bail!("Panel changed. Inspect again (STALE_REF)")
            }
            self.check()?;
        }
        if op == "snapshot" {
            // A look (observe) issues no refs: it reads through its own reference
            // store and leaves this window's refs, menu and depth as they were.
            let observe = r["observe"] == true;
            let menu = r["menu"] == true;
            let popover = r["popover"] == true;
            ensure!(
                !(observe && (menu || popover || panel.is_some())),
                "Look at a window, not a menu, popover or panel"
            );
            let look = if observe { Some(private_home()?) } else { None };
            let home = look.as_ref().map_or(home.clone(), |l| l.path().to_owned());
            let mut spare = HashSet::new();
            if !observe {
                w.refs.clear();
                w.menu.clear();
            }
            ensure!(
                !(menu || popover)
                    || (cfg!(target_os = "macos") && panel.is_none() && !(menu && popover)),
                "Menus and popovers are available for Mac app windows only, one at a time"
            );
            let timeout = if r["deep"] == true {
                "--timeout-ms=12000"
            } else {
                "--timeout-ms=8000"
            };
            // A page that could not be read in time takes a small computer longer to search, too.
            const SEARCH: &str = "--timeout-ms=20000";
            let behind = win["focused"] != true;
            let chromium = system::chromium(&owner.1);
            let canvas = crate::validation::canvas(&owner.1);
            if (browser(&owner.1) || w.page || canvas)
                && let (Ok(pid), Some(wid)) = (
                    u32::try_from(owner.0),
                    id.strip_prefix("w-").and_then(|n| n.parse::<usize>().ok()),
                )
            {
                let _ = tokio::time::timeout(
                    Duration::from_millis(800),
                    tokio::task::spawn_blocking(move || {
                        if chromium || canvas {
                            system::ax_ask(pid);
                        }
                        if behind && !canvas {
                            system::ax_wake(pid, wid);
                        }
                    }),
                )
                .await;
            }
            #[cfg(windows)]
            if !observe && string(&r["query"]).is_empty() && string(&r["role"]).is_empty() {
                let mut shown = self.shown.lock().unwrap();
                if let Some(wid) = window_number(&id)
                    && r["unseen"] != true
                {
                    match &message {
                        Some(said) => shown.insert(wid, said.clone()),
                        None => shown.remove(&wid),
                    };
                }
            }
            let started = Instant::now();
            let mut retried = false;
            let mut shallow = false;
            let mut again = false;
            loop {
                // Web pages nest deeply (a Trello card title sits ~40 levels down).
                let crowd = w.crowd.as_ref().map(|(depth, _)| *depth);
                let deepest = crowd.unwrap_or(if shallow { 30 } else { 60 });
                let deepest = format!("--max-depth={deepest}");
                let mut args = vec!["snapshot", &selector, &deepest];
                if menu {
                    args.push("--surface=menubar");
                } else if popover {
                    args.push("--surface=popover");
                }
                // With a message in front there is no page to wait for.
                #[cfg(windows)]
                if message.is_some() {
                    args.push("--force-electron-a11y");
                }
                args.push(if retried {
                    "--timeout-ms=1600"
                } else {
                    timeout
                });
                let too_large = |e: &anyhow::Error| {
                    e.downcast_ref::<InputRefusal>()
                        .is_some_and(|x| x.0["code"] == "TREE_TOO_LARGE")
                };
                // A page known to be too long is searched right away.
                let searched = !string(&r["query"]).is_empty() || !string(&r["role"]).is_empty();
                let long = searched && w.long.as_deref() == Some(string(&win["title"]));
                let whole = if long && !menu && !popover {
                    Err(InputRefusal(json!({"code":"TREE_TOO_LARGE"})).into())
                } else {
                    self.desktop(&home, &args, "").await
                };
                // The time was over before the end of it: what was read cannot be used, and the rest
                // is not known. On a small computer a long article is like that every time.
                let cut_short = whole.as_ref().is_ok_and(|d| {
                    d["complete"] != true
                        && string(&d["identity_unproven_reason"]).contains("cut short")
                }) && !menu
                    && !popover
                    && panel.is_none()
                    && !retried;
                if cut_short || whole.as_ref().is_err_and(too_large) {
                    w.long = Some(string(&win["title"]).to_owned());
                }
                if cut_short && searched {
                    continue;
                }
                // The plain tools show the headings of a long page instead, and search it.
                ensure!(
                    !cut_short || r["nested"] != true,
                    "This window is too long to read whole on this computer. (TREE_TOO_LARGE)"
                );
                let mut d = match whole {
                    Ok(d) => d,
                    // A whole read that is too large deep may still fit shallower,
                    // as before. A search goes deep instead (below).
                    Err(e)
                        if !shallow
                            && !searched
                            && e.downcast_ref::<InputRefusal>().is_some_and(|x| {
                                x.0["code"] == "TREE_TOO_LARGE"
                                    && x.0["details"]["observed_depth"].as_u64() > Some(30)
                            }) =>
                    {
                        shallow = true;
                        continue;
                    }
                    Err(e)
                        if !menu
                            && !popover
                            && panel.is_none()
                            && e.downcast_ref::<InputRefusal>()
                                .is_some_and(|x| x.0["code"] == "TREE_TOO_LARGE") =>
                    {
                        // A huge page (a long web article) cannot be read whole.
                        // Search it in place instead of building the full tree.
                        let (query, role) = (string(&r["query"]), string(&r["role"]));
                        ensure!(
                            !query.is_empty() || !role.is_empty(),
                            "This window is too large to read whole. Search it instead: `snapshot {id} --query <words you expect in the text or control>`, optionally with `--role <link|button|textfield|statictext|...>`. Never copy the page with Cmd+A/Cmd+C or use AppleScript. (TREE_TOO_LARGE)"
                        );
                        let text = format!("--text={query}");
                        let search = async |role: &str| {
                            let kind = format!("--role={role}");
                            let mut find = vec!["find", &selector, "--limit=80", SEARCH];
                            if !query.is_empty() {
                                find.push(&text);
                            }
                            if !role.is_empty() {
                                find.push(&kind);
                            }
                            self.desktop(&home, &find, "").await
                        };
                        // What the page says there, in one go, and the links with these words.
                        let wid = window_number(&id).unwrap_or(0);
                        let (pid, words) = (u32::try_from(owner.0)?, query.to_owned());
                        let said = if role.is_empty() && !private_search(query) {
                            tokio::task::spawn_blocking(move || {
                                crate::tidy::native::page_text(pid, wid)
                                    .map(|t| crate::tidy::passages(&t, &words))
                            })
                            .await?
                            .unwrap_or_default()
                        } else {
                            vec![]
                        };
                        let mut note = "Search results from a very large window, not the whole window. Use only refs from this read.";
                        let role = if said.is_empty() { role } else { "link" };
                        let f = match search(role).await {
                            Err(_) if !said.is_empty() => {
                                note = "What this very large window says there. Its links could not be searched.";
                                search("heading").await?
                            }
                            // Unreadable link labels stop a page-wide text search;
                            // plain page text can still be searched in full.
                            Err(e)
                                if role.is_empty()
                                    && e.downcast_ref::<InputRefusal>().is_some_and(|x| {
                                        x.0["details"]["kind"] == "locator_incomplete"
                                    }) =>
                            {
                                note = "Very large window: only its plain text was searched (some labels could not be read). For a link, button or field, add --role link|button|textfield.";
                                search("statictext").await?
                            }
                            other => other?,
                        };
                        json!({
                            "snapshot_id": f["snapshot_id"],
                            "window": f.get("window").cloned().unwrap_or(json!({"id": id})),
                            "complete": false,
                            "note": note,
                            "passages": said,
                            "tree": {"role": "window", "children": f["matches"]},
                        })
                    }
                    Err(e) => return Err(e),
                };
                if menu {
                    prune_menu(&mut d["tree"], &owner.1);
                } else if !popover && cfg!(target_os = "macos") {
                    #[cfg(target_os = "macos")]
                    if owner.1 == "Finder" {
                        rows::columns(&mut d["tree"]);
                    }
                    // The buttons of a Save panel come after all the files in the folder.
                    match (&mut w.crowd, rows::crowd(&d["tree"])) {
                        (Some((_, at @ None)), Some((_, now))) => *at = Some(now),
                        (Some((_, Some(at))), Some((_, now))) if *at == now => {}
                        // Another folder, or no panel any more.
                        (Some(_), _) if !again => {
                            again = true;
                            w.crowd = None;
                            continue;
                        }
                        (None, Some((depth, _))) if d["truncated"] == true => {
                            w.crowd = Some((depth, None));
                            continue;
                        }
                        _ => {}
                    }
                }
                if crate::validation::excel(&owner.1) {
                    rows::excel(&mut d["tree"]);
                }
                #[cfg(windows)]
                if crate::validation::word(&owner.1) && rows::has_document(&d["tree"]) {
                    let (pid, wid) = (owner.0 as u32, window_number(&id).unwrap_or(0));
                    let text = tokio::task::spawn_blocking(move || {
                        let text = crate::tidy::native::page_text(pid, wid)?;
                        let tables = text
                            .contains('\u{7}')
                            .then(|| crate::office::word_tables(wid));
                        Some((text, tables.and_then(Result::ok).unwrap_or_default()))
                    });
                    let text = tokio::time::timeout(Duration::from_secs(4), text).await;
                    let (text, tables) = text.ok().and_then(Result::ok).flatten().unzip();
                    rows::word(&mut d["tree"], text, &tables.unwrap_or_default());
                }
                // The dropdowns of Windows' own apps do not say what is chosen in them.
                #[cfg(windows)]
                if !browser(&owner.1) && !menu && !rows::silent_dropdowns(&mut d["tree"]).is_empty()
                {
                    let wid = window_number(&id).unwrap_or(0);
                    let told = tokio::task::spawn_blocking(move || windows::chosen(wid));
                    let told = tokio::time::timeout(Duration::from_secs(2), told).await;
                    if let Ok(Ok(Ok(told))) = told {
                        rows::tell_chosen(&mut d["tree"], told);
                    }
                }
                let cut = rows::cut(&d["tree"]);
                drop_clutter(&mut d["tree"]);
                let sid = string(&d["snapshot_id"]).to_owned();
                let sid = sid.as_str();
                ensure!(
                    (3..=64).contains(&sid.len())
                        && sid
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                        && if menu || popover {
                            d["app"] == owner.1 && d["identity_unproven"] != true
                        } else {
                            d["window"]["id"] == id
                                && d["window"].get("pid").is_none_or(|pid| pid == owner.0)
                        },
                    "Unproven window identity"
                );

                if panel.is_some() {
                    ensure!(
                        d["app"] == owner.1
                            && d["identity_unproven"] != true
                            && d["window"]["pid"] == owner.0,
                        "Panel identity changed"
                    );
                } else {
                    let after = self.read_list().await?;
                    let again = unique(&after, &id)?;
                    ensure!(
                        again["pid"] == owner.0 && again["app"] == owner.1,
                        "Window changed while reading"
                    );
                    if browser(&owner.1) && !menu && !popover {
                        let title = string(&again["title"]);
                        let whole = d["complete"] == true;
                        crate::tidy::page_now(&id, title, Some(&d["tree"]), whole);
                    }
                }
                #[cfg(windows)]
                if owner.1.eq_ignore_ascii_case("powerpnt.exe") && !menu && panel.is_none() {
                    let all = deck(&id).await;
                    let refs = match all.clone() {
                        Some(all) => rows::slides(&mut d["tree"], sid, all),
                        None => Default::default(),
                    };
                    if !observe {
                        (w.slide, w.deck) = (refs, all);
                    }
                }
                if !observe {
                    w.page = browser(&owner.1) || rows::has_document(&d["tree"]);
                    w.webkit = cfg!(target_os = "macos")
                        && !system::chromium(&owner.1)
                        && (browser(&owner.1) || rows::has_page(&d["tree"]));
                    w.files = if cfg!(target_os = "macos") && !browser(&owner.1) {
                        rows::files(&d["tree"])
                    } else {
                        Default::default()
                    };
                    #[cfg(target_os = "macos")]
                    {
                        w.sheet = rows::in_sheets(&d["tree"]);
                        if matches!(
                            owner.1.as_str(),
                            "TextEdit" | "Pages" | "Numbers" | "Keynote"
                        ) && let Some((title, false)) = document(owner.0, &id).await
                        {
                            w.unnamed = Some(title);
                        }
                    }
                    w.together = rows::chosen_together(&d["tree"]);
                    w.fields = rows::field_inside(&d["tree"]);
                    w.drawn = match w.page && !crate::validation::canvas(&owner.1) {
                        true => rows::drawn_boxes(&d["tree"]),
                        false => Default::default(),
                    };
                    if let Some(text) = rows::by_keys(&d["tree"]) {
                        w.drawn.insert(text.to_owned(), true);
                    }
                    w.under_box = if cfg!(target_os = "macos") && w.page {
                        rows::under_box(&d["tree"])
                    } else {
                        Default::default()
                    };
                    #[cfg(windows)]
                    {
                        let page = window_number(&id).is_some_and(windows::chromium);
                        w.twice = rows::pressed_twice(&d["tree"], page);
                        // A second click on a file gives it another name.
                        let files = window_number(&id).is_none_or(crate::windows::shows_files);
                        w.chosen = if w.page || files {
                            Default::default()
                        } else {
                            let start = crate::validation::office(&owner.1)
                                && window_number(&id)
                                    .and_then(|w| windows::inside(w, "FullpageUIHost"))
                                    .is_some();
                            rows::chosen_items(&d["tree"], start)
                        };
                    }
                    w.shown_sheet = if crate::validation::excel(&owner.1) {
                        rows::shown_sheet(&d["tree"])
                    } else {
                        Default::default()
                    };
                    w.cells = if canvas || crate::validation::excel(&owner.1) {
                        rows::cells(&d["tree"])
                    } else {
                        Default::default()
                    };
                    (w.filters, w.name_box) = if crate::validation::excel(&owner.1) {
                        (rows::filters(&d["tree"]), rows::name_box(&d["tree"]))
                    } else {
                        Default::default()
                    };
                    w.twins.clear();
                    let mut scopes = self.scopes.lock().unwrap();
                    ensure!(
                        scopes.len() < 65536,
                        "Snapshot budget exhausted. Start a new session."
                    );
                    if let Some(prior) = scopes.get_mut(sid) {
                        prior.clear();
                        bail!("Snapshot ID reused. Inspect again (AMBIGUOUS_TARGET)")
                    }
                    scopes.insert(sid.into(), id.clone());
                }
                let mut controls = vec![];
                let (query, role) = ["query", "role"]
                    .map(|k| string(&r[k]).to_lowercase())
                    .into();
                let filter = ReadFilter {
                    query: &query,
                    role: &role,
                    interactive: r["interactive"] == true,
                    nested: r["nested"] == true,
                };
                let owner_input = flatten_filtered(
                    &d["tree"],
                    0,
                    &mut controls,
                    if observe { &mut spare } else { &mut w.refs },
                    if d["identity_unproven"] == true {
                        ""
                    } else {
                        sid
                    },
                    &filter,
                );
                #[cfg(target_os = "macos")]
                if !observe && !menu && !popover {
                    let mut menus = self.menus.lock().unwrap();
                    if !rows::has_menu(&d["tree"]) {
                        menus.remove(&id);
                    } else if let Some(m) = menus.get_mut(&id) {
                        let items = controls.iter().filter(|c| c["role"] == "menuitem");
                        m.items = items
                            .filter_map(|c| Some(c["ref"].as_str()?.to_owned()))
                            .collect();
                        m.open = true;
                    }
                }
                // A tree with parts left out could put a button in the wrong row. Rows that are not
                // on screen are left out whole.
                if !menu && (d["complete"] == true || cut.is_some()) {
                    let twins = rows::label(&d["tree"], &mut controls, &private);
                    if !observe {
                        w.twins = twins;
                    }
                }
                if menu {
                    let mut items = HashMap::new();
                    menu_paths(&d["tree"], &mut vec![], &mut items);
                    items.retain(|r, _| w.refs.contains(r));
                    w.menu = items;
                }
                #[cfg(windows)]
                if !observe {
                    w.lists = rows::dropdowns(&d["tree"]);
                }
                if !observe {
                    let sends = |c: &&V| matches!(string(&c["role"]), "button" | "link");
                    let sends = controls.iter().filter(sends);
                    w.sends = sends
                        .filter_map(|c| c["ref"].as_str().map(str::to_owned))
                        .collect();
                    let stays = |c: &&V| c["role"] == "switch";
                    w.switches = controls
                        .iter()
                        .filter(stays)
                        .filter_map(|c| c["ref"].as_str().map(str::to_owned))
                        .collect();
                    w.deep = r["deep"] == true
                        || (d["complete"] != true && browser(string(&win["app"])));
                }
                let owner_input = owner_input || sensitive_search;
                controls.retain(|c| !nothing_to_it(c));
                let all = controls.len();
                controls.retain(|c| c["role"] != DEEPER);
                if controls.len() < all {
                    d["complete"] = json!(false);
                }
                let complete = !owner_input
                    && r.get("query").is_none()
                    && r.get("role").is_none()
                    && r["interactive"] != true
                    && d["complete"] == true
                    && d["identity_unproven"] != true
                    && !controls.is_empty()
                    && controls.len() < filter.most();
                {
                    let mut guard = self.fallback.lock().unwrap();
                    self.check()?;
                    // A menu bar or popover is not the whole window: it cannot clear a block.
                    if !menu && !popover {
                        guard.observe(&id, owner_input, complete);
                    }
                }
                // A backend may reuse a ref for two accessible items. Never dispatch
                // an action to either, even if the caller filtered out one label.
                for rf in duplicate_refs(&d["tree"]) {
                    w.refs.remove(rf);
                    for c in &mut controls {
                        if c["ref"] == rf {
                            c.as_object_mut().unwrap().remove("ref");
                            c["ambiguous"] = json!(true);
                        }
                    }
                }
                let thin = controls.is_empty()
                    || d["identity_unproven"] == true
                    || (browser(&owner.1)
                        && d["complete"] != true
                        && controls.iter().all(|c| {
                            matches!(
                                string(&c["role"]).to_ascii_lowercase().as_str(),
                                "toolbar" | "tab" | "menubar" | "window" | "group"
                            )
                        }));
                if thin
                    && panel.is_none()
                    && !retried
                    && browser(&owner.1)
                    && d["complete"] != true
                    && d["identity_unproven"] != true
                    && started.elapsed() < Duration::from_secs(1)
                {
                    // One observation only. Reprove ownership after the delay and
                    // invalidate every ref from the partial response.
                    retried = true;
                    if !observe {
                        w.refs.clear();
                    }
                    tokio::time::sleep(Duration::from_millis(90)).await;
                    self.check()?;
                    let windows = self.read_list().await?;
                    let same = unique(&windows, &id)?;
                    ensure!(
                        same["pid"] == owner.0 && same["app"] == owner.1,
                        "Window changed while reading"
                    );
                    continue;
                }
                if thin || observe {
                    if !observe {
                        w.refs.clear();
                    }
                    for c in &mut controls {
                        c.as_object_mut().unwrap().remove("ref");
                    }
                }
                let beginning = format!(
                    "This window is too long to read whole on this computer: this is only how it begins, without refs. Search it for the rest and for what you want to use: `snapshot {id} --query <words you expect there>`, optionally with `--role link|button|textfield`."
                );
                let mut read = json!({"ok":true,"batchVerify":true,"ownerInputRequired":owner_input,"contentMissing":thin,"readRetried":retried,"searched":d["note"].is_string(),"next":if let Some(n)=d["note"].as_str().filter(|_| !owner_input && !thin){n}else if owner_input{"Let the owner take control for private input. Do not capture or type credentials."}else if cut_short{beginning.as_str()}else if thin{"Check the exact window and refresh a scoped snapshot. Only use a fresh photo with approved screen sharing. Never guess a target."}else{"Use only refs from this snapshot."},"windowId":id,"snapshotId":if observe{V::Null}else{json!(sid)},"title":win["title"],"app":win["app"],"complete":!thin&&d["complete"]==true&&controls.len()<600,"identityUnproven":d["identity_unproven"]==true,"controls":controls});
                if w.unasked {
                    read["unasked"] = json!(true);
                }
                // Whatever part of the window is asked for, its question is told in full.
                #[cfg(windows)]
                if let Some(said) = &message {
                    read["question"] = json!(said);
                }
                if w.crowd.is_some() {
                    read["filesLeftOut"] = json!(true);
                }
                #[cfg(target_os = "macos")]
                if owner.1 == "Finder" {
                    let (pid, wid) = (owner.0 as u32, crate::tidy::number(&id));
                    let picked = move || crate::tidy::native::picked(pid, wid);
                    let (place, picked) = tokio::task::spawn_blocking(picked).await?;
                    // In columns nothing else tells what is selected.
                    let on: Vec<&str> =
                        picked.iter().filter_map(|p| p.rsplit('/').next()).collect();
                    for c in read["controls"].as_array_mut().into_iter().flatten() {
                        if c["role"] == "image" && on.contains(&string(&c["name"])) {
                            match c["states"].as_array_mut() {
                                Some(s) if s.iter().any(|s| s == "selected") => {}
                                Some(s) => s.push(json!("selected")),
                                None => c["states"] = json!(["selected"]),
                            }
                        }
                    }
                    (read["place"], read["picked"]) = (json!(place), json!(picked));
                }
                if let Some((shown, of)) = cut {
                    read["rowsOnScreen"] = json!({"shown": shown, "of": of});
                }
                if d["passages"].as_array().is_some_and(|p| !p.is_empty()) {
                    read["passages"] = d["passages"].take();
                }
                if observe {
                    read["observed"] = json!(true);
                    // Keep coverage notes and owner handoffs; replace only the refs hint.
                    if read["next"] == "Use only refs from this snapshot." {
                        read["next"] = json!(
                            "A look: no refs issued. Refs from your last ordinary read are unchanged."
                        );
                    }
                }
                return Ok(read);
            }
        }
        // Retain the input and window locks across the foreground check. A
        // missing mechanism is not authority to repeat a possibly delivered action.
        let by_hand = op == "click"
            && (r["double"] == true
                || w.files.contains_key(reference)
                || w.under_box.contains(reference));
        if by_hand && w.files.get(reference).is_some_and(|f| f.hidden) {
            bail!(ICON);
        }
        let pointer = async |mut args: Vec<&str>| -> Result<V> {
            let error = if by_hand {
                anyhow!(
                    "Only the mouse pointer can do this, and Zoop may not move it now. Nothing was clicked."
                )
            } else {
                // After a press that starts a new process, its first window is waited for until
                // the time is up, and Chrome starts one for each new tab. So little time first,
                // and all of it only when the press did not even begin.
                let mut done = Err(anyhow!(""));
                let mut again = true;
                if args[0] == "click" && browser(&owner.1) {
                    let ms = match () {
                        _ if w.deep => 3000,
                        _ if cfg!(windows) => 2000,
                        _ => 1200,
                    };
                    let (short, started) = (format!("--timeout-ms={ms}"), Instant::now());
                    let mut first = args.clone();
                    for a in &mut first {
                        if a.starts_with("--timeout-ms=") {
                            *a = &short;
                        }
                    }
                    done = self.desktop(&home, &first, "").await;
                    // A page that is still loading can use up the time a little sooner.
                    let late =
                        started.elapsed() + Duration::from_millis(100) >= Duration::from_millis(ms);
                    again = done
                        .as_ref()
                        .is_err_and(|e| not_begun(e) && (late || timed_out(e)));
                }
                if again {
                    self.check()?;
                    done = self.desktop(&home, &args, "").await;
                }
                match done {
                    Ok(data) => return Ok(data),
                    // Further up or down the page than what is on screen, something else is there.
                    Err(error) if w.page && elsewhere(&error) => {
                        if !Box::pin(self.bring_into_view(&home, reference, false)).await {
                            return Err(error);
                        }
                        self.check()?;
                        match self.desktop(&home, &args, "").await {
                            Ok(data) => return Ok(data),
                            Err(error) => error,
                        }
                    }
                    Err(error) => error,
                }
            };
            if panel.is_some()
                || !by_hand
                    && !error
                        .downcast_ref::<InputRefusal>()
                        .is_some_and(|e| foreground_needed(&e.0, args[0]))
            {
                return Err(error);
            }
            let refusal = |e: &anyhow::Error| {
                let e = e.downcast_ref::<InputRefusal>();
                e.map(|e| e.0.clone()).unwrap_or_default()
            };
            // A page behind other windows can refuse a press, and still let its box be ticked.
            let covered = cfg!(windows) && args[0] == "click" && untaken(&refusal(&error));
            if covered && let Some(done) = Box::pin(self.set_box(&home, reference)).await? {
                return Ok(done);
            }
            {
                // To open a dropdown shows nothing of what is private on the same page.
                let guard = self.fallback.lock().unwrap();
                if args[0] != "expand" && (guard.full || guard.blocked.contains(&id)) {
                    return Err(error);
                }
            }
            let now = self.list(&home).await?;
            let target = unique(&now, &id)?;
            if target["pid"] != win["pid"]
                || target["app"] != win["app"]
                || string(&target["app"]).is_empty()
                || target["minimized"] == true
                || protected(target)
                || now.iter().any(|v| v["focused"] == true && protected(v))
            {
                return Err(error);
            }
            Box::pin(self.borrow(&now, &id)).await?;
            args.push("--headed");
            let mut done = self.desktop(&home, &args, "").await;
            if w.page
                && done.as_ref().is_err_and(elsewhere)
                && Box::pin(self.bring_into_view(&home, reference, true)).await
            {
                self.check()?;
                done = self.desktop(&home, &args, "").await;
            }
            // It has only just come to the front.
            if covered && done.as_ref().is_err_and(|e| untaken(&refusal(e))) {
                tokio::time::sleep(Duration::from_millis(500)).await;
                self.check()?;
                done = self.desktop(&home, &args, "").await;
            }
            // Finder's icons cover themselves after that.
            if w.files.contains_key(reference)
                && let Err(e) = &done
                && let Some(e) = e.downcast_ref::<InputRefusal>()
                && e.0["message"].to_string().contains("occluded by image")
            {
                bail!(ICON);
            }
            let mut d = done?;
            d["foregroundRequested"] = json!(true);
            Ok(d)
        };
        let ref_timeout = if w.deep {
            "--timeout-ms=12000"
        } else {
            "--timeout-ms=5000"
        };
        // Finder does nothing at a click on one of several that are chosen.
        let alone = op == "click"
            && r["double"] != true
            && w.files.get(reference).is_some_and(|f| !f.hidden)
            && w.together.contains(reference)
            && {
                let frame = self.frame(&home, reference).await?;
                let [x, y, wide, high] = frame;
                let at = (x + (wide / 2.).min(high * 0.8), y + high / 2.);
                self.check()?;
                let done = only_this(owner.0, &id, (at.0 as i64, at.1 as i64)).await?;
                if done {
                    self.stayed(&home, reference, frame).await?;
                }
                done
            };
        // The app that gets the keys while the person's stays in front.
        #[cfg_attr(windows, allow(unused_mut))]
        let mut behind = 0u32;
        let d = match op {
            #[cfg(windows)]
            _ if w.slide.contains_key(if by_ref { reference } else { into }) => {
                let spot = w.slide[if by_ref { reference } else { into }];
                let wid = window_number(&id).context("Invalid window")?;
                let (key, part) = (string(&r["key"]), r["part"].as_str());
                let text = match op {
                    "setValue" | "press" if key.is_empty() => {
                        r["text"].as_str().or(r["block"].as_str())
                    }
                    // These words go away.
                    "press" if part.is_some() && matches!(key, "backspace" | "delete") => Some(""),
                    _ => None,
                };
                let text = text.map(str::to_owned);
                let goes = match part {
                    Some(words) => crate::office::Goes::For(words.to_owned()),
                    None if op == "press" && r["over"] != true => crate::office::Goes::After,
                    None => crate::office::Goes::Instead,
                };
                ensure!(
                    op == "click" && r["double"] != true || text.is_some(),
                    "What is on a slide can be clicked, and its text can be set. Nothing was done. For anything else click it, then use the buttons above it or a key."
                );
                self.check()?;
                system::step(move || match text {
                    Some(text) => {
                        ensure!(text.len() <= 131072 && !text.contains('\0'), "Invalid text");
                        crate::office::slide_fill(wid, spot, &text, &goes)
                    }
                    None => crate::office::slide_pick(wid, spot),
                })
                .await?;
                json!({
                    "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"PowerPoint"}],
                    "disposition": {"delivery":"delivered_verified"},
                })
            }
            "click" if alone => {
                w.refs.clear();
                json!({
                    "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"selection"}],
                    "disposition": {"delivery":"delivered_verified"},
                })
            }
            "window" => {
                w.refs.clear();
                let act = string(&r["action"]);
                if act == "quit" {
                    #[cfg(windows)]
                    bail!("Normal app quit requires an updated macOS host.");
                    #[cfg(target_os = "macos")]
                    {
                        let expected = quit_target(r, &wins, win)?;
                        // Invalidate every known ref for the process even on pending quit.
                        for (_, other) in self.windows.lock().unwrap().iter() {
                            if let Ok(mut s) = other.try_lock()
                                && s.owner.as_ref().is_some_and(|o| o.0 == owner.0)
                            {
                                s.refs.clear()
                            }
                        }
                        self.check()?;
                        let mut cmd = Command::new(self.binary.with_file_name("PairkitePoint"));
                        cmd.args(["--quit", &id[2..], &owner.0.to_string(), expected])
                            .env_clear()
                            .envs(environment())
                            .current_dir(&home);
                        let outcome = tokio::time::timeout(
                            Duration::from_secs(5),
                            self.process(cmd, "", true),
                        )
                        .await
                        .context(
                            "Quit status unknown. Inspect before continuing. Do not repeat.",
                        )??;
                        let confirmed = quit_confirmed(&outcome)?;
                        return Ok(
                            json!({"ok":true,"action":act,"windowId":id,"app":expected,"confirmed":confirmed,"pending":!confirmed}),
                        );
                    }
                }
                let command = match act {
                    "focus" => "focus-window",
                    "restore" | "minimize" => act,
                    _ => bail!(
                        "A window can only be focused, restored, minimized or quit this way. Nothing was done. For anything else click the button of that window, e.g. Maximize or Close."
                    ),
                };
                if act == "focus" && focused(&wins, win) {
                    return Ok(
                        json!({"ok":true,"window":win,"windowId":id,"action":act,"alreadyFocused":true}),
                    );
                }
                self.desktop(&home, &[command, &selector, "--headed"], "")
                    .await?;
                for ms in [0, 100, 220] {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    let after = self.list(&home).await?;
                    let state = unique(&after, &id)?;
                    // The window of a Store app is the app's while it is open, else the frame's.
                    let frame = empty_frame(&owner.1) || empty_frame(string(&state["app"]));
                    ensure!(
                        frame || state["pid"] == owner.0 && state["app"] == owner.1,
                        "Window changed"
                    );
                    if cfg!(target_os = "macos")
                        && act == "restore"
                        && state["minimized"].is_null()
                        && focused(&after, state)
                        && !protected(state)
                    {
                        return Ok(
                            json!({"ok":true,"window":state,"windowId":id,"action":act,"next":"Window is focused. Minimize state unavailable. Inspect again."}),
                        );
                    }
                    if (act == "focus" && focused(&after, state))
                        || (act != "focus" && state["minimized"] == (act == "minimize"))
                    {
                        return Ok(json!({"ok":true,"window":state,"windowId":id,"action":act}));
                    }
                }
                bail!("Window state unconfirmed. Do not replay.")
            }
            // Tabs lead from cell to cell in a table of Word, and the document is one single text box.
            #[cfg(windows)]
            "press"
                if crate::validation::word(&owner.1)
                    && (into.is_empty() || w.drawn.get(into) == Some(&true))
                    && r["over"] != true
                    && r["part"].is_null()
                    && ["text", "block"]
                        .iter()
                        .any(|k| string(&r[*k]).contains('\t')) =>
            {
                let text = r["text"].as_str().or(r["block"].as_str());
                let text = text.unwrap_or_default().replace("\r\n", "\n");
                let plain = text.replace(['\n', '\t'], " ");
                ensure!(
                    plain.encode_utf16().count() <= 20_000
                        && plain.chars().all(|c| !c.is_control()),
                    "This text has characters that cannot be typed. Nothing typed."
                );
                let wid = window_number(&id).context("Invalid window")?;
                ensure!(
                    windows::modal(wid).is_none(),
                    "A box is open over the document, so nothing was typed. Answer it first."
                );
                // Without a box it is for the cursor, and that can be in the box that searches.
                if into.is_empty() {
                    if !focused(&wins, win) {
                        ensure!(
                            !wins.iter().any(|v| v["focused"] == true && protected(v)),
                            "Foreground ambiguous or protected. Nothing typed."
                        );
                        Box::pin(self.to_front(&home, &selector, &id, &owner, &wins)).await?;
                    }
                    ensure!(
                        windows::in_word(wid),
                        "The cursor is not in the text of the document, so nothing was typed. Name the document as the box for this text."
                    );
                }
                let cancel = self.cancel.subscribe();
                let go = move || system::safe() && !*cancel.borrow();
                let end = r["end"] == true;
                self.check()?;
                w.refs.clear();
                let typed = system::step(move || {
                    let typed = crate::office::word_tabs(wid, &text, end, &go);
                    typed.map_err(|e| anyhow::anyhow!("{e}."))
                });
                let cells = typed.await?;
                let mut done = json!({
                    "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"Word"}],
                    "disposition": {"delivery":"delivered_verified"},
                });
                if let Some(cells) = cells {
                    done["filled"] = json!(cells);
                }
                return Ok(input_result(&done, &id, ""));
            }
            "press" => {
                // `text` types into the keyboard focus; `key` sends one shortcut.
                // Both need the same proof of where the focus is.
                // `block` types a table into a sheet, or several lines.
                let text = r["text"].as_str().or(r["block"].as_str());
                let rows: Option<Vec<Vec<&str>>> = r["block"].as_str().map(|b| {
                    let lines = b.split('\n');
                    match string(&r["as"]) {
                        "cells" => lines.map(|l| l.split('\t').collect()).collect(),
                        _ => lines.map(|l| vec![l]).collect(),
                    }
                });
                ensure!(
                    r["as"] == "cells" || !text.is_some_and(|t| t.contains('\t')),
                    "{}",
                    match crate::validation::sheet(&owner.1) {
                        true =>
                            "Nothing typed. Give this table to the cell it begins in, with set-value.",
                        false =>
                            "Here a tab goes to the next box, so nothing was typed. Fill one box at a time.",
                    }
                );
                let key = string(&r["key"]);
                let fine = |t: &str| t.is_empty() || crate::validation::valid_text(t);
                ensure!(
                    match (&rows, text) {
                        (Some(rows), _) =>
                            key.is_empty()
                                && rows.iter().map(Vec::len).sum::<usize>() <= 600
                                && rows.iter().flatten().all(|t| fine(t)),
                        (_, Some(t)) => crate::validation::valid_text(t) && key.is_empty(),
                        (_, None) => valid_key(key),
                    },
                    "Unsupported shortcut"
                );
                // After a tab in a sheet that an app draws itself, the page has the cursor.
                let title = string(&win["title"]).to_owned();
                let sheet = w.typed.take().is_some_and(|t| t == title);
                ensure!(!owner.1.is_empty() && win["minimized"] != true);
                #[cfg(target_os = "macos")]
                if key == "cmd+s"
                    && let Some(title) = w.unnamed.take()
                {
                    self.wait_for_name(owner.0, &id, &title).await?;
                }
                // A popover or panel of this app in front (no document window focused, or
                // only its own unreadable surface): focusing the document would close it.
                // The native check below still requires the focus to sit in this exact
                // window or the app's dialog, with the app in front.
                // Only these words of the box are changed.
                let part = string(&r["part"]).to_owned();
                ensure!(
                    part.is_empty()
                        || !into.is_empty()
                            && crate::validation::valid_text(&part.replace('\n', " ")),
                    "Name the text box with these words"
                );
                let found = |p: system::Part| match p {
                    system::Part::Missing => Err(anyhow::anyhow!(
                        "The box does not have these words now. {PART}"
                    )),
                    system::Part::Several => Err(anyhow::anyhow!(
                        "The box has these words more than once. {PART}"
                    )),
                    system::Part::Untaken(why) => Ok(Some(why)),
                    _ => Ok(None),
                };
                // A Mac app takes that also while it is behind.
                #[cfg(target_os = "macos")]
                if !cfg!(test)
                    && !part.is_empty()
                    && let Some(t) = text
                {
                    self.check()?;
                    let quiet = ["focus", into, "--timeout-ms=2000"];
                    if self.desktop(&home, &quiet, "").await.is_ok()
                        && let Ok(at) = self.frame(&home, into).await
                    {
                        let (words, t, app) = (part.clone(), t.to_owned(), (owner.0, at));
                        let put = move || {
                            let names = system::input_of(app.0).unwrap_or_default();
                            match names.lines().any(private_search) {
                                true => system::Part::Untaken(""),
                                false => system::part_in(Some(app), &words, Some(&t)),
                            }
                        };
                        if found(system::answer(put).await?)?.is_none() {
                            w.refs.clear();
                            crate::tidy::native::event_end(owner.0 as u32);
                            return Ok(input_result(
                                &json!({"disposition":{"delivery":"delivered"}}),
                                &id,
                                "",
                            ));
                        }
                    }
                }
                let front: Vec<_> = wins.iter().filter(|w| w["focused"] == true).collect();
                // Typing follows the same rule: an inline editor (Finder rename) also
                // leaves no focused window, and refocusing would close it.
                let popup = match front.as_slice() {
                    // No window is in front, but its app is.
                    [] => cfg!(test) || crate::tidy::native::front_app().0 == owner.0 as u32,
                    [w] => w["pid"] == owner.0 && w["accessible"] == false && !protected(w),
                    _ => false,
                };
                // An app without a window can be in front too, like the desktop.
                let clear = match front.as_slice() {
                    [] => {
                        let (_, app) = crate::tidy::native::front_app();
                        !protected(&json!({"app":app,"title":""}))
                    }
                    [w] => !protected(w),
                    _ => false,
                };
                let come = async || -> Result<()> {
                    ensure!(clear, "Foreground ambiguous or protected. No key sent.");
                    self.to_front(&home, &selector, &id, &owner, &wins).await
                };
                // A window that waits for a dialog of its own takes nothing. The keys are for that.
                #[cfg(windows)]
                let dialog = window_number(&id).and_then(windows::modal);
                #[cfg(not(windows))]
                let dialog: Option<usize> = None;
                let there = match dialog {
                    Some(dialog) => dialog == system::front_window(),
                    None => focused(&wins, win) || popup,
                };
                ensure!(
                    dialog.is_none() || clear,
                    "Foreground ambiguous or protected. No key sent."
                );
                if !there {
                    // The box it is for stays the same one in front. A key changes it, later.
                    if into.is_empty() {
                        w.refs.clear();
                    }
                    // Best of all the person's window stays where it is.
                    #[cfg(target_os = "macos")]
                    if Box::pin(self.wake(&wins, win, string(&r["text"]))).await? {
                        behind = u32::try_from(owner.0)?;
                    }
                    if behind == 0 {
                        Box::pin(come()).await?;
                    }
                }
                if behind == 0 {
                    Box::pin(self.borrow(&[], &id)).await?;
                }
                // An app can answer no question at all while a menu is open in it, and this key is
                // what closes the menu. So it goes there when the window itself is in front.
                #[cfg(windows)]
                if key == "escape" && into.is_empty() && !cfg!(test) {
                    let (pid, wid) = (u32::try_from(owner.0)?, window_number(&id).unwrap_or(0));
                    let front = system::front_window();
                    if system::safe() && crate::windows::holds_front(pid, wid) {
                        self.check()?;
                        w.refs.clear();
                        let sent = system::work(0, move || {
                            let _own = crate::tidy::Own::new();
                            system::real_key(pid, front, "escape")
                        });
                        if sent.await? == Some(true) {
                            let done = json!({"disposition":{"delivery":"delivered_unverified"}});
                            return Ok(input_result(&done, &id, ""));
                        }
                    }
                }
                // The cursor still has to go behind all that is in the box.
                let mut to_end = false;
                // Text can be written into a box without the cursor going there. A key or more
                // text for that box needs the cursor in it, and nowhere else will do.
                while !into.is_empty() {
                    self.check()?;
                    let there = ["focus", into, "--timeout-ms=2000", "--headed"];
                    let there = &there[..if behind == 0 { 4 } else { 3 }];
                    let was = system::ask(behind, system::cursor_frame).await?;
                    let said = self.desktop(&home, there, "").await.is_ok();
                    let mut on = said;
                    // An app can say so of every box at once, and another can refuse to be asked
                    // while the cursor is there. The cursor is where it is. A file has none.
                    let file = cfg!(windows) && owner.1 == "explorer.exe";
                    if !file && let Ok(own) = self.frame(&home, into).await {
                        for wait in [0, 60, 150, 250] {
                            tokio::time::sleep(Duration::from_millis(wait)).await;
                            let at = system::ask(behind, system::cursor_frame).await?;
                            on = at.map_or(said, |at| system::cursor_in(own, at));
                            if on {
                                break;
                            }
                        }
                        // Text was written into it without the cursor. What comes now goes on
                        // after that.
                        if on && !was.is_some_and(|at| system::cursor_on(own, at)) {
                            system::ask(behind, system::cursor_to_end).await?;
                        }
                    }
                    if !on && behind != 0 && sure {
                        behind = 0;
                        Box::pin(come()).await?;
                        Box::pin(self.borrow(&[], &id)).await?;
                        continue;
                    }
                    // A page can have put something else there, and the cursor in a third place.
                    ensure!(
                        on || sure || !browser(&owner.1),
                        "The box that was written in does not take the cursor any more, so no key was sent. Read the window, and press the key for the right place. (STALE_REF)"
                    );
                    if !on && !sure {
                        break;
                    }
                    if !on {
                        bail!("The cursor did not go to that text box. No key sent.");
                    }
                    if r["end"] == true {
                        to_end = !system::ask(behind, system::cursor_to_end).await?;
                    }
                    break;
                }
                let pid = u32::try_from(owner.0)?;
                let wid = id
                    .strip_prefix("w-")
                    .context("Invalid window")?
                    .parse::<usize>()?;
                #[cfg(test)]
                let check = self.keyboard;
                #[cfg(not(test))]
                let check = system::keyboard_target;
                let proven = system::front_window();
                // From here on the cursor is where the agent wants it, unless the person goes there.
                let begun = Instant::now();
                let ready = async |behind: u32| -> Result<bool> {
                    let ask = system::ask(behind, move || check(pid, wid));
                    tokio::time::timeout(Duration::from_secs(2), ask).await?
                };
                let mut on = ready(behind).await?;
                if !on && behind != 0 {
                    behind = 0;
                    Box::pin(come()).await?;
                    Box::pin(self.borrow(&[], &id)).await?;
                    on = ready(behind).await?;
                }
                // The app is in front, and its window is still under that of another app. A Mac
                // leaves it there until the window itself is raised.
                //
                // On Windows a small computer can take a moment until the cursor is in the box.
                for wait in [100, 250, 500] {
                    let under = system::keyboard_refusal().contains("is on top");
                    if on || !under && !cfg!(windows) {
                        break;
                    }
                    if !popup && under {
                        let up = self.to_front(&home, &selector, &id, &owner, &wins);
                        let _ = Box::pin(up).await;
                    }
                    #[cfg(target_os = "macos")]
                    tokio::task::spawn_blocking(move || crate::tidy::native::raise(pid, wid))
                        .await?;
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    self.check()?;
                    on = ready(behind).await?;
                }
                if !on {
                    let why = system::keyboard_refusal();
                    // An open popover leaves nothing focused: Escape can only close it, and
                    // the backend sends a key to the app only while it owns the foreground.
                    // The popover is this app's unreadable window, in front or behind its
                    // own focused document window.
                    let surface = wins
                        .iter()
                        .any(|v| v["pid"] == owner.0 && v["accessible"] == false && !protected(v));
                    // Escape by app reaches whichever surface the app has open, so the
                    // popover must belong to this window: the focused one, or the app's
                    // only readable window.
                    let readable = wins
                        .iter()
                        .filter(|v| v["pid"] == owner.0 && v["accessible"] != false)
                        .count();
                    let closes_popup = key.eq_ignore_ascii_case("escape")
                        && why == "no focused element"
                        && surface
                        && (focused(&wins, win) || readable == 1)
                        && front.iter().all(|v| v["pid"] == owner.0 && !protected(v));
                    if closes_popup {
                        self.check()?;
                        w.refs.clear();
                        let sel = format!("--app={}", owner.1);
                        let d = Box::pin(self.desktop(&home, &["press", key, &sel], "")).await?;
                        return Ok(input_result(&d, &id, ""));
                    }
                    let why = if why.is_empty() {
                        String::new()
                    } else {
                        format!(" ({why})")
                    };
                    bail!(
                        "Keyboard focus or field safety unverified{why}. No key sent. Leave private entry and approvals to the owner."
                    )
                }
                // A private field (code, card, key) keeps text, digits, paste and Return
                // with the owner; only Escape and Tab may move away from it.
                let leaves = text.is_none() && matches!(key, "escape" | "tab" | "shift+tab");
                if !leaves {
                    // The box has the keyboard by now, and some apps tell of it a little later.
                    let wait = string(&r["as"]) == "lines" && !cfg!(test);
                    for ms in [100, 200, 300, 400].into_iter().filter(|_| wait) {
                        if system::ask(behind, system::cursor).await? == system::Place::Lines {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(ms)).await;
                    }
                    let mut labels = system::ask(behind, system::focused_input).await?;
                    // A box that a shortcut opened can take a moment on a small computer.
                    for wait in [100, 200, 300, 400] {
                        if labels.is_some() || text.is_none() || sheet || cfg!(test) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(wait)).await;
                        labels = system::ask(behind, system::focused_input).await?;
                    }
                    // Text into a list or a button would type-select items, and a
                    // following Return could rename the wrong file.
                    let place = system::ask(behind, system::cursor).await?;
                    ensure!(
                        string(&r["as"]) != "lines" || place == system::Place::Lines,
                        "The box with the cursor takes one line. Nothing typed. Type one line, or name the box."
                    );
                    ensure!(
                        text.is_none() || labels.is_some() || sheet && place == system::Place::Page,
                        "No text field has keyboard focus. Nothing typed. Click the field first (in Finder, select the item and press return to open its name box), then type."
                    );
                    ensure!(
                        !labels.unwrap_or_default().lines().any(private_search),
                        "A private field (password or code) has keyboard focus. Nothing sent. Hand control to the owner. (OWNER_INPUT_REQUIRED)"
                    );
                }
                if !part.is_empty() {
                    let words = part.clone();
                    let put = system::ask(behind, move || system::part((pid, proven), &words));
                    if let Some(why) = found(put.await?)? {
                        bail!(
                            "This box does not let a part of its text be selected ({why}). {PART}"
                        )
                    }
                }
                if let Some(n) = r["tab"].as_i64() {
                    // Closes the tab that is shown, and that has to be this one.
                    let on = move || crate::tidy::native::tab_on(pid, wid, n);
                    ensure!(
                        system::answer(on).await?,
                        "Another tab is shown now. No key sent."
                    );
                }
                #[cfg(target_os = "macos")]
                if let Some(file) = r["picked"].as_str() {
                    let now = move || crate::tidy::native::picked(pid, wid);
                    let (_, now) = tokio::task::spawn_blocking(now).await?;
                    ensure!(
                        matches!(now.as_slice(), [one] if one == file),
                        "Another file is selected there now. No key sent."
                    );
                }
                #[cfg(target_os = "macos")]
                if let Some(n) = r["copies"].as_i64().filter(|_| key != "cmd+c") {
                    let now = tokio::task::spawn_blocking(crate::tidy::native::copies).await?;
                    ensure!(
                        now == n,
                        "The user copied something else just now, so nothing was put there. Send the same call again."
                    );
                }
                if let Some(t) = text {
                    self.check()?;
                    w.refs.clear();
                    // The editor of a page only knows the key for it.
                    for wait in [0, 300, 700] {
                        if !to_end || cfg!(test) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(wait)).await;
                        self.check()?;
                        let end = ["ctrl+end", "cmd+down"][usize::from(cfg!(target_os = "macos"))];
                        let sent = system::ask(behind, move || {
                            #[cfg(target_os = "macos")]
                            if crate::tidy::person_in(behind, begun) {
                                return Some(false);
                            }
                            let _own = crate::tidy::Own::new();
                            system::real_key(pid, proven, end)
                        });
                        to_end = match sent.await? {
                            Some(sent) => !sent,
                            None => {
                                let press = ["press", end, &selector];
                                Box::pin(self.desktop(&home, &press, "")).await.is_err()
                            }
                        };
                        tokio::time::sleep(Duration::from_millis(150)).await;
                    }
                    ensure!(
                        !to_end || cfg!(test),
                        "The cursor did not go to the end of that text box. Nothing typed."
                    );
                    let (t, total) = (t.to_owned(), t.chars().count());
                    let rx = self.cancel.subscribe();
                    let go = move || {
                        #[cfg(target_os = "macos")]
                        if crate::tidy::person_in(behind, begun) {
                            return false;
                        }
                        let _ = begun;
                        system::safe() && !*rx.borrow()
                    };
                    let ready = move |sheet: bool| {
                        check(pid, wid)
                            && match system::focused_input() {
                                Some(l) => !l.lines().any(private_search),
                                None => sheet && system::cursor() == system::Place::Page,
                            }
                    };
                    let cells = r["as"] == "cells";
                    let slow = r["slow"] == true;
                    let over = r["over"] == true;
                    let how = match cells {
                        true => system::Block::Cells,
                        false => system::Block::Lines {
                            over,
                            paper: system::paper(&owner.1),
                        },
                    };
                    let block: Option<Vec<Vec<String>>> = rows.map(|all| {
                        let own = |row: Vec<&str>| row.into_iter().map(str::to_owned).collect();
                        all.into_iter().map(own).collect()
                    });
                    let parts = block
                        .as_ref()
                        .map(|b| b.iter().map(Vec::len).sum::<usize>());
                    #[cfg(target_os = "macos")]
                    let (line, before) = {
                        let one = block.is_none() && behind != 0;
                        let line = one.then(|| t.clone());
                        let mark = system::ask(behind, move || one.then(|| system::box_mark("")));
                        (line, mark.await?.unwrap_or(0))
                    };
                    let (typed, why) = system::work(behind, move || {
                        let _own = crate::tidy::Own::new();
                        if let Some(block) = block {
                            let rows: Vec<Vec<&str>> = block
                                .iter()
                                .map(|r| r.iter().map(String::as_str).collect())
                                .collect();
                            let ready = |first: bool| ready(sheet || cells && !first);
                            return system::type_block((pid, proven), &rows, how, ready, go);
                        }
                        let t = system::before_ending(&t, system::kept_ending().as_deref());
                        if slow {
                            // One key at a time, as from a keyboard.
                            let mut typed = 0;
                            for c in t.chars() {
                                let c = c.to_string();
                                let (n, why) = system::type_text(pid, &c, || ready(sheet), &go);
                                typed += n;
                                if why.is_some() {
                                    return (typed, why);
                                }
                                std::thread::sleep(Duration::from_millis(15));
                            }
                            return (typed, None);
                        }
                        system::type_text(pid, &t, || ready(sheet), go)
                    })
                    .await?;
                    w.typed = Some(title);
                    if let (Some(parts), Some(why)) = (parts, why) {
                        ensure!(typed > 0, "Nothing typed: {why}.");
                        let what = if cells { "cells" } else { "lines" };
                        let note = format!(
                            "Only the first {typed} of {parts} {what} were typed: {why}. Look at what is there before you type more. (INTERRUPTED)"
                        );
                        let mut r =
                            input_result(&json!({"disposition":{"delivery":"unknown"}}), &id, "");
                        r["ok"] = json!(false);
                        r["error"] = json!({"code":"INTERRUPTED","message":note});
                        return Ok(r);
                    }
                    if let Some(why) = why {
                        ensure!(typed > 0, "Nothing typed: {why}. Inspect the field.");
                        // Some text went in: not done, not safely retryable.
                        let note = format!(
                            "Typing stopped after {typed} of {total} characters: {why}. Read the field before typing more. Do not replay. (INTERRUPTED)"
                        );
                        let mut r =
                            input_result(&json!({"disposition":{"delivery":"unknown"}}), &id, "");
                        r["ok"] = json!(false);
                        r["error"] = json!({"code":"INTERRUPTED","message":note});
                        return Ok(r);
                    }
                    #[cfg_attr(windows, allow(unused_mut))]
                    let mut done = json!({"disposition":{"delivery":"delivered_unverified"}});
                    // An app can take no keys behind another one. When the same text comes again, the
                    // window comes to the front for it.
                    #[cfg(target_os = "macos")]
                    if let Some(line) = line
                        && before != 0
                    {
                        let own = line.clone();
                        let same = move || {
                            (0..5).all(|_| {
                                std::thread::sleep(Duration::from_millis(80));
                                system::box_mark(&own) == before
                            })
                        };
                        if system::ask(behind, same).await? {
                            self.stubborn
                                .lock()
                                .unwrap()
                                .insert(format!("{id}\n{line}"));
                            done["disposition"]["delivery"] = json!("unknown");
                            done["next"] = json!(
                                "That box says the same as before. Read the window, and only if the text is not there, type it again."
                            );
                        }
                    }
                    return Ok(input_result(&done, &id, ""));
                }
                self.check()?;
                w.refs.clear();
                // These only go on to another cell.
                const STEPS: [&str; 7] =
                    ["tab", "shift+tab", "return", "up", "down", "left", "right"];
                w.typed = (STEPS.contains(&key) && sheet).then_some(title);
                let mut gone = None;
                if !cfg!(test) {
                    let press = || {
                        let k = key.to_owned();
                        system::ask(behind, move || {
                            #[cfg(target_os = "macos")]
                            if crate::tidy::person_in(behind, begun) {
                                return Some(false);
                            }
                            let _own = crate::tidy::Own::new();
                            system::real_key(pid, proven, &k)
                        })
                    };
                    #[cfg_attr(not(windows), allow(unused_mut))]
                    let mut sent = press().await?;
                    // The app was just moving the cursor by itself, or the computer is busy. No key
                    // went out, so again. Never once the person did anything: they can have chosen
                    // something else, and the key would go to that.
                    #[cfg(windows)]
                    for wait in [300, 700, 1200] {
                        if sent != Some(false) {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(wait)).await;
                        self.check()?;
                        if self.pause().await? || !ready(behind).await? || crate::windows::theirs()
                        {
                            break;
                        }
                        sent = press().await?;
                    }
                    if let Some(sent) = sent {
                        ensure!(
                            sent,
                            "This key cannot be sent here, or the cursor went somewhere else just now. No key sent."
                        );
                        let done = json!({"disposition":{"delivery":"delivered_unverified"}});
                        if behind == 0 {
                            return Ok(input_result(&done, &id, ""));
                        }
                        gone = Some(done);
                    }
                }
                // With a popover in front, naming the window makes the backend raise it,
                // which closes the popover. Naming the app sends the key to its focus
                // (verified above to sit in this window) and lets Escape close the popover.
                let app_selector = format!("--app={}", owner.1);
                let target = if popup && !focused(&wins, win) {
                    &app_selector
                } else {
                    &selector
                };
                match gone {
                    Some(done) => done,
                    None => self.desktop(&home, &["press", key, target], "").await?,
                }
            }
            "control" => {
                ensure!(
                    crate::validation::valid_control(r),
                    "Invalid native control action"
                );
                let mut args = vec![string(&r["action"]), reference];
                if let Some(option) = r["option"].as_str() {
                    args.push(option);
                }
                args.push(ref_timeout);
                // Popups (a Save panel's Where:, a font menu) must open in front:
                // same guarded foreground retry as a click.
                #[cfg(not(windows))]
                let done = {
                    let mut done = None;
                    #[cfg(target_os = "macos")]
                    if r["action"] == "select" && browser(&owner.1) && !cfg!(test) {
                        if !focused(&wins, win) {
                            self.to_front(&home, &selector, &id, &owner, &wins).await?;
                        }
                        let wanted = string(&r["option"]);
                        done = Box::pin(self.choose(&home, &selector, reference, wanted, &owner))
                            .await?;
                    }
                    #[cfg(target_os = "macos")]
                    if r["action"] == "select" && done.is_none() {
                        done = self
                            .in_sheet(&w, &id, reference, Some(string(&r["option"])))
                            .await?;
                    }
                    match done {
                        Some(done) => Ok(done),
                        None => Box::pin(pointer(args)).await,
                    }
                };
                #[cfg(windows)]
                let done = {
                    let act = string(&r["action"]);
                    let web = act == "select" && browser(&owner.1);
                    let option = string(&r["option"]);
                    let expand = || vec!["expand", reference, ref_timeout];
                    // One of a page, and that can be a page in an app too.
                    let wid = window_number(&id).context("Invalid window")?;
                    let mut at = None;
                    if act == "select"
                        && panel.is_none()
                        && let Some(mut one) = w.lists.get(reference).cloned()
                    {
                        if one.of > 1 {
                            let part = format!("--root={reference}");
                            let look = [
                                "snapshot",
                                &selector,
                                &part,
                                "--include-bounds",
                                "--timeout-ms=4000",
                            ];
                            let now = self.desktop(&home, &look, "").await?;
                            let at = |k: &str| now["tree"]["bounds"][k].as_f64();
                            if let (Some(x), Some(y), Some(w), Some(h)) =
                                (at("x"), at("y"), at("width"), at("height"))
                            {
                                one.bounds = Some([x, y, w, h]);
                            }
                        }
                        let there = one.clone();
                        let there = move || crate::dropdown::in_page(wid, &there);
                        at = (system::answer(there).await?.unwrap_or(false)).then_some(one);
                    }
                    let mut done = if let Some(at) = at.clone() {
                        if !focused(&wins, win) {
                            self.to_front(&home, &selector, &id, &owner, &wins).await?;
                        }
                        self.check()?;
                        Box::pin(self.pick((&id, owner.0), at, option)).await
                    } else if web {
                        Err(anyhow::anyhow!("The list is not open yet"))
                    } else {
                        Box::pin(pointer(args.clone())).await
                    };
                    let why = refused(&done);
                    if at.is_some() {
                        // Done, or it says why not.
                    } else if web
                        || why["details"]["container_expanded"] == true
                        || act == "select"
                            && string(&why["message"]).contains("takes the foreground")
                    {
                        let mut open = Box::pin(pointer(expand())).await;
                        // A list that was closed just now does not open at once.
                        if web && open.as_ref().is_err_and(no_click) {
                            tokio::time::sleep(Duration::from_millis(400)).await;
                            open = Box::pin(pointer(expand())).await;
                        }
                        if open.is_ok() {
                            done = choose(&id, option, self.cancel.subscribe()).await;
                            // It can close again when the window has only just come to the front.
                            let closed =
                                |e: &anyhow::Error| e.to_string().contains(crate::windows::CLOSED);
                            if done.as_ref().is_err_and(closed) {
                                self.check()?;
                                Box::pin(pointer(expand())).await?;
                                done = choose(&id, option, self.cancel.subscribe()).await;
                            }
                        } else if web {
                            done = Box::pin(pointer(args)).await;
                        }
                    }
                    if let "check" | "uncheck" = act {
                        let act = crate::windows::Act::Set(act == "check");
                        done = in_its_row(
                            done,
                            &w.twins,
                            reference,
                            &id,
                            act,
                            self.cancel.subscribe(),
                        )
                        .await;
                    }
                    done
                };
                done?
            }
            "click" if w.menu.contains_key(reference) => {
                let path = w.menu[reference].clone();
                #[cfg(target_os = "macos")]
                if path.last().is_some_and(|item| item.starts_with("Save"))
                    && let Some(title) = w.unnamed.take()
                {
                    self.wait_for_name(owner.0, &id, &title).await?;
                }
                // A menu command can open a dialog or change every menu. Read again.
                w.refs.clear();
                w.menu.clear();
                Box::pin(self.menu_click(&home, &id, &owner, &wins, &path, ref_timeout)).await?
            }
            // A template says that it is switched off, and still takes the pointer.
            #[cfg(target_os = "macos")]
            "click"
                if r["double"] == true
                    && crate::validation::canvas(&owner.1)
                    && string(&win["title"]) == owner.1 =>
            {
                let at = self.template(&home, &selector, reference).await?;
                if !focused(&wins, win) {
                    Box::pin(self.to_front(&home, &selector, &id, &owner, &wins)).await?;
                }
                self.check()?;
                w.refs.clear();
                ensure!(
                    self.hand(&id, owner.0, at, None, "double").await?,
                    "This template cannot be seen now, so nothing was clicked. Scroll to it first."
                );
                json!({})
            }
            // Such a menu closes when its app leaves the front, and that is the person's.
            "rightClick" if cfg!(windows) => bail!(
                "Menus of the right mouse button cannot be used on Windows, so nothing was clicked. What they do has a key or a button too: copy is ctrl+c, paste ctrl+v, a new name for a file f2, delete is delete."
            ),
            #[cfg(windows)]
            "click"
                if r["double"] != true
                    && panel.is_none()
                    && crate::validation::excel(&owner.1)
                    && w.cells.contains_key(reference) =>
            {
                let wid = window_number(&id).context("Invalid window")?;
                let (read, cell) = (w.shown_sheet.clone(), rows::cell_name(w.cells[reference]));
                self.check()?;
                system::step(move || crate::office::excel_pick(wid, &read, &cell)).await?;
                json!({
                    "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"Excel"}],
                    "disposition": {"delivery":"delivered_verified"},
                })
            }
            // Opened through accessibility, this menu silences all of Excel until it closes: nothing
            // in it can be read or pressed then. Opened with the keyboard it is like any other.
            #[cfg(windows)]
            "click" if panel.is_none() && w.filters.contains_key(reference) => {
                let wid = window_number(&id).context("Invalid window")?;
                let (read, cell) = (w.shown_sheet.clone(), w.filters[reference].clone());
                self.check()?;
                system::step(move || crate::office::excel_pick(wid, &read, &cell)).await?;
                return Ok(json!({"thenKey":"alt+down","windowId":id}));
            }
            "click"
                if r["double"] != true && w.twice.get(reference).is_some_and(Option::is_none) =>
            {
                ensure!(
                    panel.is_none(),
                    "Something is open over this window, so nothing was clicked."
                );
                let at = (home.as_path(), selector.as_str(), id.as_str());
                Box::pin(self.click_words(at, &owner, &wins, reference)).await?;
                json!({
                    "steps": [{"mechanism":"physical_synthetic","outcome":"succeeded","label":"words"}],
                    "disposition": {"delivery":"delivered_unverified"},
                    "foregroundRequested": true,
                })
            }
            "click"
                if r["double"] != true && panel.is_none() && w.chosen.contains(reference) && {
                    let at = (home.as_path(), selector.as_str(), id.as_str());
                    let done = Box::pin(self.click_words(at, &owner, &wins, reference)).await;
                    // Not done: the usual way does no harm then, it chooses it again.
                    self.check()?;
                    done.is_ok()
                } =>
            {
                json!({
                    "steps": [{"mechanism":"physical_synthetic","outcome":"succeeded","label":"words"}],
                    "disposition": {"delivery":"delivered_unverified"},
                    "foregroundRequested": true,
                })
            }
            "click" | "rightClick" => {
                let inner = w.twice.get(reference).cloned().flatten();
                let inner = inner.filter(|_| op == "click" && r["double"] != true);
                let reference = inner.as_deref().unwrap_or(reference);
                let done = Box::pin(pointer(vec![
                    match op {
                        "click" if r["double"] == true => "double-click",
                        "click"
                            if cfg!(windows)
                                && w.switches.contains(reference)
                                && !browser(&owner.1) =>
                        {
                            "toggle"
                        }
                        "click" => "click",
                        _ => "right-click",
                    },
                    reference,
                    ref_timeout,
                ]))
                .await;
                #[cfg(target_os = "macos")]
                let done = match done {
                    Err(e) if op == "click" && r["double"] != true && out_of_reach(&e) => {
                        match self.in_sheet(&w, &id, reference, None).await? {
                            Some(done) => Ok(done),
                            None => Err(e),
                        }
                    }
                    done => done,
                };
                #[cfg(windows)]
                let done = if op == "click" && r["double"] != true {
                    in_its_row(
                        done,
                        &w.twins,
                        reference,
                        &id,
                        crate::windows::Act::Click,
                        self.cancel.subscribe(),
                    )
                    .await
                } else {
                    done
                };
                done?
            }
            "setValue"
                if crate::validation::canvas(&owner.1) && w.cells.contains_key(reference) =>
            {
                let text = r["text"].as_str().context("Invalid text")?;
                ensure!(text.len() <= 131072 && !text.contains('\0'), "Invalid text");
                let cells = rows::block(&w.cells, reference, text)?;
                Box::pin(self.fill(&home, (&selector, &owner.1), &cells)).await?
            }
            // Written there, the name of some cells does nothing, and return goes to the sheet.
            #[cfg(windows)]
            "setValue" if w.name_box.iter().any(|r| r == reference) => {
                let cells = string(&r["text"]).trim().to_owned();
                ensure!(
                    !cells.is_empty() && crate::validation::valid_text(&cells),
                    "Name the cells, like A1:C10. Nothing was chosen."
                );
                let wid = window_number(&id).context("Invalid window")?;
                let read = w.shown_sheet.clone();
                self.check()?;
                let pick = move || {
                    crate::office::excel_pick(wid, &read, &cells).map_err(|e| {
                        anyhow::anyhow!("{e} Name cells of the sheet that is shown, like A1:C10.")
                    })
                };
                system::step(pick).await?;
                json!({
                    "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"Excel"}],
                    "disposition": {"delivery":"delivered_verified"},
                })
            }
            #[cfg(windows)]
            "setValue" if crate::validation::excel(&owner.1) && w.cells.contains_key(reference) => {
                let text = r["text"].as_str().context("Invalid text")?;
                ensure!(text.len() <= 131072 && !text.contains('\0'), "Invalid text");
                let next = rows::next_cell(w.cells[reference], text).map(rows::cell_name);
                let all = rows::grid(w.cells[reference], text, 1000)?;
                let all = all.into_iter();
                let all: Vec<_> = all
                    .map(|(at, text)| (rows::cell_name(at), text.to_owned()))
                    .collect();
                let (count, last) = (all.len(), all[all.len() - 1].0.clone());
                let (wid, cancel) = (
                    window_number(&id).context("Invalid window")?,
                    self.cancel.subscribe(),
                );
                let go = move || system::safe() && !*cancel.borrow();
                self.check()?;
                let (read, then) = (w.shown_sheet.clone(), next.clone());
                let moved = system::step(move || {
                    crate::office::excel_fill(wid, &read, &all, then.as_deref(), &go)
                })
                .await?;
                json!({
                    "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"Excel"}],
                    "disposition": {"delivery":"delivered_verified"},
                    "filled": count,
                    "to": last,
                    "next": next.filter(|_| moved),
                })
            }
            "setValue" => {
                let text = r["text"].as_str().context("Invalid text")?;
                ensure!(text.len() <= 131072 && !text.contains('\0'));
                let reference = w.fields.get(reference).map_or(reference, String::as_str);
                let drawn = w.drawn.get(reference).copied();
                if drawn == Some(true) && panel.is_none() {
                    return Ok(json!({"byKeys":reference,"windowId":id}));
                }
                if w.webkit {
                    let quiet = ["focus", reference, "--timeout-ms=2000"];
                    let front = ["focus", reference, "--headed", "--timeout-ms=2000"];
                    if self.desktop(&home, &quiet, "").await.is_err() {
                        Box::pin(self.borrow(&wins, &id)).await?;
                        if self.desktop(&home, &front, "").await.is_err() {
                            bail!("The cursor did not go to that text box. Nothing was typed.");
                        }
                    }
                    self.check()?;
                }
                let args = ["set-value", reference, "--stdin", ref_timeout];
                let done = self.desktop(&home, &args, text).await;
                if drawn == Some(false) && done.is_ok() && !text.is_empty() && panel.is_none() {
                    let root = format!("--root={reference}");
                    let look = ["snapshot", &selector, &root, "--timeout-ms=2000"];
                    let now = self.desktop(&home, &look, "").await;
                    if now.is_ok_and(|d| rows::has_parts(&d["tree"])) {
                        return Ok(json!({"byKeys":reference,"windowId":id}));
                    }
                }
                #[cfg(target_os = "macos")]
                if !cfg!(test) && done.is_ok() && !browser(&owner.1) {
                    let _own = crate::tidy::Own::new();
                    crate::tidy::native::event_end(owner.0 as u32);
                }
                #[cfg(windows)]
                let done = {
                    let act = crate::windows::Act::Write(text.into());
                    in_its_row(done, &w.twins, reference, &id, act, self.cancel.subscribe()).await
                };
                // A busy page can take it a moment later than the engine looks. Called a failure, the
                // text would be typed once more.
                let mut done = done;
                if panel.is_none()
                    && !text.is_empty()
                    && refused(&done)["code"] == "ACTION_FAILED"
                    && refused(&done)["disposition"]["delivery"] != "not_delivered"
                {
                    let root = format!("--root={reference}");
                    let look = ["snapshot", &selector, &root, "--timeout-ms=2000"];
                    for wait in if cfg!(windows) {
                        [100, 300]
                    } else {
                        [200, 700]
                    } {
                        tokio::time::sleep(Duration::from_millis(wait)).await;
                        let now = self.desktop(&home, &look, "").await;
                        let there = now.is_ok_and(|d| {
                            rows::differs(text, &rows::box_text(&d["tree"])).is_none()
                        });
                        if there {
                            done = Ok(json!({
                                "steps": [{"mechanism":"semantic_api","outcome":"succeeded","label":"value"}],
                                "disposition": {"delivery":"delivered_verified"},
                            }));
                            break;
                        }
                    }
                }
                // A box can take only keys. They replace all that is in it, so a write that was halfway
                // done does no harm.
                #[cfg(windows)]
                if panel.is_none()
                    && refused(&done)["code"] == "ACTION_FAILED"
                    && (text.is_empty() || crate::validation::valid_text(text))
                {
                    let why = refused(&done).clone();
                    return Ok(json!({"byKeys":reference,"windowId":id,"why":why}));
                }
                done.map_err(|e| match e.downcast::<InputRefusal>() {
                    // Some fields accept keys but not a direct write: say what works instead.
                    Ok(InputRefusal(v)) if v["code"] == "ACTION_FAILED" => {
                        InputRefusal(unwritten(v, &id)).into()
                    }
                    Ok(r) => r.into(),
                    Err(e) => e,
                })?
            }
            // The pointer takes one thing to the place of another, or to its edge.
            "drag" => {
                let to = string(&r["to"]);
                ensure!(w.refs.contains(to), "Take a fresh snapshot (STALE_REF)");
                if focused(&wins, win) {
                    Box::pin(self.borrow(&wins, &id)).await?;
                } else {
                    Box::pin(self.to_front(&home, &selector, &id, &owner, &wins)).await?;
                }
                let place = string(&r["place"]);
                // The name of a file in a list can be as wide as its column. Only its letters are
                // the file.
                let file = w.files.get(reference).copied();
                ensure!(!file.is_some_and(|f| f.hidden), ICON);
                let named = |of: &str| w.files.contains_key(of);
                let letters =
                    |[x, y, wide, high]: [f64; 4]| (x + (wide / 2.).min(high * 0.8), y + high / 2.);
                let spot = |of: &str, at: [f64; 4]| match named(of) {
                    true => letters(at),
                    false => (at[0] + at[2] / 2., at[1] + at[3] / 2.),
                };
                let frame = self.frame(&home, reference).await?;
                let from = spot(reference, frame);
                let end = self.frame(&home, to).await?;
                let target = match place {
                    "" => spot(to, end),
                    "before" => (end[0] + end[2] / 2., end[1] + end[3] * 0.15),
                    _ => (end[0] + end[2] / 2., end[1] + end[3] * 0.85),
                };
                self.check()?;
                w.refs.clear();
                let whole = |(x, y): (f64, f64)| (x.round() as i64, y.round() as i64);
                let (from, target) = (whole(from), whole(target));
                let mut done = true;
                // Every one that is chosen goes along. So it is this one alone, first. When it was
                // one of several, they stay chosen until a second click cannot come any more.
                let several = w.together.contains(reference);
                let alone = several && file.is_some() && only_this(owner.0, &id, from).await?;
                if alone {
                    self.stayed(&home, reference, frame).await?;
                }
                if !alone && (file.is_some() || several) {
                    done = self.hand(&id, owner.0, from, None, "").await?;
                    let wait = if several || file.is_some_and(|f| f.chosen) {
                        700
                    } else {
                        150
                    };
                    tokio::time::sleep(Duration::from_millis(wait)).await;
                    self.check()?;
                }
                ensure!(
                    done && self.hand(&id, owner.0, from, Some(target), "").await?,
                    "Something else is in front of one of them, or it is outside the window. Nothing was moved."
                );
                json!({"ok":true})
            }
            // A long list gives only the rows on screen. Asked for by itself, it gives them all.
            "scroll" if r["to"].is_string() => {
                let to = string(&r["to"]).trim().to_lowercase();
                ensure!(
                    !to.is_empty() && to.chars().count() <= 200,
                    "Give the text to scroll to"
                );
                let root = format!("--root={reference}");
                let args = ["snapshot", &selector, &root, "--timeout-ms=8000"];
                let list = match self.desktop(&home, &args, "").await {
                    // A table with thousands of parts. A search in it has no such limit.
                    Err(e) if e.to_string().contains("TREE_TOO_LARGE") => {
                        let text = format!("--text={to}");
                        let find = [
                            "find",
                            &selector,
                            &root,
                            &text,
                            "--limit=5",
                            "--timeout-ms=20000",
                        ];
                        let found = self.desktop(&home, &find, "").await?;
                        json!({"tree":{"children":found["matches"]}})
                    }
                    list => list?,
                };
                let row = rows::with_text(&list["tree"], &to, &private)
                    .context("Nothing in this list has that text. Nothing was scrolled.")?;
                self.desktop(&home, &["scroll-to", row, "--timeout-ms=3000"], "")
                    .await?
            }
            "scroll" => {
                let dir = string(&r["direction"]);
                let n = r["amount"].as_u64().unwrap_or(3);
                ensure!(matches!(dir, "up" | "down" | "left" | "right") && (1..=30).contains(&n));
                Box::pin(pointer(vec![
                    "scroll",
                    reference,
                    "--direction",
                    dir,
                    "--amount",
                    &n.to_string(),
                    ref_timeout,
                ]))
                .await?
            }
            _ => bail!("Unsupported action"),
        };
        // The window of PowerPoint does not tell what a button or a key did to the slides.
        #[cfg(windows)]
        let d = match w.deck.take() {
            Some(old)
                if d["disposition"]["delivery"] == "delivered_unverified"
                    && deck(&id).await.is_some_and(|now| now != old) =>
            {
                let mut d = d;
                d["disposition"]["delivery"] = json!("delivered_verified");
                d["effect"] = json!("observed");
                d
            }
            _ => d,
        };
        if op == "setValue" && !crate::validation::sheet(&owner.1) {
            w.wrote = Some(reference.to_owned());
        }
        let mut out = input_result(&d, &id, reference);
        if op == "control" {
            out["action"] = r["action"].clone();
        }
        // What shift and the arrows selected, or "select all", cannot be seen in any list.
        let key = string(&r["key"]);
        if op == "press"
            && (matches!(key, "cmd+a" | "ctrl+a")
                || key.contains("shift+")
                    && key.rsplit('+').next().is_some_and(|k| {
                        matches!(k, "left" | "right" | "up" | "down" | "home" | "end")
                    }))
        {
            tokio::time::sleep(Duration::from_millis(80)).await;
            // Not what is selected in another window: the person can have gone there just now.
            let at = (owner.0 as u32, window_number(&id).unwrap_or(0));
            let read = move || {
                let here = cfg!(test) || system::keyboard_target(at.0, at.1);
                here.then(system::selection).flatten()
            };
            let mut chosen = system::ask(behind, read).await?;
            // A window that only just came to the front can miss it. Twice does no harm.
            if !cfg!(test) && matches!(key, "cmd+a" | "ctrl+a") && chosen.as_deref() == Some("") {
                self.check()?;
                if behind == 0 {
                    let _ = self.desktop(&home, &["press", key, &selector], "").await;
                } else {
                    let key = key.to_owned();
                    system::ask(behind, move || system::real_key(behind, 0, &key)).await?;
                }
                tokio::time::sleep(Duration::from_millis(150)).await;
                chosen = system::ask(behind, read).await?;
            }
            if let Some(text) = chosen {
                out["selected"] = json!(text);
            }
        }
        // Nor can the place of the cursor in a text.
        #[cfg(target_os = "macos")]
        if op == "press" && !cfg!(test) && !key.contains("shift+") {
            let last = key.rsplit('+').next().unwrap_or_default();
            let moves = ["left", "right", "up", "down", "home", "end"].contains(&last)
                || matches!(key, "pageup" | "pagedown");
            if moves {
                tokio::time::sleep(Duration::from_millis(60)).await;
                let at = (owner.0 as u32, window_number(&id).unwrap_or(0));
                let read = move || {
                    system::keyboard_target(at.0, at.1)
                        .then(system::cursor_line)
                        .flatten()
                };
                if let Some((n, of, text)) = system::ask(behind, read).await? {
                    out["line"] = json!({"n":n,"of":of,"text":text});
                }
            }
        }
        Ok(out)
    }
    pub async fn run(&self, r: &V) -> Result<V> {
        self.check()?;
        crate::startup::in_use();
        // One window that the agent opened, before its task is done. A Zoop that does not know this
        // refuses it: one that closed everything instead would be worse.
        let close;
        let r = match r["op"] == "window" && r["action"] == "close" {
            true => {
                let mut one = r.clone();
                one["op"] = json!("tidy");
                one["only"] = r["windowId"].clone();
                close = one;
                &close
            }
            false => r,
        };
        let op = string(&r["op"]);
        if op == "terminal" {
            let _guard = self.terminal.try_lock().context("Terminal busy")?;
            let command = string(&r["command"]);
            validate_command(command)?;
            #[cfg(windows)]
            {
                let mut cmd = Command::new(windows::powershell()?);
                cmd.args(["-NoProfile","-NonInteractive","-NoLogo","-Command","[Console]::InputEncoding=[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false); & ([ScriptBlock]::Create([Console]::In.ReadToEnd())); if (!$?) { exit 1 }"]).env_clear().envs(environment()).current_dir(dirs::home_dir().context("No home")?);
                return self.process(cmd, command, true).await;
            }
            #[cfg(unix)]
            {
                let mut cmd = Command::new("/bin/zsh");
                cmd.args(["-f", "-s"])
                    .current_dir(dirs::home_dir().context("Home unavailable")?)
                    .env_clear()
                    .envs(command_environment(self.project.as_deref()));
                return self.process(cmd, command, true).await;
            }
        }
        if op == "shell" {
            return crate::shell::run(&self.shell, r, &self.cancel, self.project.as_deref()).await;
        }
        // It changes nothing and can take a while the first time, so nothing waits for it.
        if op == "look" {
            return self.picture(r).await;
        }
        if matches!(op, "status" | "windows" | "snapshot") {
            #[cfg_attr(windows, allow(clippy::let_and_return))]
            let seen = {
                let _reads = self.inventory.read().await;
                self.one(r).await
            };
            #[cfg(target_os = "macos")]
            if op == "snapshot"
                && !cfg!(test)
                && seen.as_ref().is_ok_and(|v| no_page(r, v))
                && self
                    .page_back(string(&r["windowId"]))
                    .await
                    .unwrap_or(false)
            {
                let _reads = self.inventory.read().await;
                return self.one(r).await;
            }
            return seen;
        }
        // A batch is one input turn. Its observations cannot share an inventory
        // with concurrent requests on either side of an action.
        let _guard = self.exclusive().await;
        crate::tidy::person();
        #[cfg(windows)]
        if op != "tidy" {
            self.which_app_first().await?;
        }
        #[cfg(target_os = "macos")]
        self.menu_away(r).await;
        // What several steps do to a window is not followed. And a new page can open in any of them, so
        // that what was typed was for the one before.
        if matches!(op, "batch" | "flow" | "launch") {
            self.way.lock().unwrap().clear();
        }
        let _front = follow::Bringing::begin(r);
        let done = match op {
            "tidy" => self.tidy(r).await,
            "flow" => self.flow(r).await,
            "batch" => self.batch(r).await,
            _ => {
                #[cfg(windows)]
                let opens = self.opens_file(r).await;
                let done = self.in_its_box(r).await;
                #[cfg(windows)]
                if let (Some(id), Ok(_)) = (opens, &done) {
                    self.which_app_now(&id).await?;
                }
                done
            }
        };
        // An agent that asks for a window in front wants it to stay there.
        if op == "window" {
            self.loan.lock().unwrap().take();
        }
        done
    }
    /// Whether the box of Windows that asks for an app is there because of an agent, and gone now.
    #[cfg(windows)]
    pub async fn which_app(&self) -> Result<bool> {
        if system::answer(windows::which_app).await?.is_none() {
            return Ok(false);
        }
        let opened = self.file.lock().unwrap().map(|at| at.elapsed());
        let theirs = crate::tidy::person().is_some_and(|p| opened.is_none_or(|o| p < o));
        ensure!(
            !theirs,
            "Windows asks the user which app should open a file, and no other window gets any keys while that box is there. Nothing was done. Ask the user to answer it, then go on."
        );
        system::answer(windows::which_app_away).await
    }
    /// Before a step: the box can have come up late.
    #[cfg(windows)]
    async fn which_app_first(&self) -> Result<()> {
        ensure!(
            !self.which_app().await?,
            "{} This step was not done.",
            windows::WHICH_APP
        );
        Ok(())
    }
    /// The window of the Explorer in which this step opens a file.
    #[cfg(windows)]
    async fn opens_file(&self, r: &V) -> Option<String> {
        if r["double"] != true && !matches!(string(&r["key"]), "return" | "enter") {
            return None;
        }
        let id = self.window_meant(r);
        let slot = {
            let all = self.windows.lock().unwrap();
            all.iter().find(|(w, _)| *w == id).map(|(_, w)| w.clone())?
        };
        let owner = slot.lock().await.owner.clone()?;
        let explorer = owner.1.eq_ignore_ascii_case("explorer.exe");
        explorer.then(|| {
            *self.file.lock().unwrap() = Some(Instant::now());
            id
        })
    }
    /// After it. The box takes a moment to come.
    #[cfg(windows)]
    async fn which_app_now(&self, id: &str) -> Result<()> {
        let before = (system::front_window(), windows::in_front());
        for _ in 0..12 {
            ensure!(!self.which_app().await?, "{}", windows::WHICH_APP);
            // What was opened is there: another window, or another folder in this one.
            let now = (system::front_window(), windows::in_front());
            if now != before || window_number(id) != Some(now.0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(())
    }
    /// One step. When the person had the front since the last one, the box that a shortcut opened for
    /// this step is opened again first.
    async fn in_its_box(&self, r: &V) -> Result<V> {
        let id = self.window_meant(r);
        let old = {
            let mut ways = self.way.lock().unwrap();
            ways.retain(|_, w| w.at.elapsed() < Duration::from_secs(120));
            ways.remove(&id)
        };
        // Any other key than these has nothing to do with a box.
        let key = string(&r["key"]);
        if string(&r["op"]) != "press"
            || cfg!(test)
            || old.is_none() && !Way::leads("explorer.exe", key)
        {
            return self.one(r).await;
        }
        let wins = self.read_list().await?;
        let win = wins.iter().find(|w| w["windowId"] == id.as_str());
        let app = win.map(|w| string(&w["app"])).unwrap_or_default();
        // Nothing more is sent when a step stops halfway, and the next try begins with the box again.
        let failed = |done: &Result<V>| done.as_ref().map_or(true, |d| d["ok"] == false);
        // It was behind all the time, and nothing closed there.
        #[cfg(target_os = "macos")]
        let kept = matches!(&*self.awake.lock().unwrap(), Some(a) if a.window == id && !system::in_front(a.pid));
        #[cfg(windows)]
        let kept = false;
        let steps = match &old {
            Some(way) if way.left || !kept && win.is_some_and(|w| w["focused"] != true) => {
                way.again(app, r)
            }
            _ => vec![],
        };
        let mut done = Ok(V::Null);
        for (n, step) in steps.iter().chain([r]).enumerate() {
            done = self.one(step).await;
            // The Explorer puts the cursor back into its list a moment after it came to the front,
            // and that closes the box again.
            if n == 0 && !steps.is_empty() && !failed(&done) && !self.box_stays().await? {
                done = self.one(step).await;
            }
            if failed(&done) {
                break;
            }
        }
        let way = match failed(&done) {
            true => old.map(|w| Way { left: true, ..w }),
            false => Way::after(old, app, r),
        };
        if let Some(way) = way {
            self.way.lock().unwrap().insert(id, way);
        }
        done
    }
    /// The cursor is in a text box, and stays there.
    async fn box_stays(&self) -> Result<bool> {
        let mut there = 0;
        for _ in 0..8 {
            let on = system::ask(self.awake(), system::focused_input).await?;
            there = if on.is_some() { there + 1 } else { 0 };
            if there == 3 {
                return Ok(true);
            }
            tokio::time::sleep(Duration::from_millis(70)).await;
        }
        Ok(false)
    }
    /// The window that a step is for. A click names only what it saw there.
    fn window_meant(&self, r: &V) -> String {
        let of = |v: &V| {
            let sid = string(v).strip_prefix('@')?.split_once(":e")?.0;
            self.scopes.lock().unwrap().get(sid).cloned()
        };
        let named = string(&r["windowId"]);
        match named {
            "" => of(&r["ref"]).unwrap_or_default(),
            id => id.to_owned(),
        }
    }
    /// One request, and after it the front goes back to the person at this computer. An action is
    /// often a few requests and a look: they share one turn in front.
    pub async fn turn(self: Arc<Self>, r: &V) -> Result<V> {
        let now = || *self.last.lock().unwrap() = Instant::now();
        now();
        let who = [&r["for"], &r["by"]].map(string).join("");
        let step = || match who.as_str() {
            "" => crate::tidy::needed(r),
            who => crate::tidy::stepped(who),
        };
        step();
        let done = self.run(r).await;
        now();
        step();
        if !matches!(string(&r["op"]), "status" | "windows" | "snapshot" | "look") {
            crate::tidy::save();
        }
        #[cfg(target_os = "macos")]
        if self.menus.lock().unwrap().values().any(|m| m.open)
            && !self.menu_waits.swap(true, Ordering::AcqRel)
        {
            let me = self.clone();
            tokio::spawn(async move {
                let long = Duration::from_secs(90);
                loop {
                    let quiet = me.last.lock().unwrap().elapsed();
                    if quiet >= long {
                        break;
                    }
                    tokio::time::sleep(long - quiet).await;
                }
                me.menu_waits.store(false, Ordering::Release);
                let _guard = me.exclusive().await;
                me.menu_away(&V::Null).await;
            });
        }
        #[cfg(target_os = "macos")]
        if self.awake() != 0 && !self.waits_to_sleep.swap(true, Ordering::AcqRel) {
            let me = self.clone();
            tokio::spawn(async move {
                me.wait_to_sleep().await;
                me.waits_to_sleep.store(false, Ordering::Release);
            });
        }
        if (self.loan.lock().unwrap().is_some() || self.tabs_wait())
            && !self.returning.swap(true, Ordering::AcqRel)
        {
            tokio::spawn(async move {
                self.wait_for_quiet().await;
                self.returning.store(false, Ordering::Release);
                let guard = self.exclusive().await;
                self.give_back().await;
                drop(guard);
                self.tabs_after().await;
                crate::tidy::save();
            });
        }
        done
    }
    async fn batch(&self, r: &V) -> Result<V> {
        let start = Instant::now();
        let steps = validate_batch(r)?;
        // Reject known invalidation before dispatching even the first step.
        // Never bind a pre-focus ref to a refreshed tree by position.
        {
            let scopes = self.scopes.lock().unwrap();
            let mut changed = HashSet::new();
            for step in steps {
                if matches!(string(&step["op"]), "window" | "press") {
                    changed.insert(string(&step["windowId"]));
                } else if let Some((sid, _)) = string(&step["ref"])
                    .strip_prefix('@')
                    .and_then(|s| s.split_once(":e"))
                {
                    ensure!(
                        !scopes
                            .get(sid)
                            .is_some_and(|id| changed.contains(id.as_str())),
                        "Focus or keyboard input invalidates this reference (STALE_REF). Nothing ran. End the batch with a fresh snapshot."
                    );
                }
            }
        }
        let mut results: Vec<V> = vec![];
        for (i, step) in steps.iter().enumerate() {
            let mut s = step.clone();
            let wait = string(&r["waitFor"]);
            if s["op"] == "snapshot" && !wait.is_empty() {
                s["query"] = json!(wait)
            }
            let read_start = Instant::now();
            if i > 0 && s["op"] == "snapshot" && steps[i - 1]["op"] == "setValue" {
                tokio::time::sleep(Duration::from_millis(65)).await;
                self.check()?;
            }
            let failure = |e: anyhow::Error, uncertain: bool| {
                let mut times: Vec<_> = results
                    .iter()
                    .map(|v| json!({"elapsedMs":v["elapsedMs"],"completedMs":v["completedMs"]}))
                    .collect();
                let end = start.elapsed().as_millis();
                times.push(json!({"elapsedMs":read_start.elapsed().as_millis(),"completedMs":end,"uncertain":uncertain}));
                anyhow!(BatchFailure {
                    message: format!(
                        "Step {} failed after {i} completed. Do not replay. {e}",
                        i + 1
                    ),
                    timing: json!({"results":times,"hostMs":end})
                })
            };
            let mut result = self.one(&s).await.map_err(|e| failure(e, false))?;
            if matches!(
                string(&result["delivery"]),
                "unknown" | "delivery_uncertain"
            ) && i + 1 < steps.len()
            {
                let why = result["error"]["message"].as_str().unwrap_or_default();
                return Err(failure(
                    anyhow!("Uncertain delivery. Check state. {why}"),
                    true,
                ));
            }
            if s["op"] == "snapshot" && !wait.is_empty() {
                for delay in [90, 240] {
                    if result["controls"].as_array().is_some_and(|a| !a.is_empty()) {
                        break;
                    }
                    if read_start.elapsed() + Duration::from_millis(delay)
                        > Duration::from_millis(1500)
                    {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(delay)).await;
                    result = self.one(&s).await.map_err(|e| failure(e, false))?
                }
            }
            result["elapsedMs"] = json!(read_start.elapsed().as_millis());
            result["completedMs"] = json!(start.elapsed().as_millis());
            results.push(result)
        }
        let mut result = json!({"ok":true,"results":results,"hostMs":start.elapsed().as_millis()});
        if r.get("waitFor").is_some() {
            result["observed"] = json!(
                results.last().unwrap()["controls"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
            )
        }
        Ok(result)
    }
}
pub fn command_environment(project: Option<&Path>) -> Vec<(String, String)> {
    let mut env: Vec<_> = environment().collect();
    #[cfg(target_os = "macos")]
    {
        let mut paths = Vec::new();
        if let Some((_, path)) = env.iter().find(|(k, _)| k == "PATH") {
            for part in path.split(':').filter(|p| p.starts_with('/')) {
                paths.push(part.to_owned());
            }
        }
        for path in [
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
            "/opt/homebrew/bin",
            "/usr/local/bin",
        ] {
            if !paths.iter().any(|s| s == path) {
                paths.push(path.to_owned());
            }
        }
        env.retain(|(k, _)| k != "PATH");
        env.push(("PATH".into(), paths.join(":")));
    }
    if let Some(path) = project {
        env.push(("ZOOP_PROJECT".into(), path.to_string_lossy().into_owned()))
    }
    env
}
/// Of a browser only its page counts: around it are its tabs, its address and the bookmarks.
async fn page_area(app: &str, pid: u64, id: &str) -> Option<[f64; 4]> {
    if !crate::validation::browser(app) {
        return None;
    }
    let wid = id[2..].parse::<usize>().ok()?;
    let find = move || crate::tidy::native::page_frame(pid as u32, wid);
    system::answer(find).await.ok()?
}
#[cfg(windows)]
fn last_of(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}
/// macOS gives no pictures of windows until Zoop has Screen Recording.
fn no_pictures() -> bool {
    #[cfg(target_os = "macos")]
    return !crate::capture::screen_access();
    #[cfg(not(target_os = "macos"))]
    false
}
fn only_page(seen: &mut V, [x, y, w, h]: [f64; 4]) {
    let n = |v: &V| v.as_f64().unwrap_or(0.);
    let (left, top) = (n(&seen["x"]), n(&seen["y"]));
    if let Some(items) = seen["items"].as_array_mut() {
        items.retain(|i| {
            let at = (
                left + n(&i["x"]) + n(&i["w"]) / 2.,
                top + n(&i["y"]) + n(&i["h"]) / 2.,
            );
            (x..=x + w).contains(&at.0) && (y..=y + h).contains(&at.1)
        });
    }
}
pub fn environment() -> impl Iterator<Item = (String, String)> {
    std::env::vars().filter(|(k, _)| {
        matches!(
            k.to_ascii_uppercase().as_str(),
            "PATH"
                | "HOME"
                | "USER"
                | "LOGNAME"
                | "LANG"
                | "TEMP"
                | "TMPDIR"
                | "TMP"
                | "SYSTEMROOT"
                | "USERPROFILE"
                | "LOCALAPPDATA"
                | "APPDATA"
                | "PROGRAMDATA"
                | "PROGRAMFILES"
                | "PROGRAMFILES(X86)"
                | "PROGRAMW6432"
                | "COMMONPROGRAMFILES"
                | "COMMONPROGRAMFILES(X86)"
                | "COMMONPROGRAMW6432"
                | "SYSTEMDRIVE"
                | "HOMEDRIVE"
                | "HOMEPATH"
                | "USERNAME"
                | "USERDOMAIN"
                | "COMPUTERNAME"
                | "ALLUSERSPROFILE"
                | "PUBLIC"
                | "PATHEXT"
                | "OS"
                | "PROCESSOR_ARCHITECTURE"
                | "NUMBER_OF_PROCESSORS"
                | "COMSPEC"
                | "WINDIR"
        )
    })
}
pub fn validate_command(s: &str) -> Result<()> {
    ensure!(
        !s.trim().is_empty()
            && s.len() <= 8000
            && !Regex::new(r"[\p{Cf}\p{Zl}\p{Zp}\p{Cc}&&[^\n\t]]")?.is_match(s),
        "Unsafe command text"
    );
    Ok(())
}
#[cfg(any(test, target_os = "macos"))]
fn quit_target<'a>(r: &'a V, wins: &[V], win: &V) -> Result<&'a str> {
    let app = string(&r["expectedApp"]);
    let id = string(&r["windowId"]);
    ensure!(
        r.as_object().is_some_and(|o| o.len() == 4)
            && r["op"] == "window"
            && r["action"] == "quit"
            && id
                .strip_prefix("w-")
                .is_some_and(|n| n.parse::<u32>().is_ok_and(|v| v > 0 && v.to_string() == n))
            && !app.trim().is_empty()
            && app.chars().count() <= 256
            && !app.chars().any(char::is_control)
            && !protected(win)
            && win["app"] == app
            && win["windowId"] == id
            && win["pid"]
                .as_u64()
                .is_some_and(|pid| pid > 1 && pid <= i32::MAX as u64)
            && wins.iter().filter(|w| w["windowId"] == id).count() == 1
            && !wins
                .iter()
                .any(|w| w["app"] == app && w["pid"] != win["pid"]),
        "Quit refused. Inspect the exact app, window ID and owner. No quit request sent."
    );
    Ok(app)
}
#[cfg(any(test, target_os = "macos"))]
fn quit_confirmed(result: &V) -> Result<bool> {
    match (
        result["exitCode"].as_i64(),
        string(&result["stdout"]).trim(),
    ) {
        (Some(0), "confirmed") => Ok(true),
        (Some(0), "pending") => Ok(false),
        (Some(2), _) => bail!(
            "Quit refused. Check the exact window, owner and Accessibility. No quit request sent."
        ),
        _ => bail!(
            "Quit unconfirmed. Check the application and possible save prompts. Never repeat automatically."
        ),
    }
}
fn focused(wins: &[V], target: &V) -> bool {
    target["focused"] == true
        && target["minimized"] != true
        && wins.iter().filter(|w| w["focused"] == true).count() == 1
}
/// Windows puts a Store app into a frame of this program. The app is missing from it while it opens,
/// and while it sleeps: Windows suspends it when it is minimized.
fn empty_frame(app: &str) -> bool {
    app.eq_ignore_ascii_case("ApplicationFrameHost.exe")
}
pub fn protected(w: &V) -> bool {
    let app = string(&w["app"]).to_lowercase();
    // System Settings names its window after the open pane. Everyday panes are usable;
    // anything else (Privacy & Security, Users, Passwords, Sharing, Login Items...) stays
    // with the owner, so an agent can never grant itself access.
    let pane = string(&w["title"]).to_lowercase().replace('\u{2011}', "-");
    if app == "system settings" && !SETTINGS_PANES.contains(&pane.as_str()) {
        return true;
    }
    matches!(
        app.trim_end_matches(".exe"),
        "securityagent"
            | "security agent"
            | "authorizationhost"
            | "credentialsuibroker"
            | "credentialuibroker"
            | "consent"
            | "logonui"
            | "windows security"
            | "keychain access"
            | "passwords"
    ) || [
        "windows security",
        "user account control",
        "enter your password",
        "authentication required",
        "sign in to your account",
        "verify your identity",
    ]
    .iter()
    .any(|n| string(&w["title"]).to_lowercase().contains(n))
}
// The Apple menu (Shut Down, Log Out, Force Quit...) and session-ending commands stay
// with the owner. Quitting an app goes through the confirmed window quit.
fn menu_paths(n: &V, path: &mut Vec<String>, out: &mut HashMap<String, Vec<String>>) {
    let name = string(&n["name"]);
    if !name.is_empty() {
        path.push(name.to_string());
    }
    if let Some(r) = n["ref_id"].as_str()
        && !name.is_empty()
    {
        out.insert(r.to_string(), path.clone());
    }
    for c in n["children"].as_array().into_iter().flatten() {
        menu_paths(c, path, out);
    }
    if !name.is_empty() {
        path.pop();
    }
}
// In the app's own menu, any item naming the app (About, Hide, Quit in every
// language: "Quit TextEdit", "TextEdit beenden") is dropped too.
/// Scrollbars have up to eight parts each, and scrolling works on what scrolls. Every window of
/// Windows has a "System" menu bar with only "System" in it.
fn drop_clutter(node: &mut V) {
    if let Some(children) = node["children"].as_array_mut() {
        let rows = children.iter().any(|c| c["role"] == "row");
        children.retain(|c| {
            let role = string(&c["role"]).to_lowercase();
            let only = c["children"].as_array().map_or(&[][..], |a| a.as_slice());
            role != "scrollbar"
                // The cells of a web table once more, by column.
                && !(role == "column" && rows)
                && !(matches!(role.as_str(), "menubar" | "menu")
                    && !string(&c["name"]).is_empty()
                    && matches!(only, [one] if one["name"] == c["name"] && one["role"] == "menuitem"))
        });
        children.iter_mut().for_each(drop_clutter);
    }
}
fn prune_menu(tree: &mut V, app: &str) {
    if let Some(items) = tree["children"].as_array_mut() {
        if let Some(own) = items.iter_mut().find(|n| n["name"] == app) {
            for menu in own["children"].as_array_mut().into_iter().flatten() {
                if let Some(entries) = menu["children"].as_array_mut() {
                    entries.retain(|e| !string(&e["name"]).contains(app));
                }
            }
        }
        items.retain(|n| {
            let name = string(&n["name"]);
            !(name == "Apple"
                || string(&n["native_id"]["value"]) == "NSAlternateQuitMenuItem"
                || [
                    "Quit",
                    "Log Out",
                    "Shut Down",
                    "Restart",
                    "Force Quit",
                    "Empty Trash",
                    "Erase",
                ]
                .iter()
                .any(|p| name.starts_with(p)))
        });
        for n in items {
            prune_menu(n, app);
        }
    }
}
const SETTINGS_PANES: &[&str] = &[
    "system settings",
    "general",
    "about",
    "storage",
    "wi-fi",
    "bluetooth",
    "network",
    "appearance",
    "displays",
    "sound",
    "focus",
    "notifications",
    "battery",
    "wallpaper",
    "screen saver",
    "desktop & dock",
    "control center",
    "menu bar",
    "keyboard",
    "trackpad",
    "mouse",
    "date & time",
    "language & region",
    "spotlight",
    "siri",
    "apple intelligence & siri",
    "printers & scanners",
    "airdrop & handoff",
];
use crate::validation::{valid_id, valid_key, validate_batch};
fn unique<'a>(wins: &'a [V], id: &str) -> Result<&'a V> {
    let mut m = wins.iter().filter(|v| v["windowId"] == id);
    let w = m.next().context("Window unavailable. List windows again and inspect the intended app. Never substitute another window.")?;
    ensure!(
        m.next().is_none(),
        "Ambiguous window ID. List windows and match app, title and PID. No input sent."
    );
    Ok(w)
}
fn clip(v: &V) -> String {
    string(v).chars().take(300).collect()
}
// Preserve the matched part of long accessible text, including non-ASCII content.
/// A cut end shows "…", so a check never takes a cut text for the whole of it.
fn excerpt(text: &str, query: &str) -> String {
    excerpt_of(text, query, 300)
}
fn excerpt_of(text: &str, query: &str, most: usize) -> String {
    let short: String = text.chars().take(most).collect();
    if short.len() == text.len() {
        return short;
    }
    if query.is_empty() || short.to_lowercase().contains(query) {
        return format!("{short}…");
    }
    let folded = text.to_lowercase();
    let Some(offset) = folded.find(query) else {
        return short;
    };
    let mut bytes = 0;
    let start = text
        .chars()
        .take_while(|c| {
            bytes += c.to_lowercase().map(char::len_utf8).sum::<usize>();
            bytes <= offset
        })
        .count()
        .saturating_sub(45);
    let part: String = text.chars().skip(start).take(most).collect();
    let end = if start + part.chars().count() < text.chars().count() {
        "…"
    } else {
        ""
    };
    if start > 0 {
        format!("…{part}{end}")
    } else {
        format!("{part}{end}")
    }
}
fn duplicate_refs(tree: &V) -> HashSet<&str> {
    let mut seen = HashSet::new();
    let mut repeated = HashSet::new();
    let mut nodes = vec![tree];
    while let Some(node) = nodes.pop() {
        if let Some(id) = node["ref_id"].as_str()
            && !seen.insert(id)
        {
            repeated.insert(id);
        }
        if let Some(children) = node["children"].as_array() {
            nodes.extend(children)
        }
    }
    repeated
}
#[test]
fn duplicated_targets() {
    let data = json!({"children":[{"ref_id":"@abc:e1"},{"ref_id":"@abc:e2","children":[{"ref_id":"@abc:e1"}]}]});
    assert_eq!(duplicate_refs(&data), HashSet::from(["@abc:e1"]));
}
struct ReadFilter<'a> {
    query: &'a str,
    role: &'a str,
    interactive: bool,
    /// Say of each control how many of the next ones are inside it. Such a read is for the plain
    /// tools: they show a page at a time, so it may be long, and they have no use for `actions`.
    nested: bool,
}
impl ReadFilter<'_> {
    fn most(&self) -> usize {
        if self.nested { 4000 } else { 600 }
    }
}
#[cfg(test)]
fn flatten(
    n: &V,
    depth: u32,
    out: &mut Vec<V>,
    refs: &mut HashSet<String>,
    sid: &str,
    query: &str,
) -> bool {
    flatten_filtered(
        n,
        depth,
        out,
        refs,
        sid,
        &ReadFilter {
            query,
            role: "",
            interactive: false,
            nested: false,
        },
    )
}
/// A password, code or other private part of a window.
fn private(n: &V) -> bool {
    let role = clip(&n["role"]);
    let input = role.to_ascii_lowercase().replace([' ', '_', '-'], "");
    let private_label = matches!(
        input.trim_start_matches("ax"),
        "textfield" | "edit" | "textbox" | "input"
    ) && private_search(string(&n["name"]));
    [
        "protected",
        "is_protected",
        "is_secure",
        "is_password",
        "isPassword",
    ]
    .iter()
    .any(|k| n[*k] == true)
        || ["password", "secure", "protected"].iter().any(|k| {
            format!("{}{}{}{}", role, n["subrole"], n["sub_role"], n["states"])
                .to_lowercase()
                .contains(k)
        })
        || private_label
}
/// What Numbers says about a cell, around the text that is in it.
fn cell_text(name: &str) -> &str {
    let mut s = name.strip_prefix("Is Editing").unwrap_or(name);
    for kind in ["Formula result", "Row header cell", "Column header cell"] {
        s = s.strip_suffix(kind).unwrap_or(s).trim_end_matches(", ");
    }
    s.trim_start_matches(", ")
}
/// These words are what is at this place of the screen.
async fn reads(pid: u32, (x, y): (i64, i64), words: &str) -> Result<bool> {
    // A browser answers with a guess, and has the right answer a moment later.
    let there = system::answer(move || {
        let _ = crate::tidy::native::text_at(pid, x, y);
        std::thread::sleep(Duration::from_millis(100));
        crate::tidy::native::text_at(pid, x, y)
    });
    Ok(there.await?.is_some_and(|t| crate::words::same(&t, words)))
}
const PART: &str = "Nothing was typed.";
/// Stands for what was too deep in a window to read.
const DEEPER: &str = "deeper";
/// These say where the rest is, so they count also without a name: what a sheet covers waits behind
/// it, and a page without a title is a page.
fn places(role: &str) -> bool {
    ["sheet", "dialog", "webarea", "document"].contains(&role.to_lowercase().as_str())
}
/// A button that is switched off and says nothing: hidden parts of a toolbar, often many of them.
fn nothing_to_it(c: &V) -> bool {
    matches!(string(&c["role"]), "button" | "menubutton" | "switch")
        && ["name", "value", "description", "row", "cell"]
            .iter()
            .all(|k| string(&c[*k]).trim().is_empty())
        && c["states"]
            .as_array()
            .is_some_and(|s| s.iter().any(|s| s == "disabled"))
}
#[test]
fn a_nameless_button_that_is_off_is_left_out() {
    let off = |c: V| {
        let mut c = c;
        c["states"] = json!(["disabled", "collapsed"]);
        c
    };
    assert!(nothing_to_it(&off(
        json!({"role":"menubutton","ref":"@s1:e1"})
    )));
    assert!(!nothing_to_it(
        &json!({"role":"menubutton","ref":"@s1:e1","states":["collapsed"]})
    ));
    assert!(!nothing_to_it(&off(
        json!({"role":"button","name":"Forward"})
    )));
    assert!(!nothing_to_it(&off(json!({"role":"button","row":"Ben"}))));
    assert!(!nothing_to_it(&off(json!({"role":"textfield"}))));
}
fn flatten_filtered(
    n: &V,
    depth: u32,
    out: &mut Vec<V>,
    refs: &mut HashSet<String>,
    sid: &str,
    filter: &ReadFilter<'_>,
) -> bool {
    let query = filter.query;
    // Numbers has a list of templates that is in itself. What is this deep was not read.
    if depth > 62 {
        out.push(json!({"depth":depth,"role":DEEPER}));
        return false;
    }
    let role = clip(&n["role"]);
    if private(n) {
        if query.is_empty()
            && filter.role.is_empty()
            && !filter.interactive
            && out.len() < filter.most()
        {
            out.push(json!({"depth":depth,"role":"protected","name":"Owner input required"}));
        }
        return true;
    }
    let before = out.len();
    if out.len() < filter.most()
        && rows::role_fits(&role, filter.role)
        && (!filter.interactive || n["ref_id"].is_string())
    {
        let mut c = json!({"depth":depth,"role":role});
        // What a document, a letter or a page says is there to be read, in pages where it is long.
        let words = ["text", "heading", "document"];
        let most = match (words.iter().any(|w| role.contains(w)), filter.nested) {
            (true, true) => 40_000,
            (true, false) => 2_000,
            _ => 300,
        };
        for k in ["name", "value", "description"] {
            if !string(&n[k]).is_empty() {
                c[k] = json!(excerpt_of(string(&n[k]), query, most))
            }
        }
        // A spreadsheet cell's grid address (B7): cells are otherwise unnamed twins.
        if n["native_id"]["kind"] == "grid_cell" {
            c["cell"] = json!(clip(&n["native_id"]["value"]));
            match cell_text(string(&n["name"])) {
                "" => drop(c.as_object_mut().and_then(|c| c.remove("name"))),
                name => c["name"] = json!(excerpt(name, query)),
            }
        } else if n["in_cell"].is_string() {
            c["cell"] = n["in_cell"].clone();
        }
        let rf = string(&n["ref_id"]);
        if !sid.is_empty()
            && rf.strip_prefix(&format!("@{sid}:e")).is_some_and(|s| {
                (1..=7).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
            })
        {
            c["ref"] = json!(rf)
        }
        if (!filter.interactive || c.get("ref").is_some())
            && (["ref", "name", "value"].iter().any(|k| c.get(k).is_some())
                || filter.nested && places(&role) && query.is_empty())
            && ["name", "value", "description", "cell"]
                .iter()
                .any(|k| string(&c[k]).to_lowercase().contains(query))
        {
            if c.get("ref").is_some() {
                refs.insert(rf.into());
            }
            for (key, to) in [("states", "states"), ("available_actions", "actions")] {
                if let Some(a) = n[key]
                    .as_array()
                    .filter(|_| !filter.nested || to == "states")
                {
                    c[to] = json!(a.iter().take(12).map(clip).collect::<Vec<_>>())
                }
            }
            out.push(c)
        }
    }
    let listed = out.len() > before;
    let mut owner_input = false;
    if let Some(children) = n["children"].as_array() {
        let after = out.len();
        for child in children {
            // The Mac says of a tab that it is one of several round buttons.
            let tab = (role == "tablist" && child["role"] == "radiobutton").then(|| {
                let mut tab = child.clone();
                tab["role"] = json!("tab");
                tab
            });
            let child = tab.as_ref().unwrap_or(child);
            owner_input |= flatten_filtered(child, depth + 1, out, refs, sid, filter);
        }
        if filter.nested && listed && out.len() > after {
            out[after - 1]["inside"] = json!(out.len() - after);
        }
    }
    owner_input
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cells_show_their_grid_address() {
        let tree = json!({"role":"table","children":[
            {"role":"cell","name":"Row header cell","ref_id":"@snap:e1","native_id":{"kind":"grid_cell","value":"A2"}},
            {"role":"cell","name":"","value":"Tokyo","ref_id":"@snap:e2","native_id":{"kind":"grid_cell","value":"B2"}}]});
        let (mut out, mut refs) = (vec![], HashSet::new());
        let filter = ReadFilter {
            query: "b2",
            role: "",
            interactive: false,
            nested: false,
        };
        flatten_filtered(&tree, 0, &mut out, &mut refs, "snap", &filter);
        assert_eq!(out.len(), 1);
        assert_eq!(
            (out[0]["cell"].clone(), out[0]["ref"].clone()),
            (json!("B2"), json!("@snap:e2"))
        );
    }
    #[test]
    fn a_page_without_a_title_is_a_page() {
        for role in ["webarea", "WebArea", "document", "sheet"] {
            let tree = json!({"role":"window","name":"T","children":[
                {"role":role,"children":[{"role":"textfield","name":"Nights","ref_id":"@snap:e1"}]}]});
            let (mut out, mut refs) = (vec![], HashSet::new());
            let mut filter = ReadFilter {
                query: "",
                role: "",
                interactive: false,
                nested: true,
            };
            flatten_filtered(&tree, 0, &mut out, &mut refs, "snap", &filter);
            assert_eq!((out.len(), &out[1]["role"]), (3, &json!(role)));
            assert_eq!(out[1]["inside"], 1);
            // The full list for big agents only has what has something to say.
            filter.nested = false;
            out.clear();
            flatten_filtered(&tree, 0, &mut out, &mut refs, "snap", &filter);
            assert_eq!(out.len(), 2);
        }
    }
    #[test]
    fn a_cell_is_called_by_what_is_in_it() {
        for (said, text) in [
            ("Item, Column header cell, Row header cell", "Item"),
            ("Is Editing, Column header cell", ""),
            ("173, Formula result", "173"),
            ("Tent, red, Row header cell", "Tent, red"),
            ("Row header cell", ""),
            ("120", "120"),
        ] {
            assert_eq!(cell_text(said), text);
        }
    }
    #[test]
    fn clutter_is_left_out() {
        let mut tree = json!({"role":"window","children":[
            {"role":"menubar","name":"System","children":[{"role":"menuitem","name":"System","ref_id":"@s:e4"}]},
            {"role":"menubar","name":"Application","children":[{"role":"menuitem","name":"File","ref_id":"@s:e5"}]},
            {"role":"list","ref_id":"@s:e1","children":[{"role":"ScrollBar","children":[{"role":"button","name":"Page down","ref_id":"@s:e2"}]},
                {"role":"option","name":"a.txt","ref_id":"@s:e3"}]}]});
        drop_clutter(&mut tree);
        let left = tree.to_string();
        assert!(left.contains("a.txt") && left.contains("File"), "{left}");
        assert!(
            !left.contains("Page down") && !left.contains("System"),
            "{left}"
        );
    }
    #[test]
    fn a_read_can_say_what_is_inside_what() {
        let tree = json!({"role":"window","name":"W","children":[
            {"role":"button","name":"Seven","children":[{"role":"group","children":[{"role":"statictext","name":"7"}]}]},
            {"role":"group","children":[{"role":"statictext","name":"next"}]}]});
        for nested in [true, false] {
            let filter = ReadFilter {
                query: "",
                role: "",
                interactive: false,
                nested,
            };
            let mut out = vec![];
            flatten_filtered(&tree, 0, &mut out, &mut HashSet::new(), "s", &filter);
            let inside: Vec<_> = out.iter().map(|c| c["inside"].as_u64()).collect();
            let want = [Some(3), Some(1), None, None].map(|n| n.filter(|_| nested));
            assert_eq!(inside, want);
        }
        // Row 187 of a long table is there too.
        let rows =
            |n| json!({"role":"table","children":vec![json!({"role":"cell","name":"x"}); n]});
        let count = |nested| {
            let filter = ReadFilter {
                query: "",
                role: "",
                interactive: false,
                nested,
            };
            let mut out = vec![];
            flatten_filtered(&rows(1500), 0, &mut out, &mut HashSet::new(), "s", &filter);
            out.len()
        };
        assert_eq!((count(false), count(true)), (600, 1500));
    }
    #[test]
    fn a_box_that_closed_is_opened_again() {
        let key = |k: &str| json!({"op":"press","windowId":"w-1","key":k,"for":"a"});
        let text = |t: &str| json!({"op":"press","windowId":"w-1","text":t,"for":"a"});
        for (app, k) in [
            ("chrome.exe", "ctrl+l"),
            ("explorer.exe", "ctrl+l"),
            ("Safari", "cmd+l"),
        ] {
            let way = Way::after(None, app, &key(k)).unwrap();
            // The old address is selected again, so the new one takes its place.
            let again = way.again(app, &text("example.com"));
            assert_eq!(again, [key(k)], "{app}");
            let way = Way::after(Some(way), app, &text("example.com")).unwrap();
            // The Explorer forgets what was typed, and return would open the file behind it.
            assert_eq!(
                way.again(app, &key("return")),
                [key(k), text("example.com")]
            );
            // These have nothing to do with the box, or leave it.
            assert!(way.again(app, &key("escape")).is_empty());
            assert!(way.again(app, &key(k)).is_empty());
            let mut other = text("x");
            other["windowId"] = json!("w-2");
            assert!(way.again(app, &other).is_empty());
            let named = json!({"op":"press","windowId":"w-1","text":"x","into":"@e1"});
            assert!(way.again(app, &named).is_empty());
            // It is over with return, a click or a named box.
            assert!(Way::after(Some(way), app, &key("return")).is_none());
        }
        // In an editor the same keys select one more line, or put it in the middle.
        for (app, k) in [
            ("Code.exe", "ctrl+l"),
            ("WINWORD.EXE", "ctrl+e"),
            ("Notes", "cmd+l"),
        ] {
            assert!(Way::after(None, app, &key(k)).is_none(), "{app}");
        }
        assert!(Way::after(None, "chrome.exe", &text("x")).is_none());
    }
    #[test]
    fn punctuation_shortcuts_are_keys() {
        for k in [
            "cmd+[",
            "cmd+]",
            "cmd+,",
            "cmd+shift+.",
            "ctrl+-",
            "cmd+=",
            "cmd+`",
        ] {
            assert!(valid_key(k), "{k}");
        }
        for k in ["cmd+q", "cmd+[]", "cmd+ab", "cmd+\"\"", "cmd+<"] {
            assert!(!valid_key(k), "{k}");
        }
    }
    #[test]
    fn menu_hides_system_and_quit_items() {
        let item = |n: &str, r: &str| json!({"name":n,"ref_id":r,"role":"menuitem"});
        let mut tree = json!({"children":[
            {"name":"Apple","children":[{"children":[item("Shut Down…","@s:e1")]}]},
            {"name":"TextEdit","children":[{"children":[
                item("Über TextEdit","@s:e2"), item("Einstellungen …","@s:e3"),
                item("TextEdit beenden","@s:e4"),
                {"name":"Beenden und alle Fenster schließen","ref_id":"@s:e5",
                 "native_id":{"kind":"ax_identifier","value":"NSAlternateQuitMenuItem"}}]}]},
            {"name":"File","children":[{"children":[{"name":"Move To…","ref_id":"@s:e6","children":[]}]}]}
        ]});
        prune_menu(&mut tree, "TextEdit");
        let mut paths = HashMap::new();
        menu_paths(&tree, &mut vec![], &mut paths);
        let mut refs: Vec<_> = paths.keys().cloned().collect();
        refs.sort();
        assert_eq!(refs, ["@s:e3", "@s:e6"]);
        assert_eq!(paths["@s:e6"], ["File", "Move To…"]);
    }
    #[test]
    fn settings_everyday_panes_only() {
        let w = |t: &str| json!({"app":"System Settings","title":t});
        for t in ["Wi\u{2011}Fi", "General", "Appearance", "System Settings"] {
            assert!(!protected(&w(t)), "{t}");
        }
        for t in [
            "Privacy & Security",
            "Device Control and Data Access",
            "Accessibility",
            "Users & Groups",
            "Sharing",
            "Login Items",
            "",
        ] {
            assert!(protected(&w(t)), "{t}");
        }
        assert!(protected(&json!({"app":"SecurityAgent","title":""})));
    }
    #[test]
    fn filter_before_cap_and_keep_sensitive_marker() {
        let mut nodes = vec![json!({"role":"text","name":"filler"}); 650];
        nodes.push(json!({"role":"button","name":"Continue","ref_id":"@abc:e7"}));
        nodes.push(json!({"role":"password","value":"private"}));
        let tree = json!({"children":nodes});
        let mut out = vec![];
        let mut refs = HashSet::new();
        assert!(flatten_filtered(
            &tree,
            0,
            &mut out,
            &mut refs,
            "abc",
            &ReadFilter {
                role: "button",
                query: "",
                interactive: true,
                nested: false
            }
        ));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["name"], "Continue");
        out.clear();
        assert!(flatten(&tree, 0, &mut out, &mut refs, "abc", ""));
        assert_eq!(out.len(), 600);
    }
    #[test]
    fn boundaries() {
        for op in ["shell", "batch", "terminal", "visual", "launch", "windows"] {
            assert!(validate_batch(&json!({"steps":[{"op":op},{"op":"click"}]})).is_err())
        }
        assert!(validate_batch(&json!({"steps":vec![json!({"op":"press"});13]})).is_err());
        assert!(validate_command("echo \u{202e}").is_err());
        assert!(unique(&[json!({"windowId":"w"}), json!({"windowId":"w"})], "w").is_err())
    }
    #[test]
    fn protected_fallback_lifetime() {
        let e = Engine::new("".into());
        let photo = json!({"action":"photo","windowId":"w-1"});
        for q in [
            "Password",
            "One-time code",
            "OTP",
            "verification code",
            "PIN",
            "code",
            "AXSecureTextField",
            "mfa code",
            "Enter 6-digit code",
            "SMS code",
            "Two-factor",
            "CVV",
            "API key",
            "Enter code",
            "Code:",
            "Enter the code we sent you",
            "Type the code that we just texted to +1 555",
            "Code sent to your phone",
            "Enter the code from your authenticator app",
        ] {
            assert!(private_search(q), "{q}");
        }
        for q in [
            "Code editor",
            "Postal code",
            "Promo code",
            "Country code",
            "Code of the item you want",
            "Keynote",
        ] {
            assert!(!private_search(q), "{q}");
        }
        for i in 1..=128 {
            e.fallback
                .lock()
                .unwrap()
                .observe(&format!("w-{i}"), true, false);
        }
        assert!(e.check_photo(&photo).is_err());
        assert!(e.check_photo(&json!({"action":"photo"})).is_ok());
        e.fallback.lock().unwrap().observe("w-1", false, false);
        assert!(e.check_photo(&photo).is_err());
        e.fallback.lock().unwrap().observe("w-1", false, true);
        assert!(e.check_photo(&photo).is_ok());
        for id in ["w-129", "w-130"] {
            e.fallback.lock().unwrap().observe(id, true, false);
        }
        assert!(e.check_photo(&photo).is_err());
        assert!(Engine::new("".into()).check_photo(&photo).is_ok());
    }
    #[test]
    fn normal_quit_must_be_unambiguous() {
        let win = json!({"windowId":"w-42","app":"Fixture","pid":87});
        let request =
            json!({"op":"window","action":"quit","windowId":"w-42","expectedApp":"Fixture"});
        assert_eq!(
            quit_target(&request, std::slice::from_ref(&win), &win).unwrap(),
            "Fixture"
        );
        for (key, value) in [
            ("force", json!(false)),
            ("windowId", json!("w-43")),
            ("expectedApp", json!("fixture")),
        ] {
            let mut invalid = request.clone();
            invalid[key] = value;
            assert!(quit_target(&invalid, std::slice::from_ref(&win), &win).is_err());
        }
        assert!(
            quit_target(
                &request,
                &[
                    win.clone(),
                    json!({"app":"Fixture","pid":88,"windowId":"w-43"})
                ],
                &win
            )
            .is_err()
        );
        assert!(validate_batch(&json!({"steps":[request]})).is_err());
        for (state, confirmed) in [("pending", false), ("confirmed", true)] {
            assert_eq!(
                quit_confirmed(&json!({"exitCode":0,"stdout":state})).unwrap(),
                confirmed
            );
        }
        assert!(quit_confirmed(&json!({"exitCode":1,"stdout":"confirmed"})).is_err());
    }
    #[test]
    fn explicit_project_only() {
        assert!(
            !command_environment(None)
                .iter()
                .any(|(k, _)| k == "ZOOP_PROJECT")
        );
        let path = Path::new("/fixture/Space Here");
        let vars = command_environment(Some(path));
        assert!(
            vars.iter()
                .any(|(k, v)| k == "ZOOP_PROJECT" && v == "/fixture/Space Here")
        );
        #[cfg(target_os = "macos")]
        assert!(vars.iter().any(|(k, v)| k == "PATH"
            && v.split(':').all(|p| p.starts_with('/'))
            && v.contains("/opt/homebrew/bin")));
    }
    #[tokio::test]
    async fn stale_shell_id_never_reopens() {
        let e = Engine::new("".into());
        let err = e
            .run(&json!({"op":"shell","action":"line","id":"expired","line":"echo fixture"}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("Do not replay"));
        assert!(e.shell.lock().unwrap().is_empty());
    }
    #[test]
    fn query_in_long_text() {
        let text = "😀".repeat(999) + "Find me";
        assert!(!excerpt(&text, "").contains("Find me"));
        assert!(excerpt(&text, "").ends_with('…'));
        assert!(excerpt(&text, "find me").ends_with("Find me"));
        assert!(excerpt(&("Find me".to_owned() + &"x".repeat(400)), "find me").ends_with('…'));
        assert_eq!(excerpt("short", ""), "short");
    }
    #[test]
    fn privacy() {
        let mut out = vec![];
        let mut refs = HashSet::new();
        flatten(
            &json!({"children":[{"role":"SecureTextField","value":"hidden","ref_id":"@abc:e1"},{"name":"public","ref_id":"@abc:e2"}]}),
            0,
            &mut out,
            &mut refs,
            "abc",
            "",
        );
        assert_eq!(out.len(), 2);
        assert_eq!(
            out[0],
            json!({"depth":1,"role":"protected","name":"Owner input required"})
        );
        assert_eq!(refs, HashSet::from(["@abc:e2".into()]));
        for label in [
            "One-time code",
            "Password",
            "Verification code",
            "Passphrase",
        ] {
            let node = json!({"role":"AXTextField","name":label,"value":"secret","ref_id":"@abc:e3","children":[{"name":"secret","ref_id":"@abc:e4"}]});
            for query in ["", "secret", "code"] {
                let (mut out, mut refs) = (vec![], HashSet::new());
                assert!(flatten(&node, 0, &mut out, &mut refs, "abc", query));
                assert_eq!(out.len(), usize::from(query.is_empty()));
                assert!(!json!(out).to_string().contains("secret") && refs.is_empty());
            }
        }
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_running() {
        let e = Engine::new("".into());
        let r = json!({"op":"terminal","command":"sleep 30"});
        let f = async {
            tokio::time::sleep(Duration::from_millis(60)).await;
            e.revoke()
        };
        let (result, _) = tokio::join!(e.run(&r), f);
        assert!(result.is_err());
        assert!(e.run(&r).await.is_err())
    }
}

#[cfg(unix)]
#[tokio::test]
async fn project_reaches_only_new_session_processes() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("fixture project");
    fs::create_dir(&path)?;
    let mut e = Engine::new("".into());
    e.project = Some(path.clone());
    let line = r#"printf '%s' "$ZOOP_PROJECT""#;
    let once = e.run(&json!({"op":"terminal","command":line})).await?;
    assert_eq!(once["stdout"], path.to_str().unwrap());
    let shell = e
        .run(&json!({"op":"shell","action":"open","waitMs":20}))
        .await?;
    assert_eq!(shell["idleTimeoutMs"], 300000);
    let result = e
        .run(&json!({"op":"shell","action":"line","id":shell["id"],"line":line,"waitMs":300}))
        .await?;
    assert!(string(&result["output"]).contains(path.to_str().unwrap()));
    e.revoke();
    assert!(e.shell.lock().unwrap().is_empty());
    let next = Engine::new("".into());
    let clean = next.run(&json!({"op":"terminal","command":line})).await?;
    assert_eq!(clean["stdout"], "");
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn shell_backpressure() -> Result<()> {
    let engine = Engine::new("".into());
    let s = engine
        .run(&json!({"op":"shell","action":"open","waitMs":10}))
        .await?;
    let id = &s["id"];
    engine
        .run(&json!({"op":"shell","action":"line","id":id,"line":"sleep 20","waitMs":30}))
        .await?;
    let line = "x".repeat(3900);
    for _ in 0..10 {
        if engine
            .run(&json!({"op":"shell","action":"line","id":id,"line":line,"waitMs":0}))
            .await
            .is_err()
        {
            break;
        }
    }
    let t = Instant::now();
    engine.revoke();
    ensure!(t.elapsed() < Duration::from_secs(2));
    ensure!(engine.check().is_err());
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn huge_window_is_searched_not_read_whole() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let script = root.path().join("desktop");
    fs::write(
        &script,
        r#"#!/bin/sh
case "$1" in
list-windows) echo '{"ok":true,"data":[{"id":"w-1","app_name":"Fixture","pid":987654,"state":{"is_focused":true}}]}' ;;
snapshot) echo '{"ok":false,"error":{"code":"TREE_TOO_LARGE","message":"RefMap serialized to 1922057 bytes"}}' ;;
find)
  case "$*" in *--window-id=w-1*--text=Elevation*--role=statictext*) ;;
    *--text=Elevation*) echo '{"ok":false,"error":{"code":"TIMEOUT","details":{"kind":"locator_incomplete"}}}'; exit 0 ;;
    *) exit 1 ;; esac
  echo '{"ok":true,"data":{"snapshot_id":"snapF","total_matches":1,"matches":[{"role":"statictext","name":"Elevation 8,848.86 m","ref_id":"@snapF:e7"}]}}' ;;
*) exit 1 ;;
esac
"#,
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    let e = Engine::new(script);
    let found = e
        .run(&json!({"op":"snapshot","windowId":"w-1","query":"Elevation"}))
        .await?;
    assert_eq!(found["controls"][0]["ref"], "@snapF:e7");
    assert_eq!(found["complete"], false);
    assert!(string(&found["next"]).contains("plain text"));
    let whole = e.run(&json!({"op":"snapshot","windowId":"w-1"})).await;
    assert!(format!("{:#}", whole.unwrap_err()).contains("--query"));
    Ok(())
}

#[test]
fn a_file_saved_as_another_one_is_not_what_its_window_shows() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("plan.txt");
    fs::write(&file, "one")?;
    let path = file.to_str().context("Path")?;
    let mut shown = Shown::new("w-1", path);
    assert_eq!(shown.window, "w-1");
    for title in ["plan.txt", "*plan.txt", "*plan.txt"] {
        assert!(shown.still(path, title));
    }
    // Saved, and changed once more.
    let later = std::time::SystemTime::now() + Duration::from_secs(5);
    fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(later)?;
    assert!(shown.still(path, "plan.txt") && shown.still(path, "*plan.txt"));
    // Saved in another folder, with the same name.
    assert!(!shown.still(path, "plan.txt"));
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn a_list_too_long_to_read_is_searched_for_the_row() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let script = root.path().join("desktop");
    fs::write(
        &script,
        r#"#!/bin/sh
case "$1" in
list-windows) echo '{"ok":true,"data":[{"id":"w-1","app_name":"Fixture","pid":987654,"state":{"is_focused":true}}]}' ;;
snapshot)
  case "$*" in *--root=*) echo '{"ok":false,"error":{"code":"TREE_TOO_LARGE","message":"RefMap serialized to 1144350 bytes"}}'; exit 0 ;; esac
  echo '{"ok":true,"data":{"snapshot_id":"snapA","complete":true,"window":{"id":"w-1"},"tree":{"role":"table","name":"Invoices","ref_id":"@snapA:e1"}}}' ;;
find)
  case "$*" in *--root=@snapA:e1*"--text=invoice 1187"*) ;; *) exit 1 ;; esac
  echo '{"ok":true,"data":{"matches":[{"role":"statictext","name":"Invoice 1187"},{"role":"row","name":"Invoice 1187 12.00","ref_id":"@snapF:e9"}]}}' ;;
scroll-to) test "$2" = "@snapF:e9" && echo '{"ok":true,"data":{}}' ;;
*) exit 1 ;;
esac
"#,
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    let e = Engine::new(script);
    let v = e.run(&json!({"op":"snapshot","windowId":"w-1"})).await?;
    let list = string(&v["controls"][0]["ref"]);
    e.run(&json!({"op":"scroll","ref":list,"to":"Invoice 1187"}))
        .await?;
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn snapshot_scoping_and_single_delivery() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir()?;
    let script = root.path().join("desktop");
    fs::write(
        &script,
        r#"#!/bin/sh
case "$1" in
list-windows) echo '{"ok":true,"data":[{"id":"w-1","app_name":"Fixture","pid":987654,"state":{"is_focused":true}},{"id":"w-2","app_name":"Other","pid":987655},{"id":"w-3","app_name":"Fixture","title":"PopupHost","pid":987654}]}' ;;
snapshot)
  case "$2" in --window-id=w-1) n=1 ;; --window-id=w-2) n=2 ;; *) exit 1 ;; esac
  if test -e seen; then gen=B; else gen=A; fi
  touch seen
  printf '{"ok":true,"data":{"snapshot_id":"snap%s%s","complete":true,"window":{"id":"w-%s"},"tree":{"name":"Label","ref_id":"@snap%s%s:e1"}}}' "$n" "$gen" "$n" "$n" "$gen"
  ;;
check|uncheck|toggle|expand|collapse|select)
  case "$*" in *--headed*) exit 1 ;; esac
  echo '{"ok":true,"data":{"steps":[{"mechanism":"physical_synthetic","outcome":"skipped"},{"mechanism":"semantic_api","outcome":"succeeded","label":"AXValue"}],"disposition":{"delivery":"delivered_verified"}}}' ;;
right-click)
  case "$*" in
    *--headed*) echo '{"ok":true,"data":{"steps":[{"mechanism":"physical_synthetic","outcome":"succeeded","label":"PhysicalClick"}],"disposition":{"delivery":"delivered_unverified"}}}' ;;
    *) echo '{"ok":false,"error":{"code":"POLICY_DENIED","message":"cursor","details":{"effect":"focus_steal"},"disposition":{"delivery":"not_delivered","retry":"safe"}}}' ;;
  esac ;;
click)
  if test -e clicked; then exit 1; fi
  touch clicked
  echo '{"ok":true,"data":{"disposition":{"delivery":"unknown"}}}' ;;
*) exit 1 ;;
esac
"#,
    )?;
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700))?;
    let e = Engine::new(script);
    // The small window of an app's menu is not a window to work in.
    assert_eq!(e.live_windows().await?.len(), 2);
    let r1 = json!({"op":"snapshot","windowId":"w-1"});
    let r2 = json!({"op":"snapshot","windowId":"w-2"});
    let (a, b) = tokio::try_join!(e.run(&r1), e.run(&r2))?;
    assert_eq!(a["controls"][0]["ref"], "@snap1A:e1");
    assert_eq!(b["controls"][0]["ref"], "@snap2A:e1");
    e.run(&r1).await?;
    // A look issues no refs and keeps @snap1B usable (the controls below).
    let look = e
        .run(&json!({"op":"snapshot","windowId":"w-1","observe":true}))
        .await?;
    assert_eq!(look["observed"], true);
    assert!(look["snapshotId"].is_null() && look["controls"][0].get("ref").is_none());
    assert_eq!(look["controls"][0]["name"], "Label");
    assert!(
        e.run(&json!({"op":"click","ref":"@snap1A:e1"}))
            .await
            .is_err()
    );
    for action in ["check", "uncheck", "toggle", "expand", "collapse", "select"] {
        let mut req = json!({"op":"control","action":action,"ref":"@snap1B:e1"});
        if action == "select" {
            req["option"] = json!("Two words");
        }
        let res = e.run(&req).await?;
        assert_eq!(res["inputPath"], "accessibility");
        assert_eq!(res["method"], "AXValue");
    }
    let input = e
        .run(&json!({"op":"rightClick","ref":"@snap1B:e1"}))
        .await?;
    assert_eq!(input["foregroundRequested"], true);
    assert_eq!(input["inputPath"], "synthetic");
    let fixture = Engine::new(e.binary.clone());
    let r=fixture.run(&json!({"op":"flow","steps":[{"op":"waitFor","windowId":"w-1","name":"Label"},{"op":"waitFor","app":"Other","name":"Label"}]})).await?;
    assert_eq!(r["completed"], 2, "{r}");
    let batch = json!({"op":"batch","steps":[{"op":"click","ref":"@snap1B:e1"},{"op":"click","ref":"@snap2A:e1"}]});
    let err = e.run(&batch).await.unwrap_err();
    assert!(err.to_string().contains("Uncertain"));
    let timing = &err.downcast_ref::<BatchFailure>().unwrap().timing;
    assert!(timing["results"][0]["elapsedMs"].is_u64());
    assert_eq!(timing["results"][0]["uncertain"], true);
    assert!(!timing.to_string().contains("snap1B"));
    e.run(&json!({"op":"click","ref":"@snap2A:e1"})).await?;
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
#[path = "fixture.rs"]
mod fixture;

#[cfg(unix)]
#[tokio::test]
async fn independent_shells_share_revocation() -> Result<()> {
    let e = Engine::new("".into());
    let open = |lane: &str| json!({"op":"shell","action":"open","lane":lane,"waitMs":0});
    let a = e.run(&open("alpha")).await?;
    let b = e.run(&open("beta")).await?;
    assert_ne!(a["id"], b["id"]);
    e.run(&open("c")).await?;
    e.run(&open("d")).await?;
    assert!(e.run(&open("fifth")).await.is_err());
    assert!(
        e.run(&json!({"op":"shell","action":"read","id":a["id"],"lane":"beta"}))
            .await
            .is_err()
    );
    let line = |lane: &str, id: &V, cmd: &str| json!({"op":"shell","action":"line","id":id,"lane":lane,"line":cmd,"waitMs":250});
    let one = line("alpha", &a["id"], "export ZOOP_COLOR=amber");
    let two = line("beta", &b["id"], "export ZOOP_COLOR=teal");
    let (l, r) = tokio::join!(e.run(&one), e.run(&two));
    l?;
    r?;
    let read = "echo color-$ZOOP_COLOR";
    let one = line("alpha", &a["id"], read);
    let two = line("beta", &b["id"], read);
    let (l, r) = tokio::join!(e.run(&one), e.run(&two));
    assert!(string(&l?["output"]).contains("color-amber"));
    assert!(string(&r?["output"]).contains("color-teal"));
    let pending = json!({"op":"shell","action":"read","lane":"alpha","id":a["id"],"waitMs":5000});
    let (work, ()) = tokio::join!(e.run(&pending), async {
        tokio::time::sleep(Duration::from_millis(10)).await;
        e.revoke();
    });
    assert!(work.is_err());
    assert!(e.shell.lock().unwrap().is_empty());
    Ok(())
}

#[test]
fn uncertain_input_cannot_retry() {
    let mut e = json!({"code":"POLICY_DENIED","details":{"effect":"focus_steal"},"disposition":{"delivery":"unknown","retry":"safe"}});
    assert!(!foreground_needed(&e, "right-click"));
    e["disposition"]["delivery"] = json!("not_delivered");
    e["disposition"]["retry"] = json!("unsafe");
    assert!(!foreground_needed(&e, "right-click"));
    e["disposition"]["retry"] = json!("safe");
    e["code"] = json!("PERM_DENIED");
    assert!(!foreground_needed(&e, "right-click"));
    assert!(!crate::validation::valid_control(
        &json!({"action":"select","option":"--headed"})
    ));
}
#[test]
fn a_window_that_came_up_while_two_agents_worked() {
    let mut a = Arrivals::default();
    let act = |who: &str, pid| Act {
        who: who.into(),
        pid,
        from: Instant::now(),
        to: None,
    };
    a.acts = vec![act("a", 7), act("b", 7), act("c", 8)];
    a.look(["w-1"].into_iter(), |_| None);
    a.look(["w-1", "w-2"].into_iter(), |_| None);
    assert!(a.of_two("a", "w-2", 7) && a.of_two("b", "w-2", 7));
    assert!(!a.of_two("c", "w-2", 8) && !a.of_two("a", "w-1", 7));
    a.acts.remove(1);
    assert!(!a.of_two("a", "w-2", 7));
}
#[test]
fn windows_that_came_up_by_themselves() {
    let mut a = Arrivals::default();
    a.look(["w-1"].into_iter(), |_| None);
    assert!(a.theirs.is_empty());
    a.look(["w-1", "w-2"].into_iter(), |_| None);
    assert!(a.theirs.contains("w-2"));
    a.steps = 1;
    a.look(["w-1", "w-2", "w-3"].into_iter(), |_| None);
    a.waited = true;
    a.look(["w-1", "w-2", "w-3", "w-5"].into_iter(), |_| None);
    assert!(a.theirs.contains("w-5"));
    a.waited = false;
    a.steps = 0;
    a.ended = Some(Instant::now());
    a.look(["w-2", "w-3", "w-4"].into_iter(), |_| None);
    assert_eq!(a.theirs, HashSet::from(["w-2".to_owned()]));
    // Eight seconds after the step the window of the app that it started is there, and one of an app
    // that was open before.
    let ago = |s| Instant::now().checked_sub(Duration::from_secs(s));
    (a.began, a.ended) = (ago(9), ago(8));
    let age = |id: &str| Some(Duration::from_secs(if id == "w-6" { 7 } else { 60 }));
    let alone = crate::tidy::person().is_none_or(|p| p > Duration::from_secs(9));
    a.look(["w-4", "w-6", "w-7"].into_iter(), age);
    assert!(a.theirs.contains("w-7") && (!alone || !a.theirs.contains("w-6")));
}
#[cfg(unix)]
#[test]
fn helper_home_is_private() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let home = private_home()?;
    assert_eq!(home.path().metadata()?.permissions().mode() & 0o777, 0o700);
    Ok(())
}
