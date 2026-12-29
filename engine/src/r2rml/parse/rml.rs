// SPDX-License-Identifier: Apache-2.0
//! Translate a relation-backed RML logical source into an R2RML logical
//! table. All reads remain in the caller's snapshot and role.
use std::collections::BTreeMap;

use super::*;
use crate::r2rml::eval::quote_ident;

pub(super) fn iri(local: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("http://semweb.mmlab.be/ns/rml#{local}"))
}

fn literal(s: &str) -> String {
    format!("E'{}'", s.replace('\\', "\\\\").replace('\'', "''"))
}

fn identifier(s: &str) -> EResult<String> {
    if s.is_empty() || s.len() > 63 || s.contains('\0') {
        return Err(nonconforming("invalid RML source identifier"));
    }
    Ok(quote_ident(s))
}

#[derive(Clone, Ord, PartialOrd, Eq, PartialEq)]
enum Form {
    Relation,
    Json,
    Xml,
    Delimited(&'static str),
}

#[derive(Clone, Ord, PartialOrd, Eq, PartialEq)]
pub(super) struct Source {
    form: Form,
    pub relation: String,
    column: String,
    iterator: String,
}

impl Source {
    pub fn read(reader: &Reader<'_>, id: &NamedOrBlankNode) -> EResult<Option<Self>> {
        let Some(source) = reader.at_most_one(id, &iri("logicalSource"))? else {
            return Ok(None);
        };
        if reader.at_most_one(id, &rr("logicalTable"))?.is_some() {
            return Err(nonconforming("both rml:logicalSource and rr:logicalTable"));
        }
        let node = Reader::resource(source, "rml:logicalSource")?;
        let name = reader.string(&node, &iri("source"))?
            .ok_or_else(|| nonconforming("missing rml:source"))?;
        let relation = match name.split('.').collect::<Vec<_>>().as_slice() {
            [table] => identifier(table)?,
            [schema, table] => format!("{}.{}", identifier(schema)?, identifier(table)?),
            _ => return Err(nonconforming("rml:source must be a relation name")),
        };
        let Some(Term::NamedNode(form)) = reader.at_most_one(&node, &iri("referenceFormulation"))? else {
            return Err(nonconforming("missing RML reference formulation IRI"));
        };
        let form = match form.as_str() {
            "http://www.w3.org/ns/r2rml#SQL2008" => Form::Relation,
            "http://semweb.mmlab.be/ns/ql#JSONPath" => Form::Json,
            "http://semweb.mmlab.be/ns/ql#XPath" => Form::Xml,
            "http://semweb.mmlab.be/ns/ql#CSV" => Form::Delimited("csv"),
            "http://semweb.mmlab.be/ns/ql#TSV" => Form::Delimited("tsv"),
            _ => return Err(nonconforming(format!("unsupported RML formulation {form}"))),
        };
        let column = reader.string(&node, &NamedNode::new_unchecked("urn:kb:column"))?
            .unwrap_or_else(|| "data".into());
        let iterator = reader.string(&node, &iri("iterator"))?.unwrap_or_default();
        if matches!(form, Form::Relation | Form::Delimited(_)) {
            if !iterator.is_empty() && iterator != "row" {
                return Err(nonconforming("this source iterates over rows"));
            }
        } else if iterator.is_empty() {
            return Err(nonconforming("missing rml:iterator"));
        }
        if iterator.contains('\0') {
            return Err(nonconforming("NUL in rml:iterator"));
        }
        Ok(Some(Self { form, relation, column: identifier(&column)?, iterator }))
    }

