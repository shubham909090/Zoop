//! Computers that are linked for good. Two people link them once, with a short code and one Allow.
//! After that each knows the other by its key, and says for itself what the other may do here.
//! Nothing is passed on: a computer that may use this one gets no way to those linked with this
//! one. No window has to be open for any of it, so a computer is there from the moment its user
//! logs in.
use crate::cli::simple::Simple;
use crate::*;
use iroh::endpoint::{Connection, Incoming, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, PublicKey, SecretKey, Signature};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::timeout;

const LINK: &[u8] = b"zoop/link/1";
const PAIR: &[u8] = b"zoop/pair/1";
const ASKS: usize = 2 << 20;
const ANSWERS: usize = 32 << 20;
const MANY: usize = 32;
const SECOND: Duration = Duration::from_secs(1);
/// The code is no use after this.
const CODE_LIVES: Duration = Duration::from_secs(600);
/// A yes for now ends when the other computer did nothing here for this long.
const NOW_LASTS: Duration = Duration::from_secs(1800);
/// After Stop nothing asks the person again for this long.
const STOP_LASTS: Duration = Duration::from_secs(300);
/// The line to a computer nobody uses here is closed after this long.
const REST: Duration = Duration::from_secs(600);
/// The sign that another computer works here stays this long after its last step.
const SIGN: Duration = Duration::from_secs(8);

/// What another computer may do. `null` is nothing at all.
pub fn lets(v: &V) -> V {
    let on = |k: &str| v[k] == true;
    let see = on("see") || on("apps");
    if !(see || on("files") || on("commands")) {
        return V::Null;
    }
    json!({"see":see,"apps":on("apps"),"files":on("files"),"commands":on("commands"),"ask":on("ask")})
}
/// The same in the words of a help session.
pub fn as_grants(lets: &V) -> V {
    let mut g = grants(
        &json!({"view":lets["see"],"interact":lets["apps"],"files":lets["files"],"terminal":lets["commands"],"terminalSession":lets["commands"]}),
    );
    g["files"] = json!(lets["files"] == true);
    g
}
/// What the person chose on the Allow screen of a help session, kept for the next time. Commands
/// they wanted to see one by one are not commands that run without them.
pub fn from_grants(g: &V) -> V {
    lets(
        &json!({"see":g["view"],"apps":g["interact"],"files":g["files"],"commands":g["terminalSession"]}),
    )
}
/// The book of linked computers: this one's key and name, and a row for each of the others.
fn file() -> Result<PathBuf> {
    Ok(profile()?.join("computers.json"))
}
struct Book(V);
impl Book {
    fn open() -> Result<Self> {
        let f = file()?;
        if !f.try_exists()? {
            return Ok(Self(json!({"computers":[]})));
        }
        let v: V = serde_json::from_slice(&ipc::private(&f)?)?;
        ensure!(v["computers"].is_array(), "computers.json is damaged");
        Ok(Self(v))
    }
    fn save(&self) -> Result<()> {
        ipc::save(&file()?, &self.0)
    }
    fn key(&mut self) -> Result<SecretKey> {
        if self.0["key"].is_null() {
            self.0["key"] = json!(hex::encode(rand::random::<[u8; 32]>()));
            self.save()?;
        }
        let bytes: [u8; 32] = hex::decode(string(&self.0["key"]))?
            .try_into()
            .ok()
            .context("computers.json is damaged")?;
        Ok(SecretKey::from_bytes(&bytes))
    }
    fn rows(&self) -> &[V] {
        self.0["computers"].as_array().map_or(&[], Vec::as_slice)
    }
    fn row(&self, id: &str) -> Option<&V> {
        self.rows().iter().find(|r| r["id"] == id)
    }
    fn row_mut(&mut self, id: &str) -> Option<&mut V> {
        let rows = self.0["computers"].as_array_mut()?;
        rows.iter_mut().find(|r| r["id"] == id)
    }
    /// Agents go by the name, so no two have the same one.
    fn free_name(&self, id: &str, name: &str) -> String {
        let taken = |n: &str| {
            let same = |r: &&V| r["id"] != id && string(&r["name"]).eq_ignore_ascii_case(n);
            self.rows().iter().any(|r| same(&r)) || is_here(n)
        };
        let more = (2..).map(|n| format!("{name} {n}"));
        std::iter::once(name.to_owned())
            .chain(more)
            .find(|n| !taken(n))
            .unwrap_or_default()
    }
    fn put(&mut self, id: &str, about: &V, uses: Option<V>, may: Option<V>) -> Result<()> {
        ensure!(
            self.row(id).is_some() || self.rows().len() < MANY,
            "{MANY} computers are linked already. Remove one first."
        );
        let name = self.free_name(id, &peer_name(string(&about["name"]), "Computer"));
        if self.row(id).is_none() {
            let rows = self.0["computers"].as_array_mut().context("No computers")?;
            rows.push(json!({"id":id,"name":name,"linked":now(),"uses":null,"lets":null}));
        }
        let row = self.row_mut(id).context("No computer")?;
        row["platform"] = json!(short(&about["platform"]));
        row["version"] = json!(short(&about["version"]));
        row["seen"] = json!(now());
        if let Some(v) = uses {
            row["uses"] = lets(&v);
        }
        if let Some(v) = may {
            row["lets"] = lets(&v);
        }
        self.save()
    }
}
fn short(v: &V) -> String {
    let fit = |c: &char| c.is_ascii_alphanumeric() || ".-".contains(*c);
    string(v).chars().filter(fit).take(24).collect()
}
fn is_here(name: &str) -> bool {
    let plain = name.trim().to_lowercase();
    matches!(
        plain.as_str(),
        "this computer"
            | "this one"
            | "this"
            | "here"
            | "local"
            | "localhost"
            | "this mac"
            | "this pc"
    )
}
/// How this computer calls itself to others.
pub fn my_name() -> String {
    static NAME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        #[cfg(target_os = "macos")]
        let name = std::process::Command::new("/usr/sbin/scutil")
            .args(["--get", "ComputerName"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok());
        #[cfg(windows)]
        let name = std::env::var("COMPUTERNAME").ok();
        peer_name(
            &name.unwrap_or_default(),
            if cfg!(windows) { "Windows PC" } else { "Mac" },
        )
    });
    NAME.clone()
}
fn about_me() -> V {
    json!({"name":my_name(),"platform":if cfg!(windows) {"win32"} else {"darwin"},"version":VERSION})
}
/// The computer with this name, or this id.
fn meant<'a>(rows: &'a [V], name: &str) -> Result<&'a V> {
    if let Some(row) = rows.iter().find(|r| r["id"] == name) {
        return Ok(row);
    }
    let want = name.trim().to_lowercase();
    let named = |r: &&V| string(&r["name"]).to_lowercase() == want;
    if let Some(row) = rows.iter().find(named) {
        return Ok(row);
    }
    // A Mac calls itself "Ann’s MacBook", and nobody types that mark.
    let plain = |s: &str| s.to_lowercase().replace(['’', '‘', '`'], "'");
    let mut alike = rows
        .iter()
        .filter(|r| plain(string(&r["name"])) == plain(&want));
    if let (Some(row), None) = (alike.next(), alike.next()) {
        return Ok(row);
    }
    // A part of a name may fit another computer after the next change, so it is not enough.
    let all: Vec<_> = rows.iter().map(|r| string(&r["name"])).collect();
    if all.is_empty() {
        bail!(
            "No computer is linked yet. On the other computer open Zoop and choose Show code, then run zoop computers add CODE here. (NO_COMPUTER)"
        );
    }
    bail!(
        "No linked computer is called \"{}\". There is: {}. Nothing was done. (NO_COMPUTER)",
        peer_name(name, "?"),
        all.join(", ")
    )
}

/// Another computer at work here.
#[derive(Clone)]
pub struct Guest {
    pub id: String,
    pub name: String,
    pub lets: V,
}
impl Guest {
    /// Agents of different computers never mix, and History says whose step it was.
    fn label(&self, agent: &str) -> String {
        let fit = |s: &str, n: usize| -> String {
            let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '-' };
            let s: String = s.chars().map(plain).collect();
            let s = s.trim_matches('-').to_owned();
            s.split('-')
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("-")
                .chars()
                .take(n)
                .collect()
        };
        let mark = &hex::encode(auth::mac(self.id.as_bytes(), "agent"))[..3];
        let name = fit(&self.name, 12);
        let agent = fit(agent, 14);
        let name = if name.is_empty() {
            "pc".to_owned()
        } else {
            name
        };
        match agent.as_str() {
            "" => format!("{name}.{mark}"),
            a => format!("{name}.{mark}.{a}"),
        }
    }
    pub fn need(&self, key: &str) -> Result<()> {
        let what = match key {
            "files" => "copying files",
            "commands" => "running commands",
            "see" => "seeing its windows",
            _ => "using its apps",
        };
        ensure!(
            self.lets[key] == true,
            "{} has not allowed {what}. Its user can turn that on in Zoop there, under Your computers. Nothing was done. (NOT_ALLOWED)",
            my_name()
        );
        Ok(())
    }
}
/// What a linked computer has going on here.
struct Work {
    engine: Arc<engine::Engine>,
    uploads: Arc<Mutex<files::Uploads>>,
    gate: files::Gate,
    last: Instant,
    busy: u32,
    doing: &'static str,
    /// The person said yes for now.
    yes: Option<Instant>,
    /// The person said no, or nothing, to the last question.
    no: Option<Instant>,
    /// One question at a time. What came in meanwhile goes by the same answer.
    asking: Arc<AsyncMutex<()>>,
    stopped: Option<Instant>,
    /// What the other computer has of this screen, and when it looked last.
    live: live::Shared,
    watched: Option<Instant>,
    /// The mouse and keyboard of the person there, and when they used them here last.
    hand: hand::Shared,
    by_hand: Option<Instant>,
    /// The agents there that follow what the person here does.
    follows: Vec<String>,
}
type Desk = (Arc<AsyncMutex<Simple>>, Instant);
#[derive(Default)]
pub struct Links {
    /// This computer's own address. It is open while another one may come in, or was used lately.
    home: AsyncMutex<Option<Endpoint>>,
    lines: Mutex<HashMap<String, (Connection, Instant)>>,
    dialing: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
    work: Mutex<HashMap<String, Work>>,
    desks: Mutex<HashMap<(String, String), Desk>>,
    had: Mutex<VecDeque<String>>,
    pairing: Mutex<Option<Pairing>>,
    /// The person does not wait for Allow on the other computer any more.
    enough: tokio::sync::Notify,
    sign: Mutex<Option<String>>,
}
struct Pairing {
    code: String,
    until: u64,
    task: tokio::task::JoinHandle<()>,
    /// The computer that has the code, and the way to tell it the answer.
    asks: Option<(V, oneshot::Sender<V>)>,
}
impl Drop for Pairing {
    fn drop(&mut self) {
        self.task.abort();
    }
}
static ONE: Mutex<()> = Mutex::new(());
/// The book is read again every time: it is small, and there is one truth.
fn book() -> Result<Book> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    Book::open()
}
fn changed<T>(f: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut Book::open()?)
}
fn links(app: &App) -> tauri::State<'_, Links> {
    app.state::<Links>()
}
fn told(app: &App) {
    emit(app, "links:changed", V::Null);
}

