//! Working next to the person at this computer. The front of the screen is theirs: a step that
//! needs it waits until they pause, and gives it back. And what an agent opened, it can close.
use crate::engine::{Engine, protected};
use crate::*;
use std::{
    collections::HashSet,
    sync::LazyLock,
    time::{Duration, Instant},
};

/// Long enough to be sure that they are not in the middle of a word.
const PAUSE: Duration = Duration::from_millis(1000);
/// They are at work here, and want their window back. Who reads a page moves it now and then.
const AT_WORK: Duration = Duration::from_secs(120);

/// When the person used the keyboard or mouse last, and when Zoop did. The computer only tells of
/// the last time, whoever it was.
#[derive(Default)]
struct Hands {
    person: Option<Instant>,
    /// What came last, which is known to be the person's or not.
    seen: Option<Instant>,
    /// When Zoop did something, the last few times. Without an end it is still doing it: several
    /// agents can at the same moment.
    ours: Vec<(Instant, Option<Instant>)>,
}
static HANDS: Mutex<Hands> = Mutex::new(Hands {
    person: None,
    seen: None,
    ours: vec![],
});
const SAME: Duration = Duration::from_millis(20);
impl Hands {
    fn own(&self, at: Instant) -> bool {
        self.ours.iter().any(|(from, to)| {
            at + SAME >= *from && to.is_none_or(|to| at <= to + Duration::from_millis(250))
        })
    }
}
fn person_at(h: &mut Hands, last: Option<Instant>) -> Option<Instant> {
    if let Some(at) = last
        && h.seen.is_none_or(|seen| at > seen + SAME)
    {
        let own = h.own(at);
        h.seen = last;
        if !own {
            h.person = last;
        }
    }
    h.person
}
/// macOS 27 tells of a key or a click only every half a second, and dates it up to that much too
/// early. It knows exactly when something was `touched`, but that can be a mouse that only moved.
#[cfg(target_os = "macos")]
const TOLD: f64 = 0.51;
#[cfg(target_os = "macos")]
fn exactly(told: f64, touched: f64) -> f64 {
    match (0.0..told).contains(&touched) && told - touched <= 2.0 * TOLD {
        true => touched,
        false => told,
    }
}
#[cfg(target_os = "macos")]
#[test]
fn a_click_is_dated_to_when_it_was() {
    assert_eq!(exactly(0.504, 0.003), 0.003);
    assert_eq!(exactly(0.9, 0.05), 0.05); // Somebody types: the next key is not told yet.
    assert_eq!(exactly(60.0, 0.1), 60.0); // Only the mouse moved.
    assert_eq!(exactly(60.0, 60.0), 60.0);
    assert_eq!(exactly(3.0, -1.0), 3.0); // It is not known here.
}
/// Something was touched just now, and nobody can say yet what it was.
#[cfg(target_os = "macos")]
fn unclear() -> bool {
    let ago = native::touched();
    (0.0..TOLD).contains(&ago)
        && Instant::now()
            .checked_sub(Duration::from_secs_f64(ago))
            .is_some_and(|at| !HANDS.lock().unwrap().own(at))
}
/// How long ago the person used the keyboard or mouse. None when they did not so far.
pub fn person() -> Option<Duration> {
    let last = Instant::now().checked_sub(native::idle());
    let mut h = HANDS.lock().unwrap();
    person_at(&mut h, last).map(|at| at.elapsed())
}
/// What is typed or clicked while this lives is Zoop's own.
pub struct Own(Instant, Option<Instant>);
impl Own {
    /// Nothing was typed or clicked after all: what came meanwhile was the person.
    pub fn quiet(self) {
        let mut h = HANDS.lock().unwrap();
        h.ours.retain(|(from, _)| *from != self.0);
        if h.ours
            .iter()
            .all(|(_, to)| to.is_some_and(|to| to < self.0))
        {
            h.seen = self.1;
        }
        drop(h);
        std::mem::forget(self);
    }
    pub fn new() -> Self {
        person();
        let from = Instant::now();
        let mut h = HANDS.lock().unwrap();
        // What came before was looked at just now.
        let old = |to: Instant| from.duration_since(to) > Duration::from_secs(5);
        h.ours.retain(|(_, to)| !to.is_some_and(old));
        h.ours.push((from, None));
        Self(from, h.seen)
    }
}
impl Drop for Own {
    fn drop(&mut self) {
        let mut h = HANDS.lock().unwrap();
        if let Some(own) = h
            .ours
            .iter_mut()
            .find(|(f, to)| *f == self.0 && to.is_none())
        {
            own.1 = Some(Instant::now());
        }
    }
}
/// What became of an address that was written into the bar of a browser.
#[derive(Clone, Copy, PartialEq)]
pub enum Went {
    #[cfg(target_os = "macos")]
    There,
    /// It is in the bar, and takes return.
    Written,
    Not,
}
/// A page may only ask something in the window of its browser that was used last.
pub enum Lead {
    /// This one is that.
    Is,
    /// This one is that now, instead of the other one.
    Was(usize),
    /// This one is not: somebody works in another one.
    Not,
}
/// Somebody is using this computer: with their hands, or watching something that fills the screen.
pub fn at_work() -> bool {
    person().is_some_and(|t| t < AT_WORK) || native::full_screen()
}

