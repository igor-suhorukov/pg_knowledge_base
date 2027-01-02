# Using pg_knowledge_base

[Quickstart](../README.md#try-it-with-docker) · [R2RML](#r2rml) ·
[SHACL](#validate-a-catalog-before-publication) · [Endpoint](#the-endpoint) ·
[Tracing](#traces) · [Limits](#limits) · [Build and test](#building-and-testing)

## Install a Linux release

For PostgreSQL 19 on Debian 13 (trixie), choose the files for your server
from [Releases](https://github.com/igor-suhorukov/pg_knowledge_base/releases).
Run `dpkg --print-architecture` to identify the Debian architecture.

| Server | Debian package | Linux archive |
| --- | --- | --- |
| x86-64 | `postgresql-19-pg-knowledge-base_VERSION-1_amd64.deb` | `pg_knowledge_base-VERSION-pg19-linux-x86_64.tar.gz` |
| ARM64 | `postgresql-19-pg-knowledge-base_VERSION-1_arm64.deb` | `pg_knowledge_base-VERSION-pg19-linux-arm64.tar.gz` |

Both formats include the server module, Rust engine, control file and SQL
scripts. From the download directory, install the Debian package with
`sudo apt install ./PACKAGE.deb` or extract the archive with
`sudo tar -xzf ARCHIVE.tar.gz -C /`. Substitute the downloaded filename.
The archive uses the Debian PostgreSQL directory layout under `/usr`.

For a new installation, connect as a database superuser and run
`CREATE EXTENSION pg_knowledge_base;`. For an existing installation, follow
the [upgrade steps](#install-from-source) below.

## Install from source

To use the extension on an existing PostgreSQL 19 server, build the engine
with Docker Compose v2, then install the extension and engine with PGXS.
The commands below assume a compatible Linux host with a C compiler, Make,
PostgreSQL 19 server development files and OpenSSL headers. Adjust the path
to `pg_config` for your server and run the install steps with write access
to its extension and library directories.

```sh
test/run.sh engine
make PG_CONFIG=/usr/lib/postgresql/19/bin/pg_config
make PG_CONFIG=/usr/lib/postgresql/19/bin/pg_config install
make PG_CONFIG=/usr/lib/postgresql/19/bin/pg_config install-engine \
     KB_ENGINE="$HOME/.cache/pg_accel/pg_knowledge_base/engine/lib/libkb_engine.so"
```

Run `CREATE EXTENSION` as a superuser in each database that needs it.
When upgrading, install both matching libraries, restart any server
preloading the extension and reconnect. RDF 1.2 bindings require engine
ABI 8. Existing term keys stay valid. For an extension older than 0.4,
run `ALTER EXTENSION pg_knowledge_base UPDATE TO '0.4'` in each database.

See [document functions](documents.md) to process RDF without loading it or
[extract values from XML columns](documents.md#kbxpath_value).
See [registered PostgreSQL functions](functions.md) for custom SPARQL expressions.
See [GeoSPARQL](geosparql.md) for WKT and GeoJSON queries.

## Query and update RDF from SQL

The SQL functions work without preloading the module or restarting PostgreSQL.
This example loads Turtle, reads the same data as typed rows and JSON, then
updates both ages in the current transaction.

```sql
CREATE EXTENSION IF NOT EXISTS pg_knowledge_base;

SELECT kb.load($$
@prefix ex: <http://example.com/> .
@prefix foaf: <http://xmlns.com/foaf/0.1/> .
ex:alice a foaf:Person ; foaf:name "Alice" ; foaf:age 30 ; foaf:knows ex:bob .
ex:bob a foaf:Person ; foaf:name "Bob"@en ; foaf:age 25 .
$$);

SELECT * FROM kb.sparql($$
PREFIX foaf: <http://xmlns.com/foaf/0.1/>
SELECT ?name ?age WHERE { ?p a foaf:Person ; foaf:name ?name ; foaf:age ?age } ORDER BY ?age
$$) AS t(name text, age int);
--  name  | age
-- -------+-----
--  Bob   |  25
--  Alice |  30

SELECT kb.sparql_json('PREFIX foaf: <http://xmlns.com/foaf/0.1/> SELECT ?n WHERE { ?p foaf:name ?n } ORDER BY ?n');
-- {"head": {"vars": ["n"]}, "results": {"bindings": [
--   {"n": {"type": "literal", "value": "Alice"}},
--   {"n": {"type": "literal", "value": "Bob", "xml:lang": "en"}}]}}

SELECT kb.sparql_update('PREFIX foaf: <http://xmlns.com/foaf/0.1/>
                         DELETE { ?p foaf:age ?a } INSERT { ?p foaf:age ?b }
                         WHERE { ?p foaf:age ?a BIND(?a + 1 AS ?b) }');
```

Match SQL column names to SPARQL variables and choose a compatible SQL type.
Use `jsonb` to preserve the full RDF term, including language, direction and datatype.
`ASK` returns one column named `result`. `CONSTRUCT` and `DESCRIBE` return
`subject`, `predicate` and `object`. See the [SQL reference](design.md#23-the-sql-functions)
for output formats and options.

For a large initial import, consider `kb.load_file('/data/big.nt', bulk => true)`.
[Bulk mode](design.md#26-loads-and-dumps) rebuilds all indexes on `kb.quads`
and locks the table until the transaction ends.

### Join SPARQL results with a table

```sql
CREATE TEMP TABLE salaries (name text, salary int);
INSERT INTO salaries VALUES ('Alice', 5000), ('Bob', 6000);

SELECT s.name, s.salary, t.age
FROM salaries s
JOIN kb.sparql('SELECT ?name ?age WHERE { ?p <http://xmlns.com/foaf/0.1/name> ?name ;
                                             <http://xmlns.com/foaf/0.1/age> ?age }')
     AS t(name text, age int) USING (name);
```

## R2RML

See [RML sources](rml.md) to query documents stored in PostgreSQL.

Use an R2RML mapping to query a table as RDF. Here PostgreSQL holds names
and salaries in `emp`. The RDF store holds only the relationship between
the employees. The query reads both sources in the same snapshot.

```sql
CREATE TABLE emp (id int PRIMARY KEY, name text NOT NULL, salary numeric(10, 2));
INSERT INTO emp VALUES (7, 'Alice Smith', 5000.50), (9, 'Carol', 7000);

SELECT kb.add_mapping('hr', $$
@prefix rr: <http://www.w3.org/ns/r2rml#> .
@prefix foaf: <http://xmlns.com/foaf/0.1/> .
@prefix ex: <http://example.com/hr#> .
<#Emp> rr:logicalTable [ rr:tableName "emp" ] ;
  rr:subjectMap [ rr:template "http://example.com/emp/{id}" ; rr:class foaf:Person ] ;
  rr:predicateObjectMap [ rr:predicate foaf:name ; rr:objectMap [ rr:column "name" ] ] ;
  rr:predicateObjectMap [ rr:predicate ex:salary ; rr:objectMap [ rr:column "salary" ] ] .
$$);

-- the store's triples and the table's rows in one query
SELECT kb.load('<http://example.com/emp/7> <http://xmlns.com/foaf/0.1/knows> <http://example.com/emp/9> .', 'ntriples');
SELECT * FROM kb.sparql($$
PREFIX foaf: <http://xmlns.com/foaf/0.1/> PREFIX ex: <http://example.com/hr#>
SELECT ?a ?b ?salary WHERE { ?x foaf:knows ?y . ?x foaf:name ?a . ?y foaf:name ?b ; ex:salary ?salary }
$$) AS t(a text, b text, salary numeric);
--       a      |   b   | salary
-- -------------+-------+--------
--  Alice Smith | Carol |   7000

-- the W3C Direct Mapping of tables, as a mapping
SELECT kb.add_mapping('direct', kb.direct_mapping(ARRAY['emp'::regclass], 'http://example.com/db/'));
```

The mapping translates `<http://example.com/emp/7> foaf:name ?n` into a
lookup on `id = 7`. PostgreSQL can [execute several patterns together](design.md#44-basic-graph-patterns-in-one-sql-query)
and join matching IRI templates on integer keys. Inspect the plan with
`kb.sparql_explain()`, which runs the query and returns per-node statistics.

Mapped reads use the calling role's permissions and row policies.
Only roles with write access to `kb.mappings` can add mappings.
PostgreSQL [caches compiled mappings](design.md#42-compilation) until
the mappings or the catalog change.

- Check a mapping without saving it with `kb.check_mapping()`.
- Disable it with `kb.enable_mapping('hr', false)` or remove it with `kb.drop_mapping('hr')`.
- Run `SET kb.with_mappings = off` to query only stored RDF.

## Validate a catalog before publication

`kb.shacl_validate(shapes, data_graph)` takes a Turtle shapes document and
a graph IRI or `'default'`. It reports one row per violation in the caller's
snapshot. Mapped tables follow `kb.with_mappings` and the querying role's
permissions and row policies.

This example flags a product with a missing title.

```sql
SELECT kb.load('<urn:item:1> a <urn:Product> .', graph => 'urn:catalog');

SELECT focus_node->>'value' AS item, result_path, component
FROM kb.shacl_validate($$
  @prefix sh: <http://www.w3.org/ns/shacl#> .
  <urn:ProductShape> sh:targetClass <urn:Product> ;
    sh:property [ sh:path <urn:title> ; sh:minCount 1 ] .
$$, 'urn:catalog');
```

An empty result means the graph satisfies the supplied constraints.
`focus_node` and `value_node` are SPARQL JSON terms, preserving IRIs,
blank nodes, datatypes and language tags. Count violations have a NULL
`value_node`. `source_shape` identifies the node or property shape in
Turtle notation. Use named shapes for stable identifiers across calls.
`result_path` and `component` are IRI strings. `kb.shacl_query(shapes)`
returns the generated SELECT for inspection.

The supported SHACL Core profile covers explicit node and class targets,
subjects and objects of a predicate, simple predicate paths, minCount,
maxCount, datatype and all six node kinds. Class targets include subclasses
in the chosen data graph. Datatype checks use the terms exposed by the store
(including its canonicalization of numeric literals) and check lexical
validity for the engine's supported numeric, boolean, date/time and duration
constructors. Unsupported SHACL predicates, nested property shapes and
complex paths raise an error.

## The endpoint

To accept requests from SPARQL clients, add `pg_knowledge_base` to
`shared_preload_libraries` and restart PostgreSQL. Configure the listening
addresses, TLS files and login rules for your network. For example, this
configuration listens on all interfaces and adds a login rule for a private
network.

```
# postgresql.conf
shared_preload_libraries = 'pg_knowledge_base'
kb.endpoint_listen_addresses = '*'
kb.endpoint_port = 7878
kb.endpoint_ssl_cert_file = 'server.crt'  # TLS; the server's own by default
kb.endpoint_ssl_key_file = 'server.key'

# pg_hba.conf: the endpoint's logins, as a backend's
hostssl all all 10.0.0.0/8 scram-sha-256
```

The default address list is empty, which disables the endpoint. Once the
module is preloaded, you can change the list with a configuration reload.

```sql
ALTER SYSTEM SET kb.endpoint_listen_addresses = '';   -- off
SELECT pg_reload_conf();
ALTER SYSTEM RESET kb.endpoint_listen_addresses;      -- on again, as postgresql.conf has it
SELECT pg_reload_conf();
```

Disabling the endpoint closes idle connections immediately. Active requests
finish before their connections close. The acceptor keeps running while
the module is preloaded.

Use the database name in each URL. These examples query `mydb`, insert
one triple and replace a named graph with the contents of a Turtle file.

```sh
curl -u alice -H 'Accept: application/sparql-results+json' \
     --data-urlencode 'query=SELECT * WHERE { ?s ?p ?o } LIMIT 3' https://db:7878/mydb/query
curl -u alice --data-urlencode 'update=INSERT DATA { <http://example.com/s> <http://example.com/p> 1 }' \
     https://db:7878/mydb/update
curl -u alice -X PUT -H 'Content-Type: text/turtle' --data-binary @data.ttl \
     'https://db:7878/mydb/store?graph=http://example.com/g'
```

Percent-encode the database name in the path.

| Path | Operation |
|---|---|
| `/<database>/query` | SPARQL queries or the service description on GET without `query` |
| `/<database>/update` | SPARQL updates |
| `/<database>/sparql` | Queries and updates |
| `/<database>/store`, `?default`, `?graph=<iri>`, `/<database>/store/...` | Graph Store Protocol |
| `/<database>/` | Query form |

The root path `/` returns 404. Use a separate connection for each database.
A request for a different database on the same connection returns 421.

To allow requests without credentials, set `kb.endpoint_anonymous_role`
to a role that `pg_hba.conf` trusts. Set `kb.endpoint_read_only` to refuse
writes. The endpoint allows three concurrent sessions by default. Each
session and the acceptor need one background worker. Check
`max_worker_processes` before raising `kb.endpoint_max_sessions`.
See [server settings](design.md#27-settings).

## Traces

For OpenTelemetry tracing, preload `pg_otel_probe` with the extension.

```
# postgresql.conf, beside pg_otel_probe's own settings
shared_preload_libraries = 'pg_otel_probe, pg_knowledge_base'
kb.trace_query_text = inherit   # off, normalized (literals as ?), raw; inherit: as pg_otel_probe.query_text
kb.trace_plan = on              # plans, a traced query evaluated with statistics
```

The statement span includes `kb.sparql.calls`, `kb.sparql.operation`,
`kb.sparql.text` and `kb.sparql.plan`. Each line of the plan reports the
row count and time for one operation.

```
Project(?name, ?age) rows=2 time=0.257ms
  Sort(ASC(?age)) rows=2 time=0.246ms
    Filter((?age > ?^^<http://www.w3.org/2001/XMLSchema#integer>)) rows=2 time=0.231ms
      Lateral rows=3 time=0.218ms
        QuadPattern(?p <http://example.com/name> ?name) rows=3 time=0.155ms
        QuadPattern(?p <http://example.com/age> ?age) rows=3 time=0.037ms
```

Additional attributes include `kb.sparql.rows`, `kb.sparql.duration_ms`,
`kb.engine.memory_peak_bytes`, `kb.store.*`, `kb.r2rml.*` and `kb.load.*`.
Endpoint requests also report `kb.http.request.method`, `kb.http.route` and
`kb.http.response.status_code`. A W3C `traceparent` header connects the request
to the caller's trace. See [tracing details](design.md#28-traces).

## Limits

pg_knowledge_base 0.4 uses PostgreSQL for storage and
[Oxigraph 0.6.0-dev at `b3b209d73d7`](https://github.com/oxigraph/oxigraph/tree/b3b209d73d7d600cc34ec31e77933054c92fb540)
for SPARQL 1.1. The [engine build](../engine/Cargo.toml) also enables
Oxigraph's RDF 1.2 and SPARQL 1.2 features, including triple terms,
directional language strings, `LATERAL` and `ADJUST`.

### SPARQL and RDF

- `ASK` rejects `GROUP BY`, `HAVING`, `ORDER BY`, `LIMIT` and `OFFSET` at the
  top level. Omit `LIMIT 1` for an existence check. To test for a second
  match, use a subquery such as
  `ASK { { SELECT * WHERE { ?s ?p ?o } OFFSET 1 } }`.
- The store canonicalizes supported XML Schema values. If you load
  `"01"^^xsd:integer` and bind it to `?n`, `STR(?n)` returns `"1"`. Use
  [`kb.parse()`](documents.md#kbparse) to inspect the original spelling.
- `BNODE("a")` reuses the same blank node across solutions. Use `BNODE()`
  for a fresh node on each call.
- [GeoSPARQL](geosparql.md#supported-operations-and-limits) accepts
  two-dimensional WKT and GeoJSON in CRS84. Use PostGIS in SQL for
  coordinate transformations or spatial indexes.

### Mapped data and query plans

- An update's `WHERE` clause can read [R2RML](#r2rml) and [RML](rml.md)
  data. SPARQL updates change only stored RDF. A triple remains visible
  after `DELETE` if a mapping still produces it. Use SQL to change the
  source rows.
- Mapped tables enforce the caller's row-level security policies. The
  engine refuses direct scans of `kb.quads`, `kb.terms` or `kb.graphs`
  when row-level security applies to the caller.
- By default, Oxigraph uses [dataset estimates](design.md#24-queries) to
  plan joins and can use indexes for property paths with a known endpoint.
  With `kb.r2rml_pushdown` on, PostgreSQL can
  [execute eligible mapped joins and paths in SQL](design.md#44-basic-graph-patterns-in-one-sql-query).
  `FROM`, `FROM NAMED`, nonempty graph arrays and `kb.union_default_graph = on`
  disable this pushdown.
- PostgreSQL can also evaluate `GROUP BY`, `COUNT` (including `DISTINCT`),
  `MIN`, `MAX` and `ORDER BY` with `LIMIT` and `OFFSET` when each triple
  pattern has one applicable mapping branch and no matching stored quads.
  SQL pushdown for `MIN`, `MAX` and sorting requires integer or plain text
  values. Oxigraph handles the remaining operations, including `SUM`.
- `kb.sparql_explain()` runs the query. A plan node such as
  `Service(<urn:x-pg-knowledge-base:r2rml:0>)` runs local SQL.
  The extension does not support remote `SERVICE` queries.

### Memory and transfers

- `kb.engine_memory_limit` defaults to 1 GB per backend, independently of
  `work_mem`. The engine checks memory and cancellation at row, quad and
  callback boundaries. A large in-memory operation can exceed the limit
  before the next check.
- `kb.sparql_json()` and `kb.sparql_text()` must fit the entire result
  into one PostgreSQL value. For large results, use `kb.sparql()` for
  rows or the [HTTP endpoint](#the-endpoint) for streaming. Put `LIMIT`
  inside the SPARQL `SELECT`. PostgreSQL materializes the rows from
  `kb.sparql()` before applying an outer SQL `LIMIT`.
- In `kb.sparql_update()`, `LOAD` accepts only server files such as
  `<file:///data/items.ttl>` and requires `pg_read_server_files` privileges.
  The endpoint disables `LOAD`. Upload RDF to the graph store with `PUT`
  or `POST` instead.
- The endpoint accepts HTTP/1.0 and HTTP/1.1 requests and sends HTTP/1.1
  responses. Use TLS with HTTP Basic authentication. Each connection
  serves one database and role. `kb.endpoint_max_body` limits request
  bodies to 128 MB by default.

See [implementation limits](design.md#8-limits) for details.

## Building and testing

Run the scripts from the repository root with Docker Compose v2 and BuildKit.
The default build uses public sources, including the official PostgreSQL
19 and Rust 1.99 images, pinned GitHub repositories and PyPI packages.
The scripts build missing images and fetch dependencies automatically.

```sh
test/run.sh images      # Build the development and engine images
test/run.sh fetch       # Fetch the pinned engine dependencies
test/run.sh engine      # Build libkb_engine.so
test/run.sh all         # Run checks, build the engine and test PostgreSQL, W3C suites and HTTP
test/run.sh enginetest  # Run Rust unit tests
test/run.sh otel        # Test tracing with pg_otel_probe
test/run.sh bench       # Compare the PostgreSQL store with Oxigraph on RocksDB
```

Each command runs in a container defined in [docker/compose.yml](../docker/compose.yml).
Logs go to `~/.cache/pg_accel/pg_knowledge_base/runs`. The [CI workflow](../.github/workflows/build.yml)
runs `images`, `all` and `enginetest`. Only `otel` needs a local checkout of
`pg_otel_probe` at `KB_OTEL_PROBE_REPO`. Set `KB_OTEL=1` to include it in `all`.

### Updating Oxigraph

The engine uses eight crates from the same upstream Oxigraph commit.
To update them, change all eight `rev` values in `engine/Cargo.toml` and run
`test/run.sh fetch`. Commit the resulting `engine/Cargo.lock` with the
manifest. The build scripts fetch missing dependencies automatically, then
build offline with the lockfile. The benchmark builds the Oxigraph CLI
from the same Cargo checkout. The extension needs OpenSSL and the engine
needs Rust 1.99.

Once the optimizer APIs ship on crates.io, replace each Git dependency
with its own published version and keep its feature flags. The crates
have different version numbers. Also update `OXIGRAPH_VERSION` in
`engine/src/lib.rs` and the CLI build in `test/engine.sh` and `test/run.sh`.
The benchmark currently locates and identifies the CLI source through
the engine's Git dependencies.

### Benchmarks

Set `KB_BENCH_PRODUCTS` to change the size of the generated catalog.
See [measurements](design.md#6-measurements) for results and methodology.

For the WatDiv queries, set `KB_WATDIV_DIR` to a directory containing the
uncompressed WatDiv N-Triples dataset as `data.nt` and run `test/run.sh bench`.
It runs two instances each of L1, L4 and S3 through both HTTP endpoints and
SQL. The default workload uses the generated product catalog. Both compare
typed bindings, duplicates, ordered results, booleans and RDF graphs outside
the timed interval. WatDiv is by G. Aluç, O. Hartig, M. T. Özsu and
K. Daudjee, *Diversified Stress Testing of RDF Data Management Systems*,
ISWC 2014. [Dataset and workloads](https://dsg-uwaterloo.github.io/watdiv/).
