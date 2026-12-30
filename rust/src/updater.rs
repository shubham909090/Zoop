// One shared job for Settings, the quick restart button and background checks.
use crate::*;

fn busy(phase: &V) -> bool {
    matches!(
        phase.as_str(),
        Some("checking" | "downloading" | "installing")
    )
}

fn show(app: &App, c: &mut Core, status: V) -> V {
    if c.update != status {
        c.update = status;
        emit(app, "updates:changed", c.update.clone());
    }
    c.update.clone()
}

pub async fn run(app: &App, apply: bool, background: bool) -> Result<V> {
    let dir = profile()?;
    let state = app.state::<State>();
    let views = app.get_webview_window("main").is_some();
    let (epoch, version) = {
        let mut c = state.lock().unwrap();
        if c.s.role != Role::Idle
            || links::at_work(app)
            || c.endpoint.is_none()
            || busy(&c.update["phase"])
            || (!apply && c.update["phase"] == "ready")
        {
            return Ok(c.update.clone());
        }
        if background
            && (views && !(c.ready && c.banner_ready)
                || !c.network.as_ref().is_ok_and(|n| n == &json!({})))
        {
            return Ok(c.update.clone());
        }
        let version = string(&c.update["version"]).to_owned();
        if apply {
            ensure!(c.update["phase"] == "ready");
            show(app, &mut c, json!({"phase":"installing","version":version}));
        } else {
            show(app, &mut c, json!({"phase":"checking"}));
        }
        (c.epoch, version)
    };
    let handle = app.clone();
    let root = dir.clone();
    let result = tokio::task::spawn_blocking(move || {
        if apply {
            upgrade::apply(&root, &version)?;
            return Ok(version);
        }
        upgrade::prepare(
            &root,
            true,
            |v, percent| {
                let state = handle.state::<State>();
                let mut c = state.lock().unwrap();
                ensure!(
                    c.epoch == epoch && c.s.role == Role::Idle && c.endpoint.is_some(),
                    "Paused"
                );
                if !v.is_empty()
                    && (c.update["phase"] != "downloading" || c.update["progress"] != percent)
                {
                    show(
                        &handle,
                        &mut c,
                        json!({"phase":"downloading","version":v,"progress":percent}),
                    );
                }
                Ok(())
            },
        )
    })
    .await
    .unwrap_or_else(|_| Err(anyhow!("Update worker stopped")));
    let mut c = state.lock().unwrap();
    let status = if c.epoch != epoch || c.s.role != Role::Idle || c.endpoint.is_none() {
        // A session can start and finish during a blocked network read.
        json!({"phase":"idle"})
    } else {
        match result {
            Ok(v) if v.is_empty() => json!({"phase":"current"}),
            Ok(v) if !apply => json!({"phase":"ready","version":v}),
            Ok(v) => {
                if upgrade::commit(&dir, &v).is_ok() {
                    if background {
                        // Installed while nobody had Zoop open: come back hidden.
                        let _ = fs::write(dir.join("Updates").join("hidden"), b"");
                    }
                    c.endpoint.take();
                    drop(c);
                    app.restart()
                }
                json!({"phase":"error","message":"Couldn’t save the update. Check free space and try again."})
            }
            Err(e) => json!({"phase":"error","message":upgrade::message(&e)}),
        }
    };
    Ok(show(app, &mut c, status))
}

pub fn start(app: App, dir: &Path) {
    let staged = upgrade::staged(dir);
    tauri::async_runtime::spawn(async move {
        let mut delay = if staged { 2 } else { 30 };
        loop {
            tokio::time::sleep(Duration::from_secs(delay)).await;
            delay = match run(&app, false, true).await {
                // Nobody has Zoop open: install now. Otherwise Settings offers a restart.
                Ok(s) if s["phase"] == "ready" => {
                    let open = app
                        .get_webview_window("main")
                        .is_some_and(|w| w.is_visible().unwrap_or(true));
                    if !open {
                        let _ = run(&app, true, true).await;
                    }
                    600
                }
                Ok(s) if s["phase"] == "current" => 6 * 3600,
                _ => 600,
            };
        }
    });
}
