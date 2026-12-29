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
