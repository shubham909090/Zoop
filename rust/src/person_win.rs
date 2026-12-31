//! What the person at this computer does, and the mouse of one who uses it from another. The same
//! as person.m on a Mac.
//! Zoop only listens, it is on the way of nothing. A key that writes something is told as "a key",
//! never which one: what was written is read from the box, and never from a private one.
use super::{beside, input_blocked, keys_of, layout};
use crate::follow::{At, Event, Field, Place, Value};
use crate::*;
use ::windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        CoUninitialize,
    },
    UI::{Accessibility::*, Input::KeyboardAndMouse::*, Input::*, WindowsAndMessaging::*},
};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Marks what a person does here from another computer. What an agent does has no mark and no
/// hardware behind it, so nobody takes it for the person's.
const HAND: usize = 0x5A4F_4F50;

// ---------------------------------------------------------------- listening

type Tell = Box<dyn Fn(Event) + Send>;
static TELL: Mutex<Option<Tell>> = Mutex::new(None);
/// The thread that listens now. 0: none.
static LISTENS: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn heard(w: HWND, message: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    if message == WM_INPUT {
        let mut raw = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let head = size_of::<RAWINPUTHEADER>() as u32;
        let to = Some((&raw mut raw).cast());
        let from = HRAWINPUT(b.0 as *mut _);
        let n = unsafe { GetRawInputData(from, RID_INPUT, to, &mut size, head) };
        if n != u32::MAX && n > 0 {
            unsafe { event(&raw) };
        }
    }
    unsafe { DefWindowProcW(w, message, a, b) }
}
fn tell(e: Event) {
    if let Some(f) = &*TELL.lock().unwrap() {
        f(e);
    }
}
unsafe fn event(raw: &RAWINPUT) {
    let real = !raw.header.hDevice.is_invalid();
    if raw.header.dwType == RIM_TYPEMOUSE.0 {
        let m = unsafe { &raw.data.mouse };
        if !real && m.ulExtraInformation as usize != HAND {
            return;
        }
        let buttons = u32::from(unsafe { m.Anonymous.Anonymous.usButtonFlags });
        // With the buttons swapped the right one is the one that clicks.
        let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0;
        let (left, up, right) = if swapped {
            (
                RI_MOUSE_RIGHT_BUTTON_DOWN,
                RI_MOUSE_RIGHT_BUTTON_UP,
                RI_MOUSE_LEFT_BUTTON_DOWN,
            )
        } else {
            (
                RI_MOUSE_LEFT_BUTTON_DOWN,
                RI_MOUSE_LEFT_BUTTON_UP,
                RI_MOUSE_RIGHT_BUTTON_DOWN,
            )
        };
        let (x, y) = beside::pointer();
        if buttons & left != 0 {
            tell(Event::Down(x, y));
        }
        if buttons & up != 0 {
            tell(Event::Up(x, y));
        }
        if buttons & right != 0 {
            tell(Event::Right(x, y));
        }
    } else if raw.header.dwType == RIM_TYPEKEYBOARD.0 {
        /// The key that is down.
        static DOWN: AtomicU32 = AtomicU32::new(0);
        let k = unsafe { &raw.data.keyboard };
        let up = u32::from(k.Flags) & RI_KEY_BREAK != 0;
        let code = u32::from(k.VKey);
        let still = !up && DOWN.swap(code, Relaxed) == code;
        if up && DOWN.load(Relaxed) == code {
            DOWN.store(0, Relaxed);
        }
        if up || !real && k.ExtraInformation as usize != HAND {
            return;
        }
        let down = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0.into()) } < 0;
        let (ctrl, alt, shift, win) = (
            down(VK_CONTROL),
            down(VK_MENU),
            down(VK_SHIFT),
            down(VK_LWIN) || down(VK_RWIN),
        );
        // AltGr is ctrl and alt together. It writes a sign.
        let writes = ctrl && alt;
        if let Some(key) = key_name(k.VKey, (ctrl && !writes, alt && !writes, shift, win)) {
            // A shortcut that is held down is one.
            if !(still && key.contains('+')) {
                tell(Event::Key(key));
            }
        }
    }
}
/// The name of a key that does something, with what is held. Empty for one that writes, and none for
/// shift and the like.
fn key_name(code: u16, (ctrl, alt, shift, win): (bool, bool, bool, bool)) -> Option<String> {
    if matches!(code, 0 | 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0x90 | 0x91 | 0xA0..=0xA5 | 0xFF) {
        return None;
    }
    let held = ctrl || alt || win;
    let name = match code {
        0x0D => "return",
        0x09 => "tab",
        0x1B => "escape",
        0x21 => "pageup",
        0x22 => "pagedown",
        0x23 => "end",
        0x24 => "home",
        0x25 => "left",
        0x26 => "up",
        0x27 => "right",
        0x28 => "down",
        0x08 if held => "backspace",
        0x2E if held => "delete",
        0x20 if held => "space",
        _ => "",
    };
    let name = match (name, code) {
        ("", 0x70..=0x7B) => format!("f{}", code - 0x6F),
        ("", 0x30..=0x39 | 0x41..=0x5A) if held => {
            char::from(code as u8).to_ascii_lowercase().to_string()
        }
        (name, _) => name.to_owned(),
    };
    if name.is_empty() {
        return Some(name);
    }
    let all = [
        (ctrl, "ctrl+"),
        (alt, "alt+"),
        (shift, "shift+"),
        (win, "win+"),
    ];
    let all: String = all.iter().filter(|a| a.0).map(|a| a.1).collect();
    Some(all + &name)
}
/// Tells of each click and key of the person from now on, or no more (none).
pub fn listen(to: Option<Tell>) -> bool {
    let on = to.is_some();
    *TELL.lock().unwrap() = to;
    let old = LISTENS.load(Relaxed);
    if !on {
        LISTENS.store(0, Relaxed);
        if old != 0 {
            let _ = unsafe { PostThreadMessageW(old, WM_QUIT, WPARAM(0), LPARAM(0)) };
        }
        return true;
    }
    if old != 0 {
        return true;
    }
    let (say, said) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let made = ear();
        let id = ::windows::Win32::System::Threading::GetCurrentThreadId();
        if made.is_some() {
            LISTENS.store(id, Relaxed);
        }
        let _ = say.send(made.is_some());
        let Some(window) = made else { return };
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
        let _ = DestroyWindow(window);
    });
    said.recv_timeout(Duration::from_secs(3)).unwrap_or(false)
}
/// A window nobody sees. What comes from the mouse and the keyboard is told to it as well.
unsafe fn ear() -> Option<HWND> {
    let name = ::windows::core::w!("ZoopPerson");
    let class = WNDCLASSW {
        lpfnWndProc: Some(heard),
        lpszClassName: name,
        ..Default::default()
    };
    unsafe {
        // The second time it is there already.
        RegisterClassW(&class);
        let none = WINDOW_EX_STYLE(0);
        let (style, parent) = (WINDOW_STYLE(0), Some(HWND_MESSAGE));
        let w = CreateWindowExW(
            none, name, name, style, 0, 0, 0, 0, parent, None, None, None,
        );
        let w = w.ok()?;
        let device = |usage| RAWINPUTDEVICE {
            usUsagePage: 1,
            usUsage: usage,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: w,
        };
        let on =
            RegisterRawInputDevices(&[device(2), device(6)], size_of::<RAWINPUTDEVICE>() as u32);
        if on.is_err() {
            let _ = DestroyWindow(w);
            return None;
        }
        Some(w)
    }
}

