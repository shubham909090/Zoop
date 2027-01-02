//! Five buttons named "Delete" look the same in a list. Each one here gets the text of the part
//! of the window that is its own, so an agent can tell them apart: `button "Delete"
//! row="Pay rent"`. The label says everything found in that part, so it cannot name another
//! row by mistake. Where the layout gives a button no part of its own, there is no label.
use crate::*;
use std::collections::HashSet;

const LONGEST: usize = 60;
/// A part with more texts than this is a section, not a row.
const TEXTS: usize = 12;

/// A file in a list. `hidden`: an icon out of view, as Finder takes no clicks on icons once a
/// program has scrolled them. `chosen`: Finder lets go only of what is chosen, and takes the
/// pointer for one that chooses more when it is anything else.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct File {
    pub hidden: bool,
    pub chosen: bool,
}
/// The files in a Mac file list (Finder, an Open or Save panel), whichever way it shows them.
/// A row says it can be "opened" but not that it can be selected, so a click that is not made
/// with the pointer opens the file. A sidebar has one column, and there opening is right.
pub fn files(tree: &V) -> HashMap<String, File> {
    fn all(n: &V, row: bool, out: &mut HashMap<String, File>) {
        let is = |s: &str| {
            let states = n["states"].as_array();
            states.is_some_and(|a| a.iter().any(|x| x == s))
        };
        // The files of an unfolded folder are rows of their own.
        let chosen = is("selected") || row && n["role"] != "treeitem";
        // The triangle that unfolds a folder is a button.
        if !matches!(string(&n["role"]), "disclosure" | "button" | "checkbox")
            && let Some(r) = n["ref_id"].as_str()
        {
            let hidden = n["role"] == "image" && is("offscreen");
            out.insert(r.into(), File { hidden, chosen });
        }
        for c in n["children"].as_array().into_iter().flatten() {
            all(c, chosen, out);
        }
    }
    // Icons are pictures in a list, in groups of their own when sorted by day.
    fn look(n: &V, list: bool, out: &mut HashMap<String, File>) {
        let inside = || n["children"].as_array().into_iter().flatten();
        let role = string(&n["role"]);
        let columns = || inside().filter(|c| c["role"] == "cell").count() > 1;
        if role == "browser" || list && role == "image" || role == "treeitem" && columns() {
            all(n, false, out);
        } else {
            inside().for_each(|c| look(c, list || role == "list", out));
        }
    }
    let mut out = HashMap::new();
    look(tree, false, &mut out);
    out
}

/// In columns, Finder shows all folders on the way to this one too, and each file as a text box in
/// a group. Only the last column is the folder, and its files are icons as in the other views.
#[cfg(any(target_os = "macos", test))]
pub fn columns(n: &mut V) {
    fn list(n: &V) -> bool {
        n["role"] == "list" || n["children"].as_array().is_some_and(|a| a.iter().any(list))
    }
    // The words on it. Its picture is there too, without any.
    fn said(n: &V) -> Option<String> {
        let mut kids = n["children"].as_array().into_iter().flatten();
        kids.find_map(|k| {
            let own = ["value", "name"].map(|w| string(&k[w]));
            let own = own.into_iter().find(|s| !s.is_empty());
            own.map(str::to_owned).or_else(|| said(k))
        })
    }
    fn files(n: &mut V) {
        let of_list = n["role"] == "list";
        for one in n["children"].as_array_mut().into_iter().flatten() {
            if !of_list || one["role"] != "group" {
                files(one);
                continue;
            }
            // The box for a new name is a window of its own meanwhile.
            match said(one) {
                Some(name) => one["name"] = json!(name),
                None => one["description"] = json!("(being renamed)"),
            }
            one["role"] = json!("image");
            one["children"] = json!([]);
            if let Some(states) = one["states"].as_array_mut() {
                states.retain(|s| s != "focused");
            }
        }
    }
    let browser = n["role"] == "browser";
    let Some(kids) = n["children"].as_array_mut() else {
        return;
    };
    if !browser {
        kids.iter_mut().for_each(columns);
    } else if let Some(last) = kids.iter().rposition(list) {
        // After it only what the selected file looks like.
        let mut last = kids.swap_remove(last);
        files(&mut last);
        *kids = vec![last];
    }
}
#[test]
fn columns_are_the_files_of_the_last_one() {
    let file = |name: &str| json!({"role":"group","ref_id":name,"states":["focused"],"children":[{"role":"image"},{"role":"textfield","value":name}]});
    let column =
        |files: Vec<V>| json!({"role":"scrollarea","children":[{"role":"list","children":files}]});
    let mut tree = json!({"role":"window","children":[{"role":"browser","children":[
        column(vec![file("Users"), file("tmp")]),
        column(vec![file("a.txt"), json!({"role":"group","ref_id":"new"})]),
        {"role":"scrollarea","children":[{"role":"statictext","name":"4 bytes"}]},
    ]}]});
    columns(&mut tree);
    let has = &tree["children"][0]["children"];
    assert_eq!(has.as_array().map(Vec::len), Some(1));
    let all = &has[0]["children"][0]["children"];
    assert_eq!(
        (&all[0]["role"], &all[0]["name"], &all[0]["states"]),
        (&json!("image"), &json!("a.txt"), &json!([]))
    );
    assert_eq!(all[1]["description"], "(being renamed)");
    assert!(files(&tree).contains_key("a.txt"));
    // An empty folder is not the one before it.
    let mut tree =
        json!({"role":"browser","children":[column(vec![file("Empty")]), column(vec![])]});
    columns(&mut tree);
    assert!(files(&tree).is_empty());
}

/// What is chosen in a list together with others of it, by ref. A drag takes all of them along.
pub fn chosen_together(tree: &V) -> HashSet<String> {
    fn look<'a>(n: &'a V, list: usize, lists: &mut usize, out: &mut Vec<(usize, &'a str)>) {
        let role = string(&n["role"]);
        let list = match role {
            "list" | "listbox" | "table" | "grid" | "datagrid" | "outline" | "tree" => {
                *lists += 1;
                *lists
            }
            _ => list,
        };
        let states = n["states"].as_array();
        let item = !matches!(role, "tab" | "radiobutton" | "button" | "menuitem" | "cell");
        if list > 0
            && item
            && states.is_some_and(|a| a.iter().any(|s| s == "selected"))
            && let Some(r) = n["ref_id"].as_str()
        {
            out.push((list, r));
        }
        for c in n["children"].as_array().into_iter().flatten() {
            look(c, list, lists, out);
        }
    }
    let mut all = vec![];
    look(tree, 0, &mut 0, &mut all);
    let several = |list: usize| all.iter().filter(|(l, _)| *l == list).count() > 1;
    let own = all.iter().filter(|(list, _)| several(*list));
    own.map(|(_, r)| (*r).to_owned()).collect()
}

