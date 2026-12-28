//! Five buttons named "Delete" look the same in a list. Each one here gets the text that only
//! its own row has, so an agent can tell them apart: `button "Delete" row="Pay rent"`.
//! Nothing is guessed: where the layout does not settle it, there is no row.
use crate::*;
use std::collections::HashSet;

const LONGEST: usize = 60;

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
/// Words that can name a row: not the names of buttons next to it.
fn words(n: &V) -> Option<String> {
    let role = role(n);
    if role.contains("button") || role.starts_with("menu") || role.contains("window") {
        return None;
    }
    let text = ["name", "value"]
        .iter()
        .map(|k| {
            string(&n[*k])
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .find(|t| t.chars().any(char::is_alphanumeric))?;
    Some(if text.chars().count() > LONGEST {
        text.chars().take(LONGEST).collect::<String>() + "…"
    } else {
        text
    })
}

/// `hidden` is true for private parts: neither they nor anything inside them is used.
pub fn label(tree: &V, controls: &mut [V], hidden: &dyn Fn(&V) -> bool) {
    let mut twins: HashMap<(String, String), Vec<usize>> = HashMap::new();
    for (i, c) in controls.iter().enumerate() {
        let role = role(c);
        if c["ref"].is_string() && c.get("cell").is_none() && told_apart(&role) {
            let name = string(&c["name"]).trim().to_lowercase();
            twins.entry((role, name)).or_default().push(i);
        }
    }
    twins.retain(|_, v| v.len() > 1);
    if twins.is_empty() {
        return;
    }
    let mut all = vec![];
    walk(tree, 0, &mut all, hidden);
    let place: HashMap<&str, usize> = all
        .iter()
        .enumerate()
        .filter_map(|(i, n)| Some((n.node["ref_id"].as_str()?, i)))
        .collect();
    for ((_, name), group) in twins {
        // Every twin in the window counts, also those a search or a limit left out.
        let role = role(&controls[group[0]]);
        let members: Vec<usize> = (0..all.len())
            .filter(|i| {
                let n = all[*i].node;
                n["ref_id"].is_string()
                    && self::role(n) == role
                    && string(&n["name"]).trim().to_lowercase() == name
            })
            .collect();
        let labels = by_part(&all, &members, &name)
            .or_else(|| by_order(&all, &members, &name))
            .unwrap_or_default();
        for i in group {
            let at = controls[i]["ref"].as_str().and_then(|r| place.get(r));
            if let Some(text) = at.and_then(|at| labels.get(at)) {
                controls[i]["row"] = json!(text);
            }
        }
    }
}
type Labels = HashMap<usize, String>;

/// Each twin sits in a part of the window of its own: a table row, a card, a list item.
fn by_part(all: &[Node], members: &[usize], name: &str) -> Option<Labels> {
    let mut texts: Vec<(usize, Vec<String>)> = vec![];
    for (k, &m) in members.iter().enumerate() {
        let before = k.checked_sub(1).map(|k| members[k]);
        let next = members.get(k + 1);
        let alone =
            |a: usize| before.is_none_or(|b| b < a) && next.is_none_or(|n| *n >= all[a].end);
        let (mut part, mut up) = (m, all[m].parent);
        while up != part && alone(up) {
            part = up;
            up = all[up].parent;
        }
        let found = if part == m {
            vec![]
        } else {
            (part..all[part].end)
                .filter(|i| !(m..all[m].end).contains(i))
                .filter_map(|i| words(all[i].node))
                .filter(|t| t.to_lowercase() != name)
                .take(12)
                .collect()
        };
        texts.push((m, found));
    }
    let mut seen: HashMap<&String, usize> = HashMap::new();
    for (_, found) in &texts {
        for t in found.iter().collect::<HashSet<_>>() {
            *seen.entry(t).or_default() += 1;
        }
    }
    let labels: Labels = texts
        .iter()
        .filter_map(|(m, found)| Some((*m, found.iter().find(|t| seen[t] == 1)?.clone())))
        .collect();
    (!labels.is_empty()).then_some(labels)
}
/// Rows without a container, as web pages often have them: text, button, text, button. Only
/// when every twin has its text on the same side and nothing is left over on the other.
fn by_order(all: &[Node], members: &[usize], name: &str) -> Option<Labels> {
    let parent = all[members[0]].parent;
    if members.iter().any(|m| all[*m].parent != parent) {
        return None;
    }
    let texts = |from: usize, to: usize| -> Vec<String> {
        (from..to)
            .filter_map(|i| words(all[i].node))
            .filter(|t| t.to_lowercase() != name)
            .collect()
    };
    // Before the first, between each two, after the last.
    let mut gaps = vec![texts(parent + 1, members[0])];
    for pair in members.windows(2) {
        gaps.push(texts(all[pair[0]].end, pair[1]));
    }
    gaps.push(texts(all[*members.last()?].end, all[parent].end));
    let inner = &gaps[1..gaps.len() - 1];
    if inner.iter().any(Vec::is_empty) {
        return None;
    }
    let (first, last) = (gaps.first()?.is_empty(), gaps.last()?.is_empty());
    let picked: Vec<String> = match (first, last) {
        // Text first. A heading above the list adds words to the first gap only.
        (false, true) => {
            let own = &gaps[..gaps.len() - 1];
            let n = own.iter().map(Vec::len).min()?;
            own.iter().map(|g| g[g.len() - n].clone()).collect()
        }
        (true, false) => gaps[1..].iter().map(|g| g[0].clone()).collect(),
        _ => return None,
    };
    if picked.iter().collect::<HashSet<_>>().len() != picked.len() {
        return None;
    }
    Some(members.iter().copied().zip(picked).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn n(role: &str, name: &str) -> V {
        json!({"role":role,"name":name})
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
    #[test]
    fn each_twin_gets_the_text_of_its_own_row() {
        let row = |text: &str, id| {
            let state = n("statictext", "Due soon");
            within(
                "group",
                vec![
                    n("statictext", text),
                    state,
                    b("Done", id),
                    b("Delete", id + 1),
                ],
            )
        };
        let list = within(
            "list",
            vec![row("Buy stamps", 1), row("Pay rent", 3), row("Call", 5)],
        );
        let tree = within("window", vec![n("heading", "Tasks"), list, b("Delete", 9)]);
        assert_eq!(
            rows(&tree),
            [
                json!("Buy stamps"),
                json!("Pay rent"),
                json!("Call"),
                V::Null
            ]
        );
    }
    #[test]
    fn flat_lists_count_only_when_they_settle_it() {
        let t = |s: &str| n("statictext", s);
        let (d1, d2) = (b("Delete", 1), b("Delete", 2));
        let flat = |c: Vec<V>| rows(&within("webarea", c));
        assert_eq!(
            flat(vec![
                t("Tasks"),
                t("Rent"),
                b("Done", 7),
                d1.clone(),
                t("Bank"),
                b("Done", 8),
                d2.clone()
            ]),
            [json!("Rent"), json!("Bank")]
        );
        assert_eq!(
            flat(vec![d1.clone(), t("Rent"), d2.clone(), t("Bank")]),
            [json!("Rent"), json!("Bank")]
        );
        // Text on both sides, none in between, or twice the same: no answer is better.
        for c in [
            vec![t("Rent"), d1.clone(), t("Bank"), d2.clone(), t("Footer")],
            vec![t("Rent"), d1.clone(), d2.clone()],
            vec![t("Rent"), d1.clone(), t("Rent"), d2.clone()],
        ] {
            assert_eq!(flat(c), [V::Null, V::Null]);
        }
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
