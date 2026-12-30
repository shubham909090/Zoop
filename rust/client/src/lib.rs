//! Async SDK for the authenticated Zoop / Pairkite local bridge.
//! Pass an absolute profile explicitly. Reuse idle sockets only when advertised.
//! An ambiguous delivery never triggers a retry.
use anyhow::{Context, Result, ensure};
use serde_json::{Value as V, json};
use std::{fs, io::Read, path::Path, time::Duration};
fn string(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::time::timeout;
const FILE: &str = "agent-endpoint.json";
#[doc(hidden)]
pub fn private(path: &Path) -> Result<Vec<u8>> {
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    ensure!(path.symlink_metadata()?.is_file());
    let file = opts.open(path)?;
    let m = file.metadata()?;
    ensure!(m.is_file() && m.len() <= 1048576);
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            m.uid() == unsafe { libc::geteuid() } && m.mode() & 0o077 == 0,
            "Private file required"
        )
    }
    let mut bytes = Vec::new();
    file.take(1048577).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 1048576);
    Ok(bytes)
}
#[doc(hidden)]
pub async fn frame(stream: impl AsyncRead + Unpin, max: u64) -> Result<V> {
    let mut data = Vec::new();
    BufReader::new(stream.take(max + 1))
        .read_until(b'\n', &mut data)
        .await?;
    ensure!(
        data.last() == Some(&b'\n') && data.len() as u64 <= max,
        "Invalid frame"
    );
    Ok(serde_json::from_slice(&data)?)
}
#[doc(hidden)]
pub async fn send(mut stream: impl AsyncWrite + Unpin, v: &V) -> Result<()> {
    let mut bytes = serde_json::to_vec(v)?;
    bytes.push(b'\n');
    ensure!(bytes.len() <= 32 * 1024 * 1024);
    stream.write_all(&bytes).await?;
    Ok(())
}
#[cfg(unix)]
type Socket = tokio::net::UnixStream;
#[cfg(windows)]
type Socket = tokio::net::windows::named_pipe::NamedPipeClient;
struct Idle {
    path: String,
    runtime: tokio::runtime::Id,
    until: std::time::Instant,
    socket: Socket,
    id: u64,
}
static POOL: std::sync::Mutex<Vec<Idle>> = std::sync::Mutex::new(Vec::new());
static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Send one SDK request, for example `{"kind":"session"}`.
pub async fn call(profile: &Path, req: V) -> Result<V> {
    ensure!(profile.is_absolute());
    let ep: V = serde_json::from_slice(
        &private(&profile.join(FILE)).context("Open Zoop in the selected profile first")?,
    )?;
    let path = string(&ep["path"]);
    ensure!(string(&ep["token"]).len() == 64);
    let deadline = if req["kind"] == "session" {
        // It may have to look for a linked computer first.
        25 + req["waitMs"]
            .as_u64()
            .unwrap_or(0)
            .min(60000)
            .div_ceil(1000)
    } else {
        900
    };
    timeout(Duration::from_secs(deadline), async {
        let runtime = tokio::runtime::Handle::current().id();
        let reuse = ep["reuse"] == 1;
        let id = if reuse {
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        } else {
            1
        };
        let cached = if reuse {
            let mut pool = POOL.lock().unwrap();
            pool.retain(|item| item.until > std::time::Instant::now());
            pool.iter()
                .position(|i| i.path == path && i.runtime == runtime)
                .map(|i| pool.swap_remove(i).socket)
        } else {
            None
        };
        let mut socket = if let Some(socket) = cached {
            socket
        } else {
            #[cfg(unix)]
            let socket = tokio::net::UnixStream::connect(path).await?;
            #[cfg(windows)]
            let socket = {
                ensure!(path.starts_with(r"\\.\pipe\windowharbor-"));
                tokio::net::windows::named_pipe::ClientOptions::new().open(path)?
            };
            socket
        };
        send(
            &mut socket,
            &json!({"id":id,"request":req,"token":ep["token"]}),
        )
        .await?;
        let v = frame(&mut socket, 32 * 1024 * 1024).await?;
        ensure!(v["id"] == id && v["ok"] == true, "{}", string(&v["error"]));
        if reuse {
            let mut pool = POOL.lock().unwrap();
            if pool.len() < 4 {
                let duration = Duration::from_millis(2500);
                pool.push(Idle {
                    path: path.into(),
                    until: std::time::Instant::now() + duration,
                    runtime,
                    socket,
                    id,
                });
                tokio::spawn(async move {
                    tokio::time::sleep(duration).await;
                    POOL.lock().unwrap().retain(|i| i.id != id);
                });
            }
        }
        Ok(v["result"].clone())
    })
    .await?
}

/// Locate a client endpoint without sending any requests. An explicit profile
/// always wins. Never probe a second endpoint after a delivery failure.
pub fn discover() -> Result<std::path::PathBuf> {
    let flag = std::env::args().nth(1).and_then(|s| {
        s.strip_prefix("--user-data-dir=")
            .map(std::path::PathBuf::from)
    });
    if let Some(p) =
        flag.or_else(|| std::env::var_os("PAIRKITE_PROFILE").map(std::path::PathBuf::from))
    {
        ensure!(p.is_absolute(), "Absolute profile required");
        return Ok(p);
    }
    locate(&dirs::config_dir().context("Profile unavailable")?)
}
fn locate(root: &Path) -> Result<std::path::PathBuf> {
    let mut result = None;
    for name in ["Zoop", "Zoop Lab", "Pairkite", "WindowHarbor"] {
        let p = root.join(name);
        if p.join(FILE).try_exists()? {
            ensure!(p.symlink_metadata()?.is_dir(), "Invalid profile directory");
            ensure!(
                result.is_none(),
                "Multiple profiles found. Select PAIRKITE_PROFILE explicitly."
            );
            result = Some(p)
        }
    }
    result.context("Open Zoop or select PAIRKITE_PROFILE")
}
