//! A client owns its configuration. Never edit it directly or replace a legacy entry.
use crate::*;
use std::process::Stdio;
const NAMES: [&str; 3] = ["zoop", "pairkite", "windowharbor"];

fn quote(s: &str) -> String {
    if cfg!(windows) {
        let mut v = String::new();
        for c in s.chars() {
            if matches!(c, '\'' | '‘' | '’' | '‚' | '‛') {
                v.push(c)
            }
            v.push(c)
        }
        format!("'{v}'")
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}
fn client_path(id: &str, home: &Path) -> Option<PathBuf> {
    let mut dirs = vec![home.join(".local/bin"), home.join(".claude/local")];
    #[cfg(unix)]
    dirs.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    if let Some(paths) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&paths))
    }
    let filename = if cfg!(windows) {
        format!("{id}.exe")
    } else {
        id.to_owned()
    };
    dirs.into_iter()
        .filter(|p| p.is_absolute())
        .find_map(|dir| {
            let file = dir.join(&filename).canonicalize().ok()?;
            let m = file.metadata().ok()?;
            if !m.is_file() {
                return None;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if m.permissions().mode() & 0o111 == 0 {
                    return None;
                }
            }
            #[cfg(windows)]
            if !file.extension()?.to_str()?.eq_ignore_ascii_case("exe") {
                return None;
            }
            Some(file)
        })
}
fn location(id: &str, home: &Path) -> Result<PathBuf> {
    let config = match id {
        "claude" => std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.into())
            .join(".claude.json"),
        "codex" => std::env::var_os("CODEX_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".codex"))
            .join("config.toml"),
        _ => bail!("Unknown client"),
    };
    ensure!(config.is_absolute());
    Ok(config)
}
fn registration(path: &Path, id: &str, cmd: &V) -> Result<Option<String>> {
    let meta = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(meta.is_file() && meta.len() <= 4_194_304);
    let raw = fs::read_to_string(path)?;
    let (root, k): (V, &str) = if id == "claude" {
        (serde_json::from_str(&raw)?, "mcpServers")
    } else {
        (toml::from_str(&raw)?, "mcp_servers")
    };
    let Some(table) = root.as_object().context("Invalid configuration")?.get(k) else {
        return Ok(None);
    };
    let map = table.as_object().context("Invalid server list")?;
    let mut found = None;
    for name in NAMES {
        if let Some(entry) = map.get(name) {
            ensure!(
                found.is_none()
                    && entry["command"] == cmd["command"]
                    && entry["args"] == cmd["args"],
                "Existing registration needs review"
            );
            found = Some(name.to_string());
        }
    }
    Ok(found)
}
fn args(id: &str, cmd: &V) -> Vec<String> {
    let mut a = vec!["mcp".into(), "add".into()];
    if id == "claude" {
        a.extend(["--scope".into(), "user".into()])
    }
    a.extend(["zoop".into(), "--".into(), string(&cmd["command"]).into()]);
    a.extend(
        cmd["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| string(v).into()),
    );
    a
}
fn status(id: &str, cmd: &V) -> Result<V> {
    let home = dirs::home_dir().context("No home")?;
    let file = location(id, &home)?;
    let program = client_path(id, &home);
    let existing = registration(&file, id, cmd);
    let temp = profile()?.components().any(|v| {
        v.as_os_str()
            .to_string_lossy()
            .to_lowercase()
            .starts_with("pk-trial-")
    });
    let (state, reason) = match &existing {
        Ok(Some(_)) => ("registered", ""),
        Err(_) => ("unknown", "Review existing or unreadable settings first."),
        Ok(None) if temp => (
            "not-registered",
            "Use Copy for agent for this temporary profile.",
        ),
        Ok(None) if program.is_none() => ("not-registered", "Client executable not found."),
        Ok(None) => ("not-registered", ""),
    };
    let name = existing
        .as_ref()
        .ok()
        .and_then(|v| v.as_deref())
        .unwrap_or("zoop");
    let scope = if id == "claude" { "--scope user " } else { "" };
    let manual = args(id, cmd)
        .iter()
        .map(|a| quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    Ok(json!({
        "id": id, "name": if id=="claude" {"Claude Code"} else {"Codex"},
        "scope": file,"configPath": file,"cliPath": program,"registration":state,
        "reason":reason,"canRegister": state=="not-registered" && reason.is_empty(),
        "manualCommand":format!("{id} {manual}"),"removeCommand":format!("{id} mcp remove {scope}{name}")
    }))
}
pub fn home() -> Result<V> {
    let cmd = command()?;
    let raw = format!(
        "{}{} {}",
        if cfg!(windows) { "& " } else { "" },
        quote(string(&cmd["command"])),
        quote(string(&cmd["args"][0]))
    );
    let prompt = format!(
        "Use this Zoop profile. Read the guide, then report only connection and permissions. Wait for my task.\n{raw} --cli guide\n{raw} --cli session"
    );
    // For any other AI app: the small console client, set to use this computer.
    let standard = dirs::config_dir()
        .context("Profile unavailable")?
        .join("Zoop Lab");
    let exe = cli::installed_app()?;
    let client = exe
        .parent()
        .context("No app folder")?
        .join(if cfg!(windows) {
            "cli/zoop.exe"
        } else {
            "zoop-cli"
        });
    Ok(json!({
        "localSnippet":serde_json::to_string_pretty(&json!({"mcpServers":{"zoop":{"command":client,"args":local_args(string(&cmd["args"][0]), &standard)}}}))?,
        "clients":[status("claude",&cmd)?,status("codex",&cmd)?],
        "agentPrompt":prompt, "t3Prompt":prompt, "rawCommand":format!("{raw} --mcp"),
        "jsonSnippet":serde_json::to_string_pretty(&json!({"mcpServers":{"zoop":cmd}}))?
    }))
}
/// The usual profile is found by itself. Any other one has to be named.
fn local_args(profile: &str, standard: &Path) -> Vec<String> {
    let mut args = vec!["mcp".to_owned(), "local".into()];
    if profile != format!("--user-data-dir={}", standard.display()) {
        args.insert(0, profile.to_owned());
    }
    args
}
#[test]
fn a_chosen_profile_stays_in_the_copied_settings() {
    let standard = Path::new("/home/x/Zoop Lab");
    assert_eq!(
        local_args("--user-data-dir=/home/x/Zoop Lab", standard),
        ["mcp", "local"]
    );
    assert_eq!(
        local_args("--user-data-dir=/tmp/a", standard)[0],
        "--user-data-dir=/tmp/a"
    );
}
fn confirm(detail: String) -> bool {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn zoop_confirm(text: *const std::ffi::c_char) -> i32;
        }
        std::ffi::CString::new(detail).is_ok_and(|s| unsafe { zoop_confirm(s.as_ptr()) == 1 })
    }
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(h: isize, text: *const u16, title: *const u16, flags: u32) -> i32;
        }
        let msg: Vec<_> = detail.encode_utf16().chain([0]).collect();
        let title: Vec<_> = "Add Zoop to your agent?"
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe { MessageBoxW(0, msg.as_ptr(), title.as_ptr(), 0x124) == 6 }
    }
}
pub async fn register(app: &App, id: &str) -> Result<V> {
    static BUSY: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _busy = BUSY.try_lock().context("Setup already active")?;
    let cmd = command()?;
    let before = status(id, &cmd)?;
    ensure!(before["canRegister"] == true);
    let program = string(&before["cliPath"]);
    for value in [
        program,
        string(&before["manualCommand"]),
        string(&before["configPath"]),
    ] {
        ensure!(!value.chars().any(char::is_control), "Unsafe file name");
    }
    let detail = format!(
        "Run this program once to add zoop?\n\n{}\n{}\n\nSettings file\n{}",
        program,
        string(&before["manualCommand"]),
        string(&before["configPath"])
    );
    ensure!(!regex::Regex::new(r"[\p{Cf}\p{Zl}\p{Zp}]")?.is_match(&detail));
    let (tx, rx) = oneshot::channel();
    app.run_on_main_thread(move || {
        let _ = tx.send(confirm(detail));
    })?;
    if !rx.await? {
        return Ok(json!({"outcome":"cancelled","status":before}));
    }
    ensure!(
        status(id, &cmd)? == before,
        "Setup changed. Review it again."
    );
    let mut child = tokio::process::Command::new(program);
    child
        .args(args(id, &cmd))
        .current_dir(dirs::home_dir().context("Missing home")?)
        .env_clear()
        .envs(engine::environment())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    for key in ["CODEX_HOME", "CLAUDE_CONFIG_DIR"] {
        if let Some(v) = std::env::var_os(key) {
            child.env(key, v);
        }
    }
    #[cfg(windows)]
    child.creation_flags(0x08000000);
    let mut process = {
        let state = app.state::<State>();
        let c = state.lock().unwrap();
        ensure!(c.s.role == Role::Idle, "Finish the session first");
        child.spawn()?
    };
    let result = tokio::time::timeout(Duration::from_secs(30), process.wait()).await;
    if result.is_err() {
        let _ = process.kill().await;
    }
    let after = status(id, &cmd)?;
    Ok(
        if matches!(result,Ok(Ok(s)) if s.success()) && after["registration"] == "registered" {
            json!({"outcome":"added","status":after})
        } else {
            json!({"outcome":"failed","message":"Registration could not be confirmed. Check the client settings.","status":after})
        },
    )
}
#[test]
fn config_guard() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("settings");
    let cmd = json!({"command":"/Zoop Lab","args":["--mcp"]});
    assert!(registration(&path, "claude", &cmd)?.is_none());
    for name in NAMES {
        fs::write(&path, json!({"mcpServers":{(name):cmd}}).to_string())?;
        assert_eq!(registration(&path, "claude", &cmd)?.as_deref(), Some(name));
        fs::write(
            &path,
            format!("[mcp_servers.{name}]\ncommand = '/Zoop Lab'\nargs = ['--mcp']"),
        )?;
        assert_eq!(registration(&path, "codex", &cmd)?.as_deref(), Some(name));
        assert!(registration(&path, "codex", &json!({ "command":"other" })).is_err());
    }
    fs::write(&path, "[malformed")?;
    assert!(registration(&path, "codex", &cmd).is_err());
    assert!(registration(&path, "claude", &cmd).is_err());
    assert!(location("shell", root.path()).is_err());
    assert_eq!(args("claude", &cmd)[2..5], ["--scope", "user", "zoop"]);
    Ok(())
}