// ---------------------------------------------------------------- looking

thread_local! {
    /// One for the thread that follows, for as long as it does.
    static UI: RefCell<Option<IUIAutomation>> = const { RefCell::new(None) };
}
/// COM for the thread that looks.
pub struct Eyes;
impl Eyes {
    pub fn open() -> Option<Self> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let ui: Option<IUIAutomation> =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok();
            // An app that hangs holds this up for no longer.
            let soon = ui
                .as_ref()
                .and_then(|u| ::windows::core::Interface::cast::<IUIAutomation2>(u).ok());
            if let Some(u) = soon {
                let _ = u.SetConnectionTimeout(700);
                let _ = u.SetTransactionTimeout(700);
            }
            UI.set(ui);
        }
        Some(Self)
    }
}
impl Drop for Eyes {
    fn drop(&mut self) {
        UI.set(None);
        unsafe { CoUninitialize() }
    }
}
fn ui<T>(f: impl FnOnce(&IUIAutomation) -> Option<T>) -> Option<T> {
    UI.with_borrow(|u| u.as_ref().and_then(f))
}
fn tidy(s: &str) -> String {
    let s: Vec<_> = s.split_whitespace().collect();
    s.join(" ").chars().take(200).collect()
}
fn name(e: &IUIAutomationElement) -> String {
    unsafe { e.CurrentName() }.map_or(String::new(), |n| tidy(&n.to_string()))
}
fn kind(e: &IUIAutomationElement) -> UIA_CONTROLTYPE_ID {
    unsafe { e.CurrentControlType() }.unwrap_or_default()
}
/// The words in a row that has no name of its own.
fn inside(walker: &IUIAutomationTreeWalker, e: &IUIAutomationElement) -> String {
    fn go(
        walker: &IUIAutomationTreeWalker,
        e: &IUIAutomationElement,
        depth: u32,
        left: &mut u32,
        found: &mut Vec<String>,
    ) {
        let mut next = unsafe { walker.GetFirstChildElement(e) };
        while let Ok(kid) = &next {
            if *left == 0 || depth > 4 || found.len() > 7 {
                return;
            }
            *left -= 1;
            let says = if kind(kid) == UIA_TextControlTypeId {
                name(kid)
            } else {
                String::new()
            };
            if says.is_empty() {
                go(walker, kid, depth + 1, left, found);
            } else if !found.contains(&says) {
                found.push(says);
            }
            next = unsafe { walker.GetNextSiblingElement(kid) };
        }
    }
    let mut found = vec![];
    go(walker, e, 0, &mut 50, &mut found);
    found.join(" ").chars().take(120).collect()
}
fn app_of(pid: u32) -> String {
    static NAMES: Mutex<Vec<(u32, String)>> = Mutex::new(vec![]);
    let mut names = NAMES.lock().unwrap();
    if let Some((_, n)) = names.iter().find(|(p, _)| *p == pid) {
        return n.clone();
    }
    let name = exe(pid).unwrap_or_default();
    if names.len() > 40 {
        names.clear();
    }
    names.push((pid, name.clone()));
    name
}
/// "chrome.exe", as the list of windows calls it.
pub fn exe(pid: u32) -> Option<String> {
    use ::windows::Win32::{Foundation::CloseHandle, System::Threading::*};
    let mut path = [0u16; 1024];
    let mut n = path.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let to = ::windows::core::PWSTR(path.as_mut_ptr());
        let done = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, to, &mut n);
        let _ = CloseHandle(process);
        done.ok()?;
    }
    let path = String::from_utf16_lossy(&path[..n as usize]);
    path.rsplit('\\').next().map(str::to_owned)
}
/// What is at this place of the screen.
pub fn at(x: f64, y: f64) -> Option<At> {
    ui(|ui| unsafe {
        let e = ui
            .ElementFromPoint(POINT {
                x: x as i32,
                y: y as i32,
            })
            .ok()?;
        let walker = ui.ControlViewWalker().ok()?;
        let (mut best, mut row, mut one) = (None, None, Some(e.clone()));
        for _ in 0..12 {
            let Some(now) = one.take() else { break };
            let k = kind(&now);
            if [UIA_WindowControlTypeId, UIA_DocumentControlTypeId].contains(&k) && best.is_none() {
                // Word, Notepad and the like: the page itself is the box.
                break;
            }
            let rows = [
                UIA_ListItemControlTypeId,
                UIA_DataItemControlTypeId,
                UIA_TreeItemControlTypeId,
            ];
            let acts = [
                UIA_ButtonControlTypeId,
                UIA_HyperlinkControlTypeId,
                UIA_CheckBoxControlTypeId,
                UIA_RadioButtonControlTypeId,
                UIA_ComboBoxControlTypeId,
                UIA_MenuItemControlTypeId,
                UIA_EditControlTypeId,
                UIA_SliderControlTypeId,
                UIA_SpinnerControlTypeId,
                UIA_SplitButtonControlTypeId,
                UIA_TabItemControlTypeId,
                UIA_HeaderItemControlTypeId,
            ];
            if best.is_none() && acts.contains(&k) {
                best = Some(now.clone());
            }
            if row.is_none() && rows.contains(&k) {
                row = Some(now.clone());
            }
            if row.is_some() && best.is_some() {
                break;
            }
            one = walker.GetParentElement(&now).ok();
        }
        // The name of a file is a box to Explorer, and a file to everybody else.
        let files = row.is_some()
            && best.as_ref().is_some_and(|b| {
                kind(b) == UIA_EditControlTypeId
                    && b.CurrentAutomationId()
                        .is_ok_and(|i| i.to_string().starts_with("System."))
            });
        let this = match (&best, &row) {
            (Some(b), _) if !files => b.clone(),
            (_, Some(r)) => r.clone(),
            _ => e,
        };
        let mut out = At {
            pid: this.CurrentProcessId().unwrap_or(0) as u32,
            kind: role(kind(&this)).to_owned(),
            name: name(&this),
            private: this.CurrentIsPassword().is_ok_and(|b| b.as_bool()),
            ..Default::default()
        };
        out.app = app_of(out.pid);
        if out.name.is_empty() && !out.kind.starts_with("text") {
            out.name = inside(&walker, &this);
        }
        if let (Some(r), Some(_), false) = (&row, &best, files) {
            let says = match name(r) {
                n if n.is_empty() => inside(&walker, r),
                n => n,
            };
            if says != out.name {
                out.row = says;
            }
        }
        Some(out)
    })
}
/// As the list of a window calls it.
#[allow(non_upper_case_globals)]
fn role(k: UIA_CONTROLTYPE_ID) -> &'static str {
    match k {
        UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "button",
        UIA_HyperlinkControlTypeId => "link",
        UIA_CheckBoxControlTypeId => "checkbox",
        UIA_RadioButtonControlTypeId => "radio button",
        UIA_ComboBoxControlTypeId => "dropdown",
        UIA_MenuItemControlTypeId => "menu item",
        UIA_EditControlTypeId | UIA_SpinnerControlTypeId => "text box",
        UIA_DocumentControlTypeId => "text area",
        UIA_SliderControlTypeId => "slider",
        UIA_TabItemControlTypeId => "tab",
        UIA_ListItemControlTypeId | UIA_DataItemControlTypeId | UIA_TreeItemControlTypeId => "row",
        UIA_ImageControlTypeId => "picture",
        UIA_HeaderItemControlTypeId => "column",
        _ => "",
    }
}
/// The box with the cursor.
pub struct Held(IUIAutomationElement);
pub fn focused() -> Option<(Held, Field)> {
    ui(|ui| unsafe {
        let e = ui.GetFocusedElement().ok()?;
        let private = e.CurrentIsPassword().map_or(true, |b| b.as_bool());
        let pid = e.CurrentProcessId().ok()? as u32;
        let id = e.CurrentAutomationId().unwrap_or_default().to_string();
        let called = if private { String::new() } else { name(&e) };
        let about = Field {
            app: app_of(pid),
            kind: role(kind(&e)).to_owned(),
            labels: [called.clone(), id]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect(),
            name: called,
            private,
        };
        Some((Held(e), about))
    })
}
impl Held {
    pub fn same(&self, other: &Self) -> bool {
        ui(|ui| unsafe { ui.CompareElements(&self.0, &other.0).ok() }).is_some_and(|b| b.as_bool())
    }
    /// What it holds now. Of a long text only the line with the cursor.
    pub fn value(&self) -> Option<Value> {
        const MOST: i32 = 20_000;
        unsafe {
            if self.0.CurrentIsPassword().map_or(true, |b| b.as_bool()) {
                return None;
            }
            let plain = self
                .0
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .and_then(|v| v.CurrentValue())
                .map(|v| v.to_string());
            if let Ok(text) = plain
                && (!text.is_empty() || kind(&self.0) != UIA_DocumentControlTypeId)
                && text.len() <= MOST as usize
            {
                return Some(Value { text, line: None });
            }
            let text = self
                .0
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            let all = text.DocumentRange().ok()?;
            let whole = all.GetText(MOST + 1).ok()?.to_string();
            if whole.chars().count() <= MOST as usize {
                return Some(Value {
                    text: whole,
                    line: None,
                });
            }
            let at = text.GetSelection().ok()?.GetElement(0).ok()?;
            at.ExpandToEnclosingUnit(TextUnit_Paragraph).ok()?;
            Some(Value {
                text: at.GetText(4000).ok()?.to_string(),
                line: Some(0),
            })
        }
    }
}
/// The app and the window that the person is in.
pub fn place() -> Option<Place> {
    let (wid, pid) = super::front();
    if wid == 0 || pid == 0 {
        return None;
    }
    let mut title = [0u16; 300];
    let n = unsafe { GetWindowTextW(HWND(wid as *mut _), &mut title) }.max(0) as usize;
    Some(Place {
        pid,
        app: app_of(pid),
        wid,
        title: tidy(&String::from_utf16_lossy(&title[..n])),
        file: String::new(),
    })
}

