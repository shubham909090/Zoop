use crate::*;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use windows_sys::Win32::System::{JobObjects::*, Threading::*};

// Called before sending any command bytes. An unavailable job denies execution.
pub fn contain(pid: u32) -> Result<OwnedHandle> {
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        ensure!(!job.is_null(), "Job creation failed");
        let job = OwnedHandle::from_raw_handle(job);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        ensure!(
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32
            ) != 0,
            "Job limits unavailable"
        );
        let handle = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
        ensure!(!handle.is_null(), "Process unavailable");
        let handle = OwnedHandle::from_raw_handle(handle);
        ensure!(
            AssignProcessToJobObject(job.as_raw_handle(), handle.as_raw_handle()) != 0,
            "Cannot contain terminal"
        );
        Ok(job)
    }
}
fn system() -> Result<PathBuf> {
    let root = PathBuf::from(std::env::var_os("SystemRoot").context("Missing SystemRoot")?);
    ensure!(root.is_absolute());
    Ok(root.join("System32"))
}
pub fn powershell() -> Result<PathBuf> {
    Ok(system()?.join(r"WindowsPowerShell\v1.0\powershell.exe"))
}
/// Every app in the Start menu, desktop and Store alike: its name there, and what starts it.
fn apps() -> Result<Vec<(String, String)>> {
    use ::windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::*};
    let _com = Apartment::new()?;
    let mut apps = vec![];
    unsafe {
        let text = |item: &IShellItem, kind| {
            let raw = item.GetDisplayName(kind).ok()?;
            let text = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0.cast()));
            text
        };
        let all: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let all: IEnumShellItems = all.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            if all.Next(&mut next, None).is_err() {
                break;
            }
            let [Some(item)] = next else { break };
            if let (Some(name), Some(id)) = (
                text(&item, SIGDN_NORMALDISPLAY),
                text(&item, SIGDN_PARENTRELATIVEPARSING),
            ) {
                apps.push((name, id));
            }
        }
    }
    // Links to web pages and uninstallers sit there too. They are not apps to open.
    apps.retain(|(name, id)| {
        !id.contains("://") && !name.to_lowercase().starts_with("uninstall") && !own(name)
    });
    Ok(apps)
}
fn own(name: &str) -> bool {
    matches!(
        name.to_lowercase().as_str(),
        "zoop" | "zoop lab" | "pairkite" | "windowharbor"
    )
}
/// Opens an app by its Start menu name, as if the user had clicked it there. Says which it was.
pub fn launch(name: &str) -> Result<String> {
    let apps = apps()?;
    let names: Vec<String> = apps.iter().map(|(name, _)| name.clone()).collect();
    let found = validation::pick(name, &names).or_else(|e| {
        // Windows in another language: Calculator is "Rechner" there, its id stays the same.
        let part = match name.to_lowercase().as_str() {
            "settings" => "immersivecontrolpanel".into(),
            "file explorer" | "windows explorer" => "windows.explorer".into(),
            other => other.replace(' ', ""),
        };
        let mut same = apps
            .iter()
            .filter(|(_, id)| part.len() > 3 && id.to_lowercase().contains(&part));
        match (same.next(), same.next()) {
            (Some((name, _)), None) => Ok(name.clone()),
            _ => Err(e),
        }
    })?;
    let (_, id) = apps
        .iter()
        .find(|(name, _)| *name == found)
        .context("No such app")?;
    open(&format!(r"shell:AppsFolder\{id}"), "")?;
    Ok(found)
}
/// Opens an app, a folder or a web address the way a double click does. What it starts lives on
/// its own: never in a job that ends with ours. An argument goes to the program that is opened.
pub fn open(target: &str, argument: &str) -> Result<()> {
    use ::windows::{
        Win32::UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, PCWSTR, w},
    };
    let _com = Apartment::new()?;
    let (target, argument) = (HSTRING::from(target), HSTRING::from(argument));
    let mut what = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("open"),
        lpFile: PCWSTR(target.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut what) }.context("Windows did not open it")
}

