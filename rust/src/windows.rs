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
    let found =
        validation::of_windows(name, &apps).map_or_else(|| validation::pick(name, &names), Ok);
    let found = found.or_else(|e| {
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
/// Shows a page of Windows Settings. Says how Settings is called in the language of this computer.
pub fn settings(page: &str) -> Result<String> {
    anyhow::ensure!(
        crate::validation::settings_page(page),
        "Not a page of Settings"
    );
    open(page, "")?;
    let of_it = |id: &str| id.to_lowercase().contains("immersivecontrolpanel");
    let app = apps()?.into_iter().find(|(_, id)| of_it(id));
    Ok(app.map_or_else(|| "Settings".into(), |(name, _)| name))
}
/// Opens a file that is no program with the app that this computer has for it. Says which app shows
/// it only when that is its folder.
pub fn open_document(path: &str) -> Result<String> {
    let folder = || show_path(path).map(|_| "File Explorer".to_owned());
    let ours = crate::validation::windows_path(path) && crate::validation::document(path);
    anyhow::ensure!(ours, "Not a document");
    if !std::path::Path::new(path).is_file() {
        return folder();
    }
    let kind = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    if has_app(&kind) {
        return open(path, "").map(|_| String::new()).or_else(|_| folder());
    }
    anyhow::ensure!(
        plain_text(&kind),
        "No app on this computer opens .{kind} files, so nothing was opened. Tell the user."
    );
    open("notepad.exe", &format!("\"{path}\"")).map(|_| String::new())
}
/// The box "Select an app to open this file". Windows shows it also for files that have an app, once
/// after another one for them was installed. It is in no list of windows, not even in the one of
/// Windows, and while it is there no other window gets any keys.
pub fn which_app() -> Option<usize> {
    use ::windows::{
        Win32::UI::WindowsAndMessaging::{FindWindowExW, IsWindowVisible},
        core::w,
    };
    let mut last = None;
    loop {
        let one = unsafe { FindWindowExW(None, last, w!("Open With"), None) }.ok()?;
        if unsafe { IsWindowVisible(one) }.as_bool() {
            return Some(one.0 as usize);
        }
        last = Some(one);
    }
}
/// Closes it, the way its own Escape does. The file stays closed. True when it is gone.
pub fn which_app_away() -> bool {
    use ::windows::Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE},
    };
    for _ in 0..20 {
        let Some(one) = which_app() else { return true };
        let one = Some(HWND(one as *mut _));
        let _ = unsafe { PostMessageW(one, WM_CLOSE, WPARAM(0), LPARAM(0)) };
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    which_app().is_none()
}
/// Opens the file with the program that Windows would propose in that box.
pub fn open_with_its_app(path: &str) -> Result<()> {
    let kind = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    let app = opener(&format!(".{kind}"));
    let ours = crate::validation::windows_path(path) && crate::validation::document(path);
    let there = std::path::Path::new(&app).is_file() && app.to_lowercase().ends_with(".exe");
    anyhow::ensure!(ours && there && has_app(&kind), "{WHICH_APP}");
    open(&app, &format!("\"{path}\""))
}
pub const WHICH_APP: &str = "The file was not opened: Windows asked in a box which app should show files of this kind. Zoop closed that box, as no other window gets any keys while it is there. Open the app you want for it and open the file from there with ctrl+o, or ask the user to choose an app for these files.";
/// The endings of files that are nothing but text, so that any editor shows them.
fn plain_text(kind: &str) -> bool {
    const KINDS: [&str; 10] = [
        "txt", "md", "csv", "tsv", "json", "xml", "log", "yaml", "yml", "ini",
    ];
    KINDS.contains(&kind)
}
/// Whether an app here opens files with this ending. Without one Windows puts up its box "Pick an
/// app". That box is in no list of windows, and while it is there no other window gets any keys.
fn has_app(kind: &str) -> bool {
    // What a double click would start. For an app from the Store it names no program.
    !opener(&format!(".{kind}"))
        .to_lowercase()
        .ends_with("openwith.exe")
}
/// The program that opens this kind of file or address here. Empty when it cannot be told.
fn opener(kind: &str) -> String {
    use ::windows::{
        Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_EXECUTABLE, AssocQueryStringW},
        core::{HSTRING, PWSTR, w},
    };
    let (mut path, mut n) = ([0u16; 1000], 1000u32);
    let (kind, buf) = (HSTRING::from(kind), Some(PWSTR(path.as_mut_ptr())));
    let (flags, what) = (ASSOCF_NONE, ASSOCSTR_EXECUTABLE);
    let found = unsafe { AssocQueryStringW(flags, what, &kind, w!("open"), buf, &mut n) };
    let end = path.iter().position(|c| *c == 0).unwrap_or(0);
    match found.is_ok() {
        true => String::from_utf16_lossy(&path[..end]),
        false => String::new(),
    }
}
/// Shows a folder, or a file selected in its folder. Nothing is run.
pub fn show_path(path: &str) -> Result<()> {
    anyhow::ensure!(crate::validation::windows_path(path), "Not a full path");
    let place = std::path::Path::new(path);
    anyhow::ensure!(
        place.exists(),
        "There is no folder or file {path} on this computer, so nothing was opened."
    );
    // A last backslash would take the quote after it for a part of the name.
    let plain = path.trim_end_matches('\\');
    let plain = if plain.len() < 3 { path } else { plain };
    let ask = match (place.is_dir(), plain.ends_with('\\')) {
        (true, true) => plain.to_owned(),
        (true, false) => format!("\"{plain}\""),
        (false, _) => format!("/select,\"{plain}\""),
    };
    open("explorer.exe", &ask)
}
/// Opens an app, a folder or a web address the way a double click does. What it starts lives on
/// its own: never in a job that ends with ours. An argument goes to the program that is opened.
pub fn open(target: &str, argument: &str) -> Result<()> {
    use ::windows::{
        Win32::UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{HSTRING, PCWSTR},
    };
    let _com = Apartment::new()?;
    let (target, argument) = (HSTRING::from(target), HSTRING::from(argument));
    let mut what = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        // None: what a double click does. Paint has no "open" for a picture, only "edit".
        lpVerb: PCWSTR::null(),
        lpFile: PCWSTR(target.as_ptr()),
        lpParameters: PCWSTR(argument.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut what) }.context("Windows did not open it")
}

