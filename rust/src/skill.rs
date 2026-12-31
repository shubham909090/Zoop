//! The page that teaches an agent to use Zoop, and its copy in the agent's own folder of skills.
use crate::*;
use sha2::{Digest, Sha256};
use std::path::Path;

pub const GUIDE: &str = include_str!("../../skills/zoop/SKILL.md");
/// Until 0.11.1 it was put there as "pairkite". These are the texts that came with those versions.
/// A copy with another text was changed by its owner.
const BEFORE: &str = "\
06f8e49d3f13f181 16aa6d1f1b8f1960 1720991fd1fa7047 1daa76ee803aa0f8 2964e3e9df0444a0 \
3545a60405737c13 4a85befb641b0091 529c49293538c243 708a9edb3d3679f8 721d71e559491964 \
8649becaa8f2779a 8696c279ebf13136 b447c9404937f7b1 bb8a0a0e004dbf4c c211a963bab3b76b \
e25951002c429272 eb55f1e5c46436eb f4c4c088872619e8 f91373298628b818 fa31b2b488272b8b \
fdfe4dddd487cdfe \
";
fn mark(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))[..16].to_owned()
}
/// What is put there: the page, and a line that tells later whether somebody changed it.
fn page(guide: &str) -> String {
    format!("{guide}<!-- zoop {} -->\n", mark(guide))
}
/// Nobody changed this text since Zoop put it there.
fn ours(text: &str) -> bool {
    let plain = mark(&text.replace('\r', ""));
    BEFORE.split_whitespace().any(|b| b == plain)
        || text
            .rfind("<!-- zoop ")
            .is_some_and(|at| text == page(&text[..at]))
}
/// The text of a skill, unless it is a link to a file that is kept elsewhere.
fn read(dir: &Path) -> Option<String> {
    let file = dir.join("SKILL.md");
    let plain = dir.symlink_metadata().ok()?.is_dir() && file.symlink_metadata().ok()?.is_file();
    plain.then(|| fs::read_to_string(file).ok()).flatten()
}
/// Puts the page into this folder of an agent. One of an earlier version goes, one that somebody
/// changed stays.
fn put(root: &Path, guide: &str) -> Result<PathBuf> {
    let [dir, old] = ["skills/zoop", "skills/pairkite"].map(|d| root.join(d));
    let (file, page) = (dir.join("SKILL.md"), page(guide));
    match read(&dir) {
        Some(is) if is == page => {}
        None if file.symlink_metadata().is_err() => write(&dir, &file, &page)?,
        Some(is) if ours(&is) => write(&dir, &file, &page)?,
        _ => bail!(
            "There is another skill at {}, and it stays as it is. Remove it first if you want the one of this version.",
            file.display()
        ),
    }
    drop_old(&old);
    Ok(file)
}
fn write(dir: &Path, file: &Path, page: &str) -> Result<()> {
    fs::create_dir_all(dir)?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut temp, page.as_bytes())?;
    temp.persist(file)?;
    Ok(())
}
/// The skill under the old name, when nobody changed it. Else an agent would have both.
fn drop_old(old: &Path) {
    if read(old).is_some_and(|t| ours(&t)) && fs::remove_file(old.join("SKILL.md")).is_ok() {
        let _ = fs::remove_dir(old);
    }
}
fn root(target: &str) -> Result<PathBuf> {
    let home = dirs::home_dir().context("No home directory")?;
    let root = match target {
        "agents" => home.join(".agents"),
        "codex" | "claude" => std::env::var_os(if target == "codex" {
            "CODEX_HOME"
        } else {
            "CLAUDE_CONFIG_DIR"
        })
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(format!(".{target}"))),
        _ => bail!("Use agents, codex or claude"),
    };
    ensure!(root.is_absolute());
    Ok(root)
}
/// `zoop skill install claude`
pub fn install(target: &str) -> Result<()> {
    println!("{}", put(&root(target)?, GUIDE)?.display());
    Ok(())
}
/// After an update: who installed the skill once has the one of this version, under its name of today.
/// Nothing is put where it was not.
#[allow(dead_code)] // The app does it, not its command line.
pub fn refresh() {
    for root in ["agents", "codex", "claude"].into_iter().flat_map(root) {
        renew(&root, GUIDE);
    }
}
fn renew(root: &Path, guide: &str) {
    let [dir, old] = ["skills/zoop", "skills/pairkite"].map(|d| root.join(d));
    let had = |d: &Path| read(d).is_some_and(|t| ours(&t));
    if had(&dir) || had(&old) && dir.symlink_metadata().is_err() {
        let _ = put(root, guide);
    } else if dir.join("SKILL.md").is_file() {
        // It came from somewhere else, as from skills.sh. One is enough.
        drop_old(&old);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(root: &Path, name: &str) -> Option<String> {
        fs::read_to_string(root.join("skills").join(name).join("SKILL.md")).ok()
    }
    fn lay(root: &Path, name: &str, text: &str) -> Result<()> {
        let dir = root.join("skills").join(name);
        fs::create_dir_all(&dir)?;
        Ok(fs::write(dir.join("SKILL.md"), text)?)
    }
    #[test]
    fn the_skill_has_its_name_and_stays_new() -> Result<()> {
        assert!(GUIDE.starts_with("---\nname: zoop\n"));
        let home = tempfile::tempdir()?;
        let root = home.path();
        // Nobody asked for it, so nothing comes.
        renew(root, GUIDE);
        assert!(!root.join("skills").exists());
        put(root, "one\n")?;
        put(root, "one\n")?;
        assert_eq!(at(root, "zoop"), Some(page("one\n")));
        // The next version brings its own, by itself or when asked.
        renew(root, "two\n");
        assert_eq!(at(root, "zoop"), Some(page("two\n")));
        put(root, "three\n")?;
        assert_eq!(at(root, "zoop"), Some(page("three\n")));
        // What somebody changed is theirs.
        lay(root, "zoop", &page("three\n").replace("three", "mine"))?;
        renew(root, "four\n");
        assert!(put(root, "four\n").is_err());
        assert!(at(root, "zoop").unwrap().starts_with("mine"));
        Ok(())
    }
    #[test]
    fn the_old_name_goes() -> Result<()> {
        let home = tempfile::tempdir()?;
        let root = home.path();
        // Word for word what 0.11.1 put there, by itself after an update and when asked.
        let old = include_str!("../tests/data/skill-0.11.1.md");
        for ask in [false, true] {
            lay(root, "pairkite", old)?;
            if ask {
                put(root, GUIDE)?;
            } else {
                renew(root, GUIDE);
            }
            assert_eq!(at(root, "zoop"), Some(page(GUIDE)));
            assert!(!root.join("skills/pairkite").exists());
            fs::remove_dir_all(root.join("skills"))?;
        }
        // With one from elsewhere there already, only the old one goes.
        lay(root, "zoop", "from a list")?;
        lay(root, "pairkite", old)?;
        renew(root, GUIDE);
        assert_eq!(at(root, "zoop").as_deref(), Some("from a list"));
        assert!(!root.join("skills/pairkite").exists());
        // One that its owner changed stays, and so does what else is in there.
        lay(root, "pairkite", "name: pairkite, and my own words")?;
        renew(root, GUIDE);
        assert!(at(root, "pairkite").is_some());
        Ok(())
    }
}
