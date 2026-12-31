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
/// To open a file or a folder is what open_app does, and it shows what is in it.
pub(super) fn opens(said: &str) -> bool {
    let said = said.to_lowercase().replace([' ', '-'], "_");
    let first = said.split('_').next().unwrap_or_default();
    ["open", "read", "show", "view", "list", "edit", "get"].contains(&first)
}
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
    let mut parts: Vec<&str> = vec![];
    for part in path.trim_end_matches(SEP).split(SEP) {
        match part {
            "." => {}
            // "Archive//../list.txt" is not in Archive.
            "" if parts.iter().any(|p| !p.is_empty()) => {}
            ".." if parts.len() > 1 => drop(parts.pop()),
            _ => parts.push(part),
        }
    }
    Some(parts.join(&SEP.to_string()))
}
/// A name as Finder has it. Nobody sees which kind of space is in it, and capitals make no other.
fn bare(p: &str) -> String {
    let p = icu_normalizer::ComposingNormalizerBorrowed::new_nfc().normalize(p);
    let p = seen(p.trim_end_matches(SEP)).to_lowercase();
    p.replace(char::is_whitespace, " ")
}
/// The same file or folder. On a Mac, /tmp is a link to one in /private.
pub(super) fn same_path(a: &str, b: &str) -> bool {
    let real = |p: &str| {
        let p = bare(p);
        match p.strip_prefix("/private") {
            Some(rest) if MAC => rest.to_owned(),
            _ => p,
        }
    };
    real(a) == real(b)
}
fn split(path: &str) -> Option<(&str, &str)> {
    path.rsplit_once(SEP).filter(|(_, name)| !name.is_empty())
}
/// Finder has no path for a file that an app just saved anew: "/a/P//list.txt" is one with this name
/// in the list of a folder /a/P, and "//list.txt" when it does not say which folder that is.
#[cfg(target_os = "macos")]
fn no_path(one: &str) -> Option<(&str, &str)> {
    one.rsplit_once("//").filter(|(_, name)| !name.is_empty())
}
/// A folder like Dropbox can be a link: then it has another path, with the same end.
#[cfg(target_os = "macos")]
fn same_end(a: &str, b: &str) -> bool {
    let last = |p: &str| split(p).map(|(_, name)| bare(name));
    last(a).is_some_and(|a| Some(a) == last(b))
}
/// "txt" of list.txt. The 5 of "Trip 2.5" is none.
fn ending(name: &str) -> Option<&str> {
    let (stem, end) = name.rsplit_once('.')?;
    let kind = |c: char| c.is_ascii_alphanumeric();
    let ok = !stem.is_empty() && (1..=8).contains(&end.len()) && end.chars().all(kind);
    (ok && end.contains(|c: char| c.is_ascii_alphabetic())).then_some(end)
}
/// "list" of list.txt.
fn stem(name: &str) -> &str {
    ending(name).map_or(name, |end| &name[..name.len() - end.len() - 1])
}
/// A file that was named, while the window shows another one. What is written would go into that.
pub(super) fn other_file<'a>(said: &'a str, title: &str) -> Option<&'a str> {
    let name = said.rsplit(['/', '\\']).next()?.trim();
    ending(name)?;
    let (whole, short) = (plain(name), plain(stem(name)));
    let title = plain(title.trim_start_matches(['*', '●', '•', ' ']));
    // "order.txt — Edited", "order.txt - Notepad", "C:\Papers\order.txt - Notepad++".
    let first = title.split(" - ").next().unwrap_or_default();
    let mut same = first.rsplit(['/', '\\']).next() == Some(&whole);
    let after = title.strip_prefix(&whole);
    same |= after.is_some_and(|rest| rest.is_empty() || rest.starts_with(' '));
    // "Papers — order.txt"
    let mut parts = [" — ", " – "].iter().flat_map(|by| title.split(by));
    same |= parts.any(|part| part == whole);
    // Without its ending. "order - old" is another file, and only Windows has the app after a "-".
    let app = |rest: &str| {
        let own = if MAC { " — " } else { " - " };
        rest.strip_prefix(own)
            .is_some_and(|app| !app.contains(own) && ending(app).is_none())
    };
    let after = title.strip_prefix(&short);
    same |= after.is_some_and(|rest| rest.is_empty() || app(rest));
    (!same).then_some(name)
}
/// Who leaves the name away gets no other folder by it.
const NAMELESS: &str = " To make a new folder in it, give the name of the new one as to.";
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
    let to = to.trim().trim_matches(['"', '\'']);
    let (whole, to) = (to, to.trim_end_matches(['/', '\\']));
    // "Archive/" is a folder, there or not.
    let named_folder = whole != to;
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
        let into = named_folder || what == What::Move && !same_kind(to);
        let into = into || what == What::Copy && folder(&format!("{dir}{SEP}{to}")) == Some(true);
        (inner || into).then(|| format!("{dir}{SEP}{}", to.trim_start_matches(['.', '/', SEP])))
    });
    let (into, new) = match &whole {
        None => (dir, to),
        Some(whole) => {
            let (up, last) =
                split(whole).context("Nothing was done: give a folder, not a disk.")?;
            // Only a folder gets a new name without an ending this way. For a file, a folder is
            // meant that is not there yet.
            let into = match folder(whole) {
                Some(true) => true,
                _ if named_folder => true,
                Some(false) if folder(&from) == Some(true) => false,
                _ => !same_kind(last),
            };
            if what != What::Rename && into {
                (whole.as_str(), name)
            } else {
                (up, last)
            }
        }
    };
    let here = same_path(into, dir);
    let into = if here { dir } else { into };
    if !here && what == What::Rename {
        what = What::Move;
    } else if here && what == What::Move {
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
        !format!("{into}{SEP}")
            .to_lowercase()
            .starts_with(&format!("{from}{SEP}").to_lowercase()),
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
fn whole_file(path: &str) -> String {
    format!(
        "Nothing was deleted yet, because this deletes all of \"{path}\" with everything in it. To delete only a line or some words of a file: open_app with its path, then change_text with old = those words and new = \"\", and save. Only if the user wants all of it gone: send the same call again."
    )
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
        #[cfg(target_os = "macos")]
        if let Some(w) = wins.iter().find(finder_asks) {
            bail!(
                "Nothing was done: Finder asks something first. read_window \"{}\", answer it, and call files again.",
                string(&w["windowId"])
            );
        }
        // This is how a small model loses a file of the user in which only a line had to go.
        if plan.what == What::Delete {
            // The one that is really there: "guests" is guests.txt, and a folder can be "Old.zip".
            #[cfg(not(target_os = "macos"))]
            let (file, folder) = {
                let file = here::there(&plan.from)?;
                let folder = std::path::Path::new(&file).is_dir();
                (file, folder)
            };
            #[cfg(target_os = "macos")]
            let (file, folder) = (plan.from.clone(), false);
            if let Some(asked) = self.doomed.iter().position(|p| *p == file) {
                self.doomed.remove(asked);
            } else if folder || validation::written(&file) {
                let text = whole_file(&file);
                self.doomed.push(file);
                bail!(text);
            }
        } else {
            self.doomed.clear();
        }
        #[cfg(target_os = "macos")]
        let now = self.do_chore(&plan, true).await?;
        #[cfg(not(target_os = "macos"))]
        let now = self.do_chore(&plan).await?;
        self.typed = true;
        // In columns another folder can be shown after it.
        #[cfg(target_os = "macos")]
        if !self.place.1.is_empty() && !same_path(&self.place.1, &plan.folder) {
            return Ok(plan.done());
        }
        Ok(format!(
            "{} In that folder now: {}.",
            plan.done(),
            names(&now)
        ))
    }
    /// Gives a file in this window of Explorer another name, when it is clear which folder that is.
    #[cfg(windows)]
    pub(super) async fn rename_in(
        &mut self,
        id: &str,
        name: &str,
        to: &str,
    ) -> Option<Result<String>> {
        let window: usize = id.strip_prefix("w-")?.parse().ok()?;
        let all = tokio::task::spawn_blocking(move || here::folders(window));
        let mut all = all.await.ok()?.ok()?;
        // Its other tabs show other folders.
        all.retain(|p| here::there(&format!("{p}{SEP}{name}")).is_ok());
        let [folder] = all.as_slice() else {
            return None;
        };
        let ask = json!({"action":"rename","path":format!("{folder}{SEP}{name}"),"to":to});
        Some(Box::pin(self.chore(&ask)).await)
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
    /// The one with this name in that list. Its ending can be hidden there: `pick` finds out whether
    /// it is the one. A long folder is not read as a whole, so it is looked for by name.
    #[cfg(target_os = "macos")]
    async fn in_list(&mut self, id: &str, name: &str) -> Result<Option<Control>> {
        let one = |s: &Self| {
            let all = s.listed(id);
            let exact = all.iter().find(|c| same_path(&c.label, name));
            let mut named = [name, stem(name)].into_iter().map(plain);
            let like = || named.find_map(|n| all.iter().find(|c| plain(&c.label) == n));
            exact.or_else(like).cloned()
        };
        let found = one(self);
        if found.is_some() || self.typing.whole {
            return Ok(found);
        }
        self.read(id, stem(name), 1).await?;
        Ok(one(self))
    }
    /// Reads the list until this is in it, or not any more. What was made or got a new name is
    /// selected, so Finder tells its full path. `key` is what this was asked with.
    #[cfg(target_os = "macos")]
    async fn until(&mut self, id: &str, path: &str, there: bool, mut key: Option<V>) -> Result<()> {
        let mut start = tokio::time::Instant::now();
        let (_, name) = split(path).context("Path")?;
        loop {
            self.read(id, "", 1).await?;
            let picked = self.picked.iter().any(|p| same_path(p, path));
            let mut all = self.listed(id).into_iter();
            let named = all.any(|c| plain(&c.label) == plain(name));
            let done = match there {
                true => picked || named && !self.renaming(id),
                false => !picked && !named,
            };
            if done {
                return Ok(());
            }
            // The person can have gone to another folder in this window meanwhile.
            let here = || split(path).is_some_and(|(dir, _)| self.arrived(dir, ""));
            if start.elapsed() > Duration::from_millis(2500)
                && here()
                && let Some(key) = key.take()
                && self.missed().await?
            {
                self.engine(key).await?;
                start = tokio::time::Instant::now();
            }
            ensure!(
                start.elapsed() < Duration::from_secs(8),
                "Finder did not finish this. Look at the window before you go on."
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    /// Finder can miss a key right after it went to a folder. If nothing came of it, and it neither
    /// asks nor shows how far it is, the key can be sent once more.
    #[cfg(target_os = "macos")]
    async fn missed(&mut self) -> Result<bool> {
        let wins = self.windows().await?;
        let new = |w: &V| !self.known.contains_key(string(&w["windowId"]));
        let busy = |w: &V| w["app"] == "Finder" && new(w);
        Ok(!wins.iter().any(|w| busy(w) || finder_asks(&w)))
    }
    #[cfg(target_os = "macos")]
    fn renaming(&self, id: &str) -> bool {
        self.listed(id).iter().any(|c| c.label == RENAMED)
    }
    /// Selects this one, and Finder says that it is this very file and nothing else: the next keys
    /// go to what is selected.
    #[cfg(target_os = "macos")]
    async fn pick(&mut self, id: &str, one: &Control, path: &str) -> Result<String> {
        // Finder takes one more click on a selected name for a wish to change it.
        // Just saved anew, it tells the name alone. That is enough only in a window that went to
        // this folder just now: the person can have gone to another one with such a file.
        let (dir, last) = split(path).context("Path")?;
        let alone = |s: &Self, one: &str| {
            no_path(one).is_some_and(|(place, name)| {
                let there = |f: &Folder| f.new && same_path(&f.path, dir);
                same_path(name, last)
                    && s.folder.as_ref().is_some_and(there)
                    && (place.is_empty() || same_path(place, dir) || s.went(place, dir))
            })
        };
        // Some disks have a Photo.png next to a photo.png.
        let label = one.label.as_str();
        let twin = |real: &str| {
            let name = real.rsplit(SEP).next().unwrap_or(real);
            let other = |n: &str| n != label && n.to_lowercase() == label.to_lowercase();
            other(name) || other(stem(name))
        };
        let only = |s: &Self, link: bool| match s.picked.as_slice() {
            [one]
                if !twin(one)
                    && (same_path(one, path) || alone(s, one) || link && s.linked(one, path)) =>
            {
                Some(one.clone())
            }
            _ => None,
        };
        if let Some(real) = only(self, false) {
            return Ok(real);
        }
        self.act(one, json!({"op":"click","ref":one.reference}))
            .await?;
        let start = tokio::time::Instant::now();
        loop {
            self.read(id, "", 1).await?;
            if let Some(real) = only(self, true) {
                return Ok(real);
            }
            let name = |one: &str| no_path(one).is_some_and(|(_, name)| same_path(name, last));
            let name = matches!(self.picked.as_slice(), [one] if name(one));
            ensure!(
                start.elapsed() < Duration::from_millis(if name { 0 } else { 2500 }),
                "Nothing was done: there is no {path} in Finder. Selected there now: {}.",
                match self.picked.as_slice() {
                    [] => "nothing".to_owned(),
                    all => all.join(", ").replace("//", "/"),
                }
            );
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }
    /// A folder like Dropbox can be a link: then its files have another path, with the same end. It
    /// is not the folder that was in this window before.
    #[cfg(target_os = "macos")]
    fn linked(&self, real: &str, path: &str) -> bool {
        // Not in a folder of the same name that is open in the list.
        let Some(((dir, name), (asked, last))) = split(real).zip(split(path)) else {
            return false;
        };
        bare(name) == bare(last)
            && self.folder.as_ref().is_some_and(|f| f.new)
            && self.went(dir, asked)
    }
    /// Asked for this folder, Finder went to `place`, which it says is another one with that name.
    #[cfg(target_os = "macos")]
    fn went(&self, place: &str, asked: &str) -> bool {
        // In columns the last one can be in the folder that is selected. An empty one says nothing.
        let there = self.folder.as_ref().map_or("", |f| f.place.as_str());
        let there = [there, &self.place.1][usize::from(there.is_empty())];
        same_end(place, asked)
            && same_path(place, there)
            && !self.before.as_deref().is_some_and(|b| same_path(b, place))
    }
    /// The copy that Finder made of this one, by its path. It is selected then, and nothing that
    /// comes into the folder at the same moment is.
    #[cfg(target_os = "macos")]
    async fn copied(&mut self, id: &str, from: &str, before: &[String]) -> Result<String> {
        let start = tokio::time::Instant::now();
        let (dir, was) = split(from).context("Path")?;
        let bare = plain(stem(was));
        loop {
            self.read(id, "", 1).await?;
            // While it makes the copy, it looks for a moment as if a name was asked for.
            if !self.renaming(id)
                && let [one] = self.picked.as_slice()
                && let Some((up, name)) = split(one)
                && same_path(up, dir)
                && plain(name).starts_with(&bare)
                && ![name, stem(name)]
                    .iter()
                    .any(|n| before.iter().any(|b| b == n))
                && self
                    .listed(id)
                    .iter()
                    .any(|c| same_path(&c.label, name) || same_path(&c.label, stem(name)))
            {
                return Ok(one.clone());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(30),
                "Finder has not finished this yet. Look at the folder again in a moment."
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    /// The zip file is there. Finder gives it the name of the file, and maybe a number.
    #[cfg(target_os = "macos")]
    async fn zipped(&mut self, id: &str, was: &str, before: &[String]) -> Result<()> {
        let start = tokio::time::Instant::now();
        let bare = plain(stem(was));
        loop {
            self.read(id, "", 1).await?;
            let new =
                |c: &Control| !before.contains(&c.label) && plain(&c.label).starts_with(&bare);
            if self.listed(id).iter().any(new) {
                return Ok(());
            }
            ensure!(
                start.elapsed() < Duration::from_secs(60),
                "Finder has not finished this yet. Look at the folder again in a moment."
            );
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
    /// The window of Finder's shows this folder now, or this file selected in its folder. `was`: what
    /// it showed before.
    #[cfg(target_os = "macos")]
    pub(super) fn arrived(&self, path: &str, was: &str) -> bool {
        let place = self.place.1.as_str();
        let last = split(path).map_or(path, |(_, name)| name);
        // The ending can be left away.
        let file = |p: &String| {
            same_path(p, path)
                || split(p)
                    .zip(split(path))
                    .is_some_and(|((a, x), (b, y))| same_path(a, b) && bare(stem(x)) == bare(y))
        };
        same_path(place, path)
            || matches!(self.picked.as_slice(), [one] if file(one))
            || self.on_it(path)
            // Nothing in an empty folder tells where it is. And a link has another path.
            || bare(&self.title) == bare(last) && (place.is_empty() || !same_path(place, was))
    }
    /// This file is selected in its folder. Finder does not always tell, and then the list still shows
    /// it.
    #[cfg(target_os = "macos")]
    fn on_it(&self, path: &str) -> bool {
        let near = |p: &str| {
            let Some(((place, name), (dir, file))) = no_path(p).zip(split(path)) else {
                return false;
            };
            let last = split(dir).map_or(dir, |(_, name)| name);
            same_path(name, file)
                && (same_path(place, dir) || place.is_empty() && bare(&self.title) == bare(last))
        };
        self.picked.iter().any(|p| same_path(p, path) || near(p))
            || self.picked.is_empty()
                && split(path).is_some_and(|(dir, name)| {
                    let on = |c: &Control| {
                        c.window == self.place.0 && self.is_file(c) && is_file(c, name)
                    };
                    same_path(&self.place.1, dir) && self.controls.iter().any(on)
                })
    }
    /// Where Finder went when there is no such place.
    pub(super) fn instead(&self) -> String {
        #[cfg(target_os = "macos")]
        if !self.place.1.is_empty() {
            return format!(" Finder shows {} now.", self.place.1);
        }
        String::new()
    }
    /// Two folders can have one name. When this window shows one with the name of the folder it goes
    /// to, and nothing in there tells where it is, the change could not be seen. So it goes to
    /// another place first.
    #[cfg(target_os = "macos")]
    pub(super) async fn step_out(&mut self, id: &str, title: &str, path: &str) -> Result<()> {
        let last = split(path).map_or(path, |(_, name)| name);
        if bare(title) != bare(last) {
            return Ok(());
        }
        self.read(id, "", 1).await?;
        if !self.place.1.is_empty() || bare(&self.title) != bare(last) {
            return Ok(());
        }
        self.go_to(id, "/").await?;
        let start = tokio::time::Instant::now();
        while bare(&self.title) == bare(last) {
            ensure!(
                start.elapsed() < Duration::from_secs(6),
                "Finder did not go to another folder. Nothing was done. Try again in a moment."
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
            self.read(id, "", 1).await?;
        }
        Ok(())
    }
    /// Finder shows this folder now. `again`: the window of the last chore will do, as `pick` proves
    /// what is in it.
    #[cfg(target_os = "macos")]
    async fn folder(&mut self, path: &str, again: bool) -> Result<String> {
        let had = self.folder.take();
        if let Some(f) = had.as_ref().filter(|f| again && same_path(&f.path, path))
            && self.read(&f.window, "", 1).await.is_ok()
            && self.arrived(path, &self.place.1)
        {
            let id = f.window.clone();
            self.on(&id);
            self.folder = Some(Folder {
                new: false,
                ..f.clone()
            });
            return Ok(id);
        }
        self.before = had.map(|f| f.path);
        if self.in_finder(path).await?.is_none() {
            bail!(
                "There is no folder {path} on this computer, so nothing was done.{} Check the path.",
                self.instead()
            );
        }
        let id = self.target("").await?;
        // A file is not opened but selected in its folder.
        ensure!(
            same_path(&self.place.1, path) || !self.on_it(path),
            "Nothing was done: {path} is not a folder."
        );
        self.folder = Some(Folder {
            window: id.clone(),
            path: path.to_owned(),
            place: self.place.1.clone(),
            new: true,
        });
        Ok(id)
    }
    /// `again`: the window of the last chore will do. When that does not prove which file this is,
    /// Finder goes to the folder once more, and all is looked at anew.
    #[cfg(target_os = "macos")]
    async fn do_chore(&mut self, plan: &Plan, again: bool) -> Result<Vec<String>> {
        let taken = |name: &str| {
            let new = plan.what == What::Folder && same_path(&plan.from, &plan.goal());
            let more = if new { NAMELESS } else { "" };
            format!("Nothing was done: there is a \"{name}\" in that folder already.{more}")
        };
        let labels = |all: Vec<Control>| all.into_iter().map(|c| c.label).collect::<Vec<_>>();
        let named = |s: &Self, id: &str, name: &str| {
            let all = s.listed(id);
            all.iter().any(|c| plain(&c.label) == plain(name))
        };
        let (dir, was) = split(&plan.from).context("Path")?;
        let (here, goal) = (plan.folder == dir, plan.goal());
        let id = match plan.what {
            What::Folder => self.folder(&plan.folder, false).await?,
            _ => self.folder(dir, again).await?,
        };
        let old = |s: &Self| again && s.folder.as_ref().is_some_and(|f| !f.new);
        let key = |k: &str| json!({"op":"press","windowId":id,"key":k});
        // A name box that is still open would take what is typed for another file.
        if self.renaming(&id) {
            self.engine(key("escape")).await?;
            self.read(&id, "", 1).await?;
        }
        if plan.what == What::Folder {
            self.in_list(&id, &plan.name).await?;
            ensure!(!named(self, &id, &plan.name), taken(&plan.name));
            self.read(&id, "", 1).await?;
            let before = labels(self.listed(&id));
            self.engine(key("cmd+shift+n")).await?;
            self.name_it(&id, Err(&before), &plan.name, false).await?;
            self.until(&id, &goal, true, None).await?;
            return Ok(labels(self.listed(&id)));
        }
        let one = self.in_list(&id, was).await?;
        // The person can have gone on in that window.
        if one.is_none() && old(self) {
            return Box::pin(self.do_chore(plan, false)).await;
        }
        let one = one.with_context(|| {
            let has = names(&labels(self.listed(&id)));
            format!("There is no \"{was}\" in {dir}, so nothing was done. In it now: {has}.")
        })?;
        if here && !matches!(plan.what, What::Delete | What::Zip) && plain(&plan.name) != plain(was)
        {
            self.in_list(&id, &plan.name).await?;
            ensure!(!named(self, &id, &plan.name), taken(&plan.name));
            // "Archive" for order.txt: a new name, or the folder that is there.
            let bare = stem(&plan.name);
            ensure!(
                bare == plan.name || bare == stem(was) || !named(self, &id, bare),
                "Nothing was done: there is a \"{bare}\" in that folder. If it is the folder this goes to, give to as {dir}{SEP}{bare}. If not, give the new name with its ending."
            );
        }
        // Looked for by name, the list is another one.
        let one = self.in_list(&id, was).await?.unwrap_or(one);
        let kind = |name: &str| ending(name).map(plain);
        let other = kind(&plan.name) != kind(was);
        let before = labels(self.listed(&id));
        let real = self.pick(&id, &one, &plan.from).await;
        if real.is_err() && old(self) {
            return Box::pin(self.do_chore(plan, false)).await;
        }
        let real = real?;
        // The person can go to another file in this window before the key is sent.
        let on = |id: &str, k: &str, file: &str| json!({"op":"press","windowId":id,"key":k,"picked":file});
        match plan.what {
            What::Zip => {
                let menu = json!({"control":one.label,"window":id,"button":"right"});
                Box::pin(self.run("click", &menu)).await?;
                // The preview of the file can come up next to it, and then the menu is read again.
                let mut round = 0;
                loop {
                    let mut items = self.controls.iter().filter(|c| c.window == id);
                    let item = items.find(|c| c.label.starts_with("Compress"));
                    let item =
                        item.context("Finder shows no Compress in the menu of this file.")?;
                    let item = json!({"control":item.label,"window":id});
                    match Box::pin(self.run("click", &item)).await {
                        Err(e) if round < 3 && e.to_string().starts_with(CHANGED) => round += 1,
                        Err(e) => return Err(e),
                        Ok(_) => break,
                    }
                }
                self.zipped(&id, was, &before).await?;
            }
            What::Rename => {
                self.engine(on(&id, "return", &real)).await?;
                self.name_it(&id, Ok(&plan.from), &plan.name, other).await?;
                self.until(&id, &goal, true, None).await?;
            }
            What::Delete => {
                let key = on(&id, "cmd+delete", &real);
                self.engine(key.clone()).await?;
                self.until(&id, &plan.from, false, Some(key)).await?;
            }
            What::Copy if here => {
                self.engine(on(&id, "cmd+d", &real)).await?;
                let from = match no_path(&real) {
                    Some(("", _)) => plan.from.clone(),
                    _ => real.replace("//", "/"),
                };
                let copy = self.copied(&id, &from, &before).await?;
                self.engine(on(&id, "return", &copy)).await?;
                self.name_it(&id, Ok(&copy), &plan.name, other).await?;
                self.until(&id, &goal, true, None).await?;
            }
            _ => {
                let mut copy = on(&id, "cmd+c", &real);
                copy["copies"] = json!(0);
                let copied = self.engine(copy).await?["copies"].take();
                let to = self.folder(&plan.folder, false).await?;
                for name in [was, &plan.name] {
                    self.in_list(&to, name).await?;
                    ensure!(!named(self, &to, name), taken(name));
                }
                let paste = match plan.what {
                    What::Copy => "cmd+v",
                    _ => "cmd+option+v",
                };
                let key = json!({"op":"press","windowId":to,"key":paste,"copies":copied});
                self.engine(key.clone()).await?;
                let there = format!("{}{SEP}{was}", plan.folder);
                self.until(&to, &there, true, Some(key)).await?;
                if plan.name != was {
                    let one = self.in_list(&to, was).await?.context("The file is gone.")?;
                    let real = self.pick(&to, &one, &there).await?;
                    self.engine(on(&to, "return", &real)).await?;
                    self.name_it(&to, Ok(&there), &plan.name, other).await?;
                    self.until(&to, &goal, true, None).await?;
                }
                return Ok(labels(self.listed(&to)));
            }
        }
        Ok(labels(self.listed(&id)))
    }
    /// Writes a name into the box that Finder opens, for this file, or for a new folder next to
    /// these. `other`: it gets another ending, which Finder does not select in the box, and asks
    /// about.
    #[cfg(target_os = "macos")]
    async fn name_it(
        &mut self,
        id: &str,
        now: std::result::Result<&str, &[String]>,
        name: &str,
        other: bool,
    ) -> Result<()> {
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
            if round % 4 != 0 {
                continue;
            }
            self.read(id, "", 1).await?;
            match now {
                Ok(now) => {
                    let (_, file) = split(now).context("Path")?;
                    if let Some(c) = self.in_list(id, file).await? {
                        let real = self.pick(id, &c, now).await?;
                        let mut again = press("key", "return");
                        again["picked"] = json!(real);
                        self.engine(again).await?;
                    }
                }
                Err(before) => {
                    let all = self.listed(id);
                    let same = all.iter().map(|c| &c.label).eq(before);
                    if same && round == 8 && self.missed().await? {
                        self.engine(press("key", "cmd+shift+n")).await?;
                    }
                }
            }
        }
        if !other {
            self.engine(press("key", "return")).await?;
            return Ok(());
        }
        self.engine(press("key", "cmd+a")).await?;
        self.engine(press("text", name)).await?;
        self.engine(press("key", "return")).await?;
        // The question about the ending can take a moment to come, and there is none for a folder.
        let start = tokio::time::Instant::now();
        while start.elapsed() < Duration::from_secs(4) {
            tokio::time::sleep(Duration::from_millis(250)).await;
            let wins = self.windows().await?;
            let Some(w) = wins.iter().find(finder_asks) else {
                self.read(id, "", 1).await?;
                if !self.renaming(id) {
                    break;
                }
                continue;
            };
            let question = string(&w["windowId"]).to_owned();
            // It is only just coming up, or it is the last one that is going away.
            if self.read(&question, "", 1).await.is_err() {
                continue;
            }
            // The one before this had such a button too.
            let yes = |c: &&Control| {
                c.window == question
                    && c.role == "button"
                    && (c.label.starts_with("Use .") || c.label == "Add")
            };
            let Some(yes) = self.controls.iter().find(yes).cloned() else {
                bail!("Finder asks something first. read_window \"{question}\" and answer it.");
            };
            self.act(&yes, json!({"op":"click","ref":yes.reference}))
                .await?;
            break;
        }
        self.on(id);
        Ok(())
    }
}
/// A question of Finder's. It does nothing else before that has an answer.
#[cfg(target_os = "macos")]
fn finder_asks(w: &&V) -> bool {
    w["app"] == "Finder" && w["title"] == "Finder" && w["accessible"] == true
}
/// The folder that the last chore was done in.
#[cfg(target_os = "macos")]
#[derive(Clone)]
pub(super) struct Folder {
    window: String,
    path: String,
    /// Where that is, as Finder says.
    place: String,
    /// Finder went there for this very chore.
    new: bool,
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
    pub fn there(path: &str) -> Result<String> {
        if Path::new(path).exists() {
            return Ok(path.to_owned());
        }
        let (dir, name) = split(path).context("Path")?;
        // guests for guests.txt. Neither for guests.txt.bak, nor for a folder.
        // A date at the end is no ending: "Invoice 2026.12.29" can be a PDF.
        let whole = name
            .rsplit_once('.')
            .is_none_or(|(_, end)| !end.is_empty() && end.chars().all(|c| c.is_ascii_digit()));
        let mut like = list(dir);
        like.retain(|n| {
            whole
                && ending(n).is_some()
                && stem(n).to_lowercase() == name.to_lowercase()
                && Path::new(dir).join(n).is_file()
        });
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
    /// The folders that this window of Explorer shows, one for each of its tabs. Explorer tells.
    #[cfg(windows)]
    pub fn folders(window: usize) -> Result<Vec<String>> {
        use ::windows::Win32::{
            System::{
                Com::{
                    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                    CoInitializeEx, CoUninitialize,
                },
                Variant::VARIANT,
            },
            UI::Shell::{IShellWindows, IWebBrowser2, PathCreateFromUrlW, ShellWindows},
        };
        use ::windows::core::{HSTRING, Interface, PWSTR, Result as Said};
        let ask = || -> Said<Vec<String>> {
            let mut found = vec![];
            unsafe {
                let all: IShellWindows =
                    CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
                for n in 0..all.Count()? {
                    // One can close meanwhile.
                    let one = || -> Said<Option<String>> {
                        let one: IWebBrowser2 = all.Item(&VARIANT::from(n))?.cast()?;
                        if one.HWND()?.0 as usize != window {
                            return Ok(None);
                        }
                        let (mut path, mut len) = ([0u16; 1024], 1024u32);
                        let url = HSTRING::from(one.LocationURL()?.to_string());
                        PathCreateFromUrlW(&url, PWSTR(path.as_mut_ptr()), &mut len, 0)?;
                        Ok(Some(String::from_utf16_lossy(&path[..len as usize])))
                    };
                    found.extend(one().ok().flatten().filter(|p| !p.is_empty()));
                }
            }
            Ok(found)
        };
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok()?;
        let found = ask();
        unsafe { CoUninitialize() };
        let mut found = found?;
        found.sort();
        found.dedup();
        Ok(found)
    }
    pub fn go(what: What, from: &str, goal: &str) -> Result<()> {
        if what == What::Folder {
            ensure!(
                !Path::new(goal).exists(),
                "Nothing was done: {goal} is there already.{}",
                if same_path(from, goal) { NAMELESS } else { "" }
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
            let (dir, name) = split(from).context("Path")?;
            goal = format!("{dir}{SEP}{}.zip", stem(name));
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
#[cfg(target_os = "macos")]
#[test]
fn a_file_without_a_path_is_told_apart() {
    assert_eq!(
        no_path("/a/Reports//budget.pdf"),
        Some(("/a/Reports", "budget.pdf"))
    );
    assert_eq!(no_path("//budget.pdf"), Some(("", "budget.pdf")));
    assert!(no_path("/a/Reports/budget.pdf").is_none() && no_path("?").is_none());
    // It is never taken for the path itself.
    assert!(!same_path(
        "/a/Reports//budget.pdf",
        "/a/Reports/budget.pdf"
    ));
    assert!(same_end(
        "/Users/a/Library/CloudStorage/Dropbox",
        "/Users/a/Dropbox"
    ));
    assert!(!same_end("/a/Reports/Old", "/a/Reports"));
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
    // A folder that is not there yet is no new name for a file.
    let none = |_: &str| Some(false);
    let made = plan("move", &p("/a/P/x.txt"), &p("/a/P/Archive"), none);
    assert_eq!(made.unwrap().goal(), p("/a/P/Archive/x.txt"));
    let own = p("/a/P/Old");
    let is_old = |s: &str| Some(s == own);
    let made = plan("copy", &own, &p("/a/P/Older"), is_old);
    assert_eq!(made.unwrap().goal(), p("/a/P/Older"));
    assert!(plan("copy", &own, &p("/a/p/old/In it"), is_old).is_err());
    assert!(same_path(&p("/a/P/"), &p("/A/p")) && !same_path(&p("/a/P"), &p("/b/P")));
    assert_eq!(plain("U\u{308}bung.txt"), plain("\u{dc}bung.txt"));
    assert_eq!((stem("a.txt.bak"), stem("Trip 2.5")), ("a.txt", "Trip 2.5"));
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

#[test]
fn a_path_means_this_file_and_no_other() {
    let p = |s: &str| match MAC {
        true => s.to_owned(),
        false => format!("C:{}", s.replace('/', "\\")),
    };
    assert!(same_path(&p("/a/P/List.txt"), &p("/a/p/list.txt")));
    // A Mac writes the time of a screenshot with a space of its own.
    assert!(same_path(
        &p("/a/P/2.01 PM.png"),
        &p("/a/P/2.01\u{202f}PM.png")
    ));
    assert!(!same_path(
        &p("/a/P/Report final.txt"),
        &p("/a/P/Report  final.txt")
    ));
    assert_eq!(full(&p("/a/./P/../Q/list.txt")), Some(p("/a/Q/list.txt")));
    assert_eq!(full(&p("/a/P//../list.txt")), Some(p("/a/list.txt")));
    // Said to be a folder, it is one, also with a dot in its name and not made yet.
    let to = |to: &str| plan("move", &p("/a/P/order.txt"), to, |_| None).unwrap();
    assert_eq!(
        to(&p("/a/P/Archive.v2/")).goal(),
        p("/a/P/Archive.v2/order.txt")
    );
    assert_eq!(to("Archive.v2/").goal(), p("/a/P/Archive.v2/order.txt"));
    assert_eq!(to(&p("/a/P/order.md")).goal(), p("/a/P/order.md"));
}

#[test]
fn a_file_that_was_named_is_not_the_one_in_the_window() {
    for (said, title) in [
        ("shopping.txt", "order.txt"),
        ("shopping.txt", "order.txt — Edited"),
        ("/a/P/shopping.txt", "*order.txt - Notepad"),
        ("shopping.txt", "my shopping.txt"),
        ("shopping.txt", "shopping.md"),
        ("shopping.txt", "Untitled"),
        ("shopping.txt", "shopping - old.txt - Notepad"),
        ("shopping.txt", "shopping - old - Notepad"),
        ("shopping.txt", "old - shopping.txt - Notepad"),
    ] {
        assert_eq!(other_file(said, title), Some("shopping.txt"), "{title}");
    }
    for (said, title) in [
        ("shopping.txt", "shopping.txt"),
        ("Shopping.txt", "shopping.txt — Edited"),
        ("/a/P/shopping.txt", "*shopping.txt - Notepad"),
        (
            "shopping.txt",
            if MAC {
                "shopping — Edited"
            } else {
                "*shopping - Notepad"
            },
        ),
        ("shopping.txt", "shopping"),
        ("shopping.txt", "C:\\My Papers\\shopping.txt - Notepad++"),
        ("shopping.txt", "● shopping.txt — Papers"),
        ("shopping.txt", "Papers — shopping.txt"),
        ("Trip - plan.txt", "Trip - plan.txt - Notepad"),
        ("text", "order.txt"),
        ("Total 2.5", "order.txt"),
    ] {
        assert_eq!(other_file(said, title), None, "{said} in {title}");
    }
}
