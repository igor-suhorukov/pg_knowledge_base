// SPDX-License-Identifier: Apache-2.0
//! Document operations independent of the PostgreSQL store and term dictionary.

use oxrdf::{GraphName, Literal, Term};
use sparesults::{QueryResultsParser, SliceQueryResultsParserOutput};
use crate::query::kb_term;
use oxrdfio::{RdfParser, RdfSerializer};
use std::io::Write;

use crate::error::{EResult, EngineError};
use crate::ffi::{KbError, KbHost, KbStr, guard};
use crate::format::require_rdf_format;
use crate::host::{Host, HostWriter};

fn parser(format: &str, base: &str) -> EResult<RdfParser> {
    let mut parser = RdfParser::from_format(require_rdf_format(format)?);
    if !base.is_empty() {
        parser = parser.with_base_iri(base)?;
    }
    Ok(parser)
}

pub unsafe extern "C" fn parse(
    host: *const KbHost,
    data: KbStr,
    format: KbStr,
    base: KbStr,
    validate_only: bool,
    err: *mut KbError,
) -> i32 {
    unsafe {
        guard(err, || {
            let host = Host::new(host)?;
            let reader = parser(format.as_str()?, base.as_str()?)?;
            for quad in reader.for_slice(data.as_bytes()) {
                host.poll()?;
                let q = quad.map_err(|e| EngineError::syntax(e.to_string()))?;
                if validate_only {
                    continue;
                }
                let graph = match q.graph_name {
                    GraphName::DefaultGraph => None,
                    g => Some(g.to_string()),
                };
                host.parsed_quad(&[
                    KbStr::from_str(&q.subject.to_string()),
                    KbStr::from_str(&q.predicate.to_string()),
                    KbStr::from_str(&q.object.to_string()),
                    graph.as_deref().map_or(KbStr::EMPTY, KbStr::from_str),
                ])?;
            }
            Ok(())
        })
    }
}

pub unsafe extern "C" fn convert(
    host: *const KbHost,
    data: KbStr,
    format: KbStr,
    target: KbStr,
    base: KbStr,
    err: *mut KbError,
) -> i32 {
    unsafe {
        guard(err, || {
            let host = Host::new(host)?;
            let reader = parser(format.as_str()?, base.as_str()?)?;
            let out_format = require_rdf_format(target.as_str()?)?;
            let mut out = HostWriter::new(host);
            let mut writer = RdfSerializer::from_format(out_format).for_writer(&mut out);
            for quad in reader.for_slice(data.as_bytes()) {
                host.poll()?;
                let q = quad.map_err(|e| EngineError::syntax(e.to_string()))?;
                if !out_format.supports_datasets() && q.graph_name != GraphName::DefaultGraph {
                    return Err(EngineError::invalid("the output format cannot represent named graphs"));
                }
                writer.serialize_quad(&q)?;
            }
            writer.finish()?;
            out.flush()?;
            Ok(())
        })
    }
}

pub unsafe extern "C" fn parse_results(
    host: *const KbHost,
    data: KbStr,
    format: KbStr,
    err: *mut KbError,
) -> i32 {
    unsafe {
        guard(err, || {
            let host = Host::new(host)?;
            let format = crate::format::require_results_format(format.as_str()?)?;
            let reader = QueryResultsParser::from_format(format);
            let syntax = |e: sparesults::QueryResultsSyntaxError| EngineError::syntax(e.to_string());
            match reader.for_slice(data.as_bytes()).map_err(syntax)? {
                SliceQueryResultsParserOutput::Boolean(value) => {
                    let term = Term::Literal(Literal::from(value));
                    host.parsed_solution(&[KbStr::from_str("result")], &[kb_term(Some(&term))])?;
                }
                SliceQueryResultsParserOutput::Solutions(rows) => {
                    let mut names = Vec::new();
                    let mut terms = Vec::new();
                    for row in rows {
                        let row = row.map_err(syntax)?;
                        names.clear();
                        terms.clear();
                        for (var, term) in row.iter() {
                            names.push(KbStr::from_str(var.as_str()));
                            terms.push(kb_term(Some(term)));
                        }
                        host.parsed_solution(&names, &terms)?;
                    }
                }
            }
            Ok(())
        })
    }
}