// ---------------------------------------------------------------- the line

async fn bind(key: SecretKey, alpn: &[u8]) -> Result<Endpoint> {
    Ok(Endpoint::builder(presets::N0)
        .secret_key(key)
        .alpns(vec![alpn.to_vec()])
        .bind()
        .await?)
}
/// This computer's address, open from now on.
async fn home(app: &App) -> Result<Endpoint> {
    let links = links(app);
    let mut home = links.home.lock().await;
    if let Some(ep) = home.as_ref().filter(|ep| !ep.is_closed()) {
        return Ok(ep.clone());
    }
    let ep = bind(changed(|b| b.key())?, LINK).await?;
    *home = Some(ep.clone());
    let (app, open) = (app.clone(), ep.clone());
    tokio::spawn(async move {
        while let Some(call) = open.accept().await {
            let app = app.clone();
            tokio::spawn(async move {
                let _ = come_in(app, call).await;
            });
        }
    });
    Ok(ep)
}
/// Is there a computer that may do something here?
pub fn open_to_others() -> bool {
    book().is_ok_and(|b| b.rows().iter().any(|r| !r["lets"].is_null()))
}
fn any() -> bool {
    book().is_ok_and(|b| !b.rows().is_empty())
}
/// Opens the address when there is a linked computer: one that may come in here, or that wants to
/// see whether this one is there.
pub fn wake(app: &App) {
    if any() {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            // Right after the login there may be no network yet.
            while home(&app).await.is_err() {
                tokio::time::sleep(SECOND * 20).await;
            }
        });
    }
}
async fn line(app: &App, id: &str, name: &str) -> Result<Connection> {
    let links = links(app);
    let open = || {
        let mut lines = links.lines.lock().unwrap();
        lines.retain(|_, (c, _)| c.close_reason().is_none());
        lines.get_mut(id).map(|(c, last)| {
            *last = Instant::now();
            c.clone()
        })
    };
    if let Some(c) = open() {
        return Ok(c);
    }
    let one = links
        .dialing
        .lock()
        .unwrap()
        .entry(id.to_owned())
        .or_default()
        .clone();
    let _one = one.lock().await;
    if let Some(c) = open() {
        return Ok(c);
    }
    let ep = home(app).await?;
    let to: PublicKey = id.parse().ok().context("computers.json is damaged")?;
    // Heard of a moment ago, but its address is not known yet: right after linking, or after it
    // was started. That is not offline.
    let lately = book()?.row(id).is_some_and(lately);
    let until = Instant::now() + SECOND * 12;
    let c = loop {
        let call = timeout(until - Instant::now(), ep.connect(to, LINK)).await;
        if let Ok(Ok(c)) = call {
            break c;
        }
        ensure!(
            lately && until > Instant::now() + SECOND * 2,
            "{}",
            offline(name)
        );
        tokio::time::sleep(SECOND).await;
    };
    links
        .lines
        .lock()
        .unwrap()
        .insert(id.to_owned(), (c.clone(), Instant::now()));
    Ok(c)
}
fn lately(row: &V) -> bool {
    now().saturating_sub(row["seen"].as_u64().unwrap_or(0)) < 120_000
}
fn offline(name: &str) -> String {
    format!(
        "{name} cannot be reached. It may be off, asleep or without internet, or Zoop does not run there. Nothing was done. (COMPUTER_OFFLINE)"
    )
}
fn hang_up(app: &App, id: &str) {
    if let Some((c, _)) = links(app).lines.lock().unwrap().remove(id) {
        c.close(0u32.into(), b"");
    }
}
/// This line is dead. Another step may have opened a new one meanwhile, and that one stays.
fn drop_line(app: &App, id: &str, dead: &Connection) {
    let links = links(app);
    let mut lines = links.lines.lock().unwrap();
    if lines
        .get(id)
        .is_some_and(|(c, _)| c.stable_id() == dead.stable_id())
    {
        lines.remove(id);
    }
    dead.close(0u32.into(), b"");
}
/// Waits as long as anything at all arrives from the other side. A slow line that is full of a
/// copy is busy, not dead.
async fn while_heard<T>(
    c: &Connection,
    quiet: Duration,
    most: Duration,
    work: impl Future<Output = Result<T>>,
) -> Result<T> {
    let began = Instant::now();
    let (mut heard, mut since) = (c.stats().udp_rx.datagrams, began);
    tokio::pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return done,
            _ = tokio::time::sleep(SECOND / 4) => {}
        }
        let now = c.stats().udp_rx.datagrams;
        if now != heard {
            (heard, since) = (now, Instant::now());
        }
        ensure!(
            since.elapsed() < quiet && began.elapsed() < most,
            "Nothing comes any more"
        );
    }
}
/// Steps go before pictures, and pictures before files.
fn urgency(v: &V) -> i32 {
    match (string(&v["do"]), string(&v["request"]["op"])) {
        ("hand", _) => 1,
        ("watch", _) => -1,
        (_, "files") => -2,
        _ => 0,
    }
}
async fn say(c: &Connection, v: &V) -> Result<RecvStream> {
    let (mut tx, mut rx) = c.open_bi().await?;
    tx.set_priority(urgency(v))?;
    tx.write_all(&serde_json::to_vec(v)?).await?;
    tx.finish()?;
    // It says at once that it has all of it. Until then nothing is done there.
    let mut got = [0];
    rx.read_exact(&mut got).await?;
    Ok(rx)
}
/// One request to a linked computer, and its answer. A line that died while the computer slept is
/// noticed before anything is done, and then there is a new one.
async fn ask(app: &App, id: &str, name: &str, mut v: V, wait: Duration) -> Result<V> {
    v["n"] = json!(uuid::Uuid::new_v4().simple().to_string());
    let mut got = None;
    for turn in 0..2 {
        let c = line(app, id, name).await?;
        let quiet = SECOND * if turn == 0 { 5 } else { 12 };
        match while_heard(&c, quiet, SECOND * 180, say(&c, &v)).await {
            Ok(rx) => {
                got = Some(rx);
                break;
            }
            Err(_) => drop_line(app, id, &c),
        }
    }
    let mut rx = got.with_context(|| {
        format!("{name} does not answer. Look at what is open there before you go on. (COMPUTER_OFFLINE)")
    })?;
    let lost = || {
        format!(
            "The connection to {name} was lost during this step, so it may be done or not. Look at the window again before you go on. (CONNECTION_LOST)"
        )
    };
    let bytes = timeout(wait, rx.read_to_end(ANSWERS))
        .await
        .with_context(lost)?
        .with_context(lost)?;
    let v: V = serde_json::from_slice(&bytes).with_context(lost)?;
    if let Some(e) = v["error"].as_str() {
        if e.contains("(NOT_LINKED)") {
            let _ = changed(|b| {
                if let Some(row) = b.row_mut(id) {
                    row["uses"] = V::Null;
                }
                b.save()
            });
            told(app);
        }
        bail!("{e}")
    }
    Ok(v["ok"].clone())
}
/// Another computer has called. Only its key says who it is.
async fn come_in(app: App, call: Incoming) -> Result<()> {
    let c = timeout(SECOND * 20, call).await??;
    let id = c.remote_id().to_string();
    let limit = Arc::new(tokio::sync::Semaphore::new(24));
    loop {
        let (tx, rx) = c.accept_bi().await?;
        let permit = limit.clone().acquire_owned().await?;
        let (app, id) = (app.clone(), id.clone());
        tokio::spawn(async move {
            let _permit = permit;
            let _ = hear(&app, &id, tx, rx).await;
        });
    }
}
async fn hear(app: &App, id: &str, tx: SendStream, rx: RecvStream) -> Result<()> {
    // Who is not linked gets no more than this line, and may not send much.
    let known = book()?.row(id).is_some();
    serve(tx, rx, if known { ASKS } else { 4096 }, async |v| {
        ensure!(
            known,
            "{} is not linked with this computer any more. Link them again. (NOT_LINKED)",
            my_name()
        );
        answer(app, id, &v).await
    })
    .await
}
async fn serve(
    mut tx: SendStream,
    mut rx: RecvStream,
    most: usize,
    answer: impl AsyncFnOnce(V) -> Result<V>,
) -> Result<()> {
    let v: V = serde_json::from_slice(&timeout(SECOND * 180, rx.read_to_end(most)).await??)?;
    tx.write_all(&[1]).await?;
    tx.set_priority(urgency(&v))?;
    let out = match answer(v).await {
        Ok(v) => json!({"ok":v}),
        Err(e) => json!({"error":format!("{e:#}")}),
    };
    tx.write_all(&serde_json::to_vec(&out)?).await?;
    tx.finish()?;
    let _ = tx.stopped().await;
    Ok(())
}

// ---------------------------------------------------------------- at work here

