use crate::*;
use regex::Regex;

// Same rule as src/shared/repairs.ts: no control, format or separator characters except \n and \t.
pub static HIDDEN: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| Regex::new(r"[^\P{C}\n\t]|[\p{Zl}\p{Zp}]").unwrap());
/// An agent-written admin command the owner will read verbatim before approving.
pub fn valid_admin_command(s: &str) -> bool {
    !s.trim().is_empty() && s.encode_utf16().count() <= 4000 && !HIDDEN.is_match(s)
}
/// A plain web address for `launch`. Same rule as src/shared/navigation.ts: no other
/// scheme, no spaces or quotes, no sign-in part (user:password@host).
pub fn web_address(s: &str) -> bool {
    static WEB: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(
            r#"^https?://[A-Za-z0-9.\-\[\]:]+(?:[/?#][!#$%&()*+,\-./0-9:;=?@A-Z_a-z~\[\]]*)?$"#,
        )
        .unwrap()
    });
    s.len() <= 2000 && WEB.is_match(s)
}
/// A page of Windows Settings, like ms-settings:colors. Only its name, nothing that goes with it.
/// Same rule as src/shared/navigation.ts.
#[allow(dead_code)]
pub fn settings_page(s: &str) -> bool {
    let name = s
        .get(..12)
        .filter(|p| p.eq_ignore_ascii_case("ms-settings:"));
    let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    name.is_some() && s.len() <= 72 && s[12..].bytes().all(plain)
}
/// A page of a Mac's System Settings, like x-apple.systempreferences:com.apple.Appearance-Settings.extension.
/// Same rule as src/shared/navigation.ts.
#[allow(dead_code)]
pub fn settings_pane(s: &str) -> bool {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"._-?=&".contains(&b);
    let page = s.strip_prefix("x-apple.systempreferences:");
    page.is_some_and(|p| (1..=160).contains(&p.len()) && p.bytes().all(plain))
}
/// The full path of a folder or file on a Windows computer. Same rule as src/shared/navigation.ts.
pub fn windows_path(s: &str) -> bool {
    let b = s.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    let odd = |c: char| c.is_control() || "<>:\"/|?*".contains(c);
    drive && s.len() <= 1000 && !s[3..].contains(odd)
}
/// A file that is only looked at when it is opened. Anything else can be a program.
pub fn document(path: &str) -> bool {
    const KINDS: [&str; 40] = [
        "txt", "md", "rtf", "pdf", "csv", "tsv", "json", "xml", "log", "yaml", "yml", "ini",
        "html", "htm", "doc", "docx", "odt", "pages", "xls", "xlsx", "ods", "numbers", "ppt",
        "pptx", "odp", "key", "png", "jpg", "jpeg", "gif", "heic", "webp", "bmp", "tiff", "mp3",
        "m4a", "wav", "mp4", "mov", "epub",
    ];
    let file = path.rsplit(['/', '\\']).next().unwrap_or_default();
    let kind = file.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|k| KINDS.contains(&k.as_str()))
}
/// What can have words in it that a user would miss: all but these, by its ending. So also a
/// folder, and a file whose ending was left away.
pub fn written(path: &str) -> bool {
    const NONE: [&str; 23] = [
        "pdf", "epub", "png", "jpg", "jpeg", "gif", "heic", "webp", "bmp", "tif", "tiff", "mp3",
        "m4a", "wav", "mp4", "mov", "avi", "mkv", "zip", "dmg", "pkg", "exe", "msi",
    ];
    let kind = path.rsplit('.').next().unwrap_or_default().to_lowercase();
    !NONE.contains(&kind.as_str())
}
#[test]
fn only_plain_windows_paths() {
    for own in [
        r"C:\P\guests.TXT",
        r"C:\P\guests",
        "/P/Talk.key",
        "/a.zip/P",
    ] {
        assert!(written(own), "{own}");
    }
    assert!(!written("/P/photo.PNG") && !written("/P/old.zip"));
    assert!(document(r"C:\a.b\My list.TXT") && document("/a/b.pdf"));
    for program in [
        "/a.txt/run",
        "setup.exe",
        "a.txt.bat",
        "a.html.lnk",
        "txt",
        "/a/b.command",
    ] {
        assert!(!document(program), "{program}");
    }
    for ok in [r"C:\", r"C:\Users\Ana B\list.txt", r"d:\Ü (1)"] {
        assert!(windows_path(ok), "{ok}");
    }
    for bad in [
        "C:",
        "C:a",
        r"\\server\share",
        r#"C:\a" /x"#,
        r"C:\a.txt:x",
        "/etc",
    ] {
        assert!(!windows_path(bad), "{bad}");
    }
}
#[test]
fn only_plain_settings_pages() {
    for ok in [
        "ms-settings:",
        "ms-settings:colors",
        "MS-Settings:windowsupdate-history",
    ] {
        assert!(settings_page(ok), "{ok}");
    }
    for bad in [
        "ms-settings",
        "ms-settings:a?b=c",
        "ms-settings:a b",
        "ms-store:colors",
        "ms-settingé:x",
    ] {
        assert!(!settings_page(bad), "{bad}");
    }
    let pane = |p: &str| settings_pane(&format!("x-apple.systempreferences:{p}"));
    assert!(pane("com.apple.preference.security?Privacy_ScreenCapture"));
    assert!(pane("com.apple.Appearance-Settings.extension"));
    assert!(!pane("") && !pane("a b") && !pane("a/../b") && !settings_pane("x-apple.other:a"));
}
#[test]
fn only_plain_web_addresses() {
    for ok in ["https://example.com", "http://localhost:3000/a?b=c&d=%20#x"] {
        assert!(web_address(ok), "{ok}");
    }
    for bad in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://user:pw@example.com",
        "https://a.com/ -a Terminal",
        "https://a.com/\"x",
        "example.com",
    ] {
        assert!(!web_address(bad), "{bad}");
    }
}
/// Words that people put around the name of an app.
const AROUND: [&str; 10] = [
    "the",
    "app",
    "application",
    "program",
    "browser",
    "desktop",
    "microsoft",
    "windows",
    "google",
    "apple",
];
/// "Google Chrome browser" is Google Chrome, but "Notepad++" is not Notepad, and "Visual Studio
/// Code" is not Visual Studio.
fn only_adds(wanted: &str, app: &str) -> bool {
    let (asked, own): (Vec<_>, Vec<_>) = (
        wanted.split_whitespace().collect(),
        app.split_whitespace().collect(),
    );
    !own.is_empty()
        && own.iter().all(|w| asked.contains(w))
        && asked.iter().all(|w| own.contains(w) || AROUND.contains(w))
}
/// "cmd" and "powershell" are programs that come with Windows, before any app with that in its name.
#[allow(dead_code)]
pub fn of_windows(name: &str, apps: &[(String, String)]) -> Option<String> {
    let name = name.trim().to_lowercase();
    let its = format!(r"\{}.exe", name.trim_end_matches(".exe"));
    // Its folder System32.
    const SYSTEM: &str = "{1ac14e77-02e7-4e5d-b744-2eb1ae5198b7}";
    if apps.iter().any(|(n, _)| n.to_lowercase() == name) {
        return None;
    }
    let of_it = |(_, id): &&(String, String)| {
        let id = id.to_lowercase();
        id.starts_with(SYSTEM) && id.ends_with(&its)
    };
    apps.iter().find(of_it).map(|(n, _)| n.clone())
}
#[test]
fn cmd_is_the_one_of_windows() {
    const SYSTEM: &str = "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}";
    let apps = [
        ("Git CMD", r"{6D809377}\Git\git-cmd.exe".to_owned()),
        ("Perl (command line)", r"{D65231B0}\cmd.exe".to_owned()),
        ("Command Prompt", format!(r"{SYSTEM}\cmd.exe")),
        ("Notepad", format!(r"{SYSTEM}\notepad.exe")),
    ]
    .map(|(n, id)| (n.to_owned(), id));
    assert_eq!(of_windows("cmd", &apps).as_deref(), Some("Command Prompt"));
    assert_eq!(of_windows("Notepad", &apps), None);
    assert_eq!(of_windows("git", &apps), None);
}
/// The installed app a loose name means: "chrome" is Google Chrome, "vs code" is Visual Studio Code.
#[cfg_attr(windows, allow(dead_code))] // there the app looks names up, not the command line
pub fn pick(name: &str, apps: &[String]) -> Result<String> {
    let wanted = name
        .trim()
        .trim_end_matches(".app")
        .to_lowercase()
        .replace("vscode", "visual studio code")
        .replace("vs code", "visual studio code");
    if let Some(a) = apps.iter().find(|a| a.to_lowercase() == wanted) {
        return Ok(a.clone());
    }
    let near: Vec<&String> = apps
        .iter()
        .filter(|a| {
            let a = a.to_lowercase();
            a.contains(&wanted) || only_adds(&wanted, &a)
        })
        .collect();
    let bare: Vec<_> = wanted
        .split_whitespace()
        .filter(|w| !AROUND.contains(w))
        .collect();
    let bare = bare.join(" ");
    match near.as_slice() {
        [one] => Ok((*one).clone()),
        [] if !bare.is_empty() && bare != wanted => {
            pick(&bare, apps).with_context(|| format!("Looked for \"{name}\""))
        }
        [] => bail!(
            "No app named \"{name}\" is installed. Installed apps: {}",
            apps.join(", ")
        ),
        many => bail!(
            "Several apps match \"{name}\": {}. Use the full name.",
            many.iter()
                .map(|a| a.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}
/// Whether this window is of the app with this name. Windows only tells the program ("Code.exe"),
/// but there a title ends with the app: "main.rs - Visual Studio Code".
pub fn is_app(w: &V, name: &str) -> bool {
    let plain = |s: &str| {
        let s = s.to_lowercase().replace('\u{200b}', "");
        let s = s.trim().trim_end_matches(".exe").trim_end_matches(".app");
        s.replace(['–', '—'], "-").trim().to_owned()
    };
    let (app, name) = (plain(string(&w["app"])), plain(name));
    // A folder can have any name, also that of an app.
    if app == name || (app == "explorer" && name == "file explorer") {
        return true;
    }
    string(&w["app"]).to_lowercase().ends_with(".exe")
        && app != "explorer"
        && plain(string(&w["title"])).rsplit(" - ").next() == Some(&name)
}
#[test]
fn a_window_tells_its_app() {
    let w = |app: &str, title: &str| json!({"app":app,"title":title});
    for (app, title, name) in [
        ("Notes", "Shopping", "notes"),
        (
            "Code.exe",
            "main.rs - zoop - Visual Studio Code",
            "Visual Studio Code",
        ),
        (
            "msedge.exe",
            "News - Profile 1 - Microsoft\u{200b} Edge",
            "Microsoft Edge",
        ),
        ("ApplicationFrameHost.exe", "Calculator", "calculator"),
        ("SystemSettings.exe", "Settings", "Settings"),
        ("explorer.exe", "Home", "File Explorer"),
        ("firefox.exe", "News — Mozilla Firefox", "Mozilla Firefox"),
    ] {
        assert!(is_app(&w(app, title), name), "{name}");
    }
    for (app, title, name) in [
        ("chrome.exe", "Settings - Google Chrome", "Settings"),
        ("explorer.exe", "Settings", "Settings"),
        ("Safari", "Notes", "Notes"),
        ("notepad.exe", "Word - Notepad", "Word"),
    ] {
        assert!(!is_app(&w(app, title), name), "{title}");
    }
}
pub fn quit_shortcut(key: &str) -> bool {
    key.ends_with("+q") && key.split('+').any(|part| part == "cmd")
}
pub fn valid_key(key: &str) -> bool {
    static KEY: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"^(?:(?:ctrl|cmd|alt|shift|option)\+){0,3}(?:[a-z0-9\[\],./;'=`\\-]|f(?:[1-9]|1[0-2])|return|escape|tab|space|backspace|delete|up|down|left|right|home|end|pageup|pagedown)$").unwrap()
    });
    !quit_shortcut(key) && KEY.is_match(key)
}
/// Text typed into the keyboard focus: one printable line, bounded. Return and
/// Tab stay explicit key presses so typing never submits by surprise.
pub fn valid_text(t: &str) -> bool {
    !t.is_empty()
        && t.encode_utf16().count() <= 2000
        && !t.chars().any(char::is_control)
        && !HIDDEN.is_match(t)
}
pub fn valid_control(v: &V) -> bool {
    match string(&v["action"]) {
        "select" => v["option"].as_str().is_some_and(|s| {
            !s.trim().is_empty()
                && !s.starts_with('-')
                && s.encode_utf16().count() <= 256
                && !regex::Regex::new(r"[\p{Cc}\p{Cf}]").unwrap().is_match(s)
        }),
        "toggle" | "check" | "uncheck" | "expand" | "collapse" | "focus" => {
            v.get("option").is_none()
        }
        _ => false,
    }
}
pub fn validate_batch(r: &V) -> Result<&Vec<V>> {
    let a = r["steps"].as_array().context("Missing steps")?;
    ensure!((1..=12).contains(&a.len()) && r.to_string().len() <= 32768);
    for (i, s) in a.iter().enumerate() {
        ensure!(s.get("force").is_none(), "Force is not supported");
        let id = valid_id(string(&s["windowId"]));
        let reference = string(&s["ref"]);
        let valid_ref = reference
            .strip_prefix('@')
            .and_then(|v| v.rsplit_once(":e"))
            .is_some_and(|(sid, n)| {
                (3..=64).contains(&sid.len())
                    && sid
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    && (1..=7).contains(&n.len())
                    && n.bytes().all(|b| b.is_ascii_digit())
            });
        let final_read = i + 1 == a.len();
        ensure!(
            match string(&s["op"]) {
                "control" => valid_ref && valid_control(s),
                "click" | "rightClick" => valid_ref,
                "setValue" =>
                    valid_ref
                        && s["text"]
                            .as_str()
                            .is_some_and(|v| v.len() <= 131072 && !v.contains('\0')),
                "scroll" =>
                    valid_ref
                        && matches!(string(&s["direction"]), "up" | "down" | "left" | "right")
                        && (1..=30).contains(&s["amount"].as_u64().unwrap_or(0)),
                "window" => id && matches!(string(&s["action"]), "focus" | "restore" | "minimize"),
                "press" => {
                    id && match s["text"].as_str() {
                        Some(t) => valid_text(t) && s.get("key").is_none(),
                        None => valid_key(string(&s["key"])),
                    }
                }
                "snapshot" =>
                    id && final_read
                        && s.get("query").is_none_or(|q| q
                            .as_str()
                            .is_some_and(|v| !v.is_empty() && v.chars().count() <= 200)),
                "windows" => final_read,
                _ => false,
            },
            "Invalid batch step {}",
            i + 1
        );
    }
    if let Some(v) = r.get("waitFor") {
        ensure!(
            a.last().unwrap()["op"] == "snapshot"
                && a.last().unwrap().get("query").is_none()
                && a.last().unwrap()["deep"] != true
                && !string(v).trim().is_empty()
                && string(v).len() <= 200
        )
    }
    Ok(a)
}
pub fn valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