fn all_in<'a>(n: &'a V, out: &mut Vec<&'a V>) {
    for c in n["children"].as_array().into_iter().flatten() {
        out.push(c);
        all_in(c, out);
    }
}
/// Those in an item of a list that do something of their own.
fn is_own(n: &V) -> bool {
    let role = string(&n["role"]);
    n["ref_id"].is_string() && !matches!(role, "option" | "cell" | "row" | "group" | "statictext")
}
fn says(n: &V) -> String {
    let words = |k: &str| string(&n[k]).split_whitespace().collect::<Vec<_>>();
    let own = ["name", "value"].map(|k| words(k).join(" "));
    own.into_iter().find(|s| !s.is_empty()).unwrap_or_default()
}
pub fn has(n: &V, all: &str, what: &str) -> bool {
    let all = n[all].as_array();
    all.is_some_and(|a| a.iter().any(|a| a == what))
}
/// A box that is typed in, and its list is open.
fn typed_open(n: &V) -> bool {
    matches!(string(&n["role"]), "combobox" | "textfield")
        && has(n, "states", "expanded")
        && has(n, "available_actions", "TypeText")
}
/// The items of such a list, by ref. On a Mac they are words that can be clicked, and nothing says
/// that they belong to the box. Such words elsewhere in the page take a real click just as well.
pub fn under_box(tree: &V) -> HashSet<String> {
    let mut all = vec![];
    all_in(tree, &mut all);
    if !all.iter().any(|n| typed_open(n)) {
        return HashSet::new();
    }
    let item = |n: &&V| {
        matches!(string(&n["role"]), "statictext" | "option")
            && has(n, "available_actions", "Click")
    };
    let refs = all.into_iter().filter(item);
    refs.filter_map(|n| n["ref_id"].as_str().map(str::to_owned))
        .collect()
}
/// An item of a list, a row and a cell, by ref. Windows knows no press for these: it moves the
/// real mouse to the middle of them and clicks twice, also when another window is over it. With
/// the link or button in it that says the same, when there is one.
///
/// A page of Chrome's kind has a press for most of them, and that is one click. A press of its own
/// is the first thing the desktop tells of a control. Only an item of a tree that is selected
/// already has none. And it takes the keyboard to what can have it, before the click. Many lists
/// under a box that is typed in close as soon as the keyboard leaves that, and nothing is clicked.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn pressed_twice(tree: &V, page: bool) -> HashMap<String, Option<String>> {
    let mut all = vec![];
    all_in(tree, &mut all);
    let typed_in = page && all.iter().any(|n| typed_open(n));
    let mut out = HashMap::new();
    for n in all {
        let does = |what: &str| has(n, "available_actions", what);
        let once = page && n["available_actions"][0] == "Click";
        let closes = typed_in && n["role"] == "option" && does("SetFocus");
        let twice = match string(&n["role"]) {
            "option" => closes || !does("Select"),
            "cell" | "row" => true,
            "treeitem" => page && !once && has(n, "states", "selected"),
            _ => false,
        };
        let Some(r) = n["ref_id"].as_str().filter(|_| twice && does("Click")) else {
            continue;
        };
        let (mut inside, name) = (vec![], says(n));
        all_in(n, &mut inside);
        let mut own = inside.iter().filter(|c| is_own(c));
        let same = match (own.next(), own.next()) {
            (Some(one), None) if !name.is_empty() && says(one) == name => {
                one["ref_id"].as_str().map(str::to_owned)
            }
            _ => None,
        };
        if once && same.is_none() && !closes {
            continue;
        }
        out.insert(r.to_owned(), same);
    }
    out
}
/// The text field in a combo box, by the ref of the box. Text that is written to the box itself is
/// shown and not used: a Save dialog of Windows then saves under the name it had before.
pub fn field_inside(tree: &V) -> HashMap<String, String> {
    let mut all = vec![];
    all_in(tree, &mut all);
    let mut out = HashMap::new();
    for n in all.into_iter().filter(|n| n["role"] == "combobox") {
        let mut inside = vec![];
        all_in(n, &mut inside);
        let mut fields = inside.iter().filter(|c| c["role"] == "textfield");
        if let (Some(one), None, Some(r)) = (fields.next(), fields.next(), n["ref_id"].as_str())
            && let Some(field) = one["ref_id"].as_str()
        {
            out.insert(r.to_owned(), field.to_owned());
        }
    }
    out
}
/// A control is of the kind that was asked for: "button" is a menu button too, and "tab" no table.
pub fn role_fits(role: &str, asked: &str) -> bool {
    let role = role.to_lowercase();
    match asked {
        "tab" => role == "tab",
        part => role.contains(part),
    }
}
#[test]
fn a_tab_is_no_table() {
    assert!(role_fits("tab", "tab") && !role_fits("table", "tab") && !role_fits("tablist", "tab"));
    assert!(role_fits("menubutton", "button") && role_fits("Button", "button"));
    assert!(role_fits("link", ""));
}
/// What a dropdown or a box shows: what is in it, else what it is called.
#[cfg(target_os = "macos")]
pub fn shows(n: &V) -> String {
    let words = ["value", "name"].map(|k| string(&n[k]).trim().to_owned());
    words
        .into_iter()
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}
/// The options of a dropdown that the system draws are in it, and one that is closed has its choice.
#[cfg(target_os = "macos")]
pub fn has_options(tree: &V) -> bool {
    let mut all = vec![];
    all_in(tree, &mut all);
    all.iter()
        .any(|n| matches!(string(&n["role"]), "menuitem" | "option"))
}
/// These items are from a page. Those of the system have a name, and no value next to it.
#[cfg(target_os = "macos")]
pub fn drawn_items(tree: &V) -> bool {
    let mut all = vec![];
    all_in(tree, &mut all);
    all.iter().any(|n| {
        matches!(string(&n["role"]), "menuitem" | "option")
            && matches!(string(&n["value"]), "0" | "1")
            && n["name"] != n["value"]
    })
}
#[cfg(target_os = "macos")]
#[test]
fn an_item_with_a_value_is_from_a_page() {
    let menu = |name: &str, value: V| json!({"role":"menu","children":[{"role":"menuitem","name":name,"value":value}]});
    assert!(drawn_items(&menu("Editor", json!("0"))) && drawn_items(&menu("", json!("1"))));
    assert!(!drawn_items(&menu("1", V::Null)) && !drawn_items(&menu("1", json!("1"))));
}
/// It can be typed in. A button that opens a list only says that it has a value.
#[cfg(target_os = "macos")]
pub fn takes_text(n: &V) -> bool {
    has(n, "available_actions", "TypeText") && !has(n, "states", "readonly")
}
/// A dropdown, or a button that opens a menu, to be found again without reading the page.
#[derive(Clone, Debug, PartialEq)]
#[cfg(any(windows, test))]
pub struct Dropdown {
    /// A box with a choice in it, and not a button.
    pub boxed: bool,
    /// The name it has in the page's own code, and the one that people see.
    pub id: String,
    pub name: String,
    /// How many like it come before it, and how many there are.
    pub place: usize,
    pub of: usize,
    /// Where it is on the screen now: left, top, width, height. Of several alike, this one is meant,
    /// also when the rows of a table have changed their places since.
    pub bounds: Option<[f64; 4]>,
}
#[cfg(any(windows, test))]
pub fn dropdowns(tree: &V) -> HashMap<String, Dropdown> {
    let mut all = vec![];
    all_in(tree, &mut all);
    let mut like: HashMap<(bool, String, String), Vec<&str>> = HashMap::new();
    for n in all {
        let opens = n["available_actions"]
            .as_array()
            .is_some_and(|a| a.iter().any(|a| a == "Expand"));
        let (role, Some(at)) = (role(n), n["ref_id"].as_str()) else {
            continue;
        };
        if role != "combobox" && !(opens && role.ends_with("button")) {
            continue;
        }
        let id = string(&n["native_id"]["value"]).to_owned();
        let name = string(&n["name"]).split_whitespace();
        let name = name.collect::<Vec<_>>().join(" ");
        let kind = (role == "combobox", id, name);
        like.entry(kind).or_default().push(at);
    }
    let mut out = HashMap::new();
    for ((boxed, id, name), all) in like {
        for (place, at) in all.iter().enumerate() {
            let one = Dropdown {
                boxed,
                id: id.clone(),
                name: name.clone(),
                place,
                of: all.len(),
                bounds: None,
            };
            out.insert((*at).to_owned(), one);
        }
    }
    out
}
#[test]
fn a_dropdown_is_found_again() {
    let one = |role: &str, name: &str, id: &str, at: &str| json!({"role":role,"name":name,"ref_id":at,"available_actions":["Expand","Click"],"native_id":{"kind":"automation_id","value":id}});
    let mut plain = one("button", "Save", "", "@e5");
    plain["available_actions"] = json!(["Click"]);
    let tree = json!({"children":[one("combobox","Age","age","@e1"),{"children":[one("combobox","Age","","@e2"),one("combobox"," Age ","","@e3")]},one("menubutton","Role:\u{a0}Viewer","r","@e4"),plain]});
    let all = dropdowns(&tree);
    assert_eq!(all.len(), 4);
    let at = |r: &str| (all[r].place, all[r].of);
    assert_eq!([at("@e1"), at("@e2"), at("@e3")], [(0, 1), (0, 2), (1, 2)]);
    assert!(all["@e1"].boxed && all["@e1"].id == "age" && !all["@e4"].boxed);
    assert_eq!(all["@e4"].name, "Role: Viewer");
}
/// Something that came up in a page: what it says, its ref, and whether it is in a menu. A menu
/// does things, and what it hangs on goes on saying the same.
#[derive(Clone, Debug, PartialEq)]
pub struct Came {
    pub says: String,
    pub at: String,
    pub menu: bool,
}
/// What can be chosen in the list that came up: what is in a list that was not there before. The
/// same words can stand in the page as well, so a list counts as a whole. Where the page calls
/// nothing a list, only what says something that nothing said before.
#[cfg(any(target_os = "macos", test))]
pub fn came(before: &V, now: &V) -> Vec<Came> {
    fn kind(n: &V) -> (String, String) {
        (role(n), says(n))
    }
    fn is_list(n: &V) -> bool {
        matches!(
            role(n).as_str(),
            "list" | "listbox" | "menu" | "tree" | "outline"
        )
    }
    fn go(n: &V, old: &HashSet<(String, String)>, within: &str, out: &mut Vec<Came>) {
        for c in n["children"].as_array().into_iter().flatten() {
            let (what, words) = kind(c);
            let mut inner = within;
            if let Some(at) = c["ref_id"].as_str().filter(|_| !words.is_empty())
                // The words of a button are not one more.
                && within != words
                && !is_list(c)
                && !matches!(what.as_str(), "webarea" | "group")
                && !old.contains(&(what.clone(), words.clone()))
            {
                let menu = what.starts_with("menuitem");
                out.push(Came {
                    says: words.clone(),
                    at: at.to_owned(),
                    menu,
                });
                inner = &words;
            }
            go(c, old, inner, out);
        }
    }
    let kinds = |n: &V| -> HashSet<_> {
        let mut all = vec![];
        all_in(n, &mut all);
        all.into_iter().map(kind).collect()
    };
    let lists = |tree| -> Vec<(&V, HashSet<(String, String)>)> {
        let mut all = vec![];
        all_in(tree, &mut all);
        let all = all.into_iter().filter(|n| is_list(n));
        all.map(|n| (n, kinds(n))).collect()
    };
    let mut old = lists(before);
    let mut out = vec![];
    // What a page opens comes after the rest of it, so of two alike the first is the old one.
    let mut new = lists(now);
    new.retain(|(n, has)| {
        let same = old
            .iter()
            .position(|(o, had)| kind(o) == kind(n) && had == has);
        same.map(|i| old.remove(i)).is_none()
    });
    for (n, has) in &new {
        // One that was there and has more in it now: only that.
        let was = old.iter().find(|(o, had)| {
            kind(o) == kind(n) && had.intersection(has).count() * 2 > had.len().max(1)
        });
        let empty = HashSet::new();
        go(n, was.map_or(&empty, |(_, had)| had), "", &mut out);
    }
    if out.is_empty() {
        go(now, &kinds(before), "", &mut out);
    }
    // A list in a list was looked at twice.
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.at.clone()));
    out
}
/// All that is in a text box.
pub fn box_text(tree: &V) -> String {
    let own = string(&tree["value"]);
    if !own.trim().is_empty() {
        return own.to_owned();
    }
    let mut all = vec![];
    all_in(tree, &mut all);
    let texts = all.iter().filter(|n| role(n) == "statictext");
    texts.map(|n| says(n)).collect::<Vec<_>>().join("\n")
}
/// The first line of a text, or the first words of one that is long, and the rest.
pub fn first_words(text: &str) -> Option<(&str, &str)> {
    let line = text.find('\n').unwrap_or(text.len());
    let most = text.char_indices().nth(80).map_or(text.len(), |(at, _)| at);
    let at = match line <= most {
        true => line,
        // In the middle of a word it could be completed.
        false => text[..most].rfind(' ').map_or(most, |at| at + 1),
    };
    (!text[..at].trim().is_empty()).then(|| text.split_at(at))
}
/// Where the text of a box is not what was asked for: some words of both from there on. Spaces and
/// lines count for nothing, and neither do the signs that an editor makes of others.
pub fn differs(asked: &str, has: &str) -> Option<(String, String)> {
    // A list does not tell its numbers, and a text that only looks like one does.
    apart(asked, has, true).and_then(|_| apart(asked, has, false))
}
fn apart(asked: &str, has: &str, lists: bool) -> Option<(String, String)> {
    let plain = |text: &str| {
        static MARK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?m)^[ \t\u{a0}]*\d{1,3}[.)][ \t\u{a0}]+").unwrap()
        });
        let marks: Vec<_> = MARK
            .find_iter(text)
            .filter(|_| lists)
            .map(|m| m.range())
            .collect();
        let mut out: Vec<(char, usize)> = vec![];
        for (at, c) in text.char_indices() {
            if marks.iter().any(|m| m.contains(&at)) {
                continue;
            }
            let minus = matches!(c, '-' | '−')
                && text[at + c.len_utf8()..].starts_with(|n: char| n.is_ascii_digit())
                && !text[..at].ends_with(|b: char| b.is_alphanumeric());
            if minus {
                out.push(('-', at));
                continue;
            }
            let c = match c {
                '‘' | '’' | '‚' | '‛' | '′' => '\'',
                '“' | '”' | '„' | '«' | '»' | '″' => '"',
                '…' => '.',
                '-' | '–' | '—' | '−' | '‑' | '*' | '•' | '◦' | '▪' => continue,
                '\u{fffc}' | '\u{200b}'..='\u{200f}' | '\u{feff}' => continue,
                c if c.is_whitespace() || c.is_control() => continue,
                c => c,
            };
            // Three dots become one sign.
            if c == '.' && out.last().is_some_and(|(l, _)| *l == c) {
                continue;
            }
            out.push((c, at));
        }
        out
    };
    let (a, b) = (plain(asked), plain(has));
    let same = a.iter().zip(&b).take_while(|(a, b)| a.0 == b.0).count();
    // The engine tells 64 KiB of a box.
    if same == a.len() && same == b.len() || same == b.len() && has.len() > 60_000 {
        return None;
    }
    let from = |text: &str, all: &[(char, usize)]| {
        let at = all.get(same.saturating_sub(12)).map_or(text.len(), |c| c.1);
        let words: String = text[at..].chars().take(60).collect();
        words.replace('\n', "⏎")
    };
    Some((from(asked, &a), from(has, &b)))
}
#[test]
fn a_box_holds_what_was_asked_for() {
    let asked = "Hello,\n\nThank you - it's \"fine\"...\n\n1. About me\n- a list\nBye";
    for same in [
        asked,
        "Hello,\nThank you – it’s “fine”…\nAbout me\na list\nBye\n",
        "Hello,\u{a0} Thank you -- it's \"fine\"...\n1. About me\n• a list\n\u{200b}Bye",
        // An editor can tell a line in pieces.
        "Hello,\nThank you\n - it's \"fine\"...\n1. About me\na list\nBye",
    ] {
        assert_eq!(differs(asked, same), None, "{same}");
    }
    // The comma of the first line went to the end.
    let moved = "\nHello\n\nThank you - it's \"fine\"...\n\n1. About me\n- a list\nBye,";
    let (a, b) = differs(asked, moved).unwrap();
    assert!(
        a.starts_with("Hello,") && b.starts_with("Hello⏎"),
        "{a} {b}"
    );
    assert!(differs("Hello", "Hell").is_some() && differs("Hello", "Hello there").is_some());
    assert!(differs("It was -500 today", "It was 500 today").is_some());
    let long = "word ".repeat(400);
    assert!(differs(&long, &long[..1500]).is_some());
    assert_eq!(first_words(asked).unwrap().0, "Hello,");
    assert_eq!(first_words("\nHello"), None);
    let (first, rest) = {
        let long = "word ".repeat(40);
        let (a, b) = first_words(&long).unwrap();
        (a.to_owned(), b.to_owned())
    };
    assert!(first.len() == 80 && first.len() + rest.len() == 200);
}
/// The one of these that is meant: the same words, or the only one that begins with them. Err: the
/// same words are there more than once.
pub fn one_option(has: &[Came], option: &str) -> Result<Option<Came>, Vec<String>> {
    let low = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let want = low(option);
    let same: [&dyn Fn(&str) -> bool; 3] = [&|s| s == option, &|s| low(s) == want, &|s| {
        let rest = low(s);
        let rest = rest.strip_prefix(&want);
        // "1" is not meant for "1.5".
        let number = want.ends_with(|c: char| c.is_ascii_digit());
        let goes_on = |r: &str| {
            let mut next = r.chars();
            number
                && next.next().is_some_and(|c| ".,:/-".contains(c))
                && next.next().is_some_and(|c| c.is_ascii_digit())
        };
        rest.is_some_and(|r| r.starts_with(|c: char| !c.is_alphanumeric()) && !goes_on(r))
    }];
    for (i, same) in same.iter().enumerate() {
        let fits: Vec<_> = has.iter().filter(|c| same(&c.says)).collect();
        match fits.as_slice() {
            [] => {}
            [one] => return Ok(Some((*one).clone())),
            // Several that only begin like it: the one that asks can say more.
            _ if i == 2 => return Ok(None),
            several => return Err(several.iter().map(|c| c.says.clone()).collect()),
        }
    }
    Ok(None)
}
/// It shows this choice. Some say more than the choice: "Role: Editor".
pub fn like(says: &str, name: &str) -> bool {
    let low = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let (says, name) = (low(says), low(name));
    !name.is_empty() && says.contains(&name)
}
/// The middle of these words on the screen, when they came up in the page just now. None when it is
/// not sure which of several are the new ones: the same words can be on a button of the page.
///
/// Some lists are there twice: to be seen, which says nothing of a list, and without a size for
/// those who cannot see it.
#[cfg(any(target_os = "macos", test))]
pub fn words_that_came(before: &V, now: &V, name: &str) -> Option<(i64, i64)> {
    let place = |n: &V| match ["x", "y", "width", "height"].map(|k| n["bounds"][k].as_f64()) {
        [Some(x), Some(y), Some(w), Some(h)] if w >= 2. && h >= 2. => {
            Some(((x + w / 2.) as i64, (y + h / 2.) as i64))
        }
        _ => None,
    };
    let words = |tree| -> Vec<(i64, i64)> {
        let mut all = vec![];
        all_in(tree, &mut all);
        all.retain(|n| n["role"] == "statictext" && says(n) == name);
        all.into_iter().filter_map(place).collect()
    };
    let (all, old) = (words(now), words(before));
    let new: Vec<_> = all.iter().filter(|at| !old.contains(at)).collect();
    (all.len() > old.len() && new.len() == all.len() - old.len()).then(|| *new[new.len() - 1])
}
#[test]
fn words_of_a_list_that_is_there_twice() {
    let text = |name: &str, y: i64, size: i64| json!({"role":"statictext","name":name,"bounds":{"x":10,"y":y,"width":size * 5,"height":size}});
    let page = |all: Vec<V>| json!({"role":"webarea","children":all});
    let before = page(vec![text("Ocean", 10, 20), text("Purple", 0, 0)]);
    let now = page(vec![
        text("Ocean", 10, 20),
        text("Purple", 0, 0),
        text("Ocean", 40, 20),
        text("Purple", 70, 20),
    ]);
    let place = |name: &str| words_that_came(&before, &now, name);
    assert_eq!(place("Purple"), Some((60, 80)));
    assert_eq!(place("Ocean"), Some((60, 50)));
    assert_eq!(place("Red"), None);
    assert_eq!(words_that_came(&before, &before, "Ocean"), None);
    // The list came up before a button that says the same. That one has moved, or it has not.
    let now = |y| page(vec![text("Ocean", 5, 20), text("Ocean", y, 20)]);
    assert_eq!(words_that_came(&before, &now(10), "Ocean"), Some((60, 15)));
    assert_eq!(words_that_came(&before, &now(50), "Ocean"), None);
}
/// How often a page has exactly these words.
#[cfg(target_os = "macos")]
pub fn told(tree: &V, name: &str) -> usize {
    let mut all = vec![];
    all_in(tree, &mut all);
    all.iter().filter(|n| says(n) == name).count()
}
/// How many boxes and buttons of a page say this.
#[cfg(target_os = "macos")]
pub fn dropdown_says(tree: &V, name: &str) -> usize {
    let mut all = vec![];
    all_in(tree, &mut all);
    let of = |n: &&&V| {
        matches!(
            role(n).as_str(),
            "combobox" | "button" | "menubutton" | "textfield"
        ) && like(&shows(n), name)
    };
    all.iter().filter(of).count()
}
#[test]
fn the_list_that_a_page_draws() {
    let node = |role: &str, name: &str, at: &str, children: Vec<V>| {
        let at = match at {
            "" => V::Null,
            at => json!(at),
        };
        json!({"role":role,"name":name,"ref_id":at,"children":children})
    };
    let page = |more: Vec<V>| {
        let mut all = vec![
            node("combobox", "Expiration", "@1", vec![]),
            node("button", "90 Days", "@2", vec![]),
        ];
        all.extend(more);
        node("webarea", "Tokens", "", all)
    };
    let list = node(
        "list",
        "",
        "@3",
        vec![
            node("statictext", "30 Days", "@4", vec![]),
            node(
                "button",
                "90 Days",
                "@5",
                vec![node("statictext", "90 Days", "@6", vec![])],
            ),
            node("statictext", "90 Days or more", "@7", vec![]),
        ],
    );
    let has = came(&page(vec![]), &page(vec![list]));
    // The button that was there before is none of them, and the words of one are not another one.
    let at: Vec<_> = has.iter().map(|c| c.at.as_str()).collect();
    assert_eq!(at, ["@4", "@5", "@7"]);
    assert_eq!(one_option(&has, "90 days").unwrap().unwrap().at, "@5");
    assert_eq!(one_option(&has, "45 Days"), Ok(None));
    // The page has all of these words too, and says so in front of the list.
    let text = |at: &str| node("statictext", "30 Days", at, vec![]);
    let list = || {
        node(
            "list",
            "",
            "@3",
            vec![text("@4"), node("statictext", "7 Days", "@5", vec![])],
        )
    };
    let has = came(&page(vec![text("@8")]), &page(vec![list(), text("@8")]));
    assert_eq!(one_option(&has, "30 Days").unwrap().unwrap().at, "@4");
    assert_eq!(has.len(), 2);
    // No list: a button that was there before is never the one, wherever the new one stands.
    let delete = |at: &str| node("button", "Delete", at, vec![]);
    let has = came(
        &page(vec![delete("@9")]),
        &page(vec![delete("@4"), text("@5"), delete("@9")]),
    );
    assert_eq!(
        has,
        [Came {
            says: "30 Days".into(),
            at: "@5".into(),
            menu: false
        }]
    );
    // A list of the page that only got longer has one new thing in it.
    let longer = |more: Vec<V>| {
        let mut all = vec![
            node("statictext", "Ana", "@10", vec![]),
            node("statictext", "Ben", "@11", vec![]),
        ];
        all.extend(more);
        page(vec![node("list", "Chats", "@12", all)])
    };
    let has = came(
        &longer(vec![]),
        &longer(vec![node("statictext", "Cleo", "@13", vec![])]),
    );
    assert_eq!(
        has.iter().map(|c| c.at.as_str()).collect::<Vec<_>>(),
        ["@13"]
    );
    let of = |says: &str, at: &str| Came {
        says: says.into(),
        at: at.into(),
        menu: false,
    };
    let cities = [
        of("Pune, Maharashtra, India", "@1"),
        of("Mumbai, India", "@2"),
    ];
    assert_eq!(one_option(&cities, "Pune").unwrap().unwrap().at, "@1");
    // Not a longer word, and not one of two.
    assert_eq!(one_option(&[of("Puneet", "@1")], "Pune"), Ok(None));
    let two = [of("Pune, India", "@1"), of("Pune (City)", "@2")];
    assert_eq!(one_option(&two, "Pune"), Ok(None));
    assert!(one_option(&[of("Yes", "@1"), of("Yes", "@2")], "Yes").is_err());
    // Another number is another choice.
    assert_eq!(one_option(&[of("1.5 GB", "@1")], "1"), Ok(None));
    assert_eq!(one_option(&[of("2026-01", "@1")], "2026"), Ok(None));
    assert!(
        one_option(&[of("1 GB", "@1"), of("1.5 GB", "@2")], "1")
            .unwrap()
            .is_some()
    );
    assert!(like("Role: Editor", "editor") && !like("180 Days", "90 Days"));
}
/// There is something in it that is a part of its own.
pub fn has_parts(tree: &V) -> bool {
    let inside = tree["children"].as_array();
    inside.is_some_and(|all| !all.is_empty())
}
/// The text boxes of a page that it draws itself, as for posts and mails: text that is put into one
/// directly is seen on the screen, but the page does not hear of it and leaves it out. A plain box
/// has nothing inside it. False for an empty one, which only shows what it is once it has text.
pub fn drawn_boxes(tree: &V) -> HashMap<String, bool> {
    fn go(n: &V, page: bool, out: &mut HashMap<String, bool>) {
        let kind = role(n);
        let page = page || matches!(kind.as_str(), "webarea" | "document");
        let inside = n["children"].as_array().map_or(&[][..], Vec::as_slice);
        if page
            && (kind.contains("textfield") || kind == "textarea")
            && let Some(r) = n["ref_id"].as_str()
        {
            let value = string(&n["value"]);
            if !inside.is_empty() || value == "\n" {
                out.insert(r.to_owned(), true);
            } else if value.is_empty() {
                out.insert(r.to_owned(), false);
            }
        }
        inside.iter().for_each(|c| go(c, page, out));
    }
    let mut out = HashMap::new();
    go(tree, false, &mut out);
    out
}
/// Where to click on such an item: the first words in it that are not on a button or link of
/// their own, and the middle of them on the screen. Without a place: it is out of view.
pub fn words_in(item: &V) -> Option<(String, Option<(i64, i64)>)> {
    fn texts<'a>(n: &'a V, out: &mut Vec<&'a V>) {
        let all = n["children"].as_array().into_iter().flatten();
        for c in all.filter(|c| !is_own(c)) {
            if c["role"] == "statictext" && !says(c).is_empty() {
                out.push(c);
            } else {
                texts(c, out);
            }
        }
    }
    let (mut all, name) = (vec![], says(item).to_lowercase());
    texts(item, &mut all);
    let word = |t: &&&V| says(t).contains(char::is_alphanumeric);
    // A cell of a row can do something else than the row. So the words that the row is named by.
    // The longest of them: "Invoice 17", not "Delete".
    let size = |t: &&&V| says(t).chars().count();
    let own = all.iter().rev();
    let own = own.filter(|t| name.contains(&says(t).to_lowercase()));
    let own = own.filter(|t| word(t) && size(t) <= 60).max_by_key(size);
    let any = all.iter().find(word);
    let any = any.filter(|_| name.is_empty() || item["role"] != "row");
    let bounds =
        |n: &V| ["x", "y", "width", "height"].map(|k| n["bounds"][k].as_f64().unwrap_or(0.));
    // An item of a list can have a star or a pin at its edge, and is the item beside that.
    let beside = |c: &V| {
        let ([x, y, wide, high], [left, top, w, h]) = (bounds(item), bounds(c));
        let (x, y) = (x + wide / 2., y + high / 2.);
        w > 0. && !((left..=left + w).contains(&x) && (top..=top + h).contains(&y))
    };
    let free = match item["children"].as_array() {
        Some(all) if item["role"] == "option" => all.iter().all(beside),
        all => all.is_none_or(Vec::is_empty),
    };
    let itself = (free && !name.is_empty()).then_some(item);
    let words = own.or(any).copied().or(itself)?;
    let [x, y, wide, high] = bounds(words);
    // What is outside gets a place at the edge, with no size.
    let place = (
        (x + wide / 2.).round() as i64,
        (y + high / 2.).round() as i64,
    );
    Some((says(words), (wide >= 3. && high >= 3.).then_some(place)))
}

