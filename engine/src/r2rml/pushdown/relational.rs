// SPDX-License-Identifier: Apache-2.0
//! Exact joins over injective R2RML term maps. Each variable has one
//! representation throughout a basic graph pattern. SQL compares and
//! deduplicates the components before Rust constructs any RDF terms.

mod conditions;
mod keys;

use super::*;
use spargebra::algebra::{AggregateExpression as Aggregate, Expression, OrderExpression, QueryExpression as E};
use spargebra::vocab::sparql;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Integer,
    Text,
}

impl Kind {
    fn of(ctx: &Context<'_>, c: ColRef) -> Option<Self> {
        match ctx.column(c).type_oid {
            20 | 21 | 23 => Some(Self::Integer),
            25 | 1043 => Some(Self::Text),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Piece {
    Fixed(String),
    Slot(Kind),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Shape {
    Iri(Vec<Piece>),
    Literal(Kind),
}

impl Shape {
    fn of(ctx: &Context<'_>, map: &CMap) -> Option<Self> {
        match (&map.value, map.term_type) {
            (CValue::Column(c), TermType::Literal) if map.language.is_none() && map.datatype.is_none() =>
                Some(Self::Literal(Kind::of(ctx, *c)?)),
            (CValue::Template(parts), TermType::Iri) => {
                // IRI-safe encoding never emits a slash. A slash in each
                // separator makes every capture unambiguous. Substitutions
                // must be outside the authority and percent escapes.
                let CPart::Text(prefix) = parts.first()? else { return None };
                let mut pieces = Vec::new();
                let mut sample = String::new();
                let mut slots = 0;
                for (i, part) in parts.iter().enumerate() {
                    match part {
                        CPart::Text(t) => {
                            if i > 0 && i + 1 < parts.len() && !t.contains('/') {
                                return None;
                            }
                            sample.push_str(t);
                            pieces.push(Piece::Fixed(t.clone()));
                        }
                        CPart::Column(c) => {
                            if !matches!(parts.get(i - 1), Some(CPart::Text(_)))
                                || sample.ends_with('%') || matches!(sample.as_bytes(), [.., b'%', _])
                            {
                                return None;
                            }
                            sample.push('x');
                            slots += 1;
                            pieces.push(Piece::Slot(Kind::of(ctx, *c)?));
                        }
                    }
                }
                let iri = oxiri::Iri::parse(sample.as_str()).ok()?;
                let start = iri.scheme().len() + 1 + iri.authority().map_or(0, |a| a.len() + 2);
                let path = prefix.get(start..)?;
                if slots == 0 || !path.contains('/') || (iri.authority().is_none() && path == "/") {
                    return None;
                }
                Some(Self::Iri(pieces))
            }
            _ => None,
        }
    }

    // The number of slashes and any segments with no substitutions
    // are invariant. Different templates need not be disjoint.
    fn disjoint(&self, other: &Self) -> bool {
        fn segments(pieces: &[Piece]) -> Vec<Option<String>> {
            let mut parts = vec![Some(String::new())];
            for piece in pieces {
                match piece {
                    Piece::Slot(_) => *parts.last_mut().unwrap() = None,
                    Piece::Fixed(s) => {
                        let mut it = s.split('/');
                        let first = it.next().unwrap();
                        if let Some(Some(t)) = parts.last_mut() {
                            t.push_str(first);
                        }
                        parts.extend(it.map(|s| Some(s.to_owned())));
                    }
                }
            }
            parts
        }
        match (self, other) {
            (Self::Iri(a), Self::Iri(b)) => {
                let a = segments(a);
                let b = segments(b);
                a.len() != b.len() || a.iter().zip(b).any(|(x, y)|
                    matches!((x, y), (Some(l), Some(r)) if l != &r))
            }
            _ => false,
        }
    }

    fn term(&self, values: &[Option<String>]) -> Option<Term> {
        let mut values = values.iter().map(Option::as_deref);
        Some(match self {
            Self::Literal(Kind::Text) => Literal::from(values.next()??.to_owned()).into(),
            Self::Literal(Kind::Integer) =>
                Literal::new_typed_unchecked(values.next()??.to_owned(), xsd::INTEGER).into(),
            Self::Iri(parts) => {
                let mut iri = String::new();
                for part in parts {
                    match part {
                        Piece::Fixed(t) => iri.push_str(t),
                        Piece::Slot(_) => eval::iri_safe(values.next()??, &mut iri),
                    }
                }
                NamedNode::new_unchecked(iri).into()
            }
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Column {
    name: String,
    kind: Kind,
}

impl Column {
    // Equality uses the deterministic database default so matching
    // btree indexes remain usable. Ordering uses binary collation on
    // the projected text, independent of the database locale.
    fn sql(&self, index: usize) -> String {
        let col = format!("r{index}.{}", eval::quote_ident(&self.name));
        match self.kind {
            Kind::Integer => col,
            Kind::Text => format!("({col}::text COLLATE pg_catalog.\"default\")"),
        }
    }
}

struct Binding {
    var: Variable,
    shape: Shape,
    cols: Vec<Column>,
}

struct Scan {
    keys: keys::Keys,
    sql: String,
    bindings: Vec<Binding>,
    constants: Vec<(Column, String)>,
}

impl Scan {
    fn new(pattern: &Pattern, b: &Branch) -> Option<Self> {
        let ctx = b.ctx();
        if ctx.unit.parent.is_some() {
            return None;
        }
        let mut scan = Self {
            keys: keys::Keys::default(),
            sql: ctx.compiled.tables[ctx.unit.child].sql.clone(),
            bindings: Vec::new(),
            constants: Vec::new(),
        };
        for role in pattern.roles() {
            let map = b.map(role)?;
            let pos = pattern.pos[role].as_ref()?;
            if matches!(map.value, CValue::Constant(..)) && matches!(pos, Pos::Const(_)) {
                // Rewriter::pattern already compared the two RDF keys.
                continue;
            }
            let shape = Shape::of(&ctx, map)?;
            let refs = map.columns();
            let cols = refs.iter().map(|&c| Some(Column {
                name: ctx.column(c).name.clone(),
                kind: Kind::of(&ctx, c)?,
            })).collect::<Option<Vec<_>>>()?;
            match pos {
                Pos::Var(v) => scan.bindings.push(Binding { var: v.clone(), shape, cols }),
                Pos::Const(term) => {
                    // A narrowing condition alone is insufficient. Check a
                    // canonical round trip before skipping the per-row test.
                    let Bind::Columns(bound) = ctx.bind(map, term) else { return None };
                    if bound.len() != cols.len() {
                        return None;
                    }
                    let mut values = Vec::new();
                    for ((c, vs), expected) in bound.iter().zip(refs) {
                        let [v] = vs.as_slice() else { return None };
                        if *c != expected || v.contains('\0') {
                            return None;
                        }
                        let (value, _) = ctx.sql_value(*c, v)?;
                        values.push(Some(value));
                    }
                    if shape.term(&values).as_ref() != Some(term) {
                        return None;
                    }
                    for (col, value) in cols.into_iter().zip(values) {
                        scan.constants.push((col, value?));
                    }
                }
            }
        }
        Some(scan)
    }
}

#[derive(Clone)]
struct Field {
    nullable: bool,
    var: Variable,
    shape: Shape,
    columns: Vec<String>,
}

pub(crate) struct Query {
    sql: String,
    params: Vec<String>,
    fields: Vec<Field>,
}

impl Query {
    fn join(scans: &[Scan], base: usize) -> Option<Self> {
        let mut fields: Vec<Field> = Vec::new();
        let mut sources = Vec::new();
        let mut conditions = Vec::new();
        let mut params = Vec::new();
        // A semijoin must be correlated with a retained scan. Choose
        // parents after their referencing scans even in cyclic schemas.
        let mut order: Vec<_> = (0..scans.len()).collect();
        order.sort_by_cached_key(|&i| !scans.iter().any(|s| scans[i].references(s)));
        let mut retained: Vec<&Scan> = Vec::new();
        for i in order {
            let scan = &scans[i];
            let semi = retained.iter().any(|s| s.references(scan));
            let start = conditions.len();
            let source = format!("({}) AS r{i}", scan.sql);
            if !semi {
                sources.push(source.clone());
                retained.push(scan);
            }
            for (c, v) in &scan.constants {
                params.push(v.clone());
                let cast = if c.kind == Kind::Integer { "::bigint" } else { "" };
                conditions.push(format!("{} = ${}{cast}", c.sql(i), base + params.len()));
            }
            for b in &scan.bindings {
                let columns: Vec<_> = b.cols.iter().map(|c| c.sql(i)).collect();
                if let Some(prev) = fields.iter().find(|f| f.var == b.var) {
                    if prev.shape != b.shape {
                        return None;
                    }
                    for (left, right) in prev.columns.iter().zip(columns) {
                        if *left != right {
                            conditions.push(format!("{left} = {right}"));
                        }
                    }
                } else {
                    conditions.extend(columns.iter().zip(&b.cols)
                        .filter(|(_, c)| !scan.keys.not_null.contains(&c.name))
                        .map(|(c, _)| format!("{c} IS NOT NULL")));
                    fields.push(Field { nullable: false, var: b.var.clone(), shape: b.shape.clone(), columns });
                }
            }
            if semi {
                let ties = and(conditions.split_off(start));
                conditions.push(format!("EXISTS (SELECT 1 FROM {source} WHERE {ties})"));
            }
        }
        let mut projection = Vec::new();
        for f in &mut fields {
            for col in &mut f.columns {
                let alias = format!("v{}", projection.len());
                let order = if matches!(f.shape, Shape::Literal(Kind::Text)) {
                    " COLLATE pg_catalog.\"C\""
                } else {
                    ""
                };
                projection.push(format!("{col}{order} AS {alias}"));
                *col = alias;
            }
        }
        if projection.is_empty() {
            return None;
        }
        let distinct = if retained.iter().all(|s| s.unique()) { "" } else { "DISTINCT " };
        let sql = format!("SELECT {distinct}{} FROM {} WHERE {}",
            projection.join(", "), sources.join(", "), and(conditions));
        Some(Self { sql, params, fields })
    }

    // Each side has already removed duplicate RDF bindings. A solution
    // with no match gets NULL in every component contributed by the right.
    fn combine(mut self, mut other: Query, optional: bool) -> Option<Self> {
        let mut tests = Vec::new();
        let mut out = vec!["l.*".to_owned()];
        for mut field in other.fields {
            if let Some(left) = self.fields.iter().find(|f| f.var == field.var) {
                if field.shape != left.shape || left.nullable || field.nullable {
                    return None;
                }
                for (a,b) in left.columns.iter().zip(field.columns) {
                    tests.push(format!("l.{a} = r.{b}"));
                }
            } else {
                field.nullable |= optional;
                for (i, col) in field.columns.iter_mut().enumerate() {
                    let alias = format!("j{}_{}", self.fields.len(), i);
                    out.push(format!("r.{col} AS {alias}"));
                    *col = alias;
                }
                self.fields.push(field);
            }
        }
        if tests.is_empty() {
            return None;
        }
        let join = if optional { "LEFT JOIN" } else { "JOIN" };
        self.sql = format!("SELECT {} FROM ({}) AS l {join} ({}) AS r ON {}",
            out.join(", "), self.sql, other.sql, and(tests));
        self.params.append(&mut other.params);
        Some(self)
    }

    // RDF equality is component equality for each of these fields.
    // Only projected fields participate in DISTINCT.
    fn distinct(&mut self, variables: &[Variable]) -> Option<()> {
        let fields = variables.iter().map(|v| self.fields.iter().find(|f| f.var == *v).cloned())
            .collect::<Option<Vec<_>>>()?;
        let columns: Vec<_> = fields.iter().flat_map(|f| f.columns.iter().cloned()).collect();
        if columns.is_empty() {
            return None;
        }
        self.sql = format!("SELECT DISTINCT {} FROM ({}) AS projected", columns.join(", "), self.sql);
        self.fields = fields;
        Some(())
    }

    // SQL below the group already gives one row per full solution.
    // A projected variable can repeat across those rows.
    fn group(&self, vars: &[Variable], aggregates: &[(Variable, Aggregate)]) -> Option<Self> {
        let field = |var: &Variable| self.fields.iter().find(|f| &f.var == var);
        let mut fields = Vec::new();
        let mut projection = Vec::new();
        for var in vars {
            let f = field(var)?;
            projection.extend(f.columns.iter().cloned());
            fields.push(f.clone());
        }
        let group = if projection.is_empty() {
            String::new()
        } else {
            format!(" GROUP BY {}", projection.join(", "))
        };
        for (var, aggregate) in aggregates {
            let (expr, shape, nullable) = match aggregate {
                Aggregate::CountSolutions { distinct: false } =>
                    ("pg_catalog.count(*)".to_owned(), Shape::Literal(Kind::Integer), false),
                Aggregate::CountSolutions { distinct: true } => {
                    let cols: Vec<_> = self.fields.iter().flat_map(|f| f.columns.iter().cloned()).collect();
                    (format!("pg_catalog.count(DISTINCT ROW({}))", cols.join(", ")),
                        Shape::Literal(Kind::Integer), false)
                }
                Aggregate::FunctionCall { name, expr: Expression::Variable(v), distinct, scalarvals }
                    if scalarvals.is_empty() =>
                {
                    let f = field(v)?;
                    let arg = f.columns.join(", ");
                    if *name == sparql::AGG_COUNT {
                        let mut count = if *distinct {
                            format!("pg_catalog.count(DISTINCT ({arg}))")
                        } else {
                            "pg_catalog.count(*)".to_owned()
                        };
                        if f.nullable {
                            count.push_str(&format!(" FILTER (WHERE {} IS NOT NULL)", f.columns.first()?));
                        }
                        (count, Shape::Literal(Kind::Integer), false)
                    } else if matches!(f.shape, Shape::Literal(_)) {
                        let op = if *name == sparql::AGG_MIN {
                            "min"
                        } else if *name == sparql::AGG_MAX {
                            "max"
                        } else {
                            return None;
                        };
                        (format!("pg_catalog.{op}({arg})"), f.shape.clone(), true)
                    } else {
                        return None;
                    }
                }
                _ => return None,
            };
            let alias = format!("a{}", fields.len());
            projection.push(format!("{expr} AS {alias}"));
            fields.push(Field { nullable, var: var.clone(), shape, columns: vec![alias] });
        }
        if projection.is_empty() {
            return None;
        }
        let sql = format!("SELECT {} FROM ({}) AS bindings{group}", projection.join(", "), self.sql);
        Some(Self { sql, params: self.params.clone(), fields })
    }

    pub(super) fn solutions(&self, host: Host) -> EResult<QuerySolutionIter<'static>> {
        let cursor = host.sql_open(&self.sql, &self.params, 0)?;
        let variables = self.fields.iter().map(|f| f.var.clone()).collect::<Vec<_>>();
        let fields = self.fields.clone();
        let iter = cursor.map(move |row| {
            let read = || -> EResult<_> {
                host.poll()?;
                let row = row?;
                let mut at = 0;
                let mut values = Vec::new();
                for field in &fields {
                    let end = at + field.columns.len();
                    let slice = row.get(at..end).ok_or_else(|| EngineError::internal("missing SQL term columns"))?;
                    values.push(field.shape.term(slice));
                    at = end;
                }
                Ok(values)
            };
            read().map_err(|e| QueryEvaluationError::Service(Box::new(e)))
        });
        Ok(QuerySolutionIter::from_tuples(variables.into(), iter))
    }
}

// Only remove a modifier after translating the entire ordered slice.
// Projection without DISTINCT preserves multiplicity. A variable alias
// also preserves the exact sort key.
#[derive(Default)]
struct Modifiers {
    offset: u64,
    limit: Option<u64>,
    order: Vec<(Variable, bool)>,
}

impl Modifiers {
    fn read(mut e: &E) -> Option<Self> {
        let mut m = Self::default();
        if let E::Slice { inner, offset, limit } = e {
            if *offset > i64::MAX as u64 || limit.is_some_and(|n| n > i64::MAX as u64) {
                return None;
            }
            m.offset = *offset;
            m.limit = *limit;
            e = inner;
        }
        if let E::Distinct { inner } = e {
            e = inner;
        }
        if let E::Project { inner, .. } = e {
            e = inner;
        }
        if let E::OrderBy { inner, expression } = e {
            for order in expression {
                m.order.push(match order {
                    OrderExpression::Asc(Expression::Variable(v)) => (v.clone(), false),
                    OrderExpression::Desc(Expression::Variable(v)) => (v.clone(), true),
                    _ => return None,
                });
            }
            e = inner;
        }
        while let E::Extend { inner, variable, expression: Expression::Variable(from) } = e {
            for (v, _) in &mut m.order {
                if *v == *variable {
                    *v = from.clone();
                }
            }
            e = inner;
        }
        (matches!(e, E::Group { .. } | E::Graph { .. } | E::Bgp { .. })
            && (!m.order.is_empty() || m.limit.is_some() || m.offset > 0)).then_some(m)
    }

    fn apply(&self, query: &mut Query) -> bool {
        let mut keys = Vec::new();
        for (var, desc) in &self.order {
            let Some(field) = query.fields.iter().find(|f| f.var == *var) else { return false };
            if !matches!(field.shape, Shape::Literal(_)) {
                return false;
            }
            let direction = if *desc { "DESC NULLS LAST" } else { "ASC NULLS FIRST" };
            keys.push(format!("{} {direction}", field.columns[0]));
        }
        if !keys.is_empty() {
            query.sql.push_str(&format!(" ORDER BY {}", keys.join(", ")));
        }
        if let Some(limit) = self.limit {
            query.sql.push_str(&format!(" LIMIT {limit}"));
        }
        if self.offset > 0 {
            query.sql.push_str(&format!(" OFFSET {}", self.offset));
        }
        true
    }

    fn remove(e: &mut E) {
        match e {
            E::Slice { inner, .. } | E::OrderBy { inner, .. } => {
                *e = std::mem::replace(inner.as_mut(), E::Bgp { patterns: Vec::new() });
                Self::remove(e);
            }
            E::Project { inner, .. } | E::Distinct { inner } => Self::remove(inner),
            _ => (),
        }
    }
}

// Keep independent SQL subtrees when an enclosing operator stays in
// spareval. Do not detach a named graph from its input, or cross a
// correlated or remote evaluation boundary. Typed services have a
// separate namespace so the general planner cannot extend their cores.
pub(super) fn children(e: &mut E, rewriter: &Rewriter<'_>, plans: &mut Vec<Plan>) -> EResult<()> {
    let mut visit = |child: &mut E| {
        if let Some(q) = rewrite(child, rewriter, plans.len())? {
            plans.push(Plan::Relational(Rc::new(q)));
            Ok(())
        } else {
            children(child, rewriter, plans)
        }
    };
    match e {
        E::Join { left, right } | E::LeftJoin { left, right, .. }
        | E::Union { left, right } | E::Minus { left, right } => {
            visit(left)?;
            visit(right)
        }
        E::Filter { inner, .. } | E::Group { inner, .. } | E::Reduced { inner }
        | E::Slice { inner, .. } | E::Distinct { inner } => visit(inner),
        E::Extend { inner, .. } | E::Project { inner, .. } | E::OrderBy { inner, .. } =>
            children(inner, rewriter, plans),
        _ => Ok(()),
    }
}

pub(super) fn rewrite(expression: &mut E, rewriter: &Rewriter<'_>, id: usize) -> EResult<Option<Query>> {
    let modifiers = Modifiers::read(expression);
    let mut body = &mut *expression;
    let mut project = None;
    let mut ordered = false;
    // Keep the projection in the algebra so spareval exposes its original
    // variable order. Only cross the outermost slice.
    if let E::Slice { inner, .. } = body {
        body = inner;
    }
    if let E::Distinct { inner } = body {
        let E::Project { variables, inner: input } = inner.as_ref() else { return Ok(None) };
        if !matches!(input.as_ref(), E::Graph { .. } | E::Bgp { .. } | E::OrderBy { .. } | E::Join { .. } | E::LeftJoin { .. } | E::Filter { .. }) {
            return Ok(None);
        }
        ordered = matches!(input.as_ref(), E::OrderBy { .. });
        project = Some(variables.clone());
        body = inner;
    }
    while let E::Project { inner, .. } | E::Extend { inner, .. }
        | E::Slice { inner, .. } | E::OrderBy { inner, .. } = body
    {
        body = inner;
    }
    let input = match &*body {
        E::Group { inner, .. } => inner.as_ref(),
        e => e,
    };
    let single = bgp_in(input).is_some_and(|(_, triples)| triples.len() == 1);
    if single && project.is_none() && modifiers.is_none() && !matches!(body, E::Group { .. }) {
        return Ok(None);
    }
    let Some(query) = build(input, None, rewriter, 0)? else { return Ok(None) };
    let mut query = if let E::Group { variables, aggregates, .. } = &*body {
        let Some(grouped) = query.group(variables, aggregates) else { return Ok(None) };
        grouped
    } else {
        query
    };
    if let Some(variables) = &project {
        if query.distinct(variables).is_none() {
            return Ok(None);
        }
    }
    let applied = modifiers.is_some_and(|m| m.apply(&mut query));
    if !applied && project.is_some() && ordered {
        return Ok(None);
    }
    if !applied && project.is_none() && single && !matches!(body, E::Group { .. }) {
        return Ok(None);
    }
    let original = std::mem::replace(body, E::Bgp { patterns: Vec::new() });
    *body = service(format!("typed:{id}"), original);
    if applied {
        Modifiers::remove(expression);
    }
    if project.is_some() {
        let mut node = expression;
        if let E::Slice { inner, .. } = node {
            node = inner;
        }
        if let E::Distinct { inner } = node {
            *node = std::mem::replace(inner.as_mut(), E::Bgp { patterns: Vec::new() });
        }
    }
    Ok(Some(query))
}

fn build(e: &E, graph: Option<&NamedNodePattern>, rewriter: &Rewriter<'_>, base: usize) -> EResult<Option<Query>> {
    let triples = match e {
        E::Graph { name, inner } if graph.is_none() => return build(inner, Some(name), rewriter, base),
        E::Filter { inner, expr } => {
            return Ok(build(inner, graph, rewriter, base)?.and_then(|q| q.filter(expr, base)));
        }
        E::Join { left, right } | E::LeftJoin { left, right, expression: None } => {
            let optional = matches!(e, E::LeftJoin { .. });
            if !optional {
                if let (E::Values { variables, bindings }, input) | (input, E::Values { variables, bindings }) =
                    (left.as_ref(), right.as_ref())
                {
                    return Ok(build(input, graph, rewriter, base)?.and_then(|q| q.values(variables, bindings, base)));
                }
            }
            let Some(a) = build(left, graph, rewriter, base)? else { return Ok(None) };
            let Some(b) = build(right, graph, rewriter, base + a.params.len())? else { return Ok(None) };
            return Ok(a.combine(b, optional));
        }
        E::Bgp { patterns } if !patterns.is_empty() && patterns.len() <= MAX_PREDICATES => patterns,
        _ => return Ok(None),
    };
    let mut choices = Vec::new();
    for triple in triples {
        let Some(p) = rewriter.read_pattern(triple, graph, &[], false)? else { return Ok(None) };
        if p.branches.is_empty() || p.branches.len() > MAX_PREDICATES {
            return Ok(None);
        }
        let Some(branches) = p.branches.iter().map(|b| Scan::new(&p, b)).collect::<Option<Vec<_>>>() else {
            return Ok(None);
        };
        choices.push(branches);
    }
    let mut scans = Vec::new();
    let mut alternatives = Vec::new();
    for mut set in choices {
        if set.len() == 1 {
            scans.append(&mut set);
        } else {
            alternatives.push(set);
        }
    }
    for mut set in alternatives {
        set.retain(|s| !s.bindings.iter().any(|b| scans.iter().flat_map(|a| &a.bindings)
            .any(|a| a.var == b.var && a.shape.disjoint(&b.shape))));
        if set.len() != 1 {
            return Ok(None);
        }
        scans.append(&mut set);
    }
    keys::simplify(&rewriter.host, &mut scans)?;
    Ok(Query::join(&scans, base))
}
