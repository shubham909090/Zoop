//! Words that only show in the picture of a window: a drawing, a game, a web spreadsheet, a remote
//! screen. The system's own reader finds them ("look"), each with its place in the window.
use crate::*;

/// Something that was read, with its middle.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub text: String,
    pub x: i64,
    pub y: i64,
    pub wide: i64,
    pub high: i64,
}
impl Spot {
    /// Words that are further down or up. The step that uses them brings them into view first.
    pub const AWAY: i64 = -32768;
    pub fn is_away(&self) -> bool {
        self.x == Self::AWAY && self.y == Self::AWAY
    }
    /// A place next to the words: the box after a label, the empty cell under a price, or where
    /// something is dropped before or after them.
    // Only the app uses it, like `again`.
    #[allow(dead_code)]
    pub fn beside(&self, place: &str) -> (i64, i64) {
        let (side, line) = (self.wide / 2 + self.high * 5 / 2, self.high * 2);
        match place {
            "before" => (self.x, self.y - self.high),
            "after" => (self.x, self.y + self.high),
            "above" => (self.x, self.y - line),
            "below" => (self.x, self.y + line),
            "left" => (self.x - side, self.y),
            "right" => (self.x + side, self.y),
            _ => (self.x, self.y),
        }
    }
}
/// "right of Name" is a place next to Name.
pub fn place_in(name: &str) -> Option<(&'static str, &str)> {
    const WAYS: [(&str, &str); 6] = [
        ("right of ", "right"),
        ("to the right of ", "right"),
        ("left of ", "left"),
        ("to the left of ", "left"),
        ("below ", "below"),
        ("above ", "above"),
    ];
    WAYS.iter().find_map(|(way, place)| {
        let start = name.get(..way.len())?;
        let rest = name[way.len()..].trim().trim_matches(['"', '“', '”']);
        (start.eq_ignore_ascii_case(way) && !rest.is_empty()).then_some((*place, rest))
    })
}
/// One word, for comparing: the reader sometimes adds or drops a comma.
fn bare(word: &str) -> String {
    let low = word.to_lowercase();
    let mark = |c: char| ".,:;…\"'“”‘’()[]·•|".contains(c);
    let short = low.trim_matches(mark);
    if short.is_empty() { low } else { short.into() }
}
fn lettering(word: &str) -> bool {
    word.contains(char::is_alphanumeric)
}
/// Its words. A sign that stands alone, as an icon reads, counts only when there is nothing else.
fn split(text: &str) -> Vec<String> {
    let all: Vec<String> = text.split_whitespace().map(bare).collect();
    if all.iter().any(|w| lettering(w)) {
        all.into_iter().filter(|w| lettering(w)).collect()
    } else {
        all
    }
}
fn items(seen: &V) -> impl Iterator<Item = &V> {
    seen["items"].as_array().into_iter().flatten()
}
fn whole(item: &V) -> Spot {
    let n = |k: &str| item[k].as_i64().unwrap_or(0);
    Spot {
        text: string(&item["text"]).to_owned(),
        x: n("x") + n("w") / 2,
        y: n("y") + n("h") / 2,
        wide: n("w"),
        high: n("h").max(1),
    }
}
/// Everywhere these words stand by themselves.
pub fn places(seen: &V, text: &str) -> Vec<Spot> {
    let wanted = split(text);
    let own = |i: &&V| !wanted.is_empty() && split(string(&i["text"])) == wanted;
    items(seen).filter(own).map(whole).collect()
}
/// Everywhere they are a part of something longer: "Save" in "Don't Save". That can be the very
/// opposite, so it is only used for who names the longer one too.
pub fn parts(seen: &V, text: &str) -> Vec<Spot> {
    let wanted = split(text);
    let lettered = wanted.iter().any(|w| lettering(w));
    let mut parts = vec![];
    for item in items(seen).filter(|_| !wanted.is_empty()) {
        let words = item["words"].as_array().into_iter().flatten();
        let words: Vec<&V> = words
            .filter(|w| !lettered || lettering(string(&w[0])))
            .collect();
        for run in words
            .windows(wanted.len())
            .filter(|r| r.len() < words.len())
        {
            let own = run.iter().map(|w| bare(string(&w[0])));
            if own.ne(wanted.iter().cloned()) {
                continue;
            }
            let n = |w: &V, i: usize| w[i].as_i64().unwrap_or(0);
            let (first, last) = (run[0], run[run.len() - 1]);
            parts.push(Spot {
                x: (n(first, 1) + n(last, 1) + n(last, 2)) / 2,
                wide: n(last, 1) + n(last, 2) - n(first, 1),
                ..whole(item)
            });
        }
    }
    parts
}
/// The row these words are in, whole. It tells one "Delete" from the next.
pub fn row_of(seen: &V, spot: &Spot) -> String {
    let here = |s: &Spot| (&s.text, s.y) == (&spot.text, spot.y);
    let row = rows(seen).into_iter().find(|r| r.iter().any(here));
    row.map_or(spot.text.clone(), |r| line(&r))
        .chars()
        .take(400)
        .collect()
}
/// The row that tells these words from others like them. Nothing when they are there only once.
pub fn row_to_tell(seen: &V, text: &str, spot: &Spot) -> String {
    match places_or_parts(seen, text).len() {
        0 | 1 => String::new(),
        _ => row_of(seen, spot),
    }
}
/// It is only a part of what is written there, like "Save" in "Don't Save".
pub fn is_part(text: &str, spot: &Spot) -> bool {
    split(text) != split(&spot.text)
}
fn places_or_parts(seen: &V, text: &str) -> Vec<Spot> {
    let all = places(seen, text);
    if all.is_empty() {
        return parts(seen, text);
    }
    all
}
/// The place of these words now, when it is about where they were. With a `row` there were several,
/// and only the one in this very row will do, also when it is the last one left. Without it they
/// were there once, and have to be there once now. The reader can see a letter of what is around
/// them otherwise the next time. "Save" by itself is never the one in "Don't Save" later: only
/// what was a `part` of something longer can be one again.
// Only the app clicks. The command line has no use for it.
#[allow(dead_code)]
pub fn again(seen: &V, text: &str, row: &str, part: bool, x: i64, y: i64) -> Option<Spot> {
    const NEAR: i64 = 60;
    let far = |s: &Spot| (s.x - x).abs().max((s.y - y).abs());
    let all = match part {
        true => places_or_parts(seen, text),
        false => places(seen, text),
    };
    let (once, was) = (all.len() == 1, split(row));
    let near = all.into_iter().filter(|s| far(s) <= NEAR);
    let same = near.filter(|s| match row.is_empty() {
        true => once,
        false => split(&row_of(seen, s)) == was,
    });
    same.min_by_key(far)
}
/// What the window itself says is written in it, where its picture could not be read: a letter
/// alone, a day of a calendar. `area` is the part of the screen where it can show. What lies
/// outside is kept apart, with the way to it.
#[allow(dead_code)]
pub fn add_texts(seen: &mut V, tree: &V, area: [f64; 4]) {
    fn all<'a>(n: &'a V, out: &mut Vec<&'a V>) {
        if n["role"] == "statictext" {
            out.push(n);
        }
        for c in n["children"].as_array().into_iter().flatten() {
            all(c, out);
        }
    }
    let mut texts = vec![];
    all(tree, &mut texts);
    let n = |v: &V| v.as_f64().unwrap_or(0.);
    let (left, top) = (n(&seen["x"]), n(&seen["y"]));
    let own = |text: &V| -> Option<String> {
        let own = ["value", "name"].map(|k| string(&text[k]).trim());
        own.into_iter().find(|t| !t.is_empty()).map(str::to_owned)
    };
    let place = |text: &V| ["x", "y", "width", "height"].map(|k| n(&text["bounds"][k]));
    // Two cells of a narrow table are read as one line: "Peru Lima". The window knows them apart.
    let one_line = |i: &V| {
        let (x, y) = (n(&i["x"]) + left, n(&i["y"]) + top);
        let (w, h) = (n(&i["w"]), n(&i["h"]));
        let mut parts: Vec<(f64, String)> = texts
            .iter()
            .filter_map(|t| {
                let [at_x, at_y, wide, high] = place(t);
                let mid = (at_x + wide / 2., at_y + high / 2.);
                let inside = (x..=x + w).contains(&mid.0) && (y..=y + h).contains(&mid.1);
                Some((at_x, own(t).filter(|_| inside && wide >= 3. && high >= 3.)?))
            })
            .collect();
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let all: Vec<_> = parts.iter().map(|(_, t)| t.as_str()).collect();
        all.len() > 1 && split(&all.join(" ")) == split(string(&i["text"]))
    };
    if let Some(items) = seen["items"].as_array_mut() {
        items.retain(|i| !one_line(i));
    }
    let (mut new, mut away) = (vec![], vec![]);
    for text in &texts {
        let Some(own) = own(text) else {
            continue;
        };
        let [x, y, wide, high] = place(text);
        let (mid_x, mid_y) = (x + wide / 2., y + high / 2.);
        // A browser puts what is outside at the edge. Chrome does it inside of that, one point high,
        // and at the edge of the list on the page that it is in.
        let thin = wide < 3. || high < 3.;
        let way = match () {
            _ if mid_y <= area[1] => "up",
            _ if mid_y >= area[1] + area[3] => "down",
            _ if mid_x <= area[0] => "left",
            _ if mid_x >= area[0] + area[2] => "right",
            _ if thin && mid_y < area[1] + area[3] / 2. => "up",
            _ if thin => "down",
            _ => "",
        };
        if !way.is_empty() {
            away.push(json!([own, way]));
            continue;
        }
        if own.chars().count() > 80 {
            continue;
        }
        let read = |i: &V| {
            let (x, y) = (n(&i["x"]) + left, n(&i["y"]) + top);
            let (w, h) = (n(&i["w"]), n(&i["h"]));
            (x..=x + w).contains(&mid_x) && (y..=y + h).contains(&mid_y)
                || (mid_x - wide / 2.0..=mid_x + wide / 2.).contains(&(x + w / 2.))
                    && (mid_y - high / 2.0..=mid_y + high / 2.).contains(&(y + h / 2.))
        };
        // One sign can be read as another: 0 as O. The window knows which it is.
        let sign = |t: &str| t.chars().count() < 2;
        let own_place = items(seen).all(|i| !read(i) || sign(&own) && sign(string(&i["text"])));
        if own_place {
            if let Some(items) = seen["items"].as_array_mut() {
                items.retain(|i| !read(i));
            }
            let whole = |v: f64| v.round() as i64;
            new.push(json!({"text":own,"words":[],"x":whole(x - left),"y":whole(y - top),"w":whole(wide),"h":whole(high)}));
        }
    }
    if let Some(items) = seen["items"].as_array_mut() {
        items.append(&mut new);
    }
    seen["away"] = json!(away);
}
/// Words that are in the window and not where they can be seen: how it has them exactly, the way
/// to them, and whether they are there only once.
pub fn away<'a>(seen: &'a V, text: &str) -> Option<(&'a str, &'a str, bool)> {
    let wanted = split(text);
    let mut away = (seen["away"].as_array().into_iter().flatten())
        .filter(|a| !wanted.is_empty() && split(string(&a[0])) == wanted);
    let there = away.next()?;
    Some((
        there[0].as_str()?,
        there[1].as_str()?,
        away.next().is_none(),
    ))
}
/// All of it from top to bottom, what stands side by side together.
pub fn rows(seen: &V) -> Vec<Vec<Spot>> {
    let mut all: Vec<Spot> = items(seen).map(whole).collect();
    all.sort_by_key(|s| (s.y, s.x));
    let mut rows: Vec<Vec<Spot>> = vec![];
    for s in all {
        match rows.last_mut() {
            Some(row) if (s.y - row[0].y).abs() * 5 <= s.high.min(row[0].high) * 2 => row.push(s),
            _ => rows.push(vec![s]),
        }
    }
    for row in &mut rows {
        row.sort_by_key(|s| s.x);
    }
    rows
}
pub fn same(a: &str, b: &str) -> bool {
    split(a) == split(b)
}
/// All of it as one text.
pub fn text(seen: &V) -> String {
    let all: Vec<_> = items(seen).map(|i| string(&i["text"])).collect();
    all.join(" ")
}
/// A cursor or a selection makes the reader lose a letter: "arla" for "Carla". Takes out what is
/// only part of a word that the list of the window still has, and that word where it seems gone.
pub fn without_cuts(
    mut new: Vec<Vec<Spot>>,
    mut gone: Vec<Vec<Spot>>,
    listed: &str,
) -> (Vec<Vec<Spot>>, Vec<Vec<Spot>>) {
    let listed = split(listed);
    let mut whole = std::collections::HashSet::new();
    let mut cut = |s: &Spot| {
        let own = split(&s.text);
        let full: Option<Vec<_>> = own
            .iter()
            .map(|w| {
                let letters = w.chars().count() > 1 && w.chars().all(char::is_alphabetic);
                let part = |l: &&String| {
                    let more = l.chars().count() - w.chars().count().min(l.chars().count());
                    more <= 1 && (l.starts_with(w.as_str()) || l.ends_with(w.as_str()))
                };
                listed.iter().filter(|_| letters).find(part)
            })
            .collect();
        let cut = full.as_ref().is_some_and(|f| !f.is_empty());
        whole.extend(full.into_iter().flatten().cloned());
        cut
    };
    let drop = |rows: &mut Vec<Vec<Spot>>, out: &mut dyn FnMut(&Spot) -> bool| {
        rows.iter_mut().for_each(|r| r.retain(|s| !out(s)));
        rows.retain(|r| !r.is_empty());
    };
    drop(&mut new, &mut cut);
    drop(&mut gone, &mut |s| {
        split(&s.text).iter().all(|w| whole.contains(w))
    });
    // Something can cover a name for a moment, or be drawn next to it: "Plan.txt v".
    if new.is_empty() {
        drop(&mut gone, &mut |s| {
            let own = split(&s.text);
            own.iter()
                .all(|w| w.chars().count() == 1 || listed.contains(w))
        });
    }
    (new, gone)
}
/// The rows that are in another order now, as they are now.
pub fn moved(old: &V, now: &V) -> Option<String> {
    let lines = |v: &V| -> Vec<String> { rows(v).iter().map(|r| line(r)).collect() };
    let (old, now) = (lines(old), lines(now));
    // A line that is read in another way this time is no change. Those that both have tell.
    let known = |from: &[String], all: &[String]| -> Vec<Vec<String>> {
        let once = |l: &Vec<String>| all.iter().filter(|o| split(o) == *l).count() == 1;
        from.iter().map(|l| split(l)).filter(once).collect()
    };
    let (was, is) = (known(&old, &now), known(&now, &old));
    if was == is {
        return None;
    }
    let same = |(a, b): &(&String, &String)| split(a) == split(b);
    let start = old.iter().zip(&now).take_while(same).count();
    let left = old.len().min(now.len()) - start;
    let end = old.iter().rev().zip(now.iter().rev());
    let end = end.take(left).take_while(same).count();
    let part = &now[start..now.len() - end];
    (part.len() > 1).then(|| part.join(" / "))
}
pub fn line(row: &[Spot]) -> String {
    let all: Vec<_> = row.iter().map(|s| s.text.as_str()).collect();
    all.join(" | ")
}
/// Everything a call can mean: `120`, `120 in row "Lamp"` or `120 #2`, each with what is next to it.
pub fn meant(seen: &V, name: &str) -> Vec<(Spot, String)> {
    let (name, row) = match name.rsplit_once(" in row ") {
        Some((name, row)) => (name, split(row).join(" ")),
        None => (name, String::new()),
    };
    let nth = name
        .rsplit_once('#')
        .and_then(|(name, n)| Some((name, n.trim().parse::<usize>().ok()?)));
    let rows = rows(seen);
    let find = |name: &str| -> Vec<(Spot, String)> {
        let mut found = places(seen, name);
        if found.is_empty() && !row.is_empty() {
            found = parts(seen, name);
            found.retain(|s| {
                format!(" {row} ").contains(&format!(" {} ", split(&s.text).join(" ")))
            });
        }
        let mut all: Vec<_> = found
            .into_iter()
            .map(|s| {
                let own = |o: &&Spot| (&o.text, o.y) != (&s.text, s.y);
                let row = rows.iter().find(|r| r.iter().any(|o| !own(&o)));
                let rest = row.into_iter().flatten().filter(own).cloned();
                let rest = line(&rest.collect::<Vec<_>>());
                (s, rest)
            })
            .filter(|(s, rest)| {
                row.is_empty() || {
                    let all = split(&format!("{} {rest}", s.text)).join(" ");
                    format!(" {all} ").contains(&format!(" {row} "))
                }
            })
            .collect();
        all.sort_by_key(|(s, _)| (s.y, s.x));
        all
    };
    let all = find(name);
    match nth {
        Some((name, n)) if all.is_empty() => {
            let mut all = find(name);
            match n {
                1.. if n <= all.len() => vec![all.swap_remove(n - 1)],
                _ => vec![],
            }
        }
        _ => all,
    }
}
/// The rows of the picture with something the list of the window does not have, only that. And how
/// many things that are, of how many.
pub fn unlisted(seen: &V, listed: &str) -> (Vec<Vec<Spot>>, usize, usize) {
    let listed = split(listed);
    let words: std::collections::HashSet<&str> = listed.iter().map(String::as_str).collect();
    let text = format!(" {} ", listed.join(" "));
    let (mut new, mut all) = (0, 0);
    let mut out = vec![];
    for mut row in rows(seen) {
        row.retain(|s| {
            // An icon reads as a stray letter or sign. A digit counts: calculators, games, cells.
            let own = split(&s.text);
            let signs = own.join("").chars().filter(|c| c.is_alphanumeric()).count();
            if signs == 0 || signs == 1 && !s.text.contains(|c: char| c.is_ascii_digit()) {
                return false;
            }
            // The three round buttons of a window: "• 0 0".
            let round = |c: char| "0Oo•●○°©·".contains(c) || c.is_whitespace();
            if s.text.contains(['•', '●', '○', '©']) && s.text.chars().all(round) {
                return false;
            }
            all += 1;
            // What has no room ends in the middle: "Quarterly rep..."
            let cut = s.text.trim_end().ends_with(['.', '…']);
            let own_text = own.join(" ");
            // The icon before a name: "E Text Box".
            let bare = own
                .first()
                .filter(|w| own.len() > 1 && w.chars().all(char::is_alphabetic));
            let bare = bare
                .filter(|w| w.chars().count() == 1)
                .map(|_| own[1..].join(" "));
            let there = text.contains(&format!(" {own_text} "))
                || bare.is_some_and(|b| text.contains(&format!(" {b} ")))
                || cut && text.contains(&format!(" {own_text}"))
                // The reader misses a letter now and then, and a long text goes over many lines.
                || own.len() > 3 && {
                    let known = own.iter().filter(|w| words.contains(w.as_str())).count();
                    known * 10 >= own.len() * 7
                };
            new += usize::from(!there);
            !there
        });
        if !row.is_empty() {
            out.push(row);
        }
    }
    (out, new, all)
}
#[cfg(test)]
fn sheet() -> V {
    let item = |text: &str, x: i64, y: i64| {
        let mut at = x;
        let words: Vec<V> = text
            .split(' ')
            .map(|w| {
                let wide = w.chars().count() as i64 * 8;
                at += wide + 6;
                json!([w, at - wide - 6, wide])
            })
            .collect();
        json!({"text":text,"words":words,"x":x,"y":y,"w":at - x - 6,"h":14})
    };
    json!({"x":100,"y":50,"width":800,"height":600,"items":[
        item("Price", 200, 41), item("Item", 100, 40), item("Tent", 100, 62), item("120", 200, 61),
        item("Lamp", 100, 82), item("120", 200, 83), item("New game Options", 100, 200)]})
}
#[test]
fn words_side_by_side_are_one_row() {
    let lines: Vec<_> = rows(&sheet()).iter().map(|r| line(r)).collect();
    assert_eq!(
        lines,
        [
            "Item | Price",
            "Tent | 120",
            "Lamp | 120",
            "New game Options"
        ]
    );
}
#[test]
fn words_are_found_where_they_are_now() {
    let seen = sheet();
    assert_eq!(places(&seen, "item:").len(), 1);
    assert_eq!(places(&seen, "120").len(), 2);
    // Part of something longer, by whole words only.
    let part = parts(&seen, "options");
    assert_eq!((part.len(), part[0].x), (1, 196));
    assert!(places(&seen, "options").is_empty() && parts(&seen, "Opt").is_empty());
    assert!(places(&seen, " ").is_empty() && parts(&seen, "Tent").is_empty());
    let lamp = |x, y| again(&seen, "120", "Lamp | 120", false, x, y);
    assert_eq!(lamp(212, 92).unwrap().y, 90);
    // Nearer to the one of the tent now, and still the one of the lamp.
    assert_eq!(lamp(212, 70).unwrap().y, 90);
    assert_eq!(lamp(212, 400), None);
    assert_eq!(again(&seen, "120", "Chair | 120", false, 212, 90), None);
    // Only once there: a letter of its row can be another one now.
    let tent = meant(&seen, "Tent").remove(0).0;
    assert_eq!(row_to_tell(&seen, "Tent", &tent), "");
    assert!(again(&seen, "Tent", "", false, tent.x, tent.y).is_some());
    assert_eq!(again(&seen, "120", "", false, 212, 90), None);
    // There were two. The row of the one that was meant is gone, and the other took its place.
    let lamp = &places(&seen, "120")[1];
    assert_eq!(row_to_tell(&seen, "120", lamp), "Lamp | 120");
    let mut left = seen.clone();
    left["items"]
        .as_array_mut()
        .unwrap()
        .retain(|i| i["text"] != "Lamp" && !(i["text"] == "120" && i["y"].as_i64() > Some(80)));
    assert_eq!(places(&left, "120").len(), 1);
    assert_eq!(again(&left, "120", "Lamp | 120", false, 212, 90), None);
}
#[test]
fn a_part_of_something_longer_is_never_meant_by_itself() {
    let seen = sheet();
    assert!(meant(&seen, "New game").is_empty());
    let one = meant(&seen, "Options in row \"New game Options\"");
    assert_eq!((one.len(), one[0].0.x), (1, 196));
    let row = row_of(&seen, &one[0].0);
    assert_eq!(row, "New game Options");
    // What stood by itself is not the one in something longer later.
    assert!(
        is_part("Options", &one[0].0) && again(&seen, "Options", "", false, 196, 207).is_none()
    );
    assert_eq!(
        again(&seen, "Options", "", true, 196, 207),
        Some(one[0].0.clone())
    );
}
#[test]
fn one_of_several_is_meant_by_its_row_or_number() {
    let seen = sheet();
    let ys = |name: &str| -> Vec<i64> { meant(&seen, name).iter().map(|(s, _)| s.y).collect() };
    assert_eq!(ys("120"), [68, 90]);
    assert_eq!(meant(&seen, "120")[1].1, "Lamp");
    assert_eq!(ys("120 in row \"Lamp\""), [90]);
    assert_eq!(ys("\"120\" #2"), [90]);
    assert!(ys("120 #3").is_empty() && ys("120 in row Chair").is_empty());
}
#[test]
fn what_the_list_has_is_left_out() {
    let (rows, new, all) = unlisted(&sheet(), "button: New Game. Item, Price; tent");
    let lines: Vec<_> = rows.iter().map(|r| line(r)).collect();
    assert_eq!(lines, ["120", "Lamp | 120", "New game Options"]);
    assert_eq!((new, all), (4, 7));
    // An icon is read as a letter before the name.
    let icon = json!({"items":[{"text":"E Text Box","words":[],"x":1,"y":1,"w":40,"h":14}]});
    assert_eq!(unlisted(&icon, "link Text Box").1, 0);
    assert_eq!(unlisted(&icon, "link Text").1, 1);
}
#[test]
fn a_word_the_reader_cut_is_no_news() {
    let seen = |all: &[&str]| {
        let line =
            |(i, t): (usize, &&str)| json!({"text":t,"words":[],"x":1,"y":i * 20,"w":40,"h":14});
        let items: Vec<V> = all.iter().enumerate().map(line).collect();
        json!({ "items": items })
    };
    let news = |old: &[&str], now: &[&str]| {
        let (old, now) = (seen(old), seen(now));
        let new = unlisted(&now, &text(&old)).0;
        let gone = unlisted(&old, &text(&now)).0;
        let (new, gone) = without_cuts(new, gone, "Ana Ben Carla Gita Saved");
        (new.len(), gone.len())
    };
    assert_eq!(
        news(&["Ana", "Carla", "Gita"], &["na", "arla", "ita"]),
        (0, 0)
    );
    assert_eq!(news(&["Ana", "Carla"], &["Ana", "Carla", "Copied"]), (1, 0));
    assert_eq!(news(&["Ana v", "Ben"], &["Ben"]), (0, 0));
    // A word that really left, and a number that changed.
    assert_eq!(news(&["Ana", "Ben", "10"], &["Ana", "100"]), (1, 2));
}
#[test]
fn another_order_is_told() {
    let list = |all: &[&str]| -> V {
        let item =
            |(i, t): (usize, &&str)| json!({"text":t,"words":[],"x":10,"y":20 * i,"w":40,"h":14});
        json!({"items":all.iter().enumerate().map(item).collect::<Vec<_>>()})
    };
    let old = list(&["Tasks", "One", "Two", "Three", "Done"]);
    let now = list(&["Tasks", "Two", "Three", "One", "Done"]);
    assert_eq!(moved(&old, &now).unwrap(), "Two / Three / One");
    assert_eq!(moved(&old, &old), None);
    // The same lines, and two of them were read in another way.
    let read = list(&["Tasks", "0ne", "Two", "Th ree", "Done"]);
    assert_eq!(moved(&old, &read), None);
}
#[test]
fn what_the_picture_misses_the_window_knows() {
    let mut seen = sheet();
    let text = |t: &str, x: i64, y: i64, w: i64| json!({"role":"statictext","value":t,"bounds":{"x":x,"y":y,"width":w,"height":16}});
    seen["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"text":"O","words":[["O",400,8]],"x":400,"y":300,"w":8,"h":14}));
    // The window is at 100, 50. "OK" lies under what is read there as "Lamp".
    let tree = json!({"role":"window","children":[text("A", 600, 400, 10), text("0", 499, 349, 10),
        {"role":"group","children":[text("OK", 200, 131, 30), text("Sunday", 300, 2000, 50), text("B", 600, 420, 1), {"role":"statictext","name":"Z","bounds":{"x":130,"y":650,"width":11,"height":0}}]}]});
    add_texts(&mut seen, &tree, [100., 50., 800., 600.]);
    let at = |t: &str| {
        places(&seen, t)
            .iter()
            .map(|s| (s.x, s.y))
            .collect::<Vec<_>>()
    };
    assert_eq!((at("A"), at("0")), (vec![(505, 358)], vec![(404, 307)]));
    assert!(at("O").is_empty() && at("OK").is_empty() && at("B").is_empty());
    assert!(at("Sunday").is_empty() && at("Lamp").len() == 1);
    assert_eq!(
        (away(&seen, "sunday"), away(&seen, "A")),
        (Some(("Sunday", "down", true)), None)
    );
    assert_eq!(away(&seen, "z"), Some(("Z", "down", true)));
    // Chrome has them inside of the edge, one point high, on a screen that is not Retina.
    let thin = |t: &str, y: i64| json!({"role":"statictext","value":t,"bounds":{"x":130,"y":y,"width":60,"height":1}});
    let tree =
        json!({"role":"window","children":[thin("Zoe", 649), thin("Ben", 50), thin("Chat", 420)]});
    let mut seen = json!({"x":100,"y":50,"items":[]});
    add_texts(&mut seen, &tree, [100., 50., 800., 600.]);
    for (name, way) in [("Zoe", "down"), ("Ben", "up"), ("Chat", "down")] {
        assert_eq!(away(&seen, name), Some((name, way, true)));
    }
}
#[test]
fn cells_that_are_read_as_one_line_are_told_apart() {
    let line = |t: &str, y: i64| json!({"text":t,"words":[],"x":10,"y":y,"w":90,"h":14});
    let mut seen = json!({"x":100,"y":50,"items":[line("Peru Lima", 20), line("Call Ana", 60)]});
    let text = |t: &str, x: i64, y: i64, w: i64| json!({"role":"statictext","name":t,"bounds":{"x":x,"y":y,"width":w,"height":16}});
    let tree = json!({"role":"window","children":[
        text("Lima", 155, 69, 40), text("Peru", 110, 69, 40), text("Call", 110, 109, 30)]});
    add_texts(&mut seen, &tree, [100., 50., 800., 600.]);
    let at = |t: &str| places(&seen, t).iter().map(|s| s.x).collect::<Vec<_>>();
    assert_eq!((at("Peru"), at("Lima")), (vec![30], vec![75]));
    assert_eq!((at("Peru Lima").len(), at("Call Ana").len()), (0, 1));
}
#[test]
fn a_place_next_to_words() {
    assert_eq!(place_in("right of \"Name\""), Some(("right", "Name")));
    assert_eq!(place_in("Below Lamp"), Some(("below", "Lamp")));
    assert_eq!(place_in("below "), None);
    assert_eq!(place_in("é"), None);
    let lamp = &places(&sheet(), "Lamp")[0];
    assert_eq!(lamp.beside("below"), (lamp.x, lamp.y + 28));
    assert_eq!(lamp.beside("right"), (lamp.x + 16 + 35, lamp.y));
}