/// The text box of the new Notepad mixes up keys that were not typed by hand, also slow ones:
/// "Milk, eggs" became "Milk,ssss". It takes the text itself, at the cursor.
fn insert(text: &str) -> Option<bool> {
    use ::windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            GUITHREADINFO, GWL_STYLE, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
            GetWindowLongW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
        },
    };
    const EM_REPLACESEL: u32 = 0xC2;
    const ES_READONLY: i32 = 0x800;
    unsafe {
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(
            GetWindowThreadProcessId(GetForegroundWindow(), None),
            &mut gui,
        )
        .ok()?;
        let mut class = [0u16; 32];
        let n = GetClassNameW(gui.hwndFocus, &mut class).max(0) as usize;
        if !String::from_utf16_lossy(&class[..n]).starts_with("RichEditD2D") {
            return None;
        }
        if GetWindowLongW(gui.hwndFocus, GWL_STYLE) & ES_READONLY != 0 {
            return Some(false);
        }
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let sent = SendMessageTimeoutW(
            gui.hwndFocus,
            EM_REPLACESEL,
            WPARAM(1), // can be undone
            LPARAM(text.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            3000,
            None,
        );
        Some(sent.0 != 0)
    }
}
/// Unicode keyboard input to the foreground focus (proven by keyboard_target).
pub fn type_text(text: &str) -> bool {
    if let Some(done) = insert(text) {
        return done;
    }
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
        VIRTUAL_KEY,
    };
    let key = |unit: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: if up {
                    KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
                } else {
                    KEYEVENTF_UNICODE
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|u| [key(u, false), key(u, true)])
        .collect();
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// COM for this thread, as long as it lives.
struct Apartment;
impl Apartment {
    fn new() -> Result<Self> {
        use ::windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { ::windows::Win32::System::Com::CoUninitialize() }
    }
}
/// The element that had keyboard focus when typing began.
pub struct Focus {
    ui: ::windows::Win32::UI::Accessibility::IUIAutomation,
    start: ::windows::Win32::UI::Accessibility::IUIAutomationElement,
    _com: Apartment,
}
impl Focus {
    pub fn new() -> Option<Self> {
        use ::windows::Win32::System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        };
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let com = Apartment;
            let ui: ::windows::Win32::UI::Accessibility::IUIAutomation = CoCreateInstance(
                &::windows::Win32::UI::Accessibility::CUIAutomation,
                None,
                CLSCTX_INPROC_SERVER,
            )
            .ok()?;
            let start = ui.GetFocusedElement().ok()?;
            Some(Focus {
                ui,
                start,
                _com: com,
            })
        }
    }
    /// Focus is still on the starting element (any app switch or click elsewhere fails).
    pub fn same(&self) -> bool {
        unsafe {
            self.ui
                .GetFocusedElement()
                .and_then(|now| self.ui.CompareElements(&self.start, &now))
                .is_ok_and(|b| b.as_bool())
        }
    }
}

/// Name and automation id of the focused text input (never its value); None
/// when focus is not an edit, document or combo box.
pub fn focused_input() -> Result<Option<String>> {
    use ::windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    use ::windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let focused = ui.GetFocusedElement()?;
        if focused.CurrentIsPassword()?.as_bool() {
            return Ok(Some("password".into()));
        }
        // ComboBox, Edit, Document.
        if !matches!(focused.CurrentControlType()?.0, 50003 | 50004 | 50030) {
            return Ok(None);
        }
        Ok(Some(format!(
            "{}\n{}",
            focused.CurrentName().unwrap_or_default(),
            focused.CurrentAutomationId().unwrap_or_default()
        )))
    }
}

/// The box with the cursor: its text and what is selected in it. Never of a private one.
fn focused_text() -> Result<(Option<String>, String)> {
    use ::windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    };
    use ::windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationValuePattern,
        UIA_TextPatternId, UIA_ValuePatternId,
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let focused = ui.GetFocusedElement()?;
        ensure!(!focused.CurrentIsPassword()?.as_bool(), "A private field");
        let value = focused
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|v| v.CurrentValue())
            .map(|v| v.to_string())
            .ok();
        let on = focused
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)?
            .GetSelection()?
            .GetElement(0)?
            .GetText(1024)?
            .to_string();
        Ok((value, on))
    }
}
/// The text that is selected in the box with the cursor.
pub fn selection() -> Result<String> {
    let (_, on) = focused_text()?;
    Ok(if on.chars().count() > 200 {
        on.chars().take(200).collect::<String>() + "…"
    } else {
        on
    })
}
/// The ending of a file's name in the focused box, when all before it is selected.
pub fn kept_ending() -> Result<Option<String>> {
    let (value, on) = focused_text()?;
    Ok(value
        .unwrap_or_default()
        .strip_prefix(&on)
        .filter(|rest| {
            !on.is_empty()
                && rest.starts_with('.')
                && (2..=12).contains(&rest.len())
                && !rest.contains(char::is_whitespace)
        })
        .map(str::to_owned))
}