/// A request of a linked computer, on the computer it is for.
async fn answer(app: &App, id: &str, v: &V) -> Result<V> {
    match string(&v["do"]) {
        "hello" => {
            let row = changed(|b| {
                let same = b.row(id).is_some_and(|r| {
                    r["uses"] == lets(&v["lets"])
                        && r["version"] == v["me"]["version"]
                        && now().saturating_sub(r["seen"].as_u64().unwrap_or(0)) < 60_000
                });
                if !same {
                    // The name it had here first stays: agents know it by that one.
                    let mut me = v["me"].clone();
                    me["name"] = b.row(id).map(|r| r["name"].clone()).unwrap_or_default();
                    b.put(id, &me, Some(v["lets"].clone()), None)?;
                }
                b.row(id).cloned().context("Not linked")
            })?;
            told(app);
            let mut me = about_me();
            me["lets"] = row["lets"].clone();
            me["locked"] = json!(system::locked());
            me["accessibility"] = json!(accessible());
            me["live"] = json!(1);
            me["hand"] = json!(1);
            return Ok(me);
        }
        "bye" => {
            forget_row(app, id)?;
            return Ok(V::Null);
        }
        _ => {}
    }
    let row = book()?.row(id).cloned().context("Not linked")?;
    let guest = Guest {
        id: id.to_owned(),
        name: string(&row["name"]).to_owned(),
        lets: row["lets"].clone(),
    };
    ensure!(
        !guest.lets.is_null(),
        "{} does not let this computer use it. Its user can turn that on in Zoop there, under Your computers. (NOT_ALLOWED)",
        my_name()
    );
    if v["do"] == "watch" {
        return watched(app, guest, v).await;
    }
    if v["do"] == "hand" {
        return by_hand(app, guest, &v["hand"]).await;
    }
    // The same request twice: the first one was lost on the way back.
    if let Some(n) = v["n"].as_str() {
        let links = links(app);
        let mut had = links.had.lock().unwrap();
        ensure!(
            !had.iter().any(|h| h == n),
            "The answer to this step was lost on the way, so it may be done or not. Look at the window again before you go on. (CONNECTION_LOST)"
        );
        had.push_back(n.to_owned());
        if had.len() > 512 {
            had.pop_front();
        }
    }
    let (request, agent) = (&v["request"], string(&v["agent"]));
    let op = match string(&v["do"]) {
        "tool" => "apps",
        "agent" => string(&request["op"]),
        kind @ ("follow" | "routine") => kind,
        _ => bail!(
            "{} has an older Zoop that cannot do this. Update it there.",
            my_name()
        ),
    };
    let film =
        op == "visual" && !matches!(string(&request["action"]), "photo" | "point" | "gesture");
    ensure!(
        !film,
        "Recording needs a help session: ask the person there to choose Create invite in Zoop. To show your user the screen there live, use watch. (NEEDS_HELP_SESSION)"
    );
    let key = match op {
        "files" => "files",
        "terminal" | "shell" => "commands",
        "status" | "windows" | "snapshot" | "look" | "team" | "follow" => "see",
        "visual" if request["action"] == "photo" => "see",
        "apps" => match string(&v["name"]) {
            "read_window" | "list_windows" | "wait_for" | "screenshot" => "see",
            // It works on the files themselves, not in a window.
            "files" => "files",
            _ => "apps",
        },
        _ => "apps",
    };
    guest.need(key)?;
    allowed(app, &guest).await?;
    // That can have taken a while.
    still(app, &guest, &[key])?;
    let direct = matches!(op, "files" | "terminal" | "shell");
    ensure!(
        direct || !system::locked(),
        "{} is locked, so its apps cannot be used until its user unlocks it.{} (COMPUTER_LOCKED)",
        my_name(),
        match (guest.lets["commands"] == true, guest.lets["files"] == true) {
            (true, _) => " Commands and copying files still work.",
            (_, true) => " Copying files still works.",
            _ => "",
        }
    );
    let _busy = Busy::begin(app, &guest, activity_of(op, request));
    let label = guest.label(agent);
    let done = match string(&v["do"]) {
        "tool" => {
            let desk = desk(app, &guest, &label);
            let waited = Duration::from_millis(v["waited"].as_u64().unwrap_or(0).min(600_000));
            let sent = Instant::now()
                .checked_sub(waited)
                .unwrap_or_else(Instant::now);
            let mut desk = desk.lock().await;
            desk.spare_pictures(v["spare"] == true);
            let (text, picture, failed) = desk
                .call_sent(sent, string(&v["name"]), &v["arguments"])
                .await;
            Ok(json!({"text":theirs(&text),"picture":picture,"failed":failed}))
        }
        "follow" => followed(app, &guest, &label, request).await,
        "routine" => {
            let mut request = request.clone();
            request["agent"] = json!(label);
            routines::command(app, &request, Some(&guest)).await
        }
        _ if direct => alone(app, &guest, &label, request).await,
        _ => {
            let mut request = request.clone();
            request["agent"] = json!(label);
            let run = json!({"kind":"device","action":"run","command":{"kind":"engine","request":request}});
            agent_for(app.clone(), run, Some(guest)).await
        }
    };
    done.map_err(|e| anyhow!("{}", theirs(&e.to_string())))
}
/// What Zoop tells an agent on its own computer about a missing permission, for one elsewhere.
fn theirs(text: &str) -> String {
    if text.contains("(PERMISSION_NEEDED)") {
        let missing = ["Accessibility", "Screen Recording"];
        let missing: Vec<_> = missing.into_iter().filter(|m| text.contains(m)).collect();
        return permission_error(&missing, false, true).to_string();
    }
    text.to_owned()
}
pub fn desk(app: &App, guest: &Guest, label: &str) -> Arc<AsyncMutex<Simple>> {
    let links = links(app);
    let mut desks = links.desks.lock().unwrap();
    let made = || {
        let (app, guest) = (app.clone(), guest.clone());
        let hands = move |r: V| -> crate::cli::simple::Reply {
            Box::pin(agent_for(app.clone(), r, Some(guest.clone())))
        };
        (
            Arc::new(AsyncMutex::new(Simple::new(
                Box::new(hands),
                label.to_owned(),
            ))),
            Instant::now(),
        )
    };
    let desk = desks
        .entry((guest.id.clone(), label.to_owned()))
        .or_insert_with(made);
    desk.1 = Instant::now();
    desk.0.clone()
}
/// A linked computer with what it may do here now.
pub fn guest(id: &str) -> Option<Guest> {
    let b = book().ok()?;
    let row = b.row(id).filter(|r| !r["lets"].is_null())?;
    Some(Guest {
        id: id.to_owned(),
        name: string(&row["name"]).to_owned(),
        lets: row["lets"].clone(),
    })
}
/// The id of the computer with this name. None is this one.
pub fn one_of(name: &str) -> Result<Option<String>> {
    let name = name.trim();
    let here = ["", "this computer", "this mac", "this pc", "here", "local"];
    if here.contains(&name.to_lowercase().as_str()) || name.eq_ignore_ascii_case(&my_name()) {
        return Ok(None);
    }
    let b = book()?;
    Ok(Some(string(&meant(b.rows(), name)?["id"]).to_owned()))
}
/// Files and commands need no window of Zoop and no unlocked screen.
async fn alone(app: &App, guest: &Guest, label: &str, r: &V) -> Result<V> {
    let (engine, uploads, live) = {
        let links = links(app);
        let work = links.work.lock().unwrap();
        let w = work.get(&guest.id).context("Session changed")?;
        (w.engine.clone(), w.uploads.clone(), w.gate.live())
    };
    let started = Instant::now();
    let op = string(&r["op"]);
    let mut r = r.clone();
    let done = match op {
        "files" => {
            let r = r.clone();
            tokio::task::spawn_blocking(move || match string(&r["action"]) {
                "list" => files::list(&r),
                "read" => files::read(&r),
                "write" => files::write(&mut uploads.lock().unwrap(), &r, &live),
                _ => bail!("Use list, fetch or send."),
            })
            .await?
        }
        "shell" => {
            r["lane"] = json!(label);
            engine.run(&r).await
        }
        _ => {
            engine::validate_command(string(&r["command"]))?;
            engine.run(&r).await
        }
    };
    // A copy goes in pieces, and only its first is worth a line.
    if op != "files" || !r["offset"].as_u64().is_some_and(|at| at > 0) {
        r["agent"] = json!(label);
        note(app, guest, &r, &done, started);
    }
    done
}
/// A line in History for what another computer did here without a session.
fn note(app: &App, guest: &Guest, r: &V, done: &Result<V>, started: Instant) {
    let state = app.state::<State>();
    let mut c = state.lock().unwrap();
    if c.s.role == Role::Idle && !c.history.open() {
        let _ = c.history.begin(&guest.name, Some(&guest.id));
    }
    let ms = started.elapsed().as_millis() as u64;
    if c.history.activity(r, done, ms, V::Null).is_err() {
        emit(app, "history:warning", V::Null)
    }
}
/// An agent of another computer follows what the person here does. The sign says so.
async fn followed(app: &App, guest: &Guest, label: &str, r: &V) -> Result<V> {
    #[cfg(target_os = "macos")]
    if r["stop"] != true && !accessible() {
        missing_permissions(false, true);
        return Err(permission_error(&["Accessibility"], false, true));
    }
    let started = Instant::now();
    let ok = || {
        still(app, guest, &["see"])?;
        let role = app.state::<State>().lock().unwrap().s.role;
        ensure!(
            role != Role::Host,
            "{} is in a help session. (COMPUTER_BUSY)",
            my_name()
        );
        Ok(())
    };
    with_work(app, &guest.id, |w| {
        w.follows.retain(|l| l != label && follow::on(l));
        w.follows.push(label.to_owned());
    });
    let done = follow::ask(r, label, &guest.name, ok).await;
    if done.as_ref().is_ok_and(|v| v["new"] == true) {
        let r = json!({"op":"follow","agent":label});
        note(app, guest, &r, &done, started);
    }
    done
}
/// The live picture of this screen for a linked computer that may see it. It uses nothing here.
async fn watched(app: &App, guest: Guest, v: &V) -> Result<V> {
    guest.need("see")?;
    allowed(app, &guest).await?;
    let started = Instant::now();
    let ok = || open_for(app, &guest, &["see"]);
    ok()?;
    #[cfg(target_os = "macos")]
    if !capture::screen_access() {
        // Asks on that screen, at most once a minute.
        missing_permissions(true, true);
        return Err(permission_error(&["Screen Recording"], false, true));
    }
    let seen = |w: &mut Work| {
        (w.last, w.watched) = (Instant::now(), Some(Instant::now()));
        w.live.clone()
    };
    let live = with_work(app, &guest.id, seen);
    show_sign(app);
    let shot = live::look(live, v, ok).await;
    with_work(app, &guest.id, seen);
    if v["first"] == true {
        let r = json!({"op":"watch","agent":guest.label("")});
        note(app, &guest, &r, &shot, started);
    }
    shot
}
/// Whether the screen and the apps here are free for this computer now.
fn open_for(app: &App, guest: &Guest, keys: &[&str]) -> Result<()> {
    still(app, guest, keys)?;
    ensure!(
        !system::locked(),
        "{} is locked. (COMPUTER_LOCKED)",
        my_name()
    );
    // The person there decides in that session what is seen, and may have taken control.
    let state = app.state::<State>();
    let s = &state.lock().unwrap().s;
    ensure!(
        s.role != Role::Host && !(s.role == Role::Local && s.owner),
        "{} is in a help session, or its user has taken control. (COMPUTER_BUSY)",
        my_name()
    );
    Ok(())
}
/// The person at a linked computer uses the mouse and keyboard of this one.
const HAND: [&str; 2] = ["see", "apps"];
async fn by_hand(app: &App, guest: Guest, v: &V) -> Result<V> {
    if v["end"] == true {
        // To let go is always allowed.
        if let Some(w) = links(app).work.lock().unwrap().get(&guest.id) {
            hand::over(&w.hand, &v["run"]);
        }
        return Ok(json!({}));
    }
    for key in HAND {
        guest.need(key)?;
    }
    allowed(app, &guest).await?;
    let started = Instant::now();
    let ok = || open_for(app, &guest, &HAND);
    ok()?;
    #[cfg(target_os = "macos")]
    if !accessible() {
        missing_permissions(false, true);
        return Err(permission_error(&["Accessibility"], false, true));
    }
    let (hand, view, new) = with_work(app, &guest.id, |w| {
        let before = w.by_hand.replace(Instant::now());
        w.last = Instant::now();
        let new = before.is_none_or(|at| at.elapsed() > NOW_LASTS);
        (w.hand.clone(), w.live.clone(), new)
    });
    show_sign(app);
    let done = hand::work(hand, view, v, ok).await;
    if new {
        let r = json!({"op":"by hand","agent":guest.label("")});
        note(app, &guest, &r, &done, started);
    }
    done
}
fn activity_of(op: &str, r: &V) -> &'static str {
    match op {
        "files" => "Copying files",
        "apps" => "Using apps",
        "follow" => FOLLOWS,
        "routine" => "Using routines",
        _ => activity_label(r),
    }
}
impl Work {
    fn followed(&self) -> bool {
        self.follows.iter().any(|l| follow::on(l))
    }
    /// It does something here now, or did a moment ago.
    fn on(&self, lately: Duration) -> bool {
        self.busy > 0 || self.last.elapsed() < lately || self.followed()
    }
}
/// Another computer is doing something here. The sign on the screen goes by this.
struct Busy(App, String);
impl Busy {
    fn begin(app: &App, guest: &Guest, doing: &'static str) -> Self {
        with_work(app, &guest.id, |w| {
            w.busy += 1;
            w.last = Instant::now();
            w.doing = doing;
        });
        // The sign needs a window. Commands and files do not wait for it.
        let up = app.clone();
        tokio::spawn(async move {
            if views(&up).await.is_ok() {
                sign(&up);
            }
        });
        Self(app.clone(), guest.id.clone())
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        with_work(&self.0, &self.1, |w| {
            w.busy = w.busy.saturating_sub(1);
            w.last = Instant::now();
        });
    }
}
fn with_work<T>(app: &App, id: &str, f: impl FnOnce(&mut Work) -> T) -> T {
    let links = links(app);
    let mut work = links.work.lock().unwrap();
    f(work.entry(id.to_owned()).or_insert_with(|| Work {
        engine: Arc::new(engine::Engine::new(engine_binary())),
        uploads: Default::default(),
        gate: Default::default(),
        last: Instant::now(),
        busy: 0,
        doing: "",
        yes: None,
        no: None,
        asking: Default::default(),
        stopped: None,
        live: Default::default(),
        watched: None,
        hand: Default::default(),
        by_hand: None,
        follows: vec![],
    }))
}
/// With "Ask each time" the person at this computer says yes first.
async fn allowed(app: &App, guest: &Guest) -> Result<()> {
    let state = |w: &mut Work| {
        let since = |t: Option<Instant>, d| t.is_some_and(|t: Instant| t.elapsed() < d);
        if since(w.stopped, STOP_LASTS) {
            return Some(false);
        }
        let on = w.yes.is_some() && (w.busy > 0 || w.last.elapsed() < NOW_LASTS);
        on.then_some(true)
    };
    let stopped = || {
        anyhow!(
            "The person at {} pressed Stop. Tell your user, and go on only when they say so. (STOPPED_THERE)",
            my_name()
        )
    };
    match with_work(app, &guest.id, state) {
        Some(false) => return Err(stopped()),
        Some(true) => return Ok(()),
        None if guest.lets["ask"] != true => return Ok(()),
        None => {}
    }
    let declined = || {
        anyhow!(
            "Nobody at {} pressed Allow. Nothing was done. (NOT_ALLOWED)",
            my_name()
        )
    };
    let came = Instant::now();
    let asking = with_work(app, &guest.id, |w| w.asking.clone());
    let _one = asking.lock().await;
    match with_work(app, &guest.id, state) {
        Some(false) => return Err(stopped()),
        Some(true) => return Ok(()),
        None if with_work(app, &guest.id, |w| w.no.is_some_and(|at| at >= came)) => {
            return Err(declined());
        }
        None => {}
    }
    ensure!(
        !system::locked(),
        "{} asks its user first, and it is locked. Try again when somebody is there. (COMPUTER_LOCKED)",
        my_name()
    );
    views(app).await?;
    let question = {
        let state = app.state::<State>();
        let mut c = state.lock().unwrap();
        c.ask(app, "review", json!({"from":guest.name})).map_err(|_| {
            anyhow!("{} is asking its user something already. Try again in a minute. (COMPUTER_BUSY)", my_name())
        })?
    };
    let said = wait(app, question, 90).await.ok().and_then(|v| v.as_u64());
    match said {
        Some(3) => {
            changed(|b| {
                if let Some(row) = b.row_mut(&guest.id) {
                    row["lets"]["ask"] = json!(false);
                }
                b.save()
            })?;
            told(app);
        }
        Some(2) => {}
        _ => {
            with_work(app, &guest.id, |w| w.no = Some(Instant::now()));
            return Err(declined());
        }
    }
    with_work(app, &guest.id, |w| {
        w.yes = Some(Instant::now());
        w.last = Instant::now();
        w.stopped = None;
    });
    Ok(())
}
/// Is this still allowed? A step can wait behind others while the person changes their mind.
pub fn still(app: &App, guest: &Guest, keys: &[&str]) -> Result<()> {
    let now = Guest {
        lets: lets_now(&guest.id),
        ..guest.clone()
    };
    for key in keys.iter().filter(|k| guest.lets[**k] == true) {
        now.need(key)?;
    }
    let stopped = with_work(app, &guest.id, |w| {
        w.stopped.is_some_and(|at| at.elapsed() < STOP_LASTS)
    });
    ensure!(
        !stopped,
        "The person at {} pressed Stop. Tell your user, and go on only when they say so. (STOPPED_THERE)",
        my_name()
    );
    Ok(())
}
/// The person at this computer pressed Stop. From now on it asks them first.
pub fn stop(app: &App) {
    let mut at_work = vec![];
    for (id, w) in links(app).work.lock().unwrap().iter_mut() {
        if w.on(SIGN + SECOND * 2) {
            w.engine.revoke();
            w.engine = Arc::new(engine::Engine::new(engine_binary()));
            w.gate = Default::default();
            w.uploads = Default::default();
            hand::end(&w.hand);
            (w.yes, w.stopped) = (None, Some(Instant::now()));
            at_work.push(id.clone());
        }
    }
    let _ = changed(|b| {
        for id in &at_work {
            if let Some(row) = b.row_mut(id).filter(|r| !r["lets"].is_null()) {
                row["lets"]["ask"] = json!(true);
            }
        }
        b.save()
    });
    told(app);
}
/// A computer that may do less now, or nothing: what it has going on here ends at once.
fn cut_off(app: &App, id: &str) {
    let links = links(app);
    if let Some(w) = links.work.lock().unwrap().remove(id) {
        w.engine.revoke();
        hand::end(&w.hand);
        follow::forget(|who| w.follows.iter().any(|l| l == who));
    }
    links
        .desks
        .lock()
        .unwrap()
        .retain(|(guest, _), _| guest != id);
    // Its rules end with it.
    routines::arm(app);
}
/// Is another computer using this one now?
pub fn at_work(app: &App) -> bool {
    let links = links(app);
    let work = links.work.lock().unwrap();
    work.values().any(|w| w.on(SIGN))
}
const FOLLOWS: &str = "Following what you do";
/// Shows the sign as soon as there is a window for it.
pub fn show_sign(app: &App) {
    if links(app).sign.lock().unwrap().is_some() {
        return;
    }
    let up = app.clone();
    tokio::spawn(async move {
        // What it is for begins at the same moment.
        tokio::time::sleep(Duration::from_millis(150)).await;
        if views(&up).await.is_ok() {
            sign(&up);
        }
    });
}
pub fn hide_sign(app: &App) {
    if links(app).sign.lock().unwrap().take().is_some()
        && let Some(b) = app.get_webview_window("banner")
    {
        let _ = b.hide();
    }
}
/// A small sign on the screen says who works here, with a way to stop it.
fn sign(app: &App) {
    let now = {
        let links = links(app);
        let work = links.work.lock().unwrap();
        let latest = work
            .iter()
            .filter(|(_, w)| w.on(SIGN))
            .max_by_key(|(_, w)| w.last);
        let watched = |w: &Work| w.watched.is_some_and(|at| at.elapsed() < SECOND * 2);
        let latest = latest.map(|(id, w)| {
            let by_hand = w.by_hand.is_some_and(|at| at.elapsed() < SECOND * 5);
            let doing = match (w.busy > 0, watched(w)) {
                _ if by_hand => "Using your mouse and keyboard",
                (true, _) => w.doing,
                (_, true) => "Watching the screen",
                _ if w.followed() => FOLLOWS,
                _ => "",
            };
            (id.clone(), doing.to_owned())
        });
        drop(work);
        latest.map(|(id, doing)| {
            let row = book().ok().and_then(|b| b.row(&id).cloned());
            (
                string(&row.unwrap_or_default()["name"]).to_owned(),
                doing,
                false,
            )
        })
    };
    // What goes on by itself here: a routine, or an agent that follows the user.
    let now = now
        .or_else(|| routines::at_work().map(|doing| ("Zoop".to_owned(), doing, true)))
        .or_else(|| follow::who().map(|name| (name, FOLLOWS.to_owned(), true)));
    let Some(b) = app.get_webview_window("banner") else {
        return;
    };
    // A help session has a bar of its own, in the same place.
    let helped = || app.state::<State>().lock().unwrap().s.role == Role::Host;
    let links = links(app);
    let mut shown = links.sign.lock().unwrap();
    let Some((name, doing, mild)) = now else {
        if shown.take().is_some() && !helped() {
            let _ = b.hide();
        }
        return;
    };
    if helped() {
        return;
    }
    let says = format!("{name}\n{doing}");
    // The end of a session hides the bar, and this sign with it.
    let first = shown.is_none() || !b.is_visible().unwrap_or(true);
    if !first && shown.as_deref() == Some(&says) {
        return;
    }
    *shown = Some(says);
    let place = || -> Result<()> {
        b.set_size(tauri::LogicalSize::new(360., 36.))?;
        if let Some(m) = b.primary_monitor()? {
            let area = m.work_area();
            b.set_position(tauri::PhysicalPosition::new(
                area.position.x + (area.size.width as i32 - (360. * m.scale_factor()) as i32) / 2,
                area.position.y + 8,
            ))?
        }
        b.set_focusable(false)?;
        #[cfg(target_os = "macos")]
        b.set_visible_on_all_workspaces(true)?;
        b.show()?;
        Ok(())
    };
    if first {
        let _ = place();
    }
    let _ = b.emit_to(
        "banner",
        "zoop",
        json!({"channel":"banner:state","data":{"guest":true,"mild":mild,"helperName":name,"activity":doing}}),
    );
}
/// Looked at a few times a second, and every 20 seconds with `tidy`.
pub fn tick(app: &App, tidy: bool) {
    if links(app).sign.lock().unwrap().is_some() {
        sign(app);
    }
    if !tidy {
        return;
    }
    let links = links(app);
    let mut ended = vec![];
    links.work.lock().unwrap().retain(|id, w| {
        w.engine.tick();
        let stays = w.on(NOW_LASTS);
        if !stays {
            ended.push(id.clone());
        }
        stays
    });
    links
        .desks
        .lock()
        .unwrap()
        .retain(|_, (_, at)| at.elapsed() < NOW_LASTS);
    links.lines.lock().unwrap().retain(|_, (c, at)| {
        let stays = c.close_reason().is_none() && at.elapsed() < REST;
        if !stays {
            c.close(0u32.into(), b"");
        }
        stays
    });
    {
        let state = app.state::<State>();
        let mut c = state.lock().unwrap();
        if !ended.is_empty() && c.s.role == Role::Idle {
            let _ = c.history.end();
        }
        // Agents that are let in for good start again by themselves. Until then Zoop is free for a
        // help session or an update.
        let quiet = c.s.role == Role::Local && c.s.quiet && c.used.elapsed() > NOW_LASTS;
        let own = c.s.own;
        if quiet && c.pending.is_empty() && !c.capture.ready && c.capture.layout.is_null() {
            c.end(app);
            if own {
                emit(app, "host:forceEnd", V::Null);
            }
        }
    }
    // The last link is gone: the address closes too.
    if links.lines.lock().unwrap().is_empty()
        && !any()
        && let Ok(mut home) = links.home.try_lock()
        && let Some(ep) = home.take()
    {
        tokio::spawn(async move { ep.close().await });
    }
}

