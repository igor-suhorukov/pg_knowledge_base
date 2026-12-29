// SPDX-License-Identifier: Apache-2.0
//! The dataset a query reads (docs/design.md §3.2): the store's quads,
//! through the host's index scans, and R2RML's virtual graphs, through SQL,
//! as one RDF dataset -- spareval's QueryableDataset, the boundary oxigraph
//! offers for a store of one's own.

use std::cell::{OnceCell, RefCell};
use std::hash::Hasher;
use std::iter::{empty, once};
use std::rc::Rc;

use oxrdf::{GraphName, NamedNode, Term};
use oxsdatatypes::Boolean;
use rustc_hash::{FxHashMap, FxHashSet};
use siphasher::sip128::{Hasher128, SipHasher13};
use spareval::{ExpressionTerm, InternalQuad, InternalTriple, QueryableDataset};
use sparopt::Precision;

use crate::error::{EResult, EngineError};
use crate::host::{Graphs, Host};
use crate::key::{self, DEFAULT_GRAPH, Key};
use crate::r2rml::VirtualGraphs;
use crate::stats;
use crate::terms::{self, Tk};

pub struct DatasetInner {
    pub host: Host,
    /// R2RML's virtual graphs, when the query reads them
    pub virt: Option<Rc<VirtualGraphs>>,
    estimates: RefCell<Estimates>,
    estimate_error: OnceCell<EngineError>,
}

// Join enumeration asks about the same pattern many times. Cache even
// unavailable estimates so each scan or SQL planning pass runs only once.
type Pattern = (Option<Term>, Option<NamedNode>, Option<Term>, Option<GraphName>);

#[derive(Default)]
struct Estimates {
    patterns: FxHashMap<Pattern, Precision<u64>>,
    predicates: FxHashMap<(Option<NamedNode>, Option<GraphName>), Option<PredicateCounts>>,
    distinct_predicates: FxHashMap<Option<GraphName>, Precision<u64>>,
    named_graphs: Option<Precision<u64>>,
}

#[derive(Clone, Copy)]
struct PredicateCounts {
    triples: u64,
    subjects: u64,
    objects: u64,
}

#[derive(Clone)]
pub struct KbDataset(pub Rc<DatasetInner>);

impl KbDataset {
    pub fn new(host: Host, virt: Option<Rc<VirtualGraphs>>) -> Self {
        Self(Rc::new(DatasetInner {
            host,
            virt,
            estimates: RefCell::default(),
            estimate_error: OnceCell::new(),
        }))
    }

    // QueryableDataset cannot return errors from statistics callbacks.
    // Keep the first failure separate from an unavailable estimate.
    fn record_estimate<T>(&self, result: EResult<Option<T>>) -> Option<T> {
        match result {
            Ok(value) => value,
            Err(e) => {
                let _ = self.0.estimate_error.set(e);
                None
            }
        }
    }

    pub fn finish_planning(&self) -> EResult<()> {
        self.0.estimates.take();
        if let Some(v) = &self.0.virt {
            v.set().finish_planning();
        }
        match self.0.estimate_error.get() {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }
}

/// The graphs a scan of the store reads for spareval's graph_name: Some(None)
/// the default graph, Some(Some(g)) one, None the named ones
fn graphs_of(graph_name: Option<Option<&Tk>>) -> Graphs<'_> {
    match graph_name {
        Some(None) => Graphs::One(&DEFAULT_GRAPH),
        Some(Some(g)) => Graphs::One(&g.key),
        None => Graphs::Named,
    }
}

type QuadIter = Box<dyn Iterator<Item = EResult<InternalQuad<Tk>>>>;

fn stored_quad(q: [Key; 4]) -> InternalQuad<Tk> {
    InternalQuad {
        subject: Tk::stored(q[0]),
        predicate: Tk::stored(q[1]),
        object: Tk::stored(q[2]),
        graph_name: if key::is_default_graph(&q[3]) {
            None
        } else {
            Some(Tk::stored(q[3]))
        },
    }
}

/// A quad's keys hashed to 128 bits, what tells quads apart where a scan
/// keeps the ones it has seen: a quarter of the keys' memory, for a scan of
/// a whole dataset
fn quad_hash(keys: &[&Key]) -> u128 {
    let mut h = SipHasher13::new();
    for k in keys {
        h.write(k.as_slice());
    }
    h.finish128().into()
}

