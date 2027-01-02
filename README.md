# pg_knowledge_base

**Query your knowledge graph and PostgreSQL tables in one SQL statement.**

This extension runs [Oxigraph](https://github.com/oxigraph/oxigraph)'s
SPARQL 1.1 engine inside PostgreSQL 19. Store RDF alongside your application
data and join SPARQL results to ordinary tables. There's no second database
to run or keep in sync.

- **Skip nightly exports.** [R2RML mappings](docs/guide.md#r2rml) expose live
  rows as RDF and respect PostgreSQL permissions and row-level security.
  [RML](docs/rml.md) also reads JSON, XML, CSV, TSV and optional Parquet tables.
- **Avoid partial writes.** Commit or roll back SQL changes and SPARQL updates
  to stored RDF together. Back up both with `pg_dump`.
- **Catch errors before publishing.** [SHACL validation](docs/guide.md#validate-a-catalog-before-publication)
  returns one SQL row per violation, such as a missing title or a price stored as text.
- **Keep your SPARQL clients.** The optional [HTTP endpoint](docs/guide.md#the-endpoint)
  supports queries and updates with TLS and PostgreSQL roles.

For embedded PostgreSQL 19 in Node.js or a browser, see the [PGlite build](wasm/README.md).

## Try it with Docker

**The orders database is down. Who should you page?** The RDF graph tracks
service dependencies. The on-call schedule lives in a PostgreSQL table.

With Docker Compose v2 installed, run these commands from the repository
root to start a temporary PostgreSQL server.

```sh
test/run.sh engine
test/run.sh shell
```

Run `psql` in the container shell and paste the following SQL.

```sql
CREATE EXTENSION pg_knowledge_base;

CREATE TABLE on_call (service text PRIMARY KEY, engineer text);
INSERT INTO on_call VALUES ('orders', 'Maya'), ('checkout', 'Sam'), ('search', 'Alex');

SELECT kb.load($$
  @prefix app: <https://example.org/> .
  app:orders   app:name "orders"   ; app:dependsOn app:ordersDB .
  app:checkout app:name "checkout" ; app:dependsOn app:orders .
$$);

SELECT service, engineer
FROM kb.sparql($$
  PREFIX app: <https://example.org/>
  SELECT ?service WHERE {
    ?s app:dependsOn+ app:ordersDB ; app:name ?service .
  }
$$) AS affected(service text)
JOIN on_call USING (service)
ORDER BY service;
```

```text
 service  | engineer
----------+----------
 checkout | Sam
 orders   | Maya
```

`app:dependsOn+` follows one or more links. It finds `orders` directly and
`checkout` through `orders`. When the shift changes, update `on_call` in SQL.
The next query picks up the new contacts without reloading the graph.

## Documentation

[Linux packages](docs/guide.md#install-a-linux-release) ·
[Install from source](docs/guide.md#install-from-source) ·
[User guide](docs/guide.md) · [SQL reference](docs/design.md#23-the-sql-functions) ·
[Parse and convert RDF](docs/documents.md) · [SQL functions in SPARQL](docs/functions.md) ·
[GeoSPARQL and PostGIS](docs/geosparql.md) ·
[Benchmarks](docs/design.md#6-measurements) · [Test results](docs/design.md#7-tests-and-containers) ·
[Limitations](docs/guide.md#limits)

## License

Apache-2.0. PostgreSQL code in `src/endpoint/hba.c` retains the PostgreSQL
License. The Oxigraph ports in `engine/src/update.rs` and `engine/src/http.rs`
use Apache-2.0 under Oxigraph's MIT OR Apache-2.0 dual license.