fn class(w: ::windows::Win32::Foundation::HWND) -> String {
    let mut class = [0u16; 32];
    let n = unsafe { ::windows::Win32::UI::WindowsAndMessaging::GetClassNameW(w, &mut class) };
    String::from_utf16_lossy(&class[..n.max(0) as usize])
}
/// The part of the window in front that gets the keys, and its class.
fn keys_go_to() -> Option<(::windows::Win32::Foundation::HWND, String)> {
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo, GetWindowThreadProcessId,
    };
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
        Some((gui.hwndFocus, class(gui.hwndFocus)))
    }
}
/// The text box of the new Notepad mixes up keys that were not typed by hand, also slow ones:
/// "Milk, eggs" became "Milk,ssss". It takes the text itself, at the cursor.
fn insert(text: &str) -> Option<bool> {
    use ::windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
        },
    };
    const EM_REPLACESEL: u32 = 0xC2;
    const ES_READONLY: i32 = 0x800;
    let (to, class) = keys_go_to()?;
    unsafe {
        if !class.starts_with("RichEditD2D") {
            return None;
        }
        if GetWindowLongW(to, GWL_STYLE) & ES_READONLY != 0 {
            return Some(false);
        }
        let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let sent = SendMessageTimeoutW(
            to,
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
/// The first part inside a window, however deep, that is of this class and can be seen.
fn inside(wid: usize, of: &str) -> Option<::windows::Win32::Foundation::HWND> {
    use ::windows::Win32::{
        Foundation::{HWND, LPARAM},
        UI::WindowsAndMessaging::{EnumChildWindows, IsWindowVisible},
    };
    unsafe extern "system" fn each(w: HWND, look: LPARAM) -> ::windows::core::BOOL {
        let look = unsafe { &mut *(look.0 as *mut (&str, Option<HWND>)) };
        if class(w) == look.0 && unsafe { IsWindowVisible(w) }.as_bool() {
            look.1 = Some(w);
        }
        look.1.is_none().into()
    }
    let mut look = (of, None);
    let at = LPARAM(&raw mut look as isize);
    let _ = unsafe { EnumChildWindows(Some(HWND(wid as *mut _)), Some(each), at) };
    look.1
}
/// It lists files: File Explorer, and the windows that open and save.
pub fn shows_files(wid: usize) -> bool {
    inside(wid, "SHELLDLL_DefView").is_some()
}

/// Writes into cells of the sheet that an Excel window shows, as if they were typed there. A write
/// through accessibility is no way: Excel takes it, says the new value, and the sheet stays empty.
/// So this goes through Excel's own objects, those of this very window. `read` is what the sheet was
/// called when its cells were read. Then the cell `next` is chosen, as return does: true if it is.
pub fn excel_fill(
    wid: usize,
    read: &[String],
    cells: &[(String, String)],
    next: Option<&str>,
    go: &dyn Fn() -> bool,
) -> Result<bool> {
    use std::mem::ManuallyDrop;

    use ::windows::{
        Win32::{
            System::{
                Com::{
                    COINIT_MULTITHREADED, CoInitializeEx, DISPATCH_FLAGS, DISPATCH_PROPERTYPUT,
                    DISPPARAMS, EXCEPINFO, IDispatch,
                },
                Ole::DISPID_PROPERTYPUT,
                Variant::VARIANT,
            },
            UI::{Accessibility::AccessibleObjectFromWindow, WindowsAndMessaging::OBJID_NATIVEOM},
        },
        core::{BSTR, GUID, HSTRING, Interface, PCWSTR},
    };
    const GET: DISPATCH_FLAGS = DISPATCH_FLAGS(3);
    // The language of the person, and English where Office has no other.
    const LANGUAGES: [u32; 2] = [0x400, 0x409];
    const NO_SUCH_LANGUAGE: u32 = 0x8002_8018;
    /// A cell is being typed into, or a question is open.
    const BUSY: [u32; 3] = [0x800A_C472, 0x8001_0001, 0x8001_010A];
    fn ask(of: &IDispatch, name: &str, flags: DISPATCH_FLAGS, with: &str) -> Result<VARIANT> {
        let (wide, none) = (HSTRING::from(name), GUID::zeroed());
        let mut last = anyhow!("Excel gave no answer");
        for language in LANGUAGES {
            let mut id = 0;
            unsafe { of.GetIDsOfNames(&none, &PCWSTR(wide.as_ptr()), 1, language, &mut id) }?;
            let (mut value, mut put) = ([VARIANT::from(with)], DISPID_PROPERTYPUT);
            let puts = flags == DISPATCH_PROPERTYPUT;
            let params = DISPPARAMS {
                rgvarg: value.as_mut_ptr(),
                rgdispidNamedArgs: if puts { &mut put } else { std::ptr::null_mut() },
                cArgs: u32::from(puts || !with.is_empty()),
                cNamedArgs: u32::from(puts),
            };
            let (mut out, mut why) = (VARIANT::default(), EXCEPINFO::default());
            let done = unsafe {
                let (out, why) = (Some(&raw mut out), Some(&raw mut why));
                of.Invoke(id, &none, language, flags, &params, out, why, None)
            };
            let Err(e) = done else { return Ok(out) };
            let code = [e.code().0.cast_unsigned(), why.scode.cast_unsigned()];
            // They are ours to free.
            let [said, ..] = unsafe {
                [
                    ManuallyDrop::take(&mut why.bstrDescription),
                    ManuallyDrop::take(&mut why.bstrSource),
                    ManuallyDrop::take(&mut why.bstrHelpFile),
                ]
            }
            .map(|s| s.to_string());
            last = if code.iter().any(|c| BUSY.contains(c)) {
                anyhow!(
                    "A cell is being typed into or Excel asks something. Press return or escape first"
                )
            } else if said.trim().is_empty() {
                anyhow!("Excel refused it ({:#x})", code[0])
            } else {
                anyhow!("Excel says: {}", said.trim())
            };
            if code[0] != NO_SUCH_LANGUAGE {
                break;
            }
        }
        Err(last)
    }
    fn object(of: &IDispatch, name: &str, with: &str) -> Result<IDispatch> {
        IDispatch::try_from(&ask(of, name, GET, with)?).context("Excel gave no answer")
    }
    fn says(of: &IDispatch, name: &str) -> Result<String> {
        Ok(BSTR::try_from(&ask(of, name, GET, "")?)
            .map(|s| s.to_string())
            .unwrap_or_default())
    }
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
    let _com = Apartment;
    let sheet = || -> Result<IDispatch> {
        let grid = inside(wid, "EXCEL7").context("No sheet is open in this window")?;
        let mut at = std::ptr::null_mut();
        let kind = OBJID_NATIVEOM.0.cast_unsigned();
        unsafe { AccessibleObjectFromWindow(grid, kind, &IDispatch::IID, &mut at) }
            .context("This sheet cannot be changed now. If it says Enable Editing, click that")?;
        object(&unsafe { IDispatch::from_raw(at) }, "ActiveSheet", "")
    };
    let sheet = sheet().map_err(|e| anyhow!("{e}. Nothing was typed."))?;
    let name = says(&sheet, "Name")?;
    ensure!(
        read.is_empty() || read.iter().any(|r| r.contains(&name)),
        "The sheet \"{name}\" is open now, not the one that was read. Nothing was typed. Read the window again."
    );
    let one = |name: &str, text: &str| -> Result<()> {
        let cell = object(&sheet, "Range", name)?;
        // A formula is given in English, as everywhere on the web, and else as it is typed here. An
        // older Excel has no Formula2, which fills the cells below with what a formula gives.
        let ways: &[&str] = match text.starts_with('=') {
            true => &["Formula2", "Formula", "Formula2Local", "FormulaLocal"],
            false => &["FormulaLocal"],
        };
        let mut done = Ok(VARIANT::default());
        for way in ways {
            done = ask(&cell, way, DISPATCH_PROPERTYPUT, text);
            if done.is_ok() {
                break;
            }
        }
        if let Err(e) = done {
            ensure!(!text.starts_with('='), "{e}. Look at the formula again");
            return Err(e);
        }
        ensure!(
            text.trim().is_empty() || !says(&cell, "FormulaLocal")?.is_empty(),
            "Excel did not keep it"
        );
        Ok(())
    };
    for (n, (name, text)) in cells.iter().enumerate() {
        let before = match n {
            0 => "Nothing was typed.".into(),
            _ => format!("The {n} cells before it are filled."),
        };
        ensure!(go(), "Access paused or ended. {before}");
        one(name, text).map_err(|e| anyhow!("{name} was not filled. {e}. {before}"))?;
    }
    let choose = |name| ask(&object(&sheet, "Range", name)?, "Select", GET, "");
    Ok(next.is_some_and(|name| choose(name).is_ok()))
}

/// Unicode keyboard input to the foreground focus (proven by keyboard_target).
pub fn type_text(text: &str) -> bool {
    if let Some(done) = insert(text) {
        return done;
    }
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
        KEYEVENTF_UNICODE, SendInput, VIRTUAL_KEY, VK_DELETE,
    };
    // Excel completes a word from the cells above, and return would take its word. Delete takes
    // away what it added, and nothing else: the cursor is at the end.
    let completes = keys_go_to().is_some_and(|(_, class)| class == "EXCEL7");
    let send = |virtual_key: VIRTUAL_KEY, unit: u16, kind: KEYBD_EVENT_FLAGS, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: virtual_key,
                wScan: unit,
                dwFlags: if up { kind | KEYEVENTF_KEYUP } else { kind },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let mut inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|u| [false, true].map(|up| send(VIRTUAL_KEY(0), u, KEYEVENTF_UNICODE, up)))
        .collect();
    if completes {
        let away = [false, true].map(|up| send(VK_DELETE, 0, KEYBD_EVENT_FLAGS(1), up));
        inputs.extend(away);
    }
    let sent = unsafe { SendInput(&inputs, std::mem::size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// The words that can be seen in one window, each with its place in it. The system's own reader runs
/// here, on this computer, and the picture is gone with this process.
pub fn words(id: u32, pid: u32) -> Result<V> {
    use ::windows::{
        Globalization::Language,
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        Win32::{
            Foundation::{HWND, RECT},
            Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
            UI::{
                HiDpi::{
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
                },
                WindowsAndMessaging::GetWindowThreadProcessId,
            },
        },
    };
    let hwnd = HWND(id as usize as *mut _);
    let mut owner = 0;
    let mut frame = RECT::default();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        GetWindowThreadProcessId(hwnd, Some(&mut owner));
        ensure!(owner == pid, "This window is not there any more.");
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            std::mem::size_of::<RECT>() as u32,
        )?;
    }
    let window = xcap::Window::all()?
        .into_iter()
        .find(|w| w.id().is_ok_and(|n| n == id))
        .context("This window cannot be seen.")?;
    let mut picture = window.capture_image()?;
    let (wide, high) = (frame.right - frame.left, frame.bottom - frame.top);
    ensure!(
        wide > 1 && high > 1 && picture.width() > 1,
        "An empty window"
    );
    // The reader was made for photos of paper: small letters are read better twice as large.
    let most = OcrEngine::MaxImageDimension()?;
    if picture.width().max(picture.height()) * 2 <= most.min(5000) {
        let (w, h) = (picture.width() * 2, picture.height() * 2);
        picture = image::imageops::resize(&picture, w, h, image::imageops::FilterType::Triangle);
    }
    let (w, h) = (picture.width(), picture.height());
    let mut bytes = picture.into_raw();
    for p in bytes.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        p[3] = 255;
    }
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bytes)?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer()?,
        BitmapPixelFormat::Bgra8,
        w as i32,
        h as i32,
    )?;
    let reader = OcrEngine::TryCreateFromUserProfileLanguages()
        .or_else(|_| OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&"en-US".into())?))
        .context("Windows has no text reader for the languages in use here.")?;
    let seen = reader.RecognizeAsync(&bitmap)?.join()?;
    let (sx, sy) = (wide as f32 / w as f32, high as f32 / h as f32);
    let mut items = vec![];
    for line in seen.Lines()? {
        // What stands apart in one line is not one thing: columns, or buttons next to each other.
        let mut part: Vec<(String, [f32; 4])> = vec![];
        let mut end = |part: &mut Vec<(String, [f32; 4])>| {
            let all = std::mem::take(part);
            let least = |i: usize| all.iter().map(|w| w.1[i]).fold(f32::MAX, f32::min);
            let (x, y) = (least(0), least(1));
            let far = |i: usize| all.iter().map(move |w| w.1[i] + w.1[i + 2]);
            let (right, low) = (far(0).fold(0., f32::max), far(1).fold(0., f32::max));
            if all.is_empty() {
                return;
            }
            let words: Vec<V> = all
                .iter()
                .map(|(t, b)| json!([t, b[0] as i64, b[2] as i64]))
                .collect();
            let text: Vec<&str> = all.iter().map(|w| w.0.as_str()).collect();
            items.push(
                json!({"text":text.join(" "),"words":words,"x":x as i64,"y":y as i64,
                "w":(right - x) as i64,"h":(low - y) as i64}),
            );
        };
        for word in line.Words()? {
            let b = word.BoundingRect()?;
            let at = [b.X * sx, b.Y * sy, b.Width * sx, b.Height * sy];
            if let Some((_, last)) = part.last()
                && at[0] - last[0] - last[2] > at[3].max(last[3]) * 0.9
            {
                end(&mut part);
            }
            part.push((word.Text()?.to_string(), at));
        }
        end(&mut part);
    }
    Ok(
        json!({"ok":true,"data":{"x":frame.left,"y":frame.top,"width":wide,"height":high,"items":items}}),
    )
}

