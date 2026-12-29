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
    // Another folder keeps the name, unless the path goes on to a file.
    let same_kind = |other: &str| {
        plain(other) == plain(name) || ending(other).is_some() && ending(name).is_some()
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
            What::Copy => format!(
                "Done: \"{name}\" in {folder} is a copy of \"{was}\", which is still there."
            ),
            What::Move if was == name => format!("Done: moved \"{was}\" to {folder}."),
            What::Move => format!("Done: moved \"{was}\" to {folder}, as \"{name}\"."),
            What::Zip => format!("Done: \"{name}\" is in a zip file next to it now."),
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
        // Finder does nothing else before its question has an answer.
        let asks =
            |w: &&V| w["app"] == "Finder" && w["title"] == "Finder" && w["accessible"] == true;
        if let Some(w) = wins.iter().find(asks) {
            bail!(
                "Nothing was done: Finder asks something first. read_window \"{}\", answer it, and call files again.",
                string(&w["windowId"])
            );
        }
        let now = self.do_chore(&plan).await?;
        self.typed = true;
        Ok(format!(
            "{} In that folder now: {}.",
            plan.done(),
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
    /// The files and folders in the list of a window of Finder's, without what is at its side.
    #[cfg(target_os = "macos")]
    fn listed(&self, id: &str) -> Vec<Control> {
        let here: Vec<_> = self.controls.iter().filter(|c| c.window == id).collect();
        const LISTS: [&str; 6] = ["outline", "list", "table", "grid", "browser", "collection"];
        let last = here.iter().rposition(|c| LISTS.contains(&c.role.as_str()));
        let all = here.into_iter().skip(last.unwrap_or_default());
        all.filter(|c| self.is_file(c)).cloned().collect()
    }
    /// The one with this name in that list, where its ending can be hidden. A long folder is not
    /// read as a whole, so it is looked for by name.
    #[cfg(target_os = "macos")]
    async fn in_list(&mut self, id: &str, name: &str) -> Result<Option<Control>> {
        let stem = ending(name).map_or(name, |end| &name[..name.len() - end.len() - 1]);
        let one = |s: &Self| {
            let all = s.listed(id);
            let mut named = [name, stem].into_iter().map(plain);
            named.find_map(|n| all.iter().find(|c| plain(&c.label) == n).cloned())
        };
        let found = one(self);
        if found.is_some() || self.typing.whole {
            return Ok(found);
        }
        self.read(id, stem, 1).await?;
        Ok(one(self))
    }
    /// Reads the list until this is in it, or nothing of that name any more.
    #[cfg(target_os = "macos")]
    async fn until(&mut self, id: &str, name: &str, there: bool) -> Result<()> {
        let start = tokio::time::Instant::now();
        loop {
            self.read(id, "", 1).await?;
            if self.in_list(id, name).await?.is_some() == there {
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(8),
                "Finder did not finish this. Look at the window before you go on."
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    /// Something in the list that was not there before. While Finder makes a copy, it looks for a
    /// moment as if its name was asked for.
    #[cfg(target_os = "macos")]
    async fn new_one(&mut self, id: &str, before: &[String], long: u64) -> Result<Control> {
        let start = tokio::time::Instant::now();
        loop {
            self.read(id, "", 1).await?;
            let asks = start.elapsed() > Duration::from_secs(3);
            let new = |c: &Control| match c.label == RENAMED {
                true => asks,
                false => !before.contains(&c.label),
            };
            if let Some(c) = self.listed(id).into_iter().find(new) {
                return Ok(c);
            }
            ensure!(
                start.elapsed() < Duration::from_secs(long),
                "Finder has not finished this yet. Look at the folder again in a moment."
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    /// Finder shows this folder now.
    #[cfg(target_os = "macos")]
    async fn folder(&mut self, path: &str) -> Result<String> {
        if let Some((id, shown)) = self.folder.clone()
            && shown == path
            && self.read(&id, "", 1).await.is_ok()
            && split(path).is_some_and(|(_, name)| self.title == name)
        {
            self.on(&id);
            return Ok(id);
        }
        self.folder = None;
        self.in_finder(path).await?.with_context(|| {
            format!(
                "There is no folder {path} on this computer, so nothing was done. Check the path."
            )
        })?;
        let id = self.target("").await?;
        self.folder = Some((id.clone(), path.to_owned()));
        Ok(id)
    }
    #[cfg(target_os = "macos")]
    async fn do_chore(&mut self, plan: &Plan) -> Result<Vec<String>> {
        let taken =
            |name: &str| format!("Nothing was done: there is a \"{name}\" in that folder already.");
        let labels = |all: Vec<Control>| all.into_iter().map(|c| c.label).collect::<Vec<_>>();
        let (dir, was) = split(&plan.from).context("Path")?;
        let here = plan.folder == dir;
        let id = match plan.what {
            What::Folder => self.folder(&plan.folder).await?,
            _ => self.folder(dir).await?,
        };
        let key = |k: &str| json!({"op":"press","windowId":id,"key":k});
        // A name box that is still open would take what is typed for another file.
        if self.listed(&id).iter().any(|c| c.label == RENAMED) {
            self.engine(key("escape")).await?;
            self.read(&id, "", 1).await?;
        }
        if plan.what == What::Folder {
            ensure!(
                self.in_list(&id, &plan.name).await?.is_none(),
                taken(&plan.name)
            );
            self.engine(key("cmd+shift+n")).await?;
            self.name_it(&id, "", &plan.name, true, false).await?;
            self.until(&id, &plan.name, true).await?;
            return Ok(labels(self.listed(&id)));
        }
        let one = self.in_list(&id, was).await?.with_context(|| {
            let has = names(&labels(self.listed(&id)));
            format!("There is no \"{was}\" in {dir}, so nothing was done. In it now: {has}.")
        })?;
        if here && !matches!(plan.what, What::Delete | What::Zip) {
            let other = self.in_list(&id, &plan.name).await?;
            ensure!(
                other.is_none_or(|o| o.label == one.label),
                taken(&plan.name)
            );
        }
        // Looked for by name, the list is another one. A name that is not shown whole is not typed.
        let one = self.in_list(&id, was).await?.unwrap_or(one);
        let ends = ending(&one.label).is_some();
        let kind = |name: &str| ending(name).map(plain);
        let other = kind(&plan.name).is_some_and(|k| kind(was) != Some(k));
        ensure!(
            ends || !other || kind(was).is_none(),
            "Nothing was done: Finder hides the ending of this file, so only its name can change."
        );
        let before = labels(self.listed(&id));
        if plan.what == What::Zip {
            let menu = json!({"control":one.label,"window":id,"button":"right"});
            Box::pin(self.run("click", &menu)).await?;
            let mut items = self.controls.iter();
            let item = items.find(|c| c.label.starts_with("Compress"));
            let item = item.context("Finder shows no Compress in the menu of this file.")?;
            let item = json!({"control":item.label});
            Box::pin(self.run("click", &item)).await?;
            self.new_one(&id, &before, 60).await?;
            return Ok(labels(self.listed(&id)));
        }
        self.act(&one, json!({"op":"click","ref":one.reference}))
            .await?;
        match plan.what {
            What::Rename => {
                self.engine(key("return")).await?;
                self.name_it(&id, was, &plan.name, ends, other).await?;
            }
            What::Delete => {
                self.engine(key("cmd+delete")).await?;
                self.until(&id, was, false).await?;
                return Ok(labels(self.listed(&id)));
            }
            What::Copy if here => {
                self.engine(key("cmd+d")).await?;
                let copy = self.new_one(&id, &before, 30).await?;
                let copied = copy.label.clone();
                if copied != RENAMED {
                    if !copy.state.contains(" selected") {
                        let click = json!({"op":"click","ref":copy.reference});
                        self.act(&copy, click).await?;
                    }
                    self.engine(key("return")).await?;
                }
                self.name_it(&id, &copied, &plan.name, ends, other).await?;
            }
            _ => {
                self.engine(key("cmd+c")).await?;
                let to = self.folder(&plan.folder).await?;
                for name in [was, &plan.name] {
                    ensure!(self.in_list(&to, name).await?.is_none(), taken(name));
                }
                let paste = match plan.what {
                    What::Copy => "cmd+v",
                    _ => "cmd+option+v",
                };
                self.engine(json!({"op":"press","windowId":to,"key":paste}))
                    .await?;
                self.until(&to, was, true).await?;
                if plan.name != was {
                    let one = self.in_list(&to, was).await?.context("The file is gone.")?;
                    self.act(&one, json!({"op":"click","ref":one.reference}))
                        .await?;
                    self.engine(json!({"op":"press","windowId":to,"key":"return"}))
                        .await?;
                    self.name_it(&to, was, &plan.name, ends, other).await?;
                }
                self.until(&to, &plan.name, true).await?;
                return Ok(labels(self.listed(&to)));
            }
        }
        self.until(&id, &plan.name, true).await?;
        Ok(labels(self.listed(&id)))
    }
    /// Writes a name into the box that Finder opens for the item `now`. `ends`: the list shows
    /// endings. One that is not shown is not written either. `other`: it gets another ending, which
    /// Finder does not select in the box, and asks about.
    #[cfg(target_os = "macos")]
    async fn name_it(
        &mut self,
        id: &str,
        now: &str,
        name: &str,
        ends: bool,
        other: bool,
    ) -> Result<()> {
        let name = match ending(name) {
            Some(end) if !ends && !other => &name[..name.len() - end.len() - 1],
            _ => name,
        };
        let press = |k: &str, v: &str| json!({"op":"press","windowId":id,k:v});
        let mut round = 0;
        // Nothing is typed before the box is there. Finder can miss the first return.
        loop {
            tokio::time::sleep(Duration::from_millis(250)).await;
            match self.engine(press("text", name)).await {
                Ok(_) => break,
                Err(e) if round > 11 => return Err(e),
                Err(_) => round += 1,
            }
            if round % 5 == 0 {
                self.read(id, "", 1).await?;
                if let Some(c) = self.in_list(id, now).await? {
                    self.act(&c, json!({"op":"click","ref":c.reference}))
                        .await?;
                    self.engine(press("key", "return")).await?;
                }
            }
        }
        if !other {
            self.engine(press("key", "return")).await?;
            return Ok(());
        }
        self.engine(press("key", "cmd+a")).await?;
        self.engine(press("text", name)).await?;
        let enter = json!({"key":"return","window":id});
        Box::pin(self.run("press_key", &enter)).await?;
        let yes =
            |c: &&Control| c.role == "button" && (c.label.starts_with("Use .") || c.label == "Add");
        if let Some(yes) = self.controls.iter().find(yes).map(|c| c.label.clone()) {
            Box::pin(self.run("click", &json!({"control":yes}))).await?;
        }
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
        "move",
        "/a/P/order.txt",
        "/a/Old/new.md",
        Move,
        "/a/Old/new.md",
    );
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
