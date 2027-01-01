use crate::*;
use std::sync::atomic::{AtomicU8, Ordering};
static EVENTS: AtomicU8 = AtomicU8::new(0);
pub fn safe() -> bool {
    EVENTS.load(Ordering::Acquire) == 0
}
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn zoop_observe(event: extern "C" fn(i32));
    fn zoop_presence(event: extern "C" fn(i32)) -> usize;
    fn zoop_remove(monitor: usize);
}
#[cfg(target_os = "macos")]
extern "C" fn notify(kind: i32) {
    EVENTS.fetch_or(1 << kind, Ordering::Release);
}
pub fn install() {
    #[cfg(target_os = "macos")]
    unsafe {
        zoop_observe(notify)
    }
}
pub fn presence(app: &App, active: bool) {
    #[cfg(target_os = "macos")]
    {
        use std::sync::atomic::AtomicUsize;
        static MONITOR: AtomicUsize = AtomicUsize::new(0);
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            let old = MONITOR.swap(0, Ordering::AcqRel);
            if old != 0 {
                unsafe { zoop_remove(old) }
            }
            if active {
                let monitor = unsafe { zoop_presence(notify) };
                MONITOR.store(monitor, Ordering::Release);
                emit(&a, "host:presence", json!(monitor != 0))
            }
        });
    }
    #[cfg(windows)]
    {
        use std::process::Stdio;
        use tokio::io::{AsyncBufReadExt, BufReader};
        static MONITOR: Mutex<Option<tokio::task::JoinHandle<()>>> = Mutex::new(None);
        let mut slot = MONITOR.lock().unwrap();
        if let Some(old) = slot.take() {
            old.abort()
        }
        if !active {
            return;
        }
        let a = app.clone();
        *slot = Some(tokio::spawn(async move {
            let Ok(exe) = std::env::current_exe() else {
                return;
            };
            let Ok(mut child) =
                tokio::process::Command::new(exe.with_file_name("PairkitePoint.exe"))
                    .arg("--presence")
                    .creation_flags(0x08000000)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .kill_on_drop(true)
                    .spawn()
            else {
                return;
            };
            let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
            let mut ready = false;
            while let Ok(Some(line)) = lines.next_line().await {
                if line == "ready" {
                    ready = true;
                    emit(&a, "host:presence", json!(true));
                    continue;
                }
                if line == "key"
                    && a.webview_windows()
                        .values()
                        .any(|w| w.is_focused().unwrap_or(false))
                {
                    continue;
                }
                if line == "pointer"
                    && let Ok(p) = a.cursor_position()
                    && a.webview_windows().values().any(|w| {
                        if !w.is_visible().unwrap_or(false)
                            || !(w.label() == "banner" || w.is_focused().unwrap_or(false))
                        {
                            return false;
                        }
                        let (Ok(o), Ok(s)) = (w.outer_position(), w.outer_size()) else {
                            return false;
                        };
                        (o.x as f64..o.x as f64 + s.width as f64).contains(&p.x)
                            && (o.y as f64..o.y as f64 + s.height as f64).contains(&p.y)
                    })
                {
                    continue;
                }
                if matches!(line.as_str(), "pointer" | "key") {
                    EVENTS.fetch_or(2, Ordering::Release);
                    break;
                }
            }
            if ready {
                EVENTS.fetch_or(2, Ordering::Release);
            }
            emit(&a, "host:presence", json!(false));
        }));
    }
}
#[cfg(windows)]
fn unlocked() -> bool {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenInputDesktop(flags: u32, inherit: i32, access: u32) -> isize;
        fn CloseDesktop(h: isize) -> i32;
        fn GetUserObjectInformationW(
            h: isize,
            index: i32,
            data: *mut u16,
            n: u32,
            needed: *mut u32,
        ) -> i32;
    }
    unsafe {
        let h = OpenInputDesktop(0, 0, 1);
        if h == 0 {
            return false;
        }
        let mut name = [0u16; 128];
        let mut needed = 0;
        let ok = GetUserObjectInformationW(h, 2, name.as_mut_ptr(), 256, &mut needed) != 0;
        CloseDesktop(h);
        ok && String::from_utf16_lossy(&name)
            .trim_end_matches('\0')
            .eq_ignore_ascii_case("default")
    }
}
/// Nobody can use the apps of a locked computer, not even its user.
pub fn locked() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_locked() -> i32;
        }
        unsafe { zoop_locked() == 1 }
    }
    #[cfg(windows)]
    !unlocked()
}
pub fn poll(app: &App, c: &mut Core) {
    #[cfg(windows)]
    if !unlocked() {
        EVENTS.fetch_or(1, Ordering::Release);
    }
    // Do not clear the fast denial flag before cancelled work sees revocation.
    let events = EVENTS.load(Ordering::Acquire);
    if events == 0 {
        return;
    }
    if events & 1 != 0
        || (events & 2 != 0 && matches!(c.s.role, Role::Host | Role::Local) && !c.s.owner)
    {
        c.engine.revoke();
    }
    EVENTS.fetch_and(!events, Ordering::AcqRel);
    if events & 4 != 0 {
        c.overlay(app, true);
        c.recorder.finish(app, true);
        c.capture.stop(app);
        let _ = c.sync_screen(app);
    }
    if events & 1 != 0 {
        c.close_side();
        c.devices.lock();
        c.history.revoke();
        if c.s.role != Role::Idle {
            c.end(app);
            emit(app, "host:forceEnd", V::Null);
            emit(app, "locked", V::Null)
        }
    } else if events & 2 != 0 && matches!(c.s.role, Role::Host | Role::Local) && !c.s.owner {
        if c.s.role == Role::Local {
            c.recorder.handoff(app, true)
        }
        c.capture.handoff(app, true);
        c.s.owner = true;
        c.s.turn = json!(uuid::Uuid::new_v4().to_string());
        c.reset(app);
        presence(app, false);
        emit(
            app,
            "host:controlChanged",
            json!({"local":true,"turn":c.s.turn,"screen":c.capture.state()}),
        );
        if c.banner(app).is_err() {
            c.end(app);
            emit(app, "host:forceEnd", V::Null)
        }
    }
}