/// The key that makes this sign on the keyboard of this computer.
fn layout(sign: u16) -> Option<u16> {
    use ::windows::Win32::UI::Input::KeyboardAndMouse::VkKeyScanW;
    u16::try_from(unsafe { VkKeyScanW(sign) }).ok() // -1 when no key makes it
}
/// One key of many for the window that was just proven to have the keyboard.
pub fn next_key(front: usize, combo: &str) -> bool {
    use ::windows::Win32::UI::{
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput, VIRTUAL_KEY,
        },
        WindowsAndMessaging::GetForegroundWindow,
    };
    let Some((held, code)) = keys_of(combo, layout) else {
        return false;
    };
    let key = |code: u16, up: bool| {
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if matches!(code, 0x21..=0x28 | 0x2D | 0x2E) {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(code),
                    wScan: unsafe { MapVirtualKeyW(code.into(), MAPVK_VK_TO_VSC) } as u16,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    };
    // All at once, so nothing comes between the shift and the key.
    let mut keys: Vec<INPUT> = held.iter().map(|k| key(*k, false)).collect();
    keys.extend([key(code, false), key(code, true)]);
    keys.extend(held.iter().rev().map(|k| key(*k, true)));
    unsafe {
        GetForegroundWindow().0 as usize == front
            && SendInput(&keys, std::mem::size_of::<INPUT>() as i32) as usize == keys.len()
    }
}
/// What has the cursor: 1 a box of one line, 2 one of several, 3 a page, a drawing or a cell of a
/// table, 0 anything else.
pub fn focus_kind() -> i32 {
    let Some(at) = Focus::new() else {
        return 0;
    };
    unsafe {
        let web = at
            .start
            .CurrentFrameworkId()
            .is_ok_and(|f| matches!(f.to_string().as_str(), "Chrome" | "Gecko"));
        let several = at
            .start
            .CurrentAriaProperties()
            .is_ok_and(|p| p.to_string().contains("multiline=true"))
            || beside::takes_lines(&at.start);
        match at.start.CurrentControlType().map_or(0, |c| c.0) {
            // Edit and ComboBox.
            50003 | 50004 if several => 2,
            // And Spinner: a box for a number, on a web page too.
            50003 | 50004 | 50016 => 1,
            // Document: a page in a browser, the text in Word.
            50030 if web => 3,
            50030 => 2,
            // Custom, Group, DataGrid, DataItem, Table, Pane, Image.
            50025 | 50026 | 50028 | 50029 | 50036 | 50033 | 50006 => 3,
            _ => 0,
        }
    }
}

