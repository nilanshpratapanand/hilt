//! Dependency order for mods. Not yet used by the app.

use std::collections::BTreeMap;

use crate::{Error, Result};

#[derive(Debug, Clone)]
pub struct Dep {
    pub id: String,
    pub min_version: Option<String>,
    pub optional: bool,
}

#[derive(Debug, Clone)]
pub struct Node {
    pub version: String,
    pub deps: Vec<Dep>,
}

/// Dot-separated numbers only; anything else is not comparable.
fn parts(v: &str) -> Option<Vec<u64>> {
    let mut p: Vec<u64> = v.split('.').map(|s| s.parse().ok()).collect::<Option<_>>()?;
    while p.last() == Some(&0) {
        p.pop();
    }
    Some(p)
}

/// Install order, dependencies first. Refuses missing, too old and circular ones.
pub fn order(nodes: &BTreeMap<String, Node>) -> Result<Vec<String>> {
    fn visit(id: &str, nodes: &BTreeMap<String, Node>, path: &mut Vec<String>, out: &mut Vec<String>) -> Result<()> {
        if out.iter().any(|o| o == id) {
            return Ok(());
        }
        if path.iter().any(|p| p == id) {
            return Err(Error::msg(format!("These mods require each other: {} -> {id}", path.join(" -> "))));
        }
        path.push(id.to_string());
        for d in &nodes[id].deps {
            let Some(found) = nodes.get(&d.id) else {
                if d.optional {
                    continue;
                }
                return Err(Error::msg(format!("{id} needs {}, which is missing", d.id)));
            };
            if let Some(min) = &d.min_version {
                let ok = matches!((parts(&found.version), parts(min)), (Some(have), Some(want)) if have >= want);
                if !ok {
                    return Err(Error::msg(format!("{id} needs {} {min} or newer, found {}", d.id, found.version)));
                }
            }
            visit(&d.id, nodes, path, out)?;
        }
        path.pop();
        out.push(id.to_string());
        Ok(())
    }
    let mut out = Vec::new();
    for id in nodes.keys() {
        visit(id, nodes, &mut Vec::new(), &mut out)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(version: &str, deps: &[(&str, Option<&str>, bool)]) -> Node {
        let deps = deps.iter().map(|(id, min, optional)| Dep { id: id.to_string(), min_version: min.map(str::to_string), optional: *optional }).collect();
        Node { version: version.into(), deps }
    }

    #[test]
    fn orders_and_refuses() {
        let mut n = BTreeMap::from([
            ("a".to_string(), node("1", &[("b", Some("2.0"), false), ("gone", None, true)])),
            ("b".to_string(), node("2", &[])),
        ]);
        assert_eq!(order(&n).unwrap(), ["b", "a"]);
        n.get_mut("b").unwrap().version = "1.9".into();
        assert!(order(&n).is_err());
        n.get_mut("b").unwrap().version = "2.1".into();
        n.get_mut("b").unwrap().deps = node("", &[("a", None, false)]).deps;
        assert!(order(&n).is_err());
        n.remove("b");
        assert!(order(&n).is_err());
    }
}