// Called on a blocking worker immediately before handing a shortcut to the
// native backend. Absence of accessibility evidence always denies the key.
/// Why the last keyboard check refused (Mac), for the error the agent reads.
/// Short pieces of one line (at most 16 UTF-16 units each).
fn pieces(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for c in text.chars() {
        let last = out.last_mut().expect("non-empty");
        if last.encode_utf16().count() + c.len_utf16() > 16 {
            out.push(String::new());
        }
        out.last_mut().expect("non-empty").push(c);
    }
    out.retain(|p| !p.is_empty());
    out
}
/// Asks again for a moment. An app that is busy, or a page that draws itself anew, does not always
/// say where the cursor is, and that does not mean that it is gone. Nothing is typed meanwhile.
fn surely(yes: impl Fn() -> bool) -> bool {
    [0, 20, 40, 80, 160, 300, 400, 500].into_iter().any(|ms| {
        std::thread::sleep(Duration::from_millis(ms));
        yes()
    })
}
/// Where the cursor is, to see later whether it is still there.
#[cfg(target_os = "macos")]
struct Mark(*const std::ffi::c_void);
#[cfg(target_os = "macos")]
impl Mark {
    fn new() -> Self {
        unsafe extern "C" {
            fn zoop_focus_mark() -> *const std::ffi::c_void;
        }
        let at = std::cell::Cell::new(std::ptr::null());
        surely(|| {
            at.set(unsafe { zoop_focus_mark() });
            !at.get().is_null()
        });
        Self(at.get())
    }
    fn known(&self) -> bool {
        !self.0.is_null()
    }
    fn same(&self) -> bool {
        unsafe extern "C" {
            fn zoop_focus_same(mark: *const std::ffi::c_void) -> i32;
        }
        unsafe { zoop_focus_same(self.0) == 1 }
    }
}
#[cfg(target_os = "macos")]
impl Drop for Mark {
    fn drop(&mut self) {
        unsafe extern "C" {
            fn zoop_focus_release(mark: *const std::ffi::c_void);
        }
        unsafe { zoop_focus_release(self.0) }
    }
}
#[cfg(windows)]
struct Mark(Option<windows::Focus>);
#[cfg(windows)]
impl Mark {
    fn new() -> Self {
        let at = std::cell::RefCell::new(None);
        surely(|| {
            *at.borrow_mut() = windows::Focus::new();
            at.borrow().is_some()
        });
        Self(at.into_inner())
    }
    fn known(&self) -> bool {
        self.0.is_some()
    }
    fn same(&self) -> bool {
        unlocked() && self.0.as_ref().is_some_and(|f| f.same())
    }
}
/// The box that is typed into. Some pages put a new one in its place while somebody types, with all
/// that was typed and the cursor in it. A person does not notice, and it is the same box here.
struct Spot {
    mark: std::cell::RefCell<Mark>,
    place: Option<[f64; 4]>,
    /// The end of what went in last, and of the line before it.
    said: std::cell::RefCell<(String, String)>,
}
impl Spot {
    fn new() -> Self {
        Self {
            mark: Mark::new().into(),
            place: cursor_frame(),
            said: Default::default(),
        }
    }
    fn typed(&self, piece: &str) {
        let end = &mut self.said.borrow_mut().0;
        end.push_str(piece);
        while end.chars().count() > 20 {
            end.remove(0);
        }
    }
    fn next_line(&self) {
        let (now, before) = &mut *self.said.borrow_mut();
        if now.trim().chars().count() >= Self::ENOUGH {
            *before = std::mem::take(now);
        }
        now.clear();
    }
    const ENOUGH: usize = 8;
    /// `ready` is asked about a new box as about the first one.
    fn same(&self, ready: impl Fn() -> bool) -> bool {
        if self.mark.borrow().same() {
            return true;
        }
        let said = self.said.borrow();
        let Some(end) = [&said.0, &said.1]
            .map(|s| s.trim())
            .into_iter()
            .find(|s| s.chars().count() >= Self::ENOUGH)
        else {
            return false;
        };
        let new = Mark::new();
        let is = self.place.zip(cursor_frame()).is_some_and(in_place) && box_has(end);
        if !(is && ready() && new.same()) {
            return false;
        }
        self.mark.replace(new);
        true
    }
}
/// A box in the place of another: as wide, at the same left side, and over it. It can have grown.
fn in_place((was, is): ([f64; 4], [f64; 4])) -> bool {
    let near = |i: usize| (was[i] - is[i]).abs() <= 4.;
    let over = (was[1] + was[3]).min(is[1] + is[3]) - was[1].max(is[1]);
    near(0) && near(2) && over > 0. && over >= 0.5 * was[3].min(is[3])
}
/// The box with the cursor has these words in it.
fn box_has(words: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_box_has(words: *const std::ffi::c_char) -> i32;
        }
        std::ffi::CString::new(words).is_ok_and(|w| unsafe { zoop_box_has(w.as_ptr()) } == 1)
    }
    #[cfg(windows)]
    windows::box_has(words)
}
/// What has the cursor.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Place {
    Line,
    Lines,
    /// A page, a drawing or a cell of a table: apps that draw their own sheets.
    Page,
    Other,
}
pub fn cursor() -> Place {
    #[cfg(target_os = "macos")]
    let kind = {
        unsafe extern "C" {
            fn zoop_focus_kind() -> i32;
        }
        unsafe { zoop_focus_kind() }
    };
    #[cfg(windows)]
    let kind = windows::focus_kind();
    match kind {
        1 => Place::Line,
        2 => Place::Lines,
        3 => Place::Page,
        _ => Place::Other,
    }
}
/// Where what has the cursor is on the screen: left, top, width and height.
pub fn cursor_frame() -> Option<[f64; 4]> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_focus_frame(frame: *mut f64) -> i32;
        }
        let mut frame = [0.; 4];
        (unsafe { zoop_focus_frame(frame.as_mut_ptr()) } == 1).then_some(frame)
    }
    #[cfg(windows)]
    windows::beside::cursor_frame()
}
/// The cursor of the text box in use goes behind its last letter.
pub fn cursor_to_end() -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_cursor_end() -> i32;
        }
        unsafe { zoop_cursor_end() == 1 }
    }
    #[cfg(windows)]
    windows::beside::cursor_to_end()
}
/// What `part` found.
#[derive(Debug, PartialEq)]
pub enum Part {
    Done,
    /// All but their last letter is selected.
    Shorter,
    Missing,
    Several,
    /// The box does not take it this way, and where it stopped.
    Untaken(&'static str),
}
/// Where in this text the one place with these words begins. A line that is them comes before a
/// longer one that has them.
#[cfg(any(windows, test))]
pub fn only_place(all: &str, words: &str) -> std::result::Result<usize, Part> {
    let places: Vec<usize> = all.match_indices(words).map(|(at, _)| at).collect();
    let line = |at: &&usize| {
        let (before, after) = (&all[..**at], &all[**at + words.len()..]);
        let before = before.rsplit(['\r', '\n']).next().unwrap_or_default();
        let after = after.split(['\r', '\n']).next().unwrap_or_default();
        before.trim().is_empty() && after.trim().is_empty()
    };
    let lines: Vec<&usize> = places.iter().filter(line).collect();
    match (lines.as_slice(), places.as_slice()) {
        ([one], _) => Ok(**one),
        (_, [one]) => Ok(*one),
        (_, []) => Err(Part::Missing),
        _ => Err(Part::Several),
    }
}
#[test]
fn a_whole_line_comes_before_a_longer_one() {
    let all = "Day: Tuesday\r\nNext Day: Tuesday\r\nRoom 4\r\nRoom 4";
    assert_eq!(only_place(all, "Day: Tuesday"), Ok(0));
    assert_eq!(only_place(all, "Next"), Ok(14));
    assert_eq!(only_place(all, "Room 4"), Err(Part::Several));
    assert_eq!(only_place(all, "Friday"), Err(Part::Missing));
}
/// Selects these words in the text box in use, which has them once, or has one line that is them.
pub fn part((pid, front): (u32, usize), words: &str) -> Part {
    #[cfg(target_os = "macos")]
    let (is, found) = (selected, part_in(None, words, None));
    #[cfg(windows)]
    let (is, found) = (windows::beside::selected, windows::beside::part(words));
    match found {
        Part::Shorter if next_key(pid, front, "shift+right") && is(words) => Part::Done,
        Part::Shorter => Part::Untaken("last letter"),
        found => found,
    }
}
#[cfg(target_os = "macos")]
fn selected(words: &str) -> bool {
    unsafe extern "C" {
        fn zoop_part_is(words: *const std::ffi::c_char) -> i32;
    }
    std::ffi::CString::new(words).is_ok_and(|w| unsafe { zoop_part_is(w.as_ptr()) } == 1)
}
/// The same in the box of this app that is in use there and has this place on the screen, also
/// behind other windows. Other words can take their place at once.
#[cfg(target_os = "macos")]
pub fn part_in(app: Option<(u64, [f64; 4])>, words: &str, with: Option<&str>) -> Part {
    use std::ffi::{CString, c_char};
    unsafe extern "C" {
        fn zoop_part(pid: i32, at: *const f64, words: *const c_char, with: *const c_char) -> i32;
    }
    let (Ok(words), Ok(with)) = (CString::new(words), with.map(CString::new).transpose()) else {
        return Part::Untaken("words");
    };
    let pid = app.map_or(0, |(pid, _)| pid as i32);
    let at = app.as_ref().map_or(std::ptr::null(), |(_, at)| at.as_ptr());
    let with = with.as_ref().map_or(std::ptr::null(), |w| w.as_ptr());
    match unsafe { zoop_part(pid, at, words.as_ptr(), with) } {
        1 => Part::Done,
        2 => Part::Shorter,
        0 => Part::Missing,
        -1 => Part::Several,
        _ => Part::Untaken("selection"),
    }
}
/// The cursor is in this box already, and not just in the page or window around it.
pub fn cursor_on(own: [f64; 4], cursor: [f64; 4]) -> bool {
    cursor[2] <= own[2] + 4. && cursor[3] <= own[3] + 4. && cursor_in(own, cursor)
}
/// The cursor is in this box, or in a part of it, or in what it is a part of. Without a size for
/// either there is nothing to compare.
pub fn cursor_in(own: [f64; 4], cursor: [f64; 4]) -> bool {
    let holds = |[x, y, w, h]: [f64; 4], [px, py, pw, ph]: [f64; 4]| {
        let (mx, my) = (px + pw / 2., py + ph / 2.);
        (x - 2.0..=x + w + 2.).contains(&mx) && (y - 2.0..=y + h + 2.).contains(&my)
    };
    let flat = |r: [f64; 4]| r[2] < 1. || r[3] < 1.;
    flat(own) || flat(cursor) || holds(own, cursor) || holds(cursor, own)
}
#[test]
fn the_cursor_is_in_a_box_when_their_places_meet() {
    let title = [200., 100., 600., 80.];
    assert!(cursor_in(title, title) && cursor_in(title, [0., 0., 1500., 900.]));
    assert!(cursor_in(title, [210., 110., 300., 20.]) && cursor_in(title, [5., 5., 0., 0.]));
    assert!(!cursor_in(title, [200., 200., 600., 80.]));
    assert!(cursor_on(title, title) && !cursor_on(title, [0., 0., 1500., 900.]));
}
/// One key to the app that was just proven to have the keyboard, while it types a block.
fn next_key(pid: u32, front: usize, key: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = front;
        unsafe extern "C" {
            fn zoop_next_key(pid: u32, combo: *const std::ffi::c_char) -> i32;
        }
        std::ffi::CString::new(key).is_ok_and(|k| unsafe { zoop_next_key(pid, k.as_ptr()) } == 1)
    }
    #[cfg(windows)]
    {
        let _ = pid;
        windows::next_key(front, key)
    }
}
/// How `type_block` types: a table into a sheet, cell by cell as a hand does it, or several lines
/// into one box, after what is in it is gone (`over`) or not.
#[derive(Clone, Copy, PartialEq)]
pub enum Block {
    Cells,
    /// On `paper` each line is a paragraph, see `paper`.
    Lines {
        over: bool,
        paper: bool,
    },
}
/// What is written there is a text on paper: return begins a new paragraph, and sends nothing. With
/// shift it would be one long paragraph, and a heading would be all of it.
pub fn paper(app: &str) -> bool {
    matches!(
        app.to_lowercase().trim_end_matches(".exe"),
        "winword"
            | "powerpnt"
            | "microsoft word"
            | "microsoft powerpoint"
            | "pages"
            | "keynote"
            | "textedit"
            | "notes"
            | "mail"
            | "outlook"
            | "microsoft outlook"
            | "notepad"
            | "wordpad"
            | "onenote"
            | "microsoft onenote"
    )
}
/// The app makes a list of such a line at return, and begins the next one with a sign of its own.
fn begins_list(line: &str) -> bool {
    let line = line.trim_start();
    let number = line.trim_start_matches(|c: char| c.is_ascii_digit());
    line.starts_with(['-', '*', '•', '–', '·', '['])
        || number.len() < line.len() && number.starts_with(['.', ')'])
}
#[test]
fn a_list_is_known_by_its_sign() {
    for line in [
        "- milk",
        "* milk",
        " • milk",
        "1. milk",
        "12) milk",
        "[ ] milk",
    ] {
        assert!(begins_list(line), "{line}");
    }
    for line in ["", "Dear Ana,", "2027 was good", "3 eggs", "a. milk"] {
        assert!(!begins_list(line), "{line}");
    }
}
/// `ready` has to say yes before every part: the first time, and after that. Returns how many
/// parts went in, and why it stopped early.
pub fn type_block(
    (pid, front): (u32, usize),
    rows: &[Vec<&str>],
    how: Block,
    ready: impl Fn(bool) -> bool,
    go: impl Fn() -> bool,
) -> (usize, Option<&'static str>) {
    const MOVED: &str = "the cursor went somewhere else";
    const REFUSED: &str = "the system refused the keys";
    let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
    let sheet = how == Block::Cells;
    let start = Spot::new();
    // Lines all go into the box they began in. A sheet moves the cursor itself, in its window.
    let still = |first: bool| ready(first) && (sheet || start.same(|| ready(first)));
    let here = |first: bool| surely(|| !go() || still(first)) && go();
    let all = if cfg!(windows) { "ctrl+a" } else { "cmd+a" };
    let paper = matches!(how, Block::Lines { paper: true, .. });
    if matches!(how, Block::Lines { over: true, .. }) {
        for key in [all, "delete"] {
            if !here(true) || !next_key(pid, front, key) {
                return (0, Some(MOVED));
            }
            wait(40);
        }
    }
    let cells: usize = rows.iter().map(Vec::len).sum();
    let mut done = 0;
    for (i, row) in rows.iter().enumerate() {
        for cell in row {
            if !here(done == 0) {
                return (done, Some(MOVED));
            }
            let mut rest = *cell;
            // A sheet opens the cell at the first key. What it opened takes the others.
            if sheet && let Some(first) = cell.chars().next() {
                let (first, more) = cell.split_at(first.len_utf8());
                if let (_, Some(why)) = type_text(pid, first, || ready(done == 0), &go) {
                    return (done, Some(why));
                }
                wait(70);
                rest = more;
            }
            let own = sheet.then(Spot::new);
            let spot = own.as_ref().unwrap_or(&start);
            if let (_, Some(why)) = type_at(pid, rest, spot, || ready(false), &go) {
                return (done, Some(why));
            }
            done += 1;
            if !sheet {
                continue;
            }
            // What the sheet proposes after the text goes, so tab does not take it.
            if !cell.is_empty() {
                if !here(false) || !next_key(pid, front, "delete") {
                    return (done, Some(REFUSED));
                }
                wait(20);
            }
            if !here(false) || !next_key(pid, front, "tab") {
                return (done, Some(REFUSED));
            }
            wait(60);
            // In a form the cursor is in the next box now, and nothing more belongs there.
            if done < cells && !surely(|| cursor() == Place::Page || start.same(|| false)) {
                return (
                    done,
                    Some("this is a form and no sheet, so fill one box at a time"),
                );
            }
        }
        if i + 1 == rows.len() {
            break;
        }
        start.next_line();
        #[cfg(windows)]
        if !sheet && here(false) && windows::new_line() == Some(true) {
            continue;
        }
        let list = [&rows[i], &rows[i + 1]].iter().any(|r| begins_list(r[0]));
        // Back to the first column, one row down. Return would send what is in a chat.
        let keys = match sheet {
            true => std::iter::once("down")
                .chain(row.iter().map(|_| "left"))
                .collect(),
            false if paper && !list => vec!["return"],
            false => vec!["shift+return"],
        };
        for key in keys {
            if !here(false) || !next_key(pid, front, key) {
                return (done, Some(MOVED));
            }
            wait(25);
        }
    }
    (done, None)
}
/// Type one line into the keyboard focus of `pid` (just proven by
/// keyboard_target), piece by piece. `ready` repeats those checks once focus
/// is marked. Before every piece the session must still
/// be ours (`go`) and focus must still be the element it started in, so a
/// takeover or a click elsewhere stops the rest. Returns the characters typed
/// and why it stopped early.
pub fn type_text(
    pid: u32,
    text: &str,
    ready: impl Fn() -> bool,
    go: impl Fn() -> bool,
) -> (usize, Option<&'static str>) {
    type_at(pid, text, &Spot::new(), ready, go)
}
fn type_at(
    pid: u32,
    text: &str,
    spot: &Spot,
    ready: impl Fn() -> bool,
    go: impl Fn() -> bool,
) -> (usize, Option<&'static str>) {
    #[cfg(target_os = "macos")]
    let post = |p: &str| {
        unsafe extern "C" {
            fn zoop_type_text(pid: u32, text: *const std::ffi::c_char) -> i32;
        }
        std::ffi::CString::new(p).is_ok_and(|t| unsafe { zoop_type_text(pid, t.as_ptr()) } == 1)
    };
    #[cfg(windows)]
    let post = {
        let _ = pid;
        windows::type_text
    };
    // The checks run after the mark, so focus cannot move between them unseen.
    let moved = || match Mark::new().known() {
        true => "keyboard focus moved",
        false => "the app does not say where the cursor is",
    };
    if !surely(|| !go() || ready()) {
        return (0, Some(moved()));
    }
    let mut typed = 0;
    for p in pieces(text) {
        if !surely(|| !go() || spot.same(&ready)) {
            return (typed, Some(moved()));
        }
        if !go() {
            return (typed, Some("the session changed, or the user took over"));
        }
        if !post(&p) {
            return (typed, Some("the system refused the keys"));
        }
        spot.typed(&p);
        typed += p.chars().count();
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    (typed, None)
}
/// Labels of the focused text input (never its value), one per line; None when
/// the keyboard focus is not a text input (a file list, a button).
pub fn focused_input() -> Option<String> {
    #[cfg(target_os = "macos")]
    return input_of(0);
    #[cfg(windows)]
    {
        // Unreadable focus counts as a private text field: fail closed.
        windows::focused_input().unwrap_or_else(|_| Some("password".into()))
    }
}
/// The names of the text box that is in use in this app, or wherever the keyboard is.
#[cfg(target_os = "macos")]
pub fn input_of(pid: u64) -> Option<String> {
    unsafe extern "C" {
        fn zoop_focused_input(of: i32) -> *const std::ffi::c_char;
    }
    let labels = unsafe { zoop_focused_input(pid as i32) };
    (!labels.is_null()).then(|| {
        unsafe { std::ffi::CStr::from_ptr(labels) }
            .to_string_lossy()
            .into_owned()
    })
}
/// Presses a control in the panel on a window, or chooses an option of a dropdown there. What it
/// did: None when there is no such control, Err with the options when there is no such option.
#[cfg(target_os = "macos")]
pub fn in_sheet(
    (pid, wid): (u32, u32),
    c: &crate::rows::InSheet,
    option: Option<&str>,
) -> Option<Result<bool, String>> {
    use std::ffi::{CStr, CString, c_char};
    unsafe extern "C" {
        fn zoop_in_sheet(
            pid: u32,
            wid: u32,
            role: *const c_char,
            ident: *const c_char,
            name: *const c_char,
            option: *const c_char,
            buf: *mut c_char,
            n: usize,
        ) -> i32;
    }
    let [role, ident, name] =
        [&c.role, &c.ident, &c.name].map(|s| CString::new(s.as_str()).unwrap_or_default());
    let option = option.map(|o| CString::new(o).unwrap_or_default());
    let mut buf = [0 as c_char; 2048];
    let done = unsafe {
        zoop_in_sheet(
            pid,
            wid,
            role.as_ptr(),
            ident.as_ptr(),
            name.as_ptr(),
            option.as_ref().map_or(std::ptr::null(), |o| o.as_ptr()),
            buf.as_mut_ptr(),
            buf.len(),
        )
    };
    match done {
        1 | 2 => Some(Ok(done == 1)),
        -1 => Some(Err(unsafe { CStr::from_ptr(buf.as_ptr()) }
            .to_string_lossy()
            .into_owned())),
        _ => None,
    }
}
/// The text that is selected in the box with the cursor. None when it is in no such box.
pub fn selection() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_selection(buf: *mut std::ffi::c_char, n: usize) -> i32;
        }
        let mut buf = [0 as std::ffi::c_char; 1024];
        (unsafe { zoop_selection(buf.as_mut_ptr(), buf.len()) } == 1).then(|| {
            unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })
    }
    #[cfg(windows)]
    {
        windows::selection().ok()
    }
}
/// The line that the cursor is in, from 1, of how many, and what it says. Windows' editors show
/// that themselves.
#[cfg(target_os = "macos")]
pub fn cursor_line() -> Option<(i32, i32, String)> {
    unsafe extern "C" {
        fn zoop_cursor_line(buf: *mut std::ffi::c_char, n: usize, of: *mut i32) -> i32;
    }
    let (mut buf, mut of) = ([0 as std::ffi::c_char; 512], 0);
    let n = unsafe { zoop_cursor_line(buf.as_mut_ptr(), buf.len(), &mut of) };
    let text = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) };
    (n > 0).then(|| (n, of, text.to_string_lossy().into_owned()))
}
/// The ending (".txt") that stays when text is typed now: in a box for the name of a file only
/// the name before it is selected.
pub fn kept_ending() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_kept_ending(buf: *mut std::ffi::c_char, n: usize) -> i32;
        }
        let mut buf = [0 as std::ffi::c_char; 64];
        (unsafe { zoop_kept_ending(buf.as_mut_ptr(), buf.len()) } == 1).then(|| {
            unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
                .to_string_lossy()
                .into_owned()
        })
    }
    #[cfg(windows)]
    {
        windows::kept_ending().ok().flatten()
    }
}
/// The new name without the ending that stays anyway.
pub fn before_ending(text: &str, ending: Option<&str>) -> String {
    ending
        .and_then(|e| Some((text.len().checked_sub(e.len())?, e)))
        .filter(|(at, e)| {
            *at > 0 && text.is_char_boundary(*at) && text[*at..].eq_ignore_ascii_case(e)
        })
        .map_or(text, |(at, _)| &text[..at])
        .to_owned()
}
/// Another number means another text in the box with the cursor. 0 when it does not tell, or when it
/// has this in it.
#[cfg(target_os = "macos")]
pub fn box_mark(text: &str) -> u64 {
    unsafe extern "C" {
        fn zoop_box_mark(text: *const std::ffi::c_char) -> u64;
    }
    std::ffi::CString::new(text).map_or(0, |t| unsafe { zoop_box_mark(t.as_ptr()) })
}
/// What is asked about the cursor and sent as keys in here is for this app, while another one is in
/// front. 0: for whatever has the keyboard.
pub fn at<T>(behind: u32, f: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_at(pid: u32);
        }
        struct Back;
        impl Drop for Back {
            fn drop(&mut self) {
                unsafe { zoop_at(0) }
            }
        }
        unsafe { zoop_at(behind) };
        let _back = Back;
        f()
    }
    #[cfg(windows)]
    {
        let _ = behind;
        f()
    }
}
/// The same, without holding up anything else.
pub async fn work<T: Send + 'static>(
    behind: u32,
    f: impl FnOnce() -> T + Send + 'static,
) -> anyhow::Result<T> {
    Ok(tokio::task::spawn_blocking(move || at(behind, f)).await?)
}
/// The same for a question, which has an answer soon or never.
pub async fn ask<T: Send + 'static>(
    behind: u32,
    f: impl FnOnce() -> T + Send + 'static,
) -> anyhow::Result<T> {
    answer(move || at(behind, f)).await
}
/// Asks an app for something. Windows has no end for that: Excel says nothing at all while a menu is
/// open that another program opened. Nobody waits for it then, and nothing stays locked.
pub async fn answer<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> anyhow::Result<T> {
    let answer = tokio::task::spawn_blocking(f);
    if cfg!(not(windows)) {
        return Ok(answer.await?);
    }
    let most = std::time::Duration::from_secs(10);
    let answer = tokio::time::timeout(most, answer).await;
    Ok(answer.map_err(|_| anyhow::anyhow!(NO_ANSWER))??)
}
/// How many questions a step has asked, and whether nobody waits for it any more.
#[cfg(any(windows, test))]
#[derive(Default)]
struct Step {
    asked: std::sync::atomic::AtomicU32,
    left: std::sync::atomic::AtomicBool,
}
#[cfg(any(windows, test))]
thread_local!(static STEP: std::cell::RefCell<Option<std::sync::Arc<Step>>> = const { std::cell::RefCell::new(None) });
/// Who waits for a step can also be gone before it is done, as when a flow has no time left.
#[cfg(any(windows, test))]
struct Waits(std::sync::Arc<Step>);
#[cfg(any(windows, test))]
impl Drop for Waits {
    fn drop(&mut self) {
        self.0
            .left
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}
/// Does a step that changes something in an app, however long it takes, for as long as the app
/// answers. When it is silent nobody waits, nothing stays locked, and nothing more of the step is done,
/// also not later: it asks `still_wanted` before each part.
#[cfg(any(windows, test))]
pub async fn step<T: Send + 'static>(
    f: impl FnOnce() -> anyhow::Result<T> + Send + 'static,
) -> anyhow::Result<T> {
    use std::sync::atomic::Ordering::Relaxed;
    let most = std::time::Duration::from_millis(if cfg!(test) { 300 } else { 10_000 });
    let step = std::sync::Arc::<Step>::default();
    let its = step.clone();
    let _waits = Waits(step.clone());
    let mut done = tokio::task::spawn_blocking(move || {
        STEP.set(Some(its));
        let done = f();
        STEP.set(None);
        done
    });
    loop {
        let before = step.asked.load(Relaxed);
        if let Ok(done) = tokio::time::timeout(most, &mut done).await {
            return done?;
        }
        if step.asked.load(Relaxed) == before {
            anyhow::bail!("{NO_ANSWER} The last thing that was asked can still happen there.")
        }
    }
}
#[cfg(any(windows, test))]
pub fn still_wanted() -> anyhow::Result<()> {
    use std::sync::atomic::Ordering::Relaxed;
    let left = STEP.with_borrow(|step| {
        step.as_ref().is_some_and(|step| {
            step.asked.fetch_add(1, Relaxed);
            step.left.load(Relaxed)
        })
    });
    anyhow::ensure!(!left, "Nobody waits for this any more");
    Ok(())
}
#[tokio::test]
async fn a_silent_app_gets_nothing_more_to_do() {
    let wait = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    let long = step(move || {
        for _ in 0..8 {
            still_wanted()?;
            wait(100);
        }
        Ok(8)
    });
    assert_eq!(long.await.unwrap(), 8);
    let (tell, told) = tokio::sync::oneshot::channel();
    let silent = step(move || {
        still_wanted()?;
        wait(1000);
        let _ = tell.send(still_wanted().is_err());
        Ok(())
    });
    assert!(silent.await.unwrap_err().to_string().starts_with(NO_ANSWER));
    assert!(told.await.unwrap());
    let (tell, told) = tokio::sync::oneshot::channel();
    let cut = step(move || {
        let some = (0..50).take_while(|_| {
            wait(20);
            still_wanted().is_ok()
        });
        let _ = tell.send(some.count());
        Ok(())
    });
    let most = std::time::Duration::from_millis(100);
    assert!(tokio::time::timeout(most, cut).await.is_err());
    assert!(told.await.unwrap() < 50);
    // The next step in that thread is another one.
    assert!(step(still_wanted).await.is_ok());
}
pub const NO_ANSWER: &str = "An app on this computer gives no answer now. Read its window again. If a menu or a box is open there, close it with escape first.";
pub fn keyboard_refusal() -> String {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_type_refusal() -> *const std::ffi::c_char;
        }
        unsafe { std::ffi::CStr::from_ptr(zoop_type_refusal()) }
            .to_string_lossy()
            .into_owned()
    }
    #[cfg(windows)]
    {
        windows::in_front()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    String::new()
}
pub fn keyboard_target(pid: u32, wid: usize) -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_can_type(pid: u32, wid: u32) -> i32;
        }
        u32::try_from(wid).is_ok_and(|id| unsafe { zoop_can_type(pid, id) == 1 })
    }
    #[cfg(windows)]
    {
        unlocked() && windows::keyboard_target(pid, wid).unwrap_or(false)
    }
}
/// Whether this app is the one in front.
#[cfg(target_os = "macos")]
pub fn in_front(pid: u32) -> bool {
    unsafe extern "C" {
        fn zoop_front(pid: u32) -> i32;
    }
    unsafe { zoop_front(pid) == 1 }
}
/// Sends one shortcut as the keyboard would, to the Save or Open panel holding
/// the keyboard focus or to the open menu of the app in front (just proven by
/// keyboard_target). Panels run in a process of their own and menus have a loop
/// of their own, so a key sent to the app never reaches either. None for neither.
#[cfg(target_os = "macos")]
pub fn real_key(pid: u32, _: usize, key: &str) -> Option<bool> {
    unsafe extern "C" {
        fn zoop_real_key(pid: u32, combo: *const std::ffi::c_char) -> i32;
    }
    let key = std::ffi::CString::new(key).ok()?;
    match unsafe { zoop_real_key(pid, key.as_ptr()) } {
        0 => None,
        sent => Some(sent == 1),
    }
}

