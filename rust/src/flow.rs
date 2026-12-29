//! Executes under the same exclusive input guard as a batch. No step
//! accepts a pre-resolved ref, executable code or a privileged operation.
use super::*;
fn matches_scope(s: &V, v: &V) -> bool {
    ["windowId", "app", "title"]
        .iter()
        .all(|k| s.get(*k).is_none_or(|x| x == &v[*k]))
}
fn labels(v: &V) -> std::collections::BTreeSet<String> {
    v["controls"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            c["name"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(|s| s.chars().take(100).collect())
        })
        .collect()
}
fn compact(mut v: V) -> V {
    if let Some(a) = v.get_mut("controls").and_then(V::as_array_mut) {
        let n = a.len().saturating_sub(20);
        a.truncate(20);
        v["omittedControls"] = json!(n);
    }
    v
}
fn locate(s: &V, v: &V) -> Result<Option<V>> {
    ensure!(
        v["complete"] == true && v["omittedControls"].as_u64().unwrap_or(0) == 0,
        "Incomplete accessibility tree"
    );
    ensure!(
        matches_scope(s, v) && matches_scope(&s["expect"], v),
        "Window changed"
    );
    let Some(label) = s.get("name").or_else(|| s.get("text")) else {
        return Ok(Some(V::Null));
    };
    let mut matches = v["controls"]
        .as_array()
        .context("Missing controls")?
        .iter()
        .filter(|c| {
            s.get("role").is_none_or(|r| r == &c["role"])
                && if s.get("name").is_some() {
                    &c["name"] == label
                } else {
                    ["name", "description", "value"]
                        .iter()
                        .any(|k| &c[*k] == label)
                }
        });
    let result = matches.next();
    ensure!(matches.next().is_none(), "Ambiguous control");
    if let Some(c) = result {
        ensure!(
            s["expect"].get("value").is_none_or(|x| x == &c["value"]),
            "Value changed"
        );
    }
    Ok(result.cloned())
}
impl Engine {
    async fn flow_read(&self, id: &V, menu: bool) -> Result<V> {
        let v = self
            .one(&json!({"op":"snapshot","windowId":id,"menu":menu,"unseen":true}))
            .await?;
        let guard = self.fallback.lock().unwrap();
        ensure!(
            v["windowId"] == *id
                && v["ownerInputRequired"] != true
                && v["identityUnproven"] != true
                && !guard.full
                && !guard.blocked.contains(string(id)),
            "Protected or unproven window"
        );
        Ok(v)
    }
    pub(super) async fn flow(&self, r: &V) -> Result<V> {
        let steps = crate::validation::flow_steps(r)?;
        let start = Instant::now();
        let mut before = HashMap::new();
        let mut view = V::Null;
        let mut completed = 0;
        let mut acting = false;
        let mut stop = self.cancel.subscribe();
        let run = async {
            for s in steps {
                let wait = s["op"] == "waitFor";
                let timeout = s["timeoutMs"]
                    .as_u64()
                    .unwrap_or(if wait { 1500 } else { 0 });
                let deadline = Instant::now() + Duration::from_millis(timeout);
                let mut poll = 0;
                let mut target;
                loop {
                    self.check()?;
                    view = V::Null;
                    let window_only = wait && s.get("name").is_none() && s.get("text").is_none();
                    let id = if s.get("windowId").is_none() || window_only || s["gone"] == true {
                        let wins = self.one(&json!({"op":"windows"})).await?;
                        let mut found = wins["windows"]
                            .as_array()
                            .context("No inventory")?
                            .iter()
                            .filter(|w| matches_scope(s, w));
                        let id = found
                            .next()
                            .map(|w| w["windowId"].clone())
                            .unwrap_or_default();
                        ensure!(found.next().is_none(), "Ambiguous window");
                        id
                    } else {
                        s["windowId"].clone()
                    };
                    target = if id.is_null() {
                        None
                    } else if window_only && s["gone"] == true {
                        Some(V::Null)
                    } else {
                        let menu = s["menu"] == true;
                        view = self.flow_read(&id, menu).await?;
                        if !menu {
                            before
                                .entry(string(&id).to_owned())
                                .or_insert_with(|| view.clone());
                        }
                        locate(s, &view)?
                    };
                    if target.is_some() != (s["gone"] == true) {
                        break;
                    }
                    ensure!(poll < 20 && Instant::now() < deadline, "Condition not met");
                    tokio::time::sleep(
                        Duration::from_millis((40 + poll * 30).min(180))
                            .min(deadline.saturating_duration_since(Instant::now())),
                    )
                    .await;
                    poll += 1;
                }
                if !wait {
                    let c = target.context("Missing control")?;
                    let a = if s["op"] == "press" {
                        json!({"op":"press","windowId":view["windowId"],"key":s["key"]})
                    } else {
                        ensure!(c["ref"].is_string(), "No actionable reference");
                        if s["op"] == "click" {
                            json!({"op":"click","ref":c["ref"]})
                        } else {
                            json!({"op":"setValue","ref":c["ref"],"text":s["value"]})
                        }
                    };
                    acting = true;
                    let result = self.one(&a).await?;
                    ensure!(
                        result["identityChanged"] != true
                            && !matches!(
                                string(&result["delivery"]),
                                "unknown" | "not_delivered" | "delivery_uncertain"
                            ),
                        "Delivery uncertain"
                    );
                    acting = false;
                }
                completed += 1;
            }
            if steps.last().unwrap()["op"] != "waitFor" {
                let id = view["windowId"].clone();
                view = V::Null;
                match self.flow_read(&id, false).await {
                    Ok(current) => {
                        view = current;
                        ensure!(view["complete"] == true, "Incomplete accessibility tree");
                    }
                    Err(e)
                        if e.to_string().contains("Window unavailable.")
                            || e.to_string().contains("WINDOW_NOT_FOUND") =>
                    {
                        let inventory = self.one(&json!({"op":"windows"})).await?;
                        if inventory["windows"]
                            .as_array()
                            .context("No inventory")?
                            .iter()
                            .any(|w| w["windowId"] == id)
                        {
                            return Err(e);
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
            Ok::<(), anyhow::Error>(())
        };
        let outcome = tokio::select! {
          biased;
          _=stop.changed()=>bail!("Control changed. Do not replay."),
          result=tokio::time::timeout(Duration::from_secs(15),run)=>result.unwrap_or_else(|_|Err(anyhow!("Flow expired"))),
        };
        self.check()?;
        if let Err(e) = outcome {
            let mut expected = steps
                .get(completed)
                .cloned()
                .unwrap_or(json!({"op":"finalRead"}));
            expected.as_object_mut().unwrap().remove("value");
            return Ok(
                json!({"ok":false,"step":completed+1,"completed":completed,"expected":expected,"observed":e.to_string().chars().take(300).collect::<String>(),"snapshot":compact(view),"snapshotBeforeAction":acting,"next":"Inspect state. Do not replay this flow."}),
            );
        }
        // A menu-only flow never read the document first: no baseline to compare.
        let initial = before.remove(string(&view["windowId"]));
        let baseline = initial.is_some();
        let initial = initial.unwrap_or_default();
        let old = labels(&initial);
        let changed = view["controls"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, c)| {
                let old = &initial["controls"][i];
                let name = string(&c["name"]);
                (!name.is_empty()
                    && old["name"] == c["name"]
                    && old["role"] == c["role"]
                    && old["value"] != c["value"])
                    .then(|| name.chars().take(100).collect::<String>())
            })
            .take(12)
            .collect::<Vec<_>>();
        let current = labels(&view);
        Ok(
            json!({"ok":true,"completed":completed,"hostMs":start.elapsed().as_millis(),"delta":if baseline {json!({"changed":changed,"added":current.difference(&old).take(12).collect::<Vec<_>>(),"removed":old.difference(&current).take(12).collect::<Vec<_>>(),"windowClosed":view.is_null()})} else {json!({"windowClosed":view.is_null()})},"snapshot":compact(view)}),
        )
    }
}
#[test]
fn refuses_ambiguity_and_checks_value() {
    let s = json!({"op":"click","windowId":"w-1","name":"Open","expect":{"value":"ok"}});
    let ctrl = json!({"name":"Open","value":"ok","ref":"@snap:e1"});
    let mut v = json!({"windowId":"w-1","complete":true,"controls":[ctrl]});
    assert_eq!(locate(&s, &v).unwrap().unwrap()["ref"], "@snap:e1");
    v["controls"] = json!([ctrl, ctrl]);
    assert!(locate(&s, &v).is_err());
    v["controls"] = json!([{"name":"Open","value":"different"}]);
    assert!(locate(&s, &v).is_err());
    assert!(crate::validation::flow_steps(&json!({"steps":[s,{"op":"terminal"}]})).is_err());
    let menu = |step: V| crate::validation::flow_steps(&json!({ "steps": [step] })).is_ok();
    assert!(menu(
        json!({"op":"click","windowId":"w-1","name":"Delete Note","menu":true})
    ));
    assert!(!menu(
        json!({"op":"press","windowId":"w-1","key":"escape","menu":true})
    ));
    assert!(!menu(
        json!({"op":"click","windowId":"w-1","name":"Delete Note","menu":"yes"})
    ));
}