/// What to do with one of several equal controls.
#[derive(Clone, Debug)]
pub enum Act {
    Click,
    Write(String),
    Set(bool),
}
/// The buttons of a web table are all named "Open", in rows without a name. The desktop engine
/// refuses those. Here the button is found again by what its row says, and nothing is done unless
/// exactly that row is still there. An error means that nothing was done; false that the app gave
/// no answer to it.
pub fn act_on_twin(
    wid: usize,
    twin: &crate::rows::Twin,
    act: &Act,
    go: &dyn Fn() -> bool,
) -> Result<bool> {
    use ::windows::Win32::{
        Foundation::HWND,
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Variant::VARIANT,
        },
        UI::Accessibility::*,
    };
    use ::windows::core::BSTR;
    let kinds: &[UIA_CONTROLTYPE_ID] = match twin.role.as_str() {
        "button" | "menubutton" | "switch" => &[
            UIA_ButtonControlTypeId,
            UIA_SplitButtonControlTypeId,
            UIA_MenuItemControlTypeId,
        ],
        "link" => &[UIA_HyperlinkControlTypeId],
        "checkbox" => &[UIA_CheckBoxControlTypeId],
        "radiobutton" => &[UIA_RadioButtonControlTypeId],
        "textfield" => &[UIA_EditControlTypeId],
        role => bail!("No way to find one {role} among several"),
    };
    let squash = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = ui.ElementFromHandle(HWND(wid as *mut _))?;
        let is = |property, value: VARIANT| ui.CreatePropertyCondition(property, &value);
        let mut kind = is(UIA_ControlTypePropertyId, VARIANT::from(kinds[0].0))?;
        for k in &kinds[1..] {
            let other = is(UIA_ControlTypePropertyId, VARIANT::from(k.0))?;
            kind = ui.CreateOrCondition(&kind, &other)?;
        }
        let name = is(UIA_NamePropertyId, VARIANT::from(BSTR::from(&twin.name)))?;
        let same = ui.CreateAndCondition(&kind, &name)?;
        let words = ui.CreateCacheRequest()?;
        words.AddProperty(UIA_NamePropertyId)?;
        words.AddProperty(UIA_ValueValuePropertyId)?;
        let (all, walker) = (ui.CreateTrueCondition()?, ui.ControlViewWalker()?);
        // The smallest part of the window around it with all these words, and without its twins.
        let in_row = |one: &IUIAutomationElement| -> Result<Option<IUIAutomationElement>> {
            let mut part = one.clone();
            for _ in 0..12 {
                part = walker.GetParentElement(&part)?;
                if part.FindAll(TreeScope_Subtree, &same)?.Length()? != 1 {
                    return Ok(None);
                }
                let inside = part.FindAllBuildCache(TreeScope_Subtree, &all, &words)?;
                let n = inside.Length()?;
                if n > 400 {
                    return Ok(None);
                }
                let mut said = vec![];
                for i in 0..n {
                    let e = inside.GetElement(i)?;
                    said.push(squash(&e.CachedName().unwrap_or_default().to_string()));
                    let value = e.GetCachedPropertyValue(UIA_ValueValuePropertyId);
                    if let Some(v) = value.ok().and_then(|v| BSTR::try_from(&v).ok()) {
                        said.push(squash(&v.to_string()));
                    }
                }
                if twin.row.iter().all(|t| said.contains(t)) {
                    return Ok(Some(part));
                }
            }
            Ok(None)
        };
        let twins = root.FindAll(TreeScope_Descendants, &same)?;
        // Where it was, then ever further away from there.
        let (n, at) = (twins.Length()?, twin.place as i32);
        let mut order: Vec<i32> = (0..n).collect();
        order.sort_by_key(|i| (i - at).abs());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(4);
        let mut found: Option<IUIAutomationElement> = None;
        for i in order {
            anyhow::ensure!(
                std::time::Instant::now() < until,
                "The row was not found in time"
            );
            anyhow::ensure!(go(), "Control was taken back");
            let one = twins.GetElement(i)?;
            let Some(part) = in_row(&one).unwrap_or(None) else {
                continue;
            };
            anyhow::ensure!(found.is_none(), "Two rows say the same now. Inspect again.");
            found = Some(one);
            // Something that is said in this row and nowhere else: there is no second one.
            let only_here = twin.row.iter().any(|t| {
                let here = is(UIA_NamePropertyId, VARIANT::from(BSTR::from(t))).and_then(|c| {
                    let all = root.FindAll(TreeScope_Descendants, &c)?.Length()?;
                    Ok(all > 0 && all == part.FindAll(TreeScope_Subtree, &c)?.Length()?)
                });
                here.unwrap_or(false)
            });
            if only_here {
                break;
            }
        }
        let one = found.context("Its row is not there any more. Inspect again.")?;
        anyhow::ensure!(one.CurrentIsEnabled()?.as_bool(), "It is disabled");
        if let Ok(p) =
            one.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
        {
            let _ = p.ScrollIntoView();
        }
        anyhow::ensure!(go(), "Control was taken back");
        let sent = match act {
            Act::Click => {
                let old = one
                    .GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(
                        UIA_LegacyIAccessiblePatternId,
                    )
                    .ok()
                    .filter(|p| p.CurrentDefaultAction().is_ok_and(|a| !a.is_empty()));
                match old {
                    Some(p) => p.DoDefaultAction(),
                    None => one
                        .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?
                        .Invoke(),
                }
            }
            Act::Write(text) => {
                anyhow::ensure!(
                    !one.CurrentIsPassword()?.as_bool(),
                    "Owner input required. (OWNER_INPUT_REQUIRED)"
                );
                let p = one.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?;
                anyhow::ensure!(!p.CurrentIsReadOnly()?.as_bool(), "It takes no text");
                p.SetValue(&BSTR::from(text.as_str()))
            }
            Act::Set(on) => {
                let p =
                    one.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId)?;
                if (p.CurrentToggleState()? == ToggleState_On) != *on {
                    p.Toggle()
                } else {
                    Ok(())
                }
            }
        };
        Ok(sent.is_ok())
    }
}