/// On Windows every shortcut goes this way.
#[cfg(windows)]
pub fn real_key(_: u32, front: usize, key: &str) -> Option<bool> {
    crate::windows::real_key(front, key)
}
/// The window in front, for a key that may go nowhere else.
#[cfg(windows)]
pub fn front_window() -> usize {
    unsafe { ::windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as usize
}
/// On a Mac a key goes to an app, or to the panel or menu that is open.
#[cfg(target_os = "macos")]
pub fn front_window() -> usize {
    0
}

/// The browsers Zoop asked to describe their pages, and when it read them last.
#[cfg(target_os = "macos")]
static ASKED: Mutex<Vec<(u32, std::time::Instant)>> = Mutex::new(vec![]);
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn zoop_ax_ask(pid: u32, on: i32) -> i32;
}
/// Before a page is read. Only the first time takes a moment.
pub fn ax_ask(pid: u32) {
    #[cfg(target_os = "macos")]
    {
        let first = unsafe { zoop_ax_ask(pid, 1) } == 1;
        let mut all = ASKED.lock().unwrap();
        if let Some(a) = all.iter_mut().find(|a| a.0 == pid) {
            a.1 = std::time::Instant::now();
        } else if first {
            all.push((pid, std::time::Instant::now()));
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = pid;
}
/// Browsers nobody read for so long need not describe their pages any more.
pub fn ax_rest(after: Duration) {
    #[cfg(target_os = "macos")]
    {
        let mut all = ASKED.lock().unwrap();
        let old: Vec<_> = all.extract_if(.., |a| a.1.elapsed() >= after).collect();
        if !old.is_empty() {
            std::thread::spawn(move || {
                for (pid, _) in old {
                    unsafe { zoop_ax_ask(pid, 0) };
                }
            });
        }
    }
    #[cfg(windows)]
    crate::windows::awake::rest(after.min(Duration::from_secs(30)));
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = after;
}

/// One agent is done. Another can still read the same browser, so it goes on for a minute.
pub fn ax_rest_soon() {
    #[cfg(target_os = "macos")]
    for a in ASKED.lock().unwrap().iter_mut() {
        let early = REST.saturating_sub(Duration::from_secs(60));
        a.1 = a.1.checked_sub(early).unwrap_or(a.1);
    }
}
/// How long a browser goes on describing its pages when nobody reads them.
pub const REST: Duration = Duration::from_secs(600);

/// Brings what a page in the background tells of itself up to date before a read.
pub fn ax_wake(pid: u32, wid: usize) {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_ax_wake(pid: u32, wid: u32);
        }
        if let Ok(id) = u32::try_from(wid) {
            unsafe { zoop_ax_wake(pid, id) }
        }
    }
    #[cfg(windows)]
    {
        let _ = pid;
        windows::beside::wake(wid);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (pid, wid);
}

/// Chrome and the browsers made from it.
pub fn chromium(app: &str) -> bool {
    ["Chrome", "Chromium", "Edge", "Brave", "Vivaldi", "Opera"]
        .iter()
        .any(|b| app.contains(b))
}
/// The browser profile shown in a Chromium window's accessibility title
/// ("Page - Google Chrome – Work"), so agents can pick the right profile from
/// the window list. Mac only; None for other apps or when the title has none.
pub fn browser_profile(pid: u32, wid: usize, app: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        if !chromium(app) {
            return None;
        }
        unsafe extern "C" {
            fn zoop_window_title(pid: u32, wid: u32, buf: *mut std::ffi::c_char, n: usize) -> i32;
        }
        let mut buf = [0 as std::ffi::c_char; 1024];
        let wid = u32::try_from(wid).ok()?;
        if unsafe { zoop_window_title(pid, wid, buf.as_mut_ptr(), buf.len()) } != 1 {
            return None;
        }
        let full = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy();
        profile_of(&full, app)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, wid, app);
        None
    }
}
/// The title of a window, and whether its document is in a file. None when it does not tell.
#[cfg(target_os = "macos")]
pub fn document(pid: u32, wid: u32) -> Option<(String, bool)> {
    unsafe extern "C" {
        fn zoop_window_title(pid: u32, wid: u32, buf: *mut std::ffi::c_char, n: usize) -> i32;
        fn zoop_window_filed(pid: u32, wid: u32) -> i32;
    }
    let mut buf = [0 as std::ffi::c_char; 1024];
    let filed = unsafe { zoop_window_filed(pid, wid) };
    if filed < 0 || unsafe { zoop_window_title(pid, wid, buf.as_mut_ptr(), buf.len()) } != 1 {
        return None;
    }
    let title = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy();
    Some((title.into_owned(), filed == 1))
}
/// The titles of all windows of an app, by window number. macOS keeps them out of its own list
/// until Zoop has Screen Recording, which only pictures need.
#[cfg(target_os = "macos")]
pub fn titles(pid: u32, app: &str) -> std::collections::HashMap<u32, String> {
    unsafe extern "C" {
        fn zoop_window_titles(pid: u32, buf: *mut std::ffi::c_char, n: usize) -> i32;
    }
    let mut buf = vec![0 as std::ffi::c_char; 65536];
    if unsafe { zoop_window_titles(pid, buf.as_mut_ptr(), buf.len()) } != 1 {
        return Default::default();
    }
    let all = unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy();
    all.lines()
        .filter_map(|l| {
            let (id, title) = l.split_once(' ')?;
            Some((id.parse().ok()?, page_title(title, app).to_owned()))
        })
        .collect()
}
/// "Page - Google Chrome – Work" → "Page", as in the list of windows.
#[cfg(any(target_os = "macos", test))]
fn page_title<'a>(full: &'a str, app: &str) -> &'a str {
    full.rfind(&format!(" - {app}"))
        .filter(|at| *at > 0)
        .map_or(full, |at| &full[..at])
}
/// "Page - Google Chrome – Work" → "Work". Only the part after the app name counts.
#[cfg(any(target_os = "macos", test))]
fn profile_of(full: &str, app: &str) -> Option<String> {
    let clean = |s: &str| s.replace('\u{200b}', "");
    let (full, app) = (clean(full), clean(app));
    let rest = &full[full.rfind(&format!(" - {app}"))? + app.len() + 3..];
    let name = rest
        .strip_prefix(" \u{2013} ")
        .or_else(|| rest.strip_prefix(" - "))?
        .trim();
    (!name.is_empty() && name.chars().count() <= 64).then(|| name.to_owned())
}

