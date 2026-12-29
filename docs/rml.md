# RML sources in PostgreSQL

Version 0.3 introduced a PostgreSQL-backed subset of [RML](https://rml.io/specs/rml/).
Register Turtle documents with `kb.add_mapping` and inspect the generated SQL
with `kb.check_mapping`. The existing [R2RML rules](guide.md#r2rml) for
permissions, caching, named graphs and joins apply.

A source is an existing table or view. Supply its exact name as `table`
or `schema.table` without SQL quotes. The engine never opens paths or URLs
from a mapping. To read [Parquet or Iceberg](#parquet-and-iceberg-on-the-local-filesystem-or-s3),
set the local path or S3 URI on the PostgreSQL table.

For document sources, the optional `<urn:kb:column>` selects the document
column and defaults to `data`. Each iterator match is one logical row. References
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

<a id="optional-parquet-tables"></a>

## Parquet and Iceberg on the local filesystem or S3

Use `rr:SQL2008` to map typed columns from a PostgreSQL table or view.
The optional `vexec_parquet` table access method lets PostgreSQL read
Parquet files and Iceberg tables in place. The default `pg_knowledge_base`
build requires neither Arrow nor vexec.

[Install vexec_parquet](https://github.com/igor-suhorukov/pg_vexec/tree/main/modules/vexec_parquet#standalone-on-vanilla-postgresql-19),
add `vexec_parquet` to `shared_preload_libraries`, restart PostgreSQL and
run `CREATE EXTENSION IF NOT EXISTS vexec_parquet;` in the database.

Choose **one** definition of `public.stations` below, adjust the column
names and types to match your data, then [map the station rows](#map-the-station-rows).
Setting an external location requires the privileges of `pg_read_server_files`.

- **Local filesystem.** Use an absolute path readable by the PostgreSQL
  server. In Docker, mount the files at that path inside the container.
- **S3.** Set the region with `vexec_parquet.s3_region` or `AWS_REGION`.
  The server can use the AWS SDK credential chain. For an S3-compatible
  service, set [`vexec_parquet.s3_endpoint`](https://github.com/igor-suhorukov/pg_vexec/tree/main/modules/vexec_parquet#options-and-settings).
  Keep credentials out of the mapping.

### Parquet files

Set `location` to a file, directory or glob. PostgreSQL reads the matching
files as a read-only table and matches columns by name.

```sql
-- Local filesystem
CREATE TABLE public.stations (id integer, temperature integer)
    USING vexec_parquet WITH (location = '/data/stations/*.parquet');
```

```sql
-- S3
CREATE TABLE public.stations (id integer, temperature integer)
    USING vexec_parquet WITH (location = 's3://example-bucket/stations/*.parquet');
```

### Iceberg tables

For Iceberg v1 or v2, the Parquet data files must contain Iceberg field IDs.
Set `iceberg_metadata` to the committed metadata JSON file supplied by the
catalog. PostgreSQL reads the current snapshot recorded in that file and
applies its deletes. A glob over the data directory can include obsolete
or uncommitted rows.

```sql
-- Local filesystem
CREATE TABLE public.stations (id integer, temperature integer)
    USING vexec_parquet
    WITH (iceberg_metadata = '/data/iceberg/stations/metadata/v42.metadata.json');
```

```sql
-- S3
CREATE TABLE public.stations (id integer, temperature integer)
    USING vexec_parquet
    WITH (iceberg_metadata = 's3://example-bucket/iceberg/stations/metadata/v42.metadata.json');
```

The metadata path stays fixed until you change it with `ALTER TABLE`.
To follow updates automatically, use `iceberg_location` for a Hadoop table
root with numbered metadata files or `iceberg_table` for a table in a
configured [Iceberg REST catalog](https://github.com/igor-suhorukov/pg_vexec/tree/main/modules/vexec_parquet#iceberg-snapshots).
Both resolve the version on first access in each transaction.

### Managed Parquet example

To try the mapping without external files, create a managed table instead.

```sql
CREATE TABLE public.stations (id integer, temperature integer) USING vexec_parquet;
INSERT INTO public.stations VALUES (1, 18), (2, 24);
```

### Map the station rows

The same mapping works for every definition above. Each row supplies
`id` for the subject IRI and `temperature` for the object. No document
column or iterator is needed.

```sql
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

The managed example returns `urn:station:1` with temperature `18` and
`urn:station:2` with temperature `24`. Run `test/run.sh engine` and
`test/run.sh parquet` to exercise it in Docker. Set `KB_PARQUET_IMAGE`
to override the PostgreSQL 19 image.
