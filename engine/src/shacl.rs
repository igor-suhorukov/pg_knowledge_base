// SPDX-License-Identifier: Apache-2.0
//! Compile the supported SHACL Core constraints into one read-only SELECT.
//! Shapes are a separate Turtle document. Only parsed RDF terms and the
//! fixed expressions below enter the query. Evaluation uses the caller's
//! selected graph, including its R2RML mappings, snapshot and privileges.

use std::collections::{HashMap, HashSet};

use oxrdf::vocab::{rdf, rdfs, xsd};
use oxrdf::{Graph, Literal, NamedNode, NamedOrBlankNode, Term, Triple};
use oxrdfio::{RdfFormat, RdfParser};

use crate::error::{EResult, EngineError};
use crate::host::Host;

const SH: &str = "http://www.w3.org/ns/shacl#";

fn sh(local: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("{SH}{local}"))
}

fn values(graph: &Graph, node: &NamedOrBlankNode, predicate: &str) -> Vec<Term> {
    graph
        .objects_for_subject_predicate(node, &sh(predicate))
        .collect()
}

fn single(graph: &Graph, node: &NamedOrBlankNode, predicate: &str) -> EResult<Option<Term>> {
    let mut terms = values(graph, node, predicate);
    if terms.len() > 1 {
        return Err(EngineError::invalid(format!(
            "{node} has several sh:{predicate} values"
        )));
    }
    Ok(terms.pop())
}

fn iri(term: Term, predicate: &str) -> EResult<NamedNode> {
    match term {
        Term::NamedNode(n) => Ok(n),
        _ => Err(EngineError::invalid(format!(
            "sh:{predicate} requires an IRI"
        ))),
    }
}

fn targets(graph: &Graph, node: &NamedOrBlankNode) -> EResult<Vec<String>> {
    let mut out = Vec::new();
    for target in values(graph, node, "targetNode") {
        if matches!(target, Term::BlankNode(_)) {
            return Err(EngineError::invalid(
                "sh:targetNode requires an IRI or a literal",
            ));
        }
        out.push(format!("VALUES ?focus_node {{ {target} }}"));
    }
    let mut classes = values(graph, node, "targetClass");
    if graph
        .objects_for_subject_predicate(node, &rdf::TYPE)
        .any(|t| t == rdfs::CLASS)
    {
        classes.push(node.clone().into());
    }
    for class in classes {
        let class = iri(class, "targetClass")?;
        out.push(format!(
            "?focus_node a/<{}>* {class} .",
            rdfs::SUB_CLASS_OF.as_str()
        ));
    }
    for (target, inverse) in [("targetSubjectsOf", false), ("targetObjectsOf", true)] {
        for predicate in values(graph, node, target) {
            let p = iri(predicate, target)?;
            out.push(if inverse {
                format!("?subject {p} ?focus_node .")
            } else {
                format!("?focus_node {p} ?object .")
            });
        }
    }
    Ok(out)
}

fn kind_filter(kind: &NamedNode) -> EResult<&'static str> {
    match kind.as_str().strip_prefix(SH) {
        Some("IRI") => Ok("!isIRI(?value_node)"),
        Some("BlankNode") => Ok("!isBlank(?value_node)"),
        Some("Literal") => Ok("!isLiteral(?value_node)"),
        Some("BlankNodeOrIRI") => Ok("isLiteral(?value_node)"),
        Some("BlankNodeOrLiteral") => Ok("isIRI(?value_node)"),
        Some("IRIOrLiteral") => Ok("isBlank(?value_node)"),
        _ => Err(EngineError::invalid(format!("unknown sh:nodeKind {kind}"))),
    }
}

fn datatype_filter(dt: &NamedNode) -> String {
    let mismatch = format!("!isLiteral(?value_node) || !sameTerm(datatype(?value_node), {dt})");
    // SPARQL casts expose ill-typed values of the engine's supported XSD
    // constructor functions. Cast the lexical string, including when the
    // incoming literal already has the requested datatype.
    if [
        xsd::BOOLEAN,
        xsd::FLOAT,
        xsd::DOUBLE,
        xsd::INTEGER,
        xsd::DECIMAL,
        xsd::DATE,
        xsd::TIME,
        xsd::DATE_TIME,
        xsd::DURATION,
        xsd::YEAR_MONTH_DURATION,
        xsd::DAY_TIME_DURATION,
    ]
    .contains(dt)
    {
        format!("BIND({dt}(STR(?value_node)) AS ?parsed) FILTER({mismatch} || !BOUND(?parsed))")
    } else {
        format!("FILTER({mismatch})")
    }
}

fn count_limit(term: Term, rule: &str) -> EResult<u64> {
    if let Term::Literal(l) = term {
        if *l.datatype() == xsd::INTEGER {
            if let Ok(n) = l.value().parse() {
                return Ok(n);
            }
        }
    }
    Err(EngineError::invalid(format!(
        "sh:{rule} expects a nonnegative xsd:integer within uint64 range"
    )))
}