// ---------------------------------------------------------------- at work elsewhere

/// An agent asks for "the other computer" and there is no help session. It is told which linked
/// ones there are. None is taken by itself: a help session that ended a moment ago would turn into
/// another computer that way.
pub fn say_which(v: &V) -> Result<Option<V>> {
    let names = names();
    let all: Vec<&str> = names["computers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| string(&c["name"]))
        .collect();
    if all.is_empty() {
        return Ok(None);
    }
    if v["kind"] == "session" && v["handoff"] != true {
        return Ok(Some(
            json!({"connected":false,"computers":all,"hint":"There is no help session. These computers can be used without an invite: say which one on every call, with computer \"NAME\" in a remote_ tool, or zoop on \"NAME\" COMMAND."}),
        ));
    }
    bail!(
        "There is no help session. To use a linked computer, name it: {}. Use computer in a remote_ tool, or zoop on \"NAME\" COMMAND. Nothing was done. (WHICH_COMPUTER)",
        all.join(", ")
    )
}
/// A request of an agent here for another computer.
pub async fn on(app: &App, name: &str, v: &V) -> Result<V> {
    // Also when one of them has that name: all of them are open then, or closed.
    let all = name.trim().eq_ignore_ascii_case("all");
    if all && let Some(want) = live::wanted(&v["request"]) {
        ensure!(
            want != live::Wanted::Control,
            "The mouse and keyboard work on one computer at a time. Say which one. Nothing was done."
        );
        return show_all(app, want == live::Wanted::Look).await;
    }
    let row = meant(book()?.rows(), name).cloned();
    ensure!(
        !all || row.is_ok(),
        "Only watch works for all computers at once. For everything else name one computer. Nothing was done."
    );
    let row = row?;
    let (id, name) = (
        string(&row["id"]).to_owned(),
        string(&row["name"]).to_owned(),
    );
    let long = SECOND * 890;
    if v["tool"].is_object() {
        let ask_for = json!({"do":"tool","agent":v["agent"],"name":v["tool"]["name"],"arguments":v["tool"]["arguments"],"waited":v["waited"],"spare":v["spare"]});
        return ask(app, &id, &name, ask_for, long).await;
    }
    let command = if v["kind"] == "device" && v["action"] == "run" {
        &v["command"]
    } else {
        v
    };
    let request = &command["request"];
    if command["kind"] == "session" || v["kind"] == "device" && v["action"] != "run" {
        ensure!(
            command["handoff"] != true,
            "Administrator commands and giving control to the person need a help session: ask them to choose Create invite in Zoop. (NEEDS_HELP_SESSION)"
        );
        let at = timeout(SECOND * 18, hello(app, &row))
            .await
            .with_context(|| offline(&name))??;
        let mut state = json!({"connected":true,"computer":name,"platform":at["platform"],"appVersion":at["version"],"grants":as_grants(&at["lets"]),"stage":if at["locked"]==true {"locked"} else {"ready"}});
        if at["lets"].is_null() {
            state["connected"] = json!(false);
            state["hint"] = json!(format!(
                "{name} does not let this computer use it. Its user can turn that on in Zoop there, under Your computers."
            ));
        } else if at["accessibility"] == false {
            state["hint"] = json!(format!(
                "{name} is a Mac on which Zoop has no Accessibility permission yet. Ask its user to turn it on in Zoop's settings there."
            ));
        }
        return Ok(state);
    }
    if command["kind"] == "routine" {
        let v = json!({"do":"routine","agent":command["agent"],"request":command});
        return ask(app, &id, &name, v, long).await;
    }
    ensure!(
        command["kind"] == "engine",
        "This works only on this computer."
    );
    if let Some(want) = live::wanted(request) {
        return show_screen(app, &id, want).await;
    }
    let agent = &request["agent"];
    if request["op"] == "files" && matches!(string(&request["action"]), "fetch" | "send") {
        return copy(app, &id, &name, agent, request).await;
    }
    let kind = match request["op"] == "follow" {
        true => "follow",
        false => "agent",
    };
    // A picture is for the one who asks. So its file is made here and not over there.
    let mut request = request.clone();
    let save = request
        .as_object_mut()
        .and_then(|r| r.remove("savePhoto"))
        .is_some_and(|save| save == true);
    let mut v = ask(
        app,
        &id,
        &name,
        json!({"do":kind,"agent":agent,"request":request}),
        long,
    )
    .await?;
    if save && let Some(V::String(jpeg)) = v.as_object_mut().and_then(|v| v.remove("jpeg")) {
        v["path"] = json!(keep_picture(&jpeg)?);
    }
    Ok(v)
}
/// Opens the window that shows the screen of a linked computer, or closes it. Whether that one can
/// show it is found out first, so nobody looks at an empty window.
pub async fn show_screen(app: &App, id: &str, want: live::Wanted) -> Result<V> {
    if id == "all" {
        return show_all(app, want != live::Wanted::Close).await;
    }
    let row = book()?.row(id).cloned().context("Not linked")?;
    let name = string(&row["name"]);
    if want == live::Wanted::Close {
        return Ok(json!({"ok":true,"watching":false,"closed":live::close(app, Some(id))}));
    }
    let more = showable(app, &row, 18).await?;
    if want == live::Wanted::Control {
        hand_ready(app, id).await?;
        live::control(app, Some(id), name)?;
        return Ok(live::in_hand(name, more));
    }
    live::show(app, &[(Some(id), name)])?;
    Ok(live::opened(name, more))
}
/// Whether this computer can show its screen here now, and what to say about it.
async fn showable(app: &App, row: &V, most: u32) -> Result<&'static str> {
    let name = string(&row["name"]);
    let at = timeout(SECOND * most, hello(app, row))
        .await
        .with_context(|| offline(name))??;
    ensure!(
        at["lets"]["see"] == true,
        "{name} has not allowed seeing its windows. Its user can turn that on in Zoop there, under Your computers. Nothing was done. (NOT_ALLOWED)"
    );
    ensure!(
        at["live"] == 1,
        "{name} has Zoop {}, which cannot show its screen to a linked computer yet. Update Zoop there. (UPDATE_NEEDED)",
        string(&at["version"])
    );
    Ok(if at["locked"] == true {
        "It is locked now. The picture comes when somebody unlocks it."
    } else {
        ""
    })
}
/// The screens of all linked computers that let this one see them, side by side, or none of them.
async fn show_all(app: &App, open: bool) -> Result<V> {
    if !open {
        return Ok(json!({"ok":true,"watching":false,"closed":live::close_all(app)}));
    }
    let rows = book()?.rows().to_vec();
    ensure!(
        !rows.is_empty(),
        "No computer is linked yet. On the other computer open Zoop and choose Show code, then run zoop computers add CODE here. (NO_COMPUTER)"
    );
    let asked = rows.iter().map(|row| {
        let (app, row, most) = (app.clone(), row.clone(), if lately(row) { 14 } else { 5 });
        tokio::spawn(async move { showable(&app, &row, most).await })
    });
    let asked: Vec<_> = asked.collect();
    let (mut ready, mut not) = (vec![], vec![]);
    for (row, one) in rows.iter().zip(asked) {
        let name = string(&row["name"]);
        match one.await? {
            Ok(_) => ready.push((Some(string(&row["id"])), name)),
            Err(e) => not.push(json!({"name":name,"why":e.to_string()})),
        }
    }
    let why = |n: &V| string(&n["why"]).to_owned();
    ensure!(
        !ready.is_empty(),
        "{}",
        not.iter().map(why).collect::<Vec<_>>().join("\n")
    );
    live::show(app, &ready)?;
    let names: Vec<_> = ready.iter().map(|(_, name)| *name).collect();
    Ok(json!({
        "ok": true,
        "watching": names,
        "not_shown": not,
        "next": "The screens are side by side on this computer now, live, for your user to look at. Go on with the task as usual. Close them with zoop on all watch --stop (computer all, stop true).",
    }))
}
/// The window for a computer goes by the start of its id.
fn seen_in(id: &str) -> Result<V> {
    let b = book()?;
    let row = b
        .rows()
        .iter()
        .find(|r| !id.is_empty() && string(&r["id"]).starts_with(id));
    row.cloned()
        .context("This computer is not linked any more. (NOT_LINKED)")
}
pub fn name_of(id: &str) -> Result<String> {
    Ok(string(&seen_in(id)?["name"]).to_owned())
}
/// One pull of the live window.
pub async fn look(app: &App, id: &str, mut v: V) -> Result<V> {
    let row = seen_in(id)?;
    v["do"] = json!("watch");
    let (id, name) = (string(&row["id"]), string(&row["name"]));
    ask(app, id, name, v, SECOND * 20).await
}
/// Whether the person here can use that computer by hand. It is said before they try.
pub async fn hand_ready(app: &App, id: &str) -> Result<()> {
    let row = seen_in(id)?;
    let name = string(&row["name"]);
    let at = timeout(SECOND * 18, hello(app, &row))
        .await
        .with_context(|| offline(name))??;
    ensure!(
        at["hand"] == 1,
        "{name} has Zoop {}, which cannot do this yet. Update Zoop there. (UPDATE_NEEDED)",
        string(&at["version"])
    );
    ensure!(
        HAND.iter().all(|k| at["lets"][*k] == true),
        "{name} has not allowed using its apps. Its user can turn on See your windows and Use your apps in Zoop there, under Your computers. (NOT_ALLOWED)"
    );
    ensure!(
        at["accessibility"] != false,
        "{name} is a Mac on which Zoop has no Accessibility permission yet. Its user can turn it on in Zoop's settings there. (PERMISSION_NEEDED)"
    );
    Ok(())
}
/// What the person did in the live window, for the computer in it.
pub async fn hand(app: &App, id: &str, v: &V) -> Result<V> {
    let row = seen_in(id)?;
    let (id, name) = (string(&row["id"]), string(&row["name"]));
    let v = json!({"do":"hand","hand":v});
    ask(app, id, name, v, SECOND * 15).await
}
async fn copy(app: &App, id: &str, name: &str, agent: &V, r: &V) -> Result<V> {
    let until = Instant::now() + SECOND * 3540;
    let (app, id, name, agent) = (app.clone(), id.to_owned(), name.to_owned(), agent.clone());
    let begun = Arc::new(AtomicBool::new(false));
    let piece = move |r: V| {
        let (app, id, name, begun) = (app.clone(), id.clone(), name.clone(), begun.clone());
        let v = json!({"do":"agent","agent":agent,"request":r});
        async move {
            let mut lost = None;
            loop {
                let e = match ask(&app, &id, &name, v.clone(), SECOND * 600).await {
                    Ok(v) => {
                        begun.store(true, Ordering::Relaxed);
                        return Ok(v);
                    }
                    Err(e) => e,
                };
                // The line broke in the middle: the copy goes on where it stopped. Every piece says
                // where it belongs, so the same one twice does no harm.
                let text = e.to_string();
                let gone = ["(CONNECTION_LOST)", "(COMPUTER_OFFLINE)"];
                let lost = *lost.get_or_insert_with(Instant::now);
                // It was there. This piece can be all there is, and may be saved already.
                begun.fetch_or(text.ends_with(gone[0]), Ordering::Relaxed);
                if !begun.load(Ordering::Relaxed)
                    || !gone.iter().any(|code| text.ends_with(code))
                    || lost.elapsed() > SECOND * 75
                {
                    return Err(e);
                }
                tokio::time::sleep(SECOND).await;
            }
        }
    };
    files::copy(r, piece, Arc::new(move || Instant::now() < until)).await
}
fn keep_picture(jpeg: &str) -> Result<PathBuf> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let dir = recording::pictures();
    fs::create_dir_all(&dir)?;
    ensure!(dir.symlink_metadata()?.is_dir());
    let path = dir.join(format!("Pairkite-{}.jpg", uuid::Uuid::new_v4()));
    let mut f = tempfile::NamedTempFile::new_in(&dir)?;
    std::io::Write::write_all(&mut f, &STANDARD.decode(jpeg)?)?;
    f.persist(&path)?;
    Ok(path)
}
/// Tells the other computer about this one, and hears how things are there.
async fn hello(app: &App, row: &V) -> Result<V> {
    let (id, name) = (string(&row["id"]), string(&row["name"]));
    let v = json!({"do":"hello","me":about_me(),"lets":row["lets"]});
    let at = ask(app, id, name, v, SECOND * 10).await?;
    changed(|b| {
        let Some(row) = b.row_mut(id) else {
            return Ok(());
        };
        row["uses"] = lets(&at["lets"]);
        for k in ["platform", "version"] {
            row[k] = json!(short(&at[k]));
        }
        row["seen"] = json!(now());
        b.save()
    })?;
    Ok(at)
}
/// All linked computers, and with `look` whether they are there now.
pub async fn list(app: &App, look: bool) -> Result<V> {
    let rows = book()?.rows().to_vec();
    let mut seen = HashMap::new();
    if look {
        let mut all = tokio::task::JoinSet::new();
        for row in rows.clone() {
            let app = app.clone();
            all.spawn(async move {
                let id = string(&row["id"]).to_owned();
                // One that was not there for a while is most likely off: nobody waits long for it.
                // The call goes on all the same, so that a slow one is there the next time.
                let most = if lately(&row) { 14 } else { 5 };
                let call = tokio::spawn(async move { hello(&app, &row).await });
                let at = timeout(SECOND * most, call).await;
                (id, at.ok().and_then(Result::ok).and_then(Result::ok))
            });
        }
        while let Some(Ok((id, at))) = all.join_next().await {
            seen.insert(id, at);
        }
    }
    let here: Vec<String> = {
        let links = links(app);
        let work = links.work.lock().unwrap();
        work.iter()
            .filter(|(_, w)| w.on(SIGN))
            .map(|(id, _)| id.clone())
            .collect()
    };
    let rows = book()?.rows().to_vec().into_iter().map(|row| {
        let id = string(&row["id"]).to_owned();
        let mut v = json!({"id":id,"name":row["name"],"platform":row["platform"],"version":row["version"],"seen":row["seen"],"uses":row["uses"],"lets":row["lets"],"working":here.contains(&id)});
        if let Some(at) = seen.get(&id) {
            v["online"] = json!(at.is_some());
            v["locked"] = json!(at.as_ref().is_some_and(|a| a["locked"] == true));
        }
        v
    });
    let asks = links(app)
        .pairing
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|p| p.asks.as_ref().map(|a| a.0.clone()));
    Ok(json!({"here":my_name(),"computers":rows.collect::<Vec<_>>(),"asks":asks}))
}
/// The same for an agent: what it can use, in few words.
async fn for_agent(app: &App) -> Result<V> {
    let v = list(app, true).await?;
    let one = |r: &V| {
        let can = can(&r["uses"]);
        let state = match (r["online"] == true, r["locked"] == true) {
            (false, _) => "offline",
            (_, true) => "locked",
            _ => "online",
        };
        let mut v = json!({"name":r["name"],"system":if r["platform"]=="win32" {"Windows"} else {"Mac"},"state":state,"can":can});
        if r["uses"]["ask"] == true {
            v["asks"] = json!("Its user has to press Allow there first");
        }
        v
    };
    let all: Vec<V> = v["computers"]
        .as_array()
        .into_iter()
        .flatten()
        .map(one)
        .collect();
    let mut out = json!({"ok":true,"this":v["here"],"computers":all});
    if all_empty(&out) {
        out["next"] = json!(
            "Link one: on the other computer open Zoop and choose Show code. Then run zoop computers add CODE here, or type the code in Zoop."
        );
    }
    Ok(out)
}
fn can(lets: &V) -> Vec<&'static str> {
    let all = ["see", "apps", "files", "commands"]
        .into_iter()
        .filter(|k| lets[*k] == true);
    // Who may use the apps sees them too.
    all.filter(|k| *k != "see" || lets["apps"] != true)
        .collect()
}
fn all_empty(v: &V) -> bool {
    v["computers"].as_array().is_none_or(Vec::is_empty)
}
/// What an agent or a terminal here may ask about computers. What others may do here is only for
/// the person in the window.
pub async fn command(app: &App, v: &V) -> Result<V> {
    match string(&v["action"]) {
        "" | "list" => for_agent(app).await,
        "names" => Ok(names()),
        "add" => add(app, string(&v["code"]), &V::Null).await,
        "forget" => {
            let row = meant(book()?.rows(), string(&v["name"]))?.clone();
            forget(app, string(&row["id"])).await?;
            Ok(json!({"ok":true,"forgotten":row["name"]}))
        }
        _ => bail!("Use zoop computers, zoop computers add CODE or zoop computers forget NAME."),
    }
}
/// The computers that let this one in, without asking them.
pub fn names() -> V {
    let rows = book().map(|b| b.rows().to_vec()).unwrap_or_default();
    let may = rows.iter().filter(|r| !r["uses"].is_null());
    let one = |r: &V| json!({"name":r["name"],"system":if r["platform"]=="win32" {"Windows"} else {"Mac"},"can":r["uses"]});
    json!({"this":my_name(),"computers":may.map(one).collect::<Vec<_>>()})
}
fn forget_row(app: &App, id: &str) -> Result<()> {
    changed(|b| {
        if let Some(rows) = b.0["computers"].as_array_mut() {
            rows.retain(|r| r["id"] != id);
        }
        b.save()
    })?;
    cut_off(app, id);
    told(app);
    Ok(())
}
/// Ends the link on both sides. A computer that is off hears of it when it calls next.
pub async fn forget(app: &App, id: &str) -> Result<()> {
    let row = book()?.row(id).cloned().context("Not linked")?;
    // First here: that is what counts.
    forget_row(app, id)?;
    let app = app.clone();
    tokio::spawn(async move {
        let bye = ask(
            &app,
            string(&row["id"]),
            string(&row["name"]),
            json!({"do":"bye"}),
            SECOND * 8,
        );
        let _ = timeout(SECOND * 25, bye).await;
        hang_up(&app, string(&row["id"]));
    });
    Ok(())
}
/// The person says what a linked computer may do here, or how it is called here.
pub fn change(app: &App, id: &str, v: &V) -> Result<()> {
    let less = changed(|b| {
        let name = v["name"]
            .as_str()
            .map(|n| b.free_name(id, &peer_name(n, "Computer")));
        let row = b.row_mut(id).context("Not linked")?;
        if let Some(name) = name {
            row["name"] = json!(name);
        }
        let mut less = false;
        if v.get("lets").is_some() {
            let (had, has) = (row["lets"].clone(), lets(&v["lets"]));
            less = ["see", "apps", "files", "commands"]
                .iter()
                .any(|k| had[*k] == true && has[*k] != true);
            row["lets"] = has;
        }
        b.save()?;
        Ok(less)
    })?;
    if less {
        cut_off(app, id);
    } else {
        with_work(app, id, |w| w.stopped = None);
    }
    wake(app);
    told(app);
    // The other computer hears at once what it can do now.
    let (app, id) = (app.clone(), id.to_owned());
    tokio::spawn(async move {
        if let Some(row) = book().ok().and_then(|b| b.row(&id).cloned()) {
            let _ = hello(&app, &row).await;
        }
    });
    Ok(())
}

