# Document functions

Available in [version 0.3](guide.md#install-from-source). These functions
read their arguments without accessing the RDF store, files or the network.
Use inline JSON-LD contexts. RDF input formats include Turtle, N-Triples,
N-Quads, TriG, RDF/XML, JSON-LD and N3. Use an optional absolute base IRI
to resolve relative IRIs in formats that allow them.

## kb.parse

`kb.parse(data text, format text DEFAULT 'turtle', base_iri text DEFAULT NULL)`
returns one row per input quad, including duplicates. The four text columns
match `kb.triples` and use N-Triples notation. The default graph is SQL NULL.
Blank node labels are local to a document. A syntax error aborts the statement.

```sql
SELECT subject, predicate, object, graph
FROM kb.parse('<item> <title> "Guide"@en .', 'turtle', 'https://example.org/');
```

Use this to inspect a feed before importing it. Parsing preserves lexical
forms such as `"01"^^<http://www.w3.org/2001/XMLSchema#integer>`.
The store can normalize those values on load.

## kb.convert

`kb.convert(data text, format text, target text, base_iri text DEFAULT NULL)`
parses and serializes RDF in one pass. The result must fit in a PostgreSQL
text value. To preserve named graphs, use TriG, N-Quads or JSON-LD.
Conversion to a graph-only format fails if the input contains named graphs.

```sql
SELECT kb.convert('{"@id":"urn:x","https://example.org/name":"Ana"}',
                  'jsonld', 'turtle');
SELECT kb.convert('<x> <name> "Ana" .', 'ttl', 'rdfxml', 'https://example.org/');
```

Formatting and blank node labels can change. N3 output uses Turtle syntax.

## kb.validate

`kb.validate(data text, format text DEFAULT 'turtle', base_iri text DEFAULT NULL)`
checks RDF syntax without building result rows. Malformed RDF returns false.
A NULL document or format returns NULL. Unknown formats and invalid base IRIs
raise errors. Use `kb.parse` for diagnostics and [SHACL](guide.md#validate-a-catalog-before-publication)
to check the contents of a graph against constraints.

```sql
SELECT kb.validate('<urn:s> <urn:p> "ok" .', 'nt');
SELECT kb.validate('<s> <p> "ok" .', 'ttl', 'https://example.org/');
```

## kb.parse_results

`kb.parse_results(data text, format text DEFAULT 'json')` reads SPARQL
Results JSON, XML or TSV into a set of JSONB objects. Each SELECT row maps
bound variable names to SPARQL JSON terms. An unbound variable has no key.
ASK produces one row with a boolean RDF literal under `result`. CSV lacks
the term information required to reconstruct a binding and raises an error.

```sql
SELECT row->'x'->>'value' AS label, row->'x'->>'xml:lang' AS language
FROM kb.parse_results(
    kb.sparql_text('SELECT ?x WHERE { VALUES ?x { "hello"@en } }', 'xml'),
    'xml') AS t(row);
```

## kb.delimited_rows

`kb.delimited_rows(data text, format text DEFAULT 'csv')` returns one JSONB
object per record. Supply a header with distinct, nonempty names. Values
remain strings, including empty fields and numbers with leading zeroes.
The CSV and TSV readers support double quotes, escaped quotes and embedded
line breaks. Rows with a different field count raise a syntax error.

```sql
SELECT r->>'id', r->>'title'
FROM kb.delimited_rows(E'id,title\n007,"One, two"') r;
SELECT * FROM kb.delimited_rows(E'id\ttitle\n007\tBook', 'tsv');
```
