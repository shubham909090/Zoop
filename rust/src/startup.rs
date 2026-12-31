//! A computer that others may use has to be there: Zoop starts when its user logs in, stays when
//! its window is closed, and can keep the computer awake. All of it is the choice of the person.
use crate::*;

fn wanted(key: &str) -> bool {
    preferences()[key] == true
}
fn want(key: &str, on: bool) -> Result<()> {
    let mut prefs = preferences();
    if !prefs.is_object() {
        prefs = json!({"sounds":true,"remember":true});
    }
    prefs[key] = json!(on);
    ipc::save(&profile()?.join("preferences.json"), &prefs)
}
/// Does Zoop start when the user logs in?
pub fn on() -> bool {
    wanted("startup")
}
/// Did the person say yes or no to it already?
pub fn asked() -> bool {
    preferences()["startup"].is_boolean()
}
pub fn set(on: bool) -> Result<()> {
    // Only the installed app starts at login, not one that runs beside it for a while.
    if profile()? == usual_profile()? {
        register(on)?;
    }
    want("startup", on)
}
pub fn awake_wanted() -> bool {
    wanted("awake")
}
pub fn set_awake(on: bool) -> Result<()> {
    want("awake", on)?;
    keep_awake(on);
    Ok(())
}
/// What was chosen before holds from the start.
pub fn begin(app: &App) {
    if on() {
        // The app may be in another place by now.
        let _ = set(true);
    }
    if awake_wanted() {
        keep_awake(true);
    }
    if links::open_to_others() || routines::any() {
        stay(app);
    }
    routines::arm(app);
}
/// Closing the window leaves Zoop running. On Windows an icon beside the clock brings it back.
pub fn stay(app: &App) {
    #[cfg(windows)]
    if app.tray_by_id("zoop").is_none() && (links::open_to_others() || routines::any()) {
        let _ = tray(app);
    }
    let _ = app;
}
#[cfg(target_os = "macos")]
const LABEL: &str = "com.pairkite.zoop.start";
#[cfg(target_os = "macos")]
fn register(on: bool) -> Result<()> {
    let dir = dirs::home_dir()
        .context("No home folder")?
        .join("Library/LaunchAgents");
    let file = dir.join(format!("{LABEL}.plist"));
    if !on {
        // It counts from the next login. Zoop itself goes on running.
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        };
    }
    let text = launch_agent(&cli::installed_app()?);
    if fs::read_to_string(&file).is_ok_and(|now| now == text) {
        return Ok(());
    }
    fs::create_dir_all(&dir)?;
    let mut f = tempfile::NamedTempFile::new_in(&dir)?;
    std::io::Write::write_all(&mut f, text.as_bytes())?;
    f.persist(&file)?;
    Ok(())
}
/// Starts Zoop without its window, and again if it ever crashes. An update starts the new version
/// from the old one, which has to be left alone then.
#[cfg(target_os = "macos")]
fn launch_agent(exe: &Path) -> String {
    let exe = exe
        .to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key><string>{LABEL}</string>
	<key>AssociatedBundleIdentifiers</key><string>com.pairkite.zoop.lab</string>
	<key>ProgramArguments</key><array><string>{exe}</string><string>--background</string></array>
	<key>RunAtLoad</key><true/>
	<key>KeepAlive</key><dict><key>Crashed</key><true/></dict>
	<key>AbandonProcessGroup</key><true/>
	<key>ProcessType</key><string>Interactive</string>
</dict>
</plist>
"#
    )
}
#[cfg(windows)]
fn register(on: bool) -> Result<()> {
    use ::windows::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW,
    };
    use ::windows::core::{HSTRING, w};
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, key, w!("Zoop"));
            return Ok(());
        }
        let line = HSTRING::from(format!(
            "\"{}\" --background",
            cli::installed_app()?.display()
        ));
        let wide: Vec<u16> = line.iter().copied().chain([0]).collect();
        let size = (wide.len() * 2) as u32;
        let to = Some(wide.as_ptr().cast());
        RegSetKeyValueW(HKEY_CURRENT_USER, key, w!("Zoop"), REG_SZ.0, to, size)
            .ok()
            .context("Windows did not save this")
    }
}
/// The computer does not go to sleep by itself. Its screen still may.
#[cfg(target_os = "macos")]
fn keep_awake(on: bool) {
    unsafe extern "C" {
        fn zoop_keep_awake(on: i32);
    }
    unsafe { zoop_keep_awake(i32::from(on)) }
}
#[cfg(windows)]
fn keep_awake(on: bool) {
    let _ = ASK.send(Some(on));
}
/// After the last step the screen may go dark again.
const LIT: Duration = Duration::from_secs(180);
/// An agent works here, or somebody at another computer does. Nobody touches the mouse then, so the
/// screen would go dark in the middle of it, and the computer lock itself.
pub fn in_use() {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if cfg!(test) || last.is_some_and(|t| t.elapsed() < LIT / 6) {
        return;
    }
    *last = Some(std::time::Instant::now());
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_keep_lit(seconds: f64);
        }
        unsafe { zoop_keep_lit(LIT.as_secs_f64()) }
    }
    #[cfg(windows)]
    let _ = ASK.send(None);
}
/// Whether the computer has to stay awake, or that it is in use now. Windows remembers it for the
/// thread that asked, so that one has to stay.
#[cfg(windows)]
static ASK: std::sync::LazyLock<std::sync::mpsc::Sender<Option<bool>>> =
    std::sync::LazyLock::new(|| {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetThreadExecutionState(flags: u32) -> u32;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::sync::mpsc::RecvTimeoutError::Disconnected;
            let (mut awake, mut lit) = (false, false);
            loop {
                // It never waits for ever: that costs nothing once an hour.
                let wait = if lit { LIT } else { Duration::from_secs(3600) };
                match rx.recv_timeout(wait) {
                    Ok(Some(on)) => awake = on,
                    Ok(None) => lit = true,
                    Err(Disconnected) => return,
                    Err(_) => lit = false,
                }
                let system = u32::from(awake || lit);
                unsafe { SetThreadExecutionState(0x8000_0000 | system | u32::from(lit) << 1) };
            }
        });
        tx
    });
#[cfg(target_os = "macos")]
#[test]
fn the_login_item_starts_it_hidden() {
    let text = launch_agent(Path::new("/Applications/A & B.app/Contents/MacOS/zoop"));
    assert!(text.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/zoop</string>"));
    assert!(text.contains("<string>--background</string>"));
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.plist");
    fs::write(&file, text).unwrap();
    let ok = std::process::Command::new("/usr/bin/plutil")
        .arg("-lint")
        .arg(&file)
        .output();
    assert!(ok.unwrap().status.success());
}
