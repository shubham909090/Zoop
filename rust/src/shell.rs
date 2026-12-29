use crate::*;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};
use std::io::{Read, Write};
use tokio::sync::watch;

#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
    truncated: bool,
}
pub struct Shell {
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    id: String,
    busy: Arc<tokio::sync::Mutex<()>>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: std::sync::mpsc::SyncSender<Vec<u8>>,
    _master: Box<dyn portable_pty::MasterPty + Send>,
    out: Arc<Mutex<Output>>,
    last: std::time::Instant,
}
impl Drop for Shell {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            #[cfg(unix)]
            if let Some(pid) = self.child.process_id() {
                unsafe {
                    libc::kill(-(pid as i32), libc::SIGKILL);
                }
            }
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
impl Shell {
    pub fn expired(&self) -> bool {
        self.last.elapsed() >= Duration::from_secs(300)
    }
    fn open(project: Option<&Path>) -> Result<Self> {
        let pair = native_pty_system().openpty(PtySize {
            rows: 36,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })?;
        #[cfg(windows)]
        let mut cmd = CommandBuilder::new(windows::powershell()?);
        #[cfg(windows)]
        cmd.args(["-NoProfile", "-NoLogo"]);
        #[cfg(unix)]
        let mut cmd = CommandBuilder::new("/bin/zsh");
        #[cfg(unix)]
        cmd.arg("-f");
        cmd.env_clear();
        for (k, v) in engine::command_environment(project) {
            cmd.env(k, v)
        }
        cmd.cwd(dirs::home_dir().context("No home")?);
        let mut reader = pair.master.try_clone_reader()?;
        let mut sink_writer = pair.master.take_writer()?;
        #[allow(unused_mut)]
        let mut child = pair.slave.spawn_command(cmd)?;
        #[cfg(windows)]
        let job = match child
            .process_id()
            .context("Missing process")
            .and_then(windows::contain)
        {
            Ok(job) => job,
            Err(e) => {
                let _ = child.kill();
                return Err(e);
            }
        };
        let (writer, rx) = std::sync::mpsc::sync_channel::<Vec<u8>>(1);
        std::thread::spawn(move || {
            while let Ok(data) = rx.recv() {
                if sink_writer.write_all(&data).is_err() {
                    break;
                }
            }
        });
        let out = Arc::new(Mutex::new(Output::default()));
        let sink = out.clone();
        #[cfg(windows)]
        let mut answer = Some(writer.clone());
        std::thread::spawn(move || {
            let mut buf = [0; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut out = sink.lock().unwrap();
                out.bytes.extend_from_slice(&buf[..n]);
                // The console of Windows asks where the cursor is before it starts anything, and
                // waits for that. It is at the beginning.
                #[cfg(windows)]
                if answer.is_some()
                    && out.bytes.windows(4).any(|b| b == b"\x1b[6n")
                    && let Some(tell) = answer.take()
                {
                    let _ = tell.try_send(b"\x1b[1;1R".to_vec());
                }
                let len = out.bytes.len();
                if len > 65536 {
                    out.truncated = true;
                    out.bytes.drain(..len - 65536);
                }
            }
        });
        Ok(Self {
            #[cfg(windows)]
            _job: job,
            id: uuid::Uuid::new_v4().simple().to_string(),
            child,
            writer,
            _master: pair.master,
            out,
            last: std::time::Instant::now(),
            busy: Default::default(),
        })
    }
}
pub async fn run(
    shell: &Mutex<HashMap<String, Shell>>,
    r: &V,
    cancel: &watch::Sender<bool>,
    project: Option<&Path>,
) -> Result<V> {
    let mut watch = cancel.subscribe();
    let action = string(&r["action"]);
    let lane = match r.get("lane") {
        None => "",
        Some(v) => {
            let s = v.as_str().context("Invalid shell lane")?;
            ensure!(
                s.len() <= 32
                    && s.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)),
                "Invalid shell lane"
            );
            s
        }
    };
    let (id, _busy) = {
        let mut state = shell.lock().unwrap();
        ensure!(!*watch.borrow());
        state.retain(|_, s| !s.expired());
        if action == "open" {
            ensure!(!state.contains_key(lane), "Shell already open");
            ensure!(state.len() < 4, "Four terminals already open");
            let session = Shell::open(project)?;
            ensure!(!*watch.borrow(), "Shell revoked");
            state.insert(lane.to_owned(), session);
        }
        let s=state.get_mut(lane).filter(|s|action=="open" || r["id"]==s.id)
            .context("Interactive terminal expired or closed. Inspect previous work before opening another. Do not replay commands.")?;
        let busy = s
            .busy
            .clone()
            .try_lock_owned()
            .context("Terminal busy. Nothing was sent.")?;
        match action {
            "close" => {
                state.remove(lane);
                return Ok(json!({"ok":true,"closed":true}));
            }
            "line" => {
                let line = string(&r["line"]);
                ensure!(line.len() <= 4000 && !line.chars().any(char::is_control));
                engine::validate_command(line)?;
                s.writer
                    .try_send(format!("{line}\r").into_bytes())
                    .map_err(|_| anyhow!("Terminal busy. Nothing was sent."))?
            }
            "interrupt" => s
                .writer
                .try_send(vec![3])
                .map_err(|_| anyhow!("Terminal busy. Close the shell."))?,
            "read" | "open" => {}
            _ => bail!("Invalid shell action"),
        };
        s.last = std::time::Instant::now();
        (s.id.clone(), busy)
    };
    tokio::select! {_=watch.changed()=>bail!("Shell revoked"),_=tokio::time::sleep(Duration::from_millis(r["waitMs"].as_u64().unwrap_or(400).min(5000)))=>{}}
    let mut state = shell.lock().unwrap();
    let s = state
        .get_mut(lane)
        .filter(|s| s.id == id)
        .context("Shell closed")?;
    let output = std::mem::take(&mut *s.out.lock().unwrap());
    let text = String::from_utf8_lossy(&output.bytes);
    // Colours, places, and the name for the title bar.
    let text = regex::Regex::new(r"\x1b\[[0-?]*[ -/]*[@-~]|\x1b\][^\x07\x1b]*(\x07|\x1b\\)?")?
        .replace_all(&text, "");
    let text: String = text
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect();
    let exit = s.child.try_wait()?.map(|e| e.exit_code());
    if exit.is_some() {
        state.remove(lane);
    }
    Ok(
        json!({"ok":true,"id":id,"idleTimeoutMs":300000,"exitCode":exit,"output":text,"truncated":output.truncated}),
    )
}
#[cfg(test)]
#[tokio::test]
async fn a_terminal_answers() -> Result<()> {
    let shell = Mutex::new(HashMap::new());
    let (stop, _) = watch::channel(false);
    let ask = async |r: V| run(&shell, &r, &stop, None).await;
    let id = ask(json!({"action":"open","waitMs":2500})).await?["id"].take();
    let line = json!({"action":"line","id":id,"line":"echo ('ab'+'cd')","waitMs":1500});
    #[cfg(unix)]
    let line = {
        let mut line = line;
        line["line"] = json!("echo ab'c'd");
        line
    };
    let mut said = String::new();
    let mut step = line;
    for _ in 0..12 {
        let r = ask(step).await?;
        said += string(&r["output"]);
        if said.contains("abcd") {
            break;
        }
        step = json!({"action":"read","id":id,"waitMs":800});
    }
    assert!(said.contains("abcd"), "{said:?}");
    assert!(!said.contains("]0;"), "{said:?}");
    let closed = ask(json!({"action":"close","id":id})).await?;
    assert_eq!(closed["closed"], true);
    Ok(())
}