// ---------------------------------------------------------------- the hand of another computer

/// Windows lets nobody but the person at it click in a window of an administrator.
fn free() -> Result<()> {
    let (wid, pid) = super::front();
    if wid != 0
        && let Some(why) = input_blocked(pid, wid, true)
        && why.contains("(ELEVATED_WINDOW)")
    {
        bail!(
            "A window in front there runs as administrator. Windows lets only the person at that computer click in it. (ELEVATED_WINDOW)"
        );
    }
    Ok(())
}
fn send(all: &[INPUT]) -> Result<()> {
    let sent = unsafe { SendInput(all, size_of::<INPUT>() as i32) } as usize;
    if sent != all.len() {
        free()?;
        bail!("Windows did not take it")
    }
    Ok(())
}
fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data.cast_unsigned(),
                dwFlags: flags,
                time: 0,
                dwExtraInfo: HAND,
            },
        },
    }
}
/// A place on all screens together, as Windows counts it.
fn spot(x: f64, y: f64) -> (i32, i32) {
    let of = |i| f64::from(unsafe { GetSystemMetrics(i) });
    let part = |at: f64, from: f64, size: f64| {
        (((at.round() - from) * 65536. + 32768.) / size.max(1.)).clamp(0., 65535.) as i32
    };
    (
        part(x, of(SM_XVIRTUALSCREEN), of(SM_CXVIRTUALSCREEN)),
        part(y, of(SM_YVIRTUALSCREEN), of(SM_CYVIRTUALSCREEN)),
    )
}
const HELD: [(i32, VIRTUAL_KEY); 4] = [(1, VK_SHIFT), (2, VK_CONTROL), (4, VK_MENU), (8, VK_LWIN)];
fn key(code: VIRTUAL_KEY, up: bool) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if matches!(code.0, 0x21..=0x28 | 0x2D | 0x2E | 0x5B) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                wScan: unsafe { MapVirtualKeyW(code.0.into(), MAPVK_VK_TO_VSC) } as u16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: HAND,
            },
        },
    }
}
/// What is held around it goes down before it and comes up after it, all in one piece. Windows
/// counts two quick clicks as a double one by itself.
fn with_held(flags: i32, all: Vec<INPUT>) -> Vec<INPUT> {
    let held: Vec<_> = HELD
        .iter()
        .filter(|h| flags & h.0 != 0)
        .map(|h| h.1)
        .collect();
    let mut out: Vec<_> = held.iter().map(|k| key(*k, false)).collect();
    out.extend(all);
    out.extend(held.iter().rev().map(|k| key(*k, true)));
    out
}
/// kind: 0 moves, 1 presses, 2 lets go. button: 0 left, 1 right, 2 middle.
pub fn hand_mouse(kind: i32, x: f64, y: f64, button: i32, flags: i32) -> Result<()> {
    let (dx, dy) = spot(x, y);
    let mut what = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    let button = match button {
        // The person means the button that clicks, whichever it is there.
        n @ (0 | 1) if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 => 1 - n,
        n => n,
    };
    what |= match (kind, button) {
        (0, _) => MOUSE_EVENT_FLAGS(0),
        (1, 0) => MOUSEEVENTF_LEFTDOWN,
        (1, 1) => MOUSEEVENTF_RIGHTDOWN,
        (1, 2) => MOUSEEVENTF_MIDDLEDOWN,
        (2, 0) => MOUSEEVENTF_LEFTUP,
        (2, 1) => MOUSEEVENTF_RIGHTUP,
        (2, 2) => MOUSEEVENTF_MIDDLEUP,
        _ => bail!("No such button"),
    };
    if kind == 1 {
        free()?;
    }
    let one = vec![mouse(what, dx, dy, 0)];
    send(&if kind == 0 {
        one
    } else {
        with_held(flags, one)
    })
}
/// 120 is one notch of a wheel.
pub fn hand_wheel(dx: i32, dy: i32, flags: i32) -> Result<()> {
    let mut all = vec![];
    if dy != 0 {
        all.push(mouse(MOUSEEVENTF_WHEEL, 0, 0, dy));
    }
    if dx != 0 {
        all.push(mouse(MOUSEEVENTF_HWHEEL, 0, 0, dx));
    }
    send(&with_held(flags, all))
}
/// Letters go in as they are, whatever keyboard this computer has.
pub fn hand_text(text: &str) -> Result<()> {
    free()?;
    let one = |unit: u16, up: bool| {
        let mut i = key(VIRTUAL_KEY(0), up);
        i.Anonymous.ki = KEYBDINPUT {
            wScan: unit,
            dwFlags: if up {
                KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
            } else {
                KEYEVENTF_UNICODE
            },
            ..unsafe { i.Anonymous.ki }
        };
        i
    };
    let all: Vec<_> = text
        .encode_utf16()
        .flat_map(|u| [one(u, false), one(u, true)])
        .collect();
    send(&all)?;
    // Windows tells nobody who listens to the keyboard of letters that come in this way.
    tell(Event::Key(String::new()));
    Ok(())
}
/// A shortcut, or a key that writes nothing. "win" alone opens the start menu.
pub fn hand_key(combo: &str) -> Result<()> {
    free()?;
    if combo == "win" {
        return send(&[key(VK_LWIN, false), key(VK_LWIN, true)]);
    }
    let win = combo.starts_with("win+");
    let combo = combo.strip_prefix("win+").unwrap_or(combo);
    let (mut held, code) = match combo {
        // An agent has no use for these. A person knows what they do.
        "alt+tab" => (vec![0x12], 0x09),
        "alt+f4" => (vec![0x12], 0x73),
        "alt+space" => (vec![0x12], 0x20),
        "ctrl+escape" => (vec![0x11], 0x1B),
        "ctrl+shift+escape" => (vec![0x11, 0x10], 0x1B),
        _ => keys_of(combo, layout).context("This keyboard has no such key")?,
    };
    if win {
        held.insert(0, VK_LWIN.0);
    }
    let mut all: Vec<_> = held.iter().map(|k| key(VIRTUAL_KEY(*k), false)).collect();
    all.extend([key(VIRTUAL_KEY(code), false), key(VIRTUAL_KEY(code), true)]);
    all.extend(held.iter().rev().map(|k| key(VIRTUAL_KEY(*k), true)));
    send(&all)
}

#[test]
fn only_keys_that_do_something_have_a_name() {
    let none = (false, false, false, false);
    let ctrl = (true, false, false, false);
    assert_eq!(key_name(0x41, none).as_deref(), Some(""));
    assert_eq!(key_name(0x20, none).as_deref(), Some(""));
    assert_eq!(key_name(0x08, none).as_deref(), Some(""));
    assert_eq!(key_name(0x53, ctrl).as_deref(), Some("ctrl+s"));
    assert_eq!(key_name(0x0D, none).as_deref(), Some("return"));
    assert_eq!(key_name(0x74, none).as_deref(), Some("f5"));
    assert_eq!(
        key_name(0x09, (false, true, true, false)).as_deref(),
        Some("alt+shift+tab")
    );
    assert_eq!(key_name(0x10, none), None);
    assert_eq!(key_name(0xA2, ctrl), None);
}