/// How to find a control in a panel again, without its place on the screen.
#[derive(Clone, Default)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub struct InSheet {
    pub role: String,
    pub ident: String,
    pub name: String,
}
/// The controls in the panels that hang on a window, by ref.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn in_sheets(tree: &V) -> HashMap<String, InSheet> {
    fn look(n: &V, inside: bool, out: &mut HashMap<String, InSheet>) {
        let inside = inside || n["role"] == "sheet";
        if inside && let Some(r) = n["ref_id"].as_str() {
            let say = |v: &V| string(v).trim().to_owned();
            let name = [&n["name"], &n["description"]].map(say);
            let c = InSheet {
                role: say(&n["role"]),
                ident: say(&n["native_id"]["value"]),
                name: name.into_iter().find(|s| !s.is_empty()).unwrap_or_default(),
            };
            out.insert(r.into(), c);
        }
        for c in n["children"].as_array().into_iter().flatten() {
            look(c, inside, out);
        }
    }
    let mut out = HashMap::new();
    look(tree, false, &mut out);
    out
}

struct Node<'a> {
    node: &'a V,
    parent: usize,
    /// Everything inside this node is `at..end`.
    end: usize,
}
fn walk<'a>(node: &'a V, parent: usize, all: &mut Vec<Node<'a>>, hidden: &dyn Fn(&V) -> bool) {
    let at = all.len();
    all.push(Node {
        node,
        parent,
        end: at + 1,
    });
    if !hidden(node) {
        for child in node["children"].as_array().into_iter().flatten() {
            walk(child, at, all, hidden);
        }
    } else {
        all[at].node = &V::Null;
    }
    all[at].end = all.len();
}
/// The dropdowns that do not say what is chosen in them, in their order.
#[cfg(any(windows, test))]
pub fn silent_dropdowns(n: &mut V) -> Vec<&mut V> {
    if role(n) == "combobox" {
        let silent = string(&n["value"]).is_empty();
        return if silent { vec![n] } else { vec![] };
    }
    let inside = n["children"].as_array_mut().into_iter().flatten();
    inside.flat_map(silent_dropdowns).collect()
}
/// `told` is each dropdown of the window with what is chosen in it. One that has the name of
/// another one stays silent: which is which is not known for sure.
#[cfg(any(windows, test))]
pub fn tell_chosen(tree: &mut V, told: Vec<(String, String)>) {
    for one in silent_dropdowns(tree) {
        let name = string(&one["name"]).to_owned();
        let mut same = told.iter().filter(|(n, _)| *n == name);
        if let (Some((_, now)), None) = (same.next(), same.next())
            && !now.is_empty()
        {
            one["value"] = json!(now);
        }
    }
}
/// A long list of which only the rows on screen were read: how many, and how many it has. None
/// when it was read whole, and when anything else was left out too.
pub fn cut(tree: &V) -> Option<(u64, u64)> {
    fn look(n: &V, found: &mut Option<(u64, u64)>) -> bool {
        let inside = n["children"].as_array().map_or(&[][..], |a| a);
        if n["subtree_truncated"] != true {
            return true;
        }
        let shown = inside.len() as u64;
        let of = n["children_count"].as_u64().filter(|of| *of > shown);
        if let Some(of) = of {
            if !matches!(
                role(n).as_str(),
                "table" | "outline" | "tree" | "grid" | "list"
            ) {
                return false;
            }
            if found.is_none_or(|(_, most)| of > most) {
                *found = Some((shown, of));
            }
        }
        let below = inside.iter().any(|c| c["subtree_truncated"] == true);
        (of.is_some() || below) && inside.iter().all(|c| look(c, found))
    }
    let mut found = None;
    look(tree, &mut found).then_some(found).flatten()
}
/// A cell of a spreadsheet: which table it is in, its column and its row.
pub type Cell = (usize, u32, u32);
/// Every cell of a spreadsheet, by ref.
pub fn cells(tree: &V) -> HashMap<String, Cell> {
    fn look(n: &V, table: &mut (usize, usize), out: &mut HashMap<String, Cell>) {
        let outer = table.0;
        if role(n) == "table" {
            table.1 += 1;
            table.0 = table.1;
        }
        let id = &n["native_id"];
        if let (Some(r), "grid_cell") = (n["ref_id"].as_str(), string(&id["kind"]))
            && let Some((column, row)) = address(string(&id["value"]))
        {
            out.insert(r.into(), (table.0, column, row));
        }
        for c in n["children"].as_array().into_iter().flatten() {
            look(c, table, out);
        }
        table.0 = outer;
    }
    let mut out = HashMap::new();
    look(tree, &mut (0, 0), &mut out);
    out
}
/// The box over the sheet in Excel that says which cell is chosen, and its text field. It is known
/// by its numbers, as its name is in the language of the person.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn name_box(n: &V) -> Vec<String> {
    let children = || n["children"].as_array().into_iter().flatten();
    let is = |n: &V, kind: &str, id: &str| role(n) == kind && n["native_id"]["value"] == id;
    if is(n, "combobox", "13") && children().any(|c| is(c, "textfield", "1001")) {
        let fields = children().filter(|c| is(c, "textfield", "1001"));
        let all = std::iter::once(n).chain(fields);
        return all
            .filter_map(|n| n["ref_id"].as_str().map(str::to_owned))
            .collect();
    }
    children().flat_map(name_box).collect()
}
/// The buttons of a filter in Excel, by ref, each with the cell it is in.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn filters(n: &V) -> HashMap<String, String> {
    let mut all = HashMap::new();
    if let (Some(r), Some(cell)) = (n["ref_id"].as_str(), n["in_cell"].as_str())
        && role(n) == "menuitem"
    {
        all.insert(r.to_owned(), cell.to_owned());
    }
    for c in n["children"].as_array().into_iter().flatten() {
        all.extend(filters(c));
    }
    all
}
/// Excel names a cell by its place and has what is in it as the value. Then the same as in Numbers.
pub fn excel(n: &mut V) {
    if n["role"] == "cell" && address(string(&n["name"])).is_some() {
        // The button of a filter says only whether there is one, and each column has its own.
        let place = n["name"].take();
        for c in n["children"].as_array_mut().into_iter().flatten() {
            c["in_cell"] = place.clone();
        }
        n["native_id"] = json!({"kind":"grid_cell","value":place});
        n["name"] = json!("");
    }
    for c in n["children"].as_array_mut().into_iter().flatten() {
        excel(c);
    }
}
/// Word says of a document only that it has pages, and each of them looks like an empty box. With
/// its text it is a text box like that of any other editor. When it cannot be read, it is none.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn word(n: &mut V, text: Option<String>, tables: &[(usize, usize)]) -> bool {
    if role(n) == "document" {
        n["children"] = json!([]);
        if let Some(text) = text {
            // Word ends a line with \r, a cell of a table with \u{7} and a page with \u{c}.
            let text = text
                .replace("\r\n", "\n")
                .replace(['\r', '\u{b}', '\u{c}'], "\n");
            let text = cells_as_lines(&text, tables);
            n["role"] = json!("textarea");
            n["value"] = json!(text.strip_suffix('\n').unwrap_or(&text));
            // It takes its text from the keyboard, and not as one value.
            n["keys"] = json!(true);
        }
        return true;
    }
    let mut inside = n["children"].as_array_mut().into_iter().flatten();
    inside.any(|c| word(c, text.clone(), tables))
}
/// Word marks the end of each cell, and the end of each row once more. Here a row is a line, and
/// tabs are between its cells. `tables` are the rows and columns of each table.
fn cells_as_lines(text: &str, tables: &[(usize, usize)]) -> String {
    let mut ends = tables.iter().flat_map(|&(rows, columns)| {
        (0..rows).flat_map(move |_| {
            (1..=columns + 1).map(move |n| match n {
                n if n < columns => "\t",
                n if n == columns => "",
                _ => "\n",
            })
        })
    });
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\u{7}' => out.push_str(ends.next().unwrap_or("\t")),
            c => out.push(c),
        }
    }
    out
}
/// The text box that `word` made of a document, by its ref.
pub fn by_keys(n: &V) -> Option<&str> {
    if n["keys"] == true {
        return n["ref_id"].as_str();
    }
    n["children"].as_array()?.iter().find_map(by_keys)
}
/// What can be seen on a slide comes first in its window, with refs of its own that follow those of
/// the others. Gives what each of them stands for.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn slides(tree: &mut V, sid: &str, mut parts: V) -> HashMap<String, [i32; 4]> {
    fn last(n: &V) -> u64 {
        let own = string(&n["ref_id"]).rsplit_once(":e");
        let own = own.and_then(|(_, e)| e.parse().ok()).unwrap_or(0);
        let inside = n["children"].as_array().into_iter().flatten().map(last);
        inside.max().unwrap_or(0).max(own)
    }
    fn each(n: &mut V, name: &mut dyn FnMut() -> String, all: &mut HashMap<String, [i32; 4]>) {
        if let Ok(spot) = serde_json::from_value::<[i32; 4]>(n["spot"].take())
            && spot[0] != 0
        {
            let name = name();
            n["ref_id"] = json!(name);
            all.insert(name, spot);
        }
        for c in n["children"].as_array_mut().into_iter().flatten() {
            each(c, name, all);
        }
    }
    let (mut at, mut all) = (last(tree), HashMap::new());
    let mut name = || {
        at += 1;
        format!("@{sid}:e{at}")
    };
    // A window that plays a presentation has nothing else in it.
    if !tree["children"].is_array() {
        tree["children"] = json!([]);
    }
    for part in parts.as_array_mut().into_iter().flatten().rev() {
        each(part, &mut name, &mut all);
        if let Some(inside) = tree["children"].as_array_mut() {
            inside.insert(0, part.take());
        }
    }
    all
}
#[test]
fn a_slide_comes_first_and_keeps_its_places() {
    let mut tree = json!({"role":"window","ref_id":"@s:e1","children":[
        {"role":"toolbar","children":[{"role":"button","name":"New Slide","ref_id":"@s:e12"}]}]});
    let parts = json!([{"role":"list","children":[{"role":"option","name":"Slide 1","spot":[256,0,0,0]}]},
        {"role":"group","name":"Slide 1 of 1","children":[{"role":"textarea","name":"Title 1","spot":[256,2,0,0]},
            {"role":"textarea","name":"Only to be read","spot":[0,3,0,0]}]}]);
    let all = slides(&mut tree, "s", parts);
    assert_eq!(tree["children"][0]["role"], "list");
    let title = &tree["children"][1]["children"][0];
    assert!(title["name"] == "Title 1" && title["spot"].is_null());
    assert_eq!(all[string(&title["ref_id"])], [256, 2, 0, 0]);
    let only_read = &tree["children"][1]["children"][1];
    assert!(only_read["ref_id"].is_null() && only_read["spot"].is_null());
    assert!(all.len() == 2 && !all.contains_key("@s:e12") && all.contains_key("@s:e13"));
    let mut show = json!({"role":"window"});
    slides(
        &mut show,
        "s",
        json!([{"role":"group","name":"Showing slide 1 of 2"}]),
    );
    assert_eq!(show["children"][0]["name"], "Showing slide 1 of 2");
}
/// Excel calls what the cells of the open sheet are in "Sheet Prices", in the words of the person.
pub fn shown_sheet(tree: &V) -> Vec<String> {
    let mut all = vec![];
    all_in(tree, &mut all);
    let open = |n: &&V| {
        let states = n["states"].as_array();
        n["role"] == "group" && states.is_some_and(|s| s.iter().any(|s| s == "selected"))
    };
    let all = all.into_iter().filter(open);
    all.map(|n| string(&n["name"]).to_owned()).collect()
}
/// Whether the window that says `read`, as in "Sheet Prices", shows the sheet `name`. The word before it
/// is in the language of the person, so of all the sheets it is the one whose name fits best: where
/// "Sheet10" was read, "Sheet1" is another one.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn sheet_is(read: &str, name: &str, all: &[String]) -> bool {
    let fits = |n: &str| (read.ends_with(n), read.contains(n), n.len());
    // That other one can be gone by now.
    let goes_on =
        |at: usize| read[at + name.len()..].starts_with(|c: char| c.is_ascii_alphanumeric());
    read.match_indices(name).any(|(at, _)| !goes_on(at))
        && all.iter().all(|other| fits(other) <= fits(name))
}
#[test]
fn another_sheet_is_not_the_one_that_was_read() {
    let all = ["Sheet1", "Sheet10", "My Sheet1", "Sheet"].map(str::to_owned);
    for (read, is) in [
        ("Sheet Sheet1", "Sheet1"),
        ("Blatt Sheet10", "Sheet10"),
        ("Sheet My Sheet1", "My Sheet1"),
        ("Sheet Sheet", "Sheet"),
    ] {
        for name in &all {
            assert_eq!(sheet_is(read, name, &all), name == is, "{read}: {name}");
        }
    }
    let gone = ["Sheet1".to_owned()];
    assert!(!sheet_is("Sheet Sheet10", "Sheet1", &gone));
}
/// The items of a list that are chosen already. To choose one again does nothing, and a person who
/// clicks it means something: Office opens what its start screen has there.
///
/// With `each`, all of them: on the pages of Office that open files, one that is not chosen yet is
/// only chosen as well, and no file opens.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn chosen_items(tree: &V, each: bool) -> std::collections::HashSet<String> {
    let mut all = vec![];
    all_in(tree, &mut all);
    let chosen = |n: &&V| {
        let states = n["states"].as_array();
        n["role"] == "option" && (each || states.is_some_and(|s| s.iter().any(|s| s == "selected")))
    };
    let all = all.into_iter().filter(chosen);
    all.filter_map(|n| n["ref_id"].as_str().map(str::to_owned))
        .collect()
}
/// What the part with this ref is called.
pub fn name_of<'a>(n: &'a V, reference: &str) -> Option<&'a str> {
    if n["ref_id"] == reference {
        return Some(n["name"].as_str().unwrap_or_default());
    }
    n["children"]
        .as_array()?
        .iter()
        .find_map(|c| name_of(c, reference))
}
/// B12 is column 2, row 12.
fn address(cell: &str) -> Option<(u32, u32)> {
    let at = cell.find(|c: char| c.is_ascii_digit())?;
    let (letters, row) = cell.split_at(at);
    let column = letters.bytes().try_fold(0u32, |n, b| {
        (b.is_ascii_uppercase() && n < 2000).then(|| n * 26 + u32::from(b - b'A') + 1)
    })?;
    Some((column, row.parse().ok()?)).filter(|a| a.0 > 0)
}
pub fn cell_name((_, mut column, row): Cell) -> String {
    let mut letters = vec![];
    while column > 0 {
        column -= 1;
        letters.insert(0, char::from(b'A' + (column % 26) as u8));
        column /= 26;
    }
    format!("{}{row}", String::from_iter(letters))
}
/// What goes into which cell, from the first one on: a tab goes to the next column, a new line to
/// the next row. Nothing between two tabs leaves a cell as it is.
pub fn grid((table, left, top): Cell, text: &str, most: usize) -> Result<Vec<(Cell, &str)>> {
    if !text.contains(['\t', '\n']) {
        return Ok(vec![((table, left, top), text)]);
    }
    let mut out = vec![];
    for (line, row) in text.trim_end().lines().zip(top..) {
        let line = line.split('\t').map(str::trim).zip(left..);
        out.extend(
            line.filter(|(text, _)| !text.is_empty())
                .map(|(text, column)| ((table, column, row), text)),
        );
    }
    ensure!(!out.is_empty(), "Give the text for the cells.");
    ensure!(
        out.len() <= most,
        "That is more than {most} cells, so nothing was typed. Fill them in parts."
    );
    Ok(out)
}
/// Where a person is who typed this from a cell on: below it after return, next to it after tab.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn next_cell((table, left, top): Cell, text: &str) -> Option<Cell> {
    let row = top + text.matches('\n').count() as u32;
    if text.trim().is_empty() {
        return None;
    }
    let last = text.rsplit('\n').next()?;
    match text.chars().last()? {
        '\n' => Some((table, left, row)),
        '\t' => Some((table, left + last.matches('\t').count() as u32, row)),
        _ => None,
    }
}
/// The same with the ref of each cell.
pub fn block<'a>(
    cells: &'a HashMap<String, Cell>,
    first: &'a str,
    text: &'a str,
) -> Result<Vec<(&'a str, Cell, &'a str)>> {
    let start = *cells.get(first).context("No such cell")?;
    let all = grid(start, text, 150)?;
    if let [(at, text)] = all[..]
        && at == start
    {
        return Ok(vec![(first, at, text)]);
    }
    let by_place: HashMap<Cell, &str> = cells.iter().map(|(r, at)| (*at, r.as_str())).collect();
    let with_ref = |(at, text)| {
        let cell = by_place.get(&at).with_context(|| {
            let name = cell_name(at);
            format!("This table has no cell {name}, so nothing was typed. Add rows or columns first, or start somewhere else.")
        })?;
        Ok((*cell, at, text))
    };
    all.into_iter().map(with_ref).collect()
}
/// How deep the list of files is in the Save or Open panel in front of a window, and what is chosen
/// in its dropdowns: one of them is the folder.
pub fn crowd(tree: &V) -> Option<(u64, String)> {
    fn list(n: &V, depth: u64) -> Option<u64> {
        // The places at the side come first.
        n["children"]
            .as_array()?
            .iter()
            .rev()
            .find_map(|c| match role(c).as_str() {
                "browser" | "table" | "outline" | "list" => Some(depth + 1),
                _ => list(c, depth + 1),
            })
    }
    fn chosen(n: &V, all: &mut String) {
        for c in n["children"].as_array().into_iter().flatten() {
            if role(c) == "combobox" {
                *all += c["value"].as_str().unwrap_or_default();
                all.push('\n');
            }
            chosen(c, all);
        }
    }
    let sheet = tree["children"].as_array()?.iter().rev();
    sheet.filter(|c| role(c) == "sheet").find_map(|c| {
        let mut all = String::new();
        chosen(c, &mut all);
        list(c, 1).map(|depth| (depth, all))
    })
}
/// The first and smallest part with this text (in lower case) that has a ref.
pub fn with_text<'a>(n: &'a V, text: &str, hidden: &dyn Fn(&V) -> bool) -> Option<&'a str> {
    fn look<'a>(
        n: &'a V,
        text: &str,
        hidden: &dyn Fn(&V) -> bool,
        above: Option<&'a str>,
    ) -> Option<&'a str> {
        if hidden(n) {
            return None;
        }
        let at = n["ref_id"].as_str().or(above);
        n["children"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|c| look(c, text, hidden, at))
            .or_else(|| {
                ["name", "value", "description"]
                    .iter()
                    .any(|k| string(&n[*k]).to_lowercase().contains(text))
                    .then_some(at)
                    .flatten()
            })
    }
    look(n, text, hidden, None)
}
pub fn has_page(tree: &V) -> bool {
    let inside = || tree["children"].as_array().into_iter().flatten();
    role(tree) == "webarea" || inside().any(has_page)
}
/// A menu of the app is open in this window. Those inside of it, and those of a page, do not count.
#[cfg(target_os = "macos")]
pub fn has_menu(tree: &V) -> bool {
    let inside = || tree["children"].as_array().into_iter().flatten();
    let off = |n: &V| {
        let states = n["states"].as_array().into_iter().flatten();
        states.into_iter().any(|s| s == "offscreen")
    };
    match role(tree).as_str() {
        "webarea" | "menubar" => false,
        "menu" => !off(tree) && inside().filter(|c| role(c) == "menuitem").count() > 1,
        _ => inside().any(has_menu),
    }
}
/// The same, on Windows too. There the text of an editor is a document as well.
pub fn has_document(tree: &V) -> bool {
    let inside = || tree["children"].as_array().into_iter().flatten();
    matches!(role(tree).as_str(), "webarea" | "document") || inside().any(has_document)
}
fn role(n: &V) -> String {
    string(&n["role"]).to_lowercase()
}
fn told_apart(role: &str) -> bool {
    !role.starts_with("menu")
        && [
            "button", "checkbox", "link", "switch", "field", "combobox", "radio", "textarea",
            "toggle", "edit",
        ]
        .iter()
        .any(|r| role.contains(r))
}
/// What a node says, for the label of the row it is in.
fn words(n: &V) -> Option<String> {
    ["name", "value"]
        .iter()
        .map(|k| {
            string(&n[*k])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .find(|t| t.chars().any(char::is_alphanumeric))
}

/// Whether this node only says what is inside it once more, all in one: "Pay rentDelete" around
/// the text "Pay rent" and the button "Delete".
fn sums_up(all: &[Node], at: usize) -> bool {
    let tight = |i: usize| words(all[i].node).map(|t| t.replace(' ', ""));
    let (mut inside, mut parts, mut i) = (String::new(), 0, at + 1);
    while i < all[at].end {
        if let Some(t) = tight(i) {
            inside += &t;
            parts += 1;
            i = all[i].end;
        } else {
            i += 1;
        }
    }
    parts > 1 && tight(at) == Some(inside)
}

/// One of several equal controls, to be found again by what its row says.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Twin {
    pub role: String,
    pub name: String,
    /// How many of its twins come before it.
    pub place: usize,
    /// All of these are said in its row, and in no other twin's row.
    pub row: Vec<String>,
    /// When another row says the same: how many twins there are, so that its place is enough.
    pub of: Option<usize>,
}
/// The twins by ref. `hidden` is true for private parts: neither they nor anything inside them
/// is used.
pub fn label(tree: &V, controls: &mut [V], hidden: &dyn Fn(&V) -> bool) -> HashMap<String, Twin> {
    let mut found = HashMap::new();
    let mut twins: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, c) in controls.iter().enumerate() {
        let role = role(c);
        if c["ref"].is_string() && c.get("cell").is_none() && told_apart(&role) {
            let name = string(&c["name"]).trim().to_lowercase();
            twins.entry((role, name)).or_default().push(i);
        }
    }
    let mut all = vec![];
    walk(tree, 0, &mut all, hidden);
    // Every twin in the window counts, also those a search or a limit left out.
    let mut members: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, n) in all.iter().enumerate() {
        if n.node["ref_id"].is_string() {
            let name = string(&n.node["name"]).trim().to_lowercase();
            members.entry((role(n.node), name)).or_default().push(i);
        }
    }
    let place: HashMap<&str, usize> = all
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((n.node["ref_id"].as_str()?, i)))
        .collect();
    for (kind, group) in twins {
        let Some(members) = members.get(&kind).filter(|m| m.len() > 1) else {
            continue;
        };
        let rows = by_part(&all, members, &kind.1);
        // How many rows say this. What only one says settles it.
        let mut said: HashMap<&str, usize> = HashMap::new();
        for t in rows.iter().flatten() {
            *said.entry(t).or_default() += 1;
        }
        let own = |k: usize| {
            rows[k].iter().any(|t| said[t.as_str()] == 1)
                || !rows[k].is_empty()
                    && (0..rows.len())
                        .all(|o| o == k || rows[k].iter().any(|t| !rows[o].contains(t)))
        };
        for i in group {
            let Some(reference) = controls[i]["ref"].as_str().map(str::to_owned) else {
                continue;
            };
            let at = place.get(reference.as_str());
            let Some(k) = at.and_then(|at| members.iter().position(|m| m == at)) else {
                continue;
            };
            let text = rows[k].join(" · ");
            if text.chars().count() > LONGEST {
                let start: String = text.chars().take(LONGEST).collect();
                controls[i]["row"] = json!(start + "…");
            } else if !text.is_empty() {
                controls[i]["row"] = json!(text);
            }
            let twin = Twin {
                role: kind.0.clone(),
                name: string(&all[members[k]].node["name"]).to_owned(),
                place: k,
                row: rows[k].clone(),
                of: (!own(k)).then_some(members.len()),
            };
            found.insert(reference, twin);
        }
    }
    found
}