/// What became of an option in the open dropdown of a window.
pub enum Choice {
    /// Chosen; `seen` when the dropdown now shows it.
    Made { seen: bool },
    /// Not in the list. These are.
    Missing(Vec<String>),
}
/// Chooses in the one dropdown of the window that is open, and closes it. An error means that
/// nothing was chosen.
pub fn choose(wid: usize, option: &str, go: &dyn Fn() -> bool) -> Result<Choice> {
    use ::windows::Win32::{
        Foundation::HWND,
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Variant::VARIANT,
        },
        UI::Accessibility::*,
    };
    use ::windows::core::BSTR;
    use std::time::{Duration, Instant};
    let pause = || std::thread::sleep(Duration::from_millis(100));
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = ui.ElementFromHandle(HWND(wid as *mut _))?;
        let is = |property, value: i32| ui.CreatePropertyCondition(property, &VARIANT::from(value));
        let open = ui.CreateAndCondition(
            &is(UIA_ControlTypePropertyId, UIA_ComboBoxControlTypeId.0)?,
            &is(
                UIA_ExpandCollapseExpandCollapseStatePropertyId,
                ExpandCollapseState_Expanded.0,
            )?,
        )?;
        let item = is(UIA_ControlTypePropertyId, UIA_ListItemControlTypeId.0)?;
        let until = Instant::now() + Duration::from_millis(2500);
        let mut before = 0;
        let list = loop {
            let lists = root.FindAll(TreeScope_Descendants, &open)?;
            anyhow::ensure!(lists.Length()? < 2, "more than one list is open");
            if lists.Length()? == 1 {
                break lists.GetElement(0)?;
            }
            anyhow::ensure!(Instant::now() < until, "its list did not open");
            pause();
        };
        let items = loop {
            let items = list.FindAll(TreeScope_Descendants, &item)?;
            let n = items.Length()?;
            // Complete once it has stopped growing.
            if n > 0 && n == before || Instant::now() > until {
                break items;
            }
            before = n;
            pause();
        };
        let pick = || -> Result<Option<String>> {
            let mut has = vec![];
            for i in 0..items.Length()? {
                let one = items.GetElement(i)?;
                has.push((one.CurrentName()?.to_string(), one));
            }
            let plain = |s: &str| s.trim().to_lowercase();
            let mut fits: Vec<_> = has.iter().filter(|(name, _)| name == option).collect();
            if fits.is_empty() {
                fits = has
                    .iter()
                    .filter(|(name, _)| plain(name) == plain(option))
                    .collect();
            }
            anyhow::ensure!(fits.len() < 2, "several options have this name");
            let Some((name, one)) = fits.first() else {
                return Ok(None);
            };
            anyhow::ensure!(one.CurrentIsEnabled()?.as_bool(), "this option is disabled");
            let choice = one.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                UIA_SelectionItemPatternId,
            )?;
            anyhow::ensure!(go(), "control was taken back");
            // An error may come after the choice was made: what the dropdown shows decides.
            let _ = choice.Select();
            Ok(Some(name.clone()))
        };
        let picked = pick();
        // Closed in any case: an open list covers the page. This is also what tells the page.
        if let Ok(p) = list
            .GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)
        {
            let _ = p.Collapse();
        }
        let Some(name) = picked? else {
            let names = (0..items.Length()?).filter_map(|i| items.GetElement(i).ok());
            let names = names.filter_map(|e| Some(e.CurrentName().ok()?.to_string()));
            return Ok(Choice::Missing(
                names.filter(|n| !n.trim().is_empty()).collect(),
            ));
        };
        for _ in 0..6 {
            pause();
            // The page may have put another dropdown there, or be another page now.
            let Ok(shows) = list.GetCurrentPropertyValue(UIA_ValueValuePropertyId) else {
                break;
            };
            if BSTR::try_from(&shows).is_ok_and(|v| v.to_string().trim() == name.trim()) {
                return Ok(Choice::Made { seen: true });
            }
        }
        Ok(Choice::Made { seen: false })
    }
}