/// The store's quads for a pattern; nothing where a bound term cannot be in
/// its place.
fn native_quads(
    host: &Host,
    subject: Option<&Tk>,
    predicate: Option<&Tk>,
    object: Option<&Tk>,
    graph_name: Option<Option<&Tk>>,
) -> QuadIter {
    if subject.is_some_and(|s| !key::is_resource(&s.key))
        || predicate.is_some_and(|p| !key::is_iri(&p.key))
        || graph_name.flatten().is_some_and(|g| !key::is_resource(&g.key))
    {
        return Box::new(empty());
    }
    let graphs = match graph_name {
        Some(None) => Graphs::One(&DEFAULT_GRAPH),
        Some(Some(g)) => Graphs::One(&g.key),
        None => Graphs::Named,
    };
    match host.quads(
        subject.map(|t| &t.key),
        predicate.map(|t| &t.key),
        object.map(|t| &t.key),
        graphs,
    ) {
        Ok(cursor) => Box::new(cursor.map(|q| q.map(stored_quad))),
        Err(e) => Box::new(once(Err(e))),
    }
}

impl QueryableDataset<'static> for KbDataset {
    type InternalTerm = Tk;
    type Error = EngineError;

    fn internal_quads_for_pattern(
        &self,
        subject: Option<&Tk>,
        predicate: Option<&Tk>,
        object: Option<&Tk>,
        graph_name: Option<Option<&Tk>>,
    ) -> impl Iterator<Item = EResult<InternalQuad<Tk>>> + use<> {
        let inner = &self.0;
        let native = native_quads(&inner.host, subject, predicate, object, graph_name);
        let Some(virt) = &inner.virt else {
            return native;
        };
        let (virtual_quads, sources) =
            virt.quads_for_pattern(&inner.host, subject, predicate, object, graph_name);
        if sources == 0 {
            return native;
        }
        // a quad two sources make is in the dataset once
        let mut seen = FxHashSet::default();
        Box::new(native.chain(virtual_quads).filter(move |q| match q {
            Ok(q) => seen.insert(quad_hash(&[
                &q.subject.key,
                &q.predicate.key,
                &q.object.key,
                q.graph_name.as_ref().map_or(&DEFAULT_GRAPH, |g| &g.key),
            ])),
            Err(_) => true,
        })) as QuadIter
    }

    /// Triples of a merge of graphs.  None, the union default graph, is
    /// every graph's -- the default graph's too -- as oxigraph's store reads
    /// it (oxigraph/lib/oxigraph/src/storage, triples_for_pattern), where
    /// spareval's own default for a dataset is the named graphs alone.
    fn internal_triples_for_pattern(
        &self,
        subject: Option<&Tk>,
        predicate: Option<&Tk>,
        object: Option<&Tk>,
        graph_names: Option<&[Option<Tk>]>,
    ) -> impl Iterator<Item = EResult<InternalTriple<Tk>>> + use<> {
        let quads: QuadIter = match graph_names {
            Some(graphs) => {
                let iters: Vec<QuadIter> = graphs
                    .iter()
                    .map(|g| {
                        Box::new(self.internal_quads_for_pattern(
                            subject,
                            predicate,
                            object,
                            Some(g.as_ref()),
                        )) as QuadIter
                    })
                    .collect();
                Box::new(iters.into_iter().flatten())
            }
            None => Box::new(
                self.internal_quads_for_pattern(subject, predicate, object, Some(None))
                    .chain(self.internal_quads_for_pattern(subject, predicate, object, None)),
            ),
        };
        let mut seen = FxHashSet::default();
        quads.map(|q| q.map(InternalTriple::from)).filter(move |t| match t {
            Ok(t) => seen.insert(quad_hash(&[&t.subject.key, &t.predicate.key, &t.object.key])),
            Err(_) => true,
        })
    }

    fn internal_named_graphs(&self) -> impl Iterator<Item = EResult<Tk>> + use<> {
        let inner = Rc::clone(&self.0);
        let mut graphs: Vec<EResult<Tk>> = Vec::new();
        let mut seen = FxHashSet::default();
        match inner.host.graphs() {
            Ok(cursor) => {
                for q in cursor {
                    match q {
                        Ok(q) => {
                            if seen.insert(q[3]) {
                                graphs.push(Ok(Tk::stored(q[3])));
                            }
                        }
                        Err(e) => {
                            graphs.push(Err(e));
                            break;
                        }
                    }
                }
            }
            Err(e) => graphs.push(Err(e)),
        }
        if let Some(virt) = &inner.virt {
            match virt.named_graphs(&inner.host) {
                Ok(names) => {
                    for g in names {
                        if seen.insert(g.key) {
                            graphs.push(Ok(g));
                        }
                    }
                }
                Err(e) => graphs.push(Err(e)),
            }
        }
        graphs.into_iter()
    }

    fn contains_internal_graph_name(&self, graph_name: &Tk) -> EResult<bool> {
        if !key::is_resource(&graph_name.key) {
            return Ok(false);
        }
        if self.0.host.graph_exists(&graph_name.key)? {
            return Ok(true);
        }
        match &self.0.virt {
            Some(virt) => virt.contains_graph(&self.0.host, graph_name),
            None => Ok(false),
        }
    }

    fn internalize_term(&self, term: Term) -> EResult<Tk> {
        Ok(Tk::from_term(term))
    }

    fn externalize_term(&self, term: Tk) -> EResult<Term> {
        terms::externalize(&self.0.host, &term)
    }

    fn externalize_expression_term(&self, term: Tk) -> EResult<ExpressionTerm> {
        if let Some(value) = key::inline_expression_term(&term.key) {
            return Ok(value);
        }
        Ok(terms::externalize(&self.0.host, &term)?.into())
    }

    fn internalize_expression_term(&self, term: ExpressionTerm) -> EResult<Tk> {
        if let Some(key) = key::expression_term_key(&term) {
            return Ok(Tk::stored(key));
        }
        Ok(Tk::from_term(term.into()))
    }

    fn internal_term_effective_boolean_value(&self, term: Tk) -> EResult<Option<bool>> {
        Ok(match term.key[0] {
            key::TAG_STRING_HASH => Some(true), // longer than an inline string: not empty
            key::TAG_STRING_SMALL
            | key::TAG_BOOLEAN
            | key::TAG_FLOAT
            | key::TAG_DOUBLE
            | key::TAG_INTEGER
            | key::TAG_DECIMAL => match key::inline_expression_term(&term.key) {
                Some(ExpressionTerm::StringLiteral(v)) => Some(!v.is_empty()),
                Some(ExpressionTerm::BooleanLiteral(v)) => Some(v.into()),
                Some(ExpressionTerm::FloatLiteral(v)) => Some(Boolean::from(v).into()),
                Some(ExpressionTerm::DoubleLiteral(v)) => Some(Boolean::from(v).into()),
                Some(ExpressionTerm::IntegerLiteral(v)) => Some(Boolean::from(v).into()),
                Some(ExpressionTerm::DecimalLiteral(v)) => Some(Boolean::from(v).into()),
                _ => None,
            },
            _ => None,
        })
    }

    fn quad_count(
        &self,
        subject: Option<&Term>,
        predicate: Option<&NamedNode>,
        object: Option<&Term>,
        graph_name: Option<&GraphName>,
    ) -> Precision<u64> {
        if subject.is_none() && object.is_none() {
            return inexact(self.predicate_counts(predicate, graph_name).map(|c| c.triples));
        }
        if !stats::enabled() {
            return Precision::Absent;
        }
        if matches!(subject, Some(Term::Literal(_))) {
            return Precision::Exact(0);
        }
        let pattern = (subject.cloned(), predicate.cloned(), object.cloned(), graph_name.cloned());
        let mut estimates = self.0.estimates.borrow_mut();
        *estimates.patterns.entry(pattern).or_insert_with(|| {
            let subject = subject.cloned().map(Tk::from_term);
            let predicate = predicate.map(|p| Tk::from_term(p.clone().into()));
            let object = object.cloned().map(Tk::from_term);
            let graph = graph_name.map(graph_term);
            inexact(self.record_estimate(self.estimate_quads(
                subject.as_ref(),
                predicate.as_ref(),
                object.as_ref(),
                graph.as_ref().map(Option::as_ref),
            )))
        })
    }

    fn distinct_subject_count(&self, predicate: Option<&NamedNode>, graph_name: Option<&GraphName>) -> Precision<u64> {
        inexact(self.predicate_counts(predicate, graph_name).map(|c| c.subjects))
    }

    fn distinct_object_count(&self, predicate: Option<&NamedNode>, graph_name: Option<&GraphName>) -> Precision<u64> {
        inexact(self.predicate_counts(predicate, graph_name).map(|c| c.objects))
    }

    fn distinct_predicate_count(&self, graph_name: Option<&GraphName>) -> Precision<u64> {
        if !stats::enabled() {
            return Precision::Absent;
        }
        let inner = &self.0;
        let mut estimates = inner.estimates.borrow_mut();
        *estimates.distinct_predicates.entry(graph_name.cloned()).or_insert_with(|| {
            let graph = graph_name.map(graph_term);
            let graphs = graphs_of(graph.as_ref().map(Option::as_ref));
            let native = stats::store_predicates(&inner.host, graphs);
            let virt = inner.virt.as_ref().map_or(0, |v| v.set().predicate_count());
            inexact(self.record_estimate(native.map(|n| Some(n.saturating_add(virt)))))
        })
    }

    fn named_graph_count(&self) -> Precision<u64> {
        if !stats::enabled() {
            return Precision::Absent;
        }
        let mut estimates = self.0.estimates.borrow_mut();
        *estimates.named_graphs.get_or_insert_with(|| inexact(self.record_estimate(self.estimate_graphs())))
    }
}