pub fn overlay(app: &App, active: bool, refresh: bool) {
    unsafe extern "C" {
        fn zoop_overlay(active: i32, refresh: i32);
    }
    let _ = app.run_on_main_thread(move || unsafe { zoop_overlay(active.into(), refresh.into()) });
}

#[cfg(target_os = "macos")]
pub async fn project(app: &App) -> Result<Option<PathBuf>> {
    unsafe extern "C" {
        fn zoop_project(buf: *mut i8, n: usize) -> i32;
    }
    let (tx, rx) = oneshot::channel();
    app.run_on_main_thread(move || {
        let mut buf = [0i8; 4096];
        let result = match unsafe { zoop_project(buf.as_mut_ptr(), buf.len()) } {
            0 => Ok(None),
            1 => unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }
                .to_str()
                .map(|p| Some(PathBuf::from(p)))
                .context("Invalid folder name"),
            _ => Err(anyhow!("Could not select a folder")),
        };
        let _ = tx.send(result);
    })?;
    rx.await?
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_title_of_a_page_goes_without_its_browser() {
        for (full, title) in [
            ("Orders - Google Chrome", "Orders"),
            ("A - B - Google Chrome \u{2013} Work", "A - B"),
            ("Google Chrome", "Google Chrome"),
            ("plan.txt", "plan.txt"),
        ] {
            assert_eq!(super::page_title(full, "Google Chrome"), title);
        }
    }
    #[test]
    fn a_new_name_does_not_get_its_ending_twice() {
        let f = super::before_ending;
        assert_eq!(f("Bill paid.txt", Some(".txt")), "Bill paid");
        assert_eq!(f("Bill.TXT", Some(".txt")), "Bill");
        assert_eq!(f("Bill.pdf", Some(".txt")), "Bill.pdf");
        assert_eq!(f(".txt", Some(".txt")), ".txt");
        assert_eq!(f("界", Some(".txt")), "界");
        assert_eq!(f("Bill.txt", None), "Bill.txt");
    }
    #[test]
    fn a_question_without_an_answer_is_asked_again() {
        let asked = std::cell::Cell::new(0);
        let at = |n| {
            asked.set(asked.get() + 1);
            asked.get() == n
        };
        assert!(super::surely(|| at(1)) && asked.get() == 1);
        assert!(super::surely(|| at(4)) && asked.get() == 4);
        assert!(!super::surely(|| at(0)) && asked.get() < 20);
    }
    #[test]
    fn a_box_in_the_place_of_another() {
        let was = [100., 200., 500., 300.];
        let is = |x, y, w, h| super::in_place((was, [x, y, w, h]));
        assert!(
            is(100., 200., 500., 300.) && is(101., 150., 500., 420.) && is(100., 260., 500., 240.)
        );
        // The next one, a wider one, one beside it, and one inside.
        assert!(!is(100., 510., 500., 300.) && !is(100., 200., 700., 300.));
        assert!(!is(620., 200., 500., 300.) && !is(120., 220., 300., 40.));
    }
    #[test]
    fn typing_goes_in_short_pieces() {
        let p = super::pieces("ab界😀cdefghijklmnopq");
        assert!(p.iter().all(|x| x.encode_utf16().count() <= 16));
        assert_eq!(p.concat(), "ab界😀cdefghijklmnopq");
        let marks = format!("e{}", "\u{301}".repeat(64));
        assert_eq!(super::pieces(&marks).concat(), marks);
        assert!(super::pieces("").is_empty());
    }
}

#[cfg(test)]
mod profile_tests {
    #[test]
    fn chrome_profile_comes_from_the_title() {
        let p = |f: &str, a: &str| super::profile_of(f, a);
        assert_eq!(
            p("Trello - Google Chrome \u{2013} Shubham", "Google Chrome").as_deref(),
            Some("Shubham")
        );
        assert_eq!(
            p(
                "A - Google Chrome - B - Google Chrome \u{2013} GONE",
                "Google Chrome"
            )
            .as_deref(),
            Some("GONE")
        );
        assert_eq!(p("Trello - Google Chrome", "Google Chrome"), None);
        assert_eq!(p("Trello", "Google Chrome"), None);
    }
}
