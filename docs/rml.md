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

## XPath

Use `ql:XPath` for XML documents. PostgreSQL XMLTABLE applies the iterator
to each document. An XPath reference may target an attribute, text or
a child element. Select at most one value per reference. For repeating
elements, select the elements themselves in the iterator.

```sql
CREATE TABLE rml_orders(data xml);
INSERT INTO rml_orders VALUES
 ('<orders><o id="7"><item>Pen &amp; ink</item></o><o id="9"><item>Desk</item></o></orders>');
SELECT kb.add_mapping('orders', $$
@prefix rml: <http://semweb.mmlab.be/ns/rml#> .
@prefix ql: <http://semweb.mmlab.be/ns/ql#> .
@prefix rr: <http://www.w3.org/ns/r2rml#> .
<#O> rml:logicalSource [ rml:source "rml_orders" ;
  rml:referenceFormulation ql:XPath ; rml:iterator "/orders/o" ] ;
  rr:subjectMap [ rr:template "urn:order:{@id}" ] ;
  rr:predicateObjectMap [ rr:predicate <urn:ordered> ;
                         rr:objectMap [ rml:reference "item/text()" ] ] .
$$) IS NOT NULL;
SELECT * FROM kb.sparql('SELECT ?s ?item WHERE { ?s <urn:ordered> ?item } ORDER BY ?s')
    AS t(s text, item text);
```

## CSV and TSV

Use `ql:CSV` or `ql:TSV` for a text column containing a complete document
with a header. Each document has its own header. The iterator defaults
to a row. References select exact column names from [kb.delimited_rows](documents.md#kbdelimited_rows).

```sql
CREATE TABLE rml_prices(data text);
INSERT INTO rml_prices VALUES (E'id,Name\n5,"Tea, green"');
SELECT kb.add_mapping('prices', $$
@prefix rml: <http://semweb.mmlab.be/ns/rml#> .
@prefix ql: <http://semweb.mmlab.be/ns/ql#> .
@prefix rr: <http://www.w3.org/ns/r2rml#> .
<#Price> rml:logicalSource [ rml:source "rml_prices" ; rml:referenceFormulation ql:CSV ] ;
    rr:subjectMap [ rr:template "urn:price:{id}" ] ;
    rr:predicateObjectMap [ rr:predicate <urn:product> ; rr:objectMap [ rml:reference "Name" ] ] .
$$) IS NOT NULL;
SELECT * FROM kb.sparql('SELECT ?s ?name { ?s <urn:product> ?name }') AS t(s text, name text);
```

## Optional Parquet tables

The `rr:SQL2008` formulation reads typed columns. It works with regular
tables, views and PostgreSQL table access methods. The default build and
installation have no dependency on Parquet, Arrow or vexec.

To read Parquet, follow the [vexec_parquet installation instructions](https://github.com/igor-suhorukov/pg_vexec/tree/main/modules/vexec_parquet).
Preload that module on the server and run `CREATE EXTENSION vexec_parquet`.
The example uses a managed Parquet table. To read an existing dataset,
use `USING vexec_parquet WITH (location = '/data/stations/*.parquet')`
and omit the INSERT. PostgreSQL handles access to the files.

Run `test/run.sh engine` and `test/run.sh parquet` to exercise this example
in a separate Docker image. The optional test accepts `KB_PARQUET_IMAGE`
to override the PostgreSQL 19 image.

```sql
CREATE TABLE stations(id integer, temperature integer) USING vexec_parquet;
INSERT INTO stations VALUES (1, 18), (2, 24);
SELECT kb.add_mapping('stations', $$
@prefix rml: <http://semweb.mmlab.be/ns/rml#> .
@prefix rr: <http://www.w3.org/ns/r2rml#> .
<#S> rml:logicalSource [ rml:source "public.stations" ;
                         rml:referenceFormulation rr:SQL2008 ] ;
     rr:subjectMap [ rr:template "urn:station:{id}" ] ;
     rr:predicateObjectMap [ rr:predicate <urn:temperature> ;
                            rr:objectMap [ rml:reference "temperature" ] ] .
$$) IS NOT NULL;
SELECT * FROM kb.sparql('SELECT ?s ?t WHERE { ?s <urn:temperature> ?t } ORDER BY ?s')
    AS t(s text, t integer);
```
