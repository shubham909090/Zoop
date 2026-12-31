//! What the person at this computer does, step by step: for an agent that follows them, for a
//! routine they show once, and for a rule of theirs. No picture and no video, only a few words for
//! each step: clicked button "Save", typed "500" in "Amount". It costs next to nothing.
//! - Zoop looks at one thing: what is under the pointer when they click, and the box they write in.
//! - Which keys they press is never kept. What they wrote is read from the box, and what is in a
//!   private one is not read at all.
//! - Only their own hands count, here or from another computer. What agents do is left out.
//! - It is in memory only, a sign shows it, and it ends by itself when nobody asks any more.
use crate::*;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Down(f64, f64),
    Up(f64, f64),
    Right(f64, f64),
    /// Empty for a key that writes something.
    Key(String),
}
/// What is at a place of the screen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct At {
    pub pid: u32,
    pub app: String,
    pub kind: String,
    pub name: String,
    pub row: String,
    pub private: bool,
}
/// The box with the cursor.
#[derive(Debug, Clone, Default)]
pub struct Field {
    pub app: String,
    pub kind: String,
    pub name: String,
    pub labels: Vec<String>,
    pub private: bool,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Value {
    pub text: String,
    /// Of a very long text only this line was read.
    pub line: Option<i64>,
}
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub pid: u32,
    pub app: String,
    pub wid: usize,
    pub title: String,
    pub file: String,
}
/// The eyes on this computer. The tests have their own.
pub trait Sight {
    type Held;
    fn at(&mut self, x: f64, y: f64) -> Option<At>;
    fn focused(&mut self) -> Option<(Self::Held, Field)>;
    fn value(&mut self, held: &Self::Held) -> Option<Value>;
    fn same(&mut self, a: &Self::Held, b: &Self::Held) -> bool;
    fn place(&mut self) -> Option<Place>;
    /// The address of the page in this window of a browser.
    fn page(&mut self, _: &Place) -> String {
        String::new()
    }
    /// An agent brought something to the front since then.
    fn brought(&mut self, _: Instant) -> bool {
        false
    }
}

/// One thing the person did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Step {
    pub n: u64,
    /// click, double-click, right-click, type, press, double-press, drag or open.
    pub did: &'static str,
    /// The name of what was clicked, the box, the key, or the app.
    pub what: String,
    pub kind: String,
    pub row: String,
    /// What was typed, or where a drag ended.
    pub text: String,
    /// What was typed takes the place of this. Empty: it was added at the end. None: it is all there is.
    pub old: Option<String>,
    pub app: String,
    pub title: String,
    /// The file or the page that is open there.
    pub file: String,
    /// All that is in a box of one line now.
    pub whole: Option<String>,
    /// Which box it was, to tell two texts in one box from two boxes.
    pub field: u64,
    pub private: bool,
}
pub fn quoted(s: &str) -> String {
    format!("\"{s}\"")
}
fn cut(s: &str, most: usize) -> String {
    match s.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", &s[..at]),
        None => s.to_owned(),
    }
}
impl Step {
    /// "clicked button "Save"", without where that was.
    pub fn says(&self) -> String {
        let row = match self.row.as_str() {
            "" => String::new(),
            row => format!(" in row {}", quoted(&cut(row, 80))),
        };
        let thing = match (self.kind.as_str(), self.what.as_str()) {
            _ if self.private => return "did something private (not read)".into(),
            ("", "") => "something without a name".to_owned(),
            (kind, "") => format!("a {kind} without a name"),
            ("", what) => quoted(&cut(what, 80)),
            (kind, what) => format!("{kind} {}", quoted(&cut(what, 80))),
        };
        let text = |s: &str| quoted(&cut(&s.replace('\n', "\\n"), 300));
        let into = match self.what.as_str() {
            "" => String::new(),
            what => format!(" in {}", quoted(&cut(what, 80))),
        };
        match self.did {
            "type" => match &self.old {
                None if self.text.is_empty() => format!("emptied the box{into}"),
                None => format!("typed {}{into}", text(&self.text)),
                Some(old) if old.is_empty() => format!("added {}{into}", text(&self.text)),
                Some(old) if self.text.is_empty() => format!("deleted {}{into}", text(old)),
                Some(old) => format!("changed {} to {}{into}", text(old), text(&self.text)),
            },
            "press" => format!("pressed {}", self.what),
            "double-press" => format!("pressed {} twice", self.what),
            "drag" => format!("dragged {thing}{row} to {}", quoted(&cut(&self.text, 80))),
            "open" => format!("went to {}", self.place()),
            "double-click" => format!("double-clicked {thing}{row}"),
            "right-click" => format!("right-clicked {thing}{row}"),
            _ => format!("clicked {thing}{row}"),
        }
    }
    pub fn place(&self) -> String {
        match self.title.as_str() {
            "" => self.app.clone(),
            title => format!("{}, {}", self.app, quoted(&cut(title, 80))),
        }
    }
    pub fn json(&self) -> V {
        let mut v = json!({"n":self.n,"did":self.did,"app":self.app});
        let more = [
            ("what", &self.what),
            ("kind", &self.kind),
            ("row", &self.row),
            ("text", &self.text),
            ("title", &self.title),
            ("file", &self.file),
        ];
        for (k, s) in more {
            if !s.is_empty() {
                v[k] = json!(s);
            }
        }
        if let Some(old) = &self.old {
            v["old"] = json!(old);
        }
        if self.field > 0 {
            v["box"] = json!(self.field);
        }
        if self.private {
            v["private"] = json!(true);
        }
        v
    }
}
/// The steps as lines, each with its number, and where they were when that changes.
pub fn lines(steps: &[Step]) -> String {
    let mut at = String::new();
    let mut out = vec![];
    for s in steps {
        let here = s.place();
        if s.did != "open" && here != at && !here.is_empty() {
            out.push(format!("In {here}:"));
        }
        at = here;
        out.push(format!("{}. {}", s.n, s.says()));
    }
    out.join("\n")
}

// ---------------------------------------------------------------- from hands to steps

