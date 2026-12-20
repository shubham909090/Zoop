// Dedicated console entry point. No Tauri initialization, renderer or GUI fallback.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value as V, json};
use std::{fs, path::PathBuf};
#[path = "../cli.rs"]
mod cli;
#[path = "../validation.rs"]
mod validation;
const VERSION: &str = env!("CARGO_PKG_VERSION");
fn string(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
mod ipc {
    use super::*;
    pub async fn call(r: V) -> Result<V> {
        zoop_client::call(&zoop_client::discover()?, r).await
    }
}
fn desktop() -> Result<PathBuf> {
    let here = std::env::current_exe()?;
    let parent = here.parent().context("Missing desktop")?;
    #[cfg(unix)]
    let paths = {
        let sibling = parent.join(if cfg!(feature = "distribution") {
            "Pairkite"
        } else {
            "zoop"
        });
        if parent.ends_with("Contents/MacOS") && here.ends_with("zoop-cli") && sibling.is_file() {
            return Ok(sibling);
        }
        [
            PathBuf::from("/Applications"),
            dirs::home_dir().context("Home")?.join("Applications"),
        ]
        .into_iter()
        .flat_map(|base| {
            [
                "Zoop Lab.app/Contents/MacOS/zoop",
                "Pairkite.app/Contents/MacOS/Pairkite",
            ]
            .map(|p| base.join(p))
        })
    };
    #[cfg(windows)]
    let paths = {
        if parent.ends_with("cli") && here.ends_with("zoop.exe") {
            let install = parent.parent().context("Missing desktop")?;
            if install.join("PairkitePoint.exe").is_file() && install.join("zoop.exe").is_file() {
                return Ok(install.join("zoop.exe"));
            }
        }
        [
            ("LOCALAPPDATA", r"Programs\Zoop Lab\zoop.exe"),
            ("LOCALAPPDATA", r"Programs\Zoop\zoop.exe"),
            ("LOCALAPPDATA", r"Programs\windowharbor\Pairkite.exe"),
            ("ProgramFiles", r"Pairkite\Pairkite.exe"),
        ]
        .into_iter()
        .filter_map(|(var, path)| std::env::var_os(var).map(|root| PathBuf::from(root).join(path)))
    };
    let mut installed = paths.filter(|path| path.is_absolute() && path != &here && path.is_file());
    let app = installed.next().context("Install a desktop app first")?;
    ensure!(
        installed.next().is_none(),
        "Multiple installations. Open the intended desktop manually."
    );
    Ok(app)
}
fn start() -> Result<()> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    if args
        .first()
        .is_some_and(|s| s.starts_with("--user-data-dir="))
    {
        ensure!(
            std::path::Path::new(&args[0]["--user-data-dir=".len()..]).is_absolute(),
            "Absolute profile required"
        );
        args.remove(0);
    }
    if args.first().is_some_and(|s| s == "--cli") {
        args.remove(0);
    }
    if args.first().is_some_and(|s| s == "open") {
        ensure!(
            args.len() == 1
                && std::env::var_os("PAIRKITE_PROFILE").is_none()
                && std::env::args().nth(1).as_deref() == Some("open"),
            "Open the selected profile manually"
        );
        let app = desktop()?;
        std::process::Command::new(app).spawn()?;
        return Ok(());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(cli::run(&args))
}
fn main() {
    if let Err(e) = start() {
        // Agents parse stdout as JSON: errors are JSON too, with a stable code.
        let text = format!("{e:#}");
        let message = text.split("\n\n").next().unwrap_or_default().trim();
        let code = message
            .strip_suffix(')')
            .and_then(|m| m.rsplit_once('('))
            .map(|(_, c)| c)
            .filter(|c| c.len() > 2 && c.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
            .unwrap_or("FAILED");
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"ok":false,"error":{"code":code,"message":message}})
            )
            .unwrap_or_default()
        );
        std::process::exit(1)
    }
}
