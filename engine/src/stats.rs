// SPDX-License-Identifier: Apache-2.0
//! The optimizer's estimates (docs/design.md §2.4): sparopt orders a query's
//! joins, and chooses between nested loops and hash joins, by the quads it
//! expects of each pattern, which spareval asks the dataset for
//! through QueryableDataset (dataset.rs). The store's quads are counted up
//! to STORE_COUNT, then estimated by PostgreSQL's planner. The mappings'
//! estimates come from plans of their SQL (r2rml/eval.rs). kb.statistics =
//! off leaves sparopt to the query's shape.

use std::sync::atomic::{AtomicBool, Ordering};

use oxrdf::GraphName;
use rustc_hash::FxHashSet;
use spareval::QueryableDataset;
use spargebra::algebra::{PropertyPathExpression as Path, QueryExpression};
use spargebra::term::{NamedNodePattern, TermPattern};

use crate::dataset::KbDataset;
use crate::error::EResult;
use crate::host::{Graphs, Host};
use crate::key::{self, DEFAULT_GRAPH, Key};

static ENABLED: AtomicBool = AtomicBool::new(true);

/// kb.statistics, as the call's configuration has it
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// sparopt currently compares a fixed estimate for a path with the store's
/// measured triple count. For a join of just a constant-ended p* or p+ and
/// a triple, the path reaches at most one node per edge plus its starting
/// node. When that is smaller, start there and probe the triple's index.
/// Only the join order is prescribed. No estimate limits the results.
pub fn plan_path_join(mut expr: &mut QueryExpression, dataset: &KbDataset) {
    use QueryExpression as E;
    use TermPattern::Variable;

    while let E::Project { inner, .. } | E::Group { inner, .. } | E::OrderBy { inner, .. }
        | E::Slice { inner, .. } | E::Distinct { inner } | E::Reduced { inner } = expr
    {
        expr = inner;
    }
    let E::Join { left, right } = expr else { return };
    let (path, bgp) = if matches!(**left, E::Path { .. }) { (left, right) } else { (right, left) };
    let E::Path { subject, path: steps, object } = path.as_ref() else { return };
    let var = match (subject, object) {
        (Variable(v), TermPattern::NamedNode(_)) | (TermPattern::NamedNode(_), Variable(v)) => v,
        _ => return,
    };
    let (Path::ZeroOrMorePath(step) | Path::OneOrMorePath(step)) = steps else { return };
    let Path::Link(link) = step.as_ref() else { return };
    let E::Bgp { patterns } = bgp.as_ref() else { return };
    let [triple] = patterns.as_slice() else { return };
    let (Variable(s), NamedNodePattern::NamedNode(p), Variable(o)) =
        (&triple.subject, &triple.predicate, &triple.object) else { return };
    if s == o || (s != var && o != var) {
        return;
    }
    let count = |p| dataset.quad_count(None, Some(p), None, Some(&GraphName::DefaultGraph)).value();
    if let (Some(edges), Some(rows)) = (count(link), count(p))
        && edges.saturating_add(1) < rows
    {
        *expr = E::Lateral { left: path.clone(), right: bgp.clone() };
    }
}

/// The store's quads an estimate counts; past them, the planner's estimate
const STORE_COUNT: u64 = 10_000;

/// A scan of kb.quads as SQL conditions, its keys as parameters
fn conditions(s: Option<&Key>, p: Option<&Key>, o: Option<&Key>, graphs: Graphs<'_>, params: &mut Vec<String>) -> String {
    let mut out = Vec::new();
    for (column, k) in [("s", s), ("p", p), ("o", o)] {
        if let Some(k) = k {
            params.push(key::key_text(k));
            out.push(format!("{column} = ${}::uuid", params.len()));
        }
    }
    match graphs {
        Graphs::One(g) => {
            params.push(key::key_text(g));
            out.push(format!("g = ${}::uuid", params.len()));
        }
        Graphs::Named => out.push(format!("g <> '{}'::uuid", key::key_text(&DEFAULT_GRAPH))),
        Graphs::All => (),
    }
    if out.is_empty() {
        "true".to_owned()
    } else {
        out.join(" AND ")
    }
}

/// The store's quads of a pattern
pub fn store_quads(host: &Host, s: Option<&Key>, p: Option<&Key>, o: Option<&Key>, graphs: Graphs<'_>) -> EResult<u64> {
    let mut n = 0;
    for quad in host.quads(s, p, o, graphs)? {
        quad?;
        n += 1;
        if n >= STORE_COUNT {
            let mut params = Vec::new();
            let sql = format!("SELECT 1 FROM kb.quads WHERE {}", conditions(s, p, o, graphs, &mut params));
            return Ok(n.max(host.sql_estimate(&sql, &params)? as u64));
        }
    }
    Ok(n)
}

/// A predicate's quads in the store, and their distinct subjects and objects
pub fn store_predicate(host: &Host, p: Option<&Key>, graphs: Graphs<'_>) -> EResult<(u64, u64, u64)> {
    let mut subjects: FxHashSet<Key> = FxHashSet::default();
    let mut objects: FxHashSet<Key> = FxHashSet::default();
    let mut n = 0;
    for quad in host.quads(None, p, None, graphs)? {
        let q = quad?;
        subjects.insert(q[0]);
        objects.insert(q[2]);
        n += 1;
        if n >= STORE_COUNT {
            let mut params = Vec::new();
            let cond = conditions(None, p, None, graphs, &mut params);
            let triples = host.sql_estimate(&format!("SELECT 1 FROM kb.quads WHERE {cond}"), &params)?;
            let s = host.sql_estimate(&format!("SELECT DISTINCT s FROM kb.quads WHERE {cond}"), &params)?;
            let o = host.sql_estimate(&format!("SELECT DISTINCT o FROM kb.quads WHERE {cond}"), &params)?;
            return Ok((
                n.max(triples as u64),
                (subjects.len() as u64).max(s as u64),
                (objects.len() as u64).max(o as u64),
            ));
        }
    }
    Ok((n, subjects.len() as u64, objects.len() as u64))
}

/// The store's distinct predicates, by the planner
pub fn store_predicates(host: &Host, graphs: Graphs<'_>) -> EResult<u64> {
    let mut params = Vec::new();
    let sql = format!("SELECT DISTINCT p FROM kb.quads WHERE {}", conditions(None, None, None, graphs, &mut params));
    Ok(host.sql_estimate(&sql, &params)? as u64)
}

/// The store's named graphs
pub fn store_graphs(host: &Host) -> EResult<u64> {
    let mut n = 0;
    for g in host.graphs()? {
        g?;
        n += 1;
        if n >= STORE_COUNT {
            return Ok(n.max(host.sql_estimate("SELECT 1 FROM kb.graphs", &[])? as u64));
        }
    }
    Ok(n)
}