/// Each twin sits in a part of the window of its own: a table row, a card, a list item. The
/// smallest one with text in it is the row, and nothing outside it is ever said. Where two of these
/// say the same, or each has a heading of its own, that comes first: the day of "Start Date" or of
/// "End Date", and the "Add to basket" of a book and not of a price.
fn by_part(all: &[Node], members: &[usize], name: &str) -> Vec<Vec<String>> {
    // The parts around a twin with no other twin in them, the smallest first.
    let around = |k: usize| -> Vec<std::ops::Range<usize>> {
        let mut found = vec![];
        let before = k.checked_sub(1).map(|k| members[k]);
        let next = members.get(k + 1);
        let mut at = members[k];
        while all[at].parent != at {
            at = all[at].parent;
            let end = all[at].end;
            let alone = before.is_none_or(|b| b < at) && next.is_none_or(|n| *n >= end);
            // With a private field in it, the label would not say everything.
            // The tools of a window are no row either.
            if !alone || role(all[at].node) == "toolbar" || (at..end).any(|i| all[i].node.is_null())
            {
                break;
            }
            found.push(at..end);
        }
        found
    };
    let row = |k: usize| -> Vec<(bool, String)> {
        let m = members[k];
        // What a dropdown says now is not the name of its row, and it changes.
        let value = string(&all[m].node["value"]).trim().to_lowercase();
        for part in around(k) {
            let texts: Vec<(bool, String)> = part
                .filter(|i| !(m..all[m].end).contains(i) && !sums_up(all, *i))
                .filter_map(|i| Some((role(all[i].node).contains("button"), words(all[i].node)?)))
                .filter(|(_, t)| ![name, &value].contains(&t.to_lowercase().as_str()))
                .collect();
            if texts.len() > TEXTS {
                break;
            }
            if !texts.is_empty() {
                return texts;
            }
        }
        vec![]
    };
    let heading = |k: usize| -> Option<String> {
        around(k).into_iter().find_map(|part| {
            let mut above = (part.start..members[k]).rev();
            above.find_map(|i| {
                (role(all[i].node) == "heading")
                    .then(|| words(all[i].node))
                    .flatten()
            })
        })
    };
    let mut rows: Vec<Vec<(bool, String)>> = (0..members.len()).map(row).collect();
    let same: Vec<bool> = rows
        .iter()
        .map(|r| !r.is_empty() && rows.iter().filter(|o| *o == r).count() > 1)
        .collect();
    let over: Vec<_> = (0..members.len()).map(heading).collect();
    let titles: std::collections::HashSet<_> = over.iter().flatten().collect();
    let each = titles.len() == members.len();
    if each || same.contains(&true) {
        for k in 0..members.len() {
            if !same[k] && (!each || rows[k].is_empty()) {
                continue;
            }
            if let Some(text) = &over[k]
                && over.iter().filter(|o| *o == &over[k]).count() == 1
                && rows[k].iter().all(|(_, t)| t != text)
            {
                rows[k].insert(0, (false, text.clone()));
            }
        }
    }
    // Buttons that every one has next to it, like Edit and Done, tell nothing.
    let every = |t: &(bool, String)| t.0 && rows.iter().all(|r| r.contains(t));
    let own = |row: &Vec<(bool, String)>| {
        let mut list: Vec<String> = vec![];
        for t in row.iter().filter(|t| !every(t)) {
            if !list.contains(&t.1) {
                list.push(t.1.clone());
            }
        }
        list
    };
    rows.iter().map(own).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(role: &str, name: &str) -> V {
        json!({"role":role,"name":name})
    }
    #[test]
    fn a_dropdown_tells_what_is_chosen() {
        let drop = |name: &str, value: &str| json!({"role":"combobox","name":name,"value":value});
        let mut tree = json!({"role":"window","children":[drop("Mode",""),
            {"role":"group","children":[drop("Size","Small"),drop("Font",""),drop("Font","")]},drop("Gone","")]});
        assert_eq!(silent_dropdowns(&mut tree).len(), 4);
        let told = [
            ("Mode", "Dark"),
            ("Size", "Large"),
            ("Font", "A"),
            ("Font", "B"),
        ];
        tell_chosen(&mut tree, told.map(|(a, b)| (a.into(), b.into())).to_vec());
        assert_eq!(tree["children"][0]["value"], "Dark");
        let inside = &tree["children"][1]["children"];
        assert!(inside[0]["value"] == "Small" && inside[1]["value"] == "");
        assert_eq!(tree["children"][2]["value"], "");
    }
    fn b(name: &str, id: u32) -> V {
        json!({"role":"button","name":name,"ref_id":format!("@s:e{id}")})
    }
    fn within(role: &str, children: Vec<V>) -> V {
        json!({"role":role,"children":children})
    }
    /// The rows of the "Delete" buttons, in order.
    fn rows(tree: &V) -> Vec<V> {
        fn collect(n: &V, out: &mut Vec<V>) {
            if n["ref_id"].is_string() {
                out.push(json!({"role":n["role"],"name":n["name"],"ref":n["ref_id"]}));
            }
            for c in n["children"].as_array().into_iter().flatten() {
                collect(c, out);
            }
        }
        let mut out = vec![];
        collect(tree, &mut out);
        label(tree, &mut out, &|n| n["role"] == "securetextfield");
        out.iter()
            .filter(|c| c["name"] == "Delete")
            .map(|c| c["row"].clone())
            .collect()
    }
    fn t(s: &str) -> V {
        n("statictext", s)
    }
    #[test]
    fn a_document_of_word_has_its_text() {
        let tree = json!({"role":"window","children":[{"role":"group","children":[
            {"role":"document","name":"Letter","ref_id":"@1","children":[
                {"role":"unknown","children":[{"role":"textfield","name":"Page 1 content","ref_id":"@2"}]}]}]},
            {"role":"button","name":"Save"}]});
        let read = |text: Option<&str>| {
            let mut tree = tree.clone();
            assert!(word(&mut tree, text.map(str::to_owned), &[]));
            assert_eq!(tree["children"][1]["name"], "Save");
            tree["children"][0]["children"][0].take()
        };
        let one = read(Some("Dear Ana,\rthe books are here.\r"));
        assert_eq!(one["value"], "Dear Ana,\nthe books are here.");
        assert_eq!(
            (&one["role"], &one["ref_id"]),
            (&json!("textarea"), &json!("@1"))
        );
        assert_eq!(read(Some("\r"))["value"], "");
        // Never called empty when that is not known.
        let one = read(None);
        assert_eq!(
            (&one["role"], &one["value"]),
            (&json!("document"), &V::Null)
        );
        assert!(!one.to_string().contains("Page 1"));
    }
    #[test]
    fn a_sheet_of_excel_is_read_and_filled_like_one_of_numbers() -> Result<()> {
        let cell = |name: &str, value: &str, id: &str| json!({"role":"cell","name":name,"value":value,"ref_id":id});
        let mut tree = json!({"role":"window","children":[{"role":"table","name":"Sheet1","children":[
            cell("A", "", "@h"), cell("A1", "Book", "@1"), cell("B1", "", "@2")]}]});
        excel(&mut tree);
        let all = &tree["children"][0]["children"];
        assert_eq!(
            (&all[0]["name"], &all[0]["native_id"]),
            (&json!("A"), &V::Null)
        );
        assert_eq!(
            (&all[1]["name"], &all[1]["value"]),
            (&json!(""), &json!("Book"))
        );
        let cells = cells(&tree);
        assert_eq!((cells.len(), cells["@2"]), (2, (1, 2, 1)));
        // Rows that are not on the screen are there too, and nothing between two tabs stays.
        let all = grid(cells["@2"], "Price\t\tSum\n45.17\r\n=SUM(B2:B4)\t1", 9)?;
        let all: Vec<_> = all.iter().map(|(at, t)| (cell_name(*at), *t)).collect();
        let is = [
            ("B1", "Price"),
            ("D1", "Sum"),
            ("B2", "45.17"),
            ("B3", "=SUM(B2:B4)"),
            ("C3", "1"),
        ];
        assert_eq!(all, is.map(|(at, t)| (at.to_owned(), t)));
        assert_eq!(grid(cells["@1"], "", 9)?.len(), 1);
        let next = |text| next_cell((1, 2, 3), text).map(cell_name);
        for (text, cell) in [
            ("Ana", None),
            ("Ana\n", Some("B4")),
            ("Ana\t5\r\nBen\t6\r\n", Some("B5")),
            ("Ana\t", Some("C3")),
            ("Ana\t5\nBen\t", Some("C4")),
            ("\n", None),
        ] {
            assert_eq!(next(text).as_deref(), cell, "{text:?}");
        }
        assert!(grid(cells["@1"], "1\t2\t3", 2).is_err());
        Ok(())
    }
    #[test]
    fn an_item_that_is_chosen_already_is_known() {
        let item =
            |role: &str, id: &str, states: V| json!({"role":role,"ref_id":id,"states":states});
        let tree = json!({"role":"window","children":[
            item("option", "@1", json!(["focused", "selected"])), item("option", "@2", V::Null),
            item("tab", "@3", json!(["selected"]))]});
        assert_eq!(chosen_items(&tree, false), ["@1".to_owned()].into());
        assert!(chosen_items(&tree, true).len() > 1);
    }
    #[test]
    fn text_for_a_combo_box_goes_to_the_field_in_it() {
        let item = |role: &str, id: &str, inside: V| json!({"role":role,"ref_id":id,"name":"File name:","children":inside});
        let tree = json!({"role":"window","children":[
            item("combobox", "@1", json!([{"role":"group","children":[item("textfield", "@2", V::Null)]}, item("button", "@3", V::Null)])),
            item("combobox", "@4", json!([item("button", "@5", V::Null)])),
            item("textfield", "@6", V::Null)]});
        assert_eq!(
            field_inside(&tree),
            [("@1".to_owned(), "@2".to_owned())].into()
        );
    }
    #[test]
    fn a_box_that_the_page_draws_itself_is_told_from_a_plain_one() {
        // As Chrome tells them on a Mac: a plain box has nothing inside it, full or not.
        let field = |id: &str, value: &str, inside: V| json!({"role":"textfield","ref_id":id,"value":value,"children":inside});
        let words = json!([{"role":"statictext","name":"old words"}]);
        let page = json!([
            field("@1", "", V::Null),
            field("@2", "old words", V::Null),
            field("@3", "one\ntwo", json!([])),
            field("@4", "Write here", words.clone()),
            field("@5", "\n", V::Null),
            field("@6", "old words", words.clone())
        ]);
        let tree = json!({"role":"window","children":[
            field("@7", "example.com", words),
            {"role":"group","children":[{"role":"webarea","children":page}]}]});
        let want = [("@1", false), ("@4", true), ("@5", true), ("@6", true)];
        let want: HashMap<_, _> = want.map(|(r, sure)| (r.to_owned(), sure)).into();
        assert_eq!(drawn_boxes(&tree), want);
    }
    #[test]
    fn an_item_that_windows_clicks_twice_is_clicked_on_its_words() {
        let can = |role: &str, name: &str, id: &str, acts: &[&str], inside: Vec<V>| {
            json!({"role":role,"name":name,"ref_id":id,"available_actions":acts,"children":inside,
                "bounds":{"x":0,"y":0,"width":900,"height":20}})
        };
        let at = |words: &str, x: i64, wide: i64| json!({"role":"statictext","name":words,"bounds":{"x":x,"y":40,"width":wide,"height":16}});
        let press = ["ScrollTo", "Click"];
        let button = || can("button", "x", "@b", &press, vec![at("x", 800, 10)]);
        let tick = || can("checkbox", "", "@c", &["Toggle", "Click"], vec![]);
        let dot = || at("• ", 5, 8);
        let milk = || {
            vec![
                dot(),
                tick(),
                json!({"role":"group","children":[at("Buy milk", 30, 60)]}),
                button(),
            ]
        };
        let link = || {
            vec![can(
                "link",
                "Report",
                "@l",
                &press,
                vec![at("Report", 10, 50)],
            )]
        };
        let tree = json!({"role":"window","children":[
            can("option", "Buy milkx", "@1", &press, milk()),
            can("option", "Report", "@2", &press, link()),
            can("option", "Red", "@3", &["Select", "Click"], vec![]),
            can("row", "Grid cell", "@4", &press, vec![can("cell", "Grid cell", "@5", &["Select", "Click"], vec![])]),
            can("cell", "Not to press", "@6", &["ScrollTo"], vec![]),
            can("cell", "Report 3", "@7", &press, link()),
            can("treeitem", "Leaf", "@8", &press, vec![]),
        ]});
        let mut all: Vec<_> = pressed_twice(&tree, false).into_iter().collect();
        all.sort();
        let link_in = |r: &str| (r.to_owned(), Some("@l".to_owned()));
        let none = |r: &str| (r.to_owned(), None);
        assert_eq!(
            all,
            [
                none("@1"),
                link_in("@2"),
                none("@4"),
                none("@5"),
                none("@7")
            ]
        );
        // A page has one press for what says so first, and none for the selected item of a tree.
        let once = ["Click", "ScrollTo"];
        let mut leaf = can("treeitem", "Leaf", "@4", &["Select", "Click"], vec![]);
        let page = |leaf: &V| {
            let tree = json!({"role":"window","children":[
                can("option", "Buy milkx", "@1", &once, milk()),
                can("option", "Report", "@2", &once, link()),
                can("row", "Row", "@3", &press, vec![]),
                leaf,
            ]});
            let mut all: Vec<_> = pressed_twice(&tree, true).into_iter().collect();
            all.sort();
            all
        };
        assert_eq!(page(&leaf), [link_in("@2"), none("@3")]);
        leaf["states"] = json!(["selected"]);
        assert_eq!(page(&leaf), [link_in("@2"), none("@3"), none("@4")]);
        // A press would take the keyboard out of the box, and its list would close before the click.
        let one = ["Click", "Select", "SetFocus"];
        let under = |state: &str| {
            let mut boxed = can(
                "combobox",
                "Colour",
                "@1",
                &["SetValue", "TypeText"],
                vec![],
            );
            boxed["states"] = json!([state]);
            let list = vec![boxed, can("option", "Red", "@2", &one, vec![])];
            pressed_twice(&json!({"role":"window","children":list}), true)
        };
        assert_eq!(under("expanded"), HashMap::from([none("@2")]));
        let on_a_mac = |state: &str| {
            let mut boxed = can("combobox", "Colour", "@1", &["Click", "TypeText"], vec![]);
            boxed["states"] = json!([state]);
            let red = can("statictext", "Red", "@2", &["Click", "RightClick"], vec![]);
            let list = vec![boxed, can("button", "Send", "@3", &["Click"], vec![]), red];
            under_box(&json!({"role":"window","children":list}))
        };
        assert_eq!(on_a_mac("expanded"), HashSet::from(["@2".to_owned()]));
        assert!(on_a_mac("collapsed").is_empty());
        assert_eq!(under("collapsed"), HashMap::new());
        // Not on the box to tick, and not on the button that deletes it.
        let item = &tree["children"][0];
        assert_eq!(
            words_in(item),
            Some(("Buy milk".to_owned(), Some((60, 48))))
        );
        // A cell of a row can do something else than the row.
        let row = |name: &str| {
            let cells = vec![
                can("cell", "Delete", "@20", &press, vec![at("Delete", 0, 40)]),
                can(
                    "cell",
                    "Invoice 17",
                    "@21",
                    &press,
                    vec![at("Invoice 17", 60, 80)],
                ),
            ];
            words_in(&can("row", name, "@22", &press, cells))
        };
        assert_eq!(
            row("Invoice 17"),
            Some(("Invoice 17".to_owned(), Some((100, 48))))
        );
        assert_eq!(row("Delete Invoice 17"), row("Invoice 17"));
        assert_eq!(row("Bill of May"), None);
        // A cell of a program says its words itself.
        let cell = can("cell", "Total", "@9", &press, vec![]);
        assert_eq!(words_in(&cell), Some(("Total".to_owned(), Some((450, 10)))));
        let bare = can("option", "", "@9", &press, vec![dot(), at("Ana", 30, 20)]);
        assert_eq!(words_in(&bare), Some(("Ana".to_owned(), Some((40, 48)))));
        // Out of view: at the edge, with no size.
        let away = can("option", "Far", "@10", &press, vec![at("Far", 0, 0)]);
        assert_eq!(words_in(&away), Some(("Far".to_owned(), None)));
        assert_eq!(
            words_in(&can("option", "x", "@11", &press, vec![button()])),
            None
        );
    }
    #[test]
    fn what_is_chosen_together_in_a_list() {
        let on = |r: &str| json!({"role":"listitem","ref_id":r,"states":["selected"]});
        let tree = json!({"role":"window","children":[
        {"role":"tree","children":[{"role":"treeitem","ref_id":"@t","states":["selected"]}]},
        {"role":"list","children":[on("@1"), {"role":"group","children":[on("@2")]},
            {"role":"listitem","ref_id":"@3"}]}]});
        let all = chosen_together(&tree);
        assert_eq!(
            all,
            std::collections::HashSet::from(["@1".to_owned(), "@2".to_owned()])
        );
    }
    #[test]
    fn a_table_goes_into_the_cells_from_one_on() {
        let table = |n: u32| {
            let cell = |at: &str| json!({"role":"cell","ref_id":format!("@{n}{at}"),"native_id":{"kind":"grid_cell","value":at}});
            json!({"role":"table","children":[
                {"role":"row","children":[cell("A1"), cell("B1")]},{"role":"row","children":[cell("A2"), cell("B2")]}]})
        };
        let all = cells(&json!({"role":"window","children":[table(1), table(2)]}));
        assert_eq!(all.len(), 8);
        let put = |first, text| {
            let done = block(&all, first, text)?;
            Ok::<_, anyhow::Error>(
                done.iter()
                    .map(|(r, _, t)| format!("{r}={t}"))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        };
        assert_eq!(
            put("@2A1", "Item\tPrice\r\n\t=SUM(B1)\n").unwrap(),
            "@2A1=Item @2B1=Price @2B2==SUM(B1)"
        );
        assert_eq!(put("@1B2", " 5").unwrap(), "@1B2= 5");
        assert!(
            put("@1B1", "a\tb")
                .unwrap_err()
                .to_string()
                .contains("no cell C1")
        );
        for (cell, column, row) in [
            ("A1", 1, 1),
            ("Z9", 26, 9),
            ("AA10", 27, 10),
            ("BC3", 55, 3),
        ] {
            assert_eq!(address(cell), Some((column, row)));
            assert_eq!(cell_name((0, column, row)), cell);
        }
        assert!(
            ["", "A", "7", "a1", "A1:B2"]
                .iter()
                .all(|c| address(c).is_none())
        );
    }
    #[test]
    fn the_button_of_a_filter_says_which_column_it_is_for() {
        let filter = json!({"role":"menuitem","name":"No filter applied","ref_id":"@2"});
        let mut sheet = json!({"role":"grid","children":[
            {"role":"cell","name":"B1","value":"Price","ref_id":"@1","children":[filter]}]});
        excel(&mut sheet);
        let cell = &sheet["children"][0];
        assert!(cell["name"] == "" && cell["native_id"]["value"] == "B1");
        assert_eq!(cell["children"][0]["in_cell"], "B1");
        assert_eq!(cells(&sheet).len(), 1);
        assert_eq!(filters(&sheet), HashMap::from([("@2".into(), "B1".into())]));
    }
    #[test]
    fn the_box_that_names_the_chosen_cells_is_found_in_any_language() {
        let part = |role: &str, id: &str, r: &str| json!({"role":role,"name":"Namenfeld","native_id":{"kind":"automation_id","value":id},"ref_id":r});
        let mut name = part("combobox", "13", "@1");
        name["children"] = json!([
            part("textfield", "1001", "@2"),
            part("button", "DropDown", "@3")
        ]);
        let font = part("combobox", "13", "@4");
        let tree = json!({"role":"window","children":[font,{"role":"group","children":[name]}]});
        assert_eq!(name_box(&tree), ["@1", "@2"]);
    }
    #[test]
    fn a_file_with_a_star_at_its_edge_is_clicked_beside_it() {
        let at = |x: i32| json!({"x":x,"y":100,"width":40,"height":40});
        let star = |x: i32| json!({"role":"switch","name":"Favorite","bounds":at(x)});
        let file = |x: i32| {
            json!({"role":"option","name":"book","children":[star(x)],
            "bounds":{"x":0,"y":80,"width":1000,"height":80}})
        };
        assert_eq!(
            words_in(&file(900)),
            Some(("book".into(), Some((500, 120))))
        );
        assert_eq!(words_in(&file(480)), None);
    }
    #[test]
    fn a_table_in_a_document_reads_line_by_line() {
        let text = "Food\nDay\u{7}Dish\u{7}\u{7}Mon\u{7}\u{7}\u{7}End\u{7}";
        assert_eq!(
            cells_as_lines(text, &[(2, 2)]),
            "Food\nDay\tDish\nMon\t\nEnd\t"
        );
        assert_eq!(cells_as_lines("a\u{7}b", &[]), "a\tb");
    }
    #[test]
    fn files_are_clicked_with_the_pointer_and_a_sidebar_is_not() {
        let cell = |r: &str| json!({"role":"cell","ref_id":r,"children":[]});
        let tree = json!({"role":"window","children":[
            {"role":"outline","children":[{"role":"treeitem","ref_id":"side","children":[cell("c0")]}]},
            {"role":"outline","children":[{"role":"treeitem","ref_id":"file","children":[
                {"role":"cell","ref_id":"c1","children":[{"role":"disclosure","ref_id":"open"}]},cell("c2")]}]},
            {"role":"list","children":[{"role":"image","ref_id":"icon"}]},
            {"role":"image","ref_id":"logo"},
            {"role":"browser","children":[{"role":"list","children":[{"role":"textfield","ref_id":"col"}]}]}]});
        let mut found: Vec<_> = files(&tree).into_keys().collect();
        found.sort();
        assert_eq!(found, ["c1", "c2", "col", "file", "icon"]);
    }
    #[test]
    fn a_chosen_folder_does_not_make_the_files_in_it_chosen() {
        let name = |r: &str| json!({"role":"cell","children":[{"role":"textfield","ref_id":r}]});
        let size = json!({"role":"cell"});
        let tree = json!({"role":"outline","children":[
            {"role":"treeitem","states":["selected"],"children":[name("folder"),size,
                {"role":"treeitem","children":[name("inside"),size]}]},
            {"role":"treeitem","children":[name("other"),size]}]});
        let found = files(&tree);
        assert!(found["folder"].chosen && !found["inside"].chosen && !found["other"].chosen);
    }
    #[test]
    fn each_twin_gets_the_text_of_its_own_row() {
        let row = |text: &str, id| {
            let done = b("Done", id);
            within("group", vec![t(text), done, b("Delete", id + 1)])
        };
        let list = within(
            "list",
            vec![row("Buy stamps", 1), row("Pay rent", 3), row("Call", 5)],
        );
        let tree = within("window", vec![n("heading", "Tasks"), list, b("Delete", 9)]);
        // The last one shares its part with the others, so it has none of its own.
        assert_eq!(rows(&tree)[3], V::Null);
        let tree = within(
            "window",
            vec![n("heading", "Tasks"), tree["children"][1].clone()],
        );
        assert_eq!(rows(&tree), ["Buy stamps", "Pay rent", "Call"]);
    }
    #[test]
    fn a_name_made_of_its_parts_is_not_said_again() {
        // A list item on Windows is named by all that is in it.
        let row = |text: &str, id| {
            let mut item = within("option", vec![t(text), b("Delete", id)]);
            item["name"] = json!(format!("{text}Delete"));
            item
        };
        let tree = within("window", vec![row("Buy stamps", 1), row("Pay rent", 2)]);
        assert_eq!(rows(&tree), ["Buy stamps", "Pay rent"]);
    }
    #[test]
    fn what_a_dropdown_says_is_not_the_name_of_its_row() {
        let drop = |id| {
            let mut at = b("Delete", id);
            at["role"] = json!("combobox");
            at["value"] = json!("Open");
            within("cell", vec![at, t("Open")])
        };
        let row = |name, id| within("row", vec![within("cell", vec![t(name)]), drop(id)]);
        let tree = within("table", vec![row("Ana", 1), row("Ben", 2)]);
        assert_eq!(rows(&tree), ["Ana", "Ben"]);
        // Nothing around it says whose it is.
        let tree = within("table", vec![t("Ana"), drop(1), t("Ben"), drop(2)]);
        assert_eq!(rows(&tree), [V::Null, V::Null]);
    }
    #[test]
    fn a_twin_is_known_by_what_only_its_row_says() {
        let cell = |s: &str| within("cell", vec![t(s)]);
        let row = |texts: &[&str], id| {
            let mut cells: Vec<V> = texts.iter().map(|s| cell(s)).collect();
            cells.push(within("cell", vec![b("Open", id)]));
            within("row", cells)
        };
        let known = |rows: Vec<V>| {
            let mut out = vec![];
            for i in 1..=rows.len() {
                let id = format!("@s:e{i}");
                out.push(json!({"role":"button","name":"Open","ref":id}));
            }
            let found = label(&within("table", rows), &mut out, &|_| false);
            let row = |i| {
                found
                    .get(&format!("@s:e{i}"))
                    .filter(|t: &&Twin| t.of.is_none())
                    .map(|t| t.row.join("|"))
            };
            (1..=out.len()).map(row).collect::<Vec<_>>()
        };
        let some = |s: &str| Some(s.to_owned());
        // The same sum in two rows does no harm.
        let rows = vec![row(&["1186", "5.00"], 1), row(&["1187", "5.00"], 2)];
        assert_eq!(known(rows), [some("1186|5.00"), some("1187|5.00")]);
        // All that Bob's row says is in the other one too, so it could be taken for it.
        let rows = vec![row(&["Bob"], 1), row(&["Bob", "Smith"], 2)];
        assert_eq!(known(rows), [None, some("Bob|Smith")]);
        // Two equal rows cannot be told apart.
        assert_eq!(
            known(vec![row(&["Bob"], 1), row(&["Bob"], 2)]),
            [None, None]
        );
    }
    #[test]
    fn a_label_never_names_a_neighbour() {
        // Alice's row has no button. Bob's must not be taken for hers.
        let row = |c: Vec<V>| within("group", c);
        let one = within(
            "group",
            vec![row(vec![t("Alice")]), row(vec![t("Bob"), b("Delete", 1)])],
        );
        let two = within("group", vec![row(vec![t("Carol"), b("Delete", 2)])]);
        assert_eq!(rows(&within("window", vec![one, two])), ["Bob", "Carol"]);
        // Without rows of their own, both names are said.
        let one = row(vec![t("Alice"), t("Bob"), b("Delete", 1)]);
        let two = row(vec![t("Carol"), b("Delete", 2)]);
        assert_eq!(
            rows(&within("window", vec![one, two])),
            ["Alice · Bob", "Carol"]
        );
        // Two rows that read the same stay the same: the list gives them a number. Going
        // further out could say a neighbour's name.
        let one = within(
            "group",
            vec![
                row(vec![t("Alice Smith")]),
                row(vec![t("Alice"), b("Delete", 1)]),
            ],
        );
        let two = within("group", vec![row(vec![t("Alice"), b("Delete", 2)])]);
        assert_eq!(rows(&within("window", vec![one, two])), ["Alice", "Alice"]);
        // With a twin that has no row, a button next to the other may be the name of the row.
        let one = row(vec![t("Alice"), b("Bob", 1), b("Delete", 2)]);
        let bar = row(vec![b("Delete", 3), one]);
        assert_eq!(
            rows(&within("window", vec![bar])),
            [V::Null, json!("Alice · Bob")]
        );
        // Nothing that could be another row is left out.
        let one = row(vec![t("Alice Smith"), t("Alice"), b("Delete", 1)]);
        let two = row(vec![t("Bob"), b("Delete", 2)]);
        assert_eq!(
            rows(&within("window", vec![one, two])),
            ["Alice Smith · Alice", "Bob"]
        );
        // A name that comes back in another part does not make the label grow past its row.
        let one = within(
            "group",
            vec![row(vec![t("Alice")]), row(vec![t("Bob"), b("Delete", 1)])],
        );
        let two = within(
            "group",
            vec![row(vec![t("Bob")]), row(vec![t("Carol"), b("Delete", 2)])],
        );
        assert_eq!(rows(&within("window", vec![one, two])), ["Bob", "Carol"]);
        // A flat list does not say which text belongs to which button.
        let flat = vec![t("Tasks"), b("Delete", 1), t("Alice"), b("Delete", 2)];
        assert_eq!(rows(&within("webarea", flat)), [V::Null, V::Null]);
    }
    #[test]
    fn the_heading_tells_equal_rows_apart() {
        let date = |name: &str, id: u32| {
            let day = json!({"role":"textfield","name":"Day","ref_id":format!("@s:e{id}")});
            let line = within("group", vec![day, t("Month"), t("Year")]);
            within("group", vec![n("heading", name), line])
        };
        let form = |a: &str, b: &str| within("webarea", vec![date(a, 1), date(b, 2)]);
        let said = |form: V| {
            let mut out = vec![1, 2]
                .into_iter()
                .map(|i| json!({"role":"textfield","name":"Day","ref":format!("@s:e{i}")}))
                .collect::<Vec<_>>();
            label(&form, &mut out, &|_| false);
            out.into_iter()
                .map(|c| c["row"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            said(form("Start", "End")),
            ["Start · Month · Year", "End · Month · Year"]
        );
        // Two of the same tell nothing.
        assert_eq!(said(form("Date", "Date")), ["Month · Year", "Month · Year"]);
        // A heading over both is of neither.
        let both = within(
            "webarea",
            vec![n("heading", "Dates"), date("", 1), date("", 2)],
        );
        assert_eq!(said(both), ["Month · Year", "Month · Year"]);
    }
    #[test]
    fn private_text_never_names_a_row() {
        let row = |secret: &str, id| {
            let field = json!({"role":"securetextfield","value":secret,"children":[n("statictext", secret)]});
            within("group", vec![field, b("Delete", id)])
        };
        assert_eq!(
            rows(&within(
                "window",
                vec![row("hunter2", 1), row("swordfish", 2)]
            )),
            [V::Null, V::Null]
        );
    }
}