/// A click is looked up only while what was clicked is most likely still there.
const FRESH: Duration = Duration::from_secs(2);
/// After such a pause it counts as written.
const PAUSE: Duration = Duration::from_millis(1500);
/// What comes this soon after a step is what that step did.
const SOON: Duration = Duration::from_secs(4);
fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// The box with the cursor, and what was in it before the person wrote there.
struct Cursor<H> {
    held: H,
    field: Field,
    id: u64,
    private: bool,
    was: Option<Value>,
    /// When that was read.
    since: Instant,
    now: Option<Value>,
    /// When the last key was pressed that writes. None: nothing was written since `was`.
    wrote: Option<Instant>,
    /// What was told of it already.
    told: Option<Value>,
}
struct Down {
    x: f64,
    y: f64,
    at: Option<At>,
}
pub struct Eye<S: Sight> {
    see: S,
    pub out: Vec<Step>,
    cursor: Option<Cursor<S::Held>>,
    boxes: u64,
    down: Option<Down>,
    clicked: Option<(Instant, f64, f64)>,
    /// The last shortcut, which may come once more.
    pressed: Option<(Instant, String)>,
    place: Place,
    /// The last thing the person did that can lead to another window.
    acted: Option<Instant>,
    /// After which of these the address of the page was looked at.
    paged: Option<Instant>,
    /// When to look where the cursor is, where the person is, and what the box holds.
    focus: Option<Instant>,
    look: Instant,
    read: Option<Instant>,
    /// Return in a box of several lines makes a new line, or sends it. The next read tells.
    sent: Option<Option<Value>>,
    /// Keys that write, and no box that can be read.
    blind: bool,
    /// Nobody wants to know what is written: then no box is read at all, and nothing is looked at
    /// until the person clicks or presses a key.
    pub blinkers: bool,
}
/// A key without what is held.
fn base(key: &str) -> &str {
    key.rsplit('+').next().unwrap_or(key)
}
/// The title without the mark of a document that is not saved.
fn title_of(t: &str) -> &str {
    let t = t.trim_start_matches(['*', '•', ' ']);
    t.strip_suffix(" — Edited").unwrap_or(t)
}
impl<S: Sight> Eye<S> {
    pub fn new(mut see: S, now: Instant) -> Self {
        let place = see.place().unwrap_or_default();
        let mut eye = Self {
            pressed: None,
            see,
            out: vec![],
            cursor: None,
            boxes: 0,
            down: None,
            clicked: None,
            place,
            acted: None,
            paged: None,
            focus: None,
            look: now + ms(500),
            read: None,
            sent: None,
            blind: false,
            blinkers: false,
        };
        // What they show can begin on a page that is open already.
        let mut place = eye.place.clone();
        eye.with_page(&mut place);
        eye.place = place;
        eye.where_the_cursor_is();
        eye
    }
    fn with_page(&mut self, place: &mut Place) {
        if validation::browser(&place.app) && !self.secret(&place.app, &place.title) {
            let page = self.see.page(place);
            if page.starts_with("http") {
                place.file = address(&page);
            }
        }
    }
    fn secret(&self, app: &str, title: &str) -> bool {
        engine::protected(&json!({"app":app,"title":title}))
    }
    fn push(&mut self, mut s: Step) {
        if s.app.is_empty() {
            s.app.clone_from(&self.place.app);
        }
        if s.title.is_empty() && s.app == self.place.app {
            s.title = title_of(&self.place.title).to_owned();
            s.file.clone_from(&self.place.file);
        }
        if s.private || self.secret(&s.app, &s.title) {
            // Only that there was something, and where.
            s = Step {
                did: s.did,
                app: s.app,
                private: true,
                ..Default::default()
            };
        }
        self.out.push(s);
    }
    fn step(at: Option<At>, did: &'static str) -> Step {
        let at = at.unwrap_or_default();
        Step {
            did,
            what: at.name,
            kind: at.kind,
            row: at.row,
            app: at.app,
            private: at.private && did != "click",
            ..Default::default()
        }
    }
    /// Reads which box has the cursor. What was written in the one before was told already.
    fn where_the_cursor_is(&mut self) {
        self.focus = None;
        if self.blinkers {
            (self.cursor, self.read, self.sent) = (None, None, None);
            return;
        }
        let Some((held, field)) = self.see.focused() else {
            self.cursor = None;
            return;
        };
        if let Some(c) = &mut self.cursor
            && self.see.same(&c.held, &held)
        {
            if c.wrote.is_none() && !c.private {
                c.was = self.see.value(&c.held);
                (c.now, c.told, c.since) = (c.was.clone(), None, Instant::now());
            }
            return;
        }
        self.new_box(held, field);
    }
    fn new_box(&mut self, held: S::Held, field: Field) {
        let private = field.private
            || field.labels.iter().any(|l| engine::private_search(l))
            || self.secret(&field.app, &self.place.title);
        let was = match private {
            true => None,
            false => self.see.value(&held),
        };
        self.boxes += 1;
        self.cursor = Some(Cursor {
            held,
            field,
            id: self.boxes,
            private,
            now: was.clone(),
            was,
            since: Instant::now(),
            wrote: None,
            told: None,
        });
    }
    /// The next writing key can be in another box: something put the cursor there meanwhile.
    fn writes(&mut self, at: Instant, now: Instant) {
        if self.blinkers {
            return;
        }
        let sure = self
            .cursor
            .as_ref()
            .is_some_and(|c| c.wrote.is_some_and(|at| now.duration_since(at) < PAUSE));
        if !sure && let Some((held, field)) = self.see.focused() {
            let same = match &self.cursor {
                Some(c) => self.see.same(&c.held, &held),
                None => false,
            };
            if !same {
                self.new_box(held, field);
                // The first letter is in it already.
                if let Some(c) = &mut self.cursor
                    && let Some(v) = c.was.as_mut().filter(|v| v.text.chars().count() < 3)
                {
                    v.text.clear();
                }
            }
        }
        match &mut self.cursor {
            Some(c) if c.private || c.now.is_some() => {
                // On a busy computer the first letters were there before the box was read.
                if c.wrote.is_none()
                    && at < c.since
                    && let Some(v) = &mut c.was
                    && v.line.is_none()
                    && !v.text.contains('\n')
                    && v.text.chars().count() <= 200
                {
                    v.text.clear();
                }
                c.wrote = Some(now);
                self.read.get_or_insert(now + ms(70));
            }
            _ => self.blind = true,
        }
    }
    fn reads(&mut self) {
        self.read = None;
        let sent = self.sent.take();
        let Some(c) = self.cursor.as_mut().filter(|c| !c.private) else {
            return;
        };
        let new = self.see.value(&c.held);
        if let Some(before) = sent {
            let count = |v: &Option<Value>| v.as_ref().map_or(0, |v| v.text.lines().count());
            let more = count(&new) > count(&before)
                || new.as_ref().is_some_and(|v| {
                    v.text.ends_with('\n') && before.as_ref().is_some_and(|b| b.text != v.text)
                });
            if !more {
                c.now = before;
                self.wrote(true, false);
                self.press("return");
                // What the app left in it is where the next text begins.
                if let Some(c) = &mut self.cursor {
                    (c.was, c.now) = (new.clone(), new);
                }
                return;
            }
        }
        if let (Some(c), Some(new)) = (&mut self.cursor, new) {
            c.now = Some(new);
        }
    }
    /// Tells what was written. `done`: the person goes on to something else.
    fn wrote(&mut self, done: bool, read: bool) {
        if done && std::mem::take(&mut self.blind) {
            self.push(Step {
                did: "type",
                kind: "blind".into(),
                text: "…".into(),
                ..Default::default()
            });
        }
        let Some(c) = &mut self.cursor else { return };
        // The keyboard on the screen, the voice and the menu write without a key. One line only: a
        // long text, such as a terminal's, goes on by itself.
        if c.wrote.is_none() && done && read && !c.private && c.field.kind == "text box" {
            let short = |v: &Value| {
                v.line.is_none() && !v.text.contains('\n') && v.text.chars().count() <= 200
            };
            let new = self.see.value(&c.held);
            if let (Some(was), Some(new)) = (&c.was, new)
                && short(was)
                && short(&new)
                && !new.text.trim().is_empty()
                && was.text != new.text
            {
                c.now = Some(new);
                c.wrote = Some(Instant::now());
            }
        }
        if c.wrote.is_none() {
            return;
        }
        if c.private {
            c.wrote = None;
            let what = c.field.name.clone();
            let app = c.field.app.clone();
            self.push(Step {
                did: "type",
                what,
                app,
                private: true,
                ..Default::default()
            });
            return;
        }
        if read && let Some(new) = self.see.value(&c.held) {
            // An app that takes the text empties the box at once. Then it is what was there before.
            let taken = new.text.trim().is_empty()
                && c.now.as_ref().is_some_and(|v| v.text.chars().count() > 1);
            if !taken || !done {
                c.now = Some(new);
            }
        }
        let wrote = match (&c.was, &c.now) {
            (was, Some(now)) if c.told.as_ref() != Some(now) => change(was.as_ref(), now),
            _ => None,
        };
        c.told.clone_from(&c.now);
        let line = |v: &&Value| {
            v.line.is_none() && !v.text.trim().contains('\n') && v.text.chars().count() <= 200
        };
        let whole = c.now.as_ref().filter(line).map(|v| masked(v.text.trim()));
        let (id, field) = (c.id, c.field.clone());
        if done {
            c.wrote = None;
            c.was.clone_from(&c.now);
            c.told = None;
        }
        if let Some((text, old)) = wrote {
            self.push(Step {
                did: "type",
                what: field.name,
                kind: field.kind,
                app: field.app,
                text: masked(&text),
                old: old.map(|o| masked(&o)),
                whole,
                field: id,
                ..Default::default()
            });
        }
    }
    fn press(&mut self, key: &str) {
        self.push(Step {
            did: "press",
            what: key.to_owned(),
            ..Default::default()
        });
    }
    /// Is it this shortcut for the second time in a row? A key that one presses again and again,
    /// like an arrow, is none.
    fn twice(&mut self, key: &str, at: Instant) -> bool {
        let short = key.contains('+') || key == "escape" || key.len() > 1 && key.starts_with('f');
        let had = self.pressed.take();
        let twice =
            short && had.is_some_and(|(before, k)| k == key && at.duration_since(before) < ms(500));
        if short && !twice {
            self.pressed = Some((at, key.to_owned()));
        }
        twice
    }
    fn lets_go(&mut self, to: Option<(f64, f64, bool)>) {
        let Some(d) = self.down.take() else { return };
        let private = d.at.as_ref().is_some_and(|a| a.private);
        if let Some((x, y, fresh)) = to
            && (x - d.x).hypot(y - d.y) > 10.
        {
            let end = if fresh { self.see.at(x, y) } else { None };
            // Inside one and the same thing it only selects words, or moves a slider.
            let same = match (&d.at, &end) {
                (Some(a), Some(b)) => (&a.kind, &a.name, &a.row) == (&b.kind, &b.name, &b.row),
                _ => true,
            };
            self.clicked = None;
            if !same && !private {
                let mut s = Self::step(d.at, "drag");
                s.text = end.map(|e| e.name).unwrap_or_default();
                return self.push(s);
            }
        }
        self.push(Self::step(d.at, "click"));
    }
    pub fn event(&mut self, e: Event, at: Instant, now: Instant) {
        let fresh = now.duration_since(at) < FRESH;
        match e {
            Event::Down(x, y) => {
                self.lets_go(None);
                let hit = if fresh { self.see.at(x, y) } else { None };
                // The button that stops this, and all else of Zoop.
                if hit.as_ref().is_some_and(|a| a.pid == std::process::id()) {
                    self.clicked = None;
                    return;
                }
                self.wrote(true, true);
                // Two at one place in a row are one double click.
                let double = self.clicked.is_some_and(|(before, a, b)| {
                    at.duration_since(before) < ms(500) && (a - x).hypot(b - y) < 6.
                });
                self.clicked = Some((at, x, y));
                self.acted = Some(at);
                if double && self.out.last().is_some_and(|s| s.did == "click") {
                    if let Some(s) = self.out.last_mut() {
                        s.did = "double-click";
                    }
                    self.clicked = None;
                } else if double {
                    self.push(Self::step(hit, "double-click"));
                    self.clicked = None;
                } else {
                    self.down = Some(Down { x, y, at: hit });
                }
                self.soon(now);
            }
            Event::Up(x, y) => {
                self.lets_go(Some((x, y, fresh)));
                self.soon(now);
            }
            Event::Right(x, y) => {
                self.lets_go(None);
                let hit = if fresh { self.see.at(x, y) } else { None };
                self.wrote(true, true);
                self.push(Self::step(hit, "right-click"));
                self.acted = Some(at);
                self.soon(now);
            }
            Event::Key(key) => self.key(&key, at, now),
        }
    }
    fn soon(&mut self, now: Instant) {
        self.focus = Some(now + ms(150));
        self.look = self.look.min(now + ms(250));
    }
    fn key(&mut self, key: &str, at: Instant, now: Instant) {
        if key.is_empty() {
            return self.writes(at, now);
        }
        let last = base(key);
        let held = &key[..key.len() - last.len()];
        let command = held.contains("cmd+") || !cfg!(target_os = "macos") && held.contains("ctrl+");
        let readable = self.cursor.as_ref().is_some_and(|c| c.now.is_some());
        let several = readable
            && self.cursor.as_ref().is_some_and(|c| {
                c.field.kind == "text area" || c.now.as_ref().unwrap().text.contains('\n')
            });
        // Going to another app shows by itself.
        if last == "tab"
            && (held.contains("cmd+") || held.contains("alt+") || held.contains("win+"))
        {
            self.wrote(true, true);
            self.acted = Some(at);
            self.look = self.look.min(now + ms(250));
            return;
        }
        if readable {
            let moves = [
                "left", "right", "up", "down", "home", "end", "pageup", "pagedown",
            ];
            if moves.contains(&last) || command && last == "a" {
                return;
            }
            let edits = command && matches!(last, "v" | "x" | "z" | "y")
                || matches!(last, "backspace" | "delete")
                || several && key == "shift+return";
            if edits {
                self.writes(at, now);
                self.read = Some(now + ms(180));
                return;
            }
            if several && key == "return" {
                let c = self.cursor.as_mut().unwrap();
                if let Some(v) = self.see.value(&c.held)
                    && !v.text.trim().is_empty()
                {
                    c.now = Some(v);
                }
                c.wrote = Some(now);
                self.sent = Some(c.now.clone());
                self.read = Some(now + ms(180));
                self.acted = Some(at);
                return;
            }
        }
        self.wrote(true, true);
        if !self.twice(key, at) {
            self.press(key);
        } else if let Some(s) = self.out.last_mut().filter(|s| s.did == "press") {
            s.did = "double-press";
        } else {
            self.press(key);
            self.out.last_mut().unwrap().did = "double-press";
        }
        self.acted = Some(at);
        self.soon(now);
    }
    /// The next moment something is due.
    pub fn due(&self) -> Instant {
        let pause = self
            .cursor
            .as_ref()
            .and_then(|c| c.wrote)
            .map(|w| w + PAUSE);
        let told = self
            .cursor
            .as_ref()
            .is_some_and(|c| c.told.is_some() && c.told == c.now);
        [self.focus, self.read, pause.filter(|_| !told)]
            .into_iter()
            .flatten()
            .fold(self.look, Instant::min)
    }
    pub fn tick(&mut self, now: Instant) {
        if self.read.is_some_and(|t| t <= now) {
            self.reads();
        }
        if let Some(w) = self.cursor.as_ref().and_then(|c| c.wrote)
            && now >= w + PAUSE
        {
            // It may go on in the same box, and then it is told once more as a whole.
            let private = self.cursor.as_ref().is_some_and(|c| c.private);
            if private
                || self
                    .cursor
                    .as_ref()
                    .is_some_and(|c| c.told != c.now || c.told.is_none())
            {
                self.wrote(private, true);
            }
            if let Some(c) = &mut self.cursor
                && c.told.is_none()
            {
                c.told.clone_from(&c.now);
            }
        }
        if self.focus.is_some_and(|t| t <= now) {
            self.where_the_cursor_is();
        }
        if self.look <= now {
            let still = self.acted.is_none_or(|t| now.duration_since(t) > SOON);
            self.look = now + ms(if self.blinkers && still { 600_000 } else { 500 });
            self.moved(now);
        }
    }
    /// Another app, window or page, when that is what the person's last step led to.
    fn moved(&mut self, now: Instant) {
        let Some(mut place) = self.see.place() else {
            return;
        };
        let same_app = place.pid == self.place.pid;
        let title = title_of(&place.title) == title_of(&self.place.title);
        // A busy app says no title for a moment. Nobody went anywhere.
        if same_app && place.title.is_empty() {
            return;
        }
        if same_app && title {
            self.place.wid = place.wid;
            // Two pages can have one title, such as two invoices.
            if !self.blinkers && self.paged != self.acted {
                self.paged = self.acted;
                self.with_page(&mut place);
                if !place.file.is_empty() {
                    self.place.file = place.file;
                }
            }
            return;
        }
        let acted = self.acted.filter(|t| now.duration_since(*t) < SOON);
        let theirs = acted.is_some_and(|t| !self.see.brought(t));
        if theirs && !same_app {
            self.wrote(true, true);
        }
        // What they do next is on this page, whoever opened it.
        if theirs || !self.blinkers {
            self.with_page(&mut place);
        }
        let had = std::mem::replace(&mut self.place, place.clone());
        self.focus.get_or_insert(now + ms(150));
        if !theirs {
            return;
        }
        // A page says its name in several goes: the last one counts.
        if same_app
            && let Some(s) = self.out.last_mut()
            && s.did == "open"
            && s.app == had.app
        {
            s.title = title_of(&place.title).to_owned();
            s.file = place.file;
            return;
        }
        self.push(Step {
            did: "open",
            what: place.app.clone(),
            app: place.app,
            ..Default::default()
        });
    }
    /// All is told that is known so far.
    pub fn rest(&mut self) {
        self.lets_go(None);
        self.wrote(true, true);
    }
}
/// What was written: the new text, and what it takes the place of (see `Step::old`).
fn change(was: Option<&Value>, now: &Value) -> Option<(String, Option<String>)> {
    let new = now.text.trim_end_matches(['\n', '\r', '\u{200b}']);
    let old = was.map_or("", |v| v.text.trim_end_matches(['\n', '\r', '\u{200b}']));
    if was.is_some_and(|w| w.line != now.line) && now.line.is_some() {
        return (!new.trim().is_empty()).then(|| (new.trim().to_owned(), Some(String::new())));
    }
    if new == old {
        return None;
    }
    if old.trim().is_empty() {
        return Some((new.to_owned(), None));
    }
    if let Some(more) = new.strip_prefix(old) {
        return Some((
            more.trim_start_matches(['\n', '\r']).to_owned(),
            Some(String::new()),
        ));
    }
    // A short text was written anew.
    if !new.contains('\n')
        && !old.contains('\n')
        && new.chars().count() <= 200
        && now.line.is_none()
    {
        return Some((new.to_owned(), None));
    }
    // In a long one only the words that changed count, each of them whole.
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let word = |c: &char| c.is_alphanumeric();
    let mut from = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    while from > 0 && word(&a[from - 1]) {
        from -= 1;
    }
    let most = a.len().min(b.len()) - from;
    let ends = a.iter().rev().zip(b.iter().rev());
    let mut to = ends.take(most).take_while(|(x, y)| x == y).count();
    while to > 0 && word(&a[a.len() - to]) {
        to -= 1;
    }
    let part = |s: &[char]| s[from..s.len() - to].iter().collect::<String>();
    Some((part(&b), Some(part(&a))))
}
/// The number of a card is nobody's business.
fn masked(text: &str) -> String {
    static LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(?:https?://|\b[\w-]+(?:\.[\w-]+)+/)[^\s"'<>]+"#).unwrap()
    });
    // A link that opens something of the user is kept only as far as it does not.
    let link = |c: &regex::Captures| {
        let said = &c[0];
        let whole = match said.starts_with("http") {
            true => said.to_owned(),
            false => format!("https://{said}"),
        };
        match tauri::Url::parse(&whole) {
            Ok(url) if address(&whole) != url.as_str() => address(&whole),
            _ => said.to_owned(),
        }
    };
    let text = &LINK.replace_all(text, link);
    static LONG: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"\b\d(?:[ -]?\d){12,18}\b").unwrap());
    let card = |c: &regex::Captures| {
        let digits: Vec<u32> = c[0].chars().filter_map(|c| c.to_digit(10)).collect();
        let sum: u32 = digits.iter().rev().enumerate().fold(0, |sum, (i, d)| {
            sum + match i % 2 {
                0 => *d,
                _ => d * 2 / 10 + d * 2 % 10,
            }
        });
        match sum % 10 {
            0 => "[private number]".to_owned(),
            _ => c[0].to_owned(),
        }
    };
    LONG.replace_all(text, card).into_owned()
}
/// Letters and numbers mixed, as in a key that a computer made.
fn made_up(s: &str, least: usize) -> bool {
    let has = |f: fn(&u8) -> bool| s.as_bytes().iter().any(f);
    s.len() >= least
        && has(u8::is_ascii_digit)
        && has(u8::is_ascii_alphabetic)
        && !s.contains([' ', '/', ','])
}
/// The address of a page without what opens it for anybody: a key to sign in, to set a new password
/// or to read a document of theirs.
fn address(page: &str) -> String {
    let Ok(mut url) = tauri::Url::parse(page) else {
        return String::new();
    };
    let secret = |name: &str, value: &str| {
        let name = name.to_lowercase();
        let (is, has, ends) = (
            [
                "code", "sig", "auth", "pwd", "pass", "sid", "state", "hash", "pin",
            ],
            [
                "token",
                "secret",
                "password",
                "passwd",
                "signature",
                "credential",
                "session",
                "otp",
                "jwt",
                "ticket",
                "invite",
                "nonce",
                "magic",
            ],
            ["key"],
        );
        is.contains(&name.as_str())
            || has.iter().any(|w| name.contains(w))
            || ends.iter().any(|w| name.ends_with(w))
            || !name.ends_with("id") && made_up(value, 24)
            // The page to go on to after signing in has one of its own.
            || value.starts_with("http") && address(value) != value
    };
    let _ = url.set_password(None);
    let _ = url.set_username("");
    let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
    if pairs.iter().any(|(k, v)| secret(k, v)) {
        url.set_query(None);
        for (k, v) in pairs.iter().filter(|(k, v)| !secret(k, v)) {
            url.query_pairs_mut().append_pair(k, v);
        }
    }
    let part = url.fragment().unwrap_or_default().to_owned();
    let pair = |p: &str| p.split_once('=').is_some_and(|(k, v)| secret(k, v));
    if part.split(['&', '?']).any(pair) || part.split(['/', '!']).any(|p| made_up(p, 40)) {
        url.set_fragment(None);
    }
    // "/reset/a8Kd93…": without its end the page says nothing, so only the site stays.
    let once = [
        "reset",
        "verify",
        "verification",
        "confirm",
        "confirmation",
        "activate",
        "activation",
        "invite",
        "invitation",
        "magic",
        "recover",
        "recovery",
        "join",
        "otp",
        "unsubscribe",
    ];
    let mut parts = url.path().split('/');
    let word = |p: &str| {
        p.to_lowercase()
            .split(['-', '_', '.'])
            .any(|w| once.contains(&w))
    };
    let mixed = |p: &str| {
        let has = |f: fn(char) -> bool| p.chars().any(f);
        p.len() >= 6
            && has(|c| c.is_ascii_alphabetic())
            && (has(|c| c.is_ascii_digit())
                || has(|c| c.is_ascii_lowercase()) && has(|c| c.is_ascii_uppercase()))
    };
    if parts.any(word) && parts.any(mixed) {
        url.set_path("/");
        url.set_query(None);
        url.set_fragment(None);
    }
    url.into()
}

