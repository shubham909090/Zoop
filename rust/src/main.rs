#![cfg_attr(windows, windows_subsystem = "windows")]
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde_json::{Value as V, json};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};
use tauri::{AppHandle as App, Emitter, Manager};
use tokio::sync::oneshot;
mod audio;
mod auth;
mod capture;
mod cli;
mod devices;
#[cfg(windows)]
mod dropdown;
mod engine;
mod files;
mod follow;
mod hand;
mod history;
mod ipc;
mod links;
mod live;
mod migration;
mod movie;
#[cfg(windows)]
mod office;
mod parcel;
mod recording;
mod relay;
mod repair;
mod routines;
mod rows;
mod setup;
mod shell;
mod skill;
mod startup;
mod system;
mod tidy;
mod update;
mod updater;
mod upgrade;
mod validation;
mod web;
#[cfg(windows)]
mod windows;
mod words;

const VERSION: &str = env!("CARGO_PKG_VERSION");
fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn string(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
#[cfg(test)]
thread_local! {static TEST_HOME:tempfile::TempDir=tempfile::tempdir().unwrap();}
/// Shows the main window. On a Mac it also returns the Dock icon.
/// Asks macOS the first time. After a refusal only Settings can turn it on, so open that pane.
#[cfg(target_os = "macos")]
async fn request_mic() -> Result<bool> {
    unsafe extern "C" {
        fn zoop_request_microphone() -> i32;
    }
    let granted = tokio::task::spawn_blocking(|| unsafe { zoop_request_microphone() }).await? == 1;
    if !granted {
        std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
            .spawn()?;
    }
    Ok(granted)
}
/// Shows macOS's own prompt the first time, otherwise opens the Screen Recording pane.
#[cfg(target_os = "macos")]
fn request_screen() -> Result<()> {
    unsafe extern "C" {
        fn CGRequestScreenCaptureAccess() -> bool;
    }
    if !unsafe { CGRequestScreenCaptureAccess() } {
        std::process::Command::new("/usr/bin/open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
            .spawn()?;
    }
    Ok(())
}
fn show_main(app: &App) -> Result<()> {
    #[cfg(target_os = "macos")]
    let _ = app.set_activation_policy(tauri::ActivationPolicy::Regular);
    if app.get_webview_window("main").is_none() {
        // Not from here: Windows cannot make a view while it handles a click.
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = views(&app).await;
            if app.get_webview_window("main").is_some() {
                let _ = show_main(&app);
            }
        });
        return Ok(());
    }
    let w = app.get_webview_window("main").context("Missing UI")?;
    w.show()?;
    w.unminimize()?;
    w.set_focus()?;
    Ok(())
}
/// The window and the session bar cost four times the memory of Zoop itself. They load when Zoop
/// starts, go when nobody has needed them for a while, and come back here.
async fn views(app: &App) -> Result<()> {
    let state = app.state::<State>();
    let loaded = || {
        let mut c = state.lock().unwrap();
        c.used = std::time::Instant::now();
        c.ready && c.banner_ready
    };
    for _ in 0..200 {
        if loaded() {
            return Ok(());
        }
        for conf in &app.config().app.windows {
            if app.get_webview_window(&conf.label).is_none() {
                let made = tauri::WebviewWindowBuilder::from_config(app, conf)?.build();
                // Two requests at once: the other one made it.
                if made.is_err() && app.get_webview_window(&conf.label).is_none() {
                    made?;
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bail!("Zoop's window did not load. Quit Zoop and open it again.")
}
/// Where the program is that reads and uses the apps.
fn engine_binary() -> PathBuf {
    let name = if cfg!(windows) {
        "agent-desktop-win32-x64.exe"
    } else {
        "agent-desktop-darwin-arm64"
    };
    std::env::current_exe()
        .unwrap_or_default()
        .with_file_name(name)
}
/// Nobody looks at Zoop, shares a screen or is connected, and no agent asked for anything lately.
fn rest(app: &App) {
    let shown = |w: &tauri::WebviewWindow| {
        w.is_visible().unwrap_or(true) || w.is_minimized().unwrap_or(true)
    };
    let all: Vec<_> = ["main", "banner"]
        .iter()
        .filter_map(|l| app.get_webview_window(l))
        .collect();
    let looked = all.iter().any(shown);
    let state = app.state::<State>();
    let mut c = state.lock().unwrap();
    if looked {
        c.used = std::time::Instant::now();
    }
    let quiet = c.s.role == Role::Idle || c.s.role == Role::Local && c.s.quiet;
    if all.is_empty()
        || !quiet
        || !c.ready
        || c.used.elapsed() < REST
        || c.capture.ready
        || !c.capture.layout.is_null()
        || !c.pending.is_empty()
        || !c.s.running.is_empty()
        || c.picking_folder
    {
        return;
    }
    (c.ready, c.banner_ready) = (false, false);
    drop(c);
    for w in all {
        let _ = w.destroy();
    }
}
const REST: Duration = Duration::from_secs(600);
/// Windows has no Dock: a background start keeps a tray icon to reopen or quit Zoop.
#[cfg(windows)]
fn tray(app: &App) -> Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let open = MenuItem::with_id(app, "open", "Open Zoop", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Zoop", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    let mut tray = TrayIconBuilder::with_id("zoop")
        .tooltip("Zoop")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "open" => {
                let _ = show_main(app);
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                let _ = show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}
/// Hides the main window and, on a Mac, the Dock icon. Zoop keeps running for local agents.
fn hide_main(app: &App) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    live::dock(app);
}
fn preferences() -> V {
    profile()
        .and_then(|p| ipc::private(&p.join("preferences.json")))
        .ok()
        .and_then(|v| serde_json::from_slice::<V>(&v).ok())
        .unwrap_or_default()
}
/// The owner chose "Always allow" for agents on this computer. Checked on every local start.
fn local_trusted() -> bool {
    preferences()["localTrust"] == true
}
fn set_local_trust(on: bool) -> Result<()> {
    let mut prefs = preferences();
    if !prefs.is_object() {
        prefs = json!({"sounds":true,"remember":true});
    }
    prefs["localTrust"] = json!(on);
    ipc::save(&profile()?.join("preferences.json"), &prefs)
}
fn profile() -> Result<PathBuf> {
    #[cfg(test)]
    if cfg!(test) {
        return Ok(TEST_HOME.with(|t| t.path().to_owned()));
    }

    if let Some(p) = std::env::args()
        .skip(1)
        .take(1)
        .find_map(|s| s.strip_prefix("--user-data-dir=").map(PathBuf::from))
        .or_else(|| std::env::var_os("PAIRKITE_PROFILE").map(PathBuf::from))
    {
        ensure!(p.is_absolute(), "Absolute profile required");
        return Ok(p);
    }
    usual_profile()
}
/// The profile of the installed app. Another one is named on the command line.
fn usual_profile() -> Result<PathBuf> {
    Ok(dirs::config_dir()
        .context("Profile unavailable")?
        .join(if cfg!(feature = "distribution") {
            "Zoop"
        } else {
            "Zoop Lab"
        }))
}
fn emit(app: &App, channel: &str, data: V) {
    let _ = app.emit_to("main", "zoop", json!({"channel":channel,"data":data}));
}
fn peer_name(input: &str, fallback: &str) -> String {
    let forbidden = regex::Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").unwrap();
    let normalized = input.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = forbidden.replace_all(&normalized, "");
    let short: String = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(60)
        .collect();
    if short.trim().is_empty() {
        fallback.to_owned()
    } else {
        short.trim().to_owned()
    }
}
fn grants(v: &V) -> V {
    let mut g = json!({"view":v["view"]==true||v["interact"]==true,"interact":v["interact"]==true,"terminal":v["terminal"]==true});
    if v["files"] == true {
        g["files"] = json!(true)
    }
    if g["terminal"] == true && v["terminalSession"] == true {
        g["terminalSession"] = json!(true)
    }
    g
}
#[derive(PartialEq, Debug, Clone, Copy, Default)]
enum Role {
    #[default]
    Idle,
    Asking,
    Inviting,
    Joining,
    Host,
    Helper,
    Local,
}
#[derive(Default)]
struct Session {
    repair_status: V,
    /// A handoff acknowledged after the 4 s wait can still reach the owner's panel, open for 2 minutes.
    repair_late_until: Option<std::time::Instant>,
    test_site: Option<String>,
    parcel: Option<parcel::Part>,
    uploads: Arc<Mutex<files::Uploads>>,
    gate: files::Gate,
    fallback: Arc<Mutex<engine::PhotoGuard>>,
    project: Option<PathBuf>,
    saved: V,
    role: Role,
    name: String,
    grants: V,
    owner: bool,
    paused: bool,
    turn: V,
    screen: V,
    stage: V,
    expires: u64,
    invite: Option<auth::Invite>,
    dial: Option<relay::Dial>,
    collapsed: bool,
    /// An "Always allow" local session: no bar, no pause on owner input, no window.
    quiet: bool,
    /// Agents of this computer may use it too. Else only linked computers do, each as allowed.
    own: bool,
    /// The other computer of a help session, when it proved which one it is.
    link: V,
    /// The owner turned Share screens off during this local session.
    screen_stopped: bool,
    running: std::collections::BTreeMap<u64, &'static str>,
}
impl Session {
    fn active(&self) -> bool {
        matches!(self.role, Role::Local | Role::Host | Role::Helper)
    }
    fn authorize(&self, role: Role, op: &str) -> Result<()> {
        ensure!(
            system::safe()
                && self.active()
                && self.role == role
                && !self.owner
                && !self.paused
                && (self.expires == 0 || now() < self.expires),
            "Access paused or ended. Nothing was sent."
        );
        let key = match op {
            "visual" | "status" | "windows" | "snapshot" | "look" => "view",
            "terminal" => "terminal",
            "shell" => "terminalSession",
            "files" => "files",
            "click" | "control" | "setValue" | "press" | "rightClick" | "drag" | "point"
            | "scroll" | "window" | "launch" | "tidy" | "surface" | "flow" | "batch" | "web" => {
                "interact"
            }
            _ => bail!("Unsupported or unapproved tool"),
        };
        if key == "files" && self.grants[key] != true {
            bail!(if role == Role::Local {
                "Files are for another computer. On this computer, open the file directly."
            } else {
                "Share files is off. Ask the person at the other computer to turn on Share files in Zoop (it needs Zoop 0.7.0 or later there). Nothing was sent."
            });
        }
        ensure!(
            self.grants[key] == true,
            "Access denied for {key}. Nothing was sent."
        );
        Ok(())
    }
    fn status(&self, local: bool) -> V {
        if self.role != if local { Role::Local } else { Role::Helper } {
            return if local {
                json!({"target":"local","connected":false})
            } else {
                json!({"connected":false,"stage":self.stage,"hint":"Open Zoop and join an approved session."})
            };
        }
        let held = self.owner || self.paused;
        let mut v = json!({"connected":!self.paused,"stage":if self.paused{"reconnecting"}else if self.owner{"owner-control"}else{"ready"},"grants":if held{grants(&V::Null)}else{self.grants.clone()},"screen":if held{"off"}else{self.screen.as_str().unwrap_or("off")}});
        if local {
            v["target"] = json!("local")
        } else {
            if !self.repair_status.is_null() {
                v["repair"] = self.repair_status.clone();
            }
            v["helping"] = json!(self.name)
        }
        v
    }
}
type Reply = oneshot::Sender<Result<V>>;
/// What agents do on this computer while its user helps somebody else. It has nothing in common
/// with that session, so neither can stop or see the other.
struct Side {
    s: Session,
    engine: Arc<engine::Engine>,
    epoch: u64,
}
struct Core {
    s: Session,
    side: Option<Side>,
    recorder: recording::Recorder,
    capture: capture::Capture,
    epoch: u64,
    seq: u64,
    engine: Arc<engine::Engine>,
    binary: PathBuf,
    pending: HashMap<u64, (&'static str, Reply)>,
    devices: devices::Devices,
    history: history::History,
    network: Result<V, String>,
    ready: bool,
    banner_ready: bool,
    /// When somebody looked at Zoop, or an agent asked for something, last.
    used: std::time::Instant,
    picking_folder: bool,
    repairing: bool,
    endpoint: Option<ipc::Endpoint>,
    update: V,
}
type State = Mutex<Core>;
impl Core {
    /// The person here helps somebody: what agents do on this computer goes beside that.
    fn helping(&self) -> bool {
        matches!(self.s.role, Role::Joining | Role::Helper)
    }
    fn open_side(&mut self, name: &str) {
        if self.side.is_some() {
            return;
        }
        self.seq += 1;
        let s = Session {
            role: Role::Local,
            name: name.into(),
            grants: grants(&json!({"interact":true})),
            quiet: true,
            ..Default::default()
        };
        let mut engine = engine::Engine::new(self.binary.clone());
        engine.fallback = s.fallback.clone();
        self.side = Some(Side {
            s,
            engine: Arc::new(engine),
            epoch: self.seq,
        });
    }
    /// The session of this computer beside a help session, or the one there is.
    fn lane(&self, side: bool) -> Result<&Session> {
        Ok(match (&self.side, side) {
            (Some(side), true) => &side.s,
            (None, true) => bail!("Session changed. Nothing was sent."),
            _ => &self.s,
        })
    }
    /// After the help session it is not needed, once its last step is done.
    fn tidy_side(&mut self) {
        if !self.pending.values().any(|(kind, _)| *kind == "here") {
            self.close_side();
        }
    }
    fn close_side(&mut self) {
        if let Some(side) = self.side.take() {
            side.engine.revoke();
            self.pending.retain(|_, (kind, _)| *kind != "here");
        }
    }
    fn reset(&mut self, app: &App) {
        self.reset_to(app, None)
    }
    fn reset_to(&mut self, app: &App, site: Option<String>) {
        self.s.parcel = None;
        // Stop copies in flight; their partial pieces are removed.
        self.s.gate = Default::default();
        self.s.uploads = Default::default();
        self.s.running.clear();
        emit(app, "host:running", json!(""));
        self.epoch += 1;
        self.pending.retain(|_, (kind, _)| *kind == "here");
        self.engine.revoke();
        tidy::forget_remote();
        let mut next = engine::Engine::new(self.binary.clone());
        next.project = self.s.project.clone();
        self.s.test_site = None;
        next.web.site = site;
        if next.web.site.is_none() {
            emit(app, "host:webOff", V::Null);
        }
        next.fallback = self.s.fallback.clone();
        self.engine = Arc::new(next);
        emit(app, "reset", V::Null)
    }
    fn sync_screen(&mut self, app: &App) -> Result<()> {
        self.s.screen = json!(self.capture.state());
        emit(
            app,
            "host:screen",
            if self.s.owner {
                json!("off")
            } else {
                self.s.screen.clone()
            },
        );
        self.banner(app)
    }
    fn end(&mut self, app: &App) {
        self.recorder.finish(app, true);
        self.recorder = Default::default();
        self.capture.stop(app);
        self.tidy_side();
        system::presence(app, false);
        self.s.project = None;
        self.reset(app);
        system::overlay(app, false, false);
        self.s = Session::default();
        if self.history.end().is_err() {
            emit(app, "history:warning", V::Null)
        }
        if let Some(b) = app.get_webview_window("banner") {
            let _ = b.hide();
        }
    }
    fn overlay(&self, app: &App, refresh: bool) {
        let s = &self.s;
        system::overlay(
            app,
            s.role == Role::Host
                && !s.owner
                && !s.paused
                && (s.grants["interact"] == true || s.grants["terminalSession"] == true),
            refresh,
        )
    }
    fn banner(&self, app: &App) -> Result<()> {
        let s = &self.s;
        if !matches!(s.role, Role::Host | Role::Local) || s.quiet {
            return Ok(());
        }
        ensure!(self.banner_ready, "Session bar unavailable");
        let b = app
            .get_webview_window("banner")
            .context("Session bar unavailable")?;
        let (w, h) = if s.collapsed {
            (322., 36.)
        } else {
            (600., 44.)
        };
        b.set_size(tauri::LogicalSize::new(w, h))?;
        if !b.is_visible()? {
            if let Some(m) = b.primary_monitor()? {
                let area = m.work_area();
                b.set_position(tauri::PhysicalPosition::new(
                    area.position.x + (area.size.width as i32 - (w * m.scale_factor()) as i32) / 2,
                    area.position.y + 8,
                ))?
            }
            b.set_focusable(false)?;
            #[cfg(target_os = "macos")]
            b.set_visible_on_all_workspaces(true)?;
            b.show()?;
        }
        self.overlay(app, false);
        let running = s.running.values().next_back().copied().unwrap_or("");
        emit(app, "host:running", json!(running));
        b.emit_to("banner","zoop",json!({"channel":"banner:state","data":{"mic":self.capture.audio.sources[1],"watching":self.capture.watching(),"activity":running,"helperName":s.name,"grants":s.grants,"collapsed":s.collapsed,"local":s.owner,"reconnecting":s.paused,"capture":if self.capture.recording{"Capturing"}else if self.capture.ready{"Sharing"}else{""},"resumeScreen":self.capture.state()}}))?;
        Ok(())
    }
    fn ask(
        &mut self,
        app: &App,
        kind: &'static str,
        mut payload: V,
    ) -> Result<(u64, oneshot::Receiver<Result<V>>)> {
        ensure!(self.pending.len() < 48, "Queue full. Nothing was sent.");
        if kind == "review" {
            ensure!(
                !self.pending.values().any(|(k, _)| *k == "review"),
                "Another review is active"
            );
            show_main(app)?;
        }
        self.used = std::time::Instant::now();
        self.seq += 1;
        let id = self.seq;
        let (tx, rx) = oneshot::channel();
        self.pending.insert(id, (kind, tx));
        payload["id"] = json!(id);
        payload["epoch"] = json!(self.epoch);
        emit(app, kind, payload);
        Ok((id, rx))
    }
    fn answer(&mut self, id: u64, remote: bool, v: Result<V>) {
        if self
            .pending
            .get(&id)
            .is_some_and(|(k, _)| (*k == "helper:request") == remote)
            && let Some((_, tx)) = self.pending.remove(&id)
        {
            let _ = tx.send(v);
        }
    }
}
async fn wait(app: &App, (id, rx): (u64, oneshot::Receiver<Result<V>>), secs: u64) -> Result<V> {
    let result = tokio::time::timeout(Duration::from_secs(secs), rx).await;
    app.state::<State>().lock().unwrap().pending.remove(&id);
    result
        .context("Request expired. Do not replay.")?
        .context("Session changed. Do not replay.")?
}
/// What an agent on this computer asks for: something here, or on a linked computer.
async fn agent(app: App, raw: &V) -> Result<V> {
    if let Some(name) = raw["on"].as_str() {
        return links::on(&app, name, &raw["request"]).await;
    }
    if raw["kind"] == "computers" {
        return links::command(&app, raw).await;
    }
    if raw["kind"] == "engine"
        && let Some(want) = live::wanted(&raw["request"])
    {
        return live::session(&app, want);
    }
    // To follow the user takes no window of Zoop and no session, and neither do routines.
    let here = match raw["kind"] == "device" && raw["action"] == "run" {
        true => &raw["command"],
        false => raw,
    };
    if here["kind"] == "routine" {
        ensure!(
            raw["kind"] == "device",
            "Say which computer: computer in a remote_ tool, or zoop on \"NAME\" routine. For this one: zoop local routine. (WHICH_COMPUTER)"
        );
        return routines::command(&app, here, None).await;
    }
    if here["kind"] == "engine" && here["request"]["op"] == "follow" {
        ensure!(
            raw["kind"] == "device",
            "In a help session the person's own clicks pause it, so nobody can follow them there. Link the two computers for good instead (Your computers in Zoop), or run zoop local follow for this one. (NOT_IN_HELP_SESSION)"
        );
        return follow_here(&app, &here["request"]).await;
    }
    let role = app.state::<State>().lock().unwrap().s.role;
    if matches!(string(&raw["kind"]), "session" | "engine")
        && !matches!(role, Role::Helper | Role::Joining)
        && let Some(v) = links::say_which(raw)?
    {
        return Ok(v);
    }
    agent_for(app, raw.clone(), None).await
}
/// An agent here follows what the user does. A sign on the screen says so.
async fn follow_here(app: &App, r: &V) -> Result<V> {
    let ends = r["stop"] == true;
    let may = || {
        let state = app.state::<State>();
        let role = state.lock().unwrap().s.role;
        ensure!(
            ends || local_trusted(),
            "To be followed, the user has to let agents use this computer for good: run zoop local start and ask them to choose Always allow. (NOT_ALLOWED)"
        );
        ensure!(
            ends || !matches!(role, Role::Host | Role::Helper),
            "The user is in a help session right now. Follow them when it is over. (COMPUTER_BUSY)"
        );
        Ok(())
    };
    may()?;
    let missing = missing_permissions(false, !ends);
    if !ends && !missing.is_empty() {
        return Err(permission_error(&missing, true, true));
    }
    if !ends {
        links::show_sign(app);
    }
    let agent = string(&r["agent"]);
    follow::ask(r, &format!("here.{agent}"), "Your agent", may).await
}
/// The same for an agent of a linked computer. What that one may do here was checked before.
async fn agent_for(app: App, raw: V, guest: Option<links::Guest>) -> Result<V> {
    let raw = &raw;
    let state = app.state::<State>();
    let local = raw["kind"] == "device";
    let beside = local && matches!(string(&raw["action"]), "start" | "run") && {
        let mut c = state.lock().unwrap();
        if !c.helping() {
            c.tidy_side();
        }
        c.helping()
    };
    if beside {
        ensure!(
            guest.is_some() || local_trusted(),
            "The user is helping somebody with Zoop right now. Agents can use this computer meanwhile only after the user chose Allow once: run zoop local start when the help session is over."
        );
        views(&app).await?;
        let mut c = state.lock().unwrap();
        let name = guest.as_ref().map_or("Local agent", |g| &g.name);
        ensure!(
            system::safe() && c.helping(),
            "Session changed. Nothing was sent."
        );
        c.open_side(name);
        if guest.is_none() && raw["action"] == "start" {
            return Ok(c.lane(true)?.status(true));
        }
    }
    if let Some(guest) = &guest {
        links::still(&app, guest, &["see", "apps"])?;
        guest_start(&app, guest).await?;
        if raw["action"] == "start" {
            let mut status = state.lock().unwrap().lane(beside)?.status(true);
            let missing = missing_permissions(false, true);
            if !missing.is_empty() {
                status["accessibility"] = json!(false);
                status["next"] = json!(permission_error(&missing, false, true).to_string());
            }
            return Ok(status);
        }
        let op = string(&raw["command"]["request"]["op"]);
        ensure!(
            local
                && raw["action"] == "run"
                && raw["command"]["kind"] == "engine"
                && !matches!(op, "terminal" | "shell" | "files"),
            "This does not work on another computer."
        );
    } else if local && raw["action"] == "run" {
        // Linked computers are at work here. That says nothing about agents of this one.
        let mut c = state.lock().unwrap();
        if c.s.role == Role::Local && !c.s.own {
            ensure!(
                local_trusted(),
                "Local access is off. Run zoop local start and wait for the owner to choose Allow."
            );
            c.s.own = true;
        }
    }
    let req = if local { &raw["command"] } else { raw };
    if local
        && raw["action"] == "run"
        && raw["command"]["kind"] != "session"
        && local_trusted()
        && state.lock().unwrap().s.role == Role::Idle
    {
        // Trusted on this computer: start quietly instead of failing with "local access is off".
        let start = json!({"kind":"device","action":"start"});
        Box::pin(agent_for(app.clone(), start, None)).await?;
    }
    if local && raw["action"] == "start" {
        // A background launch loads both views shortly after the endpoint opens.
        // A Stop in the meantime bumps the epoch, so this start is dropped.
        let mut epoch = state.lock().unwrap().epoch;
        views(&app).await?;
        let trusted = local_trusted();
        let mut hidden = false;
        let pending = {
            let mut c = state.lock().unwrap();
            if c.s.role == Role::Local && (c.s.own || trusted) {
                c.s.own = true;
                return Ok(c.s.status(true));
            }
            // Only linked computers use this one so far. The owner is asked as always.
            if c.s.role == Role::Local && c.epoch == epoch {
                c.end(&app);
                epoch = c.epoch;
            }
            ensure!(
                c.s.role == Role::Idle
                    && c.banner_ready
                    && c.ready
                    && c.epoch == epoch
                    && !c.picking_folder
                    && c.update["phase"] != "installing",
                "Finish the active session or wait for startup"
            );
            if trusted {
                None
            } else {
                hidden = app
                    .get_webview_window("main")
                    .is_some_and(|w| !w.is_visible().unwrap_or(true));
                let pending = c.ask(&app, "review", json!({}))?;
                c.s.role = Role::Asking;
                Some(pending)
            }
        };
        let answer = match pending {
            None => 2,
            Some(pending) => {
                let pending_id = pending.0;
                let decision = wait(&app, pending, 90).await;
                let mut c = state.lock().unwrap();
                ensure!(
                    c.s.role == Role::Asking && c.seq == pending_id,
                    "Approval cancelled"
                );
                c.s.role = Role::Idle;
                let answer = decision?.as_u64().unwrap_or(0);
                ensure!((1..=3).contains(&answer), "Local access declined");
                if answer == 3 {
                    set_local_trust(true)?;
                    emit(&app, "app:localTrust", json!(true));
                    if hidden {
                        hide_main(&app);
                    }
                }
                answer
            }
        };
        let mut c = state.lock().unwrap();
        ensure!(c.s.role == Role::Idle, "Finish the active session first");
        // Settings may have turned trust off while this start waited.
        ensure!(
            !trusted || (c.epoch == epoch && local_trusted()),
            "Local access was turned off or stopped. Nothing was started."
        );
        c.reset(&app);
        c.s = Session {
            role: Role::Local,
            name: "Local agent".into(),
            grants: grants(&json!({"view":true,"interact":answer>=2})),
            // An "Always allow" grant lasts until Stop, Quit or revoking it in Settings.
            expires: if trusted || answer == 3 {
                0
            } else {
                now() + 1800000
            },
            quiet: trusted || answer == 3,
            own: true,
            ..Default::default()
        };
        if !c.s.quiet {
            system::presence(&app, true);
        }
        if let Err(e) = c.banner(&app) {
            c.end(&app);
            return Err(e);
        }
        if c.history.begin("Local agent", Some("local")).is_err() {
            emit(&app, "history:warning", V::Null)
        }
        emit(
            &app,
            "host:device",
            json!({"grants":c.s.grants,"quiet":c.s.quiet}),
        );
        let mut status = c.s.status(true);
        drop(c);
        // First setup, or macOS dropped the grant after an update: ask for control now,
        // through the same once-a-minute request. Screen Recording waits for a first photo.
        let missing = missing_permissions(false, true);
        if !missing.is_empty() {
            status["accessibility"] = json!(false);
            status["next"] = json!(permission_error(&missing, true, true).to_string());
        }
        return Ok(status);
    }
    if local && raw["action"] == "permissions" {
        let wait_ms = raw["waitMs"].as_u64().unwrap_or(0).min(120_000);
        let until = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
        // Checking and waiting never open anything; only a blocked action does.
        // Control needs Accessibility; Screen Recording only matters for photos.
        let mut missing = missing_permissions(true, false);
        while missing.contains(&"Accessibility") && std::time::Instant::now() < until {
            tokio::time::sleep(std::time::Duration::from_millis(700)).await;
            missing = missing_permissions(true, false);
        }
        let ready = !missing.contains(&"Accessibility");
        if !ready && wait_ms > 0 {
            return Err(permission_error(&["Accessibility"], true, false));
        }
        return Ok(json!({
            "ok": ready,
            "app": APP_NAME,
            "accessibility": ready,
            "screenRecording": !missing.contains(&"Screen Recording"),
            "next": if missing.is_empty() {
                "All set. Continue the task.".to_string()
            } else if ready {
                "Control works. Photos also need Screen Recording: ask the owner only when a photo is needed.".to_string()
            } else {
                permission_error(&["Accessibility"], true, false).to_string()
            },
        }));
    }
    if local && raw["action"] == "stop" {
        let mut c = state.lock().unwrap();
        // Also what a help session that is over left to be finished.
        c.close_side();
        if matches!(c.s.role, Role::Local | Role::Asking) {
            c.end(&app);
            emit(&app, "host:forceEnd", V::Null)
        } else if c.s.role == Role::Idle {
            // Cancels a start that is still waiting for the window to load.
            c.epoch += 1;
        }
        return Ok(c.s.status(true));
    }
    ensure!(!local || raw["action"] == "run");
    if req["kind"] == "session" {
        if req["handoff"] == true {
            ensure!(
                !local && req.get("waitMs").is_none(),
                "Use handoff alone in a remote session"
            );
            let epoch = {
                let mut c = state.lock().unwrap();
                ensure!(
                    c.s.role == Role::Helper && !c.s.paused && system::safe(),
                    "Check the remote session first"
                );
                if c.s.owner {
                    ensure!(
                        req.get("repair").is_none(),
                        "The owner has control. Nothing was sent. Wait for handback, then ask again."
                    );
                    return Ok(c.s.status(false));
                }
                let late =
                    c.s.repair_late_until
                        .is_some_and(|t| std::time::Instant::now() < t);
                ensure!(
                    req.get("repair").is_none()
                        || (c.s.repair_status["result"] != "requested" && !late),
                    "An earlier admin request is still with the owner. Check remote_session().repair. Nothing new was sent."
                );
                let mut message = json!({"turn":c.s.turn});
                ensure!(
                    req.get("command").is_none() || req.get("repair").is_some(),
                    "Use repair command with the exact command"
                );
                if let Some(value) = req.get("repair") {
                    let id = string(value);
                    let reason = string(&req["reason"]);
                    let command = req.get("command").map(|v| v.as_str().unwrap_or_default());
                    ensure!(
                        (if id == "command" {
                            command.is_some_and(repair::valid_command)
                        } else {
                            repair::known(id) && command.is_none()
                        }) && !reason.trim().is_empty()
                            && reason.encode_utf16().count() <= 180
                            && !regex::Regex::new(r"[\p{C}\p{Zl}\p{Zp}]")?.is_match(reason)
                            && c.s.grants["terminal"] == true
                            && c.s.repair_status["result"] != "requested",
                        "Choose a listed repair, or command with the exact command, plus a short reason and Run commands."
                    );
                    let ticket = uuid::Uuid::new_v4().to_string();
                    c.s.repair_status = json!({"ticket":ticket,"repair":id,"result":"requested"});
                    message = json!({"turn":c.s.turn,"repair":id,"reason":reason,"ticket":ticket});
                    if let Some(command) = command {
                        c.s.repair_status["command"] = json!(command);
                        message["command"] = json!(command);
                    }
                }
                emit(&app, "helper:handoff", message);
                c.epoch
            };
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let mut c = state.lock().unwrap();
                if c.epoch == epoch + 1 && c.s.role == Role::Helper && !c.s.paused && c.s.owner {
                    return Ok(c.s.status(false));
                }
                if c.epoch != epoch || std::time::Instant::now() >= deadline {
                    if c.epoch == epoch
                        && req.get("repair").is_some()
                        && c.s.repair_status["result"] == "requested"
                        && !c.s.owner
                    {
                        c.s.repair_status["result"] = json!("unconfirmed");
                        c.s.repair_late_until =
                            Some(std::time::Instant::now() + Duration::from_secs(125));
                    }
                    if let Some(repair) = req.get("repair") {
                        bail!(
                            "Handoff not confirmed yet. The owner may still see the request for 2 minutes, so check remote_session().repair before asking again.{}",
                            if repair == "command" {
                                " An older Zoop on the other computer cannot show admin commands. It needs Zoop 0.6.5 or Zoop Lab 0.7.0-dev.3."
                            } else {
                                ""
                            }
                        );
                    }
                    bail!(
                        "Handoff unconfirmed. Ask the owner to use Take control before private work."
                    );
                }
            }
        }
        let ms = req["waitMs"].as_u64().unwrap_or(0);
        ensure!(ms <= 60000);
        let end = std::time::Instant::now() + Duration::from_millis(ms);
        loop {
            let v = {
                let c = state.lock().unwrap();
                let mut v = c.lane(beside)?.status(local);
                if !local {
                    v["appVersion"] = json!(VERSION);
                    v["barReady"] = json!(c.banner_ready);
                    v["uiReady"] = json!(c.ready)
                }
                v
            };
            if v["stage"] != "owner-control" || std::time::Instant::now() >= end {
                return Ok(v);
            }
            tokio::time::sleep(Duration::from_millis(100)).await
        }
    }
    if !local && req["kind"] == "history" {
        let c = state.lock().unwrap();
        ensure!(system::safe() && !c.s.owner && !c.s.paused, "Access paused");
        return c.history.agent(req["offset"].as_u64().unwrap_or(0));
    }
    ensure!(req["kind"] == "engine");
    if local {
        views(&app).await?;
    }
    if req["request"]["op"] == "visual"
        && !matches!(
            string(&req["request"]["action"]),
            "point" | "gesture" | "photo"
        )
    {
        ensure!(!beside, "{NO_PICTURES}");
        return recording::receive(
            &app,
            if local { Role::Local } else { Role::Helper },
            &req["request"],
        )
        .await;
    }
    let p = {
        let mut c = state.lock().unwrap();
        let s = c.lane(beside)?;
        s.authorize(
            if local { Role::Local } else { Role::Helper },
            if req["request"]["op"] == "team" {
                if s.grants["view"] == true {
                    "status"
                } else {
                    "terminal"
                }
            } else {
                string(&req["request"]["op"])
            },
        )?;
        ensure!(
            c.pending
                .values()
                .filter(|(k, _)| matches!(*k, "workspace" | "here"))
                .count()
                < 16,
            "Queue full"
        );
        let lane = c.side.as_ref().filter(|_| beside).map(|side| side.epoch);
        let kind = if beside { "here" } else { "workspace" };
        c.ask(&app, kind, json!({"request":req,"lane":lane}))?
    };
    // A large copy over a slow link may need up to an hour.
    let copying = req["request"]["op"] == "files"
        && matches!(string(&req["request"]["action"]), "fetch" | "send");
    let done = wait(&app, p, if copying { 3600 } else { 900 }).await;
    // It can have waited behind other steps while the person here took the permission back.
    if let Some(guest) = &guest {
        links::still(&app, guest, &["see"])?;
    }
    done
}
/// A linked computer needs no question here: its user was let in for good, or said yes just now.
async fn guest_start(app: &App, guest: &links::Guest) -> Result<()> {
    let state = app.state::<State>();
    if state.lock().unwrap().s.role == Role::Local {
        return views(app).await;
    }
    views(app).await?;
    let mut c = state.lock().unwrap();
    if c.s.role == Role::Local || c.helping() && c.side.is_some() {
        return Ok(());
    }
    ensure!(
        c.s.role == Role::Idle && !c.picking_folder && c.update["phase"] != "installing",
        "{} is busy with a help session or an update. Try again later. (COMPUTER_BUSY)",
        links::my_name()
    );
    c.reset(app);
    c.s = Session {
        role: Role::Local,
        name: guest.name.clone(),
        grants: grants(&json!({"interact":true})),
        quiet: true,
        ..Default::default()
    };
    if c.history.begin(&guest.name, Some(&guest.id)).is_err() {
        emit(app, "history:warning", V::Null)
    }
    Ok(())
}
const NO_PICTURES: &str = "The user is helping somebody with Zoop right now, and pictures belong to that session. Read the window with snapshot instead.";
// Labels come from a closed set. Never send argv, typed text or a window title to the bar.
fn activity_label(r: &V) -> &'static str {
    match string(&r["op"]) {
        "web" => "Using test browser",
        "terminal" => match string(&r["command"]).split_ascii_whitespace().next() {
            Some("git") => "Running git",
            Some("cargo") => "Running cargo",
            Some("npm") => "Running npm",
            Some("python" | "python3") => "Running Python",
            Some("ls" | "dir" | "Get-ChildItem") => "Listing files",
            Some("pwd" | "Get-Location") => "Reading location",
            _ => "Running command",
        },
        "shell" => "Terminal session",
        "flow" | "batch" => "Running steps",
        "snapshot" | "windows" => "Reading windows",
        "press" | "setValue" => "Entering input",
        "control" => "Using native control",
        "click" | "rightClick" => "Clicking",
        "launch" => "Opening app",
        "tidy" => "Closing what it opened",
        "scroll" => "Scrolling",
        "drag" => "Dragging",
        "look" => "Reading windows",
        "point" => "Clicking",
        _ => "Using apps",
    }
}
#[test]
fn redacted_activity() {
    for command in [
        "git -c token=SECRET",
        "SECRET",
        "echo SECRET",
        "export PATH=SECRET",
    ] {
        assert!(!activity_label(&json!({"op":"terminal","command":command})).contains("SECRET"));
    }
}
async fn step(app: &App, ch: &str, a: &V) -> Result<V> {
    let state = app.state::<State>();
    let r = if ch == "step" { &a[1] } else { &a[0] };
    let op = string(&r["op"]);
    let who = if ch == "step" { string(&a[2]) } else { "" };
    ensure!(
        who.len() <= 32
            && who
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
    );
    let prefix = if who.is_empty() {
        String::new()
    } else {
        format!("{who} · ")
    };
    let here = ch == "step" && {
        let c = state.lock().unwrap();
        let kind = c.pending.get(&a[0].as_u64().context("Missing request")?);
        kind.is_some_and(|(kind, _)| *kind == "here")
    };
    ensure!(!here || op != "visual", "{NO_PICTURES}");
    if ch == "step" && op == "visual" {
        let role = {
            let c = state.lock().unwrap();
            ensure!(
                c.pending
                    .get(&a[0].as_u64().context("Missing request")?)
                    .is_some_and(|(k, _)| *k == "workspace")
            );
            ensure!(matches!(c.s.role, Role::Local | Role::Helper));
            ensure!(matches!(
                string(&r["action"]),
                "photo" | "point" | "gesture"
            ));
            c.s.role
        };
        let mut request = r.clone();
        if !who.is_empty() {
            request["agent"] = json!(who);
        }
        return recording::receive(app, role, &request).await;
    }
    // fetch and send run here, as chunks to the host. A host's chunk reads and writes stay out of the activity list.
    let copying = op == "files" && matches!(string(&r["action"]), "fetch" | "send");
    let chunk = op == "files"
        && ch != "step"
        && (string(&r["action"]) == "write" && r["offset"] != 0
            || string(&r["action"]) == "read" && r["offset"] != 0);
    let (engine, epoch, remote, review) = {
        let mut c = state.lock().unwrap();
        let role = if here {
            Role::Local
        } else if ch == "step" {
            ensure!(
                c.pending
                    .get(&a[0].as_u64().context("Missing request")?)
                    .is_some_and(|(k, _)| *k == "workspace")
            );
            ensure!(matches!(c.s.role, Role::Helper | Role::Local));
            c.s.role
        } else {
            ensure!(a[1] == c.s.turn, "Control changed");
            Role::Host
        };
        if op == "files" {
            ensure!(
                role != Role::Local,
                "Files are for another computer. On this computer, open the file directly."
            );
            ensure!(
                matches!(
                    (role, string(&r["action"])),
                    (Role::Helper, "list" | "fetch" | "send")
                        | (Role::Host, "list" | "read" | "write")
                ),
                "{}",
                if role == Role::Host {
                    "The helper's Zoop cannot copy files. Use Zoop 0.7.0 or later on the helper computer."
                } else {
                    "Use list, fetch or send."
                }
            );
        }
        c.lane(here)?.authorize(role, op)?;
        ensure!(
            role == Role::Local || !matches!(op, "look" | "point"),
            "Words in a picture are read only on this computer. Use a screenshot."
        );
        let remote = if role == Role::Helper && !copying {
            let turn = c.s.turn.clone();
            Some(c.ask(app, "helper:request", json!({"request":r,"turn":turn}))?)
        } else {
            None
        };
        let review =
            if role != Role::Helper && op == "terminal" && c.s.grants["terminalSession"] != true {
                engine::validate_command(string(&r["command"]))?;
                Some(c.ask(app, "review", json!({"command":r["command"]}))?)
            } else {
                None
            };
        match c.side.as_ref().filter(|_| here) {
            Some(side) => (side.engine.clone(), side.epoch, remote, review),
            None => (c.engine.clone(), c.epoch, remote, review),
        }
    };
    if let Some(p) = review {
        ensure!(wait(app, p, 90).await? == 1, "Command denied")
    }
    let activity = if remote.is_none() && op != "visual" && !chunk && !here {
        let mut c = state.lock().unwrap();
        ensure!(c.epoch == epoch);
        c.seq += 1;
        let id = c.seq;
        c.s.running.insert(id, activity_label(r));
        if let Err(e) = c.banner(app) {
            c.end(app);
            return Err(e);
        }
        Some(id)
    } else {
        None
    };
    let started = std::time::Instant::now();
    // Status, the browser lanes and approved shell work need no desktop control.
    if remote.is_none() && !matches!(op, "web" | "status" | "terminal" | "shell" | "files") {
        let local = here || state.lock().unwrap().s.role == Role::Local;
        // The texts of a window have their places without any picture.
        let texts = r["texts"] == true && (!r["to"].is_object() || r["to"]["texts"] == true);
        let picture = op == "visual" || matches!(op, "look" | "point") && !texts;
        // Reading a picture is a help. It never makes the computer ask for anything.
        let missing = missing_permissions(picture, op != "look");
        if !missing.is_empty() {
            let mut c = state.lock().unwrap();
            if let Some(id) = activity {
                c.s.running.remove(&id);
                let _ = c.banner(app);
            }
            return Err(permission_error(&missing, local, true));
        }
    }
    let v = if let Some(p) = remote {
        wait(app, p, 900).await
    } else {
        if op == "visual" {
            let _step = (r["action"] == "gesture").then(|| engine.step());
            capture::host(app, r, epoch, &engine).await
        } else if op == "web" {
            engine.browser(r).await
        } else if copying {
            copy(app, r, epoch).await
        } else if op == "files" {
            let (uploads, live) = {
                let c = state.lock().unwrap();
                (c.s.uploads.clone(), c.s.gate.live())
            };
            let r = r.clone();
            tokio::task::spawn_blocking(move || match string(&r["action"]) {
                "list" => files::list(&r),
                "read" => files::read(&r),
                _ => files::write(&mut uploads.lock().unwrap(), &r, &live),
            })
            .await?
        } else {
            engine.turn(r).await
        }
    }
    .map_err(only_some);
    let mut c = state.lock().unwrap();
    let same = match &c.side {
        Some(side) if here => side.epoch == epoch,
        _ => !here && c.epoch == epoch,
    };
    ensure!(same, "Session changed. Do not replay.");
    if here {
        return v;
    }
    if let Some(id) = activity {
        c.s.running.remove(&id);
        if c.banner(app).is_err() {
            c.end(app);
            bail!("Bar lost. Inspect before continuing.")
        }
    }
    let labeled;
    let event = if !who.is_empty() {
        labeled = {
            let mut v = r.clone();
            v["agent"] = json!(who);
            v
        };
        &labeled
    } else {
        r
    };
    if chunk {
        return v;
    }
    if op != "visual"
        && c.history
            .activity(
                event,
                &v,
                started.elapsed().as_millis() as u64,
                c.recorder.marker(),
            )
            .is_err()
    {
        emit(app, "history:warning", V::Null)
    }
    emit(
        app,
        if c.s.role == Role::Helper {
            "helper:activity"
        } else {
            "host:activity"
        },
        json!({"at":now(),"summary":format!("{prefix}{op}"),"outcome":if v.is_ok(){"done"}else{"failed"}}),
    );
    v
}
/// One chunk request to the host, checked against this session.
async fn remote_files(app: &App, request: V, epoch: u64) -> Result<V> {
    let p = {
        let state = app.state::<State>();
        let mut c = state.lock().unwrap();
        ensure!(
            c.epoch == epoch,
            "Session changed. The partial copy was removed."
        );
        c.s.authorize(Role::Helper, "files")?;
        let turn = c.s.turn.clone();
        c.ask(
            app,
            "helper:request",
            json!({"request":request,"turn":turn}),
        )?
    };
    wait(app, p, 120).await.map_err(|e| {
        let m = e.to_string();
        if m.contains("Unknown op") || m.contains("Unsupported or unapproved tool") {
            anyhow!(
                "The other computer's Zoop cannot copy files. Update it to Zoop 0.7.0 or later."
            )
        } else {
            e
        }
    })
}
async fn copy(app: &App, r: &V, epoch: u64) -> Result<V> {
    // Under the hour the agent waits; stops if the session or Share files changes.
    let until = std::time::Instant::now() + Duration::from_secs(3540);
    let gate = app.state::<State>().lock().unwrap().s.gate.live();
    let watch = app.clone();
    let live: files::Live = Arc::new(move || {
        std::time::Instant::now() < until
            && gate()
            && watch
                .state::<State>()
                .lock()
                .is_ok_and(|c| c.epoch == epoch && !c.s.paused && c.s.grants["files"] == true)
    });
    let app = app.clone();
    files::copy(
        r,
        move |req| {
            let app = app.clone();
            async move { remote_files(&app, req, epoch).await }
        },
        live,
    )
    .await
}
#[tauri::command]
async fn bridge(window: tauri::WebviewWindow, channel: String, args: V) -> Result<V, String> {
    dispatch(window, &channel, &args)
        .await
        .map_err(|e| e.to_string())
}
async fn dispatch(window: tauri::WebviewWindow, ch: &str, a: &V) -> Result<V> {
    let app = window.app_handle();
    ensure!(
        origin(window.label(), &window.url()?) && a.is_array(),
        "Invalid origin"
    );
    ensure!(
        window.label() == "main"
            || matches!(
                ch,
                "banner:end"
                    | "banner:drag"
                    | "banner:focus"
                    | "banner:collapse"
                    | "banner:ready"
                    | "host:control"
                    | "visual:stop"
            )
            || live::is_window(window.label()) && ch.starts_with("live:"),
        "Forbidden"
    );
    if let Some(ch) = ch.strip_prefix("live:") {
        ensure!(live::is_window(window.label()), "Forbidden");
        return live::window(&window, ch, a).await;
    }
    if ch == "helper:watch" {
        return live::session(
            app,
            match a[0] == false {
                true => live::Wanted::Close,
                false => live::Wanted::Look,
            },
        );
    }
    if matches!(ch, "updates:check" | "updates:apply") {
        return updater::run(app, ch == "updates:apply", false).await;
    }
    if ch == "app:setup" {
        return match string(&a[0]) {
            "status" => setup::home(),
            "register" => {
                ensure!(
                    app.state::<State>().lock().unwrap().s.role == Role::Idle,
                    "Finish the session first"
                );
                setup::register(app, string(&a[1])).await
            }
            _ => bail!("Unknown setup action"),
        };
    }
    if let Some(ch) = ch.strip_prefix("links:") {
        return link_window(app, ch, a).await;
    }
    if let Some(ch) = ch.strip_prefix("routines:") {
        return routines::window(app, ch, a).await;
    }
    if ch == "banner:end" {
        let others = links::at_work(app);
        if others {
            links::stop(app);
        }
        // Only the sign was there: no session of the agents here has to end for it.
        let only = (routines::stop() | follow::stop(None)) && !others;
        let role = app.state::<State>().lock().unwrap().s.role;
        if only && role != Role::Host {
            links::hide_sign(app);
            return Ok(V::Null);
        }
    }
    if ch == "host:repair" {
        let state = app.state::<State>();
        let epoch = {
            let mut c = state.lock().unwrap();
            ensure!(
                matches!(c.s.role, Role::Host | Role::Local)
                    && c.s.owner
                    && !c.s.paused
                    && a[1] == c.s.turn
                    && c.s.grants["terminal"] == true
                    && !c.repairing
                    && system::safe()
                    && window.is_focused()?
            );
            c.repairing = true;
            c.epoch
        };
        let result = if a[0] == "command" {
            repair::run_command(a.get(2).and_then(|v| v.as_str()).unwrap_or_default()).await
        } else {
            repair::run(string(&a[0])).await.map(|_| json!(true))
        };
        let mut c = state.lock().unwrap();
        c.repairing = false;
        // An approved command has run. Return its result even if unrelated permissions changed.
        ensure!((a[0] == "command" || c.epoch == epoch) && c.s.owner);
        return result;
    }
    if ch == "video:command" {
        let role = app.state::<State>().lock().unwrap().s.role;
        return recording::command(app, role, string(&a[0])).await;
    }
    #[cfg(target_os = "macos")]
    if ch == "host:project" {
        let state = app.state::<State>();
        let allowed = |c: &Core| {
            system::safe()
                && ((c.s.role == Role::Inviting
                    && c.s.invite.as_ref().is_some_and(auth::Invite::checked))
                    || (matches!(c.s.role, Role::Host | Role::Local)
                        && c.s.grants["terminal"] == true
                        && c.s.owner
                        && !c.s.paused))
        };
        let epoch = {
            let mut c = state.lock().unwrap();
            ensure!(
                allowed(&c) && !c.picking_folder,
                "Take control and allow commands before choosing a folder."
            );
            if a[0] == true {
                c.s.project = None;
                return Ok(V::Null);
            }
            ensure!(a[0] == false, "Invalid picker request");
            c.picking_folder = true;
            c.epoch
        };
        let selected = system::project(app).await;
        let mut c = state.lock().unwrap();
        c.picking_folder = false;
        ensure!(
            c.epoch == epoch && allowed(&c),
            "Session changed. Folder was not shared."
        );
        if let Some(path) = selected? {
            ensure!(path.is_absolute() && !path.to_string_lossy().chars().any(char::is_control));
            c.s.project = Some(path);
        }
        return Ok(json!(c.s.project.as_ref().map(|p| {
            p.file_name()
                .map_or_else(|| "/".into(), |n| n.to_string_lossy())
        })));
    }
    if ch == "visual:micPermission" {
        {
            let state = app.state::<State>();
            let c = state.lock().unwrap();
            c.s.authorize(c.s.role, "visual")?;
            ensure!(c.capture.ready && matches!(c.s.role, Role::Host | Role::Local));
        }
        #[cfg(target_os = "macos")]
        if !request_mic().await? {
            bail!("Microphone permission required")
        }
        return Ok(V::Null);
    }
    if ch == "visual:watch" {
        ensure!(a.as_array().is_some_and(|args| args.len() == 1));
        return capture::watch(app, u32::try_from(a[0].as_u64().context("Invalid width")?)?).await;
    }
    if ch == "visual:look" {
        return capture::look(app, &a[0]).await;
    }
    if ch == "visual:pixels" {
        return capture::pixels(app).await;
    }
    if matches!(ch, "host:request" | "step") {
        return step(app, ch, a).await;
    }
    // Only the explicit Settings button may ask macOS for access. Never hold
    // the session mutex across an OS dialog or resume a share on its return.
    #[cfg(target_os = "macos")]
    if ch == "app:screenPermission" || ch == "app:screenSettings" {
        let granted = capture::screen_access();
        if ch == "app:screenPermission" {
            return Ok(json!(if granted { "granted" } else { "unknown" }));
        }
        if !granted {
            request_screen()?;
        }
        return Ok(V::Null);
    }
    #[cfg(target_os = "macos")]
    if ch == "app:micPermission" {
        unsafe extern "C" {
            fn zoop_mic_status() -> i32;
        }
        return Ok(json!(match unsafe { zoop_mic_status() } {
            3 => "granted",
            0 => "not-determined",
            _ => "denied",
        }));
    }
    #[cfg(target_os = "macos")]
    if ch == "app:micSettings" {
        request_mic().await?;
        return Ok(V::Null);
    }
    let state = app.state::<State>();
    let mut c = state.lock().unwrap();
    let text = string(&a[0]);
    let role = c.s.role;
    if c.update["phase"] == "installing"
        && matches!(ch, "host:invite" | "helper:join" | "app:relaunch")
    {
        bail!("Zoop is restarting to update.")
    }
    // Agents that need no question start again by themselves. A person who wants help goes first.
    let gives_way = role == Role::Local && c.s.quiet && c.pending.is_empty();
    if gives_way && matches!(ch, "host:invite" | "helper:join") {
        let own = c.s.own;
        c.end(app);
        // The window shows only agents of this computer.
        if own {
            emit(app, "host:forceEnd", V::Null);
        }
    }
    let role = c.s.role;
    if c.repairing && ch == "host:control" && a[0] == false {
        bail!("Finish repair first")
    }
    if c.picking_folder
        && (matches!(ch, "host:invite" | "host:approve" | "helper:join")
            || (ch == "host:control" && a[0] == false))
    {
        bail!("Finish choosing a folder first.")
    }
    match ch {
        "visual:arm" => {
            ensure!(matches!(role, Role::Local | Role::Host) && c.capture.layout.is_null());
            c.s.authorize(role, "visual")?;
            let layout = capture::arm()?;
            c.capture.layout = layout.clone();
            return Ok(layout);
        }
        "visual:started" => {
            c.s.authorize(role, "visual")?;
            ensure!(!c.capture.layout.is_null());
            c.capture.ready = true;
            c.s.screen_stopped = false;
            c.sync_screen(app)?
        }
        "visual:sources" => {
            c.s.authorize(role, "visual")?;
            ensure!(matches!(role, Role::Host | Role::Local) && c.capture.ready);
            ensure!(!c.capture.recording && !c.capture.clip);
            c.capture.audio.stop();
            c.capture.audio.sources = [a[0] == true, a[1] == true];
            c.banner(app)?;
        }
        "visual:audio" => {
            c.s.authorize(role, "visual")?;
            ensure!(matches!(role, Role::Host | Role::Local) && c.capture.ready);
            let live = a[0] == true;
            if live {
                ensure!(role == Role::Host && c.banner_ready && c.capture.watching());
            } else {
                ensure!(c.capture.recording || (c.capture.clip && c.capture.allowed));
            }
            return c.capture.audio.read(live);
        }
        "visual:allowVideo" => {
            if a[0] == true {
                c.s.authorize(role, "visual")?;
                ensure!(c.capture.ready && !c.capture.recording);
                c.capture.allowed = true
            } else {
                c.recorder.finish(app, true);
                c.capture.audio.release(false);
                c.capture.clip = false;
                c.capture.allowed = false;
                c.capture.recording = false;
                c.capture.generation += 1
            }
            c.sync_screen(app)?
        }
        "visual:stop" => {
            // Also while sharing is still starting (armed, not yet ready).
            if role == Role::Local && (c.capture.ready || !c.capture.layout.is_null()) {
                c.s.screen_stopped = true;
            }
            c.recorder.finish(app, true);
            c.capture.stop(app);
            // Not asked again by itself.
            c.capture.refused = true;
            if matches!(role, Role::Host | Role::Local) {
                c.sync_screen(app)?
            }
        }
        "app:preferences" => {
            ensure!(a[0]["sounds"].is_boolean() && a[0]["remember"].is_boolean());
            let mut prefs = preferences();
            if !prefs.is_object() {
                prefs = json!({});
            }
            for k in ["sounds", "remember"] {
                prefs[k] = a[0][k].clone();
            }
            ipc::save(&profile()?.join("preferences.json"), &prefs)?;
        }
        "app:localTrust" => {
            if a[0].is_boolean() {
                set_local_trust(a[0] == true)?;
                if a[0] == false {
                    c.close_side();
                }
                if a[0] == false && c.s.role == Role::Local && c.s.expires == 0 {
                    c.end(app);
                    emit(app, "host:forceEnd", V::Null)
                }
                if a[0] == false {
                    follow::forget(|who| who.starts_with("here."));
                    routines::stop();
                }
                drop(c);
                routines::arm(app);
            }
            return Ok(json!(local_trusted()));
        }
        "app:config" => {
            let prefs = preferences();
            c.ready = true;
            return Ok(
                json!({"prefs":{"sounds":prefs["sounds"]!=false,"remember":prefs["remember"]!=false,"localTrust":prefs["localTrust"]==true},"platform":if cfg!(windows){"win32"}else{"darwin"},"version":VERSION,"network":c.network.as_ref().ok().cloned().unwrap_or(json!({})),"networkError":c.network.as_ref().err(),"agentCommand":command()?,"accessSteps":settings_steps("Accessibility",macos()),
                    // An agent of this computer was at work before this window loaded.
                    "local":if role==Role::Local&&c.s.own{json!({"grants":c.s.grants,"quiet":c.s.quiet})}else{V::Null}}),
            );
        }
        "app:accessibility" => return Ok(reading()),
        "app:accessibility:open" => {
            #[cfg(target_os = "macos")]
            if access() < 2 {
                unsafe extern "C" {
                    fn zoop_request_access();
                }
                unsafe {
                    zoop_request_access();
                }
            }
            #[cfg(target_os = "macos")]
            std::process::Command::new("/usr/bin/open")
                .arg(
                    "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
                )
                .spawn()?;
            return Ok(reading());
        }
        "app:relaunch" => {
            ensure!(role == Role::Idle, "Finish the current session first");
            c.endpoint.take();
            drop(c);
            app.restart()
        }
        "helper:receipt" => {
            let status = c.s.repair_status.clone();
            let outcome = string(&a[2]);
            ensure!(
                role == Role::Helper
                    && c.s.owner
                    && !c.s.paused
                    && c.s.turn == a[3]
                    && (status["result"] == "requested"
                        || (status["result"] == "unconfirmed"
                            && c.s
                                .repair_late_until
                                .is_some_and(|t| std::time::Instant::now() < t)))
                    && status["ticket"] == a[0]
                    && status["repair"] == a[1]
                    && matches!(outcome, "done" | "declined" | "unconfirmed")
            );
            c.s.repair_late_until = None;
            if status["repair"] == "command" {
                // Like terminal output: real exit code and cleaned text, once.
                let code = a
                    .get(4)
                    .and_then(|v| v.as_i64())
                    .filter(|c| c.unsigned_abs() < 1 << 32);
                let outcome = if outcome == "done" && code.is_none() {
                    "unconfirmed"
                } else {
                    outcome
                };
                let command = string(&status["command"]).to_string();
                c.s.repair_status["result"] = json!(outcome);
                let mut entry = match (code, outcome) {
                    (Some(code), "done") => {
                        format!("Admin command · owner approved · exit {code} · {command}")
                    }
                    _ => format!("Admin command · {outcome} · {command}"),
                };
                if let (Some(code), "done") = (code, outcome) {
                    let output =
                        repair::clean_output(a.get(5).and_then(|v| v.as_str()).unwrap_or_default());
                    if !output.is_empty() {
                        let chars: Vec<char> = output.chars().collect();
                        let kept: String = chars.iter().take(8000).collect();
                        let more = if chars.len() > 8000 { "…" } else { "" };
                        entry.push_str(&format!("\n{kept}{more}"));
                    }
                    c.s.repair_status["exitCode"] = json!(code);
                    c.s.repair_status["output"] = json!(output);
                }
                c.history
                    .log(&entry, outcome == "done", c.recorder.marker())?;
                return Ok(json!(true));
            }
            c.s.repair_status["result"] = a[2].clone();
            let mut entry = format!("Owner repair · {} · {outcome}", string(&a[1]));
            if outcome == "done" {
                let recipes: V =
                    serde_json::from_str(include_str!("../../src/shared/repairs.json"))?;
                let output = recipes[string(&a[1])]["output"]
                    .as_str()
                    .context("Unknown repair")?;
                c.s.repair_status["exitCode"] = json!(0);
                c.s.repair_status["output"] = json!(output);
                entry.push_str(&format!(" · {output} (exit 0)"));
            }
            c.history
                .log(&entry, outcome == "done", c.recorder.marker())?;
            return Ok(json!(true));
        }
        "host:web" => {
            ensure!(
                matches!(role, Role::Host | Role::Local)
                    && c.s.owner
                    && !c.s.paused
                    && system::safe()
                    && c.s.grants["interact"] == true
                    && text.len() <= 2048
            );
            let url = tauri::Url::parse(text)?;
            ensure!(
                url.username().is_empty()
                    && url.password().is_none()
                    && url.fragment().is_none()
                    && url.query().is_none()
                    && (url.scheme() == "https"
                        || url.scheme() == "http"
                            && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")))
            );
            web::node()?;
            c.s.test_site = Some(url.to_string());
            return Ok(json!(true));
        }
        "files:save" => {
            if !(matches!(role, Role::Host | Role::Helper)
                && c.s.owner
                && !c.s.paused
                && system::safe()
                && a[1] == c.s.turn
                && string(&a[1]).len() == 36)
            {
                c.s.parcel = None;
                bail!("Transfer unavailable")
            }
            return Ok(json!(parcel::write(
                &mut c.s.parcel,
                &a[0],
                &dirs::download_dir().context("No Downloads folder")?
            )?));
        }
        "app:copy" => {
            arboard::Clipboard::new()?.set_text(text)?;
        }
        "devices:home" => {
            return Ok(c
                .devices
                .home(a[0] == true)
                .unwrap_or_else(|_| json!({"locked":true,"devices":[],"warning":"Secure storage unavailable. Existing records preserved."})));
        }
        "devices:forget" => {
            ensure!(role == Role::Idle);
            return Ok(json!(c.devices.forget(&a[0])?));
        }
        "updates:status" => return Ok(c.update.clone()),
        ch if ch.starts_with("history:") => return c.history.handle(ch, a),
        "answer" => c.answer(
            a[0].as_u64().context("Missing id")?,
            false,
            if a[2].is_string() {
                Err(anyhow!("{}", string(&a[2])))
            } else {
                Ok(a[1].clone())
            },
        ),
        "banner:drag" => window.start_dragging()?,
        "banner:ready" if window.label() == "banner" => c.banner_ready = true,
        "banner:focus" => {
            show_main(app)?;
            if a[0] == true {
                emit(app, "host:showSharing", V::Null)
            }
        }
        "banner:collapse" => {
            c.s.collapsed = a[0] == true;
            c.banner(app)?
        }
        "banner:end" | "host:cancel" | "host:end"
            if matches!(role, Role::Host | Role::Local | Role::Inviting) =>
        {
            c.end(app);
            if ch == "banner:end" {
                emit(app, "host:forceEnd", V::Null)
            }
        }
        "helper:end" if matches!(role, Role::Joining | Role::Helper) => c.end(app),
        // Stop on the sign of a linked computer that works here while the person helps somebody.
        "banner:end" => c.close_side(),
        "host:end" | "host:cancel" | "helper:end" => {}
        "host:invite" => {
            ensure!(role == Role::Idle, "Cannot invite during another session");
            let (key, code) = if a[0].is_null() {
                auth::Invite::generate()
            } else {
                c.s.saved = c.devices.get(&a[0], "host")?;
                (devices::invite(&c.s.saved)?, String::new())
            };
            let v = json!({"invite":code,"peerId":key.peer,"expiresAt":key.expires});
            c.s.role = Role::Inviting;
            c.s.invite = Some(key);
            return Ok(v);
        }
        "host:check" if role == Role::Inviting => {
            let key = c.s.invite.as_mut().context("No invite")?;
            return if key.verify("helper", text, string(&a[1])) {
                let code = key.code(text)?;
                let mut result = json!({"ok":true,"code":code});
                // A computer that says who it is can be remembered, and may be known already.
                if let Some(who) = links::proven(&a[2], text, "helper") {
                    let lets = links::lets_now(string(&who["id"]));
                    result["link"] =
                        json!({"name":who["name"],"lets":lets,"grants":links::as_grants(&lets)});
                    c.s.link = who;
                }
                if !c.s.saved.is_null() {
                    result["saved"] =
                        json!({"name":c.s.saved["name"],"grants":grants(&c.s.saved["grants"])})
                }
                Ok(result)
            } else {
                Ok(
                    json!({"ok":false,"reason":"Invalid or expired invite","inviteClosed":!key.live()}),
                )
            };
        }
        "host:approve" if role == Role::Inviting => {
            let proof = match c.s.invite.take().context("No invite")?.approve(text) {
                Ok(p) => p,
                Err(e) => {
                    c.end(app);
                    return Err(e);
                }
            };
            if grants(&a[2])["terminal"] != true {
                c.s.project = None;
            }
            c.reset(app);
            c.s.role = Role::Host;
            // What they do in a help session is for nobody else.
            follow::forget(|_| true);
            system::presence(app, true);
            c.s.name = peer_name(
                c.s.saved["name"].as_str().unwrap_or(string(&a[1])),
                "Helper",
            );
            c.s.grants = grants(&a[2]);
            if c.s.grants["files"] == true {
                files::prime();
            }
            if let Err(e) = c.banner(app) {
                c.end(app);
                return Err(e);
            }
            let mut reply = json!({"proof":proof,"grants":c.s.grants});
            let link = c.s.link.clone();
            let mut may = links::from_grants(&c.s.grants);
            if link.is_object() {
                reply["link"] = links::card(text, "host")?;
            }
            if link.is_object() && a[3] == true && !may.is_null() {
                may["start"] = json!(true);
                reply["link"]["lets"] = links::lets(&may);
                match links::remember(app, &link, None, Some(may)) {
                    // One way of remembering is enough: the saved device was the older one.
                    Ok(()) => {
                        let old = c.s.saved["id"].clone();
                        let _ = c.devices.forget(&old);
                        c.s.saved = V::Null;
                    }
                    Err(_) => reply["saveFailed"] = json!(true),
                }
            } else if !c.s.saved.is_null() {
                reply["deviceId"] = c.s.saved["id"].clone()
            } else if a[3] == true {
                let secret = hex::encode(rand::random::<[u8; 32]>());
                let name = c.s.name.clone();
                let g = c.s.grants.clone();
                match c.devices.remember("host", &name, &secret, &g) {
                    Ok(id) => {
                        reply["deviceId"] = id;
                        reply["pairSecret"] = json!(secret)
                    }
                    Err(_) => reply["saveFailed"] = json!(true),
                }
            }
            if !c.s.saved.is_null() && !reply["deviceId"].is_null() {
                let g = c.s.grants.clone();
                if c.devices.refresh(&reply["deviceId"], "host", &g).is_err() {
                    reply["saveFailed"] = json!(true);
                }
            } else if !reply["deviceId"].is_null() {
                c.s.saved = json!({"id":reply["deviceId"]});
            }
            let name = c.s.name.clone();
            if c.history.begin(&name, reply["deviceId"].as_str()).is_err() {
                emit(app, "history:warning", V::Null)
            }
            return Ok(reply);
        }
        "helper:join" => {
            ensure!(role == Role::Idle);
            let key = if a[1].is_null() {
                auth::Invite::parse(text)?
            } else {
                c.s.saved = c.devices.get(&a[1], "helper")?;
                devices::invite(&c.s.saved)?
            };
            let v = json!({"peerId":key.peer,"name":c.s.saved["name"]});
            c.s.invite = Some(key);
            c.s.role = Role::Joining;
            // The live window of the session before shows somebody else's name.
            live::close(app, None);
            return Ok(v);
        }
        "helper:proof" if role == Role::Joining => {
            let key = c.s.invite.as_ref().context("No invite")?;
            return Ok(
                json!({"proof":key.proof("helper",text)?,"code":key.code(text)?,"link":links::card(text,"helper").ok()}),
            );
        }
        "helper:verifyHost" if role == Role::Joining => {
            if !c
                .s
                .invite
                .take()
                .context("No invite")?
                .verify("host", text, string(&a[1]))
            {
                c.end(app);
                return Ok(json!(false));
            }
            c.reset(app);
            c.s.role = Role::Helper;
            c.s.grants = grants(&a[3]);
            let name = peer_name(
                c.s.saved["name"].as_str().unwrap_or(string(&a[2])),
                "Remote computer",
            );
            c.s.name = name.clone();
            let mut reply = json!({});
            let uses = links::lets(&a[6]["lets"]);
            if let Some(who) = links::proven(&a[6], text, "host")
                && !uses.is_null()
                && links::remember(app, &who, Some(uses), None).is_ok()
            {
                let old = c.s.saved["id"].clone();
                let _ = c.devices.forget(&old);
                c.s.saved = V::Null;
                reply["linked"] = json!(true);
            } else if !c.s.saved.is_null() {
                reply["deviceId"] = c.s.saved["id"].clone()
            } else if a[5] == true
                && a[4].is_string()
                && let Ok(id) = c.devices.remember("helper", &name, string(&a[4]), &V::Null)
            {
                reply["deviceId"] = id
            }
            if !c.s.saved.is_null()
                && c.devices
                    .refresh(&reply["deviceId"], "helper", &V::Null)
                    .is_err()
            {
                reply["saveFailed"] = json!(true);
            }
            if c.history.begin(&name, reply["deviceId"].as_str()).is_err() {
                emit(app, "history:warning", V::Null)
            }
            return Ok(reply);
        }
        "helper:stage" => c.s.stage = a[0].clone(),
        "helper:respond" if role == Role::Helper => c.answer(
            a[0].as_u64().context("Bad id")?,
            true,
            if a[1]["ok"] == true {
                Ok(a[1]["result"].clone())
            } else {
                Err(anyhow!("{}", string(&a[1]["error"])))
            },
        ),
        "helper:screen" if role == Role::Helper => c.s.screen = a[0].clone(),
        "host:grants" | "helper:grants" | "host:connection" | "helper:connection"
        | "host:control" | "helper:control" => {
            let helper = ch.starts_with("helper:");
            ensure!(c.s.active() && helper == (role == Role::Helper));
            if ch.ends_with(":grants") {
                let before = c.s.grants.clone();
                c.s.grants = grants(&a[0]);
                if c.s.grants["terminal"] != true {
                    c.s.project = None;
                }
                if role == Role::Host && c.s.grants["files"] == true && before["files"] != true {
                    files::prime();
                }
                let reduced = ["view", "interact", "terminal", "terminalSession", "files"]
                    .iter()
                    .any(|k| before[*k] == true && c.s.grants[*k] != true);
                if before["files"] == true && c.s.grants["files"] != true {
                    c.s.gate = Default::default();
                    c.s.uploads = Default::default();
                }
                if reduced {
                    c.engine.revoke();
                    c.recorder.finish(app, true);
                    c.capture.stop(app);
                    c.overlay(app, true);
                }
                if role == Role::Host && !c.s.saved.is_null() {
                    let id = c.s.saved["id"].clone();
                    let current = c.s.grants.clone();
                    if c.devices.refresh(&id, "host", &current).is_err() {
                        emit(app, "devices:warning", V::Null);
                    }
                }
                if !reduced {
                    c.banner(app)?;
                    return Ok(if helper {
                        json!(true)
                    } else {
                        c.s.grants.clone()
                    });
                }
            } else if ch.ends_with(":connection") {
                ensure!(matches!(text, "live" | "reconnecting"));
                c.s.paused = text != "live";
                if helper && !c.s.paused {
                    c.s.grants = grants(&a[1])
                }
            } else {
                let owner = a[0].as_bool().context("Invalid control")?;
                ensure!(owner || !c.s.paused);
                if helper {
                    uuid::Uuid::parse_str(string(&a[1]))?;
                    c.s.turn = a[1].clone()
                } else if owner == c.s.owner {
                    return Ok(V::Null);
                } else {
                    c.s.turn = json!(uuid::Uuid::new_v4().to_string())
                }
                if (role == Role::Local && c.capture.recording) || (helper && a[2] == "recording") {
                    c.recorder.handoff(app, owner)
                } else {
                    c.recorder.finish(app, true)
                }
                c.capture.handoff(app, owner);
                if !owner && c.s.repair_status["result"] == "requested" {
                    c.s.repair_status["result"] = json!("unconfirmed");
                }
                if !owner {
                    c.s.repair_late_until = None;
                }
                c.s.owner = owner;
                if helper {
                    c.s.screen = if owner { json!("off") } else { a[2].clone() }
                }
                if matches!(role, Role::Host | Role::Local) && !c.s.quiet {
                    system::presence(app, !owner)
                }
                if !helper {
                    emit(
                        app,
                        "host:controlChanged",
                        json!({"local":owner,"turn":c.s.turn,"screen":c.capture.state()}),
                    )
                }
            }
            if !ch.ends_with(":control") {
                if !ch.ends_with(":grants") {
                    c.recorder.finish(app, true);
                    c.capture.stop(app);
                }
                c.s.screen = json!("off");
                emit(app, "host:screen", json!("off"))
            }
            let site = if ch == "host:control" && !c.s.owner {
                c.s.test_site.take()
            } else {
                None
            };
            c.reset_to(app, site);
            c.banner(app)?;
            return Ok(if helper {
                json!(true)
            } else {
                c.s.grants.clone()
            });
        }
        "internet:start" => {
            ensure!(c.network.as_ref().is_ok_and(|v| v == &json!({})));
            let id = string(&a[1]);
            ensure!(
                id.len() == 32
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            );
            ensure!(matches!(
                (text, role),
                ("host", Role::Inviting) | ("helper", Role::Joining)
            ));
            let seed =
                c.s.invite
                    .as_ref()
                    .context("No dial")?
                    .sign("Zoop/QUIC/1", id)?;
            c.s.dial = Some(relay::Dial::start(
                app.clone(),
                id.to_owned(),
                seed,
                text == "host",
            ));
            return Ok(json!(true));
        }
        "internet:close" | "internet:write" => {
            if let Some(d) = &c.s.dial
                && d.id == text
            {
                let data = string(&a[1]);
                if ch == "internet:close"
                    || data.len() > 61000
                    || d.send.try_send(data.into()).is_err()
                {
                    c.s.dial = None;
                    emit(app, "internet:event", json!({"id":text,"closed":true}))
                }
            }
        }
        _ => bail!("Unavailable in this build: {ch}"),
    };
    Ok(V::Null)
}
/// What the person says about linked computers in the window of Zoop. Agents have no way here.
async fn link_window(app: &App, ch: &str, a: &V) -> Result<V> {
    let id = string(&a[0]);
    match ch {
        "list" => {
            let mut v = links::list(app, a[0] == true).await?;
            v["startup"] = json!(startup::on());
            v["awake"] = json!(startup::awake_wanted());
            Ok(v)
        }
        "code" => links::show_code(app).await,
        "hide" => {
            links::give_up(app);
            Ok(V::Null)
        }
        "reply" => {
            links::reply(app, &a[0])?;
            Ok(V::Null)
        }
        "add" => links::add(app, id, &a[1]).await,
        "change" => {
            links::change(app, id, &a[1])?;
            startup::stay(app);
            Ok(V::Null)
        }
        "forget" => {
            links::forget(app, id).await?;
            Ok(V::Null)
        }
        "startup" => {
            startup::set(a[0] == true)?;
            Ok(json!(startup::on()))
        }
        "watch" => {
            let want = match a[1] == true {
                true => live::Wanted::Control,
                false => live::Wanted::Look,
            };
            links::show_screen(app, id, want).await?;
            Ok(V::Null)
        }
        "awake" => {
            startup::set_awake(a[0] == true)?;
            Ok(json!(startup::awake_wanted()))
        }
        _ => bail!("Unavailable in this build: links:{ch}"),
    }
}
fn command() -> Result<V> {
    Ok(
        json!({"command":cli::installed_app()?,"args":[format!("--user-data-dir={}",profile()?.display()),"--mcp"]}),
    )
}
const APP_NAME: &str = "Zoop";
/// What this Mac still lacks for the request. With `ask`, shows macOS's own prompt
/// once and opens the exact System Settings pane, at most once a minute.
fn missing_permissions(screen: bool, ask: bool) -> Vec<&'static str> {
    #[cfg_attr(not(target_os = "macos"), allow(unused_mut))]
    let mut missing = vec![];
    #[cfg(target_os = "macos")]
    {
        if !accessible() {
            missing.push("Accessibility");
        }
        if screen && !capture::screen_access() {
            missing.push("Screen Recording");
        }
        static ASKED: Mutex<Option<std::time::Instant>> = Mutex::new(None);
        let mut asked = ASKED.lock().unwrap();
        if ask
            && !missing.is_empty()
            && asked.is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(60))
        {
            *asked = Some(std::time::Instant::now());
            if missing[0] == "Accessibility" {
                unsafe extern "C" {
                    fn zoop_request_access();
                }
                unsafe { zoop_request_access() }
                let _ = std::process::Command::new("/usr/bin/open")
                    .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
                    .spawn();
            } else {
                let _ = request_screen();
            }
        }
    }
    let _ = (screen, ask);
    missing
}
/// Which macOS this is, such as (27, 3).
fn macos() -> (u32, u32) {
    static VERSION: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    *VERSION.get_or_init(|| {
        if cfg!(windows) {
            return (0, 0);
        }
        let out = std::process::Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .output();
        let text = out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
        let text = text.unwrap_or_default();
        let mut parts = text.trim().split('.').map(|p| p.parse().unwrap_or(0));
        (parts.next().unwrap_or(0), parts.next().unwrap_or(0))
    })
}
/// The page name the owner actually sees in System Settings on this macOS.
fn settings_page(permission: &str, macos: (u32, u32)) -> String {
    let page = match permission {
        // The page called Accessibility is another one there, and it takes only screen readers.
        "Accessibility" if macos >= (27, 3) => "System & App Protection Override",
        "Accessibility" if macos.0 == 27 => "Device Control and Data Access",
        "Screen Recording" if macos.0 >= 15 => "Screen & System Audio Recording",
        p => p,
    };
    format!("Privacy & Security → {page}")
}
/// What the owner has to do on that page. Since macOS 27.3 a new app is not in the list by itself.
fn settings_steps(permission: &str, macos: (u32, u32)) -> &'static str {
    if permission == "Accessibility" && macos >= (27, 3) {
        "click +, choose Zoop, then Override System Protections (not Choose Apps), OK beside each \
         item, Allow, and enter the password of the Mac"
    } else {
        "turn on Zoop in the list"
    }
}
/// The owner let Zoop control some apps only, and the step was for another one.
fn only_some(e: anyhow::Error) -> anyhow::Error {
    if access() != 1 || !format!("{e:#}").contains("PERM_DENIED") {
        return e;
    }
    anyhow!(
        "On this Mac {APP_NAME} may control only the apps that its owner chose, and this is another one. \
         Ask the owner to open System Settings → {}, select {APP_NAME}, click −, and add it again: {}. (PERM_DENIED)",
        settings_page("Accessibility", macos()),
        settings_steps("Accessibility", macos())
    )
}
fn permission_error(missing: &[&str], local: bool, opened: bool) -> anyhow::Error {
    let list = missing.join(" and ");
    let steps = settings_steps(missing[0], macos());
    if local {
        let restart = if missing.contains(&"Screen Recording") {
            format!(
                " If macOS offers Quit & Reopen, choose it; {APP_NAME} reopens in the background."
            )
        } else {
            String::new()
        };
        let page = settings_page(missing[0], macos());
        let place = if opened {
            format!("I opened System Settings → {page}")
        } else {
            format!("It is in System Settings → {page}")
        };
        anyhow!(
            "{APP_NAME} needs {list} on this Mac. {place}. Stop and ask the owner to do this there, \
             once: {steps}.{restart} Then run `zoop local permissions --wait` and continue. Never work \
             around this with AppleScript, screenshots or other tools. (PERMISSION_NEEDED)"
        )
    } else {
        anyhow!(
            "The other computer's Zoop needs {list}. Its System Settings page is open on their screen: \
             ask the person to do this there, once: {steps}. Then check remote_session again. (PERMISSION_NEEDED)"
        )
    }
}
/// Which apps macOS lets Zoop control: 0 none, 1 only those the owner chose, 2 all.
#[cfg(target_os = "macos")]
fn access() -> i32 {
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn zoop_access() -> i32;
    }
    unsafe { zoop_access() }
}
#[cfg(windows)]
fn access() -> i32 {
    2
}
fn accessible() -> bool {
    access() > 0
}
/// The same for the window.
fn reading() -> V {
    match access() {
        1 => json!("some"),
        n => json!(n > 1),
    }
}
fn origin(label: &str, url: &tauri::Url) -> bool {
    (if cfg!(windows) {
        url.scheme() == "http" && url.host_str() == Some("tauri.localhost")
    } else {
        url.scheme() == "tauri" && url.host_str() == Some("localhost")
    }) && url.port().is_none()
        && (matches!(
            (label, url.path()),
            ("main", "/" | "/index.html") | ("banner", "/banner.html")
        ) || live::is_window(label) && url.path() == "/live.html")
}
fn start() -> Result<()> {
    let args: Vec<_> = std::env::args()
        .skip(1)
        .enumerate()
        .filter_map(|(i, s)| (!(i == 0 && s.starts_with("--user-data-dir="))).then_some(s))
        .collect();
    ensure!(
        !args.iter().any(|s| matches!(
            s.trim()
                .trim_start_matches(['-', '/'])
                .split('=')
                .next()
                .unwrap()
                .to_lowercase()
                .as_str(),
            "remote-debugging-port" | "remote-debugging-pipe" | "remote-allow-origins"
        )),
        "Remote debugging refused"
    );
    // Runs for itself, so nothing of it stays in memory.
    #[cfg(windows)]
    if args.first().is_some_and(|a| a.starts_with("--words")) {
        if let [_, id, pid] = args.as_slice() {
            println!("{}", windows::words(id.parse()?, pid.parse()?)?);
        }
        return Ok(());
    }
    // `--background` starts the app for a local agent without showing its window.
    let background = args.len() == 1 && args[0] == "--background";
    if !args.is_empty() && !(args.len() == 1 && args[0] == "open") && !background {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn AttachConsole(pid: u32) -> i32;
            }
            unsafe {
                AttachConsole(u32::MAX);
            }
        }
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let a = if args[0] == "--cli" {
            &args[1..]
        } else {
            &args[..]
        };
        if a.first().is_some_and(|s| s == "import-pairings") {
            ensure!(
                a.len() == 2
                    && std::env::args()
                        .nth(1)
                        .is_some_and(|s| s.starts_with("--user-data-dir=")),
                "Choose an explicit target profile and migration file"
            );
            return devices::import(Path::new(&a[1]));
        }
        if a.first().is_some_and(|s| s == "import-backup") {
            ensure!(a.len() == 3, "import-backup SOURCE NEW_DIRECTORY");
            return migration::import(Path::new(&a[1]), Path::new(&a[2]));
        }
        if a.first().is_some_and(|s| s == "verify-package") {
            return update::verify(&a[1..]);
        }
        cli::hand_over()?;
        return rt.block_on(cli::run(a));
    }
    ensure!(
        !std::env::vars_os().any(|(k, _)| k
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("WEBVIEW2_")),
        "External WebView configuration refused"
    );
    let dir = profile()?;
    if !dir.try_exists()? {
        fs::create_dir_all(&dir)?
    }
    ensure!(
        dir.symlink_metadata()?.is_dir() && !dir.join("Local State").exists(),
        "Use an isolated profile"
    );
    if upgrade::bootstrap(&dir)? {
        return Ok(());
    }
    let network = match fs::read(dir.join("network.json")) {
        Ok(b) => serde_json::from_slice(&b).map_err(|_| "Invalid network.json".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({})),
        Err(_) => Err("Cannot read network.json".into()),
    };
    let binary = engine_binary();
    let core = Core {
        side: None,
        engine: Arc::new(engine::Engine::new(binary.clone())),
        binary,
        network,
        seq: 0,
        recorder: Default::default(),
        capture: Default::default(),
        epoch: 0,
        pending: HashMap::new(),
        s: Session::default(),
        devices: Default::default(),
        history: Default::default(),
        ready: false,
        banner_ready: false,
        used: std::time::Instant::now(),
        picking_folder: false,
        repairing: false,
        endpoint: None,
        update: json!({"phase":"idle"}),
    };
    let builder = tauri::Builder::default();
    // Windows: opening Zoop again shows the running, possibly hidden, window. One with a profile
    // of its own is another Zoop.
    #[cfg(windows)]
    let builder = if dir == usual_profile()? {
        builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            let _ = show_main(app);
        }))
    } else {
        builder
    };
    builder
        .manage(Mutex::new(core))
        .manage(links::Links::default())
        .plugin(
            tauri::plugin::Builder::<tauri::Wry>::new("navigation")
                .on_navigation(|w, u| origin(w.label(), u))
                .build(),
        )
        .invoke_handler(tauri::generate_handler![bridge])
        .setup(move |app| {
            system::install();
            if let Ok(p) = profile() {
                tidy::recall(p.join("opened.json"));
            }
            if background {
                hide_main(app.handle());
                #[cfg(windows)]
                tray(app.handle())?;
            } else {
                show_main(app.handle())?;
            }
            let a = app.handle().clone();
            let pulse_app = a.clone();
            tauri::async_runtime::spawn(async move {
                let mut timer = tokio::time::interval(Duration::from_nanos(1_000_000_000 / 12));
                timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    timer.tick().await;
                    let state = pulse_app.state::<State>();
                    let recording = {
                        let c = state.lock().unwrap();
                        let on = c.capture.ready && c.capture.recording;
                        if on && c.s.authorize(c.s.role, "visual").is_ok() {
                            emit(&pulse_app, "visual:pulse", V::Null);
                        }
                        on
                    };
                    if !recording {
                        tokio::time::sleep(Duration::from_millis(500)).await;
                    }
                }
            });
            let ep = tauri::async_runtime::block_on(ipc::serve(a.clone(), dir.clone()))?;
            a.state::<State>().lock().unwrap().endpoint = Some(ep);
            updater::start(a.clone(), &dir);
            links::wake(&a);
            startup::begin(&a);
            std::thread::spawn(skill::refresh);
            #[cfg(windows)]
            {
                let display_app = a.clone();
                tauri::async_runtime::spawn(async move {
                    let mut previous = None;
                    loop {
                        tokio::time::sleep(Duration::from_millis(750)).await;
                        let state = display_app.state::<State>();
                        let (layout, generation) = {
                            let c = state.lock().unwrap();
                            if !c.capture.ready && c.s.role != Role::Host {
                                previous = None;
                                continue;
                            }
                            (c.capture.layout.clone(), c.capture.generation)
                        };
                        let actual = tokio::task::spawn_blocking(capture::arm)
                            .await
                            .ok()
                            .and_then(Result::ok);
                        let mut c = state.lock().unwrap();
                        if previous != actual {
                            c.overlay(&display_app, true);
                            previous = actual.clone();
                        }
                        if c.capture.ready
                            && actual.as_ref() != Some(&layout)
                            && c.capture.generation == generation
                        {
                            c.recorder.finish(&display_app, true);
                            c.capture.stop(&display_app);
                            let _ = c.sync_screen(&display_app);
                        }
                    }
                });
            }
            tauri::async_runtime::spawn(async move {
                let mut looked = std::time::Instant::now();
                let mut glanced = looked;
                loop {
                    let state = a.state::<State>();
                    let idle = state.lock().unwrap().s.role == Role::Idle;
                    tokio::time::sleep(Duration::from_millis(if idle { 400 } else { 75 })).await;
                    if glanced.elapsed() > Duration::from_secs(1) && tidy::left_open() {
                        glanced = std::time::Instant::now();
                        let engine = state.lock().unwrap().engine.clone();
                        tokio::spawn(async move { engine.glance().await });
                    }
                    let tidy = looked.elapsed() > Duration::from_secs(20);
                    links::tick(&a, tidy);
                    if tidy {
                        looked = std::time::Instant::now();
                        rest(&a);
                        routines::arm(&a);
                        let old = Duration::from_secs(600);
                        recording::forget_pictures(&recording::pictures(), old);
                        let engine = state.lock().unwrap().engine.clone();
                        tokio::spawn(
                            async move { engine.leftovers(Duration::from_secs(20)).await },
                        );
                    }
                    let mut c = state.lock().unwrap();
                    system::poll(&a, &mut c);
                    c.engine.tick();
                    if c.s.parcel.as_ref().is_some_and(parcel::Part::expired) {
                        c.s.parcel = None;
                    }
                    if c.capture.expire_watch() && c.s.role == Role::Host {
                        let _ = c.banner(&a);
                    }
                    if c.s.expires > 0 && now() >= c.s.expires {
                        c.end(&a);
                        emit(&a, "host:forceEnd", V::Null)
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|w, event| {
            if live::is_window(w.label()) {
                match event {
                    tauri::WindowEvent::CloseRequested { .. } => {
                        live::closing(w.app_handle(), w.label());
                    }
                    tauri::WindowEvent::Destroyed => live::gone(w.app_handle(), w.label()),
                    _ => {}
                }
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                // On a Mac, or on Windows with a tray icon, closing the window keeps Zoop
                // running for local agents. Quit ends it.
                if (cfg!(target_os = "macos") || w.app_handle().tray_by_id("zoop").is_some())
                    && w.label() == "main"
                {
                    api.prevent_close();
                    hide_main(w.app_handle());
                    return;
                }
                w.app_handle().exit(0)
            }
        })
        .build(tauri::generate_context!())?
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                let _ = show_main(app);
            }
            // The last window went to rest. Zoop itself stays for the agents.
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
            {
                api.prevent_exit();
                return;
            }
            if matches!(event, tauri::RunEvent::ExitRequested { .. }) {
                let a = app.clone();
                let state = a.state::<State>();
                if let Ok(mut c) = state.try_lock() {
                    c.recorder.finish(&a, true);
                    c.engine.revoke();
                    c.history.revoke();
                    let _ = c.history.end();
                    c.endpoint.take();
                }
            }
        });
    Ok(())
}
fn main() {
    if let Err(e) = start() {
        // Started at login while it runs already: there is nothing left to do.
        if std::env::args().any(|a| a == "--background") && e.to_string() == "Profile in use" {
            return;
        }
        if std::env::args().any(|a| a == "--cli") {
            println!("{}", cli::error_json(&e));
        } else {
            eprintln!("{e:#}");
        }
        std::process::exit(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cli_errors_are_one_json_document() {
        let v: V = serde_json::from_str(&cli::error_json(&anyhow!(
            "Zoop needs Accessibility. (PERMISSION_NEEDED)\n\nusage"
        )))
        .unwrap();
        assert_eq!(v["error"]["code"], "PERMISSION_NEEDED");
        assert!(!v["error"]["message"].as_str().unwrap().contains("usage"));
        let v: V = serde_json::from_str(&cli::error_json(&anyhow!(
            r#"{{"code":"NO_MATCHING_WINDOW","apps":["Notes"]}}"#
        )))
        .unwrap();
        assert_eq!(v["error"]["apps"][0], "Notes");
        let v: V = serde_json::from_str(&cli::error_json(&anyhow!(
            r#"{{"ok":false,"error":{{"code":"STALE_REF"}},"candidates":{{}}}}"#
        )))
        .unwrap();
        assert_eq!(
            (v["error"]["code"].clone(), v["candidates"].is_object()),
            (json!("STALE_REF"), true)
        );
        let v: V = serde_json::from_str(&cli::error_json(&anyhow!(
            r#"{{"ok":false,"delivered":true,"completed":1,"error":{{"message":"Read failed (TREE_TOO_LARGE)"}}}}"#
        )))
        .unwrap();
        assert_eq!(
            (
                v["error"]["code"].clone(),
                v["completed"].clone(),
                v["delivered"].clone()
            ),
            (json!("TREE_TOO_LARGE"), json!(1), json!(true))
        );
        let v: V = serde_json::from_str(&cli::error_json(&anyhow!(
            r#"{{"ok":false,"step":2,"observed":"No match"}}"#
        )))
        .unwrap();
        assert_eq!(
            (v["error"]["code"].clone(), v["step"].clone()),
            (json!("STOPPED"), json!(2))
        );
        let v: V = serde_json::from_str(&cli::error_json(&anyhow!("plain"))).unwrap();
        assert_eq!(
            (v["ok"].clone(), v["error"]["code"].clone()),
            (json!(false), json!("FAILED"))
        );
    }
    #[test]
    fn peer_names() {
        assert_eq!(
            peer_name(" \nAnna\u{202e}  \u{2067} B  ", "Helper"),
            "Anna B"
        );
        assert_eq!(peer_name("\u{200D}\u{0}", "Helper"), "Helper");
        assert_eq!(peer_name(&"🚀".repeat(65), "Helper").chars().count(), 60);
    }
    #[test]
    fn scopes() {
        let mut s = Session {
            role: Role::Local,
            grants: grants(&json!({"interact":true,"terminalSession":true})),
            ..Default::default()
        };
        assert!(s.authorize(Role::Host, "click").is_err());
        assert!(s.authorize(Role::Local, "windows").is_ok());
        assert!(s.authorize(Role::Local, "shell").is_err());
        s.owner = true;
        assert!(s.authorize(Role::Local, "windows").is_err());
        assert_eq!(s.status(true)["grants"]["view"], false);
        s.owner = false;
        s.paused = true;
        assert!(s.authorize(Role::Local, "click").is_err());
        s.paused = false;
        s.grants = grants(&json!({"terminal":true}));
        assert!(s.authorize(Role::Local, "click").is_err());
        assert!(s.authorize(Role::Local, "terminal").is_ok());
        assert!(s.authorize(Role::Local, "shell").is_err());
        s.expires = now() - 1;
        assert!(s.authorize(Role::Local, "terminal").is_err())
    }
    #[test]
    fn origins() {
        for url in [
            "https://tauri.localhost/",
            "tauri://localhost.evil/",
            "http://127.0.0.1/",
            "tauri://localhost/banner.html",
        ] {
            assert!(!origin("main", &url.parse().unwrap()))
        }
        let base = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        let page = |p: &str| format!("{base}{p}").parse().unwrap();
        assert!(origin("live-12ab", &page("/live.html")) && origin("main", &page("/")));
        assert!(!origin("live-12ab", &page("/")) && !origin("main", &page("/live.html")));
    }
    #[test]
    fn history_lifetime() -> Result<()> {
        let mut h = history::History::default();
        h.begin("Synthetic", None)?;
        let dir = h.media()?;
        let (_, orphan) = recording::partial(&dir)?.keep()?;
        let other = dir.join("unrelated.part");
        fs::write(&other, b"untouched")?;
        history::recover_transfers()?;
        recording::forget_pictures(&recording::pictures(), Duration::ZERO);
        assert!(!orphan.exists() && other.exists());
        let base = format!("Zoop-{}", uuid::Uuid::new_v4());
        fs::write(h.media()?.join(format!("{base}.mp4")), b"fixture")?;
        h.log("setValue", true, json!({"base":base,"offsetMs":2345}))?;
        h.log("click", true, json!({"base":"absent","offsetMs":45}))?;
        h.end()?;
        let id = h.handle("history:list", &json!([]))?[0]["id"].clone();
        assert!(h.agent(0).is_err());
        h.handle("history:allow", &json!([id, true]))?;
        assert_eq!(h.agent(0)?["entries"][0]["text"], "setValue");
        let page = h.agent(0)?;
        assert_eq!(
            page["entries"][0]["playback"],
            json!({"file":format!("{base}.mp4"),"offsetMs":2345})
        );
        assert!(page["entries"][1].get("playback").is_none());
        assert!(page["entries"][0].get("marker").is_none());
        h.revoke();
        assert!(h.agent(0).is_err());
        assert!(h.handle("history:clear", &json!(["../"])).is_err());
        h.handle("history:clear", &json!([id]))?;
        assert_eq!(h.handle("history:list", &json!([]))?, json!([]));
        Ok(())
    }
}
#[test]
fn the_page_in_system_settings_by_macos() {
    let page = |v| settings_page("Accessibility", v);
    assert!(page((26, 5)).ends_with("→ Accessibility"));
    assert!(page((27, 2)).ends_with("→ Device Control and Data Access"));
    for v in [(27, 3), (27, 10), (28, 0)] {
        assert!(page(v).ends_with("→ System & App Protection Override"));
        assert!(settings_steps("Accessibility", v).contains("Override System Protections"));
        assert!(!settings_steps("Screen Recording", v).contains("Override"));
    }
    assert!(settings_steps("Accessibility", (27, 2)).starts_with("turn on"));
    // Agents elsewhere are told what is missing by these words.
    let text = permission_error(&["Accessibility"], true, false).to_string();
    assert!(text.contains("Accessibility") && text.ends_with("(PERMISSION_NEEDED)"));
}
