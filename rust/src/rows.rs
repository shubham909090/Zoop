//! Five buttons named "Delete" look the same in a list. Each one here gets the text of the part
//! of the window that is its own, so an agent can tell them apart: `button "Delete"
//! row="Pay rent"`. The label says everything found in that part, so it cannot name another
//! row by mistake. Where the layout gives a button no part of its own, there is no label.
use crate::*;
use std::collections::HashSet;

const LONGEST: usize = 60;
/// A part with more texts than this is a section, not a row.
const TEXTS: usize = 12;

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
        let labels = by_part(&all, &members, &name);
        for i in group {
            let at = controls[i]["ref"].as_str().and_then(|r| place.get(r));
            if let Some(text) = at.and_then(|at| labels.get(at)) {
                controls[i]["row"] = json!(text);
            }
        }
    }
}
type Labels = HashMap<usize, String>;

/// Each twin sits in a part of the window of its own: a table row, a card, a list item. The
/// smallest one with text in it is the row; it grows only while two rows read the same.
fn by_part(all: &[Node], members: &[usize], name: &str) -> Labels {
    // The parts around each twin with no other twin inside, smallest first.
    let parts: Vec<Vec<HashSet<usize>>> = members
        .iter()
        .enumerate()
        .map(|(k, &m)| {
            let before = k.checked_sub(1).map(|k| members[k]);
            let next = members.get(k + 1);
            let (mut found, mut at) = (vec![], m);
            while all[at].parent != at {
                at = all[at].parent;
                let end = all[at].end;
                let alone = before.is_none_or(|b| b < at) && next.is_none_or(|n| *n >= end);
                // With a private field in it, the label would not say everything.
                if !alone || (at..end).any(|i| all[i].node.is_null()) {
                    break;
                }
                let texts: HashSet<usize> = (at..end)
                    .filter(|i| !(m..all[m].end).contains(i))
                    .filter(|i| words(all[*i].node).is_some_and(|t| t.to_lowercase() != name))
                    .collect();
                if texts.len() > TEXTS {
                    break;
                }
                if !texts.is_empty() && found.last() != Some(&texts) {
                    found.push(texts);
                }
            }
            found
        })
        .collect();
    let label = |texts: &HashSet<usize>, skip: &HashSet<String>| -> String {
        let mut order: Vec<usize> = texts.iter().copied().collect();
        order.sort_unstable();
        let mut list: Vec<String> = vec![];
        for i in order {
            let Some(t) = words(all[i].node) else {
                continue;
            };
            let button = role(all[i].node).contains("button");
            if !(button && skip.contains(&t)) && !list.iter().any(|l| l.contains(&t)) {
                list.push(t);
            }
        }
        let text = list.join(" · ");
        if text.chars().count() > LONGEST {
            text.chars().take(LONGEST).collect::<String>() + "…"
        } else {
            text
        }
    };
    let none = HashSet::new();
    let mut size = vec![0; members.len()];
    loop {
        let labels: Vec<String> = parts
            .iter()
            .zip(&size)
            .map(|(p, s)| p.get(*s).map(|t| label(t, &none)).unwrap_or_default())
            .collect();
        let settled = |i: usize| {
            !labels[i].is_empty() && labels.iter().filter(|l| **l == labels[i]).count() == 1
        };
        let grow: Vec<usize> = (0..members.len())
            .filter(|i| !settled(*i) && size[*i] + 1 < parts[*i].len())
            .collect();
        if grow.is_empty() {
            // Buttons that every row has, like Edit and Done, tell nothing.
            let rows: Vec<&HashSet<usize>> = parts
                .iter()
                .zip(&size)
                .filter_map(|(p, s)| p.get(*s))
                .collect();
            let buttons = |texts: &HashSet<usize>| -> HashSet<String> {
                let own = texts.iter().map(|i| all[*i].node);
                own.filter(|n| role(n).contains("button"))
                    .filter_map(words)
                    .collect()
            };
            let mut every = rows.first().map(|t| buttons(t)).unwrap_or_default();
            for t in &rows {
                let own = buttons(t);
                every.retain(|b| own.contains(b));
            }
            return (0..members.len())
                .filter(|i| settled(*i))
                .map(|i| (members[i], label(&parts[i][size[i]], &every)))
                .filter(|(_, l)| !l.is_empty())
                .collect();
        }
        for i in grow {
            size[i] += 1;
        }
    }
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
    fn t(s: &str) -> V {
        n("statictext", s)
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
    fn a_row_that_reads_the_same_says_more() {
        let card = |title: &str, id| {
            let foot = within("group", vec![t("2 comments"), b("Delete", id)]);
            within("group", vec![t(title), foot])
        };
        let tree = within("window", vec![card("Rent", 1), card("Bank", 2)]);
        assert_eq!(rows(&tree), ["Rent · 2 comments", "Bank · 2 comments"]);
        // A title is often said again by the text inside it. Once is enough.
        let row = |title: &str, id| {
            let long = n("button", &format!("{title}, 3 new"));
            within("group", vec![long, t(title), b("Delete", id)])
        };
        let tree = within("window", vec![row("Rent", 1), row("Bank", 2)]);
        assert_eq!(rows(&tree), ["Rent, 3 new", "Bank, 3 new"]);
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
