\set ECHO none
\pset format unaligned
\pset tuples_only on
CREATE TABLE rml_feed(payload jsonb);
INSERT INTO rml_feed VALUES ('{"items":[{"id":1,"info":{"title":"Desk"}},{"id":2,"info":{"title":"Pen"}},{"id":3}]}');
SELECT kb.add_mapping('items', $$
@prefix rml: <http://semweb.mmlab.be/ns/rml#> .
@prefix ql: <http://semweb.mmlab.be/ns/ql#> .
@prefix rr: <http://www.w3.org/ns/r2rml#> .
<#Items> rml:logicalSource [ rml:source "public.rml_feed" ; <urn:kb:column> "payload" ;
  rml:referenceFormulation ql:JSONPath ; rml:iterator "$.items[*]" ] ;
  rr:subjectMap [ rr:template "urn:item:{id}" ] ;
  rr:predicateObjectMap [ rr:predicate <urn:rml:title> ;
                         rr:objectMap [ rml:reference "info.title" ] ] .
$$) IS NOT NULL;
SELECT * FROM kb.sparql('SELECT ?s ?label WHERE { ?s <urn:rml:title> ?label } ORDER BY ?s')
    AS t(s text, label text);
BEGIN;
UPDATE rml_feed SET payload = '{"items":[{"id":1,"info":{"title":"Chair"}}]}';
SELECT * FROM kb.sparql('SELECT ?label WHERE { <urn:item:1> <urn:rml:title> ?label }') AS t(label text);
ROLLBACK;
SELECT * FROM kb.sparql('SELECT ?label WHERE { <urn:item:1> <urn:rml:title> ?label }') AS t(label text);
SELECT count(*) FROM kb.triples WHERE predicate = '<urn:rml:title>';
DO $$ BEGIN PERFORM kb.drop_mapping('items'); END $$;
DROP TABLE rml_feed;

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
DO $$ BEGIN PERFORM kb.drop_mapping('orders'); END $$;
DROP TABLE rml_orders;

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
UPDATE rml_prices SET data = E'id\tName\n9\tCoffee';
SELECT kb.add_mapping(name, replace(document,'ql:CSV','ql:TSV'), replace => true) IS NOT NULL
FROM kb.mappings WHERE name = 'prices';
SELECT * FROM kb.sparql('SELECT ?s ?name { ?s <urn:product> ?name }') AS t(s text, name text);
DO $$ BEGIN PERFORM kb.drop_mapping('prices'); END $$;
DROP TABLE rml_prices;

CREATE TABLE stations(id integer, temperature integer);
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
DO $$ BEGIN PERFORM kb.drop_mapping('stations'); END $$;
DROP TABLE stations;