/// The person did something since `real_key` began, other than its own keys, the last of which went
/// out at this time. A busy computer tells of those a little late.
static KEYED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static THEIRS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn theirs() -> bool {
    use std::sync::atomic::Ordering::Relaxed;
    THEIRS.load(Relaxed) || last_input().wrapping_sub(KEYED.load(Relaxed)).cast_signed() > 30
}
fn last_input() -> u32 {
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut last = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetLastInputInfo(&mut last) };
    last.dwTime
}
/// Sends one shortcut to the app in front, as a hand does it: ctrl is down for a moment before the
/// letter comes. `front` is the window it is for. A window that has just come to the front hands
/// the keyboard on to a part of it. When ctrl arrives before that and the letter after it, it is
/// a letter that is typed. So the keyboard has to stay in one place from before ctrl to the
/// letter. None for what takes the front away or ends the session.
pub fn real_key(front: usize, combo: &str) -> Option<bool> {
    use std::sync::atomic::Ordering::Relaxed;
    THEIRS.store(false, Relaxed);
    use ::windows::Win32::System::SystemInformation::GetTickCount;
    use ::windows::Win32::UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
            KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MapVirtualKeyW, SendInput,
            VIRTUAL_KEY,
        },
        WindowsAndMessaging::{GUITHREADINFO, GetForegroundWindow, GetGUIThreadInfo},
    };
    let (held, code) = keys_of(combo, layout)?;
    let send = |code: u16, up: bool| {
        // The arrows and the keys around them are not the ones of the number pad.
        let more = matches!(code, 0x21..=0x28 | 0x2D | 0x2E);
        let mut flags = KEYBD_EVENT_FLAGS(0);
        if more {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if up {
            flags |= KEYEVENTF_KEYUP;
        }
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(code),
                    wScan: unsafe { MapVirtualKeyW(code.into(), MAPVK_VK_TO_VSC) } as u16,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) == 1 }
    };
    let pause = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
    let focus = || {
        let mut i = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let _ = unsafe { GetGUIThreadInfo(0, &mut i) };
        i.hwndFocus.0 as usize
    };
    // Only for keys that lead to a box. Any other would act on the files.
    if crate::engine::Way::leads("explorer.exe", combo) && focus() == front {
        into_the_files(front);
    }
    let in_front = || unsafe { GetForegroundWindow() }.0 as usize == front;
    let down = |code: &u16| unsafe { GetAsyncKeyState((*code).into()) } < 0;
    let input = last_input;
    let tick = || unsafe { GetTickCount() };
    KEYED.store(tick(), Relaxed);
    for round in 0..4 {
        let (mut place, mut same) = (focus(), 0);
        let (first, before) = (place, input());
        for _ in 0..50 {
            pause(20);
            let now = focus();
            same = if now == place { same + 1 } else { 0 };
            place = now;
            if same == 4 {
                break;
            }
        }
        // The app moves the cursor by itself, and the shortcut follows it. Not when the person did.
        if round > 0 && theirs() || place != first && input() != before {
            THEIRS.store(true, Relaxed);
            return Some(false);
        }
        // It does not hold this try back, but another one.
        let moved = theirs();
        let mut ready = held.iter().all(|code| send(*code, false));
        // What comes after that is the person's. A busy computer tells of ctrl itself late, too.
        let own = tick();
        KEYED.store(own, Relaxed);
        pause(10);
        // On a busy computer it takes a moment until ctrl counts as held.
        for _ in 0..12 {
            if held.is_empty() {
                break;
            }
            pause(30);
            if held.iter().all(down) {
                break;
            }
        }
        // Without ctrl it would be a letter, and in another app it would be a wrong one.
        ready = ready && held.iter().all(down) && in_front();
        let there = focus() == place;
        let person = input().wrapping_sub(own).cast_signed() > 30;
        let theirs = !there && person;
        let done = ready && there && send(code, false);
        if done {
            pause(30);
            send(code, true);
        }
        THEIRS.store(moved || person, Relaxed);
        for code in held.iter().rev() {
            send(*code, true);
        }
        if !held.is_empty() {
            KEYED.store(tick(), Relaxed);
        }
        if done || !ready || theirs {
            return Some(done);
        }
    }
    Some(false)
}
/// The window in front, with its process.
pub fn front() -> (usize, u32) {
    use ::windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    let mut pid = 0;
    let front = unsafe { GetForegroundWindow() };
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    (front.0 as usize, pid)
}
/// The frame of a Store app that is not in it yet.
pub fn empty_frame(wid: usize) -> bool {
    class(::windows::Win32::Foundation::HWND(wid as *mut _)) == "ApplicationFrameWindow"
        && inside(wid, "Windows.UI.Core.CoreWindow").is_none()
}
/// A person who types stays where they are. With one of these they choose another window.
pub fn goes_elsewhere() -> bool {
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN,
    };
    [VK_LBUTTON, VK_RBUTTON, VK_MENU, VK_LWIN, VK_RWIN]
        .iter()
        .any(|k| unsafe { GetAsyncKeyState(i32::from(k.0)) } < 0)
}
/// In front as with alt+tab: the cursor is where it was in that window. The engine puts it on the
/// first thing there, a menu in some apps, so it only does this when Windows refuses here.
pub fn come(wid: usize) -> bool {
    use ::windows::Win32::{
        Foundation::HWND,
        UI::{
            Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput},
            WindowsAndMessaging::{
                GetForegroundWindow, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
            },
        },
    };
    let w = HWND(wid as *mut _);
    let small = || unsafe { IsIconic(w) }.as_bool();
    let there = || unsafe { GetForegroundWindow() } == w && !small();
    if there() {
        return true;
    }
    // Windows lets the one that gave the last input choose the front. This input does nothing.
    let nothing = INPUT {
        r#type: INPUT_MOUSE,
        ..Default::default()
    };
    for again in [false, true] {
        if again && !leave_start() {
            break;
        }
        unsafe {
            SendInput(&[nothing], std::mem::size_of::<INPUT>() as i32);
            if small() {
                let _ = ShowWindowAsync(w, SW_RESTORE);
            }
            let _ = SetForegroundWindow(w);
        }
        for _ in 0..30 {
            if there() {
                std::thread::sleep(std::time::Duration::from_millis(60));
                beside::out_of_menu(wid);
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    false
}
/// The Start menu and its search keep the front, whatever asks for it. Escape closes them. Not while
/// a person uses them.
fn leave_start() -> bool {
    use ::windows::Win32::{
        Foundation::HWND,
        UI::Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
            SendInput, VK_ESCAPE,
        },
    };
    let (front, pid) = front();
    if class(HWND(front as *mut _)) != "Windows.UI.Core.CoreWindow" || crate::tidy::at_work() {
        return false;
    }
    let app = person::exe(pid).unwrap_or_default().to_lowercase();
    const START: [&str; 4] = [
        "searchhost.exe",
        "startmenuexperiencehost.exe",
        "searchapp.exe",
        "searchui.exe",
    ];
    if !START.contains(&app.as_str()) {
        return false;
    }
    let _own = crate::tidy::Own::new();
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VK_ESCAPE,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let both = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(&both, std::mem::size_of::<INPUT>() as i32) };
    std::thread::sleep(std::time::Duration::from_millis(80));
    true
}
/// A window of the Explorer that comes from behind another one can have the keyboard on its frame.
/// No key does anything there. A person would click between the files first.
fn into_the_files(front: usize) {
    use ::windows::Win32::{
        Foundation::HWND,
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
        },
        UI::{
            Accessibility::{CUIAutomation, IUIAutomation},
            WindowsAndMessaging::FindWindowExW,
        },
    };
    if class(HWND(front as *mut _)) != "CabinetWClass" {
        return;
    }
    // Every tab has files of its own. Only those of the one shown can be seen.
    let Some(files) = inside(front, "SHELLDLL_DefView") else {
        return;
    };
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        let _com = Apartment;
        let list = ::windows::core::w!("DirectUIHWND");
        let list = FindWindowExW(Some(files), None, list, None).unwrap_or(files);
        let ui: ::windows::core::Result<IUIAutomation> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER);
        if let Ok(e) = ui.and_then(|ui| ui.ElementFromHandle(list)) {
            let _ = e.SetFocus();
        }
    }
    std::thread::sleep(std::time::Duration::from_millis(80));
}
/// The keys of a shortcut: what is held, and what is pressed. `layout` finds the key of a
/// character, and 0x100 in its answer means with shift.
fn keys_of(combo: &str, layout: impl Fn(u16) -> Option<u16>) -> Option<(Vec<u16>, u16)> {
    const SHIFT: u16 = 0x10;
    const CTRL: u16 = 0x11;
    const ALT: u16 = 0x12;
    let mut parts: Vec<&str> = combo.split('+').collect();
    let key = parts.pop()?;
    let mut held = vec![];
    for part in parts {
        held.push(match part {
            "ctrl" => CTRL,
            "shift" => SHIFT,
            "alt" | "option" => ALT,
            _ => return None,
        });
    }
    let has = |k: u16| held.contains(&k);
    if has(ALT) && matches!(key, "tab" | "f4" | "escape" | "space") || has(CTRL) && key == "escape"
    {
        return None;
    }
    let code = match key {
        "backspace" => 0x08,
        "tab" => 0x09,
        "return" => 0x0D,
        "escape" => 0x1B,
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "delete" => 0x2E,
        _ => match (
            key.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()),
            key.len(),
        ) {
            (Some(n @ 1..=12), 2..) => 0x6F + n,
            (_, 1) => {
                let found = layout(key.bytes().next()?.into())?;
                // Some layouts make it with ctrl and alt. That is another shortcut.
                if found >= 0x200 {
                    return None;
                }
                if found >= 0x100 && !held.contains(&SHIFT) {
                    held.push(SHIFT);
                }
                found & 0xFF
            }
            _ => return None,
        },
    };
    Some((held, code))
}
#[test]
fn shortcuts_as_keys() {
    // As on an English keyboard.
    let find = |c: u16| match u8::try_from(c).unwrap() {
        c @ (b'a'..=b'z') => Some(u16::from(c.to_ascii_uppercase())),
        c @ (b'0'..=b'9') => Some(c.into()),
        b'/' => Some(0x137), // shift and 7, as in Germany
        b'@' => Some(0x651),
        _ => None,
    };
    let keys = |k| keys_of(k, find);
    assert_eq!(keys("ctrl+s"), Some((vec![0x11], 0x53)));
    assert_eq!(keys("ctrl+shift+t"), Some((vec![0x11, 0x10], 0x54)));
    assert_eq!(keys("f"), Some((vec![], 0x46)));
    assert_eq!(keys("f12"), Some((vec![], 0x7B)));
    assert_eq!(keys("alt+left"), Some((vec![0x12], 0x25)));
    assert_eq!(keys("ctrl+/"), Some((vec![0x11, 0x10], 0x37)));
    for no in [
        "alt+f4",
        "alt+tab",
        "cmd+l",
        "ctrl+shift+escape",
        "@",
        "ctrl+f13",
    ] {
        assert_eq!(keys(no), None, "{no}");
    }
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
        // ComboBox, Edit, Document, and Spinner: a box for a number. And a cell of Excel, or the
        // box that opens in it.
        let class = focused.CurrentClassName().unwrap_or_default().to_string();
        if !matches!(
            focused.CurrentControlType()?.0,
            50003 | 50004 | 50016 | 50030
        ) && !matches!(class.as_str(), "XLSpreadsheetCell" | "EXCEL6")
        {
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
/// The box with the cursor has these words in it. Never asked of a private one.
pub fn box_has(words: &str) -> bool {
    // A page writes some spaces as ones that do not break.
    focused_text()
        .is_ok_and(|(all, _)| all.is_some_and(|a| a.replace('\u{a0}', " ").contains(words)))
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
        // Nothing in its row tells it apart, so it is still the second of three, or it is unknown.
        if let Some(of) = twin.of {
            anyhow::ensure!(
                of as i32 == n,
                "There are {n} of these now, and there were {of}"
            );
            order = vec![at];
        }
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
            if twin.of.is_some() && twin.row.is_empty() {
                found = Some(one);
                break;
            }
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
pub const CLOSED: &str = "its list did not open";
/// The dropdowns of a window in their order: the name, and what is chosen in it.
pub fn chosen(wid: usize) -> Result<Vec<(String, String)>> {
    use ::windows::Win32::{
        Foundation::HWND,
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Variant::VARIANT,
        },
        UI::Accessibility::*,
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let _com = Apartment;
        let ui: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = ui.ElementFromHandle(HWND(wid as *mut _))?;
        let kind = VARIANT::from(UIA_ComboBoxControlTypeId.0);
        let kind = ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &kind)?;
        let all = root.FindAll(TreeScope_Descendants, &kind)?;
        let mut told = vec![];
        for i in 0..all.Length()?.min(40) {
            let one = all.GetElement(i)?;
            let now = || -> Result<String> {
                let of: IUIAutomationSelectionPattern =
                    one.GetCurrentPatternAs(UIA_SelectionPatternId)?;
                Ok(of
                    .GetCurrentSelection()?
                    .GetElement(0)?
                    .CurrentName()?
                    .to_string())
            };
            told.push((one.CurrentName()?.to_string(), now().unwrap_or_default()));
        }
        Ok(told)
    }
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
            anyhow::ensure!(Instant::now() < until, CLOSED);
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

/// What the person does here, and the mouse of one at another computer.
#[path = "person_win.rs"]
pub mod person;

/// What it takes to work next to the person at this computer, and to close again what was opened.
/// The same as on a Mac, see tidy.rs.
pub mod beside {
    use super::Apartment;
    use crate::system::Part;
    use crate::tidy::Lead;
    use crate::*;
    use ::windows::Win32::{
        Foundation::{CloseHandle, FILETIME, HWND, LPARAM, POINT, WPARAM},
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
            Ole::{SafeArrayAccessData, SafeArrayGetUBound, SafeArrayUnaccessData},
            SystemInformation::GetTickCount,
            Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
            Variant::VARIANT,
        },
        UI::{
            Accessibility::*,
            Input::KeyboardAndMouse::{GetLastInputInfo, IsWindowEnabled, LASTINPUTINFO},
            Shell::{
                QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN,
                SHQueryUserNotificationState,
            },
            WindowsAndMessaging::*,
        },
    };
    use std::sync::{LazyLock, Once};
    use std::time::{Duration, SystemTime};

    fn hwnd(wid: usize) -> HWND {
        HWND(wid as *mut _)
    }
    pub fn idle() -> Duration {
        let mut last = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if !GetLastInputInfo(&mut last).as_bool() {
                return Duration::from_secs(3600);
            }
            Duration::from_millis(GetTickCount().wrapping_sub(last.dwTime).into())
        }
    }
    pub fn front_app() -> (u32, String) {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        (pid, String::new())
    }
    pub fn pointer() -> (f64, f64) {
        let mut at = POINT::default();
        let _ = unsafe { GetCursorPos(&mut at) };
        (at.x.into(), at.y.into())
    }
    pub fn pointer_back(x: f64, y: f64) {
        let _ = unsafe { SetCursorPos(x as i32, y as i32) };
    }
    /// A drag that was stopped on the way can have left the button down. What it holds goes back to
    /// where it came from.
    pub fn let_go(x: i64, y: i64) {
        use ::windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_LEFTUP, MOUSEINPUT,
            SendInput, VK_LBUTTON,
        };
        if unsafe { GetAsyncKeyState(VK_LBUTTON.0.into()) } >= 0 {
            return;
        }
        let up = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: MOUSEEVENTF_LEFTUP,
                    ..Default::default()
                },
            },
        };
        pointer_back(x as f64, y as f64);
        unsafe { SendInput(&[up], size_of::<INPUT>() as i32) };
    }
    pub fn app_age(pid: u32) -> Option<Duration> {
        unsafe {
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut at = [FILETIME::default(); 4];
            let [start, end, kernel, user] = &mut at;
            let done = GetProcessTimes(process, start, end, kernel, user);
            let _ = CloseHandle(process);
            done.ok()?;
            // In 100 ns since 1601.
            let ticks = u64::from(at[0].dwHighDateTime) << 32 | u64::from(at[0].dwLowDateTime);
            let since_1970 =
                Duration::from_micros((ticks / 10).checked_sub(11_644_473_600_000_000)?);
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH + since_1970)
                .ok()
        }
    }
    /// A Windows app ends with its last window.
    pub fn app_quit(_: u32) -> bool {
        false
    }
    pub fn app_runs(_: u32) -> bool {
        false
    }
    pub fn window_close(_: u32, wid: usize) -> bool {
        unsafe { PostMessageW(Some(hwnd(wid)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok()
    }
    /// A film, a game or a talk fills the screen, where nobody touches a key.
    pub fn full_screen() -> bool {
        unsafe { SHQueryUserNotificationState() }.is_ok_and(|s| {
            s == QUNS_BUSY || s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE
        })
    }
    fn class_of(wid: usize) -> String {
        let mut class = [0u16; 64];
        let n = unsafe { GetClassNameW(hwnd(wid), &mut class) }.max(0) as usize;
        String::from_utf16_lossy(&class[..n])
    }
    /// A plain box of Windows for more than one line, as in the old Notepad, or one that has some.
    pub fn takes_lines(e: &IUIAutomationElement) -> bool {
        const ES_MULTILINE: i32 = 4;
        let plain = |w: HWND| {
            class_of(w.0 as usize).to_lowercase().contains("edit")
                && unsafe { GetWindowLongW(w, GWL_STYLE) } & ES_MULTILINE != 0
        };
        let value = || unsafe {
            e.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?
                .CurrentValue()
        };
        unsafe { e.CurrentNativeWindowHandle() }.is_ok_and(plain)
            || value().is_ok_and(|v| v.to_string().trim_end().contains(['\r', '\n']))
    }
    /// What a Store app shows while it starts. A moment later it is inside the window that stays.
    pub fn unframed(wid: usize) -> bool {
        class_of(wid) == "Windows.UI.Core.CoreWindow"
    }
    /// The window that this one hangs on.
    pub fn window_over(_: u32, wid: usize) -> Option<(usize, bool)> {
        let page = unsafe { GetWindow(hwnd(wid), GW_OWNER) }.ok()?.0 as usize;
        (page > 0).then_some((page, false))
    }
    /// The message or question of a page that is in front in this window of a browser: who asks,
    /// and what.
    pub fn message(wid: usize) -> Option<String> {
        with(|ui| unsafe {
            let root = ui.ElementFromHandle(hwnd(wid)).ok()?;
            let walker = ui.RawViewWalker().ok()?;
            let mut asks = None;
            walk(&walker, &root, 0, &mut 60, &mut |e, kind, depth| {
                if asks.is_none() && kind == UIA_WindowControlTypeId {
                    asks = Some(e.clone());
                }
                asks.is_none() && depth < 1 && kind != UIA_DocumentControlTypeId
            });
            let asks = asks?;
            let mut said = vec![asks.CurrentName().ok()?.to_string()];
            walk(&walker, &asks, 0, &mut 40, &mut |e, kind, _| {
                if kind == UIA_TextControlTypeId {
                    said.extend(e.CurrentName().ok().map(|n| n.to_string()));
                }
                true
            });
            said.retain(|s| !s.trim().is_empty());
            said.dedup();
            Some(said.join(": "))
        })
    }
    /// The window of each browser that a page can ask something in, by process, until somebody
    /// goes to one of them.
    static LEADS: LazyLock<Mutex<HashMap<u32, usize>>> = LazyLock::new(Default::default);
    unsafe extern "system" fn went(
        _: HWINEVENTHOOK,
        _: u32,
        to: HWND,
        _: i32,
        _: i32,
        _: u32,
        _: u32,
    ) {
        // The browser that lost the front has no window in use now, whoever has the front.
        let _ = to;
        LEADS.lock().unwrap().clear();
    }
    fn watch() {
        static WATCH: Once = Once::new();
        WATCH.call_once(|| {
            let (tell, told) = std::sync::mpsc::channel();
            std::thread::spawn(move || unsafe {
                let on = EVENT_SYSTEM_FOREGROUND;
                SetWinEventHook(on, on, None, Some(went), 0, 0, WINEVENT_OUTOFCONTEXT);
                let _ = tell.send(());
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }
            });
            let _ = told.recv_timeout(Duration::from_secs(2));
        });
    }
    /// A page may only ask something in the window of its browser that was used last, and gets a
    /// "no" at once in any other. This one is that now. The front and the keys stay where they are.
    pub fn lead(pid: u32, wid: usize) -> Lead {
        watch();
        let front = unsafe { GetForegroundWindow() };
        let mut of = 0;
        unsafe { GetWindowThreadProcessId(front, Some(&mut of)) };
        let theirs = (of == pid && front.0 as usize != wid).then_some(front.0 as usize);
        // While somebody works in that very browser, their window stays the one in use.
        if theirs.is_some() && crate::tidy::at_work() {
            return Lead::Not;
        }
        if LEADS.lock().unwrap().insert(pid, wid) == Some(wid) {
            return Lead::Is;
        }
        in_use(wid);
        theirs.map_or(Lead::Is, Lead::Was)
    }
    /// The one before is that again, unless somebody went on to another one.
    pub fn lead_back(pid: u32, _: usize, before: usize) {
        if unsafe { GetForegroundWindow() }.0 as usize == before {
            LEADS.lock().unwrap().remove(&pid);
            in_use(before);
        }
    }
    fn in_use(wid: usize) {
        // Only a change counts. Left inactive, it would take no keys when it needs the front next.
        for on in [WA_INACTIVE, WA_ACTIVE] {
            unsafe {
                SendMessageTimeoutW(
                    hwnd(wid),
                    WM_ACTIVATE,
                    WPARAM(on as usize),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    500,
                    None,
                )
            };
        }
    }
    pub fn window_there(wid: usize) -> bool {
        unsafe { IsWindow(Some(hwnd(wid))).as_bool() }
    }
    /// The numbers of windows say nothing of their age here.
    pub fn newest_window() -> usize {
        0
    }
    pub fn leave_page(_: u32, _: usize) -> bool {
        false
    }
    /// A window with a question of its own open takes no input until that is answered.
    pub fn window_asks(_: u32, wid: usize) -> bool {
        let w = hwnd(wid);
        unsafe { IsWindow(Some(w)).as_bool() && !IsWindowEnabled(w).as_bool() }
    }
    /// Cancels that question: the window stays, with all that is in it.
    pub fn stay(_: u32, wid: usize) -> bool {
        unsafe {
            GetWindow(hwnd(wid), GW_ENABLEDPOPUP).is_ok_and(|asks| {
                asks != hwnd(wid)
                    && PostMessageW(Some(asks), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok()
            })
        }
    }
    /// It plays something. A browser does that in a process of its own.
    pub fn plays(pid: u32) -> bool {
        use ::windows::Win32::{
            Media::Audio::{
                AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2,
                IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
            },
            System::{
                Com::CLSCTX_ALL,
                Diagnostics::ToolHelp::{
                    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                    TH32CS_SNAPPROCESS,
                },
            },
        };
        use ::windows::core::{IUnknown, Interface};
        let _com = Apartment::new();
        let loud = || -> ::windows::core::Result<Vec<u32>> {
            let mut all = vec![];
            unsafe {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None::<&IUnknown>, CLSCTX_ALL)?;
                let speaker = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
                let manager: IAudioSessionManager2 = speaker.Activate(CLSCTX_ALL, None)?;
                let sessions = manager.GetSessionEnumerator()?;
                for i in 0..sessions.GetCount()? {
                    let one = sessions.GetSession(i)?;
                    if one.GetState()? == AudioSessionStateActive {
                        all.push(one.cast::<IAudioSessionControl2>()?.GetProcessId()?);
                    }
                }
            }
            Ok(all)
        };
        let loud = loud().unwrap_or_default();
        if loud.is_empty() || loud.contains(&pid) {
            return !loud.is_empty();
        }
        let mut one = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        unsafe {
            let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return false;
            };
            let mut more = Process32FirstW(all, &mut one).is_ok();
            let mut found = false;
            while more && !found {
                found = one.th32ParentProcessID == pid && loud.contains(&one.th32ProcessID);
                more = Process32NextW(all, &mut one).is_ok();
            }
            let _ = CloseHandle(all);
            found
        }
    }
    /// A menu is open in the app in front, or the box for a name. They close with a change of it.
    pub fn passing(_: u32) -> bool {
        let mut gui = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let front = GetForegroundWindow();
            let thread = GetWindowThreadProcessId(front, None);
            if GetGUIThreadInfo(thread, &mut gui).is_err() {
                return false;
            }
            let menu = GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0 | GUI_SYSTEMMENUMODE.0;
            // The box for the new name of a file is inside the list of files.
            let class = |w: HWND| class_of(w.0 as usize);
            let naming = || {
                let list = GetParent(gui.hwndFocus).map(class).unwrap_or_default();
                class(gui.hwndFocus) == "Edit"
                    && [
                        "CtrlNotifySink",
                        "DirectUIHWND",
                        "SysListView32",
                        "SysTreeView32",
                    ]
                    .contains(&list.as_str())
            };
            gui.flags.0 & menu != 0 || naming()
        }
    }

    type Id = Vec<i32>;
    struct Tab {
        id: Id,
        on: bool,
        element: IUIAutomationElement,
    }
    fn id_of(e: &IUIAutomationElement) -> Option<Id> {
        unsafe {
            let raw = e.GetRuntimeId().ok()?;
            let n = SafeArrayGetUBound(raw, 1).ok()? + 1;
            let mut data = std::ptr::null_mut();
            SafeArrayAccessData(raw, &mut data).ok()?;
            let id = std::slice::from_raw_parts(data.cast::<i32>(), n.max(0) as usize).to_vec();
            let _ = SafeArrayUnaccessData(raw);
            let _ = ::windows::Win32::System::Ole::SafeArrayDestroy(raw);
            Some(id)
        }
    }
    fn with<T>(f: impl FnOnce(&IUIAutomation) -> Option<T>) -> Option<T> {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().ok()?;
            let _com = Apartment;
            let ui: IUIAutomation =
                CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
            f(&ui)
        }
    }
    /// Goes through a browser window without its page: sites have tabs of their own.
    fn walk(
        walker: &IUIAutomationTreeWalker,
        e: &IUIAutomationElement,
        depth: usize,
        left: &mut usize,
        see: &mut dyn FnMut(&IUIAutomationElement, UIA_CONTROLTYPE_ID, usize) -> bool,
    ) -> bool {
        let mut whole = true;
        let mut next = unsafe { walker.GetFirstChildElement(e) };
        while let Ok(kid) = &next {
            if depth > 20 {
                return whole;
            }
            if *left == 0 {
                return false;
            }
            *left -= 1;
            let kind = unsafe { kid.CurrentControlType() };
            whole &= kind.is_ok();
            if see(kid, kind.unwrap_or_default(), depth) {
                whole &= walk(walker, kid, depth + 1, left, see);
            }
            next = unsafe { walker.GetNextSiblingElement(kid) };
        }
        // After the last one there is none, which is no failure.
        whole && next.is_err_and(|e| e.code().is_ok())
    }
    /// The tabs of a window, and whether these are all of them. A busy app does not answer to the
    /// end, so it is asked again.
    fn tabs(ui: &IUIAutomation, wid: usize) -> (Vec<Tab>, bool) {
        let mut left = 800;
        let mut all = tabs_now(ui, wid, &mut left);
        for _ in 0..2 {
            if all.1 || left == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
            left = 800;
            all = tabs_now(ui, wid, &mut left);
        }
        all
    }
    fn tabs_now(ui: &IUIAutomation, wid: usize, left: &mut usize) -> (Vec<Tab>, bool) {
        let mut found: Vec<(usize, Tab)> = vec![];
        let (mut whole, mut known) = (true, true);
        unsafe {
            let (Ok(root), Ok(walker)) = (ui.ElementFromHandle(hwnd(wid)), ui.ControlViewWalker())
            else {
                return (vec![], false);
            };
            whole &= walk(&walker, &root, 0, left, &mut |e, kind, depth| {
                if kind == UIA_TabItemControlTypeId {
                    let on = e
                        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                            UIA_SelectionItemPatternId,
                        )
                        .and_then(|p| p.CurrentIsSelected())
                        .is_ok_and(|b| b.as_bool());
                    if let Some(id) = id_of(e) {
                        let element = e.clone();
                        found.push((depth, Tab { id, on, element }));
                    } else {
                        known = false;
                    }
                    return false;
                }
                kind != UIA_DocumentControlTypeId
            });
        }
        // What the Explorer shows has tabs too ("Recent", "Favorites"), further inside.
        if class_of(wid) == "CabinetWClass" {
            let outside = found.iter().map(|(depth, _)| *depth).min();
            found.retain(|(depth, _)| Some(*depth) == outside);
        }
        let found = found.into_iter().map(|(_, tab)| tab).collect();
        (found, whole && known)
    }
    fn windows_of(pid: u32) -> Vec<usize> {
        unsafe extern "system" fn each(w: HWND, all: LPARAM) -> ::windows::core::BOOL {
            let all = unsafe { &mut *(all.0 as *mut (u32, Vec<usize>)) };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(w, Some(&mut pid)) };
            if pid == all.0 && unsafe { IsWindowVisible(w) }.as_bool() {
                all.1.push(w.0 as usize);
            }
            true.into()
        }
        let mut all = (pid, vec![]);
        let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
        all.1
    }
    /// The windows and tabs of a browser before a page is opened, and the tabs opened since.
    type Open = (Vec<usize>, Vec<Id>);
    static BEFORE: Mutex<Option<HashMap<u32, Open>>> = Mutex::new(None);
    static OURS: Mutex<(i64, Vec<(i64, Id)>)> = Mutex::new((0, Vec::new()));
    /// A window that does not tell of them all is left out: nothing in it can be called new.
    pub fn tabs_remember(pid: u32) {
        let all = with(|ui| {
            let (mut wins, mut ids) = (vec![], vec![]);
            for w in windows_of(pid) {
                let (tabs, whole) = tabs(ui, w);
                if whole && !tabs.is_empty() {
                    wins.push(w);
                    ids.extend(tabs.into_iter().map(|t| t.id));
                }
            }
            Some((wins, ids))
        });
        BEFORE
            .lock()
            .unwrap()
            .get_or_insert_default()
            .insert(pid, all.unwrap_or_default());
    }
    pub fn tab_opened(pid: u32) -> Option<(usize, i64)> {
        let (wins, old) = BEFORE.lock().unwrap().as_ref()?.get(&pid)?.clone();
        let mut new = with(|ui| {
            let mut new = vec![];
            for w in wins {
                let (all, whole) = tabs(ui, w);
                if !whole {
                    return None;
                }
                let fresh = all.into_iter().filter(|t| t.on && !old.contains(&t.id));
                new.extend(fresh.map(|t| (w, t.id)));
            }
            Some(new)
        })?;
        let (Some((wid, id)), None) = (new.pop(), new.pop()) else {
            return None;
        };
        let mut ours = OURS.lock().unwrap();
        ours.0 += 1;
        let n = ours.0;
        ours.1.push((n, id));
        Some((wid, n))
    }
    pub fn tab_shown(_: u32, wid: usize) -> Option<i64> {
        let id = with(|ui| tabs(ui, wid).0.into_iter().find(|t| t.on).map(|t| t.id))?;
        let mut ours = OURS.lock().unwrap();
        ours.0 += 1;
        let n = ours.0;
        ours.1.push((n, id));
        Some(n)
    }
    fn number(id: &Id) -> i64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut h = DefaultHasher::new();
        id.hash(&mut h);
        h.finish() as i64
    }
    /// The one with this number among the tabs of the window.
    pub fn tab_by(_: u32, wid: usize, tab: i64) -> Option<i64> {
        let id = with(|ui| {
            tabs(ui, wid)
                .0
                .into_iter()
                .map(|t| t.id)
                .find(|id| number(id) == tab)
        })?;
        let mut ours = OURS.lock().unwrap();
        ours.0 += 1;
        let n = ours.0;
        ours.1.push((n, id));
        Some(n)
    }
    /// The program that opens web pages here. Empty when it cannot be told.
    pub fn default_browser() -> String {
        let path = super::opener("http");
        path.rsplit('\\').next().unwrap_or_default().to_owned()
    }
    /// The window of a browser that a page would open in: the one furthest in front.
    pub fn main_window(pid: u32) -> usize {
        windows_of(pid).first().copied().unwrap_or(0)
    }
    pub fn tab_title(wid: usize, n: i64) -> Option<String> {
        let id = ours(n)?;
        let name = with(|ui| {
            let tab = tabs(ui, wid).0.into_iter().find(|t| t.id == id)?;
            unsafe { tab.element.CurrentName() }.ok()
        })?;
        let name = name.to_string();
        let title = name.split(" - Memory usage").next()?.trim();
        (!title.is_empty()).then(|| title.to_owned())
    }
    pub fn tab_forget(n: i64) {
        OURS.lock().unwrap().1.retain(|(k, _)| *k != n);
    }
    fn ours(n: i64) -> Option<Id> {
        let all = OURS.lock().unwrap();
        all.1
            .iter()
            .find(|(k, _)| *k == n)
            .map(|(_, id)| id.clone())
    }
    /// The number that this tab has among those of its window.
    pub fn tab_id(n: i64) -> Option<i64> {
        ours(n).map(|id| number(&id))
    }
    pub fn tab_there(_: u32, wid: usize, n: i64) -> bool {
        let Some(id) = ours(n) else { return false };
        with(|ui| {
            let (all, whole) = tabs(ui, wid);
            Some(!whole || all.iter().any(|t| t.id == id))
        })
        .unwrap_or(true)
    }
    /// The last button on a tab. Before it there can be one for its sound.
    fn close_button(
        ui: &IUIAutomation,
        tab: &IUIAutomationElement,
    ) -> Option<IUIAutomationInvokePattern> {
        let walker = unsafe { ui.ControlViewWalker() }.ok()?;
        let mut next = unsafe { walker.GetLastChildElement(tab) };
        while let Ok(kid) = next {
            if unsafe { kid.CurrentControlType() } == Ok(UIA_ButtonControlTypeId) {
                return unsafe { kid.GetCurrentPatternAs(UIA_InvokePatternId) }.ok();
            }
            next = unsafe { walker.GetPreviousSiblingElement(&kid) };
        }
        None
    }
    /// 1 closed, 0 it is gone already, -1 it is shown now, and only a key can close it, -2 no.
    pub fn tab_close(_: u32, wid: usize, n: i64) -> i32 {
        let Some(id) = ours(n) else { return 0 };
        with(|ui| {
            for _ in 0..2 {
                let (all, whole) = tabs(ui, wid);
                let Some(tab) = all.into_iter().find(|t| t.id == id) else {
                    return Some(if whole { 0 } else { -2 });
                };
                // Its own button closes this very tab. A key closes the one that is shown.
                if let Some(button) = close_button(ui, &tab.element) {
                    unsafe { button.Invoke() }.ok()?;
                    for _ in 0..15 {
                        std::thread::sleep(Duration::from_millis(100));
                        let (all, whole) = tabs_now(ui, wid, &mut 800);
                        if whole && all.iter().all(|t| t.id != id) {
                            return Some(1);
                        }
                    }
                    return Some(-2);
                }
                if tab.on {
                    return Some(-1);
                }
                unsafe {
                    tab.element
                        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                            UIA_SelectionItemPatternId,
                        )
                        .and_then(|p| p.Select())
                        .ok()?;
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            Some(-2)
        })
        .unwrap_or(-2)
    }
    /// It is the one shown.
    pub fn tab_on(_: u32, wid: usize, n: i64) -> bool {
        let Some(id) = ours(n) else { return false };
        with(|ui| Some(tabs(ui, wid).0.iter().any(|t| t.on && t.id == id))).unwrap_or(false)
    }
    /// The tabs of a window, each by a number that stays the same as long as it is open. None when
    /// they could not all be read.
    pub fn tab_ids(_: u32, wid: usize) -> Option<Vec<i64>> {
        with(|ui| {
            let (all, whole) = tabs(ui, wid);
            whole.then(|| all.iter().map(|t| number(&t.id)).collect())
        })
    }
    /// All the text of the page in a window, as it reads from top to bottom.
    pub fn page_text(_: u32, wid: usize) -> Option<String> {
        with(|ui| unsafe {
            let root = ui.ElementFromHandle(hwnd(wid)).ok()?;
            let mut text = None;
            walk(
                &ui.ControlViewWalker().ok()?,
                &root,
                0,
                &mut 800,
                &mut |e, kind, _| {
                    let page = kind == UIA_DocumentControlTypeId;
                    if text.is_none() && page {
                        text = e
                            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                            .and_then(|p| p.DocumentRange())
                            .and_then(|r| r.GetText(2_000_000))
                            .ok()
                            .map(|t| t.to_string());
                    }
                    text.is_none() && !page
                },
            );
            text
        })
    }
    /// Where the page of a browser window shows: left, top, width and height.
    pub fn page_frame(_: u32, wid: usize) -> Option<[f64; 4]> {
        with(|ui| unsafe {
            let root = ui.ElementFromHandle(hwnd(wid)).ok()?;
            let mut at = None;
            walk(
                &ui.ControlViewWalker().ok()?,
                &root,
                0,
                &mut 800,
                &mut |e, kind, _| {
                    let page = kind == UIA_DocumentControlTypeId;
                    if at.is_none() && page {
                        at = e.CurrentBoundingRectangle().ok();
                    }
                    at.is_none() && !page
                },
            );
            let r = at.filter(|r| r.right - r.left > 1 && r.bottom - r.top > 1)?;
            Some([r.left, r.top, r.right - r.left, r.bottom - r.top].map(f64::from))
        })
    }
    /// Where what has the cursor is on the screen.
    pub fn cursor_frame() -> Option<[f64; 4]> {
        with(|ui| unsafe {
            let r = ui
                .GetFocusedElement()
                .ok()?
                .CurrentBoundingRectangle()
                .ok()?;
            Some([r.left, r.top, r.right - r.left, r.bottom - r.top].map(f64::from))
        })
    }
    /// Some apps come to the front with the cursor on their closed menu, like the Notepad of Windows
    /// 11. With only one text in the window that is where it was.
    pub fn out_of_menu(wid: usize) {
        with(|ui| unsafe {
            let there = || super::front().0 == wid;
            let on = ui.GetFocusedElement().ok()?.CurrentControlType().ok()?;
            // Or the person opened a menu in another window just now.
            if !there() || on != UIA_MenuItemControlTypeId && on != UIA_MenuBarControlTypeId {
                return None;
            }
            let is = |kind: UIA_CONTROLTYPE_ID| {
                ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))
            };
            let text = ui
                .CreateOrCondition(
                    &is(UIA_EditControlTypeId).ok()?,
                    &is(UIA_DocumentControlTypeId).ok()?,
                )
                .ok()?;
            let all = ui
                .ElementFromHandle(hwnd(wid))
                .ok()?
                .FindAll(TreeScope_Descendants, &text)
                .ok()?;
            let mut boxes = (0..all.Length().ok()?)
                .filter_map(|n| all.GetElement(n).ok())
                .filter(|e| {
                    e.CurrentIsKeyboardFocusable().is_ok_and(|b| b.as_bool())
                        && e.CurrentIsOffscreen().is_ok_and(|b| !b.as_bool())
                });
            let (Some(one), None) = (boxes.next(), boxes.next()) else {
                return None;
            };
            there().then(|| one.SetFocus().ok())?
        });
    }
    pub fn cursor_to_end() -> bool {
        with(|ui| unsafe {
            let text = ui
                .GetFocusedElement()
                .ok()?
                .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
                .ok()?;
            let all = text.DocumentRange().ok()?;
            all.MoveEndpointByRange(
                TextPatternRangeEndpoint_Start,
                &all,
                TextPatternRangeEndpoint_End,
            )
            .ok()?;
            all.Select().ok()?;
            std::thread::sleep(std::time::Duration::from_millis(30));
            let now = text.GetSelection().ok()?.GetElement(0).ok()?;
            let end = TextPatternRangeEndpoint_End;
            now.CompareEndpoints(TextPatternRangeEndpoint_Start, &all, end)
                .ok()
        })
        .is_some_and(|off| off == 0)
    }
    /// Selects the one place with these words in the text box in use. A line that is them comes
    /// before a longer one that has them.
    pub fn part(words: &str) -> Part {
        let at = std::cell::Cell::new("focus");
        let found = with(|ui| unsafe {
            let e = ui.GetFocusedElement().ok()?;
            if e.CurrentIsPassword().ok()?.as_bool() {
                return None;
            }
            at.set("text");
            let Ok(text) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            else {
                return part_by_place(&e, words);
            };
            let rest = text.DocumentRange().ok()?;
            let page = e.CurrentFrameworkId().ok()?.to_string();
            let page = matches!(page.as_str(), "Chrome" | "Gecko");
            at.set("search");
            let (mut all, mut lines) = (vec![], vec![]);
            let several = words.contains('\n') && !page;
            if several {
                all = over_lines(&rest, words);
            }
            let look = ::windows::core::BSTR::from(words);
            while !several
                && all.len() < 500
                && let Ok(one) = rest.FindText(&look, false, false)
            {
                if page {
                    put_right(&one, words)?;
                }
                let line = one.Clone().ok()?;
                let _ = line.ExpandToEnclosingUnit(TextUnit_Paragraph);
                if line.GetText(4000).ok()?.to_string().trim() == words {
                    lines.push(one.clone());
                }
                let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
                rest.MoveEndpointByRange(start, &one, end).ok()?;
                all.push(one);
            }
            let one = match (lines.as_slice(), all.as_slice()) {
                ([one], _) | (_, [one]) => one,
                (_, []) => return Some(Part::Missing),
                _ => return Some(Part::Several),
            };
            // On a web page the end of a paragraph can also be the start of the next one: typing
            // over that makes one of the two. The last letter is then left for the arrow key.
            at.set("end of the line");
            let mut mark = words;
            if page {
                let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
                let after = one.Clone().ok()?;
                after.MoveEndpointByRange(start, one, end).ok()?;
                after.MoveEndpointByUnit(end, TextUnit_Character, 1).ok()?;
                let after = after.GetText(4).ok()?.to_string();
                if after.starts_with(['\r', '\n']) {
                    one.MoveEndpointByUnit(end, TextUnit_Character, -1).ok()?;
                    let last = words.char_indices().last()?.0;
                    mark = &words[..last];
                }
            }
            at.set("selection");
            one.Select().ok()?;
            // A browser does it a moment later.
            (0..20)
                .any(|_| {
                    std::thread::sleep(std::time::Duration::from_millis(30));
                    chosen(&text).is_some_and(|is| is == same(mark))
                })
                .then_some(match mark == words {
                    true => Part::Done,
                    false => Part::Shorter,
                })
        });
        found.unwrap_or(Part::Untaken(at.get()))
    }
    /// The places with these words, which go over several lines. Apps end their lines in different
    /// ways and find only what is in one line: so from its first line to its last one.
    fn over_lines(text: &IUIAutomationTextRange, words: &str) -> Vec<IUIAutomationTextRange> {
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        let line = |l: Option<&str>| ::windows::core::BSTR::from(l.unwrap_or_default());
        let (first, last) = (line(words.lines().next()), line(words.lines().last()));
        let words = same(words);
        let most = words.encode_utf16().count() * 2 + 100;
        let mut found = vec![];
        let mut look = || -> ::windows::core::Result<()> {
            unsafe {
                let rest = text.Clone()?;
                for _ in 0..500 {
                    let one = rest.FindText(&first, false, false)?;
                    let after = rest.Clone()?;
                    after.MoveEndpointByRange(start, &one, end)?;
                    for _ in 0..50 {
                        let Ok(to) = after.FindText(&last, false, false) else {
                            break;
                        };
                        let all = one.Clone()?;
                        all.MoveEndpointByRange(end, &to, end)?;
                        let is = same(&all.GetText(most as i32)?.to_string());
                        if is == words {
                            found.push(all);
                        }
                        if is.len() >= words.len() {
                            break;
                        }
                        after.MoveEndpointByRange(start, &to, end)?;
                    }
                    rest.MoveEndpointByRange(start, &one, end)?;
                }
            }
            Ok(())
        };
        // It ends when there is no such line any more.
        let _ = look();
        found
    }
    /// A browser finds words in a text of several paragraphs, but gives a place some letters too
    /// far: one for each paragraph before it. Back until it reads as the words, and no longer.
    fn put_right(one: &IUIAutomationTextRange, words: &str) -> Option<()> {
        let (start, end) = (TextPatternRangeEndpoint_Start, TextPatternRangeEndpoint_End);
        let words = same(words);
        let most = i32::try_from(words.encode_utf16().count()).ok()? + 1000;
        for _ in 0..1000 {
            let is = unsafe { one.GetText(most) }.ok()?.to_string();
            let is = same(&is);
            if is == words {
                return Some(());
            }
            let which = if is.starts_with(&words) { end } else { start };
            if unsafe { one.MoveEndpointByUnit(which, TextUnit_Character, -1) }.ok()? == 0 {
                return None;
            }
        }
        None
    }
    /// The plain text box of Windows itself, as in the older Notepad: it takes two places.
    fn part_by_place(e: &IUIAutomationElement, words: &str) -> Option<Part> {
        const EM_GETSEL: u32 = 0xB0;
        const EM_SETSEL: u32 = 0xB1;
        const EM_SCROLLCARET: u32 = 0xB7;
        unsafe {
            let class = e.CurrentClassName().ok()?.to_string().to_lowercase();
            let wid = e.CurrentNativeWindowHandle().ok()?;
            if wid.is_invalid() || !class.contains("edit") {
                return None;
            }
            let ask = |what: u32, a: usize, b: isize| {
                let mut said = 0;
                let sent = SendMessageTimeoutW(
                    wid,
                    what,
                    WPARAM(a),
                    LPARAM(b),
                    SMTO_ABORTIFHUNG,
                    3000,
                    Some(&mut said),
                );
                (sent.0 != 0).then_some(said)
            };
            let long = ask(WM_GETTEXTLENGTH, 0, 0)?.min(4_000_000);
            let mut all = vec![0u16; long + 1];
            let got = ask(WM_GETTEXT, all.len(), all.as_mut_ptr() as isize)?;
            let all = String::from_utf16(&all[..got.min(long)]).ok()?;
            let words = words.replace("\r\n", "\n").replace('\n', "\r\n");
            let at = match crate::system::only_place(&all, &words) {
                Ok(at) => at,
                Err(why) => return Some(why),
            };
            let from = all[..at].encode_utf16().count();
            let to = from + words.encode_utf16().count();
            ask(EM_SETSEL, from, to as isize)?;
            ask(EM_SCROLLCARET, 0, 0)?;
            // The answer has room for the lower half of each only.
            let is = ask(EM_GETSEL, 0, 0)?;
            (is & 0xFFFF == from & 0xFFFF && (is >> 16) & 0xFFFF == to & 0xFFFF)
                .then_some(Part::Done)
        }
    }
    fn chosen(text: &IUIAutomationTextPattern) -> Option<String> {
        unsafe {
            let is = text.GetSelection().ok()?.GetElement(0).ok()?;
            Some(same(&is.GetText(4000).ok()?.to_string()))
        }
    }
    /// A text, whatever kind of space and of line end its app has.
    fn same(text: &str) -> String {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        text.replace('\u{a0}', " ")
    }
    /// These words are what is selected in the box in use.
    pub fn selected(words: &str) -> bool {
        (0..8).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(30));
            with(|ui| unsafe {
                let e = ui.GetFocusedElement().ok()?;
                let text: IUIAutomationTextPattern =
                    e.GetCurrentPatternAs(UIA_TextPatternId).ok()?;
                chosen(&text).map(|is| is == same(words))
            })
            .unwrap_or(false)
        })
    }
    /// Asks the window to show these words, which are further down or up in it.
    pub fn bring_text(_: u32, wid: usize, words: &str) -> bool {
        use ::windows::{Win32::System::Variant::VARIANT, core::BSTR};
        with(|ui| unsafe {
            let root = ui.ElementFromHandle(hwnd(wid)).ok()?;
            let of = |id, v: VARIANT| ui.CreatePropertyCondition(id, &v).ok();
            let kind = VARIANT::from(UIA_TextControlTypeId.0);
            let both = ui
                .CreateAndCondition(
                    &of(UIA_NamePropertyId, VARIANT::from(BSTR::from(words)))?,
                    &of(UIA_ControlTypePropertyId, kind)?,
                )
                .ok()?;
            let all = root.FindAll(TreeScope_Descendants, &both).ok()?;
            if all.Length().ok()? != 1 {
                return None;
            }
            let one = all.GetElement(0).ok()?;
            one.GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(UIA_ScrollItemPatternId)
                .and_then(|p| p.ScrollIntoView())
                .ok()
        })
        .is_some()
    }
    /// What is written at a point of the screen.
    pub fn text_at(_: u32, x: i64, y: i64) -> Option<String> {
        let at = POINT {
            x: x as i32,
            y: y as i32,
        };
        with(|ui| unsafe {
            Some(
                ui.ElementFromPoint(at)
                    .ok()?
                    .CurrentName()
                    .ok()?
                    .to_string(),
            )
        })
    }
    /// A page that is covered goes on, and its browser no longer tells what changes on it. A request
    /// to the page itself makes it catch up: show what is showing already.
    pub fn wake(wid: usize) {
        with(|ui| unsafe {
            let root = ui.ElementFromHandle(hwnd(wid)).ok()?;
            let mut done = false;
            walk(
                &ui.ControlViewWalker().ok()?,
                &root,
                0,
                &mut 800,
                &mut |e, kind, _| {
                    let page = kind == UIA_DocumentControlTypeId;
                    if !done && page {
                        done = true;
                        let _ = e
                            .GetCurrentPatternAs::<IUIAutomationScrollItemPattern>(
                                UIA_ScrollItemPatternId,
                            )
                            .and_then(|p| p.ScrollIntoView());
                    }
                    !done && !page
                },
            );
            Some(())
        });
    }
    /// The address of the page that is shown. Whether it is loaded, no browser tells here.
    pub fn page(_: u32, wid: usize) -> Option<(String, bool)> {
        with(|ui| unsafe {
            let root = ui.ElementFromHandle(hwnd(wid)).ok()?;
            let mut at = None;
            walk(
                &ui.ControlViewWalker().ok()?,
                &root,
                0,
                &mut 800,
                &mut |e, kind, _| {
                    if at.is_none() && kind == UIA_DocumentControlTypeId {
                        at = e
                            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                            .and_then(|v| v.CurrentValue())
                            .ok()
                            .map(|v| v.to_string());
                    }
                    at.is_none() && kind != UIA_DocumentControlTypeId
                },
            );
            at
        })
        .map(|at| (at, true))
    }
}

