// SPDX-License-Identifier: Apache-2.0
//! Conditions over known RDF types. Decline mixed types and expressions
//! whose comparison, errors or unbound values would change in SQL.

use super::*;
use percent_encoding::percent_decode_str;
use spargebra::term::GroundTerm;

impl Shape {
    fn parameters(&self, term: &Term, params: &mut Vec<String>, base: usize) -> Option<Vec<String>> {
        let mut out = Vec::new();
        let mut bind = |kind: Kind, value: &str| -> Option<()> {
            if value.contains('\0') {
                return None;
            }
            let cast = match kind {
                Kind::Integer => {
                    if value.parse::<i64>().ok()?.to_string() != value {
                        return None;
                    }
                    "bigint"
                }
                Kind::Text => "text",
            };
            params.push(value.to_owned());
            out.push(format!("${}::{cast}", base + params.len()));
            Some(())
        };
        match (self, term) {
            (Self::Literal(kind), Term::Literal(l)) => {
                let expected = match kind {
                    Kind::Integer => xsd::INTEGER,
                    Kind::Text => xsd::STRING,
                };
                if *l.datatype() != expected {
                    return None;
                }
                bind(*kind, l.value())?;
            }
            (Self::Iri(parts), Term::NamedNode(n)) => {
                let mut rest = n.as_str();
                for (i, p) in parts.iter().enumerate() {
                    match p {
                        Piece::Fixed(s) => rest = rest.strip_prefix(s.as_str())?,
                        Piece::Slot(kind) => {
                            let end = match parts.get(i + 1) {
                                Some(Piece::Fixed(s)) if s.starts_with('/') => rest.find('/')?,
                                None => rest.len(),
                                _ => return None,
                            };
                            let (encoded, tail) = rest.split_at(end);
                            let value = percent_decode_str(encoded).decode_utf8().ok()?;
                            let mut check = String::new();
                            eval::iri_safe(&value, &mut check);
                            if check != encoded {
                                return None;
                            }
                            bind(*kind, &value)?;
                            rest = tail;
                        }
                    }
                }
                if !rest.is_empty() {
                    return None;
                }
            }
            _ => return None,
        }
        Some(out)
    }
}

fn operand(field: &Field, expr: &Expression, params: &mut Vec<String>, base: usize) -> Option<String> {
    let term = match expr {
        Expression::Literal(l) => Term::Literal(l.clone()),
        Expression::NamedNode(n) => Term::NamedNode(n.clone()),
        _ => return None,
    };
    Some(format!("({})", field.shape.parameters(&term, params, base)?.join(", ")))
}

fn condition(expr: &Expression, fields: &[Field], params: &mut Vec<String>, base: usize) -> Option<String> {
    use Expression as X;
    let field = |v: &Variable| fields.iter().find(|f| f.var == *v);
    Some(match expr {
        X::And(a, b) | X::Or(a, b) => {
            let op = if matches!(expr, X::And(..)) { "AND" } else { "OR" };
            let left = condition(a, fields, params, base)?;
            let right = condition(b, fields, params, base)?;
            format!("({left} {op} {right})")
        }
        X::Bound(v) => format!("{} IS NOT NULL", field(v)?.columns.first()?),
        X::In(left, list) if !list.is_empty() && list.len() <= MAX_VALUES => {
            let X::Variable(v) = left.as_ref() else { return None };
            let f = field(v)?;
            let args = list.iter().map(|x| operand(f, x, params, base)).collect::<Option<Vec<_>>>()?;
            format!("({}) IN ({})", f.columns.join(", "), args.join(", "))
        }
        X::FunctionCall(name, args) => {
            let [left, right] = args.as_slice() else { return None };
            let (v, constant, reverse) = match (left, right) {
                (X::Variable(v), c) => (v, c, false),
                (c, X::Variable(v)) => (v, c, true),
                _ => return None,
            };
            let f = field(v)?;
            let op = if *name == sparql::EQUALS || *name == sparql::SAME_TERM || *name == sparql::RDF_TERM_EQUAL {
                "="
            } else if *name == sparql::NOT_EQUALS {
                "<>"
            } else if !matches!(f.shape, Shape::Literal(_)) {
                return None;
            } else if *name == sparql::LESS_THAN {
                "<"
            } else if *name == sparql::LESS_THAN_OR_EQUAL {
                "<="
            } else if *name == sparql::GREATER_THAN {
                ">"
            } else if *name == sparql::GREATER_THAN_OR_EQUAL {
                ">="
            } else {
                return None;
            };
            let col = format!("({})", f.columns.join(", "));
            let val = operand(f, constant, params, base)?;
            if reverse { format!("{val} {op} {col}") } else { format!("{col} {op} {val}") }
        }
        _ => return None,
    })
}

impl Query {
    pub(super) fn filter(mut self, expr: &Expression, base: usize) -> Option<Self> {
        let test = condition(expr, &self.fields, &mut self.params, base)?;
        self.sql = format!("SELECT * FROM ({}) AS filtered WHERE {test}", self.sql);
        Some(self)
    }

    // Join the entire VALUES relation to preserve repeated rows and
    // correlations between columns. All its variables must already be bound.
    pub(super) fn values(mut self, vars: &[Variable], rows: &[Vec<Option<GroundTerm>>], base: usize) -> Option<Self> {
        if rows.is_empty() || vars.is_empty() || rows.len().checked_mul(vars.len())? > MAX_VALUES {
            return None;
        }
        let fields = vars.iter().map(|v| self.fields.iter().find(|f| f.var == *v && !f.nullable))
            .collect::<Option<Vec<_>>>()?;
        let columns: Vec<_> = fields.iter().flat_map(|f| &f.columns).collect();
        let mut tuples = Vec::new();
        for row in rows {
            if row.len() != vars.len() {
                return None;
            }
            let mut cells = Vec::new();
            for (cell, f) in row.iter().zip(&fields) {
                let term = Term::from(cell.clone()?);
                cells.extend(f.shape.parameters(&term, &mut self.params, base)?);
            }
            tuples.push(format!("({})", cells.join(", ")));
        }
        let names: Vec<_> = (0..columns.len()).map(|i| format!("k{i}")).collect();
        let tests = columns.iter().zip(&names).map(|(c, k)| format!("q.{c} = t.{k}")).collect();
        self.sql = format!("SELECT q.* FROM ({}) AS q JOIN (VALUES {}) AS t({}) ON {}",
            self.sql, tuples.join(", "), names.join(", "), and(tests));
        Some(self)
    }
}