fn branches(
    graph: &Graph,
    shape: &NamedOrBlankNode,
    targets: Vec<String>,
    out: &mut Vec<String>,
) -> EResult<()> {
    let path = single(graph, shape, "path")?
        .map(|t| iri(t, "path"))
        .transpose()?;
    for ty in graph.objects_for_subject_predicate(shape, &rdf::TYPE) {
        if (ty == sh("NodeShape") && path.is_some())
            || (ty == sh("PropertyShape") && path.is_none())
        {
            return Err(EngineError::invalid(format!(
                "invalid sh:path for the type of {shape}"
            )));
        }
    }
    let union = targets
        .iter()
        .map(|t| format!("{{ {t} }}"))
        .collect::<Vec<_>>()
        .join(" UNION ");
    let focus = format!("{{ SELECT DISTINCT ?focus_node WHERE {{ {union} }} }}");
    let value = match &path {
        Some(p) => format!("?focus_node {p} ?value_node ."),
        None => "BIND(?focus_node AS ?value_node)".to_owned(),
    };
    for rule in ["minCount", "maxCount", "datatype", "nodeKind"] {
        let Some(param) = single(graph, shape, rule)? else {
            continue;
        };
        let (component, body) = match rule {
            "minCount" | "maxCount" => {
                if path.is_none() {
                    return Err(EngineError::invalid(format!(
                        "sh:{rule} requires a property shape"
                    )));
                }
                let n = count_limit(param, rule)?;
                let (component, op) = if rule == "minCount" {
                    ("MinCount", "<")
                } else {
                    ("MaxCount", ">")
                };
                (
                    component,
                    format!(
                        "{{ SELECT ?focus_node WHERE {{ {focus} OPTIONAL {{ {value} }} }}
                    GROUP BY ?focus_node HAVING (COUNT(DISTINCT ?value_node) {op} {n}) }}"
                    ),
                )
            }
            "datatype" => {
                let condition = datatype_filter(&iri(param, rule)?);
                ("Datatype", format!("{focus} {value} {condition}"))
            }
            _ => {
                let condition = kind_filter(&iri(param, rule)?)?;
                ("NodeKind", format!("{focus} {value} FILTER({condition})"))
            }
        };
        if !targets.is_empty() {
            let source = Literal::new_simple_literal(shape.to_string());
            let constraint = sh(&format!("{component}ConstraintComponent"));
            let bind_path = path
                .as_ref()
                .map(|p| format!("BIND({p} AS ?result_path)"))
                .unwrap_or_default();
            out.push(format!(
                "{{ {body} BIND({source} AS ?source_shape)
                BIND({constraint} AS ?component) {bind_path} }}"
            ));
        }
    }
    Ok(())
}

pub fn compile(host: &Host, document: &str) -> EResult<String> {
    let mut graph = Graph::new();
    let mut shapes = HashSet::new();
    let mut parents: HashMap<NamedOrBlankNode, Vec<NamedOrBlankNode>> = HashMap::new();
    for (i, q) in RdfParser::from_format(RdfFormat::Turtle)
        .for_slice(document)
        .enumerate()
    {
        if i % 1024 == 0 {
            host.check_interrupts()?;
        }
        let t = Triple::from(q.map_err(|e| EngineError::syntax(e.to_string()))?);
        if !graph.insert(t.clone()) {
            continue;
        }
        if let Some(local) = t.predicate.as_str().strip_prefix(SH) {
            match local {
                "property" => {
                    let child = match &t.object {
                        Term::NamedNode(n) => NamedOrBlankNode::from(n.clone()),
                        Term::BlankNode(b) => NamedOrBlankNode::from(b.clone()),
                        _ => {
                            return Err(EngineError::invalid(
                                "sh:property requires a property shape",
                            ));
                        }
                    };
                    shapes.insert(child.clone());
                    parents.entry(child).or_default().push(t.subject.clone());
                }
                "path" | "targetNode" | "targetClass" | "targetSubjectsOf" | "targetObjectsOf"
                | "minCount" | "maxCount" | "nodeKind" | "datatype" | "name" | "description"
                | "message" | "order" => (),
                _ => {
                    return Err(EngineError::unsupported(format!(
                        "unsupported SHACL predicate sh:{local}"
                    )));
                }
            }
            shapes.insert(t.subject);
        } else if t.predicate == rdf::TYPE {
            let Term::NamedNode(ty) = &t.object else {
                continue;
            };
            let Some(local) = ty.as_str().strip_prefix(SH) else {
                continue;
            };
            if !matches!(local, "NodeShape" | "PropertyShape") {
                return Err(EngineError::unsupported(format!(
                    "unsupported SHACL type sh:{local}"
                )));
            }
            shapes.insert(t.subject);
        }
    }

    let mut queries = Vec::new();
    for shape in shapes {
        host.check_interrupts()?;
        let mut focus = targets(&graph, &shape)?;
        if let Some(nodes) = parents.get(&shape) {
            if values(&graph, &shape, "path").is_empty() {
                return Err(EngineError::invalid(format!(
                    "property shape {shape} is missing sh:path"
                )));
            }
            for parent in nodes {
                if !values(&graph, parent, "path").is_empty() {
                    return Err(EngineError::unsupported(
                        "nested property shapes are unsupported",
                    ));
                }
                focus.extend(targets(&graph, parent)?);
            }
        }
        branches(&graph, &shape, focus, &mut queries)?;
    }
    let body = if queries.is_empty() {
        "VALUES ?focus_node {}".to_owned()
    } else {
        queries.join(" UNION ")
    };
    Ok(format!(
        "SELECT DISTINCT ?focus_node ?result_path ?component ?source_shape ?value_node WHERE {{ {body} }}"
    ))
}