// ---------------------------------------------------------------- linking

/// Says who this computer is, in a help session. It signs what only the two sides of that one
/// connection know, so nobody can pass it on or say it for another computer.
pub fn card(session: &str, role: &str) -> Result<V> {
    let key = changed(|b| b.key())?;
    let mut me = about_me();
    me["id"] = json!(key.public().to_string());
    me["sign"] = json!(hex::encode(key.sign(&signed(session, role)).to_bytes()));
    Ok(me)
}
fn signed(session: &str, role: &str) -> Vec<u8> {
    format!("zoop/link/1 {role} {session}").into_bytes()
}
/// The other side of a help session, if it is who it says.
pub fn proven(v: &V, session: &str, role: &str) -> Option<V> {
    let id: PublicKey = string(&v["id"]).parse().ok()?;
    let sign: [u8; 64] = hex::decode(string(&v["sign"])).ok()?.try_into().ok()?;
    id.verify(&signed(session, role), &Signature::from_bytes(&sign))
        .ok()?;
    let me = changed(|b| b.key()).ok()?.public();
    let mut about = json!({"id":id.to_string(),"platform":short(&v["platform"]),"version":short(&v["version"])});
    about["name"] = json!(peer_name(string(&v["name"]), "Computer"));
    (id != me).then_some(about)
}
/// What this computer lets another one do. `null` when they are not linked, or it lets it nothing.
pub fn lets_now(id: &str) -> V {
    book()
        .ok()
        .and_then(|b| b.row(id).map(|r| r["lets"].clone()))
        .unwrap_or_default()
}
/// The person allowed it once and wants it remembered. From now on the two are linked.
pub fn remember(app: &App, about: &V, uses: Option<V>, may: Option<V>) -> Result<()> {
    let id = string(&about["id"]);
    changed(|b| b.put(id, about, uses, may.clone()))?;
    if let Some(may) = may.filter(|m| !lets(m).is_null()) {
        with_work(app, id, |w| w.stopped = None);
        startup::stay(app);
        // Off again only by the person, so only the very first one turns it on.
        if may["start"] == true && !startup::asked() {
            startup::set(true)?;
        }
    }
    wake(app);
    told(app);
    Ok(())
}
/// Letters and digits that nobody mixes up. Eight of them, good for one link and ten minutes.
const LETTERS: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
fn new_code() -> String {
    let one = |_| LETTERS[rand::random::<u8>() as usize % LETTERS.len()] as char;
    let code: String = (0..8).map(one).collect();
    format!("{}-{}", &code[..4], &code[4..])
}
pub fn read_code(said: &str) -> Option<String> {
    let plain = |c: char| match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        c => c,
    };
    let code: String = said
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(plain)
        .collect();
    let fits = code.len() == 8 && code.bytes().all(|b| LETTERS.contains(&b));
    fits.then(|| format!("{}-{}", &code[..4], &code[4..]))
}
/// Both sides get their keys for this one talk from the code. Working them out takes a moment on
/// purpose: nobody can try codes until one fits.
fn code_keys(code: &str) -> Result<(SecretKey, SecretKey)> {
    let mut seed = [0; 32];
    let slow = scrypt::Params::new(15, 8, 1, 32).map_err(|_| anyhow!("Invalid code"))?;
    scrypt::scrypt(code.as_bytes(), PAIR, &slow, &mut seed).map_err(|_| anyhow!("Invalid code"))?;
    let key = |who| SecretKey::from_bytes(&auth::mac(&seed, who));
    Ok((key("shows"), key("types")))
}
async fn send(tx: &mut SendStream, v: &V) -> Result<()> {
    let bytes = serde_json::to_vec(v)?;
    tx.write_all(&(bytes.len() as u32).to_be_bytes()).await?;
    tx.write_all(&bytes).await?;
    Ok(())
}
async fn receive(rx: &mut RecvStream) -> Result<V> {
    let mut size = [0; 4];
    rx.read_exact(&mut size).await?;
    let size = u32::from_be_bytes(size) as usize;
    ensure!(size <= 4096);
    let mut bytes = vec![0; size];
    rx.read_exact(&mut bytes).await?;
    Ok(serde_json::from_slice(&bytes)?)
}
/// Shows a code. Who types it in on another computer may ask to use this one.
pub async fn show_code(app: &App) -> Result<V> {
    if let Some(p) = links(app).pairing.lock().unwrap().as_ref()
        && p.asks.is_none()
        && p.until > now() + 60_000
        && !p.task.is_finished()
    {
        return Ok(json!({"code":p.code,"until":p.until}));
    }
    let code = new_code();
    let until = now() + CODE_LIVES.as_millis() as u64;
    let me = changed(|b| b.key())?.public();
    let (mine, theirs) = {
        let code = code.clone();
        tokio::task::spawn_blocking(move || code_keys(&code)).await??
    };
    let ep = bind(mine, PAIR).await?;
    let task = {
        let app = app.clone();
        tokio::spawn(async move {
            let linked = timeout(CODE_LIVES, be_found(&app, &ep, theirs.public(), me)).await;
            let v = match linked {
                Ok(Ok(v)) => v,
                Ok(Err(e)) => json!({"failed":e.to_string()}),
                Err(_) => json!({"failed":"expired"}),
            };
            emit(&app, "links:done", v);
            ep.close().await;
        })
    };
    *links(app).pairing.lock().unwrap() = Some(Pairing {
        code: code.clone(),
        until,
        task,
        asks: None,
    });
    Ok(json!({"code":code,"until":until}))
}
/// Somebody typed in the code.
struct Caller {
    c: Connection,
    tx: SendStream,
    hello: V,
}
/// Waits for the one who has the code.
async fn meet(ep: &Endpoint, theirs: PublicKey, me: PublicKey) -> Result<Caller> {
    loop {
        let call = ep.accept().await.context("Closed")?;
        let Ok(Ok(c)) = timeout(SECOND * 20, call).await else {
            continue;
        };
        // Only who has the code has this key.
        if c.remote_id() != theirs {
            c.close(1u32.into(), b"");
            continue;
        }
        let (mut tx, mut rx) = timeout(SECOND * 20, c.accept_bi()).await??;
        let hello = timeout(SECOND * 20, receive(&mut rx)).await??;
        let id = string(&hello["id"]).parse::<PublicKey>();
        ensure!(id.is_ok_and(|k| k != me), "Invalid answer");
        send(&mut tx, &json!({"name":my_name(),"asking":true})).await?;
        return Ok(Caller { c, tx, hello });
    }
}
impl Caller {
    async fn tell(mut self, v: &V) -> Result<()> {
        send(&mut self.tx, v).await?;
        self.tx.finish()?;
        let _ = timeout(SECOND * 5, self.tx.stopped()).await;
        Ok(())
    }
}
async fn be_found(app: &App, ep: &Endpoint, theirs: PublicKey, me: PublicKey) -> Result<V> {
    let caller = meet(ep, theirs, me).await?;
    let hello = caller.hello.clone();
    let id = string(&hello["id"]);
    let name = peer_name(string(&hello["name"]), "Computer");
    let had = lets_now(id);
    let asks = json!({"name":name,"platform":short(&hello["platform"]),"offers":!lets(&hello["lets"]).is_null(),"lets":had});
    let (say, said) = oneshot::channel();
    links(app)
        .pairing
        .lock()
        .unwrap()
        .as_mut()
        .context("Closed")?
        .asks = Some((asks.clone(), say));
    let _ = views(app).await;
    let _ = show_main(app);
    // A window that is only being made asks for it itself.
    emit(app, "links:asks", asks);
    // The other side can give up meanwhile.
    let may = tokio::select! {
        v = said => v.unwrap_or_default(),
        _ = caller.c.closed() => {
            if let Some(p) = links(app).pairing.lock().unwrap().as_mut() {
                p.asks = None;
            }
            bail!("gone")
        }
    };
    if lets(&may).is_null() {
        caller.tell(&json!({"declined":true})).await?;
        bail!("declined");
    }
    remember(app, &hello, Some(hello["lets"].clone()), Some(may.clone()))?;
    let mut reply = about_me();
    reply["id"] = json!(me.to_string());
    reply["lets"] = lets(&may);
    caller.tell(&reply).await?;
    Ok(json!({"linked":name,"id":id}))
}
/// The person's answer to the computer that has the code. `null` is no.
pub fn reply(app: &App, may: &V) -> Result<()> {
    let asks = links(app)
        .pairing
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|p| p.asks.take());
    let (_, say) = asks.context("Nobody is asking any more")?;
    say.send(may.clone())
        .ok()
        .context("Nobody is asking any more")
}
/// The person went away from linking: no code is shown and none is waited for.
pub fn give_up(app: &App) {
    links(app).pairing.lock().unwrap().take();
    links(app).enough.notify_waiters();
}
/// Types in the code that another computer shows. `mine` is what that one may do here in return.
pub async fn add(app: &App, said: &str, mine: &V) -> Result<V> {
    ensure!(
        !["WH1-", "WH2-"].iter().any(|w| said.trim().starts_with(w)),
        "That is an invite, for one help session. To link the computer, choose Show code in Zoop there and use that code. (INVALID_CODE)"
    );
    let code = read_code(said).context(
        "That is no link code. It has eight letters and digits, like 7K4M-92QX. (INVALID_CODE)",
    )?;
    let me = changed(|b| b.key())?.public();
    let (theirs, key) = tokio::task::spawn_blocking(move || code_keys(&code)).await??;
    let ep = bind(key, PAIR).await?;
    let links = links(app);
    let done = tokio::select! {
        done = link(&ep, theirs.public(), me, mine) => done,
        _ = links.enough.notified() => Err(anyhow!("Stopped. Nothing was linked.")),
    };
    ep.close().await;
    let v = done?;
    let id = string(&v["id"]).to_owned();
    ensure!(
        id.parse::<PublicKey>().is_ok_and(|k| k != me),
        "Invalid answer"
    );
    // What it may do here is said only when it is asked, so an older answer stays.
    remember(
        app,
        &v,
        Some(v["lets"].clone()),
        mine.is_object().then(|| mine.clone()),
    )?;
    let name = book()?
        .row(&id)
        .map(|r| r["name"].clone())
        .unwrap_or_default();
    let can = can(&v["lets"]);
    Ok(
        json!({"ok":true,"linked":name,"id":id,"can":can,"next":format!("Use it with zoop on \"{}\" windows, or any other local command after its name.", string(&name))}),
    )
}
async fn link(
    ep: &Endpoint,
    theirs: impl Into<EndpointAddr>,
    me: PublicKey,
    mine: &V,
) -> Result<V> {
    let theirs = theirs.into();
    let mut c = None;
    // The address of a code that was made a second ago can take a moment to be known.
    for _ in 0..3 {
        if let Ok(Ok(found)) = timeout(SECOND * 10, ep.connect(theirs.clone(), PAIR)).await {
            c = Some(found);
            break;
        }
        tokio::time::sleep(SECOND).await;
    }
    let c = c.context("No computer shows this code now. Check it, or ask for a new one: it is good for ten minutes and one link. (CODE_NOT_FOUND)")?;
    let (mut tx, mut rx) = c.open_bi().await?;
    let mut hello = about_me();
    hello["id"] = json!(me.to_string());
    hello["lets"] = lets(mine);
    send(&mut tx, &hello).await?;
    let at = timeout(SECOND * 20, receive(&mut rx)).await??;
    let name = peer_name(string(&at["name"]), "The other computer");
    let v = timeout(SECOND * 300, receive(&mut rx))
        .await
        .ok()
        .and_then(Result::ok)
        .with_context(|| {
            format!(
                "Nobody at {name} pressed Allow. Ask for a new code and try again. (NOT_ALLOWED)"
            )
        })?;
    ensure!(
        v["declined"] != true,
        "The person at {name} said no. (NOT_ALLOWED)"
    );
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn place(key: SecretKey, alpn: &[u8]) -> Result<Endpoint> {
        place_at("127.0.0.1:0", key, alpn).await
    }
    async fn place_at(at: &str, key: SecretKey, alpn: &[u8]) -> Result<Endpoint> {
        Ok(Endpoint::builder(presets::Minimal)
            .clear_ip_transports()
            .clear_relay_transports()
            .clear_address_lookup()
            .bind_addr(at)?
            .secret_key(key)
            .alpns(vec![alpn.to_vec()])
            .bind()
            .await?)
    }
    fn anybody() -> SecretKey {
        SecretKey::from_bytes(&rand::random())
    }
    fn full() -> V {
        json!({"see":true,"apps":true,"files":true,"commands":false,"ask":false})
    }

    #[test]
    fn codes_are_read_however_they_are_typed() {
        for _ in 0..200 {
            let code = new_code();
            assert_eq!(read_code(&code).as_deref(), Some(&*code));
            assert_eq!(
                read_code(&code.replace('-', " ").to_lowercase()).as_deref(),
                Some(&*code)
            );
        }
        assert_eq!(read_code("7k4m 92qx").as_deref(), Some("7K4M-92QX"));
        assert_eq!(read_code("OIL0-0000").as_deref(), Some("0110-0000"));
        for no in [
            "",
            "7K4M",
            "7K4M-92QXX",
            "7K4M-92QU",
            "WH2-abc",
            "\u{ff17}K4M-92QX",
        ] {
            assert_eq!(read_code(no), None, "{no}");
        }
    }
    #[test]
    fn what_is_allowed_never_grows_by_itself() {
        assert!(lets(&json!({})).is_null());
        assert!(lets(&json!({"ask":true})).is_null());
        assert!(lets(&json!({"see":"yes","files":1})).is_null());
        assert_eq!(lets(&json!({"apps":true}))["see"], true);
        assert_eq!(lets(&json!({"apps":true}))["commands"], false);
        // Commands that were to be approved one by one are not remembered as free ones.
        let g = json!({"view":true,"interact":true,"terminal":true,"terminalSession":false,"files":false});
        assert_eq!(from_grants(&g)["commands"], false);
        // There and back is the same.
        assert_eq!(from_grants(&as_grants(&full())), full());

        let guest = |lets| Guest {
            id: "a".into(),
            name: "Desk".into(),
            lets,
        };
        assert!(guest(full()).need("files").is_ok());
        let no = guest(full()).need("commands").unwrap_err().to_string();
        assert!(no.contains("running commands") && no.ends_with("(NOT_ALLOWED)"));
        for key in ["see", "apps", "files", "commands"] {
            assert!(guest(V::Null).need(key).is_err());
        }
    }
    #[test]
    fn the_book_keeps_choices_and_gives_each_computer_its_own_name() -> Result<()> {
        let pc = json!({"name":"Office PC","platform":"win32","version":"0.9.0"});
        changed(|b| b.put("one", &pc, None, Some(full())))?;
        changed(|b| b.put("two", &pc, Some(full()), None))?;
        changed(|b| b.put("three", &json!({"name":"This Mac"}), None, None))?;
        let b = book()?;
        let names: Vec<_> = b.rows().iter().map(|r| string(&r["name"])).collect();
        assert_eq!(names, ["Office PC", "Office PC 2", "This Mac 2"]);
        // Linked again, or only heard of again: the choices and the name stay.
        changed(|b| {
            b.put(
                "one",
                &json!({"name":"Office PC","version":"0.9.1"}),
                Some(full()),
                None,
            )
        })?;
        assert_eq!(lets_now("one"), full());
        assert_eq!(book()?.row("one").unwrap()["name"], "Office PC");
        assert!(lets_now("two").is_null() && lets_now("nobody").is_null());
        // Only those that let this one in are offered to agents.
        assert_eq!(super::names()["computers"].as_array().unwrap().len(), 2);

        let rows = book()?.rows().to_vec();
        assert_eq!(meant(&rows, "office pc")?["id"], "one");
        assert_eq!(meant(&rows, "two")?["name"], "Office PC 2");
        // Never a guess: after a new name the old one would mean another computer.
        assert!(meant(&rows, "PC 2").is_err());
        let no = meant(&rows, "office").unwrap_err().to_string();
        assert!(no.contains("Office PC 2"));
        assert!(meant(&rows, "").is_err() && meant(&[], "x").is_err());

        let macs = [
            json!({"id":"a","name":"Ann’s MacBook"}),
            json!({"id":"b","name":"Ann‘s MacBook"}),
        ];
        assert_eq!(meant(&macs[..1], "ann's macbook")?["id"], "a");
        assert_eq!(meant(&macs, "Ann‘s MacBook")?["id"], "b");
        assert!(meant(&macs, "Ann's MacBook").is_err());
        Ok(())
    }
    #[test]
    fn no_computer_is_taken_by_itself() -> Result<()> {
        let windows = json!({"kind":"engine","request":{"op":"windows"}});
        assert!(say_which(&windows)?.is_none());
        changed(|b| b.put("one", &json!({"name":"Office PC"}), Some(full()), None))?;
        // Also not the only one: maybe a help session has just ended.
        let no = say_which(&windows).unwrap_err().to_string();
        assert!(no.contains("Office PC") && no.ends_with("(WHICH_COMPUTER)"));
        let session = say_which(&json!({"kind":"session"}))?.unwrap();
        assert_eq!(
            (&session["connected"], &session["computers"][0]),
            (&json!(false), &json!("Office PC"))
        );
        Ok(())
    }
    #[test]
    fn agents_of_two_computers_with_one_name_stay_apart() {
        let label = |id: &str, name: &str, agent: &str| {
            Guest {
                id: id.into(),
                name: name.into(),
                lets: V::Null,
            }
            .label(agent)
        };
        assert_ne!(label("a", "MacBook", "web"), label("b", "MacBook", "web"));
        assert_eq!(label("a", "MacBook", "web"), label("a", "MacBook", "web"));
        let long = label("a", "Der große Rechner im Büro", &"x".repeat(80));
        assert!(long.len() <= 32 && long.is_ascii(), "{long}");
        assert!(label("a", "电脑", "").starts_with("pc."));
    }
    #[test]
    fn a_card_is_good_for_one_session_and_one_side() -> Result<()> {
        let key = anybody();
        let session = "transcript of this very connection";
        let mut card = json!({"id":key.public().to_string(),"name":"Desk","platform":"win32","version":"0.9.0"});
        card["sign"] = json!(hex::encode(key.sign(&signed(session, "helper")).to_bytes()));
        assert_eq!(proven(&card, session, "helper").unwrap()["name"], "Desk");
        assert!(proven(&card, session, "host").is_none());
        assert!(proven(&card, "another one", "helper").is_none());
        let mut other = card.clone();
        other["id"] = json!(anybody().public().to_string());
        assert!(proven(&other, session, "helper").is_none());
        assert!(proven(&V::Null, session, "helper").is_none());
        // This computer's own card is no other computer.
        let own = super::card(session, "helper")?;
        assert!(proven(&own, session, "helper").is_none());
        Ok(())
    }
    #[tokio::test]
    async fn two_computers_link_with_a_code_and_then_talk() -> Result<()> {
        let (shows, types) = code_keys("7K4M-92QX")?;
        let (here, there) = (anybody(), anybody());
        let a = place(shows, PAIR).await?;
        let b = place(types.clone(), PAIR).await?;
        // Somebody without the code is let go, and the code still works afterwards.
        let stranger = place(anybody(), PAIR).await?;
        let work = async {
            let shown = async {
                let caller = meet(&a, types.public(), here.public()).await?;
                ensure!(caller.hello["id"] == there.public().to_string());
                ensure!(caller.hello["lets"].is_null());
                let mut reply = about_me();
                reply["id"] = json!(here.public().to_string());
                reply["lets"] = full();
                caller.tell(&reply).await
            };
            let typed = async {
                let c = stranger.connect(a.addr(), PAIR).await?;
                c.closed().await;
                link(&b, a.addr(), there.public(), &V::Null).await
            };
            let (_, got) = tokio::try_join!(shown, typed)?;
            ensure!(got["lets"] == full() && got["id"] == here.public().to_string());

            // From now on they know each other by key.
            let (c, d) = (place(here, LINK).await?, place(there, LINK).await?);
            let to = c.addr();
            let answers = async {
                let c = c.accept().await.context("Closed")?.await?;
                for _ in 0..2 {
                    let (tx, rx) = c.accept_bi().await?;
                    serve(tx, rx, 4096, async |v| {
                        ensure!(v["say"] == "hello", "No such thing. (NOT_ALLOWED)");
                        Ok(json!({"said":v["say"]}))
                    })
                    .await?;
                }
                // More than this side takes: it hangs up on that request, and nothing is done.
                let (tx, rx) = c.accept_bi().await?;
                ensure!(
                    serve(tx, rx, 64, async |_| panic!("too long"))
                        .await
                        .is_err()
                );
                anyhow::Ok(())
            };
            let asks = async {
                let c = d.connect(to, LINK).await?;
                let mut out = vec![];
                for word in ["hello", "bye"] {
                    let mut rx = say(&c, &json!({"say":word})).await?;
                    out.push(serde_json::from_slice::<V>(&rx.read_to_end(4096).await?)?);
                }
                ensure!(say(&c, &json!({"say":"x".repeat(200)})).await.is_err());
                ensure!(out[0]["ok"]["said"] == "hello");
                ensure!(out[1]["error"] == "No such thing. (NOT_ALLOWED)");
                Ok(())
            };
            tokio::try_join!(answers, asks)?;
            Ok(())
        };
        timeout(SECOND * 20, work).await?
    }

    /// A line that lets through this many bytes a second, and keeps the rest waiting in a long
    /// queue, as the way over a relay does.
    async fn slow_way(to: std::net::SocketAddr, rate: usize) -> Result<std::net::SocketAddr> {
        use tokio::net::UdpSocket;
        let near = Arc::new(UdpSocket::bind("127.0.0.1:0").await?);
        let far = Arc::new(UdpSocket::bind("[::1]:0").await?);
        far.connect(to).await?;
        let at = near.local_addr()?;
        let caller = Arc::new(Mutex::new(None));
        for there in [true, false] {
            let (tx, mut rx) = tokio::sync::mpsc::channel::<Vec<u8>>(1200);
            let (near, far, caller) = (near.clone(), far.clone(), caller.clone());
            let (near2, far2, caller2) = (near.clone(), far.clone(), caller.clone());
            tokio::spawn(async move {
                let mut buf = vec![0; 2048];
                loop {
                    let n = if there {
                        let Ok((n, from)) = near.recv_from(&mut buf).await else {
                            continue;
                        };
                        *caller.lock().unwrap() = Some(from);
                        n
                    } else {
                        let Ok(n) = far.recv(&mut buf).await else {
                            continue;
                        };
                        n
                    };
                    // A full queue loses what comes.
                    let _ = tx.try_send(buf[..n].to_vec());
                }
            });
            tokio::spawn(async move {
                while let Some(b) = rx.recv().await {
                    tokio::time::sleep(Duration::from_secs_f64(b.len() as f64 / rate as f64)).await;
                    let from = *caller2.lock().unwrap();
                    let _ = match from {
                        Some(from) if !there => near2.send_to(&b, from).await,
                        _ => far2.send(&b).await,
                    };
                }
            });
        }
        Ok(at)
    }
    /// The case from the first film: several pieces of a file at once on a slow line. Each took
    /// longer than five seconds to begin, so the line was taken for dead and thrown away.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_slow_line_full_of_a_file_is_not_dead() -> Result<()> {
        // One has only the new kind of address and the other only the old one, so they cannot find a
        // way around the slow line.
        let a = place_at("[::1]:0", anybody(), LINK).await?;
        let b = place(anybody(), LINK).await?;
        let real = *a.addr().ip_addrs().next().context("No address")?;
        let to = EndpointAddr::new(a.id()).with_ip_addr(slow_way(real, 40_000).await?);
        tokio::spawn(async move {
            while let Some(call) = a.accept().await {
                let Ok(c) = call.await else { continue };
                tokio::spawn(async move {
                    while let Ok((tx, rx)) = c.accept_bi().await {
                        tokio::spawn(serve(tx, rx, ASKS, async |v| {
                            Ok(json!({"data":"x".repeat(v["many"].as_u64().unwrap() as usize)}))
                        }));
                    }
                });
            }
        });
        let c = b.connect(to, LINK).await?;
        let began = Instant::now();
        let ask = async |v: V| -> Result<Duration> {
            let many = v["many"].as_u64().unwrap() as usize;
            let mut rx = while_heard(&c, SECOND * 5, SECOND * 60, say(&c, &v)).await?;
            let got: V = serde_json::from_slice(&rx.read_to_end(ANSWERS).await?)?;
            ensure!(string(&got["ok"]["data"]).len() == many);
            Ok(began.elapsed())
        };
        let file = |out: usize| json!({"do":"agent","request":{"op":"files","pad":"y".repeat(out)},"many":262_000 - out});
        let step = async {
            tokio::time::sleep(SECOND * 2).await;
            let at = began.elapsed();
            let done = ask(json!({"do":"agent","request":{"op":"click"},"many":900})).await?;
            Ok(done - at)
        };
        let (one, two, step) = tokio::try_join!(ask(file(0)), ask(file(250_000)), step)?;
        let slowest = one.max(two);
        println!("a file after {slowest:?}, a step meanwhile {step:?}");
        // Else there is another way around the slow one, and this shows nothing.
        ensure!(slowest > SECOND * 6, "too fast: {slowest:?}");
        ensure!(step < slowest / 2, "a step waited for the file: {step:?}");
        // Silence still means dead.
        let quiet = while_heard(&c, SECOND, SECOND * 9, std::future::pending::<Result<()>>());
        let t = Instant::now();
        ensure!(quiet.await.is_err() && t.elapsed() < SECOND * 8);
        Ok(())
    }
}
