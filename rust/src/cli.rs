use crate::*;
use std::io::{BufRead, Read};
#[path = "simple.rs"]
pub mod simple;
use crate::skill::GUIDE;
const GUIDE_MORE: &str = include_str!("../../skills/zoop/more.md");
fn protocol() -> V {
    serde_json::from_str(include_str!("../bin/protocol.json")).unwrap()
}
fn batch(args: &[&str]) -> Result<V> {
    let mut r = json!({"op":"batch"});
    if args
        .first()
        .is_some_and(|s| s.trim_start().starts_with('['))
    {
        r["steps"] = serde_json::from_str(args[0])?;
        if args.len() > 1 {
            ensure!(args.len() == 3 && args[1] == "--wait-for");
            r["waitFor"] = json!(args[2]);
        }
    } else {
        let mut steps = vec![];
        let mut tokens = args.iter().copied();
        while let Some(op) = tokens.next() {
            ensure!(steps.len() < 12, "Maximum 12 steps");
            let mut take = || tokens.next().context("Missing batch argument");
            let step = match op {
                "focus" | "restore" | "minimize" => {
                    json!({"op":"window","action":op,"windowId":take()?})
                }
                "press" => json!({"op":"press","windowId":take()?,"key":take()?}),
                "type" => json!({"op":"press","windowId":take()?,"text":take()?}),
                "control" => {
                    let action = take()?;
                    let mut step = json!({"op":"control","action":action,"ref":take()?});
                    if action == "select" {
                        step["option"] = json!(take()?);
                    }
                    step
                }
                "click" => json!({"op":"click","ref":take()?}),
                "double-click" => json!({"op":"click","ref":take()?,"double":true}),
                "right-click" => json!({"op":"rightClick","ref":take()?}),
                "set-value" => json!({"op":"setValue","ref":take()?,"text":take()?}),
                "scroll" => {
                    json!({"op":"scroll","ref":take()?,"direction":take()?,"amount":take()?.parse::<u32>()?})
                }
                "windows" => json!({"op":"windows"}),
                "snapshot" | "find" | "wait-for" => {
                    let mut s = json!({"op":"snapshot","windowId":take()?});
                    if op == "find" {
                        s["query"] = json!(take()?)
                    }
                    if op == "wait-for" {
                        r["waitFor"] = json!(take()?)
                    }
                    s
                }
                _ => bail!("Unsupported batch step"),
            };
            steps.push(step);
        }
        r["steps"] = json!(steps);
    }
    for s in r["steps"].as_array_mut().context("Missing steps")? {
        if s["op"] == "press" && s["key"].is_string() {
            let mut key = string(&s["key"]).to_ascii_lowercase();
            if key == "enter" || key.ends_with("+enter") {
                key.truncate(key.len() - 5);
                key.push_str("return");
            }
            s["key"] = json!(key);
        } else if s["op"] == "scroll" && s.get("amount").is_none() {
            s["amount"] = json!(3);
        }
    }
    validation::validate_batch(&r)?;
    Ok(json!({"kind":"engine","request":r}))
}
#[test]
fn shorthand() -> Result<()> {
    assert_eq!(
        batch(&["press", "w-1", "Ctrl+Enter"])?["request"]["steps"][0]["key"],
        "ctrl+return"
    );
    let a = batch(&[
        "focus", "w-1", "press", "w-1", "ctrl+l", "find", "w-1", "Address",
    ])?;
    assert_eq!(a["request"]["steps"][2]["query"], "Address");
    let b = batch(&[
        "set-value",
        "@abc:e1",
        "--literal click",
        "wait-for",
        "w-1",
        "Ready",
    ])?;
    assert_eq!(b["request"]["steps"][0]["text"], "--literal click");
    assert_eq!(b["request"]["waitFor"], "Ready");
    assert!(batch(&["focus", "w-1", "press", "w-1"]).is_err());
    assert!(batch(&["windows", "focus", "w-1"]).is_err());
    assert!(batch(&["click", "@abc:e1", "press", "w-1", "invalid"]).is_err());
    assert!(batch(&["focus", "w-1"].repeat(13)).is_err());
    Ok(())
}
/// What the environment of this command says. The tests are in no session of anybody.
fn said(name: &str) -> Option<String> {
    let said = std::env::var(name).ok()?;
    (!cfg!(test) || name == "ZOOP_AGENT").then_some(said)
}
/// Who this command is from. Agents that gave no name are still not one and the same: each
/// conversation has a number of its own, and so has each tab of a terminal. Without that two of them
/// would work in one window, and each would close what the other opened.
fn this_agent(said: impl Fn(&str) -> Option<String>) -> Option<String> {
    if let Some(name) = said("ZOOP_AGENT") {
        return Some(name);
    }
    // Only numbers that stay the same from one command to the next.
    const SESSIONS: [(&str, &str); 10] = [
        ("CODEX_THREAD_ID", "codex"),
        ("CODEX_SESSION_ID", "codex"),
        ("CLAUDE_CODE_SESSION_ID", "claude"),
        ("T3CODE_THREAD_ID", "agent"),
        ("TMUX_PANE", "terminal"),
        ("ITERM_SESSION_ID", "terminal"),
        ("TERM_SESSION_ID", "terminal"),
        ("WT_SESSION", "terminal"),
        ("KITTY_WINDOW_ID", "terminal"),
        ("WEZTERM_PANE", "terminal"),
    ];
    // One that another one started has the numbers of both.
    let has: Vec<_> = SESSIONS
        .iter()
        .filter_map(|(key, kind)| Some((kind, said(key).filter(|v| !v.is_empty())?)))
        .collect();
    let (kind, _) = has.first()?;
    let all: Vec<&str> = has.iter().map(|(_, v)| v.as_str()).collect();
    let mark = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(all.join(" ")));
    Some(format!("{kind}-{}", &mark[..6]))
}
#[test]
fn each_conversation_is_an_agent_of_its_own() {
    let of = |all: &[(&str, &str)]| {
        this_agent(|k| {
            let one = all.iter().find(|(key, _)| *key == k);
            one.map(|(_, v)| v.to_string())
        })
    };
    let a = of(&[("CLAUDE_CODE_SESSION_ID", "1")]).unwrap();
    assert!(a.starts_with("claude-") && a.len() == 13, "{a}");
    assert_eq!(of(&[("CLAUDE_CODE_SESSION_ID", "1")]).unwrap(), a);
    assert_ne!(of(&[("CLAUDE_CODE_SESSION_ID", "2")]).unwrap(), a);
    // One that Claude started is not Claude.
    let inner = of(&[("CLAUDE_CODE_SESSION_ID", "1"), ("CODEX_THREAD_ID", "9")]).unwrap();
    assert!(inner.starts_with("codex-") && inner != a);
    let named = [("ZOOP_AGENT", "web"), ("CODEX_THREAD_ID", "9")];
    assert_eq!(of(&named).as_deref(), Some("web"));
    assert_eq!(of(&[("TERM_SESSION_ID", "")]), None);
}
fn with_worker(mut req: V, name: Option<&str>) -> Result<V> {
    // A text of several lines goes into the box as lines. A box of one line takes none of it. With
    // tabs it is a table, in an app that has them.
    if let Some(press) = req.get_mut("request").and_then(V::as_object_mut)
        && press.get("op").is_some_and(|op| op == "press")
        && let Some(text) = press.get("text").and_then(V::as_str)
        && text.contains(['\n', '\t'])
    {
        let text = text.replace("\r\n", "\n");
        press.remove("text");
        press.insert("block".into(), json!(text));
        press.insert("as".into(), json!("lines"));
    }
    if req["on"].is_string() {
        req["request"] = with_worker(req["request"].take(), name)?;
    } else if req["kind"] == "engine" && req["request"].get("agent").is_none() {
        let own = this_agent(said);
        if let Some(agent) = name.or(own.as_deref()) {
            ensure!(!agent.is_empty(), "Expected agent name");
            req["request"]["agent"] = json!(agent);
        }
    } else if matches!(string(&req["kind"]), "routine" | "device") {
        let own = this_agent(said);
        let of = match req["kind"] == "routine" {
            true => &mut req,
            false => &mut req["command"],
        };
        if of["kind"] == "routine"
            && of.get("agent").is_none()
            && let Some(agent) = name.or(own.as_deref())
        {
            of["agent"] = json!(agent);
        }
    }
    Ok(req)
}
/// "Amount=500": another text for one box of a routine, this time.
fn value(v: &mut V, said: &str) -> Result<()> {
    let (name, text) = said
        .split_once('=')
        .context("Write it like \"Amount=500\".")?;
    v[name.trim()] = json!(text.trim());
    Ok(())
}
/// zoop local follow, and zoop local routine: what the user shows, and what is made of it.
fn shown_words(cmd: &str, rest: &[String]) -> Result<V> {
    let mut r = json!({});
    let mut words: Vec<&str> = vec![];
    let mut it = rest.iter().map(String::as_str);
    while let Some(a) = it.next() {
        let Some(key) = a.strip_prefix("--") else {
            words.push(a);
            continue;
        };
        let (key, given) = key
            .split_once('=')
            .map_or((key, None), |(k, v)| (k, Some(v)));
        let mut text = || {
            given
                .or_else(|| it.next())
                .with_context(|| format!("--{key} needs a value"))
        };
        match (cmd, key) {
            ("follow", "all" | "stop" | "raw") => r[key] = json!(true),
            ("follow", "until") | (_, "app") => r[key] = json!(text()?),
            ("follow", "wait") | ("routine", "from" | "to") => {
                let n = text()?.parse::<u64>();
                r[key] = json!(n.with_context(|| format!("--{key} needs a number"))?)
            }
            ("routine", "set") => {
                if r["values"].is_null() {
                    r["values"] = json!({});
                }
                value(&mut r["values"], text()?)?
            }
            ("routine", "steps") => {
                r["steps"] = serde_json::from_str(text()?)
                    .context("--steps needs a JSON list, like routine show gives it")?
            }
            ("routine", "on") => r["on"] = json!(text()?),
            ("routine", "remove" | "insert") => r[key] = json!(true),
            _ => bail!("{cmd} has no option --{key}. Run zoop local help."),
        }
    }
    if cmd == "follow" {
        ensure!(
            words.is_empty(),
            "Use follow [--until \"clicks Save\"] [--wait SECONDS] [--app NAME] [--all] [--stop]"
        );
        ensure!(
            r["wait"].as_u64().is_none_or(|n| n <= 3600),
            "Wait at most 3600 seconds"
        );
        r["op"] = json!("follow");
        return Ok(json!({"kind":"engine","request":r}));
    }
    r["kind"] = json!("routine");
    let (action, names) = words.split_first().unwrap_or((&"list", &[]));
    r["action"] = json!(action);
    match (*action, names) {
        ("list", []) => {}
        ("save" | "show" | "run" | "delete", [name]) => r["name"] = json!(name),
        ("change", [name, step, more @ ..]) if more.len() <= 1 => {
            r["name"] = json!(name);
            r["step"] = json!(step.parse::<u64>().context("Give the number of the step")?);
            if let [args] = more {
                let v: V = serde_json::from_str(args)
                    .context("Give what changes as JSON, e.g. '{\"text\":\"Hello\"}'")?;
                match v["tool"].is_string() {
                    true => (r["tool"], r["args"]) = (v["tool"].clone(), v["args"].clone()),
                    false => r["args"] = v,
                }
            }
        }
        ("when", [when, "do", name]) => (r["when"], r["do"]) = (json!(when), json!(name)),
        ("rule", [id, set]) => (r["id"], r["set"]) = (json!(id), json!(set)),
        _ => bail!(
            "Use routine save NAME, run NAME [--set \"Box=text\"], list, show NAME, change NAME STEP '{{...}}', delete NAME, when \"I click Save in Notes\" do NAME, or rule ID on|off|delete."
        ),
    }
    Ok(r)
}
#[test]
fn follow_and_routines_on_the_command_line() -> Result<()> {
    let of = |words: &[&str]| parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    let r = of(&["local", "follow", "--until", "clicks Save", "--wait=90"])?;
    assert_eq!(
        r["command"]["request"],
        json!({"op":"follow","until":"clicks Save","wait":90})
    );
    let r = of(&[
        "on",
        "Office PC",
        "routine",
        "run",
        "Report",
        "--set",
        "Amount = 5=6",
    ])?;
    assert_eq!(r["on"], "Office PC");
    assert_eq!(
        (&r["request"]["action"], &r["request"]["values"]),
        (&json!("run"), &json!({"Amount":"5=6"}))
    );
    let r = of(&["local", "routine", "when", "I click Save", "do", "Report"])?;
    assert_eq!(r["command"]["when"], "I click Save");
    let r = of(&[
        "local",
        "routine",
        "change",
        "Report",
        "2",
        "{\"text\":\"x\"}",
    ])?;
    assert_eq!(
        (&r["command"]["step"], &r["command"]["args"]["text"]),
        (&json!(2), &json!("x"))
    );
    for bad in [
        &["follow", "me"][..],
        &["routine", "save"],
        &["routine", "run", "a", "--x"],
    ] {
        assert!(of(bad).is_err(), "{bad:?}");
    }
    Ok(())
}
#[test]
fn the_same_tab_and_one_window() -> Result<()> {
    let of = |words: &[&str]| parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    let r = of(&["--agent", "web", "go", "w-7", "https://example.com/a?b=1"])?;
    assert_eq!(
        r["request"],
        json!({"op":"launch","windowId":"w-7","app":"https://example.com/a?b=1","agent":"web"})
    );
    assert_eq!(of(&["go", "w-7", "back"])?["request"]["app"], "back");
    assert!(of(&["go", "https://example.com"]).is_err());
    let r = of(&["window", "close", "w-7"])?;
    assert_eq!(
        (
            &r["request"]["op"],
            &r["request"]["action"],
            &r["request"]["windowId"]
        ),
        (&json!("window"), &json!("close"), &json!("w-7"))
    );
    // A name in front counts for the other computer too, and one behind it counts more.
    let r = of(&["--agent", "web", "on", "Office PC", "windows"])?;
    assert_eq!(r["request"]["request"]["agent"], "web");
    let r = of(&["on", "Office PC", "--agent", "mail", "windows"])?;
    assert_eq!(r["request"]["request"]["agent"], "mail");
    Ok(())
}
#[test]
fn several_lines_are_typed_as_lines() -> Result<()> {
    let of = |words: &[&str]| parse(&words.iter().map(|w| w.to_string()).collect::<Vec<_>>());
    let r = of(&["type", "w-1", "Dear Ana,\r\n\nthanks"])?;
    assert_eq!(r["request"]["block"], "Dear Ana,\n\nthanks");
    assert!(r["request"]["as"] == "lines" && r["request"].get("text").is_none());
    assert_eq!(
        of(&["type", "w-1", "Mon\tFish"])?["request"]["block"],
        "Mon\tFish"
    );
    assert_eq!(
        of(&["type", "w-1", "one line"])?["request"]["text"],
        "one line"
    );
    Ok(())
}
fn parse(args: &[String]) -> Result<V> {
    if args.first().is_some_and(|x| x == "--agent") {
        let name = args.get(1).context("Expected agent name")?;
        let req = parse_command(&args[2..])?;
        ensure!(
            req["kind"] != "device",
            "Use local --agent NAME before a local command."
        );
        return with_worker(req, Some(name));
    }
    with_worker(parse_command(args)?, None)
}
fn parse_command(args: &[String]) -> Result<V> {
    let (cmd, rest) = args.split_first().context("Missing command")?;
    if cmd == "on" {
        let (name, rest) = rest
            .split_first()
            .context("Use on \"COMPUTER\" COMMAND, e.g. on \"Office PC\" windows")?;
        let rest = match rest.first() {
            Some(word) if word == "local" => &rest[1..],
            _ => rest,
        };
        let request = match rest.first().map(String::as_str) {
            // There is nothing to start or to ask for: it was allowed when the two were linked.
            None | Some("start" | "stop" | "permissions" | "session" | "wait") => {
                json!({"kind":"session"})
            }
            Some("on" | "computers") => bail!("Name one computer, then one command."),
            Some("--agent") => parse(rest)?,
            // Whose step it is comes on around this, also a name that was given in front.
            Some(_) => parse_command(rest)?,
        };
        return Ok(json!({"on":name,"request":request}));
    }
    if cmd == "computers" {
        let words: Vec<&str> = rest.iter().map(String::as_str).collect();
        return Ok(match words.as_slice() {
            [] | ["list"] => json!({"kind":"computers","action":"list"}),
            ["add", code @ ..] if !code.is_empty() => {
                json!({"kind":"computers","action":"add","code":code.concat()})
            }
            ["forget", name @ ..] if !name.is_empty() => {
                json!({"kind":"computers","action":"forget","name":name.join(" ")})
            }
            _ => bail!("Use computers, computers add CODE or computers forget NAME."),
        });
    }
    if matches!(cmd.as_str(), "follow" | "routine") {
        return shown_words(cmd, rest);
    }
    if cmd == "local" && rest.first().is_some_and(|a| a == "permissions") {
        // --wait blocks until macOS reports the grant (up to two minutes).
        let wait = rest.get(1).is_some_and(|w| w == "--wait");
        ensure!(
            rest.len() == 1 || (rest.len() == 2 && wait),
            "Use local permissions [--wait]"
        );
        return Ok(
            json!({"kind":"device","action":"permissions","waitMs":if wait {120000} else {0}}),
        );
    }
    if cmd == "desk" || cmd == "tab" {
        let id = rest.first().context("Missing window")?;
        let window = |s: &str| {
            s.strip_prefix("w-").is_some_and(|n| {
                (1..=20).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit())
            })
        };
        ensure!(window(id));
        if cmd == "tab" {
            ensure!(
                (3..=4).contains(&rest.len())
                    && matches!(rest[1].as_str(), "ctrl" | "cmd")
                    && rest[2].len() == 1
                    && matches!(rest[2].as_bytes()[0], b'1'..=b'9')
            );
            let key = format!("{}+{}", rest[1], rest[2]);
            return if let Some(text) = rest.get(3) {
                batch(&["press", id, &key, "wait-for", id, text])
            } else {
                batch(&["press", id, &key, "snapshot", id])
            };
        }
        ensure!(rest.len() <= 11);
        let mut steps = vec![];
        for (i, other) in rest.iter().enumerate().skip(1) {
            ensure!(window(other) && !rest[..i].contains(other));
            steps.extend(["minimize", other.as_str()]);
        }
        steps.extend(["focus", id, "windows"]);
        return batch(&steps);
    }
    if cmd == "wait-for" {
        ensure!(
            (2..=3).contains(&rest.len()) && !rest[1].is_empty(),
            "Use wait-for WINDOW \"TEXT\" [SECONDS up to 300]"
        );
        let seconds: u64 = rest.get(2).map_or(Ok(120), |s| s.parse())?;
        ensure!((1..=300).contains(&seconds), "Wait 1 to 300 seconds");
        return Ok(
            json!({"kind":"engine","request":{"op":"snapshot","windowId":rest[0],"query":rest[1],"waitSeconds":seconds}}),
        );
    }
    if cmd == "files" {
        let replace = rest.iter().any(|a| a == "--replace");
        let a: Vec<&str> = rest
            .iter()
            .map(String::as_str)
            .filter(|a| *a != "--replace")
            .collect();
        // Paths here are made absolute; paths on the other computer are sent as given.
        let here = |p: &str| -> Result<String> {
            Ok(
                if p.starts_with('~') || std::path::Path::new(p).is_absolute() {
                    p.to_owned()
                } else {
                    std::env::current_dir()?
                        .join(p)
                        .to_string_lossy()
                        .into_owned()
                },
            )
        };
        let mut r = match (a.first().copied(), a.len()) {
            (Some("ls"), 1) if !replace => json!({"op":"files","action":"list"}),
            (Some("ls"), 2) if !replace => json!({"op":"files","action":"list","path":a[1]}),
            (Some("fetch"), 2 | 3) => {
                let mut r = json!({"op":"files","action":"fetch","path":a[1]});
                if let Some(to) = a.get(2) {
                    r["to"] = json!(here(to)?)
                }
                r
            }
            (Some("send"), 2 | 3) => {
                let mut r = json!({"op":"files","action":"send","path":here(a[1])?});
                if let Some(to) = a.get(2) {
                    r["to"] = json!(to)
                }
                r
            }
            _ => bail!(
                "Use files ls [path], files fetch <path there> [dest here] or files send <path here> [dest there], optionally --replace."
            ),
        };
        if replace {
            r["replace"] = json!(true)
        }
        return Ok(json!({"kind":"engine","request":r}));
    }
    if cmd == "team" {
        let mut args = rest.iter();
        let team = args.next().map_or("status", String::as_str);
        let mut r = json!({"op":"team","team":team,"resources":[]});
        while let Some(k) = args.next() {
            match k.as_str() {
                "--wait" => {
                    r["waitMs"] = json!(args.next().context("Missing wait")?.parse::<u64>()?)
                }
                "--task" => r["task"] = json!(args.next().context("Missing task")?),
                _ => r["resources"].as_array_mut().unwrap().push(json!(k)),
            }
        }
        return Ok(json!({"kind":"engine","request":r}));
    }
    let mut a = Vec::new();
    let mut r = json!({});
    let mut it = rest.iter();
    let mut options = matches!(cmd.as_str(), "windows" | "snapshot" | "click" | "set-value");
    while let Some(arg) = it.next() {
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options && arg.starts_with("--") {
            let (key, v) = arg[2..]
                .split_once('=')
                .map_or((&arg[2..], None), |(k, v)| (k, Some(v)));
            let allowed = match cmd.as_str() {
                "windows" => "app title group",
                "snapshot" => {
                    "app title interactive query role limit deep menu popover visual-fallback changes"
                }
                _ => "verify expect interactive query role limit",
            };
            ensure!(
                allowed.split_whitespace().any(|k| k == key),
                "Invalid option"
            );
            if key == "visual-fallback" {
                ensure!(v.is_none());
                r["visualFallback"] = json!(true);
                r["savePhoto"] = json!(true);
                continue;
            }
            r[key] = if matches!(
                key,
                "group" | "interactive" | "verify" | "deep" | "menu" | "popover" | "changes"
            ) {
                ensure!(v.is_none());
                json!(true)
            } else {
                json!(
                    v.or_else(|| it.next().map(String::as_str))
                        .context("Missing value")?
                )
            };
        } else {
            a.push(arg.as_str());
            if cmd == "set-value" {
                options = false
            }
        }
    }
    let get = |i: usize| a.get(i).copied().context("Missing argument");
    let valid = match cmd.as_str() {
        "wait" | "session" | "status" | "windows" => a.is_empty(),
        "photo" => a.len() <= 1,
        "history" | "clip" => a.len() <= 1,
        "watch" => matches!(a.as_slice(), [] | ["--stop" | "--control"]),
        "click" | "double-click" | "right-click" | "record" | "surface" => a.len() == 1,
        "drag" => matches!(a.len(), 2 | 3),
        "window" if a.first() == Some(&"quit") => {
            a.len() == 3 && !a[2].starts_with("--") && !a[2].trim().is_empty()
        }
        "window" | "press" | "go" => a.len() == 2 && !a.iter().any(|arg| arg.starts_with("--")),
        "type" => a.len() >= 2,
        "scroll" => (2..=3).contains(&a.len()) || a.len() > 3 && a[1] == "to",
        "snapshot" => {
            a.len() <= 5
                && (a.is_empty() != (r.get("app").is_none() && r.get("title").is_none()))
                && (a.len() < 2 || r.get("visualFallback").is_none())
        }
        "shell" => match get(0)? {
            "open" => a.len() == 1,
            "line" => a.len() >= 3,
            "close" | "interrupt" | "read" => a.len() == 2,
            _ => false,
        },
        _ => true,
    };
    ensure!(
        valid,
        "Those arguments do not fit \"{cmd}\". Run zoop local help to see how it is used."
    );
    let op = match cmd.as_str() {
        "local" => {
            let action = get(0)?;
            if matches!(action, "start" | "stop") {
                ensure!(a.len() == 1);
                return Ok(json!({"kind":"device","action":action}));
            }
            ensure!(
                action != "watch",
                "This computer's screen is in front of its user already. Use zoop on \"NAME\" watch for another one."
            );
            ensure!(!matches!(action, "local" | "history" | "handoff" | "admin"));
            return Ok(json!({"kind":"device","action":"run","command":parse(rest)?}));
        }
        "history" => {
            return Ok(
                json!({"kind":"history","offset":a.first().unwrap_or(&"0").parse::<u64>()?}),
            );
        }
        "admin" if get(0)? == "command" => {
            let command = get(1)?;
            let reason = a[2..].join(" ");
            ensure!(
                validation::valid_admin_command(command)
                    && !reason.trim().is_empty()
                    && reason.encode_utf16().count() <= 180
                    && !regex::Regex::new(r"[\p{C}\p{Zl}\p{Zp}]")?.is_match(&reason),
                "Use admin command \"EXACT COMMAND\" REASON"
            );
            return Ok(
                json!({"kind":"session","handoff":true,"repair":"command","command":command,"reason":reason}),
            );
        }
        "admin" => {
            let repair = get(0)?;
            let reason = a[1..].join(" ");
            ensure!(
                matches!(
                    repair,
                    "flush-dns"
                        | "start-printing"
                        | "stop-printing"
                        | "restart-printing"
                        | "check-disk"
                ) && !reason.trim().is_empty()
                    && reason.encode_utf16().count() <= 180
                    && !regex::Regex::new(r"[\p{C}\p{Zl}\p{Zp}]")?.is_match(&reason)
            );
            return Ok(json!({"kind":"session","handoff":true,"repair":repair,"reason":reason}));
        }
        "handoff" => {
            ensure!(rest.is_empty(), "Use handoff with no arguments");
            return Ok(json!({"kind":"session","handoff":true}));
        }
        "session" => return Ok(json!({"kind":"session"})),
        "wait" => return Ok(json!({"kind":"session","waitMs":25000})),
        "status" | "windows" => cmd,
        "snapshot" => {
            if a.len() > 1 {
                r["windowIds"] = json!(a)
            } else if a.len() == 1 {
                r["windowId"] = json!(a[0])
            } else {
                ensure!(r.get("app").or(r.get("title")).is_some())
            }
            cmd
        }
        "control" => {
            r["action"] = json!(get(0)?);
            r["ref"] = json!(get(1)?);
            if a.len() == 3 {
                r["option"] = json!(get(2)?);
            }
            ensure!(
                a.len() <= 3 && validation::valid_control(&r),
                "Use control ACTION REF [OPTION]"
            );
            "control"
        }
        "drag" => {
            (r["ref"], r["to"]) = (json!(get(0)?), json!(get(1)?));
            if a.len() == 3 {
                r["place"] = json!(get(2)?);
            }
            "drag"
        }
        "click" | "double-click" | "right-click" | "set-value" | "scroll" => {
            r["ref"] = json!(get(0)?);
            match cmd.as_str() {
                "set-value" => {
                    get(1)?;
                    r["text"] = json!(a[1..].join(" "));
                    "setValue"
                }
                "right-click" => "rightClick",
                "double-click" => {
                    r["double"] = json!(true);
                    "click"
                }
                "scroll" if get(1)? == "to" => {
                    get(2)?;
                    r["to"] = json!(a[2..].join(" "));
                    "scroll"
                }
                "scroll" => {
                    ensure!(
                        matches!(get(1)?, "down" | "up" | "left" | "right"),
                        "Invalid direction"
                    );
                    r["direction"] = json!(get(1)?);
                    let amount = a.get(2).unwrap_or(&"3").parse::<u32>()?;
                    ensure!((1..=30).contains(&amount), "Invalid scroll amount");
                    r["amount"] = json!(amount);
                    "scroll"
                }
                _ => "click",
            }
        }
        // What this agent opened on the way is closed again.
        "tidy" => {
            r["action"] = json!("close");
            match a.as_slice() {
                [] => {}
                ["--keep", words @ ..] if !words.is_empty() => r["keep"] = json!(words.join(" ")),
                _ => bail!("Use tidy [--keep NAME]"),
            }
            cmd
        }
        "launch" if a.first() == Some(&"--show") => {
            get(1)?;
            r["show"] = json!(true);
            r["app"] = json!(a[1..].join(" "));
            cmd
        }
        "terminal" | "launch" | "surface" => {
            get(0)?;
            r[match cmd.as_str() {
                "terminal" => "command",
                "surface" => "surface",
                _ => "app",
            }] = json!(a.join(" "));
            cmd
        }
        // Another page in the same tab.
        "go" => {
            r["windowId"] = json!(a_window(get(0)?)?);
            r["app"] = json!(get(1)?);
            "launch"
        }
        "window" if a[0] == "close" => {
            r["action"] = json!("close");
            r["windowId"] = json!(a_window(get(1)?)?);
            cmd
        }
        "window" => {
            r["action"] = json!(get(0)?);
            if a[0] == "quit" {
                r["expectedApp"] = json!(a[2]);
            }
            r["windowId"] = json!(get(1)?);
            cmd
        }
        "type" => {
            r["windowId"] = json!(a_window(get(0)?)?);
            r["text"] = json!(a[1..].join(" "));
            "press"
        }
        "press" => {
            r["windowId"] = json!(a_window(get(0)?)?);
            ensure!(
                !validation::quit_shortcut(&get(1)?.to_ascii_lowercase()),
                "Use window quit with the exact app name. Never force."
            );
            r["key"] = json!(get(1)?);
            cmd
        }
        "flow" => {
            ensure!(a.len() == 1, "Use flow with one JSON array");
            r["steps"] = serde_json::from_str(get(0)?)?;
            for s in r["steps"].as_array_mut().context("Missing steps")? {
                if s["op"] == "press" {
                    let key = string(&s["key"]).to_ascii_lowercase();
                    s["key"] = json!(if key == "enter" {
                        "return".to_owned()
                    } else if let Some(prefix) = key.strip_suffix("+enter") {
                        format!("{prefix}+return")
                    } else {
                        key
                    });
                }
            }
            validation::flow_steps(&r)?;
            cmd
        }
        "batch" => return batch(&a),
        "shell" => {
            r["action"] = json!(get(0)?);
            r["line"] = json!("");
            if let Some(id) = a.get(1) {
                r["id"] = json!(id);
                r["line"] = json!(a[2..].join(" "))
            }
            cmd
        }
        "watch" => {
            r["action"] = json!("watch");
            if let Some(how) = a.first() {
                r[&how[2..]] = json!(true);
            }
            "visual"
        }
        "record" => {
            ensure!(matches!(get(0)?, "start" | "stop" | "status"));
            r["action"] = json!(format!("record-{}", a[0]));
            "visual"
        }
        "web" => {
            let action = get(1)?;
            ensure!(matches!(get(0)?, "1" | "2" | "3" | "4"));
            ensure!(
                a.len()
                    == match action {
                        "open" | "close" | "read" => 2,
                        "click" => 3,
                        "fill" => 4,
                        _ => 0,
                    }
            );
            r["slot"] = json!(get(0)?.parse::<u8>()?);
            r["action"] = json!(action);
            if a.len() >= 3 {
                ensure!(regex::Regex::new("^b[a-f0-9]{24}$")?.is_match(get(2)?));
                r["element"] = json!(get(2)?);
            }
            if a.len() == 4 {
                ensure!(
                    get(3)?.encode_utf16().count() <= 2048
                        && !regex::Regex::new(r"[\p{C}]")?.is_match(get(3)?)
                );
                r["text"] = json!(get(3)?);
            }
            "web"
        }
        "gesture" => {
            let gesture = get(0)?;
            ensure!(
                matches!(gesture, "hover" | "double" | "right" | "drag" | "drop")
                    && a.len()
                        == if gesture == "drop" {
                            7
                        } else if gesture == "drag" {
                            6
                        } else {
                            4
                        }
            );
            ensure!(
                !get(1)?.is_empty(),
                "There is no picture to point at yet. Take one with photo, and give the \"frame\" of its answer. Nothing was done."
            );
            r["action"] = json!("gesture");
            r["gesture"] = json!(gesture);
            if gesture == "drop" {
                ensure!(regex::Regex::new(r"^w-[1-9][0-9]{0,19}$")?.is_match(get(6)?));
                r["targetWindowId"] = json!(get(6)?);
            }
            r["frame"] = json!(get(1)?);
            for (key, s) in ["x", "y", "toX", "toY"].iter().zip(&a[2..]) {
                let n = s.parse::<u32>()?;
                ensure!(n < 4096);
                r[*key] = json!(n);
            }
            "visual"
        }
        "photo" | "clip" | "point" => {
            r["action"] = json!(cmd);
            if cmd == "photo" {
                r["savePhoto"] = json!(true);
                if let Some(id) = a.first() {
                    r["windowId"] = json!(a_window(id)?);
                }
            }
            if cmd == "clip" {
                r["savePhoto"] = json!(false);
            }
            if cmd == "clip" && !a.is_empty() {
                let seconds = a[0].parse::<u32>()?;
                ensure!((1..=15).contains(&seconds), "Clip must be 1 to 15 seconds");
                r["seconds"] = json!(seconds)
            }
            if cmd == "point" {
                r["frame"] = json!(get(0)?);
                r["x"] = json!(get(1)?.parse::<u32>()?);
                r["y"] = json!(get(2)?.parse::<u32>()?);
                if a.len() > 3 {
                    r["text"] = json!(a[3..].join(" "))
                }
            }
            "visual"
        }
        _ => bail!(
            "Unknown command \"{cmd}\". Run zoop local help for this computer, or zoop help for everything."
        ),
    };
    r["op"] = json!(op);
    Ok(json!({"kind":"engine","request":r}))
}
/// The keys go to a window, and there to the box with the cursor.
fn a_window(id: &str) -> Result<&str> {
    ensure!(
        !id.starts_with('@'),
        "This takes a window like w-123, and types where its cursor is. For one box use set-value {id} TEXT. Nothing was done."
    );
    ensure!(
        id.strip_prefix("w-").is_some_and(|s| {
            (1..=20).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
        }),
        "\"{id}\" is no window. Use one like w-123, from: windows. Nothing was done."
    );
    Ok(id)
}
/// A computer that lets this one use it. Its name can change, its id does not.
#[derive(Clone)]
struct Far {
    id: String,
    name: String,
    windows: bool,
}
/// All of them. The app keeps the list, and it does not have to run for this.
fn linked() -> Vec<Far> {
    let read = || -> Result<V> {
        let file = profile_home()?.join("computers.json");
        Ok(serde_json::from_slice(&fs::read(file)?)?)
    };
    let book = read().unwrap_or_default();
    let rows = book["computers"].as_array().into_iter().flatten();
    rows.filter(|r| r["uses"].is_object())
        .map(|r| Far {
            id: string(&r["id"]).to_owned(),
            name: string(&r["name"]).to_owned(),
            windows: r["platform"] == "win32",
        })
        .collect()
}
fn names_of(all: &[Far]) -> String {
    let names: Vec<_> = all.iter().map(|f| f.name.as_str()).collect();
    names.join(", ")
}
/// `zoop mcp local` for one connection. Calls run one at a time: each answer shows the
/// window the next call acts on.
struct Local {
    vision: bool,
    agent: String,
    desk: tokio::sync::Mutex<simple::Simple>,
    place: std::sync::Mutex<Place>,
}
/// Where the steps go now, and which computers were used on the way, by id. None is this one.
#[derive(Default)]
struct Place {
    now: Option<String>,
    been: Vec<Option<String>>,
    failed: Option<std::time::Instant>,
}
impl Place {
    fn visit(&mut self, place: &Option<String>) {
        if !self.been.contains(place) {
            self.been.push(place.clone());
        }
    }
}
type Told = (String, Option<String>, bool);
impl Local {
    fn now(&self) -> Option<String> {
        self.place.lock().unwrap().now.clone()
    }
    /// What was sent together with a step that failed was meant for after that step, maybe even
    /// for another computer. So it is not done.
    async fn step(&self, sent: std::time::Instant, name: &str, args: &V) -> Told {
        if let Some(refused) = simple::together(&mut self.place.lock().unwrap().failed, sent, name)
        {
            return refused;
        }
        let done = self.act(sent, name, args).await;
        if done.2 {
            self.place.lock().unwrap().failed = Some(std::time::Instant::now());
        }
        done
    }
    async fn act(&self, sent: std::time::Instant, name: &str, args: &V) -> Told {
        let word = |keys: &[&str]| -> Option<String> {
            let v = keys.iter().find_map(|k| args[*k].as_str())?.trim();
            (!v.is_empty()).then(|| v.to_owned())
        };
        let told = |done: Result<String>| match done {
            Ok(text) => (text, None, false),
            Err(e) => (e.to_string(), None, true),
        };
        if let Some(at) = named(name, args) {
            let there = match which(at) {
                Ok(far) if far.as_ref().map(|f| &f.id) == self.now().as_ref() => Ok(String::new()),
                Ok(_) => self.go(at.to_owned()).await,
                Err(e) => Err(e),
            };
            if there.is_err() {
                return told(there);
            }
        }
        match name {
            "use_computer" => told(
                self.go(word(&["name", "computer"]).unwrap_or_default())
                    .await,
            ),
            "copy_file" => {
                let path = word(&["path", "file"]).unwrap_or_default();
                let places = (word(&["from"]), word(&["to"]));
                told(self.copy(&path, places, word(&["folder"])).await)
            }
            "watch_user" | "routine" => {
                let now = self.now();
                told(self.shown(&now, name, args).await)
            }
            "show_screen" => {
                let on = match word(&["computer", "name"]) {
                    Some(name) if name.trim().eq_ignore_ascii_case("all") => Ok(Some("all".into())),
                    Some(name) => which(&name).map(|f| f.map(|f| f.id)),
                    None => Ok(self.now()),
                };
                told(match on {
                    Ok(on) => Self::show(on, args).await,
                    Err(e) => Err(e),
                })
            }
            // What was opened on the other computers is closed too.
            "clean_up" => {
                let now = self.now();
                let done = self.there(&now, sent, name, args).await;
                let been = std::mem::take(&mut self.place.lock().unwrap().been);
                for place in been.into_iter().filter(|p| *p != now) {
                    self.there(&place, sent, name, args).await;
                }
                done
            }
            _ => {
                let now = self.now();
                self.place.lock().unwrap().visit(&now);
                self.there(&now, sent, name, args).await
            }
        }
    }
    async fn there(
        &self,
        place: &Option<String>,
        sent: std::time::Instant,
        name: &str,
        args: &V,
    ) -> Told {
        let Some(on) = place else {
            return self.desk.lock().await.call_sent(sent, name, args).await;
        };
        let Some(Far { name: at, .. }) = linked().into_iter().find(|f| f.id == *on) else {
            let text = "The computer you were on is not linked any more. Nothing was done. Tell the user, or call use_computer to go on with another one.";
            return (text.to_owned(), None, true);
        };
        let tool = json!({"tool":{"name":name,"arguments":args},"agent":self.agent,"waited":sent.elapsed().as_millis() as u64});
        match local_call(json!({"on":on,"request":tool})).await {
            Ok(v) => (
                format!("[{at}] {}", string(&v["text"])),
                v["picture"].as_str().map(str::to_owned),
                v["failed"] == true,
            ),
            Err(e) => (e.to_string(), None, true),
        }
    }
    /// What the user does with their own hands, there or here, and the routines made of it.
    async fn shown(&self, place: &Option<String>, name: &str, args: &V) -> Result<String> {
        let word = |k: &str| string(&args[k]).trim().to_owned();
        let mut r = json!({"agent":self.agent});
        let kind = if name == "watch_user" {
            "engine"
        } else {
            "routine"
        };
        if kind == "engine" {
            (r["op"], r["wait"]) = (json!("follow"), json!(45));
            if !word("until").is_empty() {
                r["until"] = json!(word("until"));
            }
            r["stop"] = json!(args["stop"] == true || word("stop") == "true");
        } else {
            let action = match word("action").as_str() {
                "do" => "run".to_owned(),
                a => a.to_owned(),
            };
            r["action"] = json!(action);
            for k in ["name", "when", "steps", "step", "args", "from"] {
                if !args[k].is_null() {
                    r[k] = args[k].clone();
                }
            }
            r["values"] = json!({});
            match &args["values"] {
                V::Object(_) => r["values"] = args["values"].clone(),
                V::String(all) => {
                    for one in all.split([';', '\n']).filter(|s| !s.trim().is_empty()) {
                        value(&mut r["values"], one)?;
                    }
                }
                _ => {}
            }
            if action == "when" {
                r["do"] = r["name"].clone();
            }
        }
        let ask = match kind {
            "engine" => json!({"kind":"engine","request":r}),
            _ => {
                r["kind"] = json!("routine");
                r
            }
        };
        let v = local_call(match place {
            Some(on) => json!({"on":on,"request":ask}),
            None => json!({"kind":"device","action":"run","command":ask}),
        })
        .await?;
        let next = string(&v["next"]);
        if kind == "engine" {
            return Ok(match string(&v["did"]) {
                "" if v["following"] != true => "You do not watch the user any more.".to_owned(),
                "" => next.to_owned(),
                did => format!("The user did:\n{did}\n{next}"),
            });
        }
        if v["ok"] == false {
            bail!(
                "{} stopped at step {}: {}\nStill to do:\n{}\n{next}",
                string(&v["routine"]),
                v["stopped_at"],
                string(&v["why"]),
                string(&v["left"])
            );
        }
        let list = |k: &str, f: fn(&V) -> String| -> String {
            let all = v[k].as_array().into_iter().flatten();
            all.map(|r| format!("{}\n", f(r))).collect()
        };
        let mut text = [&v["rule"], &v["does"], &v["now"]]
            .into_iter()
            .map(string)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        text += &list("routines", |r| {
            format!("\"{}\": {} steps", string(&r["name"]), r["steps"])
        });
        text += &list("rules", |r| string(&r["rule"]).to_owned());
        if let Some(gone) = v["deleted"].as_str() {
            text += &format!("Deleted \"{gone}\".");
        }
        if text.is_empty() && next.is_empty() {
            text = "There is no routine yet. The user shows one: watch_user, then routine with action save.".into();
        }
        Ok(format!("{text}\n{next}").trim().to_owned())
    }
    /// From here on the steps go to this computer.
    async fn go(&self, name: String) -> Result<String> {
        let Some(Far { id, name, windows }) = which(&name)? else {
            self.place.lock().unwrap().now = None;
            return Ok("You are on this computer again.".to_owned());
        };
        let at = local_call(json!({"on":id,"request":{"kind":"session"}})).await?;
        ensure!(
            at["connected"] == true,
            "{}",
            at["hint"]
                .as_str()
                .unwrap_or("It does not let this computer use it.")
        );
        ensure!(
            at["stage"] != "locked",
            "{name} is locked, so its apps cannot be used. Tell the user to unlock it. Copying files may still work."
        );
        self.place.lock().unwrap().now = Some(id);
        let (system, key) = if windows {
            ("Windows", "ctrl")
        } else {
            ("a Mac", "cmd")
        };
        Ok(format!(
            "You are on {name} now ({system}: shortcuts use {key}). Every step happens there until you call use_computer again; \"this computer\" brings you back. Start with open_app, open_website or list_windows."
        ))
    }
    /// The user sees the other screen in a window here.
    async fn show(on: Option<String>, args: &V) -> Result<String> {
        let on = on.context(
            "The user sees this computer's screen already. Say which other computer: computer.",
        )?;
        let yes = |k: &str| args[k] == true;
        let r = json!({"op":"visual","action":"watch","stop":yes("stop"),"control":yes("control")});
        let v = local_call(json!({"on":on,"request":{"kind":"engine","request":r}})).await?;
        if let Some(all) = v["watching"].as_array() {
            let names: Vec<_> = all.iter().map(string).collect();
            let not: Vec<_> = v["not_shown"].as_array().into_iter().flatten().collect();
            let not: String = not
                .iter()
                .map(|n| format!("\n{}", string(&n["why"])))
                .collect();
            return Ok(format!(
                "The user now sees these screens live, side by side: {}. Go on with the task.{not}",
                names.join(", ")
            ));
        }
        Ok(match v["watching"].as_str() {
            Some(name) if yes("control") => format!(
                "The user can use {name} with their own mouse and keyboard now, in a window on this computer. Leave {name} alone until they say they are done."
            ),
            Some(name) => format!(
                "The user now sees the screen of {name} live in a window on this computer. Go on with the task."
            ),
            None => "The live view is closed.".to_owned(),
        })
    }
    async fn copy(
        &self,
        path: &str,
        places: (Option<String>, Option<String>),
        folder: Option<String>,
    ) -> Result<String> {
        ensure!(!path.is_empty(), "Give the full path of the file.");
        let now = self.now();
        let place = |said: Option<String>| match said {
            Some(name) => Ok(which(&name)?.map(|f| f.id)),
            None => Ok::<_, anyhow::Error>(now.clone()),
        };
        let (from, to) = (place(places.0)?, place(places.1)?);
        ensure!(
            from != to,
            "Say which computer it goes to, or comes from: to or from."
        );
        // The end says that it is a folder.
        let folder = folder.map(|f| {
            if f.ends_with(['/', '\\']) {
                f
            } else {
                format!("{f}/")
            }
        });
        let ask = async |on: &str, action: &str, path: &str, to: Option<String>| {
            let mut r = json!({"op":"files","action":action,"path":path,"agent":self.agent});
            if let Some(to) = to {
                r["to"] = json!(to);
            }
            local_call(json!({"on":on,"request":{"kind":"engine","request":r}})).await
        };
        let done = match (&from, &to) {
            (Some(from), None) => ask(from, "fetch", path, folder).await?,
            (None, Some(to)) => ask(to, "send", path, folder).await?,
            (Some(from), Some(to)) => {
                let way = tempfile::tempdir()?;
                let over = format!("{}/", way.path().display());
                let here = ask(from, "fetch", path, Some(over)).await?;
                ask(to, "send", string(&here["path"]), folder).await?
            }
            _ => bail!("Say which computer it goes to, or comes from: to or from."),
        };
        let all = linked();
        let name = |p: &Option<String>| match p {
            Some(id) => all
                .iter()
                .find(|f| f.id == *id)
                .map(|f| f.name.clone())
                .unwrap_or_default(),
            None => "this computer".to_owned(),
        };
        Ok(format!(
            "Copied from {} to {}: {}",
            name(&from),
            name(&to),
            string(&done["path"])
        ))
    }
}
/// The computer a name means. None is this one.
fn which(name: &str) -> Result<Option<Far>> {
    let want = name.trim().to_lowercase();
    let all = linked();
    // The whole name only: a part of it can fit another computer tomorrow.
    if let Some(one) = all.iter().find(|f| f.name.to_lowercase() == want) {
        return Ok(Some(one.clone()));
    }
    let here = [
        "this computer",
        "this one",
        "this",
        "here",
        "local",
        "localhost",
        "this mac",
        "this pc",
        "back",
    ];
    if want.is_empty() || here.contains(&want.as_str()) {
        return Ok(None);
    }
    let there: Vec<_> = ["this computer"]
        .into_iter()
        .chain(all.iter().map(|f| f.name.as_str()))
        .collect();
    bail!(
        "There is no computer called \"{name}\" here. There is: {}. Nothing was done.",
        there.join(", ")
    )
}
/// The computer that a step names although it has no place for that. It is meant all the same: done
/// where the agent was before, the step would go to the wrong computer. The steps after it stay there.
fn named<'a>(tool: &str, args: &'a V) -> Option<&'a str> {
    // These say themselves what the word is for.
    let own = ["use_computer", "show_screen", "copy_file"];
    let at = args["computer"].as_str().map(str::trim)?;
    (!at.is_empty() && !own.contains(&tool)).then_some(at)
}
#[test]
fn a_step_that_names_a_computer_means_it() {
    let at = json!({"computer":" Office PC ","text":"Hello"});
    assert_eq!(named("type_text", &at), Some("Office PC"));
    assert_eq!(named("show_screen", &at), None);
    assert_eq!(named("type_text", &json!({"text":"Hello"})), None);
}
/// The tools for what the user shows.
fn shown_tools() -> [V; 2] {
    let text = |d: &str| json!({"type":"string","description":d});
    [
        json!({"name":"watch_user","description":"Wait, and see what the user does with their own mouse and keyboard, as short text. Use it when the user wants to show you something, wants help while they work, or says \"when I do this, you do that\".",
            "inputSchema":{"type":"object","properties":{"until":text("Wait for this one thing, e.g. clicks Save, opens Excel, types invoice, double-presses cmd+j. Leave out to see all they do."),"stop":{"type":"boolean","description":"true when you are done watching"}}}}),
        json!({"name":"routine","description":"Something the user showed once, to do it again. save: after watch_user, keeps what the user did. do: does all of it again. when: does it by itself each time the user does something.",
            "inputSchema":{"type":"object","properties":{"action":{"type":"string","enum":["save","do","when","list","show","delete"]},"name":text("Name of the routine, e.g. Daily report"),"when":text("For when: what the user does, e.g. clicks Save in Notes"),"values":text("For do: other texts this time, e.g. Amount=500; Name=Ben")},"required":["action"]}}),
    ]
}
/// The tools for other computers. They are only there when there is one.
fn far_tools(all: &[Far]) -> Vec<V> {
    let text = |d: &str| json!({"type":"string","description":d});
    let which = format!("this computer, {}", names_of(all));
    vec![
        json!({"name":"use_computer","description":format!("Work on another computer of the user. All steps after this happen there. There is: {which}."),
            "inputSchema":{"type":"object","properties":{"name":text("Its name, or: this computer")},"required":["name"]}}),
        json!({"name":"copy_file","description":"Copy a file from one computer to another.",
            "inputSchema":{"type":"object","properties":{"path":text("Full path of the file"),"from":text("The computer it is on. Default: the one you use now"),"to":text("The computer it goes to. Default: the one you use now"),"folder":text("Full path of the folder it goes to. Default: Downloads/Zoop")},"required":["path"]}}),
        json!({"name":"show_screen","description":"Show the user the screen of another computer live, in a window here. Use it when the user wants to see or watch a computer, or all of them side by side, or to use one with their own mouse and keyboard.",
            "inputSchema":{"type":"object","properties":{"computer":text("Its name, or: all. Default: the one you use now"),"control":{"type":"boolean","description":"true: the user can click and type there too"},"stop":{"type":"boolean","description":"true closes the window"}}}}),
    ]
}
fn worker() -> &'static str {
    static WORKER: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        format!("mcp-{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
    });
    &WORKER
}
async fn local_rpc(l: &Local, m: V, sent: std::time::Instant) -> V {
    let id = &m["id"];
    let params = &m["params"];
    let result = match string(&m["method"]) {
        "initialize" => {
            json!({"protocolVersion":protocol_version(params),"capabilities":{"tools":{"listChanged":false}},"serverInfo":{"name":"zoop-local","title":"Zoop · This computer","version":VERSION},"instructions":far_words(simple::instructions())})
        }
        "ping" => json!({}),
        "tools/list" => {
            let mut tools = simple::tools(l.vision);
            tools.extend(shown_tools());
            let all = linked();
            if !all.is_empty() {
                tools.extend(far_tools(&all));
            }
            json!({"tools":tools})
        }
        "tools/call" => {
            let (text, picture, failed) = l
                .step(sent, string(&params["name"]), &params["arguments"])
                .await;
            let mut content = vec![json!({"type":"text","text":text})];
            if let Some(data) = picture {
                content.push(json!({"type":"image","mimeType":"image/jpeg","data":data}));
            }
            json!({"content":content,"isError":failed})
        }
        _ => {
            return json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}});
        }
    };
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
fn far_words(text: String) -> String {
    let all = linked();
    if all.is_empty() {
        return text;
    }
    format!(
        "{text}\nThe user has more computers: {}. To work on one, call use_computer first.",
        names_of(&all)
    )
}
fn protocol_version(params: &V) -> &str {
    let v = string(&params["protocolVersion"]);
    if ["2025-06-18", "2025-03-26", "2024-11-05"].contains(&v) {
        v
    } else {
        "2025-11-25"
    }
}
async fn rpc(p: &V, m: V) -> V {
    let id = &m["id"];
    let params = &m["params"];
    let err =
        |code: i32, msg: &str| json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":msg}});
    let result = match string(&m["method"]) {
        "initialize" => {
            json!({"protocolVersion":protocol_version(params),"capabilities":{"tools":{"listChanged":false},"resources":{"subscribe":false,"listChanged":false}},"serverInfo":{"name":"zoop","title":"Zoop","version":VERSION},"instructions":p["instructions"]})
        }
        "ping" => json!({}),
        "resources/list" => {
            json!({"resources":[{"uri":"zoop://guide","name":"zoop-guide","mimeType":"text/markdown"}]})
        }
        "resources/templates/list" => json!({"resourceTemplates":[]}),
        "resources/read"
            if matches!(
                string(&params["uri"]),
                "zoop://guide" | "pairkite://guide" | "windowharbor://guide"
            ) =>
        {
            json!({"contents":[{"uri":params["uri"],"mimeType":"text/markdown","text":GUIDE_MORE}]})
        }
        "resources/read" => return err(-32002, "Unknown resource"),
        "tools/list" => {
            let mut tools = p["tools"].clone();
            for t in tools.as_array_mut().unwrap() {
                t.as_object_mut().unwrap().remove("template");
            }
            let all = linked();
            if !all.is_empty() {
                let computer = json!({"type":"string","description":format!("The linked computer to use, no invite needed: {}. Leave out only for a help session with another person.", names_of(&all))});
                for t in tools.as_array_mut().unwrap() {
                    if !matches!(string(&t["name"]), "local_history" | "remote_admin") {
                        t["inputSchema"]["properties"]["computer"] = computer.clone();
                    }
                }
                tools.as_array_mut().unwrap().push(json!({"name":"remote_computers","description":"The computers linked with this one for good: which are online, locked or offline, and what each allows.","inputSchema":{"type":"object","properties":{},"additionalProperties":false}}));
            }
            json!({"tools":tools})
        }
        "tools/call" => {
            let mut params = params.clone();
            let computer = params["arguments"]
                .as_object_mut()
                .and_then(|a| a.remove("computer"));
            if computer.as_ref().is_some_and(|c| !c.is_string()) {
                return err(-32602, "computer is the name of a linked computer");
            }
            if params["name"] == "remote_computers" {
                let v = local_call(json!({"kind":"computers","action":"list"})).await;
                let failed = v.is_err();
                let text = v.map_or_else(|e| e.to_string(), |v| v.to_string());
                return json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":text}],"isError":failed}});
            }
            let Some(tool) = p["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == params["name"])
            else {
                return err(-32602, "Unknown tool");
            };
            let args = &params["arguments"];
            let schema = &tool["inputSchema"];
            if params.get("arguments").is_some() && !args.is_object()
                || schema["required"]
                    .as_array()
                    .is_some_and(|fields| fields.iter().any(|k| args.get(string(k)).is_none()))
                || args.as_object().is_some_and(|a| {
                    a.iter().any(
                        |(key, v)| match string(&schema["properties"][key]["type"]) {
                            "string" => !v.is_string(),
                            "integer" => !v.is_i64(),
                            "boolean" => !v.is_boolean(),
                            "array" => !v.is_array(),
                            "number" => !v.is_number(),
                            _ => schema["properties"].get(key).is_none(),
                        },
                    )
                })
            {
                return err(-32602, "Invalid tool arguments");
            }
            if params["name"] == "remote_window"
                && args["action"] == "quit"
                && string(&args["expectedApp"]).trim().is_empty()
            {
                return err(-32602, "Quit requires the exact listed app name");
            }
            if params["name"] == "remote_session"
                && args.get("handoff").is_some()
                && (args["handoff"] != true
                    || args
                        .as_object()
                        .is_none_or(|o| o.keys().any(|k| k != "handoff" && k != "agent")))
            {
                return err(-32602, "Use handoff:true alone.");
            }
            let team = params["name"] == "remote_session" && args.get("team").is_some();
            let mut req = if team {
                json!({"kind":"engine","request":{"op":"team"}})
            } else {
                tool["template"].clone()
            };
            let dest = if req["kind"] == "engine" {
                &mut req["request"]
            } else {
                &mut req
            };
            for k in tool["inputSchema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
            {
                if params["name"] == "remote_session" && !team && k != "waitMs" && k != "handoff" {
                    continue;
                }
                if let Some(v) = params["arguments"].get(k) {
                    dest[k] = v.clone()
                }
            }
            let Ok(mut req) = with_worker(req, None) else {
                return err(-32602, "Invalid agent name");
            };
            if req["kind"] == "engine" && req["request"].get("agent").is_none() {
                req["request"]["agent"] = json!(worker());
            }
            if req["kind"] == "routine" && req.get("agent").is_none() {
                req["agent"] = json!(worker());
            }
            if let Some(name) = computer {
                req = json!({"on":name,"request":req});
            }
            let (mut v, failed) = match local_call(req).await {
                Ok(v) => {
                    let failed = v["ok"] == false;
                    (v, failed)
                }
                // Structured refusals (stale-ref candidates) get the same short controls.
                Err(e) => (
                    serde_json::from_str::<V>(&e.to_string())
                        .ok()
                        .filter(V::is_object)
                        .unwrap_or_else(|| json!(e.to_string())),
                    true,
                ),
            };
            let jpg = v.as_object_mut().and_then(|o| o.remove("jpeg"));
            let v = compact(v);
            let mut content = vec![
                json!({"type":"text","text":v.as_str().map(str::to_owned).unwrap_or_else(||v.to_string())}),
            ];
            if let Some(V::String(data)) = jpg {
                content.push(json!({"type":"image","mimeType":"image/jpeg","data":data}))
            }
            json!({"content":content,"isError":failed})
        }
        _ => return err(-32601, "Method not found"),
    };
    json!({"jsonrpc":"2.0","id":id,"result":result})
}
/// One line per control, like src/agent/compact.ts: a page read stays about ten
/// times smaller than the raw objects. ZOOP_JSON=1 (or a leading --json) keeps them raw.
fn control_line(c: &serde_json::Map<String, V>) -> String {
    let text = |k: &str| c.get(k).and_then(V::as_str).filter(|s| !s.is_empty());
    let (name, desc, value) = (text("name"), text("description"), text("value"));
    let has = |a: &str| {
        c.get("actions")
            .and_then(V::as_array)
            .is_some_and(|l| l.iter().any(|x| x == a))
    };
    let expands = has("Expand") || has("Collapse");
    let mut parts = vec![];
    if let Some(r) = c.get("ref").and_then(V::as_str) {
        parts.push(r.to_owned());
    }
    parts.push(text("role").unwrap_or("unknown").to_owned());
    let quote = |s: &str| V::from(s).to_string();
    if let Some(n) = name {
        parts.push(quote(n));
    }
    if let Some(d) = desc.filter(|d| Some(*d) != name) {
        parts.push(format!("desc {}", quote(d)));
    }
    // A field's text always shows, even when it repeats the name: no value means empty.
    let role = text("role").unwrap_or_default().to_ascii_lowercase();
    let editable = ["field", "textarea", "combobox"]
        .iter()
        .any(|r| role.contains(r));
    if let Some(v) = value.filter(|v| editable || Some(*v) != name) {
        parts.push(format!("= {}", quote(v)));
    }
    for st in c.get("states").and_then(V::as_array).into_iter().flatten() {
        if let Some(st) = st.as_str().filter(|s| *s != "collapsed" || expands) {
            parts.push(st.to_owned());
        }
    }
    for (k, v) in c {
        if !matches!(
            k.as_str(),
            "ref" | "role" | "name" | "description" | "value" | "states" | "actions" | "depth"
        ) && !v.is_null()
        {
            parts.push(format!("{k}={v}"));
        }
    }
    parts.join(" ")
}
static RAW: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn compact(v: V) -> V {
    if RAW.load(std::sync::atomic::Ordering::Relaxed)
        || std::env::var("ZOOP_JSON").is_ok_and(|s| s == "1")
    {
        return v;
    }
    fn walk(v: V) -> V {
        match v {
            V::Array(a) => V::Array(a.into_iter().map(walk).collect()),
            V::Object(o) => V::Object(
                o.into_iter()
                    .map(|(k, v)| {
                        let v = match v {
                            // Only snapshot controls (a role, no test-browser element handle).
                            V::Array(a)
                                if k == "controls"
                                    && a.iter().all(|c| {
                                        c["role"].is_string() && c.get("element").is_none()
                                    }) =>
                            {
                                V::Array(
                                    a.iter()
                                        .filter_map(V::as_object)
                                        .map(|c| V::from(control_line(c)))
                                        .collect(),
                                )
                            }
                            v => walk(v),
                        };
                        (k, v)
                    })
                    .collect(),
            ),
            v => v,
        }
    }
    walk(v)
}
/// Agents parse stdout as JSON: a failure is one JSON document with a stable code.
/// Structured errors (candidates, delivery state) pass through whole.
fn trailing_code(message: &str) -> Option<&str> {
    message
        .trim_end()
        .strip_suffix(')')
        .and_then(|m| m.rsplit_once('('))
        .map(|(_, c)| c)
        .filter(|c| c.len() > 2 && c.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
}
pub fn error_json(e: &anyhow::Error) -> String {
    let text = format!("{e:#}");
    let message = text.split("\n\n").next().unwrap_or_default().trim();
    let error = match serde_json::from_str::<V>(message) {
        // Structured failures (delivery state, completed steps) pass through
        // whole, always with a code agents can branch on.
        Ok(mut v) if v["ok"] == false => {
            if !v["error"]["code"].is_string() {
                let text = v["error"]["message"]
                    .as_str()
                    .or(v["observed"].as_str())
                    .or(v["next"].as_str())
                    .unwrap_or("Stopped")
                    .to_string();
                let code = trailing_code(&text).or(v["code"].as_str());
                let code = code.unwrap_or("STOPPED").to_string();
                v["error"] = json!({"code":code,"message":text});
            }
            return serde_json::to_string_pretty(&compact(v)).unwrap_or_default();
        }
        Ok(v) if v["code"].is_string() => v,
        _ => json!({"code":trailing_code(message).unwrap_or("FAILED"),"message":message}),
    };
    serde_json::to_string_pretty(&json!({"ok":false,"error":error})).unwrap_or_default()
}
/// Same rule as asksForHelp in src/agent/cli.ts.
fn asks_for_help(args: &[String]) -> bool {
    let help = |a: &String| matches!(a.as_str(), "--help" | "-h" | "help");
    let on = args.len() > 2 && args[0] == "on";
    let args = if on { &args[2..] } else { args };
    let local = args.first().is_some_and(|a| a == "local");
    let inner = &args[usize::from(local)..];
    ((local || on) && inner.first().is_none_or(help))
        || (inner.len() == 2 && inner[1] != "help" && help(&inner[1]))
}
pub async fn run(args: &[String]) -> Result<()> {
    // A leading --json keeps snapshot controls as raw objects (for scripts).
    let args = if args.first().is_some_and(|a| a == "--json") {
        RAW.store(true, std::sync::atomic::Ordering::Relaxed);
        &args[1..]
    } else {
        args
    };
    let p = protocol();
    if args.first().is_some_and(|v| {
        matches!(
            v.as_str(),
            "--version" | "doctor" | "--help" | "-h" | "help"
        )
    }) {
        ensure!(args.len() == 1, "Unexpected argument");
    }
    if asks_for_help(args) {
        print!("{}", string(&p["localHelp"]));
        return Ok(());
    }
    match args.first().map(String::as_str).unwrap_or("--help") {
        "--help" | "help" | "-h" => println!(
            "Zoop {VERSION}\n{}",
            string(&p["usage"]).replace("--cli ", "zoop ")
        ),
        "--version" => println!("{VERSION}"),
        "guide" => {
            let more = args.get(1).is_some_and(|a| a == "more");
            ensure!(
                args.len() == 1 + usize::from(more),
                "Use guide or guide more"
            );
            print!("{}", if more { GUIDE_MORE } else { GUIDE });
        }
        "skill" => {
            ensure!(args.len() <= 3, "Unexpected argument");
            ensure!(args.get(1).is_some_and(|s| s == "install"));
            crate::skill::install(args.get(2).map_or("agents", String::as_str))?
        }
        "mcp" | "--mcp" => {
            let vision = args.iter().skip(1).any(|a| a == "--vision");
            let rest: Vec<_> = args[1..].iter().filter(|a| *a != "--vision").collect();
            let here = matches!(rest.as_slice(), [a] if *a == "local");
            ensure!(
                (rest.is_empty() && !vision) || here,
                "Use zoop mcp local [--vision] for this computer, or zoop mcp for another computer."
            );
            let local = here.then(|| {
                let agent = std::env::var("ZOOP_AGENT").ok().filter(|a| !a.is_empty());
                let agent = agent.unwrap_or_else(|| worker().to_owned());
                let hands: simple::Backend = Box::new(|r| Box::pin(local_call(r)));
                std::sync::Arc::new(Local {
                    vision,
                    agent: agent.clone(),
                    desk: tokio::sync::Mutex::new(simple::Simple::new(hands, agent)),
                    place: Default::default(),
                })
            });
            // A long claim wait must not prevent another caller on the same
            // stdio connection from releasing its window. Bound queued lines
            // and active calls, and drain responses by JSON-RPC id on EOF.
            let (tx, mut rx) = tokio::sync::mpsc::channel(4);
            let reader = std::thread::spawn(move || -> Result<()> {
                let mut input = std::io::stdin().lock();
                loop {
                    let mut line = String::new();
                    if input.by_ref().take(1048577).read_line(&mut line)? == 0 {
                        break;
                    }
                    ensure!(line.len() <= 1048576);
                    if !line.trim().is_empty() && tx.blocking_send(line).is_err() {
                        break;
                    }
                }
                Ok(())
            });
            let protocol = std::sync::Arc::new(p);
            let mut pending = tokio::task::JoinSet::new();
            // Steps on this computer go one after the other, in the order they came in.
            let (steps, mut queue) = tokio::sync::mpsc::unbounded_channel();
            let hands = local.clone().map(|l| {
                tokio::spawn(async move {
                    while let Some((m, sent)) = queue.recv().await {
                        println!("{}", local_rpc(&l, m, sent).await);
                    }
                })
            });
            loop {
                tokio::select! {
                    Some(reply)=pending.join_next(), if !pending.is_empty()=>println!("{}",reply?),
                    line=rx.recv(), if pending.len()<16=>{
                        let Some(line)=line else {break};
                        match serde_json::from_str::<V>(&line){
                            Ok(m) if !m["id"].is_null()=>{
                                let p=protocol.clone();
                                let sent=std::time::Instant::now();
                                match local.clone(){
                                    Some(_) if m["method"]=="tools/call"=>{steps.send((m,sent)).ok();}
                                    Some(l)=>{pending.spawn(async move{local_rpc(&l,m,sent).await});}
                                    None=>{pending.spawn(async move{rpc(&p,m).await});}
                                }
                            }
                            Ok(_)=>{}
                            Err(_)=>println!("{}",json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})),
                        }
                    }
                }
            }
            while let Some(reply) = pending.join_next().await {
                println!("{}", reply?)
            }
            drop(steps);
            if let Some(hands) = hands {
                hands.await?;
            }
            reader
                .join()
                .map_err(|_| anyhow::anyhow!("MCP input failed"))??;
        }
        "doctor" => match ipc::call(json!({"kind":"session"})).await {
            Ok(session) => println!(
                "{}",
                json!({"version":VERSION,"running":true,"session":session})
            ),
            Err(e) => {
                println!(
                    "{}",
                    json!({"version":VERSION,"running":false,"reason":e.to_string(),"next":"Open Zoop or select PAIRKITE_PROFILE."})
                );
                std::process::exit(1)
            }
        },
        _ => {
            let req = parse(args)?;
            let waiting = req["request"]["waitSeconds"].is_u64()
                || req["command"]["request"]["waitSeconds"].is_u64()
                || req["request"]["request"]["waitSeconds"].is_u64();
            let mut v = follow(req).await?;
            // An older Zoop app ignores waitSeconds and answers one plain read.
            ensure!(
                !waiting || v["found"].is_boolean() || v["ok"] == false,
                "This Zoop app is too old to wait. Update Zoop, then try again."
            );
            if let Some(o) = v.as_object_mut() {
                o.remove("jpeg");
            }
            // Steps are read line by line.
            for k in ["did", "does", "left"] {
                if let Some(text) = v[k].as_str().filter(|t| !t.is_empty()) {
                    v[k] = json!(text.lines().collect::<Vec<_>>());
                }
            }
            println!("{:#}", compact(v))
        }
    }
    Ok(())
}
/// Any request. One that follows the user for long goes in pieces: Zoop answers at least every 50
/// seconds, and what was asked goes on as long as somebody wants to know.
async fn follow(req: V) -> Result<V> {
    fn ask(v: &mut V) -> Option<&mut V> {
        let next = match (v["op"] == "follow", v["command"].is_object()) {
            (true, _) => return Some(v),
            (_, true) => "command",
            _ => "request",
        };
        ask(v.get_mut(next)?)
    }
    let mut one = req.clone();
    let Some(r) = ask(&mut one) else {
        return local_call(req).await;
    };
    let waits = r["until"].is_string();
    let wait = r["wait"].as_u64().unwrap_or(if waits { 110 } else { 20 });
    let until = std::time::Instant::now() + std::time::Duration::from_secs(wait);
    let mut did = String::new();
    loop {
        let left = until.saturating_duration_since(std::time::Instant::now());
        if let Some(r) = ask(&mut one) {
            r["wait"] = json!(left.as_secs().min(45));
        }
        let mut v = local_call(one.clone()).await?;
        let new = string(&v["did"]).to_owned();
        if !did.is_empty() && !new.is_empty() {
            did.push('\n');
        }
        did += &new;
        let more = match waits {
            true => v["met"] == false,
            false => did.is_empty(),
        };
        if !more || v["following"] != true || left.as_secs() == 0 {
            v["did"] = json!(did);
            return Ok(v);
        }
    }
}
/// Local work starts the app in the background when it is closed. Nothing is sent before that.
async fn local_call(req: V) -> Result<V> {
    #[cfg(any(target_os = "macos", windows))]
    if (req["kind"] == "device" && req["action"] != "stop"
        || req["on"].is_string()
        || req["kind"] == "computers")
        && std::env::var_os("PAIRKITE_PROFILE").is_none()
        && zoop_client::discover().is_err()
    {
        tokio::task::spawn_blocking(start_hidden).await??;
    }
    ipc::call(req).await
}
pub const LAUNCHER: &str = "ZOOP_LAUNCHER";
/// Does this file belong to an update rather than the installed app?
pub fn updated(exe: &std::path::Path) -> bool {
    exe.components().any(|c| c.as_os_str() == "Updates")
}
/// The app as installed. An update runs from a versioned folder that is removed later, so
/// nothing that is kept (settings in AI apps, commands to copy) may point there.
pub fn installed_app() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(std::env::var_os(LAUNCHER)
        .map(PathBuf::from)
        .filter(|p| updated(&exe) && p.is_absolute() && p.is_file())
        .unwrap_or(exe))
}
/// The installed app never changes; updates live in the profile. So the installed client
/// passes the same call on to the client of the update in use.
pub fn hand_over() -> Result<()> {
    let exe = std::env::current_exe()?;
    if let Some(newer) = newer_client(&exe, &update_home()?) {
        let mut cmd = std::process::Command::new(newer);
        cmd.args(std::env::args_os().skip(1));
        match desktop_beside(&exe) {
            Some(app) => cmd.env(LAUNCHER, app),
            None => cmd.env_remove(LAUNCHER),
        };
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Only comes back when it could not start: then this version does the work.
            let _ = cmd.exec();
        }
        #[cfg(windows)]
        if let Ok(status) = cmd.status() {
            std::process::exit(status.code().unwrap_or(1));
        }
    }
    Ok(())
}
/// The desktop app a client belongs to, going by where it was installed.
fn desktop_beside(exe: &std::path::Path) -> Option<PathBuf> {
    if exe.ends_with("Contents/MacOS/zoop-cli") {
        Some(exe.with_file_name("zoop"))
    } else if exe.ends_with("cli/zoop.exe") {
        Some(exe.ancestors().nth(2)?.join("zoop.exe"))
    } else {
        // The console client that comes on its own is called zoop.exe too.
        let desktop = exe.ends_with("Contents/MacOS/zoop")
            || exe.ends_with("zoop.exe") && exe.with_file_name("PairkitePoint.exe").is_file();
        desktop.then(|| exe.to_owned())
    }
}
fn update_home() -> Result<PathBuf> {
    Ok(profile_home()?.join("Updates"))
}
fn profile_home() -> Result<PathBuf> {
    let flag = std::env::args()
        .nth(1)
        .and_then(|s| s.strip_prefix("--user-data-dir=").map(PathBuf::from));
    let profile = flag.or_else(|| std::env::var_os("PAIRKITE_PROFILE").map(PathBuf::from));
    let name = if cfg!(feature = "distribution") {
        "Zoop"
    } else {
        "Zoop Lab"
    };
    Ok(match profile {
        Some(p) => p,
        None => dirs::config_dir()
            .context("Profile unavailable")?
            .join(name),
    })
}
fn newer_client(exe: &std::path::Path, updates: &std::path::Path) -> Option<PathBuf> {
    if updated(exe) {
        return None;
    }
    let active: String =
        serde_json::from_slice(&fs::read(updates.join("active.json")).ok()?).ok()?;
    let newer = semver::Version::parse(&active).ok()? > semver::Version::parse(VERSION).ok()?;
    let inside = if cfg!(feature = "distribution") {
        return None;
    } else if exe.ends_with("cli/zoop.exe") {
        PathBuf::from("cli/zoop.exe")
    } else if cfg!(windows) {
        "zoop.exe".into()
    } else {
        std::path::Path::new("Zoop.app/Contents/MacOS").join(exe.file_name()?)
    };
    let client = updates.join(active).join(inside);
    (newer && client.is_file()).then_some(client)
}
/// Starts the desktop app without a window for local work, then waits for its endpoint.
#[cfg(any(target_os = "macos", windows))]
fn start_hidden() -> Result<()> {
    let exe = installed_app()?;
    #[cfg(target_os = "macos")]
    {
        let app = exe
            .ancestors()
            .nth(3)
            .filter(|p| p.extension().is_some_and(|e| e == "app"))
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::PathBuf::from("/Applications/Zoop.app"));
        ensure!(app.exists(), "Install Zoop first.");
        std::process::Command::new("/usr/bin/open")
            .args(["-g", "-a"])
            .arg(&app)
            .args(["--args", "--background"])
            .status()?;
    }
    // Installed layout: <install>\zoop.exe and <install>\cli\zoop.exe.
    #[cfg(windows)]
    {
        let usual = || {
            let programs = std::env::var_os("LOCALAPPDATA")?;
            Some(PathBuf::from(programs).join(r"Programs\Zoop\zoop.exe"))
        };
        let app = desktop_beside(&exe)
            .filter(|p| p.is_file())
            .or_else(|| usual().filter(|p| p.is_file()))
            .context("Install Zoop first.")?;
        std::process::Command::new(app)
            .arg("--background")
            // An agent inside an Electron app has this set. Apps opened from here must not get it.
            .env_remove("ELECTRON_RUN_AS_NODE")
            .env_remove("NODE_OPTIONS")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while zoop_client::discover().is_err() {
        ensure!(
            std::time::Instant::now() < deadline,
            "Zoop did not start. Run zoop open."
        );
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    Ok(())
}
#[test]
fn calls_go_to_the_newest_client() {
    let tmp = tempfile::tempdir().unwrap();
    let updates = tmp.path().join("Updates");
    let mac = "Zoop.app/Contents/MacOS";
    for (dir, file) in [
        (mac, "zoop-cli"),
        (mac, "zoop"),
        ("cli", "zoop.exe"),
        (".", "zoop.exe"),
    ] {
        let dir = updates.join("999.0.0").join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(file), "").unwrap();
    }
    let active = |v: &str| fs::write(updates.join("active.json"), json!(v).to_string()).unwrap();
    let newer = |exe: &str| newer_client(std::path::Path::new(exe), &updates);
    let installed = if cfg!(windows) {
        ("C:/Programs/Zoop/cli/zoop.exe", "cli/zoop.exe")
    } else {
        (
            "/Applications/Zoop.app/Contents/MacOS/zoop-cli",
            "Zoop.app/Contents/MacOS/zoop-cli",
        )
    };
    assert_eq!(newer(installed.0), None);
    active("999.0.0");
    assert_eq!(
        newer(installed.0),
        Some(updates.join("999.0.0").join(installed.1))
    );
    // An update never hands over again, and an older or missing one is left alone.
    assert_eq!(newer(&format!("/x/Updates/1.0.0/{}", installed.1)), None);
    for v in ["0.1.0", "999.1.0", "../999.0.0"] {
        active(v);
        assert_eq!(newer(installed.0), None);
    }
    let beside = |p: &str| desktop_beside(std::path::Path::new(p));
    assert_eq!(
        beside("/Applications/Zoop.app/Contents/MacOS/zoop-cli"),
        beside("/Applications/Zoop.app/Contents/MacOS/zoop")
    );
    assert_eq!(
        beside("/z/cli/zoop.exe"),
        Some(PathBuf::from("/z/zoop.exe"))
    );
    assert_eq!(beside("/tools/zoop.exe"), None);
    assert_eq!(beside("/usr/local/bin/zoop"), None);
}
#[test]
fn commands_for_another_computer() -> Result<()> {
    let of = |a: &[&str]| parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let v = of(&["on", "Office PC", "click", "@abc:e1"])?;
    assert_eq!(v["on"], "Office PC");
    assert_eq!(v["request"]["request"]["op"], "click");
    // "local" is what people know from this computer.
    let same = of(&["on", "Office PC", "local", "click", "@abc:e1"])?;
    assert_eq!(v, same);
    let v = of(&["on", "Office PC", "--agent", "web", "windows"])?;
    assert_eq!(v["request"]["request"]["agent"], "web");
    let v = of(&["--agent", "web", "on", "Office PC", "windows"])?;
    assert_eq!(v["request"]["request"]["agent"], "web");
    for word in [&["on", "Office PC"][..], &["on", "Office PC", "start"]] {
        assert_eq!(of(word)?["request"]["kind"], "session");
    }
    assert!(of(&["on", "A", "on", "B", "windows"]).is_err());
    assert!(of(&["on"]).is_err());
    assert_eq!(
        of(&["computers", "add", "7K4M", "92QX"])?["code"],
        "7K4M92QX"
    );
    assert_eq!(
        of(&["computers", "forget", "Office", "PC"])?["name"],
        "Office PC"
    );
    assert!(of(&["computers", "allow", "Office PC"]).is_err());
    let help = |a: &[&str]| asks_for_help(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert!(help(&["on", "Office PC", "help"]) && help(&["on", "Office PC", "click", "--help"]));
    assert!(help(&["local"]) && help(&["local", "help"]) && help(&["click", "--help"]));
    assert!(!help(&["on", "Office PC", "windows"]) && !help(&["on", "help"]));
    Ok(())
}
#[test]
fn verbatim() {
    let r =
        parse(&["local", "set-value", "--verify", "@aaa:e1", "--abc"].map(String::from)).unwrap();
    assert_eq!(r["command"]["request"]["text"], "--abc");
    assert_eq!(r["command"]["request"]["verify"], true);
    let r = parse(&["local", "type", "w-1", "Trip", "Plan"].map(String::from)).unwrap();
    assert_eq!(
        (
            r["command"]["request"]["op"].clone(),
            r["command"]["request"]["text"].clone()
        ),
        (json!("press"), json!("Trip Plan"))
    );
}
#[test]
fn scoped_visual_option() -> Result<()> {
    let req =
        parse(&["snapshot", "w-1", "--query", "Ready", "--visual-fallback"].map(String::from))?;
    assert_eq!(
        req["request"],
        json!({"op":"snapshot","windowId":"w-1","query":"Ready","visualFallback":true,"savePhoto":true})
    );
    assert!(parse(&["click", "@abc:e1", "--visual-fallback"].map(String::from)).is_err());
    Ok(())
}

#[test]
fn an_agent_can_show_the_other_screen() -> Result<()> {
    let of = |a: &[&str]| parse(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let open = json!({"op":"visual","action":"watch"});
    assert_eq!(of(&["watch"])?["request"], open);
    let there = of(&["on", "Office PC", "watch"])?;
    assert_eq!(
        (&there["on"], &there["request"]["request"]),
        (&json!("Office PC"), &open)
    );
    let stop = of(&["on", "Office PC", "watch", "--stop"])?;
    assert_eq!(stop["request"]["request"]["stop"], true);
    assert!(of(&["on", "Office PC", "watch", "w-1"]).is_err());
    // This screen is in front of the user already.
    assert!(of(&["local", "watch"]).is_err());
    Ok(())
}
#[test]
fn guarded_desktop_shortcuts() -> Result<()> {
    let send = parse(&["files", "send", "out.csv", "~/Desktop", "--replace"].map(String::from))?;
    assert_eq!(send["request"]["to"], "~/Desktop");
    assert_eq!(send["request"]["replace"], true);
    assert!(std::path::Path::new(send["request"]["path"].as_str().unwrap()).is_absolute());
    let fetch = parse(&["files", "fetch", "C:\\out.csv"].map(String::from))?;
    assert!(fetch["request"].get("to").is_none());
    assert!(parse(&["files", "rm", "x"].map(String::from)).is_err());
    let desk = parse(&["desk", "w-1", "w-2", "w-3"].map(String::from))?;
    assert_eq!(
        desk["request"]["steps"],
        json!([
            {"op":"window","action":"minimize","windowId":"w-2"},
            {"op":"window","action":"minimize","windowId":"w-3"},
            {"op":"window","action":"focus","windowId":"w-1"},
            {"op":"windows"}
        ])
    );
    assert!(parse(&["desk", "w-1", "w-1"].map(String::from)).is_err());
    assert!(parse(&["desk", "w-1", "browser"].map(String::from)).is_err());
    let tab = parse(&["tab", "w-1", "cmd", "2", "Report"].map(String::from))?;
    assert_eq!(tab["request"]["waitFor"], "Report");
    assert_eq!(tab["request"]["steps"][0]["key"], "cmd+2");
    let frame = "a".repeat(32);
    let drag = parse(&["gesture", "drag", &frame, "3", "6", "10", "3"].map(String::from))?;
    assert_eq!(
        drag["request"],
        json!({"op":"visual","action":"gesture","gesture":"drag","frame":frame,"x":3,"y":6,"toX":10,"toY":3})
    );
    assert!(parse(&["gesture", "drag", &frame, "3", "6"].map(String::from)).is_err());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controls_print_as_short_lines() {
        let v = compact(json!({"ok":true,"snapshot":{"controls":[
            {"ref":"@s1:e5","role":"textfield","name":"Address","description":"Address","value":"trello.com",
             "states":["collapsed","focused"],"actions":["Click"],"depth":8,"cell":"B2"},
            {"role":"combobox","name":"Size","states":["collapsed"],"actions":["Expand"]}]}}));
        assert_eq!(
            v["snapshot"]["controls"],
            json!([
                "@s1:e5 textfield \"Address\" = \"trello.com\" focused cell=\"B2\"",
                "combobox \"Size\" collapsed"
            ])
        );
    }
    #[test]
    fn fields_show_their_text_and_web_controls_stay_objects() {
        let v = compact(
            json!({"controls":[{"ref":"@s:e1","role":"textfield","name":"Paris","value":"Paris"}]}),
        );
        assert_eq!(
            v["controls"],
            json!(["@s:e1 textfield \"Paris\" = \"Paris\""])
        );
        let web = json!({"controls":[{"role":"button","name":"Go","element":"b1"}]});
        assert_eq!(compact(web.clone()), web);
    }
    #[test]
    fn wait_for_is_one_read_only_request() {
        let args: Vec<String> = ["wait-for", "w-3", "Success", "200"]
            .map(String::from)
            .to_vec();
        assert_eq!(
            parse_command(&args).unwrap()["request"],
            json!({"op":"snapshot","windowId":"w-3","query":"Success","waitSeconds":200})
        );
        let bad: Vec<String> = ["wait-for", "w-3", "Success", "900"]
            .map(String::from)
            .to_vec();
        assert!(parse_command(&bad).is_err());
    }
}
#[tokio::test]
async fn what_was_sent_with_a_failed_move_is_not_done_where_it_was() {
    let hands = |_: V| -> simple::Reply { panic!("this must not reach any computer") };
    let l = Local {
        vision: false,
        agent: "a".into(),
        desk: tokio::sync::Mutex::new(simple::Simple::new(Box::new(hands), "a".into())),
        place: Default::default(),
    };
    let sent = std::time::Instant::now();
    let no = l
        .step(sent, "use_computer", &json!({"name":"Nowhere at all"}))
        .await;
    assert!(no.2 && no.0.contains("Nowhere at all"), "{}", no.0);
    for name in ["open_app", "type_text", "use_computer", "clean_up"] {
        let then = l.step(sent, name, &json!({"name":"this computer"})).await;
        assert!(
            then.2 && then.0.starts_with("Not done"),
            "{name}: {}",
            then.0
        );
    }
}