// None at the outer level means any named graph. Only an explicit
// GraphName::DefaultGraph maps to the store's default graph.
fn graph_term(graph: &GraphName) -> Option<Tk> {
    match graph {
        GraphName::DefaultGraph => None,
        GraphName::NamedNode(n) => Some(Tk::from_term(n.clone().into())),
        GraphName::BlankNode(b) => Some(Tk::from_term(b.clone().into())),
    }
}

// Planner estimates and sums across possibly overlapping sources are hints.
fn inexact(count: Option<u64>) -> Precision<u64> {
    count.map_or(Precision::Absent, Precision::Inexact)
}

impl KbDataset {
    fn estimate_quads(
        &self,
        subject: Option<&Tk>,
        predicate: Option<&Tk>,
        object: Option<&Tk>,
        graph_name: Option<Option<&Tk>>,
    ) -> EResult<Option<u64>> {
        let inner = &self.0;
        let native = stats::store_quads(
            &inner.host,
            subject.map(|t| &t.key),
            predicate.map(|t| &t.key),
            object.map(|t| &t.key),
            graphs_of(graph_name),
        )?;
        let virt = match &inner.virt {
            None => 0.0,
            Some(v) => match v.set().estimate_quads(&inner.host, subject, predicate, object, graph_name)? {
                Some(rows) => rows,
                None => return Ok(None),
            },
        };
        Ok(Some(native.saturating_add(virt.round() as u64)))
    }

