// SPDX-License-Identifier: Apache-2.0
//! Constraint proofs are scoped to one execution. In particular a cached
//! mapping does not remember a constraint that DDL might have dropped.

use super::*;

#[derive(Default, Clone)]
pub(super) struct Keys {
    unique: HashMap<String, Vec<String>>,
    pub(super) not_null: FxHashSet<String>,
}

impl Keys {
    fn covers(&self, mut known: impl FnMut(&str) -> bool) -> bool {
        self.unique.values().any(|key| key.iter().all(|name| known(name)))
    }
}

impl Scan {
    // Only a plain qualified relation can inherit catalog facts. A view,
    // an arbitrary subquery or an inherited scan may multiply a row.
    fn relation(&self) -> Option<&str> {
        let name = self.sql.strip_prefix("SELECT * FROM ")?;
        let (schema, table) = name.split_once('.')?;
        for part in [schema, table] {
            if !matches!(part.as_bytes().first(), Some(b'a'..=b'z' | b'_'))
                || !part.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
            {
                return None;
            }
        }
        Some(name)
    }

    // Every term component is either bound to a constant or part of
    // the full solution. The join rejects NULL for each of them, so
    // uniqueness also holds for nullable UNIQUE keys.
    pub(super) fn unique(&self) -> bool {
        self.keys.covers(|name| self.constants.iter().any(|(c, _)| c.name == name)
            || self.bindings.iter().any(|b| b.cols.iter().any(|c| c.name == name)))
    }

    fn same_row(&self, other: &Self) -> bool {
        self.sql == other.sql && self.keys.covers(|name| {
            self.constants.iter().any(|pair| pair.0.name == name && other.constants.contains(pair))
                || self.bindings.iter().any(|a| other.bindings.iter().any(|b| {
                    a.var == b.var && a.shape == b.shape
                        && a.cols.iter().zip(&b.cols).any(|(x, y)| x == y && x.name == name)
                }))
        })
    }
}

pub(super) fn simplify(host: &Host, scans: &mut Vec<Scan>) -> EResult<()> {
    let mut names = Vec::new();
    for scan in scans.iter() {
        if let Some(name) = scan.relation() {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    if names.is_empty() {
        return Ok(());
    }
    // Parse references to the same relations to acquire AccessShareLock
    // before trusting their constraints. Never reuse the result across calls.
    let locks = names.iter().enumerate()
        .map(|(i, name)| format!("l{i} AS (SELECT 1 FROM {name})"))
        .collect::<Vec<_>>().join(", ");
    let rels = names.iter().enumerate()
        .map(|(i, name)| format!("({i}, '{name}'::pg_catalog.regclass)"))
        .collect::<Vec<_>>().join(", ");
    let sql = format!(
        "WITH {locks}
         SELECT v.i, c.oid, c.contype, a.attname
         FROM (VALUES {rels}) v(i, id)
         JOIN pg_catalog.pg_class t ON t.oid = v.id
         JOIN pg_catalog.pg_constraint c ON c.conrelid = t.oid
         CROSS JOIN LATERAL pg_catalog.unnest(c.conkey) k(num)
         JOIN pg_catalog.pg_attribute a ON a.attrelid = t.oid AND a.attnum = k.num
         WHERE t.relkind = 'r' AND NOT t.relhassubclass AND NOT t.relrowsecurity
           AND c.contype IN ('p','u','n') AND c.convalidated AND c.conenforced
           AND NOT c.condeferrable AND NOT c.conperiod");
    let mut facts = vec![Keys::default(); names.len()];
    for row in host.sql_open(&sql, &[], 0)? {
        let row = row?;
        let [Some(i), Some(id), Some(kind), Some(col)] = row.as_slice() else {
            return Err(EngineError::internal("missing constraint metadata"));
        };
        let keys = i.parse::<usize>().ok().and_then(|i| facts.get_mut(i))
            .ok_or_else(|| EngineError::internal("invalid relation number"))?;
        if kind == "n" {
            keys.not_null.insert(col.clone());
        } else {
            keys.unique.entry(id.clone()).or_default().push(col.clone());
        }
    }
    let facts: HashMap<_, _> = names.into_iter().map(str::to_owned).zip(facts).collect();
    let mut reduced: Vec<Scan> = Vec::new();
    for mut scan in scans.drain(..) {
        if let Some(keys) = scan.relation().and_then(|name| facts.get(name)) {
            scan.keys = keys.clone();
        }
        if let Some(old) = reduced.iter_mut().find(|s| s.same_row(&scan)) {
            old.bindings.append(&mut scan.bindings);
            old.constants.append(&mut scan.constants);
        } else {
            reduced.push(scan);
        }
    }
    *scans = reduced;
    Ok(())
}