pub fn flow_steps(r: &V) -> Result<&Vec<V>> {
    let a = r["steps"].as_array().context("Missing steps")?;
    ensure!((1..=12).contains(&a.len()) && r["steps"].to_string().encode_utf16().count() <= 32768);
    let label = |v: &V| {
        v.as_str()
            .is_some_and(|s| !s.trim().is_empty() && s.encode_utf16().count() <= 256)
    };
    for s in a {
        let op = string(&s["op"]);
        ensure!(
            matches!(op, "click" | "setValue" | "press" | "waitFor")
                && (label(&s["windowId"]) || label(&s["app"])),
            "Invalid flow scope"
        );
        let locator = label(&s["name"]) || label(&s["text"]);
        ensure!(!(label(&s["name"]) && label(&s["text"])));
        ensure!(match op {
            "press" => valid_key(string(&s["key"])),
            "waitFor" => locator || s.get("role").is_none(),
            "setValue" => locator && s["value"].is_string(),
            _ => locator,
        });
        for (key, v) in s.as_object().context("Missing step")? {
            ensure!(
                match key.as_str() {
                    "op" | "windowId" | "title" | "app" => label(v),
                    "role" | "name" | "text" => op != "press" && label(v),
                    "key" => op == "press",
                    "value" => op == "setValue" && string(v).encode_utf16().count() <= 4096,
                    "timeoutMs" => v.as_u64().is_some_and(|n| n <= 3000),
                    "gone" => op == "waitFor" && v.is_boolean(),
                    // Mac app menus: the item is found by name in the menu bar.
                    "menu" => op == "click" && locator && v.is_boolean(),
                    "expect" =>
                        v.as_object()
                            .is_some_and(|o| o.iter().all(|(k, x)| match k.as_str() {
                                "value" => locator && x.is_string() && (x == "" || label(x)),
                                "app" | "title" => label(x),
                                _ => false,
                            })),
                    _ => false,
                },
                "Invalid flow field"
            );
        }
    }
    Ok(a)
}
/// They tell of what is on a sheet, a page or a slide only when they are asked to.
pub fn canvas(app: &str) -> bool {
    cfg!(target_os = "macos") && matches!(app, "Numbers" | "Pages" | "Keynote")
}
/// Excel on Windows. Its cells take text only through its own objects, see `office::excel_fill`.
pub fn excel(app: &str) -> bool {
    cfg!(windows) && app.eq_ignore_ascii_case("excel.exe")
}
/// Word on Windows. In a table of it a tab goes on to the next cell, see `office::word_tabs`.
pub fn word(app: &str) -> bool {
    app.eq_ignore_ascii_case("winword.exe")
}
/// They have a ribbon of buttons over what they show.
pub fn office(app: &str) -> bool {
    ["excel.exe", "winword.exe", "powerpnt.exe"].contains(&app.to_lowercase().as_str())
}
/// Its cells are filled by their names, a whole table at once.
pub fn sheet(app: &str) -> bool {
    canvas(app) || excel(app)
}
/// Its window is a web page with the browser's own buttons around it.
pub fn browser(app: &str) -> bool {
    matches!(
        app.to_lowercase().trim_end_matches(".exe"),
        "google chrome"
            | "chrome"
            | "microsoft edge"
            | "msedge"
            | "chromium"
            | "safari"
            | "brave"
            | "brave browser"
            | "firefox"
            | "opera"
            | "vivaldi"
            | "arc"
    )
}
#[test]
fn only_the_app_that_was_asked_for() {
    let apps = ["Notepad", "Visual Studio", "Google Chrome"].map(String::from);
    assert_eq!(pick("the Chrome browser", &apps).unwrap(), apps[2]);
    assert_eq!(pick("the Google Chrome app", &apps).unwrap(), apps[2]);
    assert_eq!(pick("Windows Notepad", &apps).unwrap(), apps[0]);
    for other in ["Notepad++", "Visual Studio Code", "the app"] {
        assert!(pick(other, &apps).is_err(), "{other}");
    }
}

/// A window with this title shows this file, and not another one with a similar name: the title
/// begins with its name, whole or without its ending.
pub fn shows_file(title: &str, file: &str) -> bool {
    let title = title.trim_start_matches('*').to_lowercase();
    let file = file.to_lowercase();
    let stem = file.rsplit_once('.').map_or(&*file, |(stem, _)| stem);
    let ends = |rest: &str| {
        rest.is_empty()
            || [" - ", " — ", " – ", " ("]
                .iter()
                .any(|s| rest.starts_with(s))
    };
    [&*file, stem]
        .iter()
        .any(|n| title.strip_prefix(n).is_some_and(ends))
}
#[test]
fn a_window_shows_the_very_file() {
    for title in [
        "plan.txt",
        "plan",
        "Plan.txt - Notepad",
        "*plan - Notepad",
        "plan.txt — Edited",
    ] {
        assert!(shows_file(title, "plan.txt"), "{title}");
    }
    for title in ["plan.html", "planet", "My plan", "plan b", "plan.txt.bak"] {
        assert!(!shows_file(title, "plan.txt"), "{title}");
    }
}
