//! One chore with a file or folder: another name, a copy, another place, a new folder, a zip file,
//! or the bin. A model asks for it once and Zoop does all of its steps. Nothing is ever replaced.
//! On Windows Zoop does it itself. On a Mac Finder does: if Zoop went into the user's folders on
//! its own, macOS would ask them for one more permission.
use super::*;

const SEP: char = if MAC { '/' } else { '\\' };
#[derive(Clone, Copy, PartialEq, Debug)]
enum What {
    Folder,
    Rename,
    Copy,
    Move,
    Zip,
    Delete,
}
/// What to do, with which one, and what there is to be afterwards.
#[derive(PartialEq, Debug)]
struct Plan {
    what: What,
    from: String,
    folder: String,
    name: String,
}
pub(super) const ACTIONS: [&str; 6] = ["new_folder", "rename", "copy", "move", "zip", "delete"];
fn what(said: &str) -> Result<What> {
    let said = said.to_lowercase().replace([' ', '-'], "_");
    Ok(match said.as_str() {
        "new_folder" | "create_folder" | "make_folder" | "mkdir" | "folder" | "create" => {
            What::Folder
        }
        "rename" | "name" => What::Rename,
        "copy" | "duplicate" => What::Copy,
        "move" => What::Move,
        "zip" | "compress" | "archive" => What::Zip,
        "delete" | "remove" | "trash" | "bin" => What::Delete,
        _ => bail!(
            "Nothing was done. action is one of: {}.",
            ACTIONS.join(", ")
        ),
    })
}
/// The full path a model means: also "Downloads/list.txt", which it gives for a folder of the user.
fn full(said: &str) -> Option<String> {
    let said = said.trim().trim_matches(['"', '\'']);
    let path = place(said).or_else(|| {
        let (first, rest) = said.split_once(['/', '\\'])?;
        Some(format!("{}{SEP}{rest}", place(first)?))
    })?;
    let path = if MAC { path } else { path.replace('/', "\\") };
    Some(path.trim_end_matches(SEP).to_owned())
}
fn split(path: &str) -> Option<(&str, &str)> {
    path.rsplit_once(SEP).filter(|(_, name)| !name.is_empty())
}
/// "txt" of list.txt. The 5 of "Trip 2.5" is none.
fn ending(name: &str) -> Option<&str> {
    let (stem, end) = name.rsplit_once('.')?;
    let kind = |c: char| c.is_ascii_alphanumeric();
    let ok = !stem.is_empty() && (1..=8).contains(&end.len()) && end.chars().all(kind);
    (ok && end.contains(|c: char| c.is_ascii_alphabetic())).then_some(end)
}
/// `folder` tells whether there is a folder with this path, where that can be known.
fn plan(action: &str, path: &str, to: &str, folder: impl Fn(&str) -> Option<bool>) -> Result<Plan> {
    let mut what = what(action)?;
    let example = match MAC {
        true => "/Users/ana/Papers/list.txt",
        false => "C:\\Users\\Ana\\Papers\\list.txt",
    };
    let from = full(path).with_context(|| {
        format!("Nothing was done: path has to be the full path, e.g. {example}.")
    })?;
    let to = to
        .trim()
        .trim_matches(['"', '\''])
        .trim_end_matches(['/', '\\']);
    let (dir, name) = split(&from).context("Nothing was done: that is a whole disk.")?;
    let made = |what: What, folder: &str, name: &str| -> Result<Plan> {
        let odd = |c: char| c.is_control() || c == '/' || !MAC && "<>:\"\\|?*".contains(c);
        ensure!(
            !name.is_empty() && !name.starts_with('.') && !name.contains(odd),
            "Nothing was done: \"{name}\" cannot be the name of a file here."
        );
        Ok(Plan {
            what,
            from: from.clone(),
            folder: folder.to_owned(),
            name: name.to_owned(),
        })
    };
    match what {
        What::Folder => {
            // The folder it goes into, and its name. Or all of it in the path.
            let whole = match (full(to), to) {
                (Some(whole), _) => whole,
                (_, "") => from.clone(),
                _ if plain(to) == plain(name) => from.clone(),
                _ => format!("{from}{SEP}{to}"),
            };
            let (dir, name) = split(&whole).context("Nothing was done: that is a whole disk.")?;
            return made(what, dir, name);
        }
        What::Zip | What::Delete => return made(what, dir, name),
        _ => {}
    }
    let missing = match what {
        What::Move => "the full path of the folder it goes to",
        What::Copy => "the name of the copy, or the full path of the folder it goes to",
        _ => "the new name",
    };
    ensure!(!to.is_empty(), "Nothing was done: give {missing}, as to.");
    // Another folder keeps the name, unless the path goes on to a file of this kind.
    let same_kind = |other: &str| {
        plain(other) == plain(name)
            || ending(other).is_some_and(|o| ending(name).is_some_and(|n| plain(n) == plain(o)))
    };
    let whole = full(to).or_else(|| {
        let inner = to.contains(['/', SEP]);
        let into = what == What::Move && !same_kind(to);
        let into = into || what == What::Copy && folder(&format!("{dir}{SEP}{to}")) == Some(true);
        (inner || into).then(|| format!("{dir}{SEP}{}", to.trim_start_matches(['.', '/', SEP])))
    });
    let (into, new) = match &whole {
        None => (dir, to),
        Some(whole) => {
            let (up, last) =
                split(whole).context("Nothing was done: give a folder, not a disk.")?;
            let known = folder(whole);
            if what != What::Rename && known.unwrap_or(!same_kind(last)) {
                (whole.as_str(), name)
            } else {
                (up, last)
            }
        }
    };
    if into != dir && what == What::Rename {
        what = What::Move;
    } else if into == dir && what == What::Move {
        what = What::Rename;
    }
    // "friends" for guests.txt, whose ending the user may never have seen.
    let new = match (ending(name), ending(new)) {
        (Some(end), None) if folder(&from) != Some(true) => format!("{new}.{end}"),
        _ => new.to_owned(),
    };
    ensure!(
        into != dir || new != name,
        "Nothing was done: it has that name, and is in that folder already."
    );
    ensure!(
        !format!("{into}{SEP}").starts_with(&format!("{from}{SEP}")),
        "Nothing was done: a folder cannot go into itself."
    );
    made(what, into, &new)
}
/// The folders a computer or a user cannot be without.
fn needed(path: &str, home: &str) -> bool {
    let (path, home) = (path.to_lowercase(), home.to_lowercase());
    let own = path.strip_prefix(&format!("{home}{SEP}"));
    let first = own.is_some_and(|p| !p.contains(SEP));
    let of_user = [
        "desktop",
        "documents",
        "downloads",
        "library",
        "movies",
        "music",
        "pictures",
        "videos",
        "appdata",
        "onedrive",
        "applications",
        "public",
    ];
    format!("{home}{SEP}").starts_with(&format!("{path}{SEP}"))
        || first && of_user.contains(&own.unwrap_or_default())
        || path.matches(SEP).count() < 2
        || [
            "/system/",
            "/library/",
            "/usr/",
            "/bin/",
            "/applications/",
            "c:\\windows\\",
            "c:\\program files",
        ]
        .iter()
        .any(|p| path.starts_with(p))
}
fn names(all: &[String]) -> String {
    let some = all.iter().take(40).map(|n| format!("\"{n}\""));
    let some = some.collect::<Vec<_>>().join(", ");
    match all.len() {
        0 => "nothing".to_owned(),
        n if n > 40 => format!("{some} and {} more", n - 40),
        _ => some,
    }
}
impl Plan {
    #[cfg(any(test, not(target_os = "macos")))]
    fn goal(&self) -> String {
        format!("{}{SEP}{}", self.folder, self.name)
    }
    fn done(&self) -> String {
        let was = split(&self.from).map_or("", |(_, name)| name);
        let (name, folder) = (&self.name, &self.folder);
        match self.what {
            What::Folder => format!("Done: made the folder \"{name}\" in {folder}."),
            What::Rename => format!("Done: \"{was}\" is called \"{name}\" now."),
            What::Copy => format!("Done: \"{name}\" in {folder} is a copy of \"{was}\"."),
            What::Move => format!("Done: \"{was}\" is \"{name}\" in {folder} now."),
            What::Zip => format!("Done: \"{name}\" is in a zip file in {folder} now."),
            What::Delete => format!(
                "Done: \"{was}\" is in the {} now, and the user can get it back from there.",
                if MAC { "Bin" } else { "Recycle Bin" }
            ),
        }
    }
}
impl Simple {
    pub(super) async fn chore(&mut self, args: &V) -> Result<String> {
        let path = arg(args, &["path", "file", "from", "source", "name"]);
        let to = arg(args, &["to", "new_name", "destination", "target", "folder"]);
        let known = |p: &str| (!MAC).then(|| std::path::Path::new(p).is_dir());
        let plan = plan(&arg(args, &["action", "do"]), &path, &to, known)?;
        let home = dirs::home_dir().context("Home")?;
        ensure!(
            matches!(plan.what, What::Folder | What::Copy)
                || !needed(&plan.from, &home.to_string_lossy()),
            "Nothing was done: {} belongs to this computer and stays as it is.",
            plan.from
        );
        // Like every step it needs the user's yes to work on this computer.
        let wins = self.windows().await?;
        self.remember(&wins);
        let now = self.do_chore(&plan).await?;
        self.typed = true;
        Ok(format!(
            "{} In {} now: {}.",
            plan.done(),
            plan.folder,
            names(&now)
        ))
    }
    #[cfg(not(target_os = "macos"))]
    async fn do_chore(&mut self, plan: &Plan) -> Result<Vec<String>> {
        let (what, from, goal) = (plan.what, plan.from.clone(), plan.goal());
        let folder = plan.folder.clone();
        tokio::task::spawn_blocking(move || {
            here::go(what, &from, &goal)?;
            Ok(here::list(&folder))
        })
        .await?
    }
    /// The files and folders in the list of a window of Finder's.
    #[cfg(target_os = "macos")]
    fn listed(&self, id: &str) -> Vec<String> {
        let here = self.controls.iter().filter(|c| c.window == id);
        here.filter(|c| self.is_file(c))
            .map(|c| c.label.clone())
            .collect()
    }
    /// The one with this name in that list, where its ending can be hidden.
    #[cfg(target_os = "macos")]
    async fn in_list(&mut self, id: &str, name: &str) -> Result<Option<Control>> {
        let stem = ending(name).map_or(name, |end| &name[..name.len() - end.len() - 1]);
        for find in ["", stem] {
            self.read(id, find, 1).await?;
            for name in [name, stem] {
                let is = |c: &&Control| {
                    c.window == id && self.is_file(c) && plain(&c.label) == plain(name)
                };
                if let Some(c) = self.controls.iter().find(is) {
                    return Ok(Some(c.clone()));
                }
            }
        }
        Ok(None)
    }
    /// Waits until it is in the list, or no longer.
    #[cfg(target_os = "macos")]
    async fn until(&mut self, id: &str, name: &str, there: bool) -> Result<Option<Control>> {
        let start = tokio::time::Instant::now();
        loop {
            let found = self.in_list(id, name).await?;
            if found.is_some() == there {
                return Ok(found);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(6),
                "Finder did not finish this. Look at the window before you go on."
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    #[cfg(target_os = "macos")]
    async fn do_chore(&mut self, plan: &Plan) -> Result<Vec<String>> {
        let none = |path: &str| {
            format!(
                "There is no folder or file {path} on this computer, so nothing was done. Check the path."
            )
        };
        let taken =
            |name: &str| format!("Nothing was done: there is a \"{name}\" in that folder already.");
        let (dir, was) = split(&plan.from).context("Path")?;
        let first = if plan.what == What::Folder {
            &plan.folder
        } else {
            dir
        };
        self.in_finder(first).await?.with_context(|| none(first))?;
        let id = self.target("").await?;
        let key = |k: &str| json!({"op":"press","windowId":id,"key":k});
        if plan.what == What::Folder {
            ensure!(
                self.in_list(&id, &plan.name).await?.is_none(),
                taken(&plan.name)
            );
            self.engine(key("cmd+shift+n")).await?;
            tokio::time::sleep(Duration::from_millis(450)).await;
            self.read(&id, "", 1).await?;
            self.name_it(&id, None, &plan.name).await?;
            self.until(&id, &plan.name, true).await?;
            self.read(&id, "", 1).await?;
            return Ok(self.listed(&id));
        }
        let one = self.in_list(&id, was).await?;
        let one = one.with_context(|| none(&plan.from))?;
        let here = plan.folder == dir;
        if here && plan.name != was {
            ensure!(
                self.in_list(&id, &plan.name).await?.is_none(),
                taken(&plan.name)
            );
        }
        let pick = json!({"control":one.label,"window":id});
        Box::pin(self.run("click", &pick)).await?;
        match plan.what {
            What::Rename => self.name_it(&id, Some(&one.label), &plan.name).await?,
            What::Delete => {
                self.engine(key("cmd+delete")).await?;
                self.until(&id, was, false).await?;
            }
            What::Zip => {
                let before = self.listed(&id);
                let menu = json!({"control":one.label,"window":id,"button":"right"});
                Box::pin(self.run("click", &menu)).await?;
                let item = self
                    .controls
                    .iter()
                    .find(|c| c.label.starts_with("Compress"));
                let item = item.context("Finder shows no Compress in the menu of this file.")?;
                let item = json!({"control":item.label});
                Box::pin(self.run("click", &item)).await?;
                let start = tokio::time::Instant::now();
                loop {
                    self.read(&id, "", 1).await?;
                    let new = |n: &String| !before.contains(n) && n.contains(&one.label);
                    if self.listed(&id).iter().any(new) {
                        break;
                    }
                    ensure!(
                        start.elapsed() < Duration::from_secs(40),
                        "Finder has not finished the zip file yet. Look at the folder again in a moment."
                    );
                    tokio::time::sleep(Duration::from_millis(400)).await;
                }
            }
            What::Copy if here => {
                let before = self.listed(&id);
                self.engine(key("cmd+d")).await?;
                let start = tokio::time::Instant::now();
                let copy = loop {
                    self.read(&id, "", 1).await?;
                    let new = |c: &&Control| {
                        c.window == id
                            && self.is_file(c)
                            && c.state.contains(" selected")
                            && !before.contains(&c.label)
                    };
                    if let Some(c) = self.controls.iter().find(new) {
                        break c.label.clone();
                    }
                    ensure!(
                        start.elapsed() < Duration::from_secs(20),
                        "Finder made no copy so far. Look at the folder again in a moment."
                    );
                    tokio::time::sleep(Duration::from_millis(250)).await;
                };
                self.name_it(&id, Some(&copy), &plan.name).await?;
            }
            _ => {
                self.engine(key("cmd+c")).await?;
                let there = self.in_finder(&plan.folder).await?;
                there.with_context(|| none(&plan.folder))?;
                for name in [was, &plan.name] {
                    ensure!(self.in_list(&id, name).await?.is_none(), taken(name));
                }
                let paste = match plan.what {
                    What::Copy => "cmd+v",
                    _ => "cmd+option+v",
                };
                self.engine(key(paste)).await?;
                let one = self.until(&id, was, true).await?;
                if let Some(one) = one.filter(|_| plan.name != was) {
                    self.name_it(&id, Some(&one.label), &plan.name).await?;
                }
            }
        }
        if !matches!(plan.what, What::Delete | What::Zip) {
            self.until(&id, &plan.name, true).await?;
        }
        self.read(&id, "", 1).await?;
        Ok(self.listed(&id))
    }
    /// Gives the one with this name in the list another one, or the new folder that waits for it.
    #[cfg(target_os = "macos")]
    async fn name_it(&mut self, id: &str, one: Option<&str>, name: &str) -> Result<()> {
        let mut ask = json!({"window":id,"text":name,"enter":true});
        if let Some(one) = one {
            ask["control"] = json!(one);
            // An ending that is not shown is not written either.
            if let (None, Some(end)) = (ending(one), ending(name)) {
                ask["text"] = json!(name[..name.len() - end.len() - 1]);
            }
        }
        Box::pin(self.type_text(&ask)).await?;
        Ok(())
    }
}
#[cfg(not(target_os = "macos"))]
mod here {
    use super::*;
    use std::path::Path;
    pub fn list(folder: &str) -> Vec<String> {
        let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let all = all.map(|f| f.file_name().to_string_lossy().into_owned());
        let mut all: Vec<_> = all
            .filter(|n| n != "desktop.ini" && !n.starts_with('.'))
            .collect();
        all.sort_by_key(|n| n.to_lowercase());
        all
    }
    /// Small models leave the ending away, as the file manager does.
    fn there(path: &str) -> Result<String> {
        if Path::new(path).exists() {
            return Ok(path.to_owned());
        }
        let (dir, name) = split(path).context("Path")?;
        let dot = format!("{}.", name.to_lowercase());
        let mut like = list(dir);
        like.retain(|n| n.to_lowercase().starts_with(&dot));
        match like.as_slice() {
            [one] => Ok(format!("{dir}{SEP}{one}")),
            _ if Path::new(dir).is_dir() => bail!(
                "There is no \"{name}\" in {dir}, so nothing was done. In it now: {}.",
                names(&list(dir))
            ),
            _ => bail!(
                "There is no folder {dir} on this computer, so nothing was done. Check the path."
            ),
        }
    }
    fn copy(from: &Path, to: &Path) -> Result<()> {
        if !from.is_dir() {
            std::fs::copy(from, to)?;
            return Ok(());
        }
        std::fs::create_dir(to)?;
        for one in std::fs::read_dir(from)? {
            let one = one?;
            copy(&one.path(), &to.join(one.file_name()))?;
        }
        Ok(())
    }
    pub fn go(what: What, from: &str, goal: &str) -> Result<()> {
        if what == What::Folder {
            ensure!(
                !Path::new(goal).exists(),
                "Nothing was done: {goal} is there already."
            );
            let (dir, _) = split(goal).context("Path")?;
            ensure!(
                Path::new(dir).is_dir(),
                "There is no folder {dir} on this computer, so nothing was done. Check the path."
            );
            return Ok(std::fs::create_dir(goal)?);
        }
        let from = &there(from)?;
        let mut goal = goal.to_owned();
        // The ending that was left away.
        if let (Some(end), None) = (ending(from), ending(&goal))
            && matches!(what, What::Rename | What::Copy | What::Move)
            && Path::new(from).is_file()
        {
            goal = format!("{goal}.{end}");
        }
        if what == What::Zip {
            goal = format!(
                "{}.zip",
                ending(from).map_or(from.as_str(), |e| &from[..from.len() - e.len() - 1])
            );
        }
        let (dir, _) = split(&goal).context("Path")?;
        // Only its capitals change.
        let same = what == What::Rename && goal.to_lowercase() == from.to_lowercase();
        ensure!(
            what == What::Delete || same || !Path::new(&goal).exists(),
            "Nothing was done: {goal} is there already. Take another name."
        );
        ensure!(
            Path::new(dir).is_dir(),
            "There is no folder {dir} on this computer, so nothing was done. Make it first, with new_folder."
        );
        match what {
            What::Copy => copy(Path::new(from), Path::new(&goal)),
            What::Zip => zip(from, &goal),
            What::Delete => bin(from),
            _ => match std::fs::rename(from, &goal) {
                Ok(()) => Ok(()),
                // On another disk.
                Err(e) if e.raw_os_error() == Some(17) => {
                    copy(Path::new(from), Path::new(&goal))?;
                    bin(from)
                }
                Err(e) => bail!(
                    "Nothing was done: {e}. A file that is open in an app has to be closed first."
                ),
            },
        }
    }
    #[cfg(not(windows))]
    fn zip(_: &str, _: &str) -> Result<()> {
        bail!("Not on this computer.")
    }
    #[cfg(not(windows))]
    fn bin(_: &str) -> Result<()> {
        bail!("Not on this computer.")
    }
    #[cfg(windows)]
    fn zip(from: &str, goal: &str) -> Result<()> {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        let done = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg("$ErrorActionPreference='Stop'; Compress-Archive -LiteralPath $env:ZOOP_FROM -DestinationPath $env:ZOOP_TO")
            .env("ZOOP_FROM", from)
            .env("ZOOP_TO", goal)
            .creation_flags(NO_WINDOW)
            .output()?;
        ensure!(
            done.status.success() && Path::new(goal).is_file(),
            "Windows made no zip file: {}",
            short(&String::from_utf8_lossy(&done.stderr), 200)
        );
        Ok(())
    }
    /// Only where there is a Recycle Bin. Without one Windows would delete it for good.
    #[cfg(windows)]
    fn bin(path: &str) -> Result<()> {
        use ::windows::{Win32::UI::Shell::*, core::PCWSTR};
        let wide = |s: &str| -> Vec<u16> { s.encode_utf16().chain([0, 0]).collect() };
        let mut about = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            ..Default::default()
        };
        let disk = wide(path.get(..3).context("Path")?);
        unsafe { SHQueryRecycleBinW(PCWSTR(disk.as_ptr()), &mut about) }
            .context("Nothing was done: this disk has no Recycle Bin.")?;
        let from = wide(path);
        let mut ask = SHFILEOPSTRUCTW {
            wFunc: FO_DELETE,
            pFrom: PCWSTR(from.as_ptr()),
            fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
            ..Default::default()
        };
        let done = unsafe { SHFileOperationW(&mut ask) };
        ensure!(
            done == 0 && !ask.fAnyOperationsAborted.as_bool() && !Path::new(path).exists(),
            "Windows did not delete it. A file that is open in an app has to be closed first."
        );
        Ok(())
    }
}
#[test]
fn a_chore_is_understood_as_small_models_say_it() {
    let p = |s: &str| match MAC {
        true => s.to_owned(),
        false => format!("C:{}", s.replace('/', "\\")),
    };
    let ask = |action: &str, path: &str, to: &str| {
        let to = if to.starts_with('/') {
            p(to)
        } else {
            to.to_owned()
        };
        plan(action, &p(path), &to, |_| None)
    };
    let is = |action: &str, path: &str, to: &str, what: What, goal: &str| {
        let plan = ask(action, path, to).unwrap();
        assert_eq!(
            (plan.what, plan.goal()),
            (what, p(goal)),
            "{action} {path} {to}"
        );
    };
    use What::*;
    is(
        "rename",
        "/a/P/guests.txt",
        "friends.txt",
        Rename,
        "/a/P/friends.txt",
    );
    is(
        "rename",
        "/a/P/guests.txt",
        "friends",
        Rename,
        "/a/P/friends.txt",
    );
    is(
        "rename",
        "/a/P/guests.txt",
        "/a/P/friends.txt",
        Rename,
        "/a/P/friends.txt",
    );
    is("rename", "/a/P/Trip 2.5", "Trip 3", Rename, "/a/P/Trip 3");
    is("rename", "/a/P/a.txt", "a.md", Rename, "/a/P/a.md");
    is(
        "copy",
        "/a/P/guests.txt",
        "party.txt",
        Copy,
        "/a/P/party.txt",
    );
    is(
        "copy",
        "/a/P/guests.txt",
        "/a/P/party.txt",
        Copy,
        "/a/P/party.txt",
    );
    is(
        "copy",
        "/a/P/guests.txt",
        "/a/Old",
        Copy,
        "/a/Old/guests.txt",
    );
    is(
        "move",
        "/a/P/order.txt",
        "/a/P/Archive",
        Move,
        "/a/P/Archive/order.txt",
    );
    is(
        "move",
        "/a/P/order.txt",
        "/a/P/Archive/",
        Move,
        "/a/P/Archive/order.txt",
    );
    is(
        "move",
        "/a/P/order.txt",
        "Archive",
        Move,
        "/a/P/Archive/order.txt",
    );
    is(
        "move",
        "/a/P/order.txt",
        "Archive/order.txt",
        Move,
        "/a/P/Archive/order.txt",
    );
    is(
        "move",
        "/a/P/order.txt",
        "/a/P/Archive/old.txt",
        Move,
        "/a/P/Archive/old.txt",
    );
    is("move", "/a/P/order.txt", "new.txt", Rename, "/a/P/new.txt");
    is(
        "new_folder",
        "/a/P/Old letters",
        "",
        Folder,
        "/a/P/Old letters",
    );
    is(
        "new_folder",
        "/a/P",
        "Old letters",
        Folder,
        "/a/P/Old letters",
    );
    is("create folder", "/a/P/Old", "Old", Folder, "/a/P/Old");
    is(
        "zip",
        "/a/P/letter.txt",
        "letter.zip",
        Zip,
        "/a/P/letter.txt",
    );
    is("delete", "/a/P/letter.txt", "", Delete, "/a/P/letter.txt");
    for (action, path, to) in [
        ("rename", "/a/P/a.txt", ""),
        ("rename", "/a/P/a.txt", "a"),
        ("move", "/a/P", "/a/P/Old"),
        ("list", "/a/P", ""),
        ("rename", "/a/P/a.txt", ".hidden"),
    ] {
        assert!(ask(action, path, to).is_err(), "{action} {path} {to}");
    }
    assert!(plan("delete", "letter.txt", "", |_| None).is_err());
    // What is known to be a folder takes it, whatever it is called.
    let into = plan("copy", &p("/a/P/x.txt"), &p("/a/Old.txt"), |_| Some(true));
    assert_eq!(into.unwrap().goal(), p("/a/Old.txt/x.txt"));
    let home = p("/Users/ana");
    for path in ["/Users/ana", "/Users", "/Users/ana/Documents", "/x.txt"] {
        assert!(needed(&p(path), &home), "{path}");
    }
    for path in [
        "/Users/ana/list.txt",
        "/Users/ana/Documents/list.txt",
        "/Users/Public/P",
    ] {
        assert!(!needed(&p(path), &home), "{path}");
    }
}