    // One scan gives the predicate's total and both distinct counts,
    // including for a variable predicate (None).
    fn predicate_counts(&self, predicate: Option<&NamedNode>, graph_name: Option<&GraphName>) -> Option<PredicateCounts> {
        if !stats::enabled() {
            return None;
        }
        let key = (predicate.cloned(), graph_name.cloned());
        let mut estimates = self.0.estimates.borrow_mut();
        *estimates.predicates.entry(key).or_insert_with(|| {
            let predicate = predicate.map(|p| Tk::from_term(p.clone().into()));
            let graph = graph_name.map(graph_term);
            self.record_estimate(self.estimate_predicate(predicate.as_ref(), graph.as_ref().map(Option::as_ref)))
        })
    }

    fn estimate_predicate(
        &self,
        predicate: Option<&Tk>,
        graph_name: Option<Option<&Tk>>,
    ) -> EResult<Option<PredicateCounts>> {
        let inner = &self.0;
        let (triples, subjects, objects) =
            stats::store_predicate(&inner.host, predicate.map(|p| &p.key), graphs_of(graph_name))?;
        let (vt, vs, vo) = match &inner.virt {
            None => (0.0, 0.0, 0.0),
            Some(v) => match v.set().estimate_predicate(&inner.host, predicate, graph_name)? {
                Some(e) => e,
                None => return Ok(None),
            },
        };
        Ok(Some(PredicateCounts {
            triples: triples.saturating_add(vt.round() as u64),
            subjects: subjects.saturating_add(vs.round() as u64),
            objects: objects.saturating_add(vo.round() as u64),
        }))
    }

    fn estimate_graphs(&self) -> EResult<Option<u64>> {
        let inner = &self.0;
        let virt = match &inner.virt {
            None => 0.0,
            Some(v) => v.set().estimate_graphs(&inner.host)?,
        };
        Ok(Some(stats::store_graphs(&inner.host)?.saturating_add(virt.round() as u64)))
    }
}