    fn sql(&self, fields: &Fields) -> EResult<String> {
        let relation = &self.relation;
        let column = &self.column;
        let iterator = literal(&self.iterator);
        if self.form == Form::Xml {
            let mut columns = vec!["rml_row FOR ORDINALITY".to_owned()];
            for (name, alias) in fields {
                columns.push(format!("{alias} pg_catalog.text PATH {}", literal(name)));
            }
            return Ok(format!(
                "SELECT x.* FROM {relation} AS s CROSS JOIN LATERAL \
                 XMLTABLE({iterator} PASSING (s.{column}::pg_catalog.xml) COLUMNS {}) AS x",
                columns.join(", ")
            ));
        }
        let mut columns = vec!["1 AS rml_row".to_owned()];
        if self.form == Form::Relation {
            for (name, alias) in fields {
                columns.push(format!("s.{} AS {alias}", identifier(name)?));
            }
            return Ok(format!("SELECT {} FROM {relation} AS s", columns.join(", ")));
        }
        if let Form::Delimited(fmt) = self.form {
            for (name, alias) in fields {
                columns.push(format!(
                    "j.item OPERATOR(pg_catalog.->>) {} AS {alias}", literal(name)
                ));
            }
            return Ok(format!(
                "SELECT {} FROM {relation} AS s CROSS JOIN LATERAL \
                 kb.delimited_rows(s.{column}, '{fmt}') AS j(item)", columns.join(", ")
            ));
        }
        for (name, alias) in fields {
            let path = if name.starts_with('$') {
                name.clone()
            } else if name.starts_with('[') || name.starts_with('.') {
                format!("${name}")
            } else {
                format!("$.{name}")
            };
            columns.push(format!(
                "pg_catalog.jsonb_path_query_first(j.item, {}::pg_catalog.jsonpath) \
                 OPERATOR(pg_catalog.#>>) '{}' AS {alias}", literal(&path), "{}"
            ));
        }
        Ok(format!(
            "SELECT {} FROM {relation} AS s CROSS JOIN LATERAL \
             pg_catalog.jsonb_path_query(s.{column}::pg_catalog.jsonb, \
             {iterator}::pg_catalog.jsonpath) AS j(item)", columns.join(", ")
        ))
    }
}

// Generate short SQL identifiers even for long paths. Two maps of the same
// logical source must have identical SQL for joinless parent references.
type Fields = BTreeMap<String, String>;

pub(super) fn project(maps: &mut [TriplesMap], sources: &[Option<Source>]) -> EResult<()> {
    if sources.iter().all(Option::is_none) {
        return Ok(());
    }
    let mut projections = BTreeMap::<&Source, Fields>::new();
    let mut reference = |i: usize, name: &mut String| -> EResult<()> {
        if let Some(source) = &sources[i] {
            if name.is_empty() || name.contains('\0') {
                return Err(nonconforming("empty RML reference or embedded NUL"));
            }
            let fields = projections.entry(source).or_default();
            let next = fields.len();
            let key = std::mem::take(name);
            *name = fields.entry(key).or_insert_with(|| format!("rml_{next}")).clone();
        }
        Ok(())
    };
    for (i, tm) in maps.iter_mut().enumerate() {
        let mut terms = vec![&mut tm.subject];
        let mut graphs = vec![&mut tm.graphs];
        for pom in &mut tm.predicate_object_maps {
            terms.extend(&mut pom.predicates);
            graphs.push(&mut pom.graphs);
            for object in &mut pom.objects {
                match object {
                    ObjectMap::Term(term) => terms.push(term),
                    ObjectMap::Ref { parent, joins } => {
                        for (child, key) in joins {
                            reference(i, child)?;
                            reference(*parent, key)?;
                        }
                    }
                }
            }
        }
        for graph in graphs.into_iter().flatten() {
            if let GraphMap::Map(term) = graph {
                terms.push(term);
            }
        }
        for term in terms {
            match &mut term.value {
                TermMapValue::Constant(_) => (),
                TermMapValue::Column(name) => reference(i, name)?,
                TermMapValue::Template(t) => {
                    for part in &mut t.parts {
                        if let TemplatePart::Column(name) = part {
                            reference(i, name)?;
                        }
                    }
                }
            }
        }
    }
    for (map, source) in maps.iter_mut().zip(sources) {
        if let Some(source) = source {
            map.table = LogicalTable::Query(source.sql(projections.entry(source).or_default())?);
        }
    }
    Ok(())
}