/// The person went to this app since then, which gets keys of an agent behind theirs. What is typed
/// there now would go where they put the cursor.
#[cfg(target_os = "macos")]
pub fn person_in(behind: u32, since: Instant) -> bool {
    behind != 0
        && crate::system::in_front(behind)
        && (native::went(since) || person().is_some_and(|p| p < since.elapsed()))
}
/// While an agent opens something, its app may put itself in front. The person has their window
/// back before they notice, and what they type goes on arriving there.
pub struct Hold {
    state: std::sync::Arc<std::sync::atomic::AtomicU8>,
    watch: Option<std::thread::JoinHandle<()>>,
}
impl Hold {
    const ON: u8 = 0;
    /// One look more, and then no longer.
    const LAST: u8 = 1;
    const OFF: u8 = 2;
    /// `look` gives the front back when it was taken. False: the person went elsewhere themselves.
    fn watch(mut look: impl FnMut(bool) -> bool + Send + 'static) -> Self {
        use std::sync::atomic::{AtomicU8, Ordering};
        let state = std::sync::Arc::new(AtomicU8::new(Self::ON));
        let now = state.clone();
        let watch = std::thread::spawn(move || {
            let since = Instant::now();
            while since.elapsed() < Duration::from_secs(30) {
                let now = now.load(Ordering::Acquire);
                if now == Self::OFF || !look(now == Self::LAST) || now == Self::LAST {
                    return;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
        });
        Self {
            state,
            watch: Some(watch),
        }
    }
    /// Not any more when the person went to another window themselves.
    pub fn watches(&self) -> bool {
        self.watch.as_ref().is_some_and(|w| !w.is_finished())
    }
    /// What was opened is there. The person's window is on top when this returns.
    pub async fn settle(mut self) {
        self.state
            .store(Self::LAST, std::sync::atomic::Ordering::Release);
        if let Some(watch) = self.watch.take() {
            let _ = tokio::task::spawn_blocking(move || watch.join()).await;
        }
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        self.state
            .store(Self::OFF, std::sync::atomic::Ordering::Release);
    }
}
#[cfg(target_os = "macos")]
impl Hold {
    pub fn new(wins: &[V], app: &str) -> Option<Self> {
        let theirs = wins.iter().find(|w| w["focused"] == true)?;
        let (pid, wid) = (pid_of(theirs), number(string(&theirs["windowId"])));
        let (name, app) = (app.to_owned(), std::ffi::CString::new(app).ok()?);
        if cfg!(test) || pid == 0 || wid == 0 {
            return None;
        }
        // They work in that very app: then only its new window gives way.
        let (same, newest) = (native::took_front(&app, 0), native::newest_window());
        // Another window of that app counts only when it came up over theirs just now. A question
        // of their app that lies on their window is a window of its own.
        let first = !same && native::top().1 == pid;
        let over = move || {
            let (top, of, called) = native::top();
            let theirs = !same && of == pid;
            !theirs && top != 0 && (top > newest || first && called == name)
        };
        let since = Instant::now();
        let (mut times, mut looks) = (0, 0u32);
        Some(Self::watch(move |last| {
            // The person goes somewhere else themselves, or opens something.
            if native::went(since) {
                return false;
            }
            // Its window can come up over theirs a moment after the app did, or without it.
            looks += 1;
            let took = !same && native::took_front(&app, pid);
            if took || (last || looks.is_multiple_of(3)) && over() {
                if times > 20 || !native::give_front(pid, wid) {
                    return false;
                }
                // Their app alone can be in front with the window still under the other one.
                native::raise(pid, wid);
                times += 1;
            }
            true
        }))
    }
}
#[cfg(windows)]
impl Hold {
    pub fn new(wins: &[V], app: &str) -> Option<Self> {
        let theirs = wins.iter().find(|w| w["focused"] == true)?;
        let wid = number(string(&theirs["windowId"]));
        if cfg!(test) || wid == 0 || protected(theirs) {
            return None;
        }
        // It comes from the app that was asked to open it, or from one that had no window yet.
        // Another app that shows something just now does it for the person.
        let other = |w: &&V| app.is_empty() || !validation::is_app(w, app);
        let others: HashSet<u32> = wins.iter().filter(other).map(pid_of).collect();
        let mut times = 0;
        Some(Self::watch(move |_| {
            if crate::windows::goes_elsewhere() {
                return false;
            }
            let (front, pid) = crate::windows::front();
            // A Store app that loses the front while it starts can stay without its window.
            let taken = front != wid && pid != 0 && !others.contains(&pid);
            if taken && !native::unframed(front) && !crate::windows::empty_frame(front) {
                let _own = Own::new();
                if times > 20 || !crate::windows::come(wid) {
                    return false;
                }
                times += 1;
            }
            true
        }))
    }
}
/// A window that takes keys while the person's stays in front: its app takes itself for the one in
/// use, until this is dropped.
#[cfg(target_os = "macos")]
pub struct Awake {
    pub pid: u32,
    wid: usize,
    pub window: String,
    /// When keys went there last.
    used: Instant,
    /// What a key opens can come up over the person's window.
    hold: Option<Hold>,
}
#[cfg(target_os = "macos")]
impl Drop for Awake {
    fn drop(&mut self) {
        native::rest(self.pid, self.wid);
    }
}
/// The window that the person had in front last, before a step took its place.
#[cfg(target_os = "macos")]
static FRONT: Mutex<String> = Mutex::new(String::new());
/// The window the person had in front when a step had to take its place.
pub struct Loan {
    window: String,
    /// The app that took the front, with this window.
    by: u32,
    with: String,
    pointer: (f64, f64),
    since: Instant,
}

/// Something an agent opened that was not there before.
#[derive(Clone, Debug, PartialEq)]
enum What {
    Window(String),
    /// A tab, in the window with this id.
    Tab(String, i64),
    /// The app itself, with the windows it came up with.
    App(Vec<String>),
}
#[derive(Clone, Debug, PartialEq)]
struct Opened {
    app: String,
    pid: u32,
    what: What,
}
static JOURNAL: LazyLock<Mutex<HashMap<String, Vec<Opened>>>> = LazyLock::new(Default::default);
/// Which agent started which app, by its process. Not one that a link or a button opened.
static STARTED: LazyLock<Mutex<HashMap<u32, String>>> = LazyLock::new(Default::default);
/// Windows an agent left open for the person. They are not to be closed by any other agent either.
static GIVEN: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
fn give(ids: impl IntoIterator<Item = String>) {
    GIVEN.lock().unwrap().extend(ids);
}

/// By agent, windows of other apps that came up during one of its steps. A reminder, a call or a
/// script of the user can do that too, so they are named at the end and never closed.
type Unsure = HashMap<String, Vec<(String, u32)>>;
static UNSURE: LazyLock<Mutex<Unsure>> = LazyLock::new(Default::default);

/// The tabs of a window an agent opened. The user can open more in it, on purpose or because their
/// computer puts the next file there. Then it is not the agent's to close any more.
#[derive(Clone)]
struct Tabs {
    pid: u32,
    browser: bool,
    /// Its tabs are those of its ribbon. No document is in one, so nobody has to count them.
    ribbon: bool,
    /// It shows its tabs also when there is only one.
    strip: bool,
    /// A window of the user, in which an agent opened a page.
    theirs: bool,
    /// All that were ever there, but for the agent's own that are gone, and when they were read last.
    seen: Vec<i64>,
    at: Instant,
    /// Those that came up in steps of an agent.
    own: Vec<i64>,
    /// What a browser that goes on where it left off brought back: the user had it open. Closed one
    /// by one, these would be gone for good.
    restored: Vec<i64>,
    /// The agent opened the browser and no page, so nothing that came up with it is the agent's.
    bare: bool,
    /// Of these the ones that came later, while the user did nothing: a link opened them.
    links: Vec<i64>,
    /// A step of an agent since that look.
    step: bool,
    /// The tabs could not be read since then.
    blind: bool,
    /// Nor could they when a page was opened for the user, so that the next new one is theirs.
    lost: bool,
    /// When the last step was over. A page behind other windows opens what was clicked late.
    late: Option<Instant>,
    /// Whether the window was in front at the last look, and whether the user has brought it there.
    front: Option<bool>,
    used: bool,
    /// They did that once, however long ago.
    been: bool,
    /// Its tabs were read once. What a browser brings back is there by then.
    looked: bool,
}
const LATE: Duration = Duration::from_secs(5);
static TABS: LazyLock<Mutex<HashMap<String, Tabs>>> = LazyLock::new(Default::default);
impl Tabs {
    fn new(pid: u32, app: &str) -> Self {
        Self {
            pid,
            browser: validation::browser(app),
            ribbon: validation::office(app),
            strip: validation::browser(app) && !matches!(app, "Safari" | "Arc"),
            theirs: false,
            seen: vec![],
            at: Instant::now(),
            own: vec![],
            restored: vec![],
            bare: false,
            links: vec![],
            step: true,
            blind: false,
            lost: false,
            late: None,
            front: None,
            used: false,
            been: false,
            looked: false,
        }
    }
    /// A step of an agent leaves it in front only while nobody is there.
    fn in_front(&mut self, now: bool, work: bool) {
        self.used = now && (self.used || work && self.front == Some(false));
        self.been |= self.used;
        self.front = Some(now);
    }
    /// Zoop brings it to the front now, from behind: nobody went to it.
    fn fetched(&mut self) {
        (self.front, self.used) = (None, false);
    }
    /// The pages that go when the window stays, as the user has more open in it.
    fn closing(mut self) -> Vec<i64> {
        self.own.retain(|t| !self.restored.contains(t));
        self.own
    }
    fn know(&mut self, now: Vec<i64>) {
        self.seen.extend(now);
        self.seen.sort_unstable();
        self.seen.dedup();
        self.at = Instant::now();
        self.looked = true;
        (self.blind, self.lost) = (false, false);
    }
    /// A page was opened in it as this tab. `mine`: by the agent whose window it is.
    fn opened(&mut self, now: &[i64], tab: i64, mine: bool) {
        // Safari shows no tab for a single page. The one that it had has a tab only now.
        if self.seen.is_empty()
            && !(self.theirs || self.blind || self.been || self.bare)
            && let [first] = now.iter().filter(|t| **t != tab).collect::<Vec<_>>()[..]
        {
            self.own.push(*first);
            self.seen.push(*first);
        }
        if mine {
            self.own.push(tab);
        }
        self.seen.push(tab);
    }
    /// True when one of them is the user's, or that cannot be told. `alone`: they did nothing since
    /// the tabs were read last. In a window of theirs only what came up then is surely not theirs.
    fn look(&mut self, now: Option<Vec<i64>>, step: bool, alone: bool) -> bool {
        let late = alone && self.late.is_some_and(|l| l.elapsed() < LATE);
        if self.step || now.is_some() {
            self.late = (self.step && !step).then(Instant::now);
        }
        let stepped = std::mem::replace(&mut self.step, step);
        let unread = now.is_none();
        let Some(now) = now.filter(|n| !n.is_empty() || self.seen.is_empty() && !self.strip) else {
            // Nothing is learned from an app that is busy. And with one tab left some show none.
            if unread || self.strip {
                self.blind = true;
            } else {
                self.know(vec![]);
            }
            let users = self.theirs
                || self.browser && unread
                || self.strip && !self.seen.is_empty()
                || self.seen.iter().any(|t| !self.own.contains(t));
            if !users && !unread {
                // The page of the agent that is left gets a new tab when there are more again.
                (self.seen, self.own, self.links) = (vec![], vec![], vec![]);
            }
            return users;
        };
        let agents = if self.blind {
            alone && !self.lost
        } else {
            late || stepped && (alone || !self.theirs)
        };
        if agents {
            let new = now.iter().filter(|t| !self.seen.contains(t)).copied();
            let new: Vec<_> = new.collect();
            if !self.seen.is_empty() && alone {
                self.links.extend(&new);
            }
            self.own.extend(new);
        }
        // Its own that are gone leave no page behind that could be the user's.
        self.seen
            .retain(|t| now.contains(t) || !self.own.contains(t));
        self.own.retain(|t| now.contains(t));
        self.links.retain(|t| now.contains(t));
        let users = now.iter().any(|t| !self.own.contains(t));
        self.know(now);
        self.theirs || users
    }
}
/// The pages that a new window of a browser came up with, except the one that the agent opened: that
/// is the one shown.
async fn brought_back(t: &Tabs, wid: usize, now: Option<&[i64]>) -> Result<Vec<i64>> {
    let mut all = now.unwrap_or_default().to_vec();
    let first = t.browser && !t.theirs && !t.blind && t.seen.is_empty();
    if !first || !t.bare && (t.looked || all.len() < 2) {
        return Ok(vec![]);
    }
    if !t.bare {
        let pid = t.pid;
        all = blocking(move || {
            all.retain(|tab| {
                let Some(n) = native::tab_by(pid, wid, *tab) else {
                    return true;
                };
                let shown = native::tab_on(pid, wid, n);
                native::tab_forget(n);
                !shown
            });
            all
        })
        .await?;
    }
    Ok(all)
}
fn used(id: &str) -> bool {
    TABS.lock().unwrap().get(id).is_some_and(|t| t.used)
}
/// A question holds this window, and it is not only the last one that is going away.
async fn still_asks(pid: u32, wid: usize) -> Result<bool> {
    for _ in 0..8 {
        if !blocking(move || native::window_asks(pid, wid)).await? {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Ok(true)
}
/// The person was in this window, now or before. What is typed in there can be theirs, so no
/// question about it is answered for them.
fn been_there(id: &str) -> bool {
    let of = |k: &String| k.split('#').next() == Some(id);
    let been = |t: &Tabs| t.used || t.been;
    TABS.lock().unwrap().get(id).is_some_and(been) || VISITED.lock().unwrap().iter().any(of)
}
/// The agent opened this window, so what it does in there is in nobody's way.
pub fn owns(who: &str, id: &str) -> bool {
    let all = JOURNAL.lock().unwrap();
    let mut mine = all.get(who).into_iter().flatten();
    mine.any(|o| matches!(&o.what, What::Window(w) if w == id))
}
/// Agents forget to tidy up, small models most of all. What one opened goes by itself once it did
/// nothing for this long, and the person works in something else.
static FORGOTTEN: LazyLock<Duration> = LazyLock::new(|| {
    let said = std::env::var("ZOOP_FORGOTTEN").ok();
    Duration::from_secs(said.and_then(|s| s.parse().ok()).unwrap_or(600))
});
/// Since when an agent does nothing, and how long the person worked elsewhere meanwhile.
#[derive(Clone, Copy)]
struct Quiet {
    since: Instant,
    elsewhere: Duration,
}
static QUIET: LazyLock<Mutex<HashMap<String, Quiet>>> = LazyLock::new(Default::default);
/// Windows, or tabs as "w-1#5", that the person went to after the agent was done. They are theirs.
static VISITED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);
fn key_of(id: &str, tab: Option<i64>) -> String {
    tab.map_or(id.to_owned(), |n| format!("{id}#{n}"))
}
/// Which of these is in front now. `busy`: an agent is at work, and nobody else asks a browser for
/// its tabs then.
fn shown(has: &[Opened], busy: bool) -> Option<String> {
    let (pid, _) = native::front_app();
    if has.iter().all(|o| o.pid != pid) {
        return None;
    }
    let wid = native::main_window(pid);
    let id = format!("w-{wid}");
    has.iter().find_map(|o| match &o.what {
        What::Window(w) => (*w == id).then(|| key_of(&id, None)),
        What::Tab(w, n) => {
            (*w == id && !busy && native::tab_on(pid, wid, *n)).then(|| key_of(&id, Some(*n)))
        }
        What::App(first) => (o.pid == pid || first.contains(&id)).then(|| key_of(&id, None)),
    })
}
/// What a step did with what is filled in on a page.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    Wrote(Option<String>),
    /// It can have been sent. The page tells: it is another one then, or the text is gone from it.
    Sent,
    /// Another page is there now. What was filled in stays behind as it is.
    Left,
}
impl Did {
    /// `sends`: it is a step with a button or a link.
    pub fn of(r: &V, sends: bool) -> Option<Self> {
        let key = string(&r["key"]);
        let last = key.rsplit('+').next().unwrap_or_default();
        // A long text goes in as one block. Without its words only another page tells that it is sent.
        let wrote = || {
            let text = ["text", "block"].iter().find_map(|k| r[k].as_str());
            Some(Self::Wrote(text.map(tight)))
        };
        match string(&r["op"]) {
            "setValue" => wrote(),
            "press" if key.is_empty() => wrote(),
            "press" if last == "return" => Some(Self::Sent),
            "press" if key == last => None,
            "press" if matches!(last, "t" | "tab" | "[" | "]") => Some(Self::Left),
            "press" if last.parse::<u8>().is_ok() => Some(Self::Left),
            "click" if sends => Some(Self::Sent),
            _ => None,
        }
    }
}
/// The first words of a text without its spaces: a page can show those in its own way.
fn tight(s: &str) -> String {
    s.split_whitespace().flat_map(str::chars).take(40).collect()
}
#[derive(Default)]
struct Draft {
    wrote: Vec<String>,
    /// Another page is in front of it.
    left: bool,
    /// The title of the page when it can have been sent.
    sent: Option<String>,
}
/// Browser windows with something an agent filled in and did not send. The user can have asked for
/// just that, and no browser asks before it is gone.
static DRAFTS: LazyLock<Mutex<HashMap<String, Draft>>> = LazyLock::new(Default::default);
pub fn on_page(id: &str, did: Did, title: &str) {
    let mut all = DRAFTS.lock().unwrap();
    match did {
        // It only made a box empty.
        Did::Wrote(Some(text)) if text.is_empty() => {}
        Did::Wrote(text) => {
            let draft = all.entry(id.to_owned()).or_default();
            draft.sent = None;
            let text = text.unwrap_or_default();
            if !draft.wrote.contains(&text) {
                draft.wrote.push(text);
            }
        }
        Did::Sent => {
            if let Some(draft) = all.get_mut(id).filter(|d| !d.left) {
                draft.sent = Some(title.to_owned());
            }
        }
        Did::Left => {
            if let Some(draft) = all.get_mut(id) {
                draft.left = true;
            }
        }
    }
}
/// What a window shows now. `whole`: nothing is left out of the tree.
pub fn page_now(id: &str, title: &str, tree: Option<&V>, whole: bool) {
    fn holds(n: &V, text: &str) -> bool {
        let has = |k: &str| {
            let s = string(&n[k]);
            s.len() >= text.len() && tight_all(s).contains(text)
        };
        let mut kids = n["children"].as_array().into_iter().flatten();
        has("value") || has("name") || kids.any(|c| holds(c, text))
    }
    fn tight_all(s: &str) -> String {
        s.split_whitespace().collect()
    }
    // A page can have the text in its own way, and it can have been corrected since.
    fn filled(n: &V, page: bool) -> bool {
        let role = string(&n["role"]).to_lowercase();
        let page = page || matches!(role.as_str(), "webarea" | "document");
        let is = |r: &&str| role.contains(r);
        let text = ["textfield", "textarea", "textbox", "edit", "input"];
        let mut kids = n["children"].as_array().into_iter().flatten();
        page && text.iter().any(is) && !string(&n["value"]).trim().is_empty()
            || kids.any(|c| filled(c, page))
    }
    let mut all = DRAFTS.lock().unwrap();
    let Some(draft) = all.get(id).filter(|d| !d.left) else {
        return;
    };
    let Some(was) = &draft.sent else { return };
    let there = |tree: &V| filled(tree, false) || draft.wrote.iter().any(|text| holds(tree, text));
    if was != title || tree.is_some_and(|tree| whole && !there(tree)) {
        all.remove(id);
    }
}
#[test]
fn what_is_filled_in_and_not_sent_is_kept() {
    let has = |id: &str| DRAFTS.lock().unwrap().contains_key(id);
    let id = "w-901";
    let step = |r: V, sends: bool| {
        if let Some(did) = Did::of(&r, sends) {
            on_page(id, did, "Contact");
        }
    };
    let page = |title: &str, text: &str| {
        let tree = json!({"role":"window","children":[
            {"role":"textfield","name":"Address","value":"a.com"},
            {"role":"webarea","children":[{"role":"textarea","value":text}]}]});
        page_now(id, title, Some(&tree), true);
    };
    let write = || json!({"op":"press","text":"Dear Ana,\nthanks"});
    let full = "Dear\u{a0}Ana,\n\nthanks for all";
    step(write(), false);
    step(json!({"op":"press","key":"tab"}), false);
    page("Contact", "");
    assert!(has(id), "Nothing can have sent it.");
    // A new line, or a button like Preview: the text is still there.
    step(json!({"op":"press","key":"shift+return"}), false);
    page("Contact", full);
    step(json!({"op":"click"}), true);
    page("Contact", full);
    // Corrected before that new line, it is no longer what was typed.
    page("Contact", "Dear Anna");
    assert!(has(id));
    // Sent: the same page without the text, or another page, also a while later.
    page("Contact", "");
    assert!(!has(id));
    step(write(), false);
    step(json!({"op":"press","key":"return"}), false);
    page_now(id, "Contact", None, false);
    assert!(has(id));
    page("Dear Ana - Search", full);
    assert!(!has(id));
    // As the plain tools fill in a box, and a long text.
    for write in [
        json!({"op":"setValue","ref":"@a:1","text":"Dear Ana,\nthanks"}),
        json!({"op":"press","windowId":id,"block":"Dear Ana,\nthanks","as":"paste"}),
    ] {
        step(write, false);
        step(json!({"op":"click"}), true);
        page("Contact", full);
        assert!(has(id));
        page("Contact", "");
        assert!(!has(id));
    }
    step(json!({"op":"setValue","text":""}), false);
    assert!(!has(id));
    // A button on another page does not send it.
    step(json!({"op":"setValue","text":"Ana"}), false);
    step(json!({"op":"press","key":"ctrl+tab"}), false);
    step(json!({"op":"click"}), true);
    page("Other", "");
    assert!(has(id));
}
fn visited(key: String) {
    if VISITED.lock().unwrap().insert(key) {
        save();
    }
}
/// Who looks into a window still needs it, and so does the agent that opened it. A look does not
/// say whose it is.
pub fn needed(r: &V) {
    let steps = r["steps"].as_array().into_iter().flatten();
    let ids: Vec<&str> = std::iter::once(r)
        .chain(steps)
        .filter_map(|s| s["windowId"].as_str())
        .collect();
    let all = JOURNAL.lock().unwrap();
    let its = |o: &Opened| match &o.what {
        What::Window(w) | What::Tab(w, _) => ids.contains(&w.as_str()),
        What::App(first) => first.iter().any(|w| ids.contains(&w.as_str())),
    };
    let who: Vec<String> = all
        .iter()
        .filter(|(_, o)| o.iter().any(its))
        .map(|(who, _)| who.clone())
        .collect();
    drop(all);
    who.iter().for_each(|w| stepped(w));
}
/// An agent opened this app, or something in it.
#[cfg(target_os = "macos")]
fn opened_in(pid: u32) -> bool {
    let all = JOURNAL.lock().unwrap();
    all.values().flatten().any(|o| o.pid == pid)
}
/// Agents have something open here.
pub fn left_open() -> bool {
    !JOURNAL.lock().unwrap().is_empty()
}
pub fn stepped(who: &str) {
    let quiet = Quiet {
        since: Instant::now(),
        elsewhere: Duration::ZERO,
    };
    QUIET.lock().unwrap().insert(who.to_owned(), quiet);
}
/// `looking`: one of its windows is in front. Nobody closes that before their eyes. But when
/// nobody was there for hours, it is only in the way.
fn forgotten(quiet: Duration, elsewhere: Duration, looking: bool) -> bool {
    let long = *FORGOTTEN;
    quiet >= long && elsewhere >= long / 5 && !looking || quiet >= long * 6
}
#[test]
fn what_an_agent_forgot_goes_when_the_person_is_elsewhere() {
    let min = |n: u64| Duration::from_secs(n * 60);
    // They read the answer, or it only thinks for long.
    assert!(!forgotten(min(3), min(3), false));
    // They are not there: it can be what they come back for.
    assert!(!forgotten(min(30), min(0), false) && !forgotten(min(30), min(0), true));
    assert!(forgotten(min(10), min(2), false) && !forgotten(min(10), min(2), true));
    assert!(forgotten(min(60), min(0), true));
}
/// The same, or it opened the app, or something else in it.
pub fn has_there(who: &str, id: &str, pid: u64) -> bool {
    owns(who, id) || {
        let all = JOURNAL.lock().unwrap();
        let mut mine = all.get(who).into_iter().flatten();
        mine.any(|o| u64::from(o.pid) == pid && matches!(o.what, What::App(_)))
    }
}
/// Another agent opened this window.
pub fn of_another(who: &str, id: &str) -> bool {
    let all = JOURNAL.lock().unwrap();
    let mut others = all.iter().filter(|(k, _)| *k != who).flat_map(|(_, o)| o);
    others.any(|o| match &o.what {
        What::Window(w) => w == id,
        What::App(first) => first.iter().any(|w| w == id),
        What::Tab(..) => false,
    })
}
/// Another agent opened this app, or something in it, and this one opened nothing there.
pub fn app_of_another(who: &str, pid: u64) -> bool {
    let all = JOURNAL.lock().unwrap();
    let there = |o: &Opened| u64::from(o.pid) == pid;
    let mine = all.get(who).is_some_and(|m| m.iter().any(there));
    !mine
        && all
            .iter()
            .any(|(k, o)| k.as_str() != who && o.iter().any(there))
}
/// A step in another app can open a page: a link in a mail, a PDF in a folder. It lands in a
/// browser window of the person, as one more tab. These are the browsers whose tabs were looked at
/// just before such a step.
static PAGES: Mutex<Option<Pages>> = Mutex::new(None);
struct Pages {
    who: String,
    pids: Vec<u32>,
    since: Instant,
}
/// A step can make one more window come up in its app: cmd+N, a button, a choice in a menu. It is the
/// agent's as much as one that it opened by name. These are the last of such steps.
static STEPS: Mutex<Vec<Made>> = Mutex::new(vec![]);
struct Made {
    who: String,
    pid: u32,
    before: Vec<V>,
    since: Since,
}
/// What agents are opening at this moment. Its window is there before it is written down whose it
/// is, and another agent must not take it for something of its own.
static OPENING: Mutex<Vec<Opening>> = Mutex::new(vec![]);
struct Opening {
    who: String,
    /// Empty for a page: any browser can get it.
    app: String,
    before: HashSet<String>,
    since: Instant,
}
/// As long as an agent opens something.
pub struct OpeningNow(Instant);
impl OpeningNow {
    pub fn new(r: &V, before: HashSet<String>) -> Self {
        let app = string(&r["app"]);
        let page = validation::web_address(app) || validation::settings_page(app);
        let since = Instant::now();
        OPENING.lock().unwrap().push(Opening {
            who: string(&r["for"]).to_owned(),
            app: if page { String::new() } else { app.to_owned() },
            before,
            since,
        });
        Self(since)
    }
}
impl Drop for OpeningNow {
    fn drop(&mut self) {
        OPENING.lock().unwrap().retain(|o| o.since != self.0);
    }
}
/// A window that came up while another agent opens something in that app.
pub fn being_opened(who: &str, w: &V) -> bool {
    let all = OPENING.lock().unwrap();
    all.iter().any(|o| {
        let app = match o.app.as_str() {
            "" => validation::browser(string(&w["app"])),
            app => validation::is_app(w, app),
        };
        o.who != who && app && !o.before.contains(string(&w["windowId"]))
    })
}
/// Of what agents opened, only what is still there. Else an app seems to have an agent in it that
/// closed its window long ago, and nobody closes that app.
fn still_there(
    all: &mut HashMap<String, Vec<Opened>>,
    wins: &[V],
    window: impl Fn(&str) -> bool,
    app: impl Fn(u32) -> bool,
) {
    all.retain(|_, mine| {
        mine.retain(|o| match &o.what {
            What::Window(id) | What::Tab(id, _) => {
                wins.iter().any(|w| w["windowId"] == id.as_str()) || window(id)
            }
            What::App(_) => wins.iter().any(|w| pid_of(w) == o.pid) || app(o.pid),
        });
        !mine.is_empty()
    });
}
pub fn forget_gone(wins: &[V]) {
    // The windows of a test were never there.
    if !cfg!(test) {
        let window = |id: &str| native::window_there(number(id));
        let mut all = JOURNAL.lock().unwrap();
        still_there(&mut all, wins, window, native::app_runs);
    }
}
/// What agents on another computer opened here is nobody's any more when they are gone.
pub fn forget_remote() {
    let here = |who: &String| !who.starts_with("remote ");
    JOURNAL.lock().unwrap().retain(|who, _| here(who));
    UNSURE.lock().unwrap().retain(|who, _| here(who));
}
/// An app that another agent still works in is closed by that one, when it is done there too.
fn hand_on(who: &str, app: Opened) -> Option<Opened> {
    let mut all = JOURNAL.lock().unwrap();
    let there = |o: &Opened| o.pid == app.pid && !matches!(o.what, What::App(_));
    let Some((next, theirs)) = all.iter_mut().find(|(_, l)| l.iter().any(there)) else {
        return Some(app);
    };
    // One that the person started stays theirs.
    let mut started = STARTED.lock().unwrap();
    if started.get(&app.pid).is_some_and(|by| by == who) {
        started.insert(app.pid, next.clone());
    }
    theirs.push(app);
    None
}
fn journal(who: &str, app: &str, pid: u32, what: What) {
    let ids = match &what {
        What::Window(id) => std::slice::from_ref(id),
        What::App(first) => first.as_slice(),
        What::Tab(..) => &[],
    };
    for id in ids {
        let mut tabs = TABS.lock().unwrap();
        tabs.entry(id.clone())
            .or_insert_with(|| Tabs::new(pid, app));
    }
    let mut all = JOURNAL.lock().unwrap();
    let mine = all.entry(who.to_owned()).or_default();
    let known = |o: &Opened| {
        o.pid == pid && (o.what == what || matches!((&o.what, &what), (What::App(_), What::App(_))))
    };
    if !mine.iter().any(known) {
        if mine.len() >= 64 {
            mine.remove(0);
        }
        mine.push(Opened {
            app: app.to_owned(),
            pid,
            what,
        });
    }
}
/// What agents opened is known also after Zoop was started again: it can get an update in the
/// middle of a task. The file, and what is in it.
static BOOK: Mutex<Option<(PathBuf, String)>> = Mutex::new(None);
/// When an app was started, in seconds. Its number alone can belong to another one later.
fn born(pid: u32) -> Option<u64> {
    let at = std::time::SystemTime::now().checked_sub(native::app_age(pid)?)?;
    let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_secs())
}
fn write_down() -> V {
    let mut opened = serde_json::Map::new();
    for (who, all) in JOURNAL.lock().unwrap().iter() {
        let all = all.iter().filter_map(|o| {
            let (window, first) = match &o.what {
                What::Window(id) => (json!(id), V::Null),
                What::App(first) => (V::Null, json!(first)),
                // The number of a tab is only good for this run.
                What::Tab(..) => return None,
            };
            Some(json!({"app":o.app,"pid":o.pid,"window":window,"first":first}))
        });
        let all: Vec<V> = all.collect();
        if !all.is_empty() {
            opened.insert(who.clone(), json!(all));
        }
    }
    if opened.is_empty() {
        return V::Null;
    }
    let started = STARTED.lock().unwrap().clone();
    let given = GIVEN.lock().unwrap().clone();
    let tabs: serde_json::Map<String, V> = TABS
        .lock()
        .unwrap()
        .iter()
        .map(|(id, t)| {
            let t = json!({"pid":t.pid,"browser":t.browser,"strip":t.strip,"theirs":t.theirs,
                "seen":t.seen,"own":t.own,"links":t.links,"used":t.used,"been":t.been,
                "restored":t.restored,"bare":t.bare});
            (id.clone(), t)
        })
        .collect();
    // The number of a tab is only good for this run.
    let visited = VISITED.lock().unwrap();
    let drafts = DRAFTS.lock().unwrap();
    let mut visited: Vec<_> = visited.iter().filter(|k| !k.contains('#')).collect();
    visited.extend(drafts.keys());
    visited.sort_unstable();
    visited.dedup();
    json!({"opened":opened,"started":started,"given":given,"tabs":tabs,"visited":visited})
}
/// After a step. Nothing is written when nothing changed.
pub fn save() {
    let Some((path, had)) = BOOK.lock().unwrap().clone() else {
        return;
    };
    let mut now = write_down();
    let text = now.to_string();
    if text == had {
        return;
    }
    let done = if now.is_null() {
        std::fs::remove_file(&path).is_ok() || !path.exists()
    } else {
        for all in now["opened"].as_object_mut().into_iter().flatten() {
            for o in all.1.as_array_mut().into_iter().flatten() {
                o["born"] = json!(born(pid_of(o)));
            }
        }
        ipc::save(&path, &now).is_ok()
    };
    if done && let Some(book) = BOOK.lock().unwrap().as_mut() {
        book.1 = text;
    }
}
/// When Zoop starts: what agents opened before, as far as it is still the same.
pub fn recall(path: PathBuf) {
    let had = std::fs::read(&path).ok();
    let had: V = had
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    *BOOK.lock().unwrap() = Some((path, "?".to_owned()));
    read_back(&had, born);
    save();
}
fn read_back(had: &V, born: impl Fn(u32) -> Option<u64>) {
    let texts = |v: &V| -> Vec<String> {
        let all = v.as_array().into_iter().flatten();
        all.map(|t| string(t).to_owned()).collect()
    };
    let numbers = |v: &V| -> Vec<i64> {
        let all = v.as_array().into_iter().flatten();
        all.filter_map(V::as_i64).collect()
    };
    let same = |o: &V| {
        let now = born(pid_of(o));
        now.zip(o["born"].as_u64())
            .is_some_and(|(a, b)| a.abs_diff(b) <= 3)
    };
    let mut pids = HashSet::new();
    for (who, all) in had["opened"].as_object().into_iter().flatten() {
        for o in all.as_array().into_iter().flatten().filter(|o| same(o)) {
            pids.insert(pid_of(o));
            let what = match o["window"].as_str() {
                Some(id) => What::Window(id.to_owned()),
                None => What::App(texts(&o["first"])),
            };
            journal(who, string(&o["app"]), pid_of(o), what);
        }
    }
    for (pid, who) in had["started"].as_object().into_iter().flatten() {
        if let Some(pid) = pid.parse().ok().filter(|p| pids.contains(p)) {
            STARTED.lock().unwrap().insert(pid, string(who).to_owned());
        }
    }
    give(texts(&had["given"]));
    VISITED.lock().unwrap().extend(texts(&had["visited"]));
    for (id, t) in had["tabs"].as_object().into_iter().flatten() {
        if let Some(tabs) = TABS.lock().unwrap().get_mut(id) {
            (tabs.seen, tabs.own) = (numbers(&t["seen"]), numbers(&t["own"]));
            (tabs.links, tabs.restored) = (numbers(&t["links"]), numbers(&t["restored"]));
            tabs.bare = t["bare"] == true;
            tabs.theirs = t["theirs"] == true;
            tabs.used = t["used"] == true;
            tabs.been = t["been"] == true || tabs.used;
            (tabs.step, tabs.looked) = (false, true);
            // What came since then was not from a step.
            (tabs.blind, tabs.lost) = (true, true);
        }
    }
}
#[test]
fn what_agents_opened_is_known_after_a_new_start() {
    let who = "book test";
    journal(who, "TextEdit", 71, What::App(vec!["w-7001".into()]));
    journal(who, "TextEdit", 71, What::Window("w-7001".into()));
    journal(who, "Notes", 72, What::Window("w-7002".into()));
    STARTED.lock().unwrap().insert(71, who.to_owned());
    TABS.lock().unwrap().get_mut("w-7001").unwrap().own = vec![5];
    TABS.lock().unwrap().get_mut("w-7001").unwrap().restored = vec![4];
    let mut book = write_down();
    for o in book["opened"][who].as_array_mut().unwrap() {
        o["born"] = json!(1000);
    }
    JOURNAL.lock().unwrap().remove(who);
    STARTED.lock().unwrap().remove(&71);
    TABS.lock()
        .unwrap()
        .retain(|id, _| !id.starts_with("w-700"));
    // Another app has the number of Notes now.
    read_back(&book, |pid| Some(if pid == 71 { 1001 } else { 5000 }));
    let mine = JOURNAL.lock().unwrap().remove(who).unwrap();
    assert_eq!(mine.len(), 2);
    assert!(mine.iter().all(|o| o.pid == 71));
    assert_eq!(STARTED.lock().unwrap().remove(&71).as_deref(), Some(who));
    let tabs = TABS.lock().unwrap().remove("w-7001").unwrap();
    assert!(tabs.own == [5] && tabs.restored == [4] && tabs.lost && !tabs.step);
    // A tab that came up while Zoop was away is the person's.
    let mut tabs = tabs;
    assert!(tabs.look(Some(vec![5, 6]), false, true));
}
/// What a long text says around some words: the lines with them, and what comes after a heading.
pub fn passages(text: &str, words: &str) -> Vec<String> {
    let words = words.trim().to_lowercase();
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\u{fffc}'))
        .filter(|l| !l.is_empty())
        .collect();
    let mut out: Vec<(bool, String)> = vec![];
    let mut upto = 0;
    for (i, l) in lines.iter().enumerate() {
        if i < upto || words.is_empty() || !l.to_lowercase().contains(&words) {
            continue;
        }
        // A short line is a heading, or a name with its value in the next line.
        let heading =
            l.to_lowercase().starts_with(&words) && l.chars().count() < words.chars().count() + 20;
        let (most, more) = if heading { (700, 8) } else { (500, 1) };
        let mut part = String::new();
        upto = i;
        while upto < lines.len() && upto < i + more && part.chars().count() < most {
            if upto > i {
                part += "\n";
            }
            part += lines[upto];
            upto += 1;
        }
        if part.chars().count() > most {
            // Around the words, not the start of a long paragraph.
            let at = part.to_lowercase().find(&words).unwrap_or(0);
            let before = part.get(..at).map_or(0, |s| s.chars().count());
            let from = before.saturating_sub(most / 3);
            let cut: String = part.chars().skip(from).take(most).collect();
            part = format!("{}{cut}…", if from > 0 { "…" } else { "" });
        }
        out.push((heading, part));
    }
    // The table of contents and the heading itself say the same. Longer ones say more.
    let best = out
        .iter()
        .position(|(heading, p)| *heading && p.chars().count() > 300);
    let mut all: Vec<String> = vec![];
    if let Some(at) = best {
        all.push(out.remove(at).1);
    }
    all.extend(out.into_iter().map(|(_, p)| p));
    let mut size = 0;
    all.retain(|p| {
        size += p.len();
        size < 3600
    });
    all
}
/// The same page, however its address is written.
pub fn same_page(a: &str, b: &str) -> bool {
    let plain = |s: &str| {
        let s = s.split_once("://").map_or(s, |(_, rest)| rest);
        let s = s.split('#').next().unwrap_or(s).trim_end_matches('/');
        s.strip_prefix("www.").unwrap_or(s).to_lowercase()
    };
    plain(a) == plain(b)
}
fn pid_of(w: &V) -> u32 {
    w["pid"]
        .as_u64()
        .and_then(|p| u32::try_from(p).ok())
        .unwrap_or(0)
}
/// A Windows Store app gets its window from another program, which has it while the app starts.
fn same_program(w: &V, pid: u32, app: &str) -> bool {
    let frame = |app: &str| app.eq_ignore_ascii_case("ApplicationFrameHost.exe");
    pid_of(w) == pid || frame(app) || frame(string(&w["app"]))
}
pub fn number(id: &str) -> usize {
    id.strip_prefix("w-")
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}
/// When a step began, and the newest window there was then: a Mac counts its windows up.
#[derive(Clone, Copy)]
pub struct Since {
    at: Instant,
    newest: usize,
}
impl Since {
    pub fn now() -> Self {
        Self {
            at: Instant::now(),
            newest: native::newest_window(),
        }
    }
    fn elapsed(&self) -> Duration {
        self.at.elapsed()
    }
}
/// This window was made after all of these. An app can have old ones that nobody sees, are in no
/// list, and are there again for a moment.
pub fn made_since(before: &[V], newest: usize, w: &V) -> bool {
    let id = string(&w["windowId"]);
    if newest > 0 && number(id) <= newest {
        return false;
    }
    let old = |b: &V| {
        let old = string(&b["windowId"]);
        old == id || cfg!(target_os = "macos") && number(old) > number(id)
    };
    !before.iter().any(old)
}
use crate::system::answer as blocking;

/// A shortcut that can make one more window come up. Not those that only change what is there.
pub fn makes_windows(key: &str) -> bool {
    let (mods, last) = key.rsplit_once('+').unwrap_or(("", key));
    let plain = ["a", "c", "v", "x", "z", "f", "l", "r", "s", "t", "w"];
    match last {
        "return" | "space" => true,
        _ => {
            (mods.contains("cmd") || mods.contains("ctrl"))
                && !plain.contains(&last)
                && !last.starts_with(|c: char| c.is_ascii_digit())
        }
    }
}
impl Engine {
    /// Waits until the person is not in the middle of a word or a click. True when it had to.
    pub async fn pause(&self) -> Result<bool> {
        let start = Instant::now();
        let mut waited = false;
        #[cfg(target_os = "macos")]
        for _ in 0..6 {
            if person().is_some_and(|t| t < PAUSE) || !unclear() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        while person().is_some_and(|t| t < PAUSE) {
            ensure!(
                start.elapsed() < Duration::from_secs(20),
                "The user is typing or clicking right now, so nothing was done. Do something else first, or try this again in a moment. (USER_BUSY)"
            );
            tokio::time::sleep(Duration::from_millis(150)).await;
            self.check()?;
            waited = true;
        }
        Ok(waited)
    }
    /// Before a step that needs the front, or the keyboard: not while the person is typing.
    /// Remembers which window was theirs.
    pub async fn borrow(&self, wins: &[V], id: &str) -> Result<()> {
        if cfg!(test) {
            return Ok(());
        }
        // They can have gone to another window meanwhile.
        let now = if self.pause().await? {
            Some(Box::pin(self.after_pause(id)).await?)
        } else {
            None
        };
        let wins = now.as_deref().unwrap_or(wins);
        let there = wins.iter().find(|w| w["focused"] == true);
        let target = wins.iter().find(|w| w["windowId"] == id);
        if target.is_some_and(|w| w["focused"] != true)
            && let Some(t) = TABS.lock().unwrap().get_mut(id)
        {
            t.fetched();
        }
        if let (Some(theirs), Some(target)) = (there, target)
            && theirs["windowId"] != id
            && at_work()
        {
            let mut loan = self.loan.lock().unwrap();
            match loan.as_mut() {
                // Still the same action, now in another app.
                Some(l) if l.by == pid_of(theirs) || l.with == string(&theirs["windowId"]) => {
                    l.by = pid_of(target);
                    l.with = id.to_owned();
                }
                _ => {
                    *loan = Some(Loan {
                        window: string(&theirs["windowId"]).to_owned(),
                        by: pid_of(target),
                        with: id.to_owned(),
                        pointer: native::pointer(),
                        since: Instant::now(),
                    });
                }
            }
        }
        Ok(())
    }
    /// Keys go into this window now, and the person's stays in front. False when it has to come
    /// there: the app does not follow, or something is open in it that only a real key reaches.
    #[cfg(target_os = "macos")]
    pub async fn wake(&self, wins: &[V], win: &V, text: &str) -> Result<bool> {
        let (window, pid) = (string(&win["windowId"]).to_owned(), pid_of(win));
        if cfg!(test) || !at_work() {
            return Ok(false);
        }
        {
            let mut no = self.stubborn.lock().unwrap();
            if no.contains(&window) || no.remove(&format!("{window}\n{text}")) {
                no.insert(window);
                return Ok(false);
            }
        }
        self.sleep(Some(&window));
        let hold = Hold::new(wins, string(&win["app"]));
        let wid = number(&window);
        let on = blocking(move || native::wake(pid, wid)).await?;
        let mut awake = self.awake.lock().unwrap();
        match awake.as_mut() {
            Some(a) if on => (a.hold, a.used) = (hold, Instant::now()),
            _ if on => {
                *awake = Some(Awake {
                    pid,
                    wid,
                    window,
                    used: Instant::now(),
                    hold,
                });
            }
            _ => drop(awake.take()),
        }
        Ok(on)
    }
    /// The app of the window that was woken up, but for this one, is at rest again.
    #[cfg(target_os = "macos")]
    pub fn sleep(&self, but: Option<&str>) {
        let mut awake = self.awake.lock().unwrap();
        if let Some(a) = awake.take_if(|a| Some(a.window.as_str()) != but)
            && let Some(way) = self.way.lock().unwrap().get_mut(&a.window)
        {
            way.left = true;
        }
    }
    /// Which app that is now. 0: none.
    pub fn awake(&self) -> u32 {
        #[cfg(target_os = "macos")]
        return self.awake.lock().unwrap().as_ref().map_or(0, |a| a.pid);
        #[cfg(windows)]
        0
    }
    /// It stays awake between the steps of an agent, so that what they opened in it stays open too.
    /// Not when the person goes there: then the cursor is where they put it.
    #[cfg(target_os = "macos")]
    pub async fn wait_to_sleep(&self) {
        const LONG: Duration = Duration::from_secs(15);
        let used = || {
            let mut awake = self.awake.lock().unwrap();
            let a = awake.as_mut()?;
            if a.used.elapsed() > Duration::from_secs(1) {
                a.hold = None;
            }
            Some((a.pid, a.used.elapsed()))
        };
        while let Some((pid, quiet)) = used() {
            if native::front_app().0 == pid {
                self.sleep(None);
            } else if quiet > LONG {
                let _turn = self.exclusive().await;
                if used().is_some_and(|(_, quiet)| quiet > LONG) {
                    self.sleep(None);
                }
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    /// A step waited until the user paused. What came up meanwhile is theirs. The windows now.
    pub async fn after_pause(&self, id: &str) -> Result<Vec<V>> {
        if let Some(t) = TABS.lock().unwrap().get_mut(id) {
            t.step = false;
        }
        self.look_at_tabs(id, true).await?;
        let wins = self.after_wait().await?;
        // Or it is a question of the page.
        #[cfg(windows)]
        if let Some(w) = wins.iter().find(|w| w["windowId"] == id) {
            self.message_first(id, string(&w["app"]), true).await?;
        }
        Ok(wins)
    }
    /// Windows puts what is opened in front, whatever the person is doing, and some Mac apps come
    /// to the front by themselves. They get it back.
    pub fn lend(&self, before: &[V], opened: &V) {
        if let Some(theirs) = before.iter().find(|w| w["focused"] == true) {
            *self.loan.lock().unwrap() = Some(Loan {
                window: string(&theirs["windowId"]).to_owned(),
                by: pid_of(opened),
                with: string(&opened["windowId"]).to_owned(),
                pointer: native::pointer(),
                since: Instant::now(),
            });
        }
    }
    /// The action is over when nothing more comes for a moment. Not a moment longer when the
    /// person starts to type: that would go to the wrong window.
    pub async fn wait_for_quiet(&self) {
        let start = Instant::now();
        let Some((since, by)) = self.loan.lock().unwrap().as_ref().map(|l| (l.since, l.by)) else {
            return;
        };
        let person_is_back = || person().is_some_and(|t| t < since.elapsed());
        while !person_is_back() && start.elapsed() < Duration::from_secs(20) {
            let quiet = self.last.lock().unwrap().elapsed();
            // An open menu or the box for a name closes when its app is left, and the next step
            // needs it.
            if quiet > Duration::from_millis(300)
                && !blocking(move || native::passing(by)).await.unwrap_or(false)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    /// After it: the window they had in front is there again, and the pointer where it was.
    /// While an app is in front, a question of its own floats above all windows, and there nobody
    /// finds it: it is in no list. Behind another app it is a window like any. So when an agent is
    /// at work in that app, the front goes back to what was there before. True when it did.
    #[cfg(target_os = "macos")]
    pub async fn question_down(&self, wins: &[V]) -> bool {
        let (pid, _) = native::front_app();
        if !opened_in(pid) {
            return false;
        }
        let Ok(Some(wid)) = blocking(move || native::question(pid)).await else {
            return false;
        };
        let listed = |w: &V| number(string(&w["windowId"])) == wid;
        // Once: who goes back to it wants to answer it.
        static MOVED: Mutex<usize> = Mutex::new(0);
        let moved = *MOVED.lock().unwrap() == wid;
        if moved || wins.iter().any(listed) || person().is_some_and(|p| p < PAUSE) {
            return false;
        }
        let lent = self.loan.lock().unwrap().as_ref().map(|l| l.window.clone());
        let can = |w: &&V| {
            pid_of(w) != pid && w["accessible"] != false && w["minimized"] != true && !protected(w)
        };
        let lent = lent.unwrap_or_else(|| FRONT.lock().unwrap().clone());
        let first = |w: &&V| w["windowId"] == lent.as_str();
        let mut others = wins.iter().filter(can);
        let Some(to) = others.clone().find(first).or_else(|| others.next()) else {
            return false;
        };
        *MOVED.lock().unwrap() = wid;
        let selector = format!("--window-id={}", string(&to["windowId"]));
        self.raise(&selector).await.is_ok()
    }
    pub async fn give_back(&self) {
        let Some(loan) = self.loan.lock().unwrap().take() else {
            return;
        };
        if let Some(way) = self.way.lock().unwrap().get_mut(&loan.with) {
            way.left = true;
        }
        let by = loan.by;
        let Ok(wins) = self.live_windows().await else {
            return;
        };
        let front = wins.iter().find(|w| w["focused"] == true);
        // They took it back themselves, or it went on to something else.
        if front.is_some_and(|w| {
            pid_of(w) != by && w["windowId"] != loan.with.as_str()
                || w["windowId"] == loan.window.as_str()
        }) || !wins
            .iter()
            .any(|w| w["windowId"] == loan.window.as_str() && !protected(w))
        {
            return;
        }
        #[cfg(target_os = "macos")]
        loan.window.clone_into(&mut FRONT.lock().unwrap());
        let selector = format!("--window-id={}", loan.window);
        let _ = self.raise(&selector).await;
        let (x, y) = loan.pointer;
        if native::pointer() != (x, y) && person().is_none_or(|t| t > Duration::from_millis(500)) {
            let _own = Own::new();
            native::pointer_back(x, y);
        }
    }

    /// Before a step in this window. What came up in it since the last one was not the agent's.
    pub async fn tabs_before(&self, id: &str) -> Result<()> {
        let Some(t) = TABS.lock().unwrap().get(id).cloned() else {
            return Ok(());
        };
        let person = person().is_some_and(|p| p < t.at.elapsed());
        let late = t.browser && t.late.is_some();
        if t.step || late || person && (t.browser || !t.seen.is_empty()) {
            self.look_at_tabs(id, true).await?;
        } else if let Some(t) = TABS.lock().unwrap().get_mut(id) {
            t.step = true;
        }
        Ok(())
    }
    /// After the steps in a window: the new tabs in it came from them. Never during the next step:
    /// what that one opens is not there yet, and nobody would look for it any more.
    pub async fn tabs_after(&self) {
        while self.last.lock().unwrap().elapsed() < Duration::from_millis(300) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let all: Vec<_> = {
            let tabs = TABS.lock().unwrap();
            let new = tabs.iter().filter(|(_, t)| t.step);
            new.map(|(id, _)| id.clone()).collect()
        };
        for id in &all {
            let _turn = self.exclusive().await;
            if TABS.lock().unwrap().get(id).is_some_and(|t| t.step) {
                let _ = self.look_at_tabs(id, false).await;
            }
        }
        let windows = async || {
            let some = !STEPS.lock().unwrap().is_empty();
            if some && let Ok(wins) = self.live_windows().await {
                self.windows_came(&wins);
            }
        };
        {
            let _turn = self.exclusive().await;
            let _ = self.pages_after(false).await;
            windows().await;
        }
        // Once more for what comes late, when no other step looks before that.
        tokio::time::sleep(LATE - Duration::from_secs(1)).await;
        {
            let due = |p: &Pages| p.since.elapsed() > LATE - Duration::from_secs(1);
            let _turn = self.exclusive().await;
            if PAGES.lock().unwrap().as_ref().is_some_and(due) {
                let _ = self.pages_after(true).await;
            }
            windows().await;
            STEPS
                .lock()
                .unwrap()
                .retain(|s| s.since.elapsed() < LATE - Duration::from_secs(1));
        }
        for id in &all {
            let due = |t: &Tabs| t.browser && !t.step && t.late.is_some();
            let _turn = self.exclusive().await;
            if TABS.lock().unwrap().get(id).is_some_and(due) {
                let _ = self.look_at_tabs(id, false).await;
            }
        }
    }
    pub fn tabs_wait(&self) -> bool {
        TABS.lock().unwrap().values().any(|t| t.step)
            || PAGES.lock().unwrap().is_some()
            || !STEPS.lock().unwrap().is_empty()
    }
    /// Before a step that can make a window come up in this app. `wins`: all that are there now.
    pub fn windows_before(&self, who: &str, pid: u64, wins: &[V]) {
        self.windows_came(wins);
        let Ok(pid) = u32::try_from(pid) else { return };
        if who.is_empty() {
            return;
        }
        let mut steps = STEPS.lock().unwrap();
        // What came with the one before is written down by now. What comes later is from the same agent.
        steps.retain(|s| s.who != who || s.pid != pid);
        let before = wins.iter().filter(|w| pid_of(w) == pid).cloned().collect();
        steps.push(Made {
            who: who.to_owned(),
            pid,
            before,
            since: Since::now(),
        });
    }
    /// Writes down whose the windows are that came up since those steps. When the person did
    /// something meanwhile, or another agent in the same app, it can be from them.
    pub fn windows_came(&self, wins: &[V]) {
        let mut steps = STEPS.lock().unwrap();
        for s in steps.iter() {
            for w in wins {
                let id = string(&w["windowId"]);
                let plain = pid_of(w) == s.pid && w["over"].is_null() && w["accessible"] != false;
                if !plain
                    || protected(w)
                    || !made_since(&s.before, s.since.newest, w)
                    || owns(&s.who, id)
                    || of_another(&s.who, id)
                    || GIVEN.lock().unwrap().contains(id)
                    || being_opened("", w)
                {
                    continue;
                }
                let alone = person().is_none_or(|p| p > s.since.elapsed());
                if alone && !self.of_two(&s.who, id, s.pid) {
                    // It came late, and then it looked as if nobody did that.
                    self.not_by_itself(id);
                    journal(
                        &s.who,
                        string(&w["app"]),
                        s.pid,
                        What::Window(id.to_owned()),
                    );
                } else {
                    let mut all = UNSURE.lock().unwrap();
                    let mine = all.entry(s.who.clone()).or_default();
                    if mine.iter().all(|(other, _)| other != id) {
                        mine.truncate(15);
                        mine.push((id.to_owned(), s.pid));
                    }
                }
            }
        }
        steps.retain(|s| s.since.elapsed() < LATE);
    }
    /// The page that this window shows now is from this agent, and not one of the person.
    pub async fn shows_own(&self, who: &str, id: &str, pid: u32) -> Result<bool> {
        let wid = number(id);
        let pages: Vec<i64> = {
            let all = JOURNAL.lock().unwrap();
            let mine = all.get(who).into_iter().flatten();
            mine.filter_map(|o| match &o.what {
                What::Tab(w, n) if w == id => Some(*n),
                _ => None,
            })
            .collect()
        };
        let shown = blocking(move || pages.into_iter().any(|n| native::tab_on(pid, wid, n)));
        if shown.await? {
            return Ok(true);
        }
        if !owns(who, id) {
            return Ok(false);
        }
        // They can have opened a page of theirs in it.
        let theirs = self.look_at_tabs(id, false).await?;
        let tabs = TABS.lock().unwrap().get(id).cloned();
        // Or the browser brought back pages of theirs when it was opened.
        if !theirs && tabs.as_ref().is_none_or(|t| t.restored.is_empty()) {
            return Ok(true);
        }
        let own = tabs.map(Tabs::closing).unwrap_or_default();
        let shown = blocking(move || {
            let n = native::tab_shown(pid, wid)?;
            let tab = native::tab_id(n);
            native::tab_forget(n);
            tab
        });
        Ok(shown.await?.is_some_and(|tab| own.contains(&tab)))
    }
    /// Before a step that can open a page in a browser that runs.
    pub async fn pages_before(&self, who: &str, app: &str, wins: &[V]) -> Result<()> {
        self.pages_after(true).await?;
        if who.is_empty() || validation::browser(app) {
            return Ok(());
        }
        let theirs = wins
            .iter()
            .filter(|w| validation::browser(string(&w["app"])) && !protected(w));
        let mut pids: Vec<u32> = theirs.map(pid_of).collect();
        pids.sort_unstable();
        pids.dedup();
        if pids.is_empty() {
            return Ok(());
        }
        let all = pids.clone();
        blocking(move || all.into_iter().for_each(native::tabs_remember)).await?;
        *PAGES.lock().unwrap() = Some(Pages {
            who: who.to_owned(),
            pids,
            since: Instant::now(),
        });
        Ok(())
    }
    /// The page is there now, or it does not come any more when this is the last look. When the
    /// person did something since then, it can be from them.
    async fn pages_after(&self, last: bool) -> Result<()> {
        let Some((who, pids, since)) = PAGES
            .lock()
            .unwrap()
            .as_ref()
            .map(|p| (p.who.clone(), p.pids.clone(), p.since))
        else {
            return Ok(());
        };
        let alone = person().is_none_or(|p| p > since.elapsed());
        let tab = blocking(move || {
            let new = |p| native::tab_opened(p).map(|(wid, n)| (p, wid, n));
            let all: Vec<_> = pids.into_iter().filter_map(new).collect();
            if let [one] = all[..] {
                return Some(one);
            }
            all.into_iter().for_each(|(.., n)| native::tab_forget(n));
            None
        })
        .await?;
        if last || tab.is_some() || !alone {
            PAGES.lock().unwrap().take_if(|p| p.since == since);
        }
        let Some((pid, wid, n)) = tab else {
            return Ok(());
        };
        let id = format!("w-{wid}");
        let wins = self.live_windows().await?;
        let app = wins.iter().find(|w| w["windowId"] == id.as_str());
        let app = app.map(|w| string(&w["app"]).to_owned());
        match app.filter(|_| alone && !GIVEN.lock().unwrap().contains(&id)) {
            // In a window of the agent it is one more link of its own.
            Some(_) if owns(&who, &id) => {
                native::tab_forget(n);
                if let Some(t) = TABS.lock().unwrap().get_mut(&id) {
                    t.step = true;
                }
                self.look_at_tabs(&id, false).await?;
            }
            Some(app) => self.page_in(&who, &app, pid, id, n).await,
            None => native::tab_forget(n),
        }
        Ok(())
    }
    /// True when the user has something in this window too.
    async fn look_at_tabs(&self, id: &str, step: bool) -> Result<bool> {
        let Some(t) = TABS.lock().unwrap().get(id).cloned() else {
            return Ok(false);
        };
        let (pid, wid) = (t.pid, number(id));
        // An app that gives no answer does not hold a step up. Its tabs were not seen then.
        let now = match t.ribbon {
            true => Some(vec![]),
            false => blocking(move || native::tab_ids(pid, wid))
                .await
                .unwrap_or(None),
        };
        let front =
            blocking(move || native::front_app().0 == pid && native::main_window(pid) == wid)
                .await?;
        let lent = self.loan.lock().unwrap().is_some();
        let restored = brought_back(&t, wid, now.as_deref()).await?;
        if let Some(t) = TABS.lock().unwrap().get_mut(id) {
            t.restored.extend(restored);
            let alone = person().is_none_or(|p| p > t.at.elapsed());
            // A browser comes forward by itself with a page that is opened in it. Only what the
            // person did since the last look can have brought it there.
            if !lent && OPENING.lock().unwrap().is_empty() {
                t.in_front(front, !alone);
            }
            // They are in this very window: a tab that came up in it can be from them.
            let new = now.iter().flatten().any(|n| !t.seen.contains(n));
            t.theirs |= new && t.used && !alone;
            return Ok(t.look(now, step, alone));
        }
        Ok(false)
    }
    /// A page was opened. Its tab is written down already, or it is for the user: no link did it.
    pub async fn pages_known(&self) {
        let drafts: Vec<_> = DRAFTS.lock().unwrap().keys().cloned().collect();
        drafts.iter().for_each(|id| on_page(id, Did::Left, ""));
        let all: Vec<_> = {
            let tabs = TABS.lock().unwrap();
            let pages = tabs.iter().filter(|(_, t)| t.browser);
            pages.map(|(id, t)| (id.clone(), t.clone())).collect()
        };
        for (id, t) in all {
            let (pid, wid) = (t.pid, number(&id));
            let Ok(now) = blocking(move || native::tab_ids(pid, wid)).await else {
                continue;
            };
            let restored = brought_back(&t, wid, now.as_deref()).await;
            if let Some(t) = TABS.lock().unwrap().get_mut(&id) {
                t.restored.extend(restored.unwrap_or_default());
                match now {
                    Some(now) if t.seen.is_empty() && !t.blind => {
                        t.look(Some(now), false, true);
                    }
                    Some(now) => {
                        t.know(now);
                        t.late = None;
                    }
                    None => (t.blind, t.lost) = (true, true),
                }
            }
        }
    }
    /// Writes down in a window that is known whose this new page is. Returns the tabs it has now.
    async fn page_of(&self, id: &str, pid: u32, n: i64, mine: bool) -> Option<Vec<i64>> {
        let wid = number(id);
        let now = blocking(move || native::tab_ids(pid, wid)).await;
        let now = now.ok().flatten();
        let been = been_there(id);
        if let Some(t) = TABS.lock().unwrap().get_mut(id)
            && let Some(tab) = native::tab_id(n)
        {
            t.been |= been;
            t.opened(now.as_deref().unwrap_or_default(), tab, mine);
        }
        now
    }
    /// An agent opened a page in a window that was there. Links in it can open more.
    async fn page_in(&self, who: &str, app: &str, pid: u32, id: String, n: i64) {
        journal(who, app, pid, What::Tab(id.clone(), n));
        let seen = self.page_of(&id, pid, n, owns(who, &id)).await;
        let mut t = Tabs::new(pid, app);
        (t.theirs, t.step) = (true, false);
        // Without them all in it would be new at the next look.
        (t.blind, t.lost) = (seen.is_none(), seen.is_none());
        t.seen = seen.unwrap_or_default();
        TABS.lock().unwrap().entry(id).or_insert(t);
    }

    /// An app was opened. What came up with it can be closed again.
    pub fn launched(&self, r: &V, app: &str, before: &[V], wins: &[V], since: Since) {
        self.came_up(r, app, before, wins, since, true);
    }
    /// `sure`: a single new window can only be the one that was asked for.
    fn came_up(&self, r: &V, app: &str, before: &[V], wins: &[V], since: Since, sure: bool) {
        let who = string(&r["for"]);
        if r["show"] == true {
            // It is the user's now.
            give(wins.iter().map(|w| string(&w["windowId"]).to_owned()));
            let mut all = JOURNAL.lock().unwrap();
            if let Some(mine) = all.get_mut(who) {
                mine.retain(|o| wins.iter().all(|w| pid_of(w) != o.pid));
            }
            return;
        }
        let new: Vec<&V> = wins
            .iter()
            .filter(|w| made_since(before, since.newest, w))
            .collect();
        let Some(first) = new.first() else { return };
        let pid = pid_of(first);
        let name = if string(&first["app"]).is_empty() {
            app
        } else {
            string(&first["app"])
        };
        let ids = || {
            new.iter()
                .map(|w| string(&w["windowId"]).to_owned())
                .collect::<Vec<_>>()
        };
        let age = native::app_age(pid);
        if age.is_some_and(|a| a < since.elapsed() + Duration::from_secs(1)) {
            journal(who, name, pid, What::App(ids()));
            let mut started = STARTED.lock().unwrap();
            started.retain(|p, _| cfg!(windows) || native::app_runs(*p));
            started.insert(pid, who.to_owned());
        }
        // More than one is what the user had open in it the last time.
        if let [one] = ids().as_slice()
            && sure
        {
            journal(who, name, pid, What::Window(one.clone()));
            let asked = string(&r["app"]);
            let page = validation::web_address(asked) || validation::windows_path(asked);
            if let Some(t) = TABS.lock().unwrap().get_mut(one) {
                t.bare = !page;
            }
        }
    }
    /// A step of an agent made this window come up.
    async fn note(&self, r: &V) -> Result<V> {
        let id = string(&r["windowId"]);
        if r["show"] == true {
            // The user wants to have it. It is theirs from now on.
            give([id.to_owned()]);
            if let Some(t) = TABS.lock().unwrap().get_mut(id) {
                t.links.clear();
            }
            let mut all = JOURNAL.lock().unwrap();
            if let Some(mine) = all.get_mut(string(&r["for"])) {
                let pid = mine.iter().find_map(|o| match &o.what {
                    What::Window(w) | What::Tab(w, _) if w == id => Some(o.pid),
                    What::App(first) if first.iter().any(|w| w == id) => Some(o.pid),
                    _ => None,
                });
                mine.retain(|o| match &o.what {
                    What::Window(w) | What::Tab(w, _) => w != id,
                    What::App(_) => Some(o.pid) != pid,
                });
            }
            return Ok(json!({"ok":true}));
        }
        let wins = self.live_windows().await?;
        // One with the name of the file that was opened is that file, however long its app took.
        if self.by_itself(id) && !(r["asked"] == true && self.not_by_itself(id)) {
            return Ok(json!({"ok":true}));
        }
        if let Some(w) = wins.iter().find(|w| w["windowId"] == id)
            && !protected(w)
        {
            if r["maybe"] == true {
                let mut all = UNSURE.lock().unwrap();
                let mine = all.entry(string(&r["for"]).to_owned()).or_default();
                mine.truncate(15);
                mine.push((id.to_owned(), pid_of(w)));
                return Ok(json!({"ok":true}));
            }
            let (who, app, pid) = (string(&r["for"]), string(&w["app"]), pid_of(w));
            if let Some(mine) = UNSURE.lock().unwrap().get_mut(who) {
                mine.retain(|(other, _)| other != id);
            }
            if native::app_age(pid).is_some_and(|a| a < Duration::from_secs(12)) {
                journal(who, app, pid, What::App(vec![id.to_owned()]));
            }
            journal(who, app, pid, What::Window(id.to_owned()));
        }
        Ok(json!({"ok":true}))
    }
    /// Closes what this agent opened, the newest first, and nothing else.
    pub async fn tidy(&self, r: &V) -> Result<V> {
        if r["action"] == "note" {
            return self.note(r).await;
        }
        // One at a time: the last agent in an app is the one that closes it.
        static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _one = ONE.lock().await;
        self.pages_after(true).await?;
        // One that belongs to the user stays.
        #[cfg(windows)]
        let _ = self.which_app().await;
        let who = string(&r["for"]).to_owned();
        // The agent forgot it: nobody is there to answer a question.
        let alone_now = r["alone"] == true;
        let keep = string(&r["keep"]).trim().to_lowercase();
        let taken: Vec<&str> = r["skip"]
            .as_array()
            .map(|a| a.iter().map(string).collect())
            .unwrap_or_default();
        let mut wins = self.live_windows().await?;
        self.windows_came(&wins);
        forget_gone(&wins);
        let mut mine = JOURNAL.lock().unwrap().remove(&who).unwrap_or_default();
        // Only this window, before the task is over. The rest stays written down.
        let only = string(&r["only"]);
        let (mine, others) = if only.is_empty() {
            (mine, vec![])
        } else {
            let of_it =
                |o: &Opened| matches!(&o.what, What::Window(w) | What::Tab(w, _) if w == only);
            let others: Vec<_> = mine.extract_if(.., |o| !of_it(o)).collect();
            if mine.is_empty() {
                JOURNAL.lock().unwrap().insert(who, others);
                bail!(
                    "Nothing was closed: you did not open window {only}. Its user did, or another agent."
                );
            }
            (mine, others)
        };
        let title = |wins: &[V], o: &Opened| match &o.what {
            What::Window(id) | What::Tab(id, _) => wins
                .iter()
                .find(|w| w["windowId"] == id.as_str() && same_program(w, o.pid, &o.app))
                .map(|w| {
                    match &o.what {
                        What::Tab(_, n) => native::tab_title(number(id), *n),
                        _ => None,
                    }
                    .unwrap_or_else(|| string(&w["title"]).to_owned())
                }),
            What::App(_) => Some(String::new()),
        };
        // Everything, as the user asked for that.
        let all = keep == "*";
        let called = |t: &str| {
            let t = t.to_lowercase();
            !t.is_empty() && (t.contains(&keep) || keep.contains(&t))
        };
        let kept = |wins: &[V], o: &Opened| {
            all || !keep.is_empty()
                && (o.app.to_lowercase().contains(&keep)
                    || title(wins, o).is_some_and(|t| called(&t))
                    || matches!(&o.what, What::Window(id) | What::Tab(id, _) if *id == keep))
        };
        // A window has only the name of the page that it shows. The one to keep can be behind that.
        let mut behind: Vec<(u32, String, i64, String)> = vec![];
        for o in mine.iter().filter(|_| !all && !keep.is_empty()) {
            let What::Window(id) = &o.what else { continue };
            if !validation::browser(&o.app) || wins.iter().all(|w| w["windowId"] != id.as_str()) {
                continue;
            }
            self.look_at_tabs(id, false).await?;
            let tabs = TABS.lock().unwrap().get(id).cloned();
            let known = |tab: &i64| {
                let is = |o: &Opened| matches!(&o.what, What::Tab(_, n) if native::tab_id(*n) == Some(*tab));
                mine.iter().any(is)
            };
            for tab in tabs.into_iter().flat_map(Tabs::closing) {
                let (pid, wid) = (o.pid, number(id));
                let name = blocking(move || {
                    let n = native::tab_by(pid, wid, tab)?;
                    let name = native::tab_title(wid, n);
                    native::tab_forget(n);
                    name
                });
                if let Some(name) = name.await?.filter(|n| called(n) && !known(&tab)) {
                    behind.push((pid, id.clone(), tab, format!("{} ({name})", o.app)));
                }
            }
        }
        // Something of the user stays anyway, and so does a file on their disk.
        let of_user = || {
            keep.contains(['/', '\\'])
                || wins.iter().any(|w| {
                    let title = string(&w["title"]).to_lowercase();
                    title.chars().count() > 3 && keep.contains(&title)
                        || w["windowId"] == keep
                        || string(&w["app"]).to_lowercase() == keep
                })
        };
        if !keep.is_empty()
            && !mine.is_empty()
            && !mine.iter().any(|o| kept(&wins, o))
            && behind.is_empty()
            && !of_user()
        {
            let name = |o: &Opened| match title(&wins, o).filter(|t| !t.is_empty()) {
                Some(t) => format!("{} ({t})", o.app),
                None => o.app.clone(),
            };
            let has: Vec<_> = mine.iter().map(name).collect();
            JOURNAL.lock().unwrap().insert(who, mine);
            bail!(
                "Nothing was closed: you opened nothing called \"{}\". You opened: {}.",
                string(&r["keep"]),
                has.join(", ")
            );
        }
        let (mut closed, mut asks, mut open, mut rest) = (vec![], vec![], vec![], vec![]);
        let mut stay = vec![];
        // Apps in which something stays open, and tabs that do: their window stays with them.
        let mut stays = std::collections::HashSet::new();
        let mut tabs_stay: Vec<(String, i64)> = vec![];
        for (pid, id, tab, label) in behind {
            stays.insert(pid);
            stay.push(id.clone());
            tabs_stay.push((id, tab));
            open.push(label);
        }
        // Windows in which links can have opened more.
        let mut pages: Vec<(String, u32, String)> = vec![];
        // Apps last: they can only quit when their windows are gone.
        let (apps, mut things): (Vec<_>, Vec<_>) = mine
            .into_iter()
            .rev()
            .partition(|o| matches!(o.what, What::App(_)));
        // In an app it started while nobody used the computer, every window came from its steps.
        for o in &apps {
            let What::App(first) = &o.what else { continue };
            let stays = |w: &V| {
                [&w["app"], &w["title"], &w["windowId"]]
                    .iter()
                    .any(|t| string(t).to_lowercase().contains(&keep))
            };
            if all || !keep.is_empty() && wins.iter().any(|w| pid_of(w) == o.pid && stays(w)) {
                continue;
            }
            let own = STARTED.lock().unwrap().get(&o.pid) == Some(&who);
            let alone = native::app_age(o.pid).is_some_and(|a| person().is_none_or(|p| p > a));
            if !own || !alone || app_of_another(&who, o.pid.into()) {
                continue;
            }
            for w in wins.iter().filter(|w| pid_of(w) == o.pid) {
                let id = string(&w["windowId"]);
                let known = GIVEN.lock().unwrap().contains(id)
                    || first.iter().any(|f| f == id)
                    || things
                        .iter()
                        .any(|t| matches!(&t.what, What::Window(i) | What::Tab(i, _) if i == id));
                if !known {
                    things.push(Opened {
                        what: What::Window(id.to_owned()),
                        ..o.clone()
                    });
                }
            }
        }
        for o in things.into_iter().chain(apps) {
            let Some(name) = title(&wins, &o) else {
                continue; // Gone already.
            };
            let tab = match &o.what {
                What::Tab(id, n) => native::tab_id(*n).map(|tab| (id.clone(), tab)),
                _ => None,
            };
            let label = if name.is_empty() {
                o.app.clone()
            } else {
                format!("{} ({name})", o.app)
            };
            let pid = o.pid;
            let ids = match &o.what {
                What::Window(id) | What::Tab(id, _) => std::slice::from_ref(id),
                What::App(first) => first.as_slice(),
            };
            for id in ids {
                if pages.iter().all(|(known, ..)| known != id) {
                    pages.push((id.clone(), pid, o.app.clone()));
                }
            }
            // An app without a window is nothing to keep.
            let bare = matches!(o.what, What::App(_)) && wins.iter().all(|w| pid_of(w) != pid);
            // A window has the name of the page that it shows. When only that is to be kept, the
            // other pages of the agent in it go.
            let page_only = |id: &String| {
                let whole = all || *id == keep || o.app.to_lowercase().contains(&keep);
                !whole && tabs_stay.iter().any(|(w, _)| w == id)
            };
            let page_only = matches!(&o.what, What::Window(id) if page_only(id));
            if kept(&wins, &o) && !bare && !page_only {
                stays.insert(pid);
                if let What::Window(id) | What::Tab(id, _) = &o.what {
                    stay.push(id.clone());
                }
                tabs_stay.extend(tab);
                if !name.is_empty() {
                    open.push(label);
                }
                continue;
            }
            self.check()?;
            match &o.what {
                What::Window(id) | What::Tab(id, _) => {
                    let shown = wins.iter().find(|w| w["windowId"] == id.as_str());
                    let key = match &o.what {
                        What::Tab(_, n) => key_of(id, Some(*n)),
                        _ => id.clone(),
                    };
                    let theirs = taken.iter().any(|t| *t == id.as_str() || *t == key);
                    if shown.is_none_or(protected) || theirs {
                        stays.insert(pid);
                        tabs_stay.extend(tab);
                        open.push(label);
                        continue;
                    }
                    if tab.is_none() && asks.iter().any(|a: &V| a["windowId"] == id.as_str()) {
                        // One of its tabs waits for an answer, and goes first.
                        rest.push(o);
                        continue;
                    }
                    let wid = number(id);
                    let own_stay = tabs_stay.iter().filter(|(w, _)| w == id);
                    let own_stay: Vec<i64> = own_stay.map(|(_, tab)| *tab).collect();
                    let gone = if let What::Tab(_, n) = &o.what {
                        let n = *n;
                        if used(id) && blocking(move || native::tab_on(pid, wid, n)).await? {
                            native::tab_forget(n);
                            stays.insert(pid);
                            tabs_stay.extend(tab);
                            open.push(format!("{label}, as the user went to it"));
                            continue;
                        }
                        let gone = self.close_tab(pid, id, n, alone_now).await;
                        // The tab behind it gives the window its name now.
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        wins = self.live_windows().await?;
                        gone
                    } else if let more = self.look_at_tabs(id, false).await?
                        && (more || !own_stay.is_empty())
                        && (!used(id) || validation::browser(&o.app))
                    {
                        // The user opened more in it, or one of its pages stays. Only the other
                        // pages of the agent go, and not the one that they look at.
                        let tabs = TABS.lock().unwrap().get(id).cloned();
                        let own = tabs.filter(|t| t.browser).map(Tabs::closing);
                        let own = own.into_iter().flatten();
                        for tab in own.filter(|tab| !own_stay.contains(tab)) {
                            let n = blocking(move || native::tab_by(pid, wid, tab)).await?;
                            let Some(n) = n else { continue };
                            if used(id) && blocking(move || native::tab_on(pid, wid, n)).await? {
                                native::tab_forget(n);
                            } else if self.close_tab(pid, id, n, alone_now).await {
                                closed.push(format!("a tab in {}", o.app));
                            }
                        }
                        // The page that stays was named already.
                        if more {
                            open.push(format!("{label}, as the user has more open in it"));
                        }
                        stays.insert(pid);
                        continue;
                    } else if used(id) {
                        // They went to it, and can have begun something in it.
                        stays.insert(pid);
                        open.push(format!("{label}, as the user went to it"));
                        continue;
                    } else {
                        // A question from last time is still there: closing again adds nothing.
                        // The one of the window before it is only just going away.
                        let asked = still_asks(pid, wid).await?;
                        !asked && self.close_window(&mut wins, pid, id, alone_now).await?
                    };
                    if gone {
                        closed.push(label);
                    } else {
                        asks.push(json!({"windowId":id,"app":o.app,"title":name}));
                        rest.push(o);
                    }
                }
                What::App(first) => {
                    let theirs = |w: &V| {
                        pid_of(w) == pid && taken.contains(&string(&w["windowId"])) && alone_now
                    };
                    if !native::app_runs(pid) || stays.contains(&pid) || wins.iter().any(theirs) {
                        continue;
                    }
                    let left = |wins: &[V]| {
                        wins.iter()
                            .filter(|w| pid_of(w) == pid)
                            .cloned()
                            .collect::<Vec<_>>()
                    };
                    // A closed window can still be in the list for a moment.
                    let mut has = left(&wins);
                    for _ in 0..4 {
                        if has.is_empty() {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(150)).await;
                        wins = self.live_windows().await?;
                        has = left(&wins);
                    }
                    let old = |w: &V| first.iter().any(|id| w["windowId"] == id.as_str());
                    // Who did nothing since it came up cannot be in it.
                    let theirs = person().is_some_and(|t| {
                        t < AT_WORK && native::app_age(pid).is_none_or(|age| t < age)
                    });
                    if !has
                        .iter()
                        .all(|w| old(w) && !(theirs && w["focused"] == true))
                    {
                        // It can still go when its last window is gone.
                        let asked = asks.iter().any(|a| a["app"] == o.app.as_str());
                        let in_it = has.iter().all(old);
                        match hand_on(&who, o) {
                            Some(o) => {
                                rest.push(o);
                                if !asked && in_it {
                                    open.push(format!("{label}, as the user is in it"));
                                } else if !asked {
                                    open.push(label);
                                }
                            }
                            None => open.push(format!("{label}, as another agent works in it")),
                        }
                        continue;
                    }
                    // A browser can bring back its last windows, and the user went on in them.
                    let mut theirs = false;
                    for w in &has {
                        theirs |= self.look_at_tabs(string(&w["windowId"]), false).await?;
                    }
                    if theirs {
                        open.push(format!("{label}, as the user has more open in it"));
                        continue;
                    }
                    if blocking(move || native::app_quit(pid)).await? {
                        let start = Instant::now();
                        while native::app_runs(pid) && start.elapsed() < Duration::from_secs(3) {
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                        closed.push(format!("{} itself", o.app));
                    }
                }
            }
        }
        for (id, pid, app) in pages {
            let shown = wins.iter().find(|w| w["windowId"] == id.as_str());
            let others = JOURNAL
                .lock()
                .unwrap()
                .values()
                .flatten()
                .any(|o| matches!(&o.what, What::Window(w) | What::Tab(w, _) if *w == id));
            let shared = |list: &V| {
                list.as_array()
                    .is_some_and(|l| l.iter().any(|w| *w == id.as_str()))
            };
            if shown.is_none_or(protected) || others || shared(&r["skip"]) || shared(&r["shared"]) {
                continue;
            }
            if !keep.is_empty() && open.iter().any(|o| o.starts_with(&app)) {
                // What was opened next to it can belong to it.
                if let Some(t) = TABS.lock().unwrap().get_mut(&id) {
                    t.links.clear();
                }
                continue;
            }
            self.look_at_tabs(&id, false).await?;
            let tabs = TABS.lock().unwrap().get(&id).cloned();
            let links = tabs.filter(|t| t.browser).map(|t| t.links);
            for tab in links.into_iter().flatten() {
                self.check()?;
                let wid = number(&id);
                let n = blocking(move || native::tab_by(pid, wid, tab)).await?;
                let Some(n) = n else { continue };
                if used(&id) && blocking(move || native::tab_on(pid, wid, n)).await? {
                    native::tab_forget(n);
                } else if self.close_tab(pid, &id, n, alone_now).await {
                    closed.push(format!("a tab in {app}"));
                }
            }
        }
        if alone_now {
            // Unsaved work stays as it was, and is the user's now.
            for ask in &asks {
                let id = string(&ask["windowId"]).to_owned();
                let pid = wins
                    .iter()
                    .find(|w| w["windowId"] == id.as_str())
                    .map(pid_of);
                let wid = number(&id);
                if let Some(pid) = pid {
                    blocking(move || native::stay(pid, wid)).await?;
                }
                stay.push(id);
            }
            rest.clear();
        }
        give(stay.iter().cloned());
        VISITED.lock().unwrap().retain(|k| {
            let id = k.split('#').next().unwrap_or_default();
            wins.iter().any(|w| w["windowId"] == id)
        });
        DRAFTS
            .lock()
            .unwrap()
            .retain(|id, _| wins.iter().any(|w| w["windowId"] == id.as_str()));
        GIVEN
            .lock()
            .unwrap()
            .retain(|id| wins.iter().any(|w| w["windowId"] == id.as_str()));
        rest.reverse();
        rest.splice(..0, others);
        if !rest.is_empty() {
            JOURNAL.lock().unwrap().insert(who.clone(), rest);
        }
        // What is left in a window is the user's, once no agent has anything in it any more.
        let used: Vec<String> = {
            let all = JOURNAL.lock().unwrap();
            let ids = all.values().flatten().flat_map(|o| match &o.what {
                What::Window(id) | What::Tab(id, _) => vec![id.clone()],
                What::App(first) => first.clone(),
            });
            ids.collect()
        };
        TABS.lock()
            .unwrap()
            .retain(|id, _| used.contains(id) && wins.iter().any(|w| w["windowId"] == id.as_str()));
        if taken.is_empty() && asks.is_empty() {
            system::ax_rest_soon();
        }
        let mut done = json!({"ok":true,"closed":closed,"asks":asks,"open":open,"kept":stay});
        if !only.is_empty() {
            return Ok(done);
        }
        let seen = UNSURE.lock().unwrap().remove(&who).unwrap_or_default();
        let unsure: Vec<_> = wins
            .iter()
            .filter(|w| {
                seen.iter()
                    .any(|(id, pid)| w["windowId"] == id.as_str() && pid_of(w) == *pid)
                    && !of_another(&who, string(&w["windowId"]))
                    && !app_of_another(&who, pid_of(w).into())
            })
            .map(|w| json!({"windowId":w["windowId"],"app":w["app"],"title":w["title"]}))
            .collect();
        if !unsure.is_empty() {
            done["unsure"] = json!(unsure);
        }
        Ok(done)
    }
    /// Looks whether an agent left something behind. `tick`: how long ago the last look was.
    pub async fn leftovers(&self, tick: Duration) {
        static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let agents: Vec<String> = {
            let all = JOURNAL.lock().unwrap();
            let here = all.keys().filter(|who| !who.starts_with("remote "));
            here.cloned().collect()
        };
        let Ok(_one) = ONE.try_lock() else { return };
        for who in agents {
            let _ = self.left_behind(&who, tick).await;
        }
    }
    /// Every second while agents have something open: what the person goes to is theirs from then
    /// on, also when they are there for a moment only.
    pub async fn glance(&self) {
        let busy = self.last.lock().unwrap().elapsed() < Duration::from_secs(2);
        let at = person().filter(|p| *p < Duration::from_secs(3));
        // A window that Zoop has in front for a step was not chosen by them.
        let lent = self.loan.lock().unwrap().is_some();
        let Some(at) = at.filter(|_| !lent) else {
            return;
        };
        let quiet = QUIET.lock().unwrap().clone();
        let done = |who: &String| quiet.get(who).is_none_or(|q| at < q.since.elapsed());
        let mine: Vec<Opened> = {
            let all = JOURNAL.lock().unwrap();
            let all = all.iter().filter(|(who, _)| done(who));
            all.flat_map(|(_, o)| o.clone()).collect()
        };
        if let Ok(Some(key)) = blocking(move || shown(&mine, busy)).await {
            visited(key);
        }
    }
    async fn left_behind(&self, who: &str, tick: Duration) -> Result<()> {
        let mine = JOURNAL.lock().unwrap().get(who).cloned();
        let mine = mine.unwrap_or_default();
        let known = QUIET.lock().unwrap().get(who).copied();
        // Known from before Zoop was started again.
        let Some(quiet) = known else {
            stepped(who);
            return Ok(());
        };
        let has = mine.clone();
        let front =
            blocking(move || (shown(&has, false), has.iter().any(|o| native::plays(o.pid))));
        let (at, plays) = front.await?;
        let idle = quiet.since.elapsed();
        // They did something since the last look, and after the last step of the agent.
        if person().is_some_and(|p| p < tick && p < idle) {
            match &at {
                Some(key) => visited(key.clone()),
                None => {
                    if let Some(q) = QUIET.lock().unwrap().get_mut(who) {
                        q.elsewhere += tick;
                    }
                }
            }
        }
        if plays || !forgotten(idle, quiet.elsewhere, at.is_some()) {
            return Ok(());
        }
        let _turn = self.exclusive().await;
        self.check()?;
        let now = QUIET.lock().unwrap().get(who).map(|q| q.since);
        if now != Some(quiet.since) {
            return Ok(()); // It is back.
        }
        // A page that took its time to send.
        for w in self.live_windows().await? {
            page_now(string(&w["windowId"]), string(&w["title"]), None, false);
        }
        let mut skip: Vec<String> = VISITED.lock().unwrap().iter().cloned().collect();
        skip.extend(DRAFTS.lock().unwrap().keys().cloned());
        give(skip.iter().filter(|k| !k.contains('#')).cloned());
        let ask = json!({"op":"tidy","for":who,"skip":skip,"alone":true});
        self.tidy(&ask).await?;
        save();
        QUIET.lock().unwrap().remove(who);
        Ok(())
    }
    /// The window went away. False as soon as it asks something first.
    async fn gone(&self, wins: &mut Vec<V>, pid: u32, id: &str) -> Result<bool> {
        let wid = number(id);
        for _ in 0..12 {
            tokio::time::sleep(Duration::from_millis(150)).await;
            *wins = self.live_windows().await?;
            if wins.iter().all(|w| w["windowId"] != id) {
                return Ok(true);
            }
            if blocking(move || native::window_asks(pid, wid)).await? {
                break;
            }
        }
        Ok(false)
    }
    /// Safari asks for each tab with typed text, one after the other. After an answer, or without
    /// any question, its window can still be there with an empty page, and is told to close again.
    /// `alone`: no agent asked for it, so nothing is answered.
    async fn close_window(
        &self,
        wins: &mut Vec<V>,
        pid: u32,
        id: &str,
        alone: bool,
    ) -> Result<bool> {
        let wid = number(id);
        let alone = alone || been_there(id);
        let asks = move || native::window_asks(pid, wid);
        // Other apps can have a question in the window that is not seen as one. Told to close a second
        // time, they could throw away what was typed.
        let safari = |w: &V| w["windowId"] == id && w["app"] == "Safari";
        let again = cfg!(target_os = "macos") && wins.iter().any(safari);
        let (mut told, start) = (0, Instant::now());
        let mut tries = 0;
        while start.elapsed() < Duration::from_secs(12) {
            self.check()?;
            if blocking(asks).await? {
                if alone {
                    return Ok(false);
                }
                // It comes up without its buttons, and the last one takes a moment to go away.
                if !blocking(move || native::leave_page(pid, wid)).await? {
                    tries += 1;
                    if tries > 8 {
                        return Ok(false);
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    continue;
                }
                tries = 0;
            } else {
                // The person can have gone to it meanwhile.
                if told == 4 || told > 0 && (!again || used(id)) {
                    return Ok(false);
                }
                if !blocking(move || native::window_close(pid, wid)).await? {
                    return self.gone(wins, pid, id).await;
                }
                told += 1;
            }
            if self.gone(wins, pid, id).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }
    /// `alone`: no agent asked for it, so a question of the page is not answered.
    async fn close_tab(&self, pid: u32, id: &str, n: i64, alone: bool) -> bool {
        let wid = number(id);
        let alone = alone || been_there(id);
        let asked = still_asks(pid, wid).await.unwrap_or(true);
        let close = move || native::tab_close(pid, wid, n);
        let mut done = blocking(close).await.unwrap_or(-2);
        if done == -1 && self.pause().await.is_ok() {
            // The person can have gone to another tab meanwhile.
            done = blocking(close).await.unwrap_or(-2);
        }
        if done == -1 {
            // It is the one shown, and has no button of its own.
            let key = if cfg!(target_os = "macos") {
                "cmd+w"
            } else {
                "ctrl+w"
            };
            let press = json!({"op":"press","windowId":id,"key":key,"tab":n});
            done = -3;
            if self.one(&press).await.is_ok() {
                done = -2;
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        }
        // It was told to. A slow browser takes a moment, or asks before a page with typed text goes.
        let mut left = false;
        for _ in 0..12 {
            if done != -2 {
                break;
            }
            // With the last tab goes the window.
            let there = move || native::window_there(wid) && native::tab_there(pid, wid, n);
            if !blocking(there).await.unwrap_or(true) {
                done = 1;
                break;
            }
            let asks = blocking(move || native::window_asks(pid, wid)).await;
            if !left && asks.unwrap_or(true) {
                // What the user wrote in there is theirs to give up, and so is any other question.
                if alone || asked || used(id) {
                    break;
                }
                let leave = move || native::leave_page(pid, wid);
                left = blocking(leave).await.unwrap_or(false);
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if done >= 0 {
            native::tab_forget(n);
        }
        done >= 0
    }
    /// One more window of an app that runs, for this agent, the way a person gets one: File > New.
    #[cfg(target_os = "macos")]
    pub async fn one_more(&self, r: &V, app: &str, pid: u32) -> Result<Option<V>> {
        let of = |wins: Vec<V>| -> Vec<V> {
            let mut wins = wins;
            wins.retain(|w| pid_of(w) == pid && w["accessible"] != false);
            wins
        };
        // One that could not be read for a moment is not new either.
        let (before, since) = (self.live_windows().await?, Since::now());
        // In these it is always one more window or document, whatever it is called there.
        const PLAIN: [&str; 9] = [
            "Finder",
            "TextEdit",
            "Pages",
            "Numbers",
            "Keynote",
            "Terminal",
            "Microsoft Word",
            "Microsoft Excel",
            "Microsoft PowerPoint",
        ];
        let by_name = !validation::browser(app) && !PLAIN.contains(&app);
        if !blocking(move || native::new_window(pid, by_name)).await? {
            return Ok(None);
        }
        while since.elapsed() < Duration::from_secs(5) {
            tokio::time::sleep(Duration::from_millis(60)).await;
            let wins = of(self.live_windows().await?);
            let new = |w: &&V| made_since(&before, since.newest, w);
            let Some(w) = wins.iter().find(new).cloned() else {
                continue;
            };
            self.came_up(r, app, &before, &wins, since, true);
            return Ok(Some(w));
        }
        Ok(None)
    }
    /// A new window of this browser for an agent, and whether it goes to the page already. Else the
    /// page has to be opened, and then comes up in there.
    #[cfg(target_os = "macos")]
    pub async fn own_window(&self, r: &V, app: &str, pid: u32) -> Result<Option<(V, bool)>> {
        let Some(w) = self.one_more(r, app, pid).await? else {
            return Ok(None);
        };
        let id = number(string(&w["windowId"]));
        // Its address bar takes a moment to be there.
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(4) {
            let address = string(&r["app"]).to_owned();
            if blocking(move || native::go_to(pid, id, &address)).await? == Went::There {
                return Ok(Some((w, true)));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Ok(Some((w, false)))
    }
    /// The person goes on in front of it, and its pages still tell what is on them.
    #[cfg(target_os = "macos")]
    pub async fn keep_in_sight(&self, w: &V) -> Result<()> {
        let (pid, wid) = (pid_of(w), number(string(&w["windowId"])));
        // A new window can take a moment until it can be asked.
        for wait in [0, 100, 200, 400] {
            tokio::time::sleep(Duration::from_millis(wait)).await;
            if blocking(move || native::peek(pid, wid)).await? {
                break;
            }
        }
        Ok(())
    }
    /// The window of this agent that shows this page now.
    pub async fn page_there(&self, r: &V, wins: &[V]) -> Result<Option<V>> {
        for w in wins
            .iter()
            .filter(|w| owns(string(&r["for"]), string(&w["windowId"])))
        {
            let (pid, wid) = (pid_of(w), number(string(&w["windowId"])));
            let at = blocking(move || native::page(pid, wid)).await?;
            if at.is_some_and(|(at, _)| same_page(&at, string(&r["app"]))) {
                return Ok(Some(w.clone()));
            }
        }
        Ok(None)
    }
    /// The browser window that shows the page just opened, and how it can be closed again.
    pub async fn page_opened(
        &self,
        r: &V,
        before: &[V],
        wins: &[V],
        pids: &[u32],
        since: Since,
    ) -> Result<Option<V>> {
        let new: Vec<&V> = wins
            .iter()
            .filter(|w| w["accessible"] != false && made_since(before, since.newest, w))
            .collect();
        let (own, show) = (string(&r["for"]).to_owned(), r["show"] == true);
        // The first window of a browser that was not open can be one of the last time.
        let first = !before
            .iter()
            .any(|w| new.iter().any(|n| n["pid"] == w["pid"]));
        if let [one] = new.as_slice()
            && (!first || since.elapsed() > Duration::from_millis(4500))
        {
            if !show {
                let id = string(&one["windowId"]).to_owned();
                let (pid, wid) = (pid_of(one), number(&id));
                // With one page in it, nothing came back from the last time. Safari shows no tabs
                // when there is one: then it has to be the page asked for, which can take a while.
                let (mut sure, start) = (!first, Instant::now());
                while !sure {
                    let tabs = blocking(move || native::tab_ids(pid, wid)).await?;
                    sure = tabs.as_ref().is_some_and(|t| t.len() == 1);
                    let bare = tabs.as_ref().is_some_and(Vec::is_empty);
                    if sure || !bare && tabs.is_some() || bare && one["app"] != "Safari" {
                        break;
                    }
                    let mut web = false;
                    if bare && let Some((at, _)) = blocking(move || native::page(pid, wid)).await? {
                        sure = same_page(&at, string(&r["app"]));
                        web = at.starts_with("http");
                    }
                    let most = Duration::from_secs(if bare && !web { 9 } else { 3 });
                    if sure || start.elapsed() > most {
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                self.came_up(r, string(&one["app"]), before, wins, since, sure);
                self.look_at_tabs(&id, false).await?;
                if !sure {
                    // Until its page is loaded. What stays like this is told at the end.
                    let mut all = UNSURE.lock().unwrap();
                    let mine = all.entry(own.clone()).or_default();
                    mine.retain(|(other, _)| *other != id);
                    mine.push((id, pid));
                }
            } else {
                give([string(&one["windowId"]).to_owned()]);
            }
            return Ok(Some((*one).clone()));
        }
        let new_tab = async || {
            let all = pids.to_vec();
            blocking(move || {
                let tabs: Vec<_> = all
                    .into_iter()
                    .filter_map(|p| native::tab_opened(p).map(|(wid, n)| (p, wid, n)))
                    .collect();
                <[_; 1]>::try_from(tabs).ok().map(|[tab]| tab)
            })
            .await
        };
        if new.is_empty()
            && let Some(tab) = new_tab().await?
        {
            return Ok(self.tab_came(&own, show, tab, wins).await);
        }
        // A browser that was not open brings back the windows of the last time as well. Or it used
        // the empty tab it had, and only a title changed. Then the address tells.
        let changed = |w: &&V| {
            before
                .iter()
                .all(|b| b["windowId"] != w["windowId"] || b["title"] != w["title"])
        };
        if !new.is_empty() || since.elapsed() > Duration::from_millis(700) {
            let mut fits = vec![];
            for w in wins.iter().filter(changed) {
                // Its window is not all there yet, and then nobody can say how to close it again.
                if w["accessible"] == false && since.elapsed() < Duration::from_secs(2) {
                    continue;
                }
                let (pid, wid) = (pid_of(w), number(string(&w["windowId"])));
                let at = blocking(move || {
                    if first {
                        system::ax_wake(pid, wid);
                    }
                    native::page(pid, wid)
                })
                .await?;
                if at.is_some_and(|(at, _)| same_page(&at, string(&r["app"]))) {
                    fits.push(w.clone());
                }
            }
            if let [one] = fits.as_slice() {
                // Also one that could not be asked about.
                if made_since(before, since.newest, one) {
                    self.came_up(r, string(&one["app"]), before, wins, since, false);
                    let brought = !before.iter().any(|w| w["pid"] == one["pid"]);
                    if !show {
                        let id = string(&one["windowId"]).to_owned();
                        let (pid, wid) = (pid_of(one), number(&id));
                        // It can be a new tab in a window that was brought back.
                        let tab = blocking(move || {
                            let more = native::tab_ids(pid, wid).is_none_or(|t| t.len() > 1);
                            more.then(|| native::tab_shown(pid, wid))
                        });
                        let app = string(&one["app"]);
                        match tab.await? {
                            None => journal(&own, app, pid, What::Window(id)),
                            Some(Some(n)) => self.page_in(&own, app, pid, id, n).await,
                            // The browser was there, so nothing came back from the last time.
                            Some(None) if !brought => {
                                journal(&own, app, pid, What::Window(id));
                            }
                            Some(None) => {}
                        }
                    }
                } else if let Some(tab) = new_tab().await? {
                    // It was slow to show its new tab.
                    return Ok(self.tab_came(&own, show, tab, wins).await);
                }
                return Ok(Some(one.clone()));
            }
        }
        Ok(None)
    }
    /// The browser came up with more pages than the one that was opened: its own news, or those of
    /// the last time. Only the page that was asked for is the agent's, and it is loaded now.
    pub async fn page_beside(&self, r: &V, shown: &V) -> Result<()> {
        let (own, id) = (string(&r["for"]), string(&shown["window"]["windowId"]));
        let pid = pid_of(&shown["window"]);
        let here = |(other, _): &(String, u32)| other == id;
        let unsure = UNSURE
            .lock()
            .unwrap()
            .get(own)
            .is_some_and(|w| w.iter().any(here));
        if !unsure || shown["loaded"] != true {
            return Ok(());
        }
        let (asked, url) = (string(&r["app"]), string(&shown["url"]).to_owned());
        let host = |a: &str| {
            let host = a.split("://").nth(1)?.split(['/', '?', '#']).next()?;
            Some(host.trim_start_matches("www.").to_lowercase())
        };
        if !same_page(&url, asked) && host(&url) != host(asked) {
            return Ok(());
        }
        let wid = number(id);
        let tab = blocking(move || {
            let (at, _) = native::page(pid, wid)?;
            same_page(&at, &url).then(|| native::tab_shown(pid, wid))?
        });
        if let Some(n) = tab.await? {
            let app = string(&shown["window"]["app"]);
            self.page_in(own, app, pid, id.to_owned(), n).await;
            if let Some(mine) = UNSURE.lock().unwrap().get_mut(own) {
                mine.retain(|w| !here(w));
            }
        }
        Ok(())
    }
    /// The new tab of a page that was opened in a window that was there. The window now.
    async fn tab_came(
        &self,
        own: &str,
        show: bool,
        (pid, wid, n): (u32, usize, i64),
        wins: &[V],
    ) -> Option<V> {
        let id = format!("w-{wid}");
        let w = wins.iter().find(|w| w["windowId"] == id.as_str())?;
        if show {
            self.page_of(&id, pid, n, false).await;
            native::tab_forget(n);
        } else {
            self.page_in(own, string(&w["app"]), pid, id, n).await;
        }
        Some(w.clone())
    }
    /// Its address once it is loaded. Slow sites get some seconds. A browser that nobody read for a
    /// while describes all its pages first, and tells nothing of this one until it is done.
    pub async fn page_ready(&self, w: &V, own: bool) -> Result<(String, bool)> {
        let (pid, wid) = (pid_of(w), number(string(&w["windowId"])));
        #[cfg(windows)]
        let _ = own;
        let start = Instant::now();
        let mut last = String::new();
        for i in 0.. {
            self.check()?;
            // Chrome tells nothing of a page behind other windows until it is asked for it.
            if last.is_empty() && i % 8 == 0 {
                blocking(move || {
                    // It did not answer yet when its window came up.
                    #[cfg(target_os = "macos")]
                    if own {
                        native::peek(pid, wid);
                    }
                    system::ax_wake(pid, wid);
                })
                .await?;
            }
            let (at, loaded) = blocking(move || native::page(pid, wid))
                .await?
                .unwrap_or_default();
            let page =
                at.starts_with("http") || at.starts_with("file:") || crate::engine::news(&at);
            if page && loaded && at == last {
                return Ok((at, true));
            }
            let most = if at.is_empty() && native::window_there(wid) {
                20
            } else {
                10
            };
            if start.elapsed() > Duration::from_secs(most) {
                return Ok((if page { at } else { String::new() }, false));
            }
            last = at;
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
        unreachable!()
    }
}

#[test]
fn what_an_agent_is_opening_is_its_own_from_the_start() {
    let w = |id: &str, app: &str| json!({"windowId":id,"app":app,"pid":4});
    let ask = json!({"op":"launch","app":"https://example.com","for":"opens-a-page"});
    let now = OpeningNow::new(&ask, HashSet::from(["w-1".to_owned()]));
    assert!(being_opened("ben", &w("w-2", "Google Chrome")));
    assert!(!being_opened("opens-a-page", &w("w-2", "Google Chrome")));
    assert!(!being_opened("ben", &w("w-1", "Google Chrome")));
    assert!(!being_opened("ben", &w("w-2", "Notes")));
    drop(now);
    assert!(!being_opened("ben", &w("w-2", "Google Chrome")));
}
#[test]
fn a_store_app_is_the_same_one_before_and_after_it_started() {
    let w = |app: &str, pid: u32| json!({"app":app,"pid":pid,"windowId":"w-1"});
    assert!(same_program(
        &w("CalculatorApp.exe", 7),
        3,
        "ApplicationFrameHost.exe"
    ));
    assert!(same_program(
        &w("ApplicationFrameHost.exe", 3),
        7,
        "CalculatorApp.exe"
    ));
    assert!(!same_program(&w("notepad.exe", 7), 3, "CalculatorApp.exe"));
}

#[tokio::test]
async fn restored_pages_of_the_user_are_not_closed_one_by_one() -> Result<()> {
    // The agent opened Chrome, and it came up with what the user had open the last time.
    let mut t = Tabs::new(1, "chrome.exe");
    t.bare = true;
    t.restored = brought_back(&t, 1, Some(&[1, 2, 3])).await?;
    t.look(Some(vec![1, 2, 3]), true, true);
    // A link in it opened one more, and then the user opened one.
    t.look(Some(vec![1, 2, 3, 4]), false, true);
    t.late = None;
    assert!(t.look(Some(vec![1, 2, 3, 4, 5]), false, false));
    assert!(
        brought_back(&t, 1, Some(&[1, 2, 3, 4, 5]))
            .await?
            .is_empty()
    );
    assert_eq!(t.closing(), [4]);
    // A page of its own alone, and a link of that.
    let mut t = Tabs::new(1, "chrome.exe");
    t.restored = brought_back(&t, 1, Some(&[1])).await?;
    t.look(Some(vec![1]), true, true);
    t.look(Some(vec![1, 2]), false, true);
    assert_eq!(t.closing(), [1, 2]);
    Ok(())
}
#[test]
fn tabs_of_the_user_and_of_the_agent() {
    let mut t = Tabs::new(1, "Notepad.exe");
    assert!(!t.look(Some(vec![1]), true, false)); // It came up with one.
    assert!(!t.look(Some(vec![1, 2]), false, true)); // A link opened the second one.
    assert_eq!(t.links, [2]);
    assert!(t.look(Some(vec![1, 2, 3]), true, false)); // The user opened a file.
    assert!(t.look(Some(vec![2, 3]), false, false)); // The agent closed one of its own.
    assert!(!t.look(Some(vec![2]), false, false));
    // The user closed that one, and has a tab of theirs in the window now.
    assert!(t.look(Some(vec![4]), false, false));

    let mut t = Tabs::new(1, "Google Chrome");
    (t.theirs, t.step, t.seen) = (true, false, vec![1, 2]);
    assert!(t.look(Some(vec![1, 2, 3]), true, true)); // Opened by the user between two steps.
    assert!(t.look(Some(vec![1, 2, 3, 4]), true, true)); // By a link, while nobody was there.
    assert!(t.look(Some(vec![1, 2, 3, 4, 5]), false, false)); // The user did something then.
    assert_eq!(t.links, [4]);
    assert!(t.look(Some(vec![1, 2, 3, 4, 5, 6]), false, true)); // The page was slow to open it.
    assert!(t.look(Some(vec![1, 2, 3, 4, 5, 6, 7]), false, true)); // Nothing was clicked before this.
    assert_eq!(t.links, [4, 6]);
    // The browser did not answer: all that is known is still true after that.
    assert!(t.look(None, true, true));
    assert!(t.look(Some(vec![1, 2, 3, 4, 5, 6, 7]), false, true));
    assert_eq!(t.links, [4, 6]);

    // It is busy while it starts, and a window that cannot be read stays open.
    let mut t = Tabs::new(1, "Google Chrome");
    assert!(t.look(None, false, true));
    assert!(!t.look(Some(vec![1]), true, true)); // Nobody else was there since.
    assert!(!t.look(Some(vec![1, 2]), false, false)); // A link opened the second one.
    assert!(t.look(None, false, true));
    assert!(t.look(Some(vec![1, 2, 3]), false, false)); // The user can have opened this one.

    // It always shows a tab. None at all is no answer.
    let mut t = Tabs::new(1, "chrome.exe");
    assert!(!t.look(Some(vec![1]), false, true));
    assert!(t.look(Some(vec![]), false, true));
    assert!(!t.look(Some(vec![1]), false, true));

    // It was opened while nobody was there, and is still in front when they come back.
    let mut t = Tabs::new(1, "Google Chrome");
    t.in_front(true, false);
    t.in_front(true, true);
    assert!(!t.used);
    // Opened behind their window, and they went to it. Then back to their own.
    for (now, used) in [(false, false), (true, true), (true, true), (false, false)] {
        t.in_front(now, true);
        assert_eq!(t.used, used);
    }
    // What is typed in there can still be theirs.
    assert!(t.been);
    // A step brought it there. Before that they did something in their own window.
    t.fetched();
    t.in_front(true, true);
    assert!(!t.used);

    // Safari shows no tab for a single page.
    let mut t = Tabs::new(1, "Safari");
    assert!(!t.look(Some(vec![]), true, false));
    assert!(!t.look(Some(vec![1, 2]), false, false));
    assert!(!t.look(Some(vec![]), true, false));
    assert!(!t.look(Some(vec![1, 3]), false, false));
    // A page of the agent is gone, then the next one, and its first page is left.
    assert!(!t.look(Some(vec![]), false, false));
    // The page that is left can be the user's.
    assert!(t.look(Some(vec![1, 3, 4]), false, false));
    assert!(t.look(Some(vec![1, 4]), false, false));
    assert!(t.look(Some(vec![]), false, false));
}
#[test]
fn a_page_that_is_opened_has_an_owner() {
    // The person works in other windows all the time, and the pages open long after the last step.
    let safari = || {
        let mut t = Tabs::new(1, "Safari");
        assert!(!t.look(Some(vec![]), false, false));
        t
    };
    let mut t = safari();
    t.opened(&[1, 2], 2, true);
    t.know(vec![1, 2]);
    t.opened(&[1, 2, 3], 3, true);
    t.know(vec![1, 2, 3]);
    assert!(!t.look(Some(vec![1, 2, 3]), false, false));
    // They are closed one by one, up to the first page. Then it goes on with more.
    assert!(!t.look(Some(vec![1, 2]), false, false));
    assert!(!t.look(Some(vec![]), false, false));
    t.opened(&[7, 8], 8, true);
    assert!(!t.look(Some(vec![7, 8]), false, false));
    // One for the user, or of another agent.
    t.opened(&[7, 8, 9], 9, false);
    assert!(t.look(Some(vec![7, 8, 9]), false, false));
    assert_eq!(t.closing(), [7, 8]);
    let mut t = safari();
    t.opened(&[1, 2], 2, false);
    assert!(t.look(Some(vec![1, 2]), false, false));
    assert_eq!(t.closing(), [1]);
    // The user was in that window, or has opened one more in it: the first page can be theirs.
    let mut t = safari();
    t.been = true;
    t.opened(&[1, 2], 2, true);
    assert!(t.look(Some(vec![1, 2]), false, false));
    assert_eq!(t.closing(), [2]);
    let mut t = safari();
    t.opened(&[1, 2, 3], 3, true);
    assert!(t.look(Some(vec![1, 2, 3]), false, false));
    assert_eq!(t.closing(), [3]);
}

#[cfg(target_os = "macos")]
pub mod native {
    use super::*;
    use std::ffi::{CStr, c_char};
    unsafe extern "C" {
        fn zoop_idle() -> f64;
        fn zoop_touched() -> f64;
        fn zoop_front_app(buf: *mut c_char, n: usize) -> i32;
        fn zoop_pointer(x: *mut f64, y: *mut f64, back: i32);
        fn zoop_app_age(pid: i32) -> f64;
        fn zoop_app_quit(pid: i32) -> i32;
        fn zoop_app_runs(pid: i32) -> i32;
        fn zoop_window_close(pid: u32, wid: u32) -> i32;
        fn zoop_window_asks(pid: u32, wid: u32) -> i32;
        fn zoop_leave_page(pid: u32, wid: u32) -> i32;
        fn zoop_stay(pid: u32, wid: u32) -> i32;
        fn zoop_plays(pid: u32) -> i32;
        fn zoop_window_there(wid: u32) -> i32;
        fn zoop_newest_window() -> u32;
        fn zoop_window_unseen(wid: u32) -> i32;
        fn zoop_window_over(pid: u32, wid: u32, advice: *mut i32) -> u32;
        fn zoop_full_screen() -> i32;
        fn zoop_passing(pid: u32) -> i32;
        fn zoop_event_end(pid: u32);
        fn zoop_tabs_remember(pid: u32);
        fn zoop_tab_opened(pid: u32, wid: *mut u32) -> std::ffi::c_long;
        fn zoop_tab_shown(pid: u32, wid: u32) -> std::ffi::c_long;
        fn zoop_tab_title(n: std::ffi::c_long, buf: *mut c_char, cap: usize) -> i32;
        fn zoop_tab_forget(n: std::ffi::c_long);
        fn zoop_tab_id(n: i64) -> i64;
        fn zoop_tab_there(pid: u32, wid: u32, n: std::ffi::c_long) -> i32;
        fn zoop_tab_close(pid: u32, wid: u32, n: std::ffi::c_long) -> i32;
        fn zoop_tab_by(pid: u32, wid: u32, id: std::ffi::c_long) -> std::ffi::c_long;
        fn zoop_tab_ids(pid: u32, wid: u32, all: *mut i64, n: usize) -> i32;
        fn zoop_page_frame(pid: u32, wid: u32, frame: *mut f64) -> i32;
        fn zoop_let_go(x: f64, y: f64);
        fn zoop_peek(pid: u32, wid: u32) -> i32;
        fn zoop_raise(pid: u32, wid: u32) -> i32;
        fn zoop_started(path: *const c_char) -> i32;
        fn zoop_took_front(app: *const c_char, to: u32) -> i32;
        fn zoop_top(pid: *mut u32, name: *mut c_char, n: usize) -> u32;
        fn zoop_give_front(pid: u32, wid: u32) -> i32;
        fn zoop_wake(pid: u32, wid: u32) -> i32;
        fn zoop_rest(pid: u32, wid: u32);
        fn zoop_system_asks() -> i32;
        fn zoop_went(seconds: f64) -> i32;
        fn zoop_copies() -> std::ffi::c_long;
        fn zoop_only(pid: u32, wid: u32, x: f64, y: f64) -> i32;
        fn zoop_bring_text(pid: u32, wid: u32, words: *const c_char) -> i32;
        fn zoop_text_at(pid: u32, x: f64, y: f64, buffer: *mut c_char, capacity: usize) -> i32;
        fn zoop_page(pid: u32, wid: u32, buf: *mut c_char, n: usize) -> i32;
        fn zoop_question(pid: u32) -> u32;
        fn zoop_picked(pid: u32, wid: u32, buf: *mut c_char, n: usize) -> i32;
        fn zoop_default_browser(buf: *mut c_char, n: usize) -> i32;
        fn zoop_main_window(pid: u32) -> u32;
        fn zoop_lead(pid: u32, wid: u32, always: i32) -> u32;
        fn zoop_new_window(pid: u32, by_name: i32) -> i32;
        fn zoop_go_to(pid: u32, wid: u32, address: *const c_char) -> i32;
        fn zoop_page_text(pid: u32, wid: u32) -> *mut c_char;
        fn free(p: *mut std::ffi::c_void);
    }
    fn text(buf: &[c_char]) -> String {
        unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }
    pub fn idle() -> Duration {
        let told = unsafe { zoop_idle() }.clamp(0.0, 1e8);
        Duration::from_secs_f64(super::exactly(told, touched()))
    }
    pub fn touched() -> f64 {
        unsafe { zoop_touched() }
    }
    /// The app in front, also when it has no window: its process and its name.
    pub fn front_app() -> (u32, String) {
        let mut buf = [0 as c_char; 256];
        let pid = unsafe { zoop_front_app(buf.as_mut_ptr(), buf.len()) };
        (u32::try_from(pid).unwrap_or(0), text(&buf))
    }
    pub fn pointer() -> (f64, f64) {
        let (mut x, mut y) = (0.0, 0.0);
        unsafe { zoop_pointer(&mut x, &mut y, 0) };
        (x, y)
    }
    pub fn pointer_back(mut x: f64, mut y: f64) {
        unsafe { zoop_pointer(&mut x, &mut y, 1) }
    }
    pub fn let_go(x: i64, y: i64) {
        unsafe { zoop_let_go(x as f64, y as f64) }
    }
    pub fn app_age(pid: u32) -> Option<Duration> {
        let age = unsafe { zoop_app_age(i32::try_from(pid).ok()?) };
        (0.0..1e8)
            .contains(&age)
            .then(|| Duration::from_secs_f64(age))
    }
    pub fn app_quit(pid: u32) -> bool {
        i32::try_from(pid).is_ok_and(|p| p > 1 && unsafe { zoop_app_quit(p) } == 1)
    }
    pub fn app_runs(pid: u32) -> bool {
        i32::try_from(pid).is_ok_and(|p| unsafe { zoop_app_runs(p) } == 1)
    }
    pub fn window_close(pid: u32, wid: usize) -> bool {
        unsafe { zoop_window_close(pid, wid as u32) == 1 }
    }
    pub fn full_screen() -> bool {
        unsafe { zoop_full_screen() == 1 }
    }
    /// Answers the question of Safari about a page that was just told to close.
    pub fn leave_page(pid: u32, wid: usize) -> bool {
        unsafe { zoop_leave_page(pid, wid as u32) == 1 }
    }
    pub fn window_asks(pid: u32, wid: usize) -> bool {
        unsafe { zoop_window_asks(pid, wid as u32) == 1 }
    }
    /// Cancels that question: the window stays, with all that is in it.
    pub fn stay(pid: u32, wid: usize) -> bool {
        unsafe { zoop_stay(pid, wid as u32) == 1 }
    }
    /// It plays something, or keeps the computer awake for something long.
    pub fn plays(pid: u32) -> bool {
        unsafe { zoop_plays(pid) == 1 }
    }
    /// The window that this one hangs on, and whether it is only advice of the browser.
    pub fn window_over(pid: u32, wid: usize) -> Option<(usize, bool)> {
        let mut advice = 0;
        let page = unsafe { zoop_window_over(pid, wid as u32, &raw mut advice) } as usize;
        (page > 0 && page != wid).then_some((page, advice == 1))
    }
    /// Also when it is hidden, or cannot be read for a moment.
    pub fn window_there(wid: usize) -> bool {
        unsafe { zoop_window_there(wid as u32) == 1 }
    }
    /// For a window that is not on screen: an app keeps it, and nobody can get to see it.
    pub fn unseen(wid: usize) -> bool {
        unsafe { zoop_window_unseen(wid as u32) == 1 }
    }
    /// The number of the last window made on this computer, seen or not.
    pub fn newest_window() -> usize {
        unsafe { zoop_newest_window() as usize }
    }
    pub fn passing(pid: u32) -> bool {
        unsafe { zoop_passing(pid) == 1 }
    }
    /// The app takes note of what was written into it.
    pub fn event_end(pid: u32) {
        unsafe { zoop_event_end(pid) }
    }
    pub fn tabs_remember(pid: u32) {
        unsafe { zoop_tabs_remember(pid) }
    }
    pub fn tab_opened(pid: u32) -> Option<(usize, i64)> {
        let mut wid = 0;
        let n = unsafe { zoop_tab_opened(pid, &mut wid) };
        (n > 0).then_some((wid as usize, n))
    }
    pub fn tab_shown(pid: u32, wid: usize) -> Option<i64> {
        let n = unsafe { zoop_tab_shown(pid, wid as u32) };
        (n > 0).then_some(n)
    }
    /// The one with this number among the tabs of the window.
    pub fn tab_by(pid: u32, wid: usize, id: i64) -> Option<i64> {
        let n = unsafe { zoop_tab_by(pid, wid as u32, id) };
        (n > 0).then_some(n)
    }
    /// The app that opens web pages here. Empty when it cannot be told.
    pub fn default_browser() -> String {
        let mut buf = [0 as c_char; 256];
        unsafe { zoop_default_browser(buf.as_mut_ptr(), buf.len()) };
        text(&buf)
    }
    /// The window of a browser that a page would open in.
    pub fn main_window(pid: u32) -> usize {
        unsafe { zoop_main_window(pid) as usize }
    }
    /// A page may only ask something in the window of its browser that was used last, and gets a
    /// "no" at once in any other. This one is that now.
    pub fn lead(pid: u32, wid: usize) -> super::Lead {
        // While somebody works in that very browser, their window stays the one in use.
        let alone = !super::at_work();
        match unsafe { zoop_lead(pid, wid as u32, alone.into()) } as usize {
            0 if !alone && crate::system::in_front(pid) && main_window(pid) != wid => {
                super::Lead::Not
            }
            0 => super::Lead::Is,
            before => super::Lead::Was(before),
        }
    }
    /// The one before is that again, unless somebody chose another one since.
    pub fn lead_back(pid: u32, wid: usize, before: usize) {
        if main_window(pid) == wid {
            unsafe { zoop_lead(pid, before as u32, 1) };
        }
    }
    pub fn go_to(pid: u32, wid: usize, address: &str) -> Went {
        let to = std::ffi::CString::new(address);
        match to.map_or(0, |a| unsafe { zoop_go_to(pid, wid as u32, a.as_ptr()) }) {
            1 => Went::There,
            2 => Went::Written,
            _ => Went::Not,
        }
    }
    pub fn new_window(pid: u32, by_name: bool) -> bool {
        unsafe { zoop_new_window(pid, by_name.into()) == 1 }
    }
    pub fn tab_title(_: usize, n: i64) -> Option<String> {
        let mut buf = [0 as c_char; 1024];
        (unsafe { zoop_tab_title(n, buf.as_mut_ptr(), buf.len()) } == 1).then(|| text(&buf))
    }
    pub fn tab_forget(n: i64) {
        unsafe { zoop_tab_forget(n) }
    }
    /// The number that this tab has among those of its window.
    pub fn tab_id(n: i64) -> Option<i64> {
        let id = unsafe { zoop_tab_id(n) };
        (id != 0).then_some(id)
    }
    pub fn tab_there(pid: u32, wid: usize, n: i64) -> bool {
        unsafe { zoop_tab_there(pid, wid as u32, n) > 0 }
    }
    /// It is the one shown.
    pub fn tab_on(pid: u32, wid: usize, n: i64) -> bool {
        unsafe { zoop_tab_there(pid, wid as u32, n) == 2 }
    }
    pub fn tab_close(pid: u32, wid: usize, n: i64) -> i32 {
        unsafe { zoop_tab_close(pid, wid as u32, n) }
    }
    /// The tabs of a window, each by a number that stays the same as long as it is open.
    /// None when they could not all be read.
    pub fn tab_ids(pid: u32, wid: usize) -> Option<Vec<i64>> {
        let mut all = vec![0; 256];
        let n = unsafe { zoop_tab_ids(pid, wid as u32, all.as_mut_ptr(), all.len()) };
        all.truncate(usize::try_from(n).ok()?);
        Some(all)
    }
    pub fn page_text(pid: u32, wid: usize) -> Option<String> {
        let raw = unsafe { zoop_page_text(pid, wid as u32) };
        if raw.is_null() {
            return None;
        }
        let text = unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned();
        unsafe { free(raw.cast()) };
        Some(text)
    }
    /// Where the page of a browser window shows: left, top, width and height.
    pub fn page_frame(pid: u32, wid: usize) -> Option<[f64; 4]> {
        let mut frame = [0.; 4];
        (unsafe { zoop_page_frame(pid, wid as u32, frame.as_mut_ptr()) } == 1).then_some(frame)
    }
    /// A strip of this window stays in sight behind others, so that its page goes on. False when
    /// the window cannot be asked now.
    pub fn peek(pid: u32, wid: usize) -> bool {
        unsafe { zoop_peek(pid, wid as u32) >= 0 }
    }
    /// Puts the window of the app in front over those of other apps.
    pub fn raise(pid: u32, wid: usize) -> bool {
        unsafe { zoop_raise(pid, wid as u32) == 1 }
    }
    /// The app at this place runs, and is done with starting.
    pub fn started(path: &std::path::Path) -> bool {
        let path = std::ffi::CString::new(path.as_os_str().as_encoded_bytes());
        path.is_ok_and(|p| unsafe { zoop_started(p.as_ptr()) } == 1)
    }
    /// This app is in front now, instead of the app `to`.
    pub fn took_front(app: &std::ffi::CStr, to: u32) -> bool {
        unsafe { zoop_took_front(app.as_ptr(), to) == 1 }
    }
    /// The window that lies over all others, with its app: the process, and its name.
    pub fn top() -> (usize, u32, String) {
        let (mut pid, mut buf) = (0, [0 as c_char; 256]);
        let wid = unsafe { zoop_top(&mut pid, buf.as_mut_ptr(), buf.len()) };
        (wid as usize, pid, text(&buf))
    }
    /// A question of macOS itself is on the screen. No app comes to the front until it is answered.
    pub fn system_asks() -> bool {
        unsafe { zoop_system_asks() == 1 }
    }
    /// This window takes keys while the person's stays in front.
    pub fn wake(pid: u32, wid: usize) -> bool {
        unsafe { zoop_wake(pid, wid as u32) == 1 }
    }
    pub fn rest(pid: u32, wid: usize) {
        unsafe { zoop_rest(pid, wid as u32) }
    }
    pub fn give_front(pid: u32, wid: usize) -> bool {
        unsafe { zoop_give_front(pid, wid as u32) == 1 }
    }
    /// The person went to another window themselves since then.
    pub fn went(since: Instant) -> bool {
        unsafe { zoop_went(since.elapsed().as_secs_f64()) == 1 }
    }
    /// Another number means that something was copied since.
    pub fn copies() -> i64 {
        unsafe { zoop_copies() }
    }
    /// Of all that is chosen in a list of files, only the one at this place stays chosen.
    pub fn only(pid: u32, wid: usize, (x, y): (i64, i64)) -> bool {
        unsafe { zoop_only(pid, wid as u32, x as f64, y as f64) == 1 }
    }
    /// Asks the window to show these words, which are further down or up in it.
    pub fn bring_text(pid: u32, wid: usize, words: &str) -> bool {
        std::ffi::CString::new(words)
            .is_ok_and(|w| unsafe { zoop_bring_text(pid, wid as u32, w.as_ptr()) } == 1)
    }
    /// What is written at a point of the screen, when it is a part of this program.
    pub fn text_at(pid: u32, x: i64, y: i64) -> Option<String> {
        let mut buf = [0 as c_char; 1024];
        let (x, y) = (x as f64, y as f64);
        (unsafe { zoop_text_at(pid, x, y, buf.as_mut_ptr(), buf.len()) } == 1).then(|| text(&buf))
    }
    /// The folder that a window of Finder's shows, where that can be told, and the full paths of
    /// what is selected in it.
    pub fn picked(pid: u32, wid: usize) -> (String, Vec<String>) {
        let mut buf = [0 as c_char; 16384];
        unsafe { zoop_picked(pid, wid as u32, buf.as_mut_ptr(), buf.len()) };
        let all = text(&buf);
        let mut all = all.split('\n').map(str::to_owned);
        let place = all.next().unwrap_or_default();
        (place, all.collect())
    }
    /// The window with the question that holds this whole app now.
    pub fn question(pid: u32) -> Option<usize> {
        Some(unsafe { zoop_question(pid) } as usize).filter(|w| *w > 0)
    }
    pub fn page(pid: u32, wid: usize) -> Option<(String, bool)> {
        let mut buf = [0 as c_char; 4096];
        match unsafe { zoop_page(pid, wid as u32, buf.as_mut_ptr(), buf.len()) } {
            0 => None,
            loaded => Some((text(&buf), loaded == 1)),
        }
    }
}
#[cfg(windows)]
pub use crate::windows::beside as native;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn own_keys_are_not_taken_for_the_persons() {
        let now = Instant::now() + Duration::from_secs(100);
        let ms = Duration::from_millis;
        let mut h = Hands::default();
        assert_eq!(person_at(&mut h, Some(now)), Some(now));
        h.ours = vec![(now + ms(1000), Some(now + ms(1500)))];
        // Zoop's own key came last. The person's was the one before.
        assert_eq!(person_at(&mut h, Some(now + ms(1300))), Some(now));
        // It is still the last one after steps that used no key.
        h.ours = vec![(now + ms(1800), Some(now + ms(1900)))];
        assert_eq!(person_at(&mut h, Some(now + ms(1301))), Some(now));
        // And while another agent is still at it.
        h.ours = vec![
            (now + ms(2000), None),
            (now + ms(2100), Some(now + ms(2110))),
        ];
        assert_eq!(person_at(&mut h, Some(now + ms(2450))), Some(now));
        h.ours[0].1 = Some(now + ms(2460));
        let theirs = now + ms(3000);
        assert_eq!(person_at(&mut h, Some(theirs)), Some(theirs));
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn an_old_window_that_comes_back_is_not_new() {
        let w = |id: &str| json!({"windowId":id});
        let before = [w("w-40"), w("w-9")];
        let made = |before: &[V], id: &str| made_since(before, 0, &w(id));
        assert!(made(&before, "w-41") && made(&[], "w-1"));
        // One of the person that was hidden, and one that was there.
        assert!(!made(&before, "w-12") && !made(&before, "w-9"));
        // Chrome had it hidden all the time, in no list.
        assert!(!made_since(&before, 45, &w("w-44")) && made_since(&before, 45, &w("w-46")));
    }
    #[test]
    fn a_long_page_says_what_was_asked() {
        let page = "Contents\nHistory\nPopulation\nHistory\nIt began long ago.\nPopulation\nNorway has 5.6 million people.\nMost live in the south.\nEconomy\nOil.";
        let p = passages(page, "population");
        assert!(p.iter().any(|p| p.contains("5.6 million")), "{p:?}");
        let long = format!(
            "{} the Glomma is the longest river {}",
            "a ".repeat(900),
            "b ".repeat(900)
        );
        let p = passages(&long, "glomma");
        assert!(
            p[0].contains("Glomma is the longest") && p[0].chars().count() < 520,
            "{p:?}"
        );
        assert!(passages(page, "Sweden").is_empty() && passages(page, "").is_empty());
    }
    #[test]
    fn the_same_page_in_other_words() {
        assert!(same_page("https://www.example.com/", "http://example.com"));
        assert!(same_page(
            "https://example.com/a#top",
            "https://example.com/A"
        ));
        assert!(!same_page(
            "https://example.com/a?x=1",
            "https://example.com/a"
        ));
        assert!(!same_page("", "https://example.com"));
    }
    #[test]
    fn a_thing_is_written_down_once_and_for_one_agent() {
        let w = || What::Window("w-1".into());
        journal("test-a", "Notes", 7, w());
        journal("test-a", "Notes", 7, w());
        journal("test-a", "Notes", 7, What::App(vec!["w-1".into()]));
        journal("test-a", "Notes", 7, What::App(vec![]));
        journal("test-b", "Notes", 7, w());
        let mut all = JOURNAL.lock().unwrap();
        assert_eq!(all.remove("test-a").unwrap().len(), 2);
        assert_eq!(all.remove("test-b").unwrap().len(), 1);
    }
}
#[test]
fn what_is_gone_holds_no_app() {
    let one = |what| Opened {
        app: "Safari".into(),
        pid: 5,
        what,
    };
    let window = |id: &str| one(What::Window(id.into()));
    let app = || one(What::App(vec!["w-1".into()]));
    let mut all = HashMap::from([
        ("old".to_owned(), vec![window("w-1"), window("w-3")]),
        ("gone".to_owned(), vec![window("w-1")]),
        ("starter".to_owned(), vec![app()]),
    ]);
    let wins = [json!({"windowId":"w-2","pid":5})];
    // w-3 is hidden.
    still_there(&mut all, &wins, |id| id == "w-3", |_| false);
    assert_eq!(all["old"], [window("w-3")]);
    assert!(!all.contains_key("gone") && all["starter"] == [app()]);
    still_there(&mut all, &[], |_| false, |_| false);
    assert!(all.is_empty());
}
#[test]
fn an_app_goes_on_to_the_agent_that_is_still_in_it() {
    let app = Opened {
        app: "Handed".into(),
        pid: 900_001,
        what: What::App(vec!["w-90001".into()]),
    };
    // Nobody else is in it: it stays with the one that opened it.
    STARTED.lock().unwrap().insert(900_001, "hand-ana".into());
    let app = hand_on("hand-ana", app).unwrap();
    journal(
        "hand-ben",
        "Handed",
        900_001,
        What::Window("w-90002".into()),
    );
    assert!(hand_on("hand-ana", app).is_none());
    let has = |o: &Opened| matches!(o.what, What::App(_));
    assert!(JOURNAL.lock().unwrap()["hand-ben"].iter().any(has));
    assert_eq!(STARTED.lock().unwrap()[&900_001], "hand-ben");
    JOURNAL.lock().unwrap().remove("hand-ben");
    STARTED.lock().unwrap().remove(&900_001);
}
