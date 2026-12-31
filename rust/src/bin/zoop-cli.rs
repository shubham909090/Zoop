// Dedicated console entry point. No Tauri initialization, renderer or GUI fallback.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value as V, json};
use std::{fs, path::PathBuf};
#[path = "../cli.rs"]
mod cli;
#[path = "../skill.rs"]
mod skill;
#[path = "../validation.rs"]
mod validation;
#[path = "../words.rs"]
mod words;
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
    let app = cli::installed_app()?;
    if app != here {
        return Ok(app);
    }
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
                "Zoop.app/Contents/MacOS/zoop",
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
            ("LOCALAPPDATA", r"Programs\Zoop\zoop.exe"),
            ("LOCALAPPDATA", r"Programs\Zoop Lab\zoop.exe"),
            ("LOCALAPPDATA", r"Programs\windowharbor\Pairkite.exe"),
            ("ProgramFiles", r"Pairkite\Pairkite.exe"),
        ]
        .into_iter()
        .filter_map(|(var, path)| std::env::var_os(var).map(|root| PathBuf::from(root).join(path)))
    };
    let found: Vec<PathBuf> = paths
        .filter(|path| path.is_absolute() && path != &here && path.is_file())
        .collect();
    // Zoop Lab is the same app under its old name (one profile): a leftover copy is not a second install.
    let has_zoop = found
        .iter()
        .any(|p| !p.to_string_lossy().contains("Zoop Lab") && p.to_string_lossy().contains("Zoop"));
    let mut installed = found
        .into_iter()
        .filter(|p| !(has_zoop && p.to_string_lossy().contains("Zoop Lab")));
    let app = installed.next().context("Install a desktop app first")?;
    ensure!(
        installed.next().is_none(),
        "Multiple installations. Open the intended desktop manually."
    );
    Ok(app)
}
fn start() -> Result<()> {
    cli::hand_over()?;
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
        std::process::Command::new(app)
            .env_remove("ELECTRON_RUN_AS_NODE")
            .env_remove("NODE_OPTIONS")
            .spawn()?;
        return Ok(());
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?
        .block_on(cli::run(&args))
}
fn main() {
    if let Err(e) = start() {
        println!("{}", cli::error_json(&e));
        std::process::exit(1)
    }
}
