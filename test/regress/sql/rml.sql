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
