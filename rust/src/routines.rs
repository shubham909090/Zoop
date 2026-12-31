//! Routines and rules. A routine is what the user showed once, and Zoop does it again: "see what I
//! did, now you". A rule starts one by itself: "when I do this, you do that".
//! - A routine is a list of calls of the simple tools, the same ones a model uses. So each of its
//!   steps looks at the window first, goes by names and not by places, and stops when it is not sure.
//! - It needs no model. When a step does not fit any more, it says which one, and an agent or the user
//!   goes on from there.
//! - Only what the user does with their own hands starts a rule. What agents and routines do does not,
//!   so no rule can start itself.
//! - Everything is in one file of this computer, and each thing can be changed, turned off or deleted.
use crate::cli::simple::{self, Simple};
use crate::follow::{Step, Wish, quoted};
use crate::links::Guest;
use crate::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

/// What a step can be. "user" is one that only the user does, like a password.
const TOOLS: [&str; 14] = [
    "open_app",
    "open_website",
    "click",
    "type_text",
    "change_text",
    "press_key",
    "select_option",
    "scroll",
    "drag",
    "files",
    "wait_for",
    "use_computer",
    "copy_file",
    "user",
];
const MOST: usize = 200;

// ---------------------------------------------------------------- the file

static SHELF: Mutex<Option<V>> = Mutex::new(None);
fn file() -> Result<PathBuf> {
    Ok(profile()?.join("routines.json"))
}
fn load() -> Result<V> {
    let file = file()?;
    let mut v: V = match fs::read(&file) {
        // Not one of them is lost because of a file that cannot be read.
        Ok(all) => serde_json::from_slice(&all).or_else(|_| {
            let aside = file.with_extension(format!("damaged-{}.json", now()));
            fs::rename(&file, aside).map(|()| V::Null)
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => V::Null,
        Err(e) => return Err(e).context("The routines cannot be read right now. Try again."),
    };
    if !v.is_object() {
        v = json!({});
    }
    for k in ["routines", "rules"] {
        if !v[k].is_array() {
            v[k] = json!([]);
        }
    }
    Ok(v)
}
fn opened(s: &mut Option<V>) -> Result<V> {
    if s.is_none() {
        *s = Some(load()?);
    }
    Ok(s.clone().unwrap_or_default())
}
fn shelf() -> V {
    opened(&mut SHELF.lock().unwrap()).unwrap_or_default()
}
fn changed<T>(app: &App, f: impl FnOnce(&mut V) -> Result<T>) -> Result<T> {
    let done = {
        let mut s = SHELF.lock().unwrap();
        let mut v = opened(&mut s)?;
        let done = f(&mut v)?;
        ipc::save(&file()?, &v)?;
        *s = Some(v);
        done
    };
    emit(app, "routines:changed", V::Null);
    arm(app);
    startup::stay(app);
    Ok(done)
}
fn rows(v: &V, k: &str) -> Vec<V> {
    v[k].as_array().cloned().unwrap_or_default()
}
fn plain(s: &str) -> String {
    let word = |c: char| if c.is_alphanumeric() { c } else { ' ' };
    let s: String = s.to_lowercase().chars().map(word).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
/// The routine with this name. An agent may only be sure of a whole name.
fn meant(name: &str, guest: Option<&Guest>) -> Result<V> {
    meant_in(&shelf(), name, guest)
}
fn meant_in(shelf: &V, name: &str, guest: Option<&Guest>) -> Result<V> {
    let all = seen(rows(shelf, "routines"), guest);
    let one = all
        .iter()
        .find(|r| plain(string(&r["name"])) == plain(name));
    one.cloned().with_context(|| {
        let names: Vec<_> = all.iter().map(|r| quoted(string(&r["name"]))).collect();
        match names.is_empty() {
            true => "There is no routine yet. The user shows one: follow them (follow, watch_user), then save it.".to_owned(),
            false => format!("There is no routine called {}. There is: {}. Nothing was done.", quoted(name), names.join(", ")),
        }
    })
}
/// Another computer sees and changes only its own ones here. What the user of this one has can say
/// more about them than a window does.
fn seen(all: Vec<V>, guest: Option<&Guest>) -> Vec<V> {
    let own = |r: &V| guest.is_none_or(|g| r["by"] == g.id.as_str());
    all.into_iter().filter(own).collect()
}
/// What a linked computer saved here goes on with what that one may do, whoever starts it.
fn maker(r: &V, guest: Option<&Guest>) -> Result<Option<Guest>> {
    let maker = match r["by"].as_str() {
        None => guest.cloned(),
        Some(id) => Some(links::guest(id).context(
            "The computer that saved this may not use this one any more. Save the routine anew. Nothing was done. (NOT_ALLOWED)",
        )?),
    };
    if let Some(g) = &maker {
        g.need("apps")?;
        if rows(r, "steps").iter().any(|s| s["tool"] == "files") {
            g.need("files")?;
        }
    }
    Ok(maker)
}
fn a_name(name: &str) -> Result<String> {
    let name = peer_name(name, "");
    ensure!(
        !plain(&name).is_empty() && name.chars().count() <= 60,
        "Give the routine a short name, e.g. \"Daily report\"."
    );
    Ok(name)
}

// ---------------------------------------------------------------- from what was shown to steps

fn step(tool: &str, args: V) -> V {
    json!({"tool":tool,"args":args})
}
/// Something that has to be done, and that no step can say.
fn by_user(why: String) -> V {
    step("user", json!({"what":why}))
}
/// The places from which apps are started. That is said by the app that opened.
fn launcher(s: &Step) -> bool {
    let app = s.app.to_lowercase();
    s.kind == "Dock icon"
        || [
            "dock",
            "spotlight",
            "searchhost.exe",
            "searchapp.exe",
            "startmenuexperiencehost.exe",
            "shellexperiencehost.exe",
            "launchpad",
        ]
        .contains(&app.as_str())
        // The taskbar belongs to the Explorer, and is no window with a title.
        || app == "explorer.exe" && s.title.is_empty() && s.did != "open"
        || s.did == "press" && ["cmd+space", "win", "win+s", "ctrl+escape"].contains(&s.what.as_str())
}
/// The box of the system in which a file gets its name or is chosen belongs to the app that shows it.
fn service(app: &str) -> bool {
    let app = app.to_lowercase();
    ["panel service", "openandsavepanel", "uiagent", "pickerhost"]
        .iter()
        .any(|s| app.contains(s))
}
/// An app as open_app knows it.
fn app_name(app: &str) -> String {
    let name = match app.to_lowercase().as_str() {
        "winword.exe" => "Word",
        "excel.exe" => "Excel",
        "powerpnt.exe" => "PowerPoint",
        "outlook.exe" => "Outlook",
        "msedge.exe" => "Microsoft Edge",
        "chrome.exe" => "Google Chrome",
        "firefox.exe" => "Firefox",
        "explorer.exe" => "File Explorer",
        "notepad.exe" => "Notepad",
        "mspaint.exe" => "Paint",
        "calculatorapp.exe" | "win32calc.exe" | "applicationframehost.exe" => "Calculator",
        "systemsettings.exe" => "Settings",
        _ => return app.trim_end_matches(".exe").to_owned(),
    };
    name.to_owned()
}
fn address_bar(s: &Step) -> bool {
    let name = s.what.to_lowercase();
    validation::browser(&s.app)
        && (name.contains("address")
            || name.contains("search bar")
            || name.contains("smart search")
            || name.contains("url"))
}
fn field(s: &Step) -> bool {
    matches!(s.kind.as_str(), "text box" | "text area")
}
/// The steps of the person as calls of the simple tools.
fn compile(shown: &[Step]) -> Vec<V> {
    // Each with the step it comes from, to take back what turns out to be a way to something else.
    let mut out: Vec<(V, usize)> = vec![];
    let mut app = String::new();
    for (i, s) in shown.iter().enumerate() {
        let next = shown.get(i + 1);
        let before = i.checked_sub(1).map(|i| &shown[i]);
        // An app that is looked for by its name, or its icon. The one that opens says it better.
        if launcher(s) || s.did == "press" && s.what == "return" && before.is_some_and(launcher) {
            if s.did == "click" && !s.what.is_empty() && s.app.to_lowercase() != "spotlight" {
                let name = s.what.split(" - ").next().unwrap_or(&s.what);
                out.push((step("open_app", json!({"name":name})), i));
            }
            continue;
        }
        // The first step says where it all begins. And a click on another window goes there.
        if s.did != "open" && !s.app.is_empty() && s.app != app && !service(&s.app) {
            let made = opens(s, true);
            if out.last().is_none_or(|(v, _)| *v != made) {
                out.push((made, i));
            }
            app.clone_from(&s.app);
        }
        if s.private {
            // The box for a password. A click there alone says nothing.
            if s.did != "click" && s.did != "open" {
                let place = app_name(&s.app);
                let again = out.last().is_some_and(|(v, _)| v["tool"] == "user");
                if !again {
                    out.push((
                        by_user(format!("something private in {place}, like a password")),
                        i,
                    ));
                }
            }
            if s.did == "open" {
                app.clone_from(&s.app);
            }
            continue;
        }
        let unnamed = |what: &str| {
            let place = match s.title.as_str() {
                "" => app_name(&s.app),
                title => format!("{} ({})", app_name(&s.app), title),
            };
            by_user(format!("{what} in {place}"))
        };
        // Which of several with this name.
        let name = match (s.row.as_str(), s.what.as_str()) {
            ("", what) => what.to_owned(),
            (row, what) if plain(row) == plain(what) || row.contains('"') => what.to_owned(),
            (row, what) => format!("{what} in row \"{row}\""),
        };
        let made = match s.did {
            "open" => {
                let here = std::mem::replace(&mut app, s.app.clone());
                if here == s.app && !out.is_empty() {
                    // The page or the file that came up is what the last step did. Only an address
                    // that was typed is said shorter.
                    if s.file.starts_with("http") {
                        let typed = shown[..i].iter().rposition(address_bar);
                        let way = |s: &Step| address_bar(s) || s.did == "press";
                        if let Some(from) = typed
                            && shown[from..i].iter().all(way)
                        {
                            let mut from = from;
                            while from > 0 && way(&shown[from - 1]) && shown[from - 1].app == s.app
                            {
                                from -= 1;
                            }
                            out.retain(|(_, at)| *at < from);
                            // The browser alone was only the way there.
                            let alone = step("open_app", json!({"name":app_name(&s.app)}));
                            if out.last().is_some_and(|(v, _)| *v == alone) {
                                out.pop();
                            }
                            out.push((opens(s, true), i));
                        }
                    }
                    continue;
                }
                // How they got there does not matter.
                let mut by_hand = false;
                while let Some((_, at)) = out.last() {
                    let way = &shown[*at];
                    let file = !s.file.is_empty()
                        && !s.file.starts_with("http")
                        && way.did == "double-click"
                        && ["Finder", "explorer.exe"].contains(&way.app.as_str());
                    if !launcher(way) && !file {
                        by_hand = way.did.contains("click") || way.what == "return";
                        break;
                    }
                    out.pop();
                }
                // It can be on top already from the step before.
                let made = opens(s, !by_hand);
                if out.last().is_some_and(|(v, _)| *v == made) {
                    continue;
                }
                made
            }
            "click" | "double-click" | "right-click" => {
                if field(s) || s.kind == "dropdown" && next.is_some_and(|n| n.did == "type") {
                    let goes = |n: &Step| {
                        n.did == "type"
                            && (n.what == s.what || s.what.is_empty() || n.what.is_empty())
                    };
                    // To type there or to look: what is typed says where it goes.
                    if next.is_none_or(|n| goes(n) || n.did != "press" && n.did != "type") {
                        continue;
                    }
                }
                if s.what.is_empty() {
                    unnamed("a click on something without a name")
                } else if let Some(n) = next
                    && s.kind == "menu"
                    && n.what.starts_with(&format!("{} > ", s.what))
                {
                    // The item has the whole way in its name.
                    continue;
                } else if let Some((last, _)) = out.last_mut()
                    && s.did == "click"
                    && s.kind == "menu item"
                    && !s.what.contains(" > ")
                    && last["tool"] == "click"
                    && before.is_some_and(|b| b.kind == "dropdown" && b.app == s.app)
                {
                    let control = last["args"]["control"].clone();
                    *last = step("select_option", json!({"control":control,"option":s.what}));
                    continue;
                } else {
                    match s.did {
                        "click" => step("click", json!({"control":name})),
                        "double-click" => step("click", json!({"control":name,"button":"double"})),
                        _ => step("click", json!({"control":name,"button":"right"})),
                    }
                }
            }
            "type" if s.kind == "blind" => {
                unnamed("typing into something that Zoop could not read")
            }
            "type" => {
                // The same box once more, with all of it.
                if s.field > 0
                    && let Some((_, at)) = out.last()
                    && *at < i
                    && shown[*at].did == "type"
                    && shown[*at].field == s.field
                    && (s.old.is_none() || s.whole.is_some())
                {
                    out.pop();
                }
                let place = match s.what.as_str() {
                    "" => json!({}),
                    _ => json!({"control":name}),
                };
                let with = |mut v: V, text: &str| {
                    v["text"] = json!(text);
                    v
                };
                let all = s.whole.as_deref().filter(|w| !w.is_empty());
                match &s.old {
                    _ if s.text.contains("[private number]") => unnamed("the number of a card"),
                    None if s.text.is_empty() && !s.what.is_empty() => {
                        step("type_text", with(place, ""))
                    }
                    // In which one the cursor is then, nobody knows.
                    None if s.text.is_empty() && s.kind != "text area" => {
                        unnamed("emptying a text box without a name")
                    }
                    None if s.text.is_empty() => {
                        let key = if s.app.ends_with(".exe") {
                            "ctrl+a"
                        } else {
                            "cmd+a"
                        };
                        out.push((step("press_key", json!({"key":key})), i));
                        step("press_key", json!({"key":"delete"}))
                    }
                    None => step("type_text", with(place, &s.text)),
                    Some(_) if all.is_some() => {
                        step("type_text", with(place, all.unwrap_or_default()))
                    }
                    Some(old) if old.is_empty() => step("change_text", json!({"new":s.text})),
                    Some(old) => step("change_text", json!({"old":old,"new":s.text})),
                }
            }
            "double-press" => {
                let once = step("press_key", json!({"key":s.what}));
                out.push((once.clone(), i));
                once
            }
            // The way from one box to the next. What is typed there says where it goes.
            "press"
                if ["tab", "shift+tab"].contains(&s.what.as_str())
                    && before.is_some_and(|b| {
                        b.did == "type" && b.kind == "text box" && b.app == s.app
                    })
                    && next.is_some_and(|n| {
                        n.did == "type" && field(n) && !n.what.is_empty() && n.app == s.app
                    }) =>
            {
                continue;
            }
            "press" => {
                if s.what == "return"
                    && let Some((last, _)) = out.last_mut()
                    && last["tool"] == "type_text"
                    && last["args"]["enter"] != true
                {
                    last["args"]["enter"] = json!(true);
                    continue;
                }
                step("press_key", json!({"key":s.what}))
            }
            "drag" if s.what.is_empty() || s.text.is_empty() => {
                unnamed("dragging something without a name")
            }
            "drag" => step("drag", json!({"from":name,"to":s.text})),
            _ => continue,
        };
        out.push((made, i));
    }
    out.into_iter().map(|(v, _)| v).collect()
}
/// `there`: they went to it themself, so it is the page or the file they had there that counts.
fn opens(s: &Step, there: bool) -> V {
    if s.file.starts_with("http") {
        if there {
            // The user is signed in to this one, maybe not in another.
            let browser = app_name(&s.app);
            return step("open_website", json!({"url":s.file,"browser":browser}));
        }
    } else if !s.file.is_empty() {
        return step("open_app", json!({"name":s.file}));
    }
    step("open_app", json!({"name":app_name(&s.app)}))
}
/// Steps that an agent wrote. `guest`: they are from another computer.
fn checked(steps: &V, guest: bool) -> Result<Vec<V>> {
    let list = steps.as_array().context(
        "Give steps as a list, like [{\"tool\":\"open_app\",\"args\":{\"name\":\"Notes\"}},{\"tool\":\"click\",\"args\":{\"control\":\"New Note\"}}].",
    )?;
    ensure!(
        (1..=MOST).contains(&list.len()),
        "A routine has 1 to {MOST} steps."
    );
    let one = |(n, v): (usize, &V)| -> Result<V> {
        let tool = match string(&v["tool"]) {
            "" => string(&v["name"]),
            tool => tool,
        };
        ensure!(
            TOOLS.contains(&tool),
            "Step {}: there is no step {}. Use one of: {}.",
            n + 1,
            quoted(tool),
            TOOLS.join(", ")
        );
        ensure!(
            !guest || !matches!(tool, "use_computer" | "copy_file"),
            "Step {}: a routine that another computer saves here stays on this computer.",
            n + 1
        );
        let args = match &v["args"] {
            V::Null => &v["arguments"],
            args => args,
        };
        ensure!(
            args.is_object() && args.to_string().len() <= 40_000,
            "Step {}: give args, e.g. {{\"control\":\"Save\"}}.",
            n + 1
        );
        Ok(step(tool, args.clone()))
    };
    list.iter().enumerate().map(one).collect()
}
/// A step in words, for the user and for a model.
pub fn words(v: &V) -> String {
    let a = |k: &str| string(&v["args"][k]);
    let q = |k: &str| {
        let s = a(k).replace('\n', "\\n");
        let short: String = s.chars().take(120).collect();
        quoted(&if short.len() < s.len() {
            short + "…"
        } else {
            short
        })
    };
    let into = match a("control") {
        "" => String::new(),
        _ => format!(" in {}", q("control")),
    };
    match string(&v["tool"]) {
        "open_app" => format!("Open {}", q("name")),
        "open_website" => format!("Open {}", a("url")),
        "click" => match a("button") {
            "double" => format!("Double-click {}", q("control")),
            "right" => format!("Right-click {}", q("control")),
            _ => format!("Click {}", q("control")),
        },
        "type_text" => {
            let enter = match v["args"]["enter"] == true {
                true => ", then Enter",
                false => "",
            };
            match a("text") {
                "" => format!("Empty {}{enter}", q("control")),
                _ => format!("Type {}{into}{enter}", q("text")),
            }
        }
        "change_text" => match (a("old"), a("new")) {
            ("", _) => format!("Add {}", q("new")),
            (_, "") => format!("Delete {}", q("old")),
            _ => format!("Change {} to {}", q("old"), q("new")),
        },
        "press_key" => format!("Press {}", a("key")),
        "select_option" => format!("Choose {}{into}", q("option")),
        "scroll" => format!("Scroll {}{into}", a("direction")),
        "drag" => format!("Drag {} to {}", q("from"), q("to")),
        "files" => format!("{} the file {} {}", a("action"), q("path"), a("to"))
            .trim()
            .to_owned(),
        "wait_for" => format!("Wait until {} is there", q("text")),
        "use_computer" => format!("Go to {}", q("name")),
        "copy_file" => format!(
            "Copy {}{}{}",
            q("path"),
            if a("from").is_empty() {
                String::new()
            } else {
                format!(" from {}", a("from"))
            },
            if a("to").is_empty() {
                String::new()
            } else {
                format!(" to {}", a("to"))
            }
        ),
        "user" => format!("You do this yourself: {}", a("what")),
        tool => tool.to_owned(),
    }
}
fn numbered(steps: &[V]) -> String {
    let line = |(n, s): (usize, &V)| format!("{}. {}", n + 1, words(s));
    steps
        .iter()
        .enumerate()
        .map(line)
        .collect::<Vec<_>>()
        .join("\n")
}
/// The boxes that are filled, so that another text can go there the next time.
fn blanks(steps: &[V]) -> Vec<String> {
    let mut all = vec![];
    for s in steps.iter().filter(|s| s["tool"] == "type_text") {
        let (at, text) = (string(&s["args"]["control"]), string(&s["args"]["text"]));
        let name = if at.is_empty() { text } else { at };
        if !name.is_empty() && !all.iter().any(|n| n == name) {
            all.push(name.to_owned());
        }
    }
    all
}
/// Words on buttons, which mean the button and not what the user filled in.
const BUTTONS: [&str; 22] = [
    "add", "apply", "back", "cancel", "close", "continue", "create", "delete", "done", "edit",
    "new", "next", "no", "ok", "open", "print", "save", "search", "send", "share", "submit", "yes",
];
/// Other texts for this time: by the name of the box, or by the text that was shown.
fn filled(steps: &[V], values: &V) -> Result<Vec<V>> {
    let mut steps = steps.to_vec();
    for (name, new) in values.as_object().into_iter().flatten() {
        let new = new.as_str().map_or_else(|| new.to_string(), str::to_owned);
        let mut hit = false;
        let boxed: Vec<usize> = (0..steps.len())
            .filter(|i| {
                steps[*i]["tool"] == "type_text"
                    && plain(string(&steps[*i]["args"]["control"])) == plain(name)
            })
            .collect();
        if let [one] = boxed.as_slice() {
            steps[*one]["args"]["text"] = json!(new);
            hit = true;
        }
        ensure!(
            boxed.len() < 2,
            "{} boxes of this routine are called {}. Say which one by the text that goes there now: {}. Nothing was done.",
            boxed.len(),
            quoted(name),
            boxed
                .iter()
                .map(|i| quoted(string(&steps[*i]["args"]["text"])))
                .collect::<Vec<_>>()
                .join(", ")
        );
        if !hit {
            // "Save" can be a word that is typed, and the button all the same.
            let button = BUTTONS.contains(&plain(name).as_str());
            for s in &mut steps {
                let said: &[&str] = match string(&s["tool"]) {
                    "type_text" | "wait_for" => &["text"],
                    "change_text" => &["old", "new"],
                    "select_option" => &["option"],
                    "open_app" => &["name"],
                    "open_website" => &["url"],
                    "click" if !button => &["control"],
                    "drag" => &["from", "to"],
                    _ => &[],
                };
                for k in said {
                    if s["args"][*k].as_str() == Some(name) {
                        s["args"][*k] = json!(new);
                        hit = true;
                    }
                }
            }
        }
        ensure!(
            hit,
            "This routine has no box or text {}. It has: {}. Nothing was done.",
            quoted(name),
            blanks(&steps).join(", ")
        );
    }
    Ok(steps)
}

// ---------------------------------------------------------------- doing it

/// The one that is done now.
struct Now {
    name: String,
    stop: Arc<AtomicBool>,
}
static NOW: Mutex<Option<Now>> = Mutex::new(None);
/// What went wrong with a rule, for the sign on the screen.
static SAYS: Mutex<Option<(Instant, String)>> = Mutex::new(None);
struct Running(Arc<AtomicBool>);
impl Running {
    fn begin(name: &str) -> Result<Self> {
        let mut now = NOW.lock().unwrap();
        if let Some(n) = &*now {
            bail!(
                "The routine {} is still being done. Nothing was done. (ROUTINE_BUSY)",
                quoted(&n.name)
            );
        }
        let stop = Arc::new(AtomicBool::new(false));
        *now = Some(Now {
            name: name.to_owned(),
            stop: stop.clone(),
        });
        *SAYS.lock().unwrap() = None;
        Ok(Self(stop))
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        *NOW.lock().unwrap() = None;
    }
}
/// What the sign on the screen says of it.
pub fn at_work() -> Option<String> {
    if let Some(n) = &*NOW.lock().unwrap() {
        return Some(format!("Doing {}", quoted(&n.name)));
    }
    let mut says = SAYS.lock().unwrap();
    if says
        .as_ref()
        .is_some_and(|(at, _)| at.elapsed() > Duration::from_secs(8))
    {
        *says = None;
    }
    says.as_ref().map(|(_, s)| s.clone())
}
/// The person pressed Stop.
pub fn stop() -> bool {
    let said = SAYS.lock().unwrap().take().is_some();
    match &*NOW.lock().unwrap() {
        Some(n) => {
            n.stop.store(true, Ordering::Release);
            true
        }
        None => said,
    }
}
/// The same as an agent here would ask for. It is in a box, because an agent can ask for a routine.
fn hands(app: App, r: V) -> simple::Reply {
    Box::pin(async move { agent(app, &r).await })
}
/// And on a linked computer, which can have asked for this routine itself.
fn away(app: &App, on: &str, v: V) -> simple::Reply {
    let (app, on) = (app.clone(), on.to_owned());
    Box::pin(async move { links::on(&app, &on, &v).await })
}
struct Doer {
    app: App,
    guest: Option<Guest>,
    agent: String,
    desk: Arc<tokio::sync::Mutex<Simple>>,
    /// The linked computer on which it goes on, by id.
    on: Option<String>,
    stop: Arc<AtomicBool>,
}
impl Doer {
    async fn call(&self, tool: &str, args: &V) -> (String, bool) {
        if let Some(on) = &self.on {
            // That one has browsers of its own.
            let mut args = args.clone();
            if tool == "open_website"
                && let Some(a) = args.as_object_mut()
            {
                a.remove("browser");
            }
            let v = json!({"tool":{"name":tool,"arguments":args},"agent":self.agent,"spare":true});
            return match away(&self.app, on, v).await {
                Ok(v) => (string(&v["text"]).to_owned(), v["failed"] == true),
                Err(e) => (e.to_string(), true),
            };
        }
        let mut desk = self.desk.lock().await;
        desk.spare_pictures(true);
        let (text, _, failed) = desk.call_sent(Instant::now(), tool, args).await;
        desk.spare_pictures(false);
        (text, failed)
    }
    fn stopped(&self, tool: &str) -> Result<()> {
        ensure!(
            !self.stop.load(Ordering::Acquire),
            "The user pressed Stop. Go on only when they say so. (STOPPED_THERE)"
        );
        if let Some(g) = &self.guest {
            let keys: &[&str] = match tool {
                "files" => &["apps", "files"],
                _ => &["apps"],
            };
            for key in keys {
                g.need(key)?;
            }
            links::still(&self.app, g, keys)?;
        }
        Ok(())
    }
    /// One step. What is not there yet can still come: a page loads, a window opens.
    async fn step(&mut self, s: &V) -> Result<String> {
        let (tool, args) = (string(&s["tool"]), &s["args"]);
        self.stopped(tool)?;
        match tool {
            "user" => bail!(
                "This step is for the user: {}. Ask them to do it, or do it yourself if it is not private.",
                string(&args["what"])
            ),
            "use_computer" => {
                self.on = links::one_of(string(&args["name"]))?;
                return Ok(String::new());
            }
            "copy_file" => return self.copy(args).await,
            _ => {}
        }
        let until = Instant::now() + Duration::from_secs(12);
        let mut looked = 0;
        loop {
            self.stopped(tool)?;
            let (text, failed) = self.call(tool, args).await;
            if !failed {
                return Ok(text);
            }
            // Seen for the first time: the simple tools want the same call once more.
            if text.contains(simple::UNSEEN) && looked < 2 {
                looked += 1;
            } else if !not_yet(&text) || Instant::now() > until {
                bail!("{text}");
            }
            tokio::time::sleep(Duration::from_millis(if looked > 0 { 300 } else { 700 })).await;
        }
    }
    async fn copy(&self, args: &V) -> Result<String> {
        let of = |k: &str| links::one_of(string(&args[k]));
        let (from, to) = (of("from")?, of("to")?);
        let (on, action) = match (&from, &to) {
            (Some(from), None) => (from, "fetch"),
            (None, Some(to)) => (to, "send"),
            _ => bail!("Say from or to which other computer the file goes."),
        };
        let mut r = json!({"op":"files","action":action,"path":args["path"],"agent":self.agent});
        if let Some(folder) = args["folder"].as_str().filter(|f| !f.is_empty()) {
            r["to"] = json!(format!("{}/", folder.trim_end_matches(['/', '\\'])));
        }
        let done = away(&self.app, on, json!({"kind":"engine","request":r})).await?;
        Ok(format!("Copied to {}", string(&done["path"])))
    }
}
/// Nothing was done because it was not there, and it may come. Anything else is not tried again:
/// some answers ask for the same call as a yes.
fn not_yet(text: &str) -> bool {
    let first = text.lines().next().unwrap_or_default();
    [
        "There is nothing named",
        "This window has no text box yet",
        "This page has no text box",
        "No open window matches",
        "It is switched off (disabled) now",
        "Not done: the step before",
    ]
    .iter()
    .any(|s| first.contains(s))
}
/// Does the routine. Steps before `from` are done already.
async fn run(app: &App, name: &str, v: &V, guest: Option<&Guest>, rule: bool) -> Result<V> {
    let routine = meant(name, guest)?;
    ensure!(
        guest.is_none() || string(&v["on"]).is_empty(),
        "A routine that another computer starts here stays on this computer. Nothing was done. (NOT_ALLOWED)"
    );
    let guest = maker(&routine, guest)?;
    let guest = guest.as_ref();
    let name = string(&routine["name"]).to_owned();
    let steps = filled(&rows(&routine, "steps"), &v["values"])?;
    let from = v["from"].as_u64().unwrap_or(1).max(1) as usize;
    ensure!(
        from <= steps.len(),
        "This routine has {} steps. Nothing was done.",
        steps.len()
    );
    let running = Running::begin(&name)?;
    links::show_sign(app);
    let agent = match string(&v["agent"]) {
        "" => "routine".to_owned(),
        a => a.to_owned(),
    };
    let on = match string(&v["on"]) {
        "" => routine["on"].as_str().map(str::to_owned),
        at => links::one_of(at)?,
    };
    let desk = match guest {
        Some(g) => links::desk(app, g, &agent),
        None => {
            let up = app.clone();
            let ask = move |r: V| hands(up.clone(), r);
            Arc::new(tokio::sync::Mutex::new(Simple::new(
                Box::new(ask),
                agent.clone(),
            )))
        }
    };
    let mut doer = Doer {
        app: app.clone(),
        guest: guest.cloned(),
        agent,
        desk,
        on,
        stop: running.0.clone(),
    };
    // Where it was when it goes on in the middle.
    for s in steps[..from - 1]
        .iter()
        .filter(|s| s["tool"] == "use_computer")
    {
        doer.step(s).await?;
    }
    let mut last = String::new();
    // How long each step took.
    let mut ms = vec![];
    for (n, s) in steps.iter().enumerate().skip(from - 1) {
        let began = Instant::now();
        let done = doer.step(s).await;
        ms.push(began.elapsed().as_millis() as u64);
        match done {
            Ok(text) => last = text,
            Err(e) => {
                let left: Vec<String> = steps[n..]
                    .iter()
                    .enumerate()
                    .map(|(i, s)| format!("{}. {}", n + i + 1, words(s)))
                    .collect();
                let short: String = e.to_string().chars().take(4000).collect();
                return Ok(
                    json!({"ok":false,"routine":name,"ms":ms,"done":n + 1 - from,"stopped_at":n + 1,"why":short,"left":left.join("\n"),
                    "next":format!("Do step {} in another way, or ask the user. Then go on: run the routine from step {}. If it changed for good, change that step of the routine too.", n + 1, n + 2)}),
                );
            }
        }
    }
    if rule {
        // It stays for the user, who wanted it.
        doer.call("clean_up", &json!({"leave_open":true})).await;
    }
    let short: String = last.chars().take(2500).collect();
    Ok(
        json!({"ok":true,"routine":name,"ms":ms,"done":steps.len() + 1 - from,"now":short,
        "next":"All steps are done. Look at what the last one shows, and tell the user."}),
    )
}

// ---------------------------------------------------------------- rules

/// May this rule run now? One that another computer made ends with what that one may do here.
fn holds(rule: &V) -> bool {
    if rule["on"] != true {
        return false;
    }
    match rule["by"].as_str() {
        None => local_trusted(),
        Some(id) => {
            let lets = links::lets_now(id);
            lets["apps"] == true && lets["see"] == true && lets["ask"] != true
        }
    }
}
static APP: std::sync::OnceLock<App> = std::sync::OnceLock::new();
/// Zoop looks at what the user does only while a rule needs it.
pub fn arm(app: &App) {
    let _ = APP.set(app.clone());
    follow::on_step(heard);
    let rules: Vec<V> = rows(&shelf(), "rules").into_iter().filter(holds).collect();
    let texts = |r: &V| matches!(string(&r["when"]["did"]), "type" | "");
    let on = !rules.is_empty() && missing_permissions(false, false).is_empty();
    let texts = rules.iter().any(texts);
    if !follow::armed(on, texts) {
        std::thread::spawn(move || {
            let _ = follow::for_rules(on, texts);
        });
    }
}
/// Is there a rule that is on? Then Zoop has to be there.
pub fn any() -> bool {
    rows(&shelf(), "rules").iter().any(|r| r["on"] == true)
}
/// The user did something. Called for each step, so it is quick.
fn heard(s: &Step) {
    static LAST: Mutex<Option<HashMap<String, (Instant, u64)>>> = Mutex::new(None);
    let Some(app) = APP.get() else { return };
    let rules = rows(&shelf(), "rules");
    for rule in rules.into_iter().filter(holds) {
        if !Wish::from(&rule["when"]).is(s, true) {
            continue;
        }
        let id = string(&rule["id"]).to_owned();
        {
            // One text is told more than once while it grows, and a double click is two.
            let mut last = LAST.lock().unwrap();
            let last = last.get_or_insert_default();
            let had = last.insert(id.clone(), (Instant::now(), s.field));
            if had.is_some_and(|(at, field)| {
                at.elapsed() < Duration::from_secs(3) || s.field > 0 && field == s.field
            }) {
                continue;
            }
        }
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            // What the user did comes first.
            tokio::time::sleep(Duration::from_millis(600)).await;
            let name = string(&rule["do"]).to_owned();
            let guest = rule["by"].as_str().and_then(links::guest);
            if rule["by"].is_string() && guest.is_none() {
                return;
            }
            let v = json!({"values":rule["values"]});
            let done = run(&app, &name, &v, guest.as_ref(), true).await;
            let said = match &done {
                Ok(v) if v["ok"] == true => V::Null,
                Ok(v) => json!(format!(
                    "stopped at step {}: {}",
                    v["stopped_at"],
                    string(&v["why"]).lines().next().unwrap_or_default()
                )),
                Err(e) => json!(e.to_string().lines().next().unwrap_or_default()),
            };
            if let Ok(v) = &done
                && v["ok"] != true
            {
                let text = format!("{} stopped at step {}", quoted(&name), v["stopped_at"]);
                *SAYS.lock().unwrap() = Some((Instant::now(), text));
            }
            let ms = done.map_or(V::Null, |v| v["ms"].clone());
            let _ = changed(&app, |all| {
                let rules = all["rules"].as_array_mut().into_iter().flatten();
                for r in rules.filter(|r| r["id"] == id.as_str()) {
                    r["last"] = json!({"at":now(),"wrong":said,"ms":ms});
                }
                Ok(())
            });
        });
    }
}

// ---------------------------------------------------------------- what is asked for

fn rule_words(r: &V) -> String {
    let mut s = format!(
        "When I {}: do {}",
        Wish::from(&r["when"]).says(),
        quoted(string(&r["do"]))
    );
    if r["on"] != true {
        s += " (off)";
    }
    s
}
fn listed(guest: Option<&Guest>) -> V {
    let v = shelf();
    let routines = seen(rows(&v, "routines"), guest).into_iter().map(|r| {
        let steps = rows(&r, "steps");
        let mut one = json!({"name":r["name"],"steps":steps.len(),"boxes":blanks(&steps)});
        if let Some(on) = r["on"].as_str() {
            one["on"] = json!(links::name_of(on).unwrap_or_default());
        }
        one
    });
    let rules = seen(rows(&v, "rules"), guest)
        .into_iter()
        .map(|r| json!({"id":r["id"],"rule":rule_words(&r),"on":r["on"],"last":r["last"]}));
    json!({"ok":true,"routines":routines.collect::<Vec<_>>(),"rules":rules.collect::<Vec<_>>()})
}
/// For agents, here and on linked computers that may use the apps here.
pub async fn command(app: &App, v: &V, guest: Option<&Guest>) -> Result<V> {
    ensure!(
        guest.is_some() || local_trusted(),
        "Routines need the user to let agents use this computer for good: run zoop local start and ask them to choose Always allow. (NOT_ALLOWED)"
    );
    if let Some(g) = guest {
        g.need("apps")?;
    }
    let by = guest.map(|g| g.id.clone());
    let name = string(&v["name"]);
    match string(&v["action"]) {
        "" | "list" => Ok(listed(guest)),
        "show" => {
            let r = meant(name, guest)?;
            let steps = rows(&r, "steps");
            Ok(
                json!({"ok":true,"name":r["name"],"does":numbered(&steps),"steps":steps,"boxes":blanks(&steps),
                "next":"Change a step with action change, step N and args. Other texts for one time: run with values, {\"name of the box\":\"text\"}."}),
            )
        }
        "save" => save(app, v, guest),
        "change" => {
            let (name, steps) = changed(app, |all| edit(all, name, v, guest))?;
            Ok(json!({"ok":true,"name":name,"does":numbered(&steps)}))
        }
        "run" | "do" => run(app, name, v, guest, false).await,
        "delete" => {
            let r = meant(name, guest)?;
            let had = remove(app, string(&r["name"]), by.as_deref())?;
            Ok(json!({"ok":true,"deleted":r["name"],"rules_deleted":had}))
        }
        "when" => {
            // "when: I click Save in Notes", "do: Daily report".
            let said = match string(&v["when"]) {
                "" => name,
                said => said,
            };
            let what = match string(&v["do"]) {
                "" => name,
                what => what,
            };
            let r = meant(what, guest)?;
            let wish = Wish::of(said, string(&v["app"]))?;
            // The one that saved the routine can change it. So the rule may do what that one may.
            let guest = maker(&r, guest)?;
            let by = guest.as_ref().map(|g| g.id.clone());
            if let Some(g) = &guest {
                g.need("see")?;
                ensure!(
                    g.lets["ask"] != true,
                    "This computer asks its user each time, and a rule runs by itself. Its user can turn off Ask first in Zoop there. (NOT_ALLOWED)"
                );
            }
            let id = uuid::Uuid::new_v4().simple().to_string()[..6].to_owned();
            let mut rule = json!({"id":id,"when":wish.json(),"do":r["name"],"on":true,"by":by});
            if v["values"].is_object() {
                filled(&rows(&r, "steps"), &v["values"])?;
                rule["values"] = v["values"].clone();
            }
            let new = rule.clone();
            let same = |a: &V| {
                let keys = ["when", "do", "by", "values"];
                keys.iter().all(|k| a[*k] == new[*k])
            };
            let rule = changed(app, |all| {
                let list = all["rules"].as_array_mut().context("No rules")?;
                if let Some(old) = list.iter_mut().find(|a| same(a)) {
                    old["on"] = json!(true);
                    return Ok(old.clone());
                }
                ensure!(list.len() < MOST, "There are too many rules.");
                list.push(rule.clone());
                Ok(rule)
            })?;
            let missing = missing_permissions(false, true);
            if !missing.is_empty() {
                return Err(permission_error(&missing, guest.is_none(), true));
            }
            // It has to be there after a restart too, unless the user said no to that once.
            if !startup::asked() {
                let _ = startup::set(true);
            }
            Ok(
                json!({"ok":true,"id":rule["id"],"rule":rule_words(&rule),"next":"It works from now on, also without an agent. Tell the user the rule in these words. Only their own clicks and keys start it. They can turn it off in Zoop."}),
            )
        }
        "rule" => {
            let id = match string(&v["id"]) {
                "" => name,
                id => id,
            };
            let set = string(&v["set"]);
            ensure!(
                matches!(set, "on" | "off" | "delete"),
                "Say on, off or delete."
            );
            let rule = change_rule(app, id, set, by.as_deref())?;
            Ok(json!({"ok":true,"rule":rule_words(&rule),"set":set}))
        }
        _ => bail!("Use list, show, save, change, run, delete, when or rule."),
    }
}
/// One step is another, goes, or comes in before it. Two agents can do that at the same moment.
fn edit(all: &mut V, name: &str, v: &V, guest: Option<&Guest>) -> Result<(String, Vec<V>)> {
    let mut r = meant_in(all, name, guest)?;
    let at = v["step"].as_u64().unwrap_or(0) as usize;
    let mut steps = rows(&r, "steps");
    ensure!(
        (1..=steps.len()).contains(&at),
        "Give step, a number from 1 to {}. Nothing was changed.",
        steps.len()
    );
    if v["remove"] == true {
        ensure!(
            steps.len() > 1,
            "It is the only step. Use delete for the whole routine."
        );
        steps.remove(at - 1);
    } else {
        let mut new = steps[at - 1].clone();
        if let Some(tool) = v["tool"].as_str() {
            new = step(tool, json!({}));
        }
        let args = v["args"].as_object().context(
            "Give args, e.g. {\"text\":\"Hello\"}, or remove true. Nothing was changed.",
        )?;
        for (k, a) in args {
            new["args"][k] = a.clone();
        }
        let new = checked(&json!([new]), r["by"].is_string())?.remove(0);
        match v["insert"] == true {
            true => steps.insert(at - 1, new),
            false => steps[at - 1] = new,
        }
    }
    r["steps"] = json!(steps);
    if guest.is_some() {
        maker(&r, guest)?;
    }
    let name = string(&r["name"]).to_owned();
    put(all, r)?;
    Ok((name, steps))
}
fn save(app: &App, v: &V, guest: Option<&Guest>) -> Result<V> {
    let name = a_name(string(&v["name"]))?;
    let given = !v["steps"].is_null();
    let steps = if given {
        checked(&v["steps"], guest.is_some())?
    } else {
        let who = match guest {
            Some(_) => string(&v["agent"]).to_owned(),
            None => format!("here.{}", string(&v["agent"])),
        };
        let n = |k: &str| v[k].as_u64();
        let shown = follow::shown(&who, n("from"), n("to"));
        compile(&shown.context(
            "You did not follow the user, so there is nothing to save yet. Follow them first (follow, watch_user), ask them to show it, and then save. Or give steps yourself.",
        )?)
    };
    ensure!(
        !steps.is_empty(),
        "The user has not done anything yet that can be repeated. Ask them to show it, then save again."
    );
    ensure!(
        steps.len() <= MOST,
        "That is too much for one routine. Give from and to, the numbers of the first and the last step."
    );
    let on = match (string(&v["on"]), guest) {
        ("", _) => None,
        (_, Some(_)) => bail!("A routine that another computer saves here stays on this computer."),
        (at, None) => links::one_of(at)?,
    };
    let by = guest.map(|g| &g.id);
    let new = json!({"name":name,"steps":steps,"on":on,"by":by,"made":now()});
    maker(&new, guest)?;
    changed(app, |all| put(all, new))?;
    let open = steps.iter().filter(|s| s["tool"] == "user").count();
    let next = match open {
        0 => {
            "Check these steps with the user. Then run it once to see that it works. To start it by itself: action when, e.g. when \"I click Save in Notes\"."
        }
        _ => {
            "It stops at each step that begins with \"You do this yourself\". If one is not private and you know how to do it, change that step. Check the rest with the user."
        }
    };
    Ok(json!({"ok":true,"name":name,"does":numbered(&steps),"boxes":blanks(&steps),"next":next}))
}
fn put(all: &mut V, new: V) -> Result<()> {
    let name = string(&new["name"]).to_owned();
    let list = all["routines"].as_array_mut().context("No routines")?;
    let same = |s: &V| plain(string(s)) == plain(&name);
    // The user and each computer have names of their own, but a rule knows only the name.
    ensure!(
        !list
            .iter()
            .any(|r| same(&r["name"]) && r["by"] != new["by"]),
        "There is another routine with this name on this computer. Take another name."
    );
    match list.iter_mut().find(|r| same(&r["name"])) {
        Some(old) => *old = new,
        None => {
            ensure!(
                list.len() < MOST,
                "There are too many routines. Delete one first."
            );
            list.push(new);
        }
    }
    // "Report" can be "REPORT" now, and its rules say so too.
    let rules = all["rules"].as_array_mut().into_iter().flatten();
    for r in rules.filter(|r| same(&r["do"])) {
        r["do"] = json!(name);
    }
    Ok(())
}
fn remove(app: &App, name: &str, by: Option<&str>) -> Result<usize> {
    changed(app, |all| {
        let mine = |r: &V| by.is_none() || r["by"].as_str() == by;
        let list = all["routines"].as_array_mut().context("No routines")?;
        let same = |s: &V| plain(string(s)) == plain(name);
        list.retain(|r| !same(&r["name"]) || !mine(r));
        let rules = all["rules"].as_array_mut().context("No rules")?;
        let had = rules.len();
        rules.retain(|r| !same(&r["do"]) || !mine(r));
        Ok(had - rules.len())
    })
}
fn change_rule(app: &App, id: &str, set: &str, by: Option<&str>) -> Result<V> {
    changed(app, |all| {
        let list = all["rules"].as_array_mut().context("No rules")?;
        let at = list
            .iter()
            .position(|r| r["id"] == id && (by.is_none() || r["by"].as_str() == by))
            .with_context(|| format!("There is no rule {}. Look at the list.", quoted(id)))?;
        if set == "delete" {
            return Ok(list.remove(at));
        }
        list[at]["on"] = json!(set == "on");
        Ok(list[at].clone())
    })
}
/// The window of Zoop: the user sees all of them, and turns off or deletes what they do not want.
pub async fn window(app: &App, ch: &str, a: &V) -> Result<V> {
    let name = string(&a[0]);
    match ch {
        "list" => {
            let v = shelf();
            let from = |r: &V| {
                r["by"]
                    .as_str()
                    .map(|id| links::name_of(id).unwrap_or_default())
            };
            let routines = rows(&v, "routines").into_iter().map(|r| {
                let steps: Vec<String> = rows(&r, "steps").iter().map(words).collect();
                let on = r["on"]
                    .as_str()
                    .map(|id| links::name_of(id).unwrap_or_default());
                json!({"name":r["name"],"steps":steps,"on":on,"from":from(&r)})
            });
            let rules = rows(&v, "rules").into_iter().map(|r| {
                let when = Wish::from(&r["when"]).says();
                json!({"id":r["id"],"when":when,"do":r["do"],"on":r["on"],"from":from(&r),"last":r["last"]})
            });
            Ok(
                json!({"routines":routines.collect::<Vec<_>>(),"rules":rules.collect::<Vec<_>>(),"may":local_trusted()}),
            )
        }
        "run" => run(app, name, &json!({}), None, true).await,
        "stop" => Ok(json!(stop())),
        "delete" => Ok(json!(remove(app, name, None)?)),
        "rule" => {
            change_rule(app, name, string(&a[1]), None)?;
            Ok(V::Null)
        }
        _ => bail!("Unavailable in this build: routines:{ch}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn did(did: &'static str, kind: &str, what: &str, app: &str) -> Step {
        Step {
            did,
            kind: kind.into(),
            what: what.into(),
            app: app.into(),
            ..Default::default()
        }
    }
    fn typed(text: &str, what: &str, app: &str, field: u64) -> Step {
        Step {
            text: text.into(),
            whole: Some(text.into()),
            field,
            ..did("type", "text box", what, app)
        }
    }
    fn open(app: &str, title: &str, file: &str) -> Step {
        Step {
            title: title.into(),
            file: file.into(),
            ..did("open", "", app, app)
        }
    }
    fn lines(steps: &[Step]) -> Vec<String> {
        compile(steps).iter().map(words).collect()
    }

    #[test]
    fn what_was_shown_becomes_short_steps() {
        let shown = [
            did("click", "Dock icon", "Notes", "Dock"),
            open("Notes", "Notes", ""),
            did("click", "button", "New Note", "Notes"),
            did("click", "text box", "Title", "Notes"),
            typed("Rep", "Title", "Notes", 1),
            typed("Report", "Title", "Notes", 1),
            did("press", "", "return", "Notes"),
            did("click", "menu", "File", "Notes"),
            did("click", "menu item", "File > Export as PDF…", "Notes"),
            did("click", "dropdown", "Paper", "Notes"),
            did("click", "menu item", "A4", "Notes"),
            Step {
                row: "Pay rent".into(),
                ..did("click", "button", "Delete", "Notes")
            },
            did("press", "", "cmd+s", "Notes"),
        ];
        assert_eq!(
            lines(&shown),
            [
                "Open \"Notes\"",
                "Click \"New Note\"",
                "Type \"Report\" in \"Title\", then Enter",
                "Click \"File > Export as PDF…\"",
                "Choose \"A4\" in \"Paper\"",
                "Click \"Delete in row \"Pay rent\"\"",
                "Press cmd+s",
            ]
        );
    }
    #[test]
    fn an_address_is_opened_and_a_link_is_clicked() {
        let page = |t: &str, u: &str| open("Google Chrome", t, u);
        let shown = [
            page("New Tab", ""),
            typed("example.com", "Address and search bar", "Google Chrome", 1),
            did("press", "", "return", "Google Chrome"),
            page("Example", "https://example.com/"),
            did("click", "link", "Prices", "Google Chrome"),
            page("Prices", "https://example.com/prices"),
        ];
        assert_eq!(
            lines(&shown),
            ["Open https://example.com/", "Click \"Prices\""]
        );
        // A link in another app opens the browser by itself, and the page can be another next time.
        let shown = [
            did("click", "link", "View order", "Mail"),
            page("Order 5", "https://shop.test/5"),
            did("click", "button", "Print", "Google Chrome"),
        ];
        assert_eq!(
            lines(&shown),
            [
                "Open \"Mail\"",
                "Click \"View order\"",
                "Open \"Google Chrome\"",
                "Click \"Print\"",
            ]
        );
    }
    #[test]
    fn a_file_on_windows_and_what_only_the_user_does() {
        let shown = [
            did("double-click", "row", "Budget.xlsx", "explorer.exe"),
            open("EXCEL.EXE", "Budget.xlsx - Excel", "C:\\Work\\Budget.xlsx"),
            typed("500", "B2", "EXCEL.EXE", 3),
            open("chrome.exe", "Bank", "https://bank.test/login"),
            Step {
                private: true,
                ..did("type", "text box", "", "chrome.exe")
            },
            did("click", "button", "", "chrome.exe"),
        ];
        assert_eq!(
            lines(&shown),
            [
                "Open \"C:\\Work\\Budget.xlsx\"",
                "Type \"500\" in \"B2\"",
                "Open https://bank.test/login",
                "You do this yourself: something private in Google Chrome, like a password",
                "You do this yourself: a click on something without a name in Google Chrome",
            ]
        );
    }
    #[test]
    fn a_part_of_a_long_text_is_changed_and_one_line_is_written_whole() {
        let part = Step {
            text: "Tuesday".into(),
            old: Some("Monday".into()),
            ..did("type", "text area", "", "TextEdit")
        };
        let more = Step {
            text: " world".into(),
            old: Some(String::new()),
            whole: Some("hello world".into()),
            field: 2,
            ..did("type", "text box", "Search", "TextEdit")
        };
        assert_eq!(
            lines(&[part, more]),
            [
                "Open \"TextEdit\"",
                "Change \"Monday\" to \"Tuesday\"",
                "Type \"hello world\" in \"Search\"",
            ]
        );
    }
    #[test]
    fn a_box_is_emptied_by_its_name() {
        let shown = [
            typed("Ana", "Client", "Notes", 1),
            did("press", "", "tab", "Notes"),
            typed("7", "Number", "Notes", 4),
            did("press", "", "tab", "Notes"),
            did("click", "text box", "Amount", "Notes"),
            typed("", "Amount", "Notes", 2),
            typed("", "", "Notes", 3),
            did("double-press", "", "cmd+j", "Notes"),
        ];
        assert_eq!(
            lines(&shown),
            [
                "Open \"Notes\"",
                "Type \"Ana\" in \"Client\"",
                "Type \"7\" in \"Number\"",
                "Press tab",
                "Empty \"Amount\"",
                "You do this yourself: emptying a text box without a name in Notes",
                "Press cmd+j",
                "Press cmd+j",
            ]
        );
    }
    #[test]
    fn a_new_spelling_and_two_changes_at_once() -> Result<()> {
        let click = |c: &str| step("click", json!({"control":c}));
        let new = |name: &str, by: V| json!({"name":name,"steps":[click("A"),click("B")],"by":by});
        let mut all = json!({"routines":[],"rules":[{"id":"1","do":"Report"}]});
        put(&mut all, new("Report", V::Null))?;
        put(&mut all, new("REPORT", V::Null))?;
        assert_eq!(rows(&all, "routines").len(), 1);
        assert_eq!(all["rules"][0]["do"], "REPORT");
        assert!(put(&mut all, new("report", json!("pc"))).is_err());
        for (at, c) in [(1, "One"), (2, "Two")] {
            edit(
                &mut all,
                "report",
                &json!({"step":at,"args":{"control":c}}),
                None,
            )?;
        }
        let steps = rows(&all["routines"][0], "steps");
        assert_eq!(numbered(&steps), "1. Click \"One\"\n2. Click \"Two\"");
        // What another computer saved stays within what that one may do, whoever changes it.
        put(&mut all, new("Theirs", json!("pc")))?;
        let away = json!({"step":1,"tool":"use_computer","args":{"name":"Mac"}});
        assert!(edit(&mut all, "Theirs", &away, None).is_err());
        assert!(edit(&mut all, "REPORT", &away, None).is_ok());
        Ok(())
    }
    #[test]
    fn a_file_that_cannot_be_read_is_not_written_over() -> Result<()> {
        let at = file()?;
        fs::create_dir_all(at.parent().unwrap())?;
        assert_eq!(load()?["rules"], json!([]));
        fs::write(&at, r#"{"routines":[{"name":"A"}]}"#)?;
        assert_eq!(load()?, json!({"routines":[{"name":"A"}],"rules":[]}));
        // A damaged one is kept beside the new one.
        fs::write(&at, "{\"routines\":[")?;
        assert_eq!(load()?["routines"], json!([]));
        let kept = fs::read_dir(at.parent().unwrap())?.flatten();
        assert!(!at.exists());
        assert!(
            kept.into_iter()
                .any(|f| f.file_name().to_string_lossy().contains("damaged"))
        );
        // Something is there and does not open.
        fs::create_dir(&at)?;
        assert!(load().is_err());
        fs::remove_dir(&at)?;
        Ok(())
    }
    #[test]
    fn a_guest_needs_what_its_steps_need() {
        let guest = |files| Guest {
            id: "x".into(),
            name: "PC".into(),
            lets: json!({"see":true,"apps":true,"files":files}),
        };
        let r = json!({"steps":[step("files", json!({"action":"list"}))]});
        assert!(maker(&r, Some(&guest(true))).is_ok());
        assert!(maker(&r, Some(&guest(false))).is_err());
        assert!(maker(&r, None).is_ok_and(|g| g.is_none()));
        // Its computer is not linked any more.
        assert!(maker(&json!({"by":"gone","steps":[]}), None).is_err());
    }
    #[test]
    fn other_texts_for_one_time() -> Result<()> {
        let steps = [
            step("type_text", json!({"control":"Name","text":"Ana"})),
            step("type_text", json!({"control":"Amount","text":"500"})),
            step("click", json!({"control":"Ana"})),
        ];
        assert_eq!(blanks(&steps), ["Name", "Amount"]);
        let now = filled(&steps, &json!({"amount":20,"Ana":"Ben"}))?;
        assert_eq!(now[0]["args"]["text"], "Ben");
        assert_eq!(now[1]["args"]["text"], "20");
        assert_eq!(now[2]["args"]["control"], "Ben");
        assert!(filled(&steps, &json!({"Street":"x"})).is_err());
        // The word that was typed, not the button.
        let steps = [
            step("type_text", json!({"control":"Title","text":"Save"})),
            step("click", json!({"control":"Save"})),
        ];
        let now = filled(&steps, &json!({"Save":"Cancel"}))?;
        assert_eq!(now[0]["args"]["text"], "Cancel");
        assert_eq!(now[1]["args"]["control"], "Save");
        Ok(())
    }
    #[test]
    fn steps_from_an_agent_are_checked() {
        let good = json!([{"tool":"click","args":{"control":"Save"}},{"name":"press_key","arguments":{"key":"cmd+s"}}]);
        assert_eq!(checked(&good, false).unwrap().len(), 2);
        for bad in [
            json!([]),
            json!([{"tool":"terminal","args":{"command":"rm"}}]),
            json!([{"tool":"click"}]),
        ] {
            assert!(checked(&bad, false).is_err(), "{bad}");
        }
        let away = json!([{"tool":"use_computer","args":{"name":"Mac"}}]);
        assert!(checked(&away, false).is_ok() && checked(&away, true).is_err());
    }
    /// A second call can be a yes, for example to replace a file. So only what is not there yet is
    /// tried again.
    #[test]
    fn only_what_is_not_there_yet_is_tried_again() {
        assert!(not_yet(
            "There is nothing named \"Save\" here now, so nothing was done.\nWindow"
        ));
        assert!(!not_yet("Nothing was clicked yet: this replaces a file"));
        assert!(!not_yet(
            "Nothing was changed yet, because this deletes all\nThere is nothing named"
        ));
        assert!(!not_yet(
            "2 controls are named \"Save\", so nothing was done."
        ));
    }
}
