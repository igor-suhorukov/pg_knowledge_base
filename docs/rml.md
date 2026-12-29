# RML sources in PostgreSQL

Version 0.3 supports a PostgreSQL-backed subset of [RML](https://rml.io/specs/rml/).
Register Turtle documents with `kb.add_mapping` and inspect the generated SQL
with `kb.check_mapping`. The existing [R2RML rules](guide.md#r2rml) for
permissions, caching, named graphs and joins apply.

A source is an existing table or view. Supply its exact name as `table`
or `schema.table` without SQL quotes. The optional `<urn:kb:column>` selects
the document column and defaults to `data`. The engine never opens paths
or URLs from a mapping. Each iterator match is one logical row. References
and template fields select values relative to the row. Missing values omit
their triples. Use `rr:datatype` to assign explicit RDF types to text values.

## JSONPath

Use a JSON, JSONB or text column and PostgreSQL SQL/JSON paths. Put
array expansion in the iterator. Each reference takes the first match.

```sql
CREATE TABLE rml_feed(payload jsonb);
INSERT INTO rml_feed VALUES ('{"items":[{"id":1,"info":{"title":"Desk"}}]}');
SELECT kb.add_mapping('items', $$
@prefix rml: <http://semweb.mmlab.be/ns/rml#> .
@prefix ql: <http://semweb.mmlab.be/ns/ql#> .
@prefix rr: <http://www.w3.org/ns/r2rml#> .
<#Items> rml:logicalSource [ rml:source "public.rml_feed" ; <urn:kb:column> "payload" ;
  rml:referenceFormulation ql:JSONPath ; rml:iterator "$.items[*]" ] ;
  rr:subjectMap [ rr:template "urn:item:{id}" ] ;
  rr:predicateObjectMap [ rr:predicate <urn:rml:title> ;
                         rr:objectMap [ rml:reference "info.title" ] ] .
$$);
SELECT * FROM kb.sparql('SELECT ?s ?label WHERE { ?s <urn:rml:title> ?label }')
    AS t(s text, label text);
```