pub fn keyboard_target(pid: u32, wid: usize) -> Result<bool> {
    use ::windows::Win32::{
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        },
        UI::{
            Accessibility::{CUIAutomation, IUIAutomation},
            WindowsAndMessaging::{
                GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId,
            },
        },
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let focused = ui.GetFocusedElement()?;
        if focused.CurrentIsPassword()?.as_bool() || focused.CurrentProcessId()? as u32 != pid {
            return Ok(false);
        }
        // The target itself, or its own dialog in front (Save As, a message box):
        // Escape, Enter and typing a file name must reach it.
        let hwnd = GetForegroundWindow();
        if hwnd.0 as usize == wid {
            // The frame around a Store app is another program's. The focus above is the app's.
            return Ok(true);
        }
        let mut actual = 0;
        Ok(GetAncestor(hwnd, GA_ROOTOWNER).0 as usize == wid
            && GetWindowThreadProcessId(hwnd, Some(&mut actual)) != 0
            && actual == pid)
    }
}

/// What is in front, for when keys cannot go to the window they are meant for.
pub fn in_front() -> String {
    use ::windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowTextW};
    let mut title = [0u16; 128];
    let n = unsafe { GetWindowTextW(GetForegroundWindow(), &mut title) };
    match String::from_utf16_lossy(&title[..n.max(0) as usize]).trim() {
        "" => "another window is in front".into(),
        title => format!("\"{title}\" is in front"),
    }
}

/// Why input to this window cannot work, before anything is sent: a frozen
/// app (each read or click would wait out its whole timeout) or a window that
/// runs as administrator, which Windows silently shields from Zoop's input.
pub fn input_blocked(pid: u32, wid: usize, input: bool) -> Option<&'static str> {
    use ::windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsHungAppWindow};
    if unsafe { IsHungAppWindow(HWND(wid as *mut _)) }.as_bool() {
        return Some(
            "The app is not responding. Nothing was sent. Wait a little, then read it again. (APP_NOT_RESPONDING)",
        );
    }
    if input
        && integrity(pid)
            .zip(integrity(std::process::id()))
            .is_some_and(|(t, own)| t > own)
    {
        return Some(
            "This window runs as administrator, so Windows blocks Zoop's input. Nothing was sent. Hand control to the owner. (ELEVATED_WINDOW)",
        );
    }
    None
}

/// The mandatory integrity level of a process (medium 0x2000, high 0x3000); None if unreadable.
fn integrity(pid: u32) -> Option<u32> {
    use windows_sys::Win32::{Foundation::CloseHandle, Security::*};
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut token = std::ptr::null_mut();
        let opened = OpenProcessToken(process, TOKEN_QUERY, &mut token) != 0;
        CloseHandle(process);
        if !opened {
            return None;
        }
        let mut buf = [0u64; 16];
        let mut len = 0;
        let ok = GetTokenInformation(
            token,
            TokenIntegrityLevel,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&buf) as u32,
            &mut len,
        ) != 0;
        CloseHandle(token);
        if !ok {
            return None;
        }
        let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let count = *GetSidSubAuthorityCount(label.Label.Sid);
        (count > 0).then(|| *GetSidSubAuthority(label.Label.Sid, u32::from(count) - 1))
    }
}
