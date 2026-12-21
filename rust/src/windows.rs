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
fn shortcut(file: &Path) -> Option<PathBuf> {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    unsafe extern "C" {
        fn zoop_link(file: *const u16, path: *mut u16, capacity: i32) -> i32;
    }
    let f: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut buf = vec![0; 32768];
    if unsafe { zoop_link(f.as_ptr(), buf.as_mut_ptr(), 32768) } == 0 {
        return None;
    }
    let len = buf.iter().position(|c| *c == 0)?;
    let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len]));
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        || !path.is_absolute()
    {
        return None;
    }
    Some(path)
}
fn scan(
    dir: &Path,
    wanted: &str,
    budget: &mut usize,
    depth: u8,
    paths: &mut Vec<PathBuf>,
) -> Result<()> {
    use std::os::windows::fs::MetadataExt;
    if depth == 0 || !dir.is_dir() {
        return Ok(());
    }
    for item in fs::read_dir(dir)? {
        let item = item?;
        *budget = budget
            .checked_sub(1)
            .context("Start menu too large for safe discovery")?;
        if item.metadata()?.file_attributes() & 0x400 != 0 {
            continue;
        }
        if item.file_type()?.is_dir() {
            scan(&item.path(), wanted, budget, depth - 1, paths)?;
        } else if item.file_name().to_string_lossy().to_lowercase() == wanted
            && let Some(path) = shortcut(&item.path())
        {
            paths.push(path)
        }
    }
    Ok(())
}
pub fn installed(name: &str) -> Result<PathBuf> {
    let key = name.to_lowercase();
    match key.as_str() {
        "explorer" | "file explorer" | "windows explorer" => {
            return Ok(system()?.parent().unwrap().join("explorer.exe"));
        }
        "notepad" => return Ok(system()?.join("notepad.exe")),
        "calculator" => return Ok(system()?.join("calc.exe")),
        "paint" => return Ok(system()?.join("mspaint.exe")),
        _ => {}
    }
    let (title, relative) = match key.as_str() {
        "word" | "microsoft word" => ("word", r"Microsoft Office\root\Office16\WINWORD.EXE"),
        "powerpoint" | "microsoft powerpoint" => {
            ("powerpoint", r"Microsoft Office\root\Office16\POWERPNT.EXE")
        }
        "excel" | "microsoft excel" => ("excel", r"Microsoft Office\root\Office16\EXCEL.EXE"),
        "outlook" | "microsoft outlook" => {
            ("outlook", r"Microsoft Office\root\Office16\OUTLOOK.EXE")
        }
        "google chrome" => ("google chrome", r"Google\Chrome\Application\chrome.exe"),
        "edge" | "microsoft edge" => ("microsoft edge", r"Microsoft\Edge\Application\msedge.exe"),
        "firefox" => ("firefox", r"Mozilla Firefox\firefox.exe"),
        _ => (key.as_str(), ""),
    };
    let mut paths = vec![];
    let mut budget = 6000;
    for base in ["APPDATA", "ProgramData"]
        .iter()
        .filter_map(std::env::var_os)
    {
        scan(
            &PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs"),
            &format!("{title}.lnk"),
            &mut budget,
            6,
            &mut paths,
        )?;
    }
    let roots: Vec<_> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"]
        .iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .chain(std::env::var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs")))
        .filter_map(|p| p.canonicalize().ok())
        .collect();
    if !relative.is_empty() {
        paths.extend(roots.iter().map(|p| p.join(relative)))
    }
    let mut found = HashMap::new();
    for p in paths {
        let Ok(full) = p.canonicalize() else { continue };
        if !full.is_file() || !roots.iter().any(|root| full.starts_with(root)) {
            continue;
        }
        let file = full.file_name().unwrap().to_string_lossy().to_lowercase();
        if !file.ends_with(".exe")
            || matches!(
                file.as_str(),
                "zoop.exe" | "pairkite.exe" | "windowharbor.exe" | "uninstall.exe" | "setup.exe"
            )
        {
            continue;
        }
        found.insert(full.to_string_lossy().to_lowercase(), full);
    }
    ensure!(
        found.len() == 1,
        "No unique installed application. Check the exact Start menu name."
    );
    Ok(found.into_values().next().unwrap())
}
pub fn launch(path: PathBuf, name: &str) -> Result<V> {
    ensure!(path.is_file());
    std::process::Command::new(&path)
        .current_dir(path.parent().context("No application directory")?)
        .env_clear()
        .envs(engine::environment())
        .spawn()?;
    Ok(json!({"ok":true,"app":name}))
}

/// Unicode keyboard input to the foreground focus (proven by keyboard_target).
pub fn type_text(text: &str) -> bool {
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

struct Apartment;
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
        let mut actual = 0;
        Ok(
            (hwnd.0 as usize == wid || GetAncestor(hwnd, GA_ROOTOWNER).0 as usize == wid)
                && GetWindowThreadProcessId(hwnd, Some(&mut actual)) != 0
                && actual == pid,
        )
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