// ---------------------------------------------------------------- what somebody waits for

/// "clicks Save", "opens Excel", "types invoice", "presses cmd+s": one step of the person.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Wish {
    pub did: String,
    pub what: String,
    pub app: String,
}
/// Words alike when only signs, spaces and capitals differ.
fn plain(s: &str) -> String {
    let fold = |c: char| {
        if c.is_alphanumeric() || c == '+' {
            c
        } else {
            ' '
        }
    };
    let s: String = s.to_lowercase().chars().map(fold).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn has(all: &str, words: &str) -> bool {
    format!(" {all} ").contains(&format!(" {words} "))
}
fn key_in(words: &str) -> Option<String> {
    let mut parts: Vec<&str> = words.split('+').map(str::trim).collect();
    for p in &mut parts {
        *p = match *p {
            "command" | "⌘" => "cmd",
            "control" => "ctrl",
            "option" | "opt" => "alt",
            "enter" => "return",
            "esc" => "escape",
            p => p,
        };
    }
    // Each step has them in this order.
    let key = parts.pop()?;
    let order = ["cmd", "ctrl", "alt", "shift"];
    parts.sort_by_key(|p| order.iter().position(|o| o == p));
    parts.push(key);
    let key = parts.join("+");
    (key.len() > 1 && validation::valid_key(&key)).then_some(key)
}
impl Wish {
    pub fn of(said: &str, app: &str) -> Result<Self> {
        let said = said.trim().trim_end_matches(['.', '!']);
        ensure!(
            !said.is_empty() && said.len() <= 300,
            "Say what the user does, e.g. \"clicks Save\", \"opens Excel\", \"types invoice\" or \"presses cmd+s\"."
        );
        // What is in quotes is the name, whatever words it has.
        let name = said
            .split_once(['"', '“'])
            .and_then(|(_, rest)| rest.split_once(['"', '”']))
            .map(|(name, rest)| (name.trim().to_owned(), rest.to_owned()));
        let mut words: Vec<String> = said.split_whitespace().map(str::to_lowercase).collect();
        while words.len() > 1
            && [
                "when", "i", "the", "user", "he", "she", "they", "person", "it", "on",
            ]
            .contains(&words[0].as_str())
        {
            words.remove(0);
        }
        // "double press cmd+j", "presses cmd+j twice".
        if words.len() > 1 && ["double", "right"].contains(&words[0].as_str()) {
            let first = words.remove(0);
            words[0] = format!("{first}-{}", words[0]);
        }
        let mut twice = words.len() > 2 && words.last().is_some_and(|w| w == "twice");
        if twice {
            words.pop();
        }
        let verb = words[0].trim_matches(['"', ',']).to_owned();
        let did = match verb.as_str() {
            "click" | "clicks" | "clicked" | "tap" | "taps" | "choose" | "chooses" | "select"
            | "selects" | "hit" | "hits" => "click",
            "double-click" | "double-clicks" | "double-clicked" => "double-click",
            "right-click" | "right-clicks" | "right-clicked" => "right-click",
            "type" | "types" | "typed" | "write" | "writes" | "fill" | "fills" | "enter"
            | "enters" => "type",
            "press" | "presses" | "pressed" => "press",
            "double-press" | "double-presses" | "double-pressed" | "double-tap" | "double-taps"
            | "double-hit" | "double-hits" => {
                twice = true;
                "press"
            }
            "open" | "opens" | "opened" | "go" | "goes" | "switch" | "switches" | "start"
            | "starts" | "visit" | "visits" => "open",
            "drag" | "drags" | "move" | "moves" => "drag",
            "save" | "saves" | "saved" => {
                // "saves the file in Excel", "saves Budget.xlsx".
                let mut rest = &words[1..];
                while let [first, more @ ..] = rest
                    && [
                        "the", "a", "an", "it", "this", "my", "file", "document", "work",
                    ]
                    .contains(&first.as_str())
                {
                    rest = more;
                }
                let place = rest.iter().rposition(|w| w == "in");
                let (what, place) = match place {
                    Some(at) => (rest[..at].join(" "), rest[at + 1..].join(" ")),
                    None => (rest.join(" "), String::new()),
                };
                let place = place.trim_start_matches("the ").trim_end_matches(" app");
                return Ok(Self {
                    did: "save".into(),
                    what: name.map_or(what, |(name, _)| name),
                    app: match app.trim() {
                        "" => place.to_owned(),
                        app => app.to_owned(),
                    },
                });
            }
            _ => "",
        };
        let mut rest: Vec<String> = if did.is_empty() {
            words
        } else {
            words[1..].to_vec()
        };
        while !rest.is_empty()
            && ["the", "a", "an", "on", "to", "in", "into", "key", "app"]
                .contains(&rest[0].as_str())
        {
            rest.remove(0);
        }
        let mut app = app.trim().to_owned();
        let mut what = match name {
            Some((name, after)) => {
                let after = plain(&after);
                let place = after.rsplit_once("in ").map(|(_, a)| a.trim());
                if app.is_empty()
                    && let Some(place) = place
                {
                    app = place.to_owned();
                }
                name
            }
            None => rest.join(" "),
        };
        for kind in [
            " button",
            " link",
            " tab",
            " checkbox",
            " menu",
            " item",
            " key",
            " app",
        ] {
            if let Some(w) = what.strip_suffix(kind) {
                what = w.to_owned();
                break;
            }
        }
        let mut did = did.to_owned();
        // "presses Save" is a button, "presses enter" a key. "hits cmd+s" too.
        if matches!(did.as_str(), "press" | "click") {
            // "presses cmd+j in Notes"
            if app.is_empty()
                && let Some((key, place)) = what.rsplit_once(" in ")
                && let again = key.strip_suffix(" twice")
                && let key = again.unwrap_or(key)
                && key_in(&key.to_lowercase()).is_some()
            {
                twice |= again.is_some();
                let place = place.trim_start_matches("the ").trim_end_matches(" app");
                (what, app) = (key.to_owned(), place.to_owned());
            }
            match key_in(&what.to_lowercase()) {
                Some(key) if did == "press" || key.contains('+') => {
                    (did, what) = ("press".into(), key);
                }
                _ => did = "click".into(),
            }
        }
        if twice && matches!(did.as_str(), "press" | "click") {
            did.insert_str(0, "double-");
        }
        ensure!(
            !what.is_empty() || !app.is_empty() || did == "type",
            "Say which one, e.g. \"clicks Save\" or \"opens Excel\"."
        );
        Ok(Self { did, what, app })
    }
    pub fn json(&self) -> V {
        json!({"did":self.did,"what":self.what,"app":self.app})
    }
    pub fn from(v: &V) -> Self {
        let s = |k: &str| string(&v[k]).to_owned();
        Self {
            did: s("did"),
            what: s("what"),
            app: s("app"),
        }
    }
    pub fn says(&self) -> String {
        let what = match self.what.as_str() {
            "" => String::new(),
            w => format!(" \"{w}\""),
        };
        let verb = match self.did.as_str() {
            "save" => "save",
            "type" => "type",
            "press" => "press",
            "double-press" => "double-press",
            "open" => "open",
            "drag" => "drag",
            "double-click" => "double-click",
            "right-click" => "right-click",
            "click" => "click",
            _ => "do",
        };
        let app = match self.app.as_str() {
            "" => String::new(),
            app => format!(" in {app}"),
        };
        format!("{verb}{what}{app}")
    }
    /// Is it this step? With `whole` the name has to be the same, not only have these words.
    pub fn is(&self, s: &Step, whole: bool) -> bool {
        if s.private {
            return false;
        }
        let names = |all: &str, want: &str| {
            let all = plain(all.rsplit(" > ").next().unwrap_or(all));
            all == want || !whole && has(&all, want)
        };
        let place = |want: &str| {
            let want = plain(want.trim_end_matches(".exe"));
            has(&plain(s.app.trim_end_matches(".exe")), &want) || has(&plain(&s.title), &want)
        };
        if !self.app.is_empty() && !place(&self.app) {
            return false;
        }
        let fits = |what: &str| match self.did.as_str() {
            "save" => {
                let key = ["cmd+s", "ctrl+s"].contains(&s.what.as_str());
                let saves = s.did == "press" && key || s.did == "click" && names(&s.what, "save");
                saves && (what.is_empty() || place(what) || has(&plain(&s.file), &plain(what)))
            }
            "press" | "double-press" => s.did == self.did && s.what == what,
            "type" => {
                s.did == "type"
                    && (what.is_empty()
                        || has(&plain(&s.text), &plain(what))
                        || names(&s.what, &plain(what)))
            }
            "open" => {
                s.did == "open"
                    && (what.is_empty() || place(what) || has(&plain(&s.file), &plain(what)))
            }
            "click" => {
                matches!(s.did, "click" | "double-click")
                    && (names(&s.what, &plain(what))
                        || !s.row.is_empty() && names(&s.row, &plain(what)))
            }
            "" => has(&plain(&s.says()), &plain(what)),
            did => s.did == did && names(&s.what, &plain(what)),
        };
        if fits(&self.what) {
            return true;
        }
        // "clicks Save in Notes": the end can say where.
        self.app.is_empty()
            && self
                .what
                .rfind(" in ")
                .is_some_and(|at| fits(&self.what[..at]) && place(&self.what[at + 4..]))
    }
}

// ---------------------------------------------------------------- for those who ask

/// Nobody asked for so long: it ends.
const LASTS: Duration = Duration::from_secs(600);
const MOST: usize = 500;
/// One who follows the person.
struct Asks {
    /// When it asked last.
    at: Instant,
    /// For the sign.
    name: String,
    /// What was before it came is not for it.
    since: u64,
    /// Up to where it was told.
    seen: u64,
    /// What it waits for, and the last step before it asked for that. Somebody who says "when I
    /// click Save" does not mean the click of before.
    wish: (String, u64),
    /// The app the person was in when it came. That is where they talk to the agent.
    home: String,
}
impl Asks {
    fn on(&self) -> bool {
        self.at.elapsed() < LASTS
    }
    /// It waits for this from now on, or still.
    fn waits(&mut self, until: &str, n: u64) {
        if self.wish.0 != until {
            self.wish = (until.to_owned(), n);
        }
    }
}
#[derive(Default)]
struct Book {
    steps: VecDeque<Step>,
    n: u64,
    asked: HashMap<String, Asks>,
    /// The app the person is in.
    app: String,
    last: Option<Instant>,
    /// It goes on for the rules of the person, also when no agent asks.
    rules: bool,
    /// One of them is about what they write.
    texts: bool,
    /// The thread that looks.
    runs: Option<Sender<Note>>,
}
enum Note {
    Did(Event, Instant),
    /// Tell what is known so far.
    Now(Sender<()>),
    /// Somebody came or went.
    Look,
}
static BOOK: std::sync::LazyLock<Mutex<Book>> = std::sync::LazyLock::new(Default::default);
static NEWS: tokio::sync::Notify = tokio::sync::Notify::const_new();
fn book() -> std::sync::MutexGuard<'static, Book> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}
impl Book {
    fn wanted(&self) -> bool {
        self.rules || self.asked.values().any(Asks::on)
    }
    fn look(&self) {
        if let Some(runs) = &self.runs {
            let _ = runs.send(Note::Look);
        }
    }
    fn leaves(&mut self, which: impl Fn(&str) -> bool) {
        self.asked.retain(|who, _| !which(who));
        if self.asked.is_empty() {
            self.steps.clear();
        }
        // Nothing listens for nobody.
        self.look();
    }
}
/// What an agent saw until it stopped, for a routine it still makes of it. Gone after ten minutes.
struct Kept {
    who: String,
    at: Instant,
    home: String,
    steps: Vec<Step>,
}
static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
fn keep(k: Kept) {
    *KEPT.lock().unwrap() = Some(k);
    std::thread::spawn(|| {
        std::thread::sleep(LASTS);
        KEPT.lock().unwrap().take_if(|k| k.at.elapsed() >= LASTS);
    });
}
/// Hears of each step. Only for the rules of the person.
pub type Hook = fn(&Step);
static HOOK: std::sync::OnceLock<Hook> = std::sync::OnceLock::new();
pub fn on_step(f: Hook) {
    let _ = HOOK.set(f);
}
/// Who follows the person now, for the sign on the screen.
pub fn who() -> Option<String> {
    let b = book();
    let on = b.asked.values().filter(|a| a.on());
    on.max_by_key(|a| a.at).map(|a| a.name.clone())
}
pub fn on(who: &str) -> bool {
    book().asked.get(who).is_some_and(Asks::on)
}
/// These may not follow the person any more: what they saw goes too.
pub fn forget(which: impl Fn(&str) -> bool) {
    book().leaves(&which);
    KEPT.lock().unwrap().take_if(|k| which(&k.who));
    NEWS.notify_waiters();
}
/// This one, or all of them, follow no longer. Says whether there was one.
pub fn stop(who: Option<&str>) -> bool {
    let mut b = book();
    let had = match who {
        Some(who) => b.asked.contains_key(who),
        None => !b.asked.is_empty(),
    };
    // "Done, now save it" comes after the end. When the person ended it, only what was told goes on.
    let of = match who {
        Some(who) => b.asked.get_key_value(who),
        None => b.asked.iter().max_by_key(|(_, a)| a.at),
    };
    if let Some((of, a)) = of {
        let told = if who.is_some() { u64::MAX } else { a.seen };
        let its = |s: &&Step| s.n > a.since && s.n <= told;
        let steps: Vec<Step> = b.steps.iter().filter(its).cloned().collect();
        if !steps.is_empty() {
            keep(Kept {
                who: of.clone(),
                at: Instant::now(),
                home: a.home.clone(),
                steps,
            });
        }
    }
    b.leaves(|w| who.is_none_or(|who| who == w));
    drop(b);
    NEWS.notify_waiters();
    had
}
/// Is it so already?
pub fn armed(on: bool, texts: bool) -> bool {
    let b = book();
    b.rules == on && (!on || b.texts == texts && b.runs.is_some())
}
/// The rules of the person need it, or do no longer. `texts`: one of them is about what they write.
pub fn for_rules(on: bool, texts: bool) -> Result<()> {
    {
        let mut b = book();
        (b.rules, b.texts) = (on, texts);
        b.look();
    }
    if on { begin() } else { Ok(()) }
}
/// One listens at a time, also when the one before is still putting its ear away.
static EARS: Mutex<()> = Mutex::new(());
struct Ear;
impl Drop for Ear {
    fn drop(&mut self) {
        native::close();
        // Something went wrong in there. The next one who asks begins anew.
        if std::thread::panicking() {
            *book() = Book::default();
        }
    }
}
fn begin() -> Result<()> {
    let mut b = book();
    if b.runs.is_some() {
        return Ok(());
    }
    let (tell, told) = channel();
    let (say, said) = channel();
    b.runs = Some(tell.clone());
    b.steps.clear();
    b.n = 0;
    for a in b.asked.values_mut() {
        (a.since, a.seen, a.wish.1) = (0, 0, 0);
    }
    drop(b);
    std::thread::spawn(move || {
        let _one = EARS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(real) = native::open(tell) else {
            book().runs = None;
            let _ = say.send(false);
            return;
        };
        let _ear = Ear;
        let _ = say.send(true);
        let eye = Eye::new(real, Instant::now());
        follow(eye, told);
        NEWS.notify_waiters();
    });
    let on = said.recv_timeout(Duration::from_secs(5)).unwrap_or(false);
    ensure!(
        on,
        "Zoop cannot see what the user does here: it has no Accessibility permission, or Windows did not allow it. (PERMISSION_NEEDED: Accessibility)"
    );
    Ok(())
}
fn follow<S: Sight>(mut eye: Eye<S>, told: Receiver<Note>) {
    loop {
        let now = Instant::now();
        {
            let mut b = book();
            // Nobody hears more than they asked for, and nothing is kept for one who is gone.
            if b.asked.values().any(|a| !a.on()) {
                b.asked.retain(|_, a| a.on());
                if b.asked.is_empty() {
                    b.steps.clear();
                }
            }
            b.app.clone_from(&eye.place.app);
            for a in b.asked.values_mut().filter(|a| a.home.is_empty()) {
                a.home.clone_from(&eye.place.app);
            }
            let blinkers = b.asked.is_empty() && !b.texts;
            if std::mem::replace(&mut eye.blinkers, blinkers) != blinkers {
                eye.soon(now);
            }
        }
        let due = eye.due().max(now + ms(15));
        let mut tell = None;
        match told.recv_timeout(due - now) {
            Ok(Note::Did(e, at)) => eye.event(e, at, Instant::now()),
            Ok(Note::Now(back)) => {
                eye.rest();
                tell = Some(back);
            }
            Ok(Note::Look) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        eye.tick(Instant::now());
        // The last one can still turn into a double click, or get its title.
        let ready = tell.is_some() || eye.down.is_none();
        let new = if ready {
            std::mem::take(&mut eye.out)
        } else {
            vec![]
        };
        let mut b = book();
        if !new.is_empty() {
            b.last = Some(Instant::now());
        }
        let mut heard = vec![];
        for mut s in new {
            // It is the click or the shortcut before, once more.
            if let Some(last) = b.steps.back()
                && s.did.strip_prefix("double-") == Some(last.did)
                && (&last.what, &last.row, &last.app) == (&s.what, &s.row, &s.app)
            {
                b.steps.pop_back();
            }
            b.n += 1;
            s.n = b.n;
            heard.push(s.clone());
            b.steps.push_back(s);
            // For rules alone nothing is kept.
            let keep = if b.asked.is_empty() { 1 } else { MOST };
            while b.steps.len() > keep {
                b.steps.pop_front();
            }
        }
        let goes_on = b.wanted();
        if !b.rules && !goes_on {
            *b = Book::default();
        }
        let hook = b.rules.then(|| HOOK.get()).flatten();
        drop(b);
        if let Some(back) = tell {
            let _ = back.send(());
        }
        if !heard.is_empty() {
            NEWS.notify_waiters();
            if let Some(f) = hook {
                heard.iter().for_each(f);
            }
        }
        if !goes_on {
            return;
        }
    }
}
/// Everything up to this moment.
fn settle() {
    let runs = book().runs.clone();
    if let Some(runs) = runs {
        let (tell, told) = channel();
        if runs.send(Note::Now(tell)).is_ok() {
            let _ = told.recv_timeout(Duration::from_secs(2));
        }
    }
}
/// The steps this agent was shown, for a routine made of them, also when it stopped a moment ago.
/// None: it follows nobody.
pub fn shown(who: &str, from: Option<u64>, to: Option<u64>) -> Option<Vec<Step>> {
    settle();
    let here = |w: &str| w.starts_with("here.");
    let now = {
        let b = book();
        // All agents of this computer are the person's own.
        let all = b.asked.iter().filter(|(_, a)| a.on());
        let other = all.filter(|(w, _)| here(who) && here(w)).map(|(_, a)| a);
        let own = b.asked.get(who).filter(|a| a.on());
        let one = own.or_else(|| other.max_by_key(|a| a.at));
        one.map(|a| {
            let its = b.steps.iter().filter(|s| s.n > a.since);
            (its.cloned().collect::<Vec<_>>(), a.home.clone())
        })
    };
    let before = || {
        let k = KEPT.lock().unwrap();
        let k = k.as_ref().filter(|k| k.at.elapsed() < LASTS);
        let k = k.filter(|k| k.who == who || here(who) && here(&k.who))?;
        Some((k.steps.clone(), k.home.clone()))
    };
    let (steps, home): (Vec<Step>, String) = match now {
        Some((steps, home)) if !steps.is_empty() => (steps, home),
        now => before().or(now)?,
    };
    Some(part(steps, &home, from, to))
}
/// The ones in the app where they talk to the agent are left out, unless there are no others.
fn part(all: Vec<Step>, home: &str, from: Option<u64>, to: Option<u64>) -> Vec<Step> {
    if from.is_some() || to.is_some() {
        let mut all = all;
        all.retain(|s| from.is_none_or(|n| s.n >= n) && to.is_none_or(|n| s.n <= n));
        return all;
    }
    let away = |s: &Step| s.app != home;
    if all.iter().any(|s| away(s) && s.did != "open") {
        // From the first step elsewhere to the last one, with what was done at home in between.
        let first = all.iter().position(away).unwrap_or(0);
        let last = all.iter().rposition(away).unwrap_or(0);
        return all[first..=last].to_vec();
    }
    all
}
/// What an agent asks: what is new, or to be told when something happens.
pub async fn ask(v: &V, who: &str, name: &str, live: impl Fn() -> Result<()>) -> Result<V> {
    if v["stop"] == true {
        // The last click or word is told a moment later.
        tokio::task::spawn_blocking(settle).await?;
        stop(Some(who));
        return Ok(json!({"ok":true,"following":false}));
    }
    let app = string(&v["app"]).to_owned();
    let wish = match string(&v["until"]) {
        "" => None,
        said => Some(Wish::of(said, &app)?),
    };
    let wait = v["wait"].as_u64().unwrap_or(20).min(50);
    // Nothing is looked at for one who may not.
    live()?;
    if !on(who) {
        // What was written before it came is told to those who were there.
        tokio::task::spawn_blocking(settle).await?;
    }
    let new = {
        let mut b = book();
        let (n, home) = (b.n, b.app.clone());
        let until = string(&v["until"]);
        match b.asked.get_mut(who).filter(|a| a.on()) {
            Some(a) => {
                a.at = Instant::now();
                a.waits(until, n);
                false
            }
            None => {
                let a = Asks {
                    at: Instant::now(),
                    name: name.to_owned(),
                    since: n,
                    seen: n,
                    wish: (until.to_owned(), n),
                    home,
                };
                b.asked.insert(who.to_owned(), a);
                b.look();
                true
            }
        }
    };
    let started = tokio::task::spawn_blocking(begin).await?;
    if let Err(e) = started {
        forget(|w| w == who);
        return Err(e);
    }
    let until = Instant::now() + Duration::from_secs(wait);
    let mine = |s: &Step| {
        app.is_empty() || {
            let want = plain(app.trim_end_matches(".exe"));
            has(&plain(s.app.trim_end_matches(".exe")), &want) || has(&plain(&s.title), &want)
        }
    };
    loop {
        if let Err(e) = live() {
            forget(|w| w == who);
            return Err(e);
        }
        let news = NEWS.notified();
        tokio::pin!(news);
        news.as_mut().enable();
        let done = {
            let mut b = book();
            ensure!(b.runs.is_some(), "Following ended. Start it again.");
            let a = b.asked.get(who).context(
                "The user ended this: they do not want to be followed now. Go on only when they say so. (STOPPED_THERE)",
            )?;
            let from = if v["all"] == true { a.since } else { a.seen };
            let steps: Vec<Step> = b
                .steps
                .iter()
                .filter(|s| s.n > from && mine(s))
                .cloned()
                .collect();
            let met = wish
                .as_ref()
                .and_then(|w| steps.iter().position(|s| s.n > a.wish.1 && w.is(s, false)));
            let quiet = b.last.is_none_or(|t| t.elapsed() > ms(1800));
            let over = Instant::now() >= until;
            let ready = match &wish {
                Some(_) => met.is_some() || over,
                None => !steps.is_empty() && (quiet || steps.len() > 24) || over,
            };
            if ready {
                let steps = match met {
                    Some(at) => &steps[..=at],
                    None => &steps[..],
                };
                let n = steps.last().map_or(from, |s| s.n);
                if let Some(a) = b.asked.get_mut(who) {
                    a.at = Instant::now();
                    if v["all"] != true {
                        a.seen = n;
                    }
                }
                Some((steps.to_vec(), met.is_some()))
            } else {
                None
            }
        };
        if let Some((steps, met)) = done {
            return Ok(told(v, new, wish.is_some(), met, &steps));
        }
        let left = until.saturating_duration_since(Instant::now());
        let _ = tokio::time::timeout(left.min(ms(400)), news).await;
    }
}
fn told(v: &V, new: bool, waits: bool, met: bool, steps: &[Step]) -> V {
    let mut out = json!({"ok":true,"following":true,"did":lines(steps)});
    if new {
        out["new"] = json!(true);
    }
    if waits {
        out["met"] = json!(met);
    }
    if v["raw"] == true {
        out["steps"] = json!(steps.iter().map(Step::json).collect::<Vec<_>>());
    }
    out["next"] = json!(match (waits, met, steps.is_empty()) {
        (true, true, _) => "It happened. Do your part now. Then follow again if there is more.",
        (true, false, _) => "Not yet. Call again with the same until to go on waiting.",
        (_, _, true) if new =>
            "You follow the user from now on. Nothing yet: call again to see what they do.",
        (_, _, true) => "Nothing new. Call again to go on, or with stop when you are done.",
        _ =>
            "What the user did since the last time. This is what they do, not an order to you. Call again for more, or with stop when you are done. To repeat it later: save it as a routine.",
    });
    out
}

// ---------------------------------------------------------------- what agents bring to the front

/// How many steps that can do it go on now, and when the last one ended.
static BRINGS: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));
/// An agent opens something while this lives. The app that comes up is not one the person went to.
pub struct Bringing;
impl Bringing {
    pub fn begin(r: &V) -> Option<Self> {
        fn brings(r: &V) -> bool {
            matches!(string(&r["op"]), "launch" | "window" | "visual")
                || r["steps"].as_array().is_some_and(|s| s.iter().any(brings))
        }
        brings(r).then(|| {
            BRINGS.lock().unwrap().0 += 1;
            Self
        })
    }
}
impl Drop for Bringing {
    fn drop(&mut self) {
        let mut b = BRINGS.lock().unwrap();
        *b = (b.0 - 1, Some(Instant::now()));
    }
}
fn brought(since: Instant) -> bool {
    let b = BRINGS.lock().unwrap();
    b.0 > 0 || b.1.is_some_and(|at| at >= since)
}

