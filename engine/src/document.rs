// SPDX-License-Identifier: Apache-2.0
//! Document operations independent of the PostgreSQL store and term dictionary.

use oxrdf::GraphName;
use oxrdfio::RdfParser;

use crate::error::{EResult, EngineError};
use crate::ffi::{KbError, KbHost, KbStr, guard};
use crate::format::require_rdf_format;
use crate::host::Host;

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
    err: *mut KbError,
) -> i32 {
    unsafe {
        guard(err, || {
            let host = Host::new(host)?;
            let reader = parser(format.as_str()?, base.as_str()?)?;
            for quad in reader.for_slice(data.as_bytes()) {
                host.poll()?;
                let q = quad.map_err(|e| EngineError::syntax(e.to_string()))?;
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