/// Chrome, Edge and the apps made with them put a window to sleep that others cover: the first
/// press in it goes nowhere, and what is read there is old. While the taskbar shows its previews
/// they keep all their windows awake, and they know that from a message about a window with this
/// class. So Zoop sends the same one about a window of its own that is never shown, and the
/// opposite when no agent needs it any more. Nothing of the user's changes.
pub mod awake {
    use ::windows::Win32::{
        Foundation::HWND,
        UI::{Accessibility::NotifyWinEvent, WindowsAndMessaging::*},
    };
    use ::windows::core::w;
    use std::sync::{Mutex, OnceLock, mpsc};
    use std::time::{Duration, Instant};

    /// When an agent needed it last. None while they may sleep.
    static NEEDED: Mutex<Option<Instant>> = Mutex::new(None);

    unsafe extern "system" fn plain(
        w: HWND,
        message: u32,
        a: ::windows::Win32::Foundation::WPARAM,
        b: ::windows::Win32::Foundation::LPARAM,
    ) -> ::windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(w, message, a, b) }
    }
    /// The window, made once. It lives as long as the thread that made it.
    fn window() -> Option<HWND> {
        static WINDOW: OnceLock<usize> = OnceLock::new();
        let made = WINDOW.get_or_init(|| {
            let (tell, told) = mpsc::channel();
            std::thread::spawn(move || unsafe {
                let class = WNDCLASSW {
                    lpfnWndProc: Some(plain),
                    lpszClassName: w!("TaskListThumbnailWnd"),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let made = CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    class.lpszClassName,
                    w!(""),
                    WS_POPUP,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                );
                let _ = tell.send(made.map_or(0, |w| w.0 as usize));
                let mut message = MSG::default();
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    DispatchMessageW(&message);
                }
            });
            told.recv_timeout(Duration::from_secs(2)).unwrap_or(0)
        });
        (*made != 0).then_some(HWND(*made as *mut _))
    }
    fn say(event: u32) {
        if let Some(w) = window() {
            unsafe { NotifyWinEvent(event, w, OBJID_WINDOW.0, CHILDID_SELF as i32) };
        }
    }
    /// Before a browser opens a page. True when they could sleep until now.
    pub fn all() -> bool {
        // Every time: when the real previews close, that ends it.
        say(EVENT_OBJECT_SHOW);
        NEEDED.lock().unwrap().replace(Instant::now()).is_none()
    }
    /// Before a step in this window. True when it could sleep until now, and needs a moment.
    pub fn window_needed(wid: usize) -> bool {
        let mut class = [0u16; 32];
        let w = HWND(wid as *mut _);
        let n = unsafe { GetClassNameW(w, &mut class) }.max(0) as usize;
        let name = String::from_utf16_lossy(&class[..n]);
        name.starts_with("Chrome_WidgetWin_") && unsafe { GetForegroundWindow() } != w && all()
    }
    /// Lets them sleep again when no agent needed them for this long.
    pub fn rest(after: Duration) {
        let mut needed = NEEDED.lock().unwrap();
        if needed.is_some_and(|at| at.elapsed() >= after) {
            *needed = None;
            say(EVENT_OBJECT_HIDE);
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "needs a new sheet in Excel, the number of its window in ZOOP_WINDOW"]
fn excel_keeps_what_it_is_given() -> Result<()> {
    let wid = std::env::var("ZOOP_WINDOW")?.parse()?;
    let table = "Book\tPrice\nTent, small\t45.17\nStove\t36.94\nTotal\t=SUM(B2:B3)";
    let all: Vec<_> = crate::rows::grid((1, 1, 1), table, 1000)?
        .into_iter()
        .map(|(at, text)| (crate::rows::cell_name(at), text.to_owned()))
        .collect();
    let sheet = ["Sheet Sheet1".to_owned()];
    ensure!(excel_fill(wid, &sheet, &all, Some("D1"), &|| true)?);
    let one = |cell: &str, text: &str| [(cell.to_owned(), text.to_owned())];
    // A formula that gives several, one that is emptied again, and one that cannot be.
    excel_fill(wid, &sheet, &one("C1", "=SQRT(B2:B3)"), None, &|| true)?;
    excel_fill(wid, &sheet, &one("A3", ""), None, &|| true)?;
    let no = excel_fill(wid, &sheet, &one("B1", "=SUM("), None, &|| true).unwrap_err();
    println!("{no}");
    ensure!(no.to_string().starts_with("B1 was not filled."));
    let other = ["Sheet Prices".to_owned()];
    let no = excel_fill(wid, &other, &one("A1", "x"), None, &|| true).unwrap_err();
    println!("{no}");
    ensure!(no.to_string().contains("not the one that was read"));
    Ok(())
}