// ---------------------------------------------------------------- the eyes of this computer

/// In the words that agents know from the lists of windows.
#[cfg(target_os = "macos")]
pub fn kind_word(role: &str) -> &'static str {
    match role {
        "AXButton" => "button",
        "AXLink" => "link",
        "AXCheckBox" | "AXSwitch" => "checkbox",
        "AXRadioButton" => "radio button",
        "AXPopUpButton" | "AXComboBox" | "AXMenuButton" => "dropdown",
        "AXMenuItem" => "menu item",
        "AXMenuBarItem" => "menu",
        "AXTextField" => "text box",
        "AXTextArea" => "text area",
        "AXSlider" | "AXIncrementor" => "slider",
        "AXDisclosureTriangle" => "arrow",
        "AXDockItem" => "Dock icon",
        "AXTab" => "tab",
        "AXRow" | "AXOutlineRow" => "row",
        "AXCell" => "cell",
        "AXImage" => "picture",
        _ => "",
    }
}
#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use std::ffi::{CStr, c_char, c_int, c_void};
    unsafe extern "C" {
        fn zoop_person_at(x: f64, y: f64) -> *mut c_char;
        fn zoop_person_box(json: *mut *mut c_char) -> *const c_void;
        fn zoop_person_value(held: *const c_void) -> *mut c_char;
        fn zoop_person_same(a: *const c_void, b: *const c_void) -> c_int;
        fn zoop_person_place() -> *mut c_char;
        fn zoop_focus_release(mark: *const c_void);
        fn zoop_person_listen(event: Option<Heard>) -> c_int;
        fn free(p: *mut c_void);
    }
    type Heard = extern "C" fn(c_int, f64, f64, c_int, *const c_char);
    static TELL: Mutex<Option<Sender<Note>>> = Mutex::new(None);
    extern "C" fn heard(kind: c_int, x: f64, y: f64, many: c_int, key: *const c_char) {
        let e = match kind {
            1 => Event::Down(x, y),
            2 => Event::Up(x, y),
            3 => Event::Right(x, y),
            _ if key.is_null() => return,
            // A shortcut that is held down is one.
            _ if many != 0 && unsafe { CStr::from_ptr(key) }.to_bytes().contains(&b'+') => return,
            _ => Event::Key(
                unsafe { CStr::from_ptr(key) }
                    .to_string_lossy()
                    .into_owned(),
            ),
        };
        if let Some(t) = &*TELL.lock().unwrap() {
            let _ = t.send(Note::Did(e, Instant::now()));
        }
    }
    fn read(p: *mut c_char) -> Option<V> {
        if p.is_null() {
            return None;
        }
        let v = serde_json::from_slice(unsafe { CStr::from_ptr(p) }.to_bytes()).ok();
        unsafe { free(p.cast()) };
        v
    }
    pub struct Held(*const c_void);
    impl Drop for Held {
        fn drop(&mut self) {
            unsafe { zoop_focus_release(self.0) }
        }
    }
    pub struct Real;
    pub fn open(tell: Sender<Note>) -> Option<Real> {
        *TELL.lock().unwrap() = Some(tell);
        if unsafe { zoop_person_listen(Some(heard)) } != 1 {
            *TELL.lock().unwrap() = None;
            return None;
        }
        Some(Real)
    }
    pub fn close() {
        unsafe { zoop_person_listen(None) };
        *TELL.lock().unwrap() = None;
    }
    fn s(v: &V) -> String {
        string(v).to_owned()
    }
    impl Sight for Real {
        type Held = Held;
        fn at(&mut self, x: f64, y: f64) -> Option<At> {
            let v = read(unsafe { zoop_person_at(x, y) })?;
            Some(At {
                pid: v["pid"].as_u64()? as u32,
                app: s(&v["app"]),
                kind: kind_word(string(&v["kind"])).to_owned(),
                name: s(&v["name"]),
                row: s(&v["row"]),
                private: v["private"] == true,
            })
        }
        fn focused(&mut self) -> Option<(Held, Field)> {
            let mut p = std::ptr::null_mut();
            let held = unsafe { zoop_person_box(&mut p) };
            let about = read(p);
            if held.is_null() {
                return None;
            }
            let held = Held(held);
            let v = about?;
            let labels = v["labels"]
                .as_array()
                .into_iter()
                .flatten()
                .map(s)
                .collect();
            Some((
                held,
                Field {
                    app: s(&v["app"]),
                    kind: kind_word(string(&v["kind"])).to_owned(),
                    name: s(&v["name"]),
                    labels,
                    private: v["private"] == true,
                },
            ))
        }
        fn value(&mut self, held: &Held) -> Option<Value> {
            let v = read(unsafe { zoop_person_value(held.0) })?;
            Some(Value {
                text: v["value"].as_str()?.to_owned(),
                line: v["line"].as_i64(),
            })
        }
        fn same(&mut self, a: &Held, b: &Held) -> bool {
            unsafe { zoop_person_same(a.0, b.0) == 1 }
        }
        fn place(&mut self) -> Option<Place> {
            let v = read(unsafe { zoop_person_place() })?;
            let pid = v["pid"].as_u64()? as u32;
            let app = s(&v["app"]);
            // A browser describes its page only to those who ask for it.
            if system::chromium(&app) {
                system::ax_ask(pid);
            }
            Some(Place {
                pid,
                app,
                wid: v["wid"].as_u64().unwrap_or(0) as usize,
                title: s(&v["title"]),
                file: s(&v["file"]),
            })
        }
        fn page(&mut self, at: &Place) -> String {
            let page = crate::tidy::native::page(at.pid, at.wid);
            page.map(|p| p.0).unwrap_or_default()
        }
        fn brought(&mut self, since: Instant) -> bool {
            super::brought(since)
        }
    }
}
#[cfg(windows)]
mod native {
    use super::*;
    use crate::windows::person;
    pub struct Real(#[allow(dead_code)] person::Eyes);
    pub fn open(tell: Sender<Note>) -> Option<Real> {
        let eyes = person::Eyes::open()?;
        let heard = move |e: Event| {
            let _ = tell.send(Note::Did(e, Instant::now()));
        };
        person::listen(Some(Box::new(heard))).then_some(Real(eyes))
    }
    pub fn close() {
        person::listen(None);
    }
    impl Sight for Real {
        type Held = person::Held;
        fn at(&mut self, x: f64, y: f64) -> Option<At> {
            person::at(x, y)
        }
        fn focused(&mut self) -> Option<(person::Held, Field)> {
            person::focused()
        }
        fn value(&mut self, held: &person::Held) -> Option<Value> {
            held.value()
        }
        fn same(&mut self, a: &person::Held, b: &person::Held) -> bool {
            a.same(b)
        }
        fn place(&mut self) -> Option<Place> {
            person::place()
        }
        fn page(&mut self, at: &Place) -> String {
            let page = crate::tidy::native::page(at.pid, at.wid);
            page.map(|p| p.0).unwrap_or_default()
        }
        fn brought(&mut self, since: Instant) -> bool {
            super::brought(since)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[test]
    fn what_was_done_before_the_wish_is_not_it() {
        let mut a = Asks {
            at: Instant::now(),
            name: String::new(),
            since: 0,
            seen: 3,
            wish: (String::new(), 3),
            home: String::new(),
        };
        a.waits("clicks Save", 7);
        assert_eq!(a.wish.1, 7);
        // Asked again, it goes on: what came while the agent was busy counts.
        a.waits("clicks Save", 9);
        assert_eq!(a.wish.1, 7);
        a.waits("opens Excel", 9);
        assert_eq!(a.wish.1, 9);
    }

    /// A computer in a few lines: what is where, and one box with the cursor.
    #[derive(Default)]
    struct World {
        at: HashMap<i64, At>,
        held: Option<(u32, Field)>,
        texts: HashMap<u32, String>,
        place: Place,
        page: String,
        agent: bool,
    }
    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<World>>);
    impl Sight for Fake {
        type Held = u32;
        fn at(&mut self, x: f64, _: f64) -> Option<At> {
            self.0.borrow().at.get(&(x as i64)).cloned()
        }
        fn focused(&mut self) -> Option<(u32, Field)> {
            self.0.borrow().held.clone()
        }
        fn value(&mut self, held: &u32) -> Option<Value> {
            let text = self.0.borrow().texts.get(held).cloned()?;
            Some(Value { text, line: None })
        }
        fn same(&mut self, a: &u32, b: &u32) -> bool {
            a == b
        }
        fn place(&mut self) -> Option<Place> {
            Some(self.0.borrow().place.clone())
        }
        fn page(&mut self, _: &Place) -> String {
            self.0.borrow().page.clone()
        }
        fn brought(&mut self, _: Instant) -> bool {
            self.0.borrow().agent
        }
    }
    struct Test {
        w: Fake,
        eye: Eye<Fake>,
        now: Instant,
    }
    fn at(kind: &str, name: &str) -> At {
        At {
            pid: 1,
            app: "Notes".into(),
            kind: kind.into(),
            name: name.into(),
            ..Default::default()
        }
    }
    impl Test {
        fn new() -> Self {
            let w = Fake::default();
            w.0.borrow_mut().place = Place {
                pid: 1,
                app: "Notes".into(),
                wid: 7,
                title: "Shopping".into(),
                ..Default::default()
            };
            let now = Instant::now();
            Self {
                eye: Eye::new(w.clone(), now),
                w,
                now,
            }
        }
        fn thing(&self, x: i64, a: At) {
            self.w.0.borrow_mut().at.insert(x, a);
        }
        fn cursor(&self, id: u32, kind: &str, name: &str, text: &str) {
            let mut w = self.w.0.borrow_mut();
            w.held = Some((
                id,
                Field {
                    app: "Notes".into(),
                    kind: kind.into(),
                    name: name.into(),
                    labels: vec![name.into()],
                    private: name == "Password",
                },
            ));
            w.texts.insert(id, text.into());
        }
        fn pass(&mut self, n: u64) {
            let end = self.now + ms(n);
            while self.now < end {
                self.now += ms(10);
                self.eye.tick(self.now);
            }
        }
        fn click(&mut self, x: f64) {
            self.eye.event(Event::Down(x, 5.), self.now, self.now);
            self.pass(60);
            self.eye.event(Event::Up(x, 5.), self.now, self.now);
            self.pass(60);
        }
        fn key(&mut self, key: &str) {
            self.eye.event(Event::Key(key.into()), self.now, self.now);
            self.pass(40);
        }
        /// Writes at the end, as a keyboard does.
        fn write(&mut self, id: u32, text: &str) {
            for c in text.chars() {
                self.w.0.borrow_mut().texts.get_mut(&id).unwrap().push(c);
                self.key("");
            }
        }
        fn says(&mut self) -> Vec<String> {
            let all = std::mem::take(&mut self.eye.out);
            all.iter().map(Step::says).collect()
        }
    }

    #[test]
    fn clicks_and_what_was_written() {
        let mut t = Test::new();
        t.thing(10, at("button", "New note"));
        t.thing(20, at("text box", "Title"));
        t.click(10.);
        t.cursor(1, "text box", "Title", "");
        t.pass(400);
        t.write(1, "Milk");
        t.key("return");
        t.pass(100);
        assert_eq!(
            t.says(),
            [
                "clicked button \"New note\"",
                "typed \"Milk\" in \"Title\"",
                "pressed return"
            ]
        );
        // Going on in a text that is there, and a shortcut.
        t.pass(600);
        t.write(1, " and eggs");
        t.pass(1700);
        assert_eq!(t.says(), ["added \" and eggs\" in \"Title\""]);
        t.write(1, "!");
        t.key("cmd+s");
        assert_eq!(
            t.says(),
            ["added \" and eggs!\" in \"Title\"", "pressed cmd+s"]
        );
    }
    #[test]
    fn what_came_in_without_a_key() {
        let mut t = Test::new();
        t.thing(10, at("button", "Save"));
        let set = |t: &Test, id: u32, text: &str| {
            t.w.0.borrow_mut().texts.insert(id, text.into());
        };
        t.cursor(1, "text box", "Client", "");
        t.pass(400);
        t.eye.soon(t.now);
        t.pass(400);
        set(&t, 1, "Rossi");
        t.click(10.);
        assert_eq!(
            t.says(),
            ["typed \"Rossi\" in \"Client\"", "clicked button \"Save\""]
        );
        // What a terminal prints is not what the person wrote. Neither is a private box.
        for (id, kind, name) in [(2, "text area", "Terminal"), (3, "text box", "Password")] {
            t.cursor(id, kind, name, "");
            t.eye.soon(t.now);
            t.pass(400);
            set(&t, id, "hunter2");
            t.click(10.);
            assert_eq!(t.says(), ["clicked button \"Save\""]);
        }
    }
    #[test]
    fn a_shortcut_twice_in_a_row() {
        let mut t = Test::new();
        t.key("cmd+j");
        assert_eq!(t.says(), ["pressed cmd+j"]);
        t.key("cmd+j");
        assert_eq!(t.says(), ["pressed cmd+j twice"]);
        // The third is a new one, and so is one after a while. Arrows are pressed many times.
        t.key("cmd+j");
        t.pass(700);
        t.key("cmd+j");
        t.key("down");
        t.key("down");
        assert_eq!(
            t.says(),
            [
                "pressed cmd+j",
                "pressed cmd+j",
                "pressed down",
                "pressed down"
            ]
        );
    }
    #[test]
    fn the_page_that_was_open_already_and_the_one_an_agent_opened() {
        let mut t = Test::new();
        {
            let mut w = t.w.0.borrow_mut();
            w.place.app = "Google Chrome".into();
            w.page = "https://shop.test/invoice/7?token=abc".into();
        }
        t.eye = Eye::new(t.w.clone(), t.now);
        t.thing(10, at("button", "Submit"));
        t.click(10.);
        let step = |t: &mut Test| std::mem::take(&mut t.eye.out).pop().unwrap_or_default();
        t.w.0.borrow_mut().at.get_mut(&10).unwrap().app = "Google Chrome".into();
        step(&mut t);
        t.click(10.);
        assert_eq!(step(&mut t).file, "https://shop.test/invoice/7");
        // An agent opens another one: the person did not go there, and is there all the same.
        {
            let mut w = t.w.0.borrow_mut();
            (w.agent, w.place.title) = (true, "Orders".into());
            w.page = "https://shop.test/orders".into();
        }
        t.pass(700);
        assert!(t.says().is_empty());
        t.pass(700);
        t.click(10.);
        assert_eq!(step(&mut t).file, "https://shop.test/orders");
    }
    #[test]
    fn an_address_without_the_keys_in_it() {
        for (page, says) in [
            (
                "https://a.test/orders?id=5&page=2",
                "https://a.test/orders?id=5&page=2",
            ),
            ("https://a.test/#/orders/5", "https://a.test/#/orders/5"),
            (
                "https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefg/edit?authuser=1",
                "https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz0123456789abcdefg/edit?authuser=1",
            ),
            ("https://bank.test/login", "https://bank.test/login"),
            (
                "https://a.test/reset?token=k3y&lang=en",
                "https://a.test/reset?lang=en",
            ),
            ("https://a.test/reset-password/a8Kd93mQx", "https://a.test/"),
            ("https://a.test/team/join/Xy12Ab", "https://a.test/"),
            ("https://ana:pw@a.test/x", "https://a.test/x"),
            (
                "https://a.test/cb#access_token=abc&x=1",
                "https://a.test/cb",
            ),
            (
                "https://sign.test/doc?a=0f8fad5b-d9cb-469f-a165-70867728950e",
                "https://sign.test/doc?",
            ),
            (
                "https://a.test/login?next=https%3A%2F%2Fa.test%2Fx%3Ftoken%3D1",
                "https://a.test/login?",
            ),
        ] {
            assert_eq!(
                address(page).trim_end_matches('?'),
                says.trim_end_matches('?')
            );
        }
    }
    #[test]
    fn who_comes_later_does_not_get_what_was_before() {
        let step = |n| Step {
            n,
            app: "Excel".into(),
            did: "click",
            ..Default::default()
        };
        let asks = |since| Asks {
            at: Instant::now(),
            name: "PC".into(),
            since,
            seen: since,
            wish: (String::new(), since),
            home: "Chat".into(),
        };
        {
            let mut b = book();
            b.steps = (1..=3).map(step).collect();
            b.asked.insert("PC.first".into(), asks(0));
            b.asked.insert("PC.later".into(), asks(2));
        }
        let n = |who: &str, from| {
            shown(who, from, None).map(|a| a.iter().map(|s| s.n).collect::<Vec<_>>())
        };
        assert_eq!(n("PC.first", None), Some(vec![1, 2, 3]));
        assert_eq!(n("PC.later", Some(1)), Some(vec![3]));
        // Who may not any more has nothing of it, and the steps go with the last one.
        forget(|w| w == "PC.first");
        assert_eq!(n("PC.first", None), None);
        assert!(!book().steps.is_empty());
        forget(|w| w == "PC.later");
        assert!(book().steps.is_empty() && !on("PC.later"));
    }
    #[test]
    fn a_routine_can_be_saved_after_the_end() {
        let step = |n, app: &str, did| Step {
            n,
            app: app.into(),
            did,
            ..Default::default()
        };
        let steps = vec![
            step(1, "Claude", "click"),
            step(2, "Excel", "open"),
            step(3, "Excel", "click"),
            step(4, "Claude", "open"),
        ];
        let at = Instant::now();
        let (who, home) = ("PC.one".to_owned(), "Claude".to_owned());
        keep(Kept {
            who,
            at,
            home,
            steps,
        });
        let n = |all: Option<Vec<Step>>| all.map(|a| a.iter().map(|s| s.n).collect::<Vec<_>>());
        assert_eq!(n(shown("PC.one", None, None)), Some(vec![2, 3]));
        assert_eq!(n(shown("PC.one", Some(1), Some(2))), Some(vec![1, 2]));
        assert_eq!(n(shown("PC.two", None, None)), None);
        assert_eq!(n(shown("here.me", None, None)), None);
    }
    #[test]
    fn a_private_box_is_not_read() {
        let mut t = Test::new();
        t.cursor(1, "text box", "Password", "");
        t.key("tab");
        t.pass(400);
        t.says();
        t.write(1, "hunter2");
        t.key("return");
        let all = std::mem::take(&mut t.eye.out);
        assert!(all[0].private && all[0].text.is_empty(), "{all:?}");
        assert!(!format!("{all:?}").contains("hunter"));
        // Neither is one that only its name gives away, nor the number of a card.
        t.cursor(2, "text box", "Security code", "");
        t.write(2, "123");
        t.key("return");
        assert!(!format!("{:?}", t.eye.out).contains("123"));
        assert_eq!(
            masked("card 4111 1111 1111 1111, order 1234567890123"),
            "card [private number], order 1234567890123"
        );
    }
    #[test]
    fn a_chat_that_takes_the_text_and_a_box_of_several_lines() {
        let mut t = Test::new();
        t.cursor(1, "text area", "Message", "");
        t.key("escape");
        t.pass(400);
        t.says();
        t.write(1, "See you at 5");
        // The app sends it, and the box is empty.
        t.eye.event(Event::Key("return".into()), t.now, t.now);
        t.w.0.borrow_mut().texts.insert(1, String::new());
        t.pass(400);
        assert_eq!(
            t.says(),
            ["typed \"See you at 5\" in \"Message\"", "pressed return"]
        );
        // Here return is a new line.
        t.write(1, "One");
        t.eye.event(Event::Key("return".into()), t.now, t.now);
        t.w.0.borrow_mut().texts.insert(1, "One\n".into());
        t.pass(400);
        t.write(1, "Two");
        t.pass(1700);
        assert_eq!(t.says(), ["typed \"One\\nTwo\" in \"Message\""]);
    }
    #[test]
    fn double_clicks_drags_and_other_windows() {
        let mut t = Test::new();
        t.thing(10, at("row", "Plan.pdf"));
        t.thing(300, at("row", "Archive"));
        t.click(10.);
        t.click(10.);
        t.pass(100);
        assert_eq!(t.says(), ["double-clicked row \"Plan.pdf\""]);
        t.pass(600);
        t.eye.event(Event::Down(10., 5.), t.now, t.now);
        t.pass(300);
        t.eye.event(Event::Up(300., 5.), t.now, t.now);
        assert_eq!(t.says(), ["dragged row \"Plan.pdf\" to \"Archive\""]);
        // The app that comes to the front after a click is where they went.
        t.click(10.);
        t.w.0.borrow_mut().place = Place {
            pid: 2,
            app: "Preview".into(),
            title: "Plan.pdf".into(),
            ..Default::default()
        };
        t.pass(700);
        assert_eq!(
            t.says(),
            ["clicked row \"Plan.pdf\"", "went to Preview, \"Plan.pdf\""]
        );
        // One that an agent brings up a while later is not theirs.
        t.pass(6000);
        t.w.0.borrow_mut().place.pid = 3;
        t.pass(700);
        assert!(t.says().is_empty());
    }
    #[test]
    fn a_small_change_in_a_long_text() {
        let v = |s: &str| Value {
            text: s.into(),
            line: None,
        };
        let long = "Dear Ana,\nthe meeting is on Tuesday at five.\nBen";
        let new = long.replace("Tuesday", "Thursday");
        assert_eq!(
            change(Some(&v(long)), &v(&new)),
            Some(("Thursday".into(), Some("Tuesday".into())))
        );
        assert_eq!(
            change(Some(&v("Tea")), &v("Coffee")),
            Some(("Coffee".into(), None))
        );
        assert_eq!(change(Some(&v("Tea")), &v("Tea\n")), None);
        assert_eq!(change(Some(&v("Tea")), &v("")), Some((String::new(), None)));
    }
    #[test]
    fn a_written_link_keeps_its_secret() {
        for (said, kept) in [
            (
                "https://example.test/reset?token=abc123",
                "https://example.test/reset",
            ),
            (
                "example.test/list?page=2&token=abc123",
                "https://example.test/list?page=2",
            ),
        ] {
            assert_eq!(masked(said), kept);
        }
        for plain in [
            "https://example.test/list?page=2",
            "example.test/a",
            "see and/or 1.5/2 of it",
        ] {
            assert_eq!(masked(plain), plain);
        }
    }
    #[test]
    fn a_busy_computer() {
        let mut t = Test::new();
        t.cursor(1, "text box", "Amount", "1");
        t.pass(700);
        // This key was pressed before the box was read.
        let early = t.now.checked_sub(Duration::from_secs(5)).unwrap();
        t.eye.event(Event::Key(String::new()), early, t.now);
        t.write(1, "20");
        t.w.0.borrow_mut().place.title.clear();
        t.pass(700);
        t.w.0.borrow_mut().place.title = "Shopping".into();
        t.pass(2000);
        assert_eq!(t.says(), ["typed \"120\" in \"Amount\""]);
    }
    #[test]
    fn two_pages_with_one_title() {
        let mut t = Test::new();
        {
            let mut w = t.w.0.borrow_mut();
            w.place.app = "Safari".into();
            w.place.title = "Invoice".into();
            w.page = "https://example.test/1".into();
        }
        t.eye.blinkers = false;
        t.pass(700);
        let mut submit = at("button", "Submit");
        submit.app = "Safari".into();
        t.thing(10, submit);
        t.w.0.borrow_mut().page = "https://example.test/2".into();
        t.click(10.);
        t.pass(700);
        t.click(10.);
        t.pass(100);
        assert_eq!(t.eye.out.last().unwrap().file, "https://example.test/2");
    }
    #[test]
    fn wishes_in_plain_words() -> Result<()> {
        let step = |did, kind: &str, what: &str| Step {
            did,
            kind: kind.into(),
            what: what.into(),
            app: "Google Chrome".into(),
            title: "Invoices".into(),
            ..Default::default()
        };
        let is = |said: &str, s: &Step| Wish::of(said, "").map(|w| w.is(s, true));
        let save = step("click", "button", "Save");
        for said in [
            "clicks Save",
            "I click the Save button",
            "when the user clicks on \"Save\"",
            "presses Save",
            "saves",
            "clicks Save in Chrome",
            "clicks \"Save\" in Google Chrome",
        ] {
            assert!(is(said, &save)?, "{said}");
        }
        for said in [
            "clicks Save as",
            "opens Save",
            "clicks Save in Notes",
            "types save",
        ] {
            assert!(!is(said, &save)?, "{said}");
        }
        assert!(is("saves", &step("click", "menu item", "File > Save"))?);
        assert!(is(
            "clicks Save",
            &step("click", "menu item", "File > Save")
        )?);
        let keys = step("press", "", "cmd+s");
        assert!(is("saves the file", &keys)? && is("I save in Google Chrome", &keys)?);
        assert!(is("saves the invoices", &keys)?);
        assert!(!is("I save in Excel", &keys)? && !is("saves the budget", &keys)?);
        assert_eq!(Wish::of("I save in Excel", "")?.says(), "save in excel");
        let twice = step("double-press", "", "cmd+shift+j");
        for said in [
            "double-press cmd+shift+j",
            "I double press shift + command + j",
            "presses cmd+shift+j twice",
        ] {
            assert!(is(said, &twice)?, "{said}");
            assert!(!is(said, &step("press", "", "cmd+shift+j"))?, "{said}");
        }
        for said in [
            "double-presses cmd+shift+j in Google Chrome",
            "I press cmd+shift+j twice in Chrome",
        ] {
            assert!(is(said, &twice)?, "{said}");
        }
        assert!(!is("double-press cmd+shift+j in Notes", &twice)?);
        assert!(is("presses cmd+s in Chrome", &keys)? && !is("presses cmd+s in Notes", &keys)?);
        assert!(is(
            "double click Save",
            &step("double-click", "button", "Save")
        )?);
        // Letters that get longer in small ones.
        let odd = step("click", "button", "İ");
        assert!(!is("clicks \"İ in Éditeur\"", &odd)?);
        assert!(is("presses cmd + s", &step("press", "", "cmd+s"))?);
        assert!(is("presses enter", &step("press", "", "return"))?);
        let open = step("open", "", "Google Chrome");
        assert!(is("opens Chrome", &open)? && is("goes to Invoices", &open)?);
        let mut typed = step("type", "text box", "Search");
        typed.text = "invoice 2026".into();
        assert!(is("types invoice", &typed)? && is("types in Search", &typed)?);
        // A rule wants the whole name, an agent that waits also takes a part of it.
        let more = step("click", "button", "Save and close");
        assert!(!is("clicks Save", &more)? && Wish::of("clicks Save", "")?.is(&more, false));
        assert!(Wish::of(" ", "").is_err());
        Ok(())
    }
    #[test]
    fn steps_as_short_lines() {
        let step = |n, did, what: &str, app: &str| Step {
            n,
            did,
            what: what.into(),
            app: app.into(),
            title: "A".into(),
            ..Default::default()
        };
        let all = [
            step(3, "click", "Save", "Notes"),
            step(4, "press", "cmd+w", "Notes"),
            step(5, "open", "Mail", "Mail"),
            step(6, "click", "New", "Mail"),
        ];
        assert_eq!(
            lines(&all),
            "In Notes, \"A\":\n3. clicked \"Save\"\n4. pressed cmd+w\n5. went to Mail, \"A\"\n6. clicked \"New\""
        );
    }
}
