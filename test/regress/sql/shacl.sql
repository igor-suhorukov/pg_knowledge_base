-- One named graph containing both stored and virtual triples.
CREATE TABLE validation_catalog(id integer, caption text);
INSERT INTO validation_catalog VALUES (1, 'First'), (2, NULL);
SELECT kb.add_mapping('validation', $$
@prefix rr: <http://www.w3.org/ns/r2rml#> .
<#Item> rr:logicalTable [ rr:tableName "validation_catalog" ] ;
  rr:subjectMap [ rr:template "urn:item:{id}" ; rr:class <urn:Item> ; rr:graph <urn:data> ] ;
  rr:predicateObjectMap [ rr:predicate <urn:caption> ; rr:objectMap [ rr:column "caption" ] ] .
$$) IS NOT NULL AS mapped;
SELECT kb.load($data$
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<urn:item:1> <urn:caption> "First", "Second" ; <urn:link> "broken" ;
             <urn:date> "broken"^^xsd:date .
<urn:Special> <http://www.w3.org/2000/01/rdf-schema#subClassOf> <urn:Item> .
<urn:item:3> a <urn:Special> ; <urn:date> "2026-01-01"^^xsd:date .
$data$, graph => 'urn:data');
SELECT kb.load('<urn:item:2> <urn:caption> "A different graph" .');
CREATE TEMP VIEW validation_shapes AS SELECT $shapes$
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
<urn:Items> a sh:NodeShape ; sh:targetClass <urn:Item> ; sh:targetNode <urn:item:1> ;
    sh:property <urn:Caption>, <urn:Link>, <urn:Date> .
<urn:Caption> sh:path <urn:caption> ; sh:minCount 1 ; sh:maxCount 1 .
<urn:Link> sh:path <urn:link> ; sh:nodeKind sh:IRI .
<urn:Date> sh:path <urn:date> ; sh:datatype xsd:date .
$shapes$::text AS document;
CREATE TEMP VIEW validation_results AS
    SELECT focus_node->>'value' AS focus, result_path, split_part(component, '#', 2) AS rule,
           source_shape, value_node->>'value' AS bad_value
    FROM validation_shapes, LATERAL kb.shacl_validate(document, 'urn:data');
SELECT * FROM validation_results ORDER BY focus, rule;
-- A corrected mapped row is visible at once; a rollback restores the violation.
BEGIN;
UPDATE validation_catalog SET caption = 'Second' WHERE id = 2;
SELECT count(*) FROM validation_results;
ROLLBACK;
SELECT count(*) FROM validation_results;
-- Explicit graph selection is independent of the union-default setting.
SET kb.union_default_graph = on;
SELECT count(*) FROM validation_shapes, LATERAL kb.shacl_validate(document, 'default');
RESET kb.union_default_graph;
-- The querying role's RLS policy applies to virtual targets.
ALTER TABLE validation_catalog ENABLE ROW LEVEL SECURITY;
CREATE ROLE kb_validator;
GRANT USAGE ON SCHEMA kb TO kb_validator;
GRANT SELECT ON kb.quads, kb.graphs, kb.terms, kb.mappings, validation_catalog TO kb_validator;
CREATE POLICY validation_visible ON validation_catalog FOR SELECT TO kb_validator USING (id = 1);
SET ROLE kb_validator;
SELECT focus_node->>'value' FROM kb.shacl_validate($$
@prefix sh: <http://www.w3.org/ns/shacl#> .
[] sh:targetClass <urn:Item> ; sh:property [ sh:path <urn:caption> ; sh:minCount 1 ] .
$$, 'urn:data');
RESET ROLE;
DROP POLICY validation_visible ON validation_catalog;
DROP OWNED BY kb_validator;
DROP ROLE kb_validator;
-- Node constraints on subjects and objects of a predicate.
SELECT focus_node, result_path IS NULL AS node_shape, value_node = focus_node AS same_node
FROM kb.shacl_validate($$
@prefix sh: <http://www.w3.org/ns/shacl#> .
<urn:value> sh:targetObjectsOf <urn:link> ; sh:nodeKind sh:BlankNodeOrIRI .
<urn:item> sh:targetSubjectsOf <urn:link> ; sh:nodeKind sh:IRIOrLiteral .
$$, 'urn:data');
-- A conforming graph and a shape without targets both yield zero rows.
SELECT count(*) FROM kb.shacl_validate($$
@prefix sh: <http://www.w3.org/ns/shacl#> .
<urn:test> sh:targetNode "ok" ; sh:nodeKind sh:BlankNodeOrLiteral .
<urn:unused> sh:path <urn:name> ; sh:minCount 1 .
$$, 'urn:data');
-- Unsupported constraints and malformed property shapes are errors.
SELECT count(*) FROM kb.shacl_validate('@prefix sh: <http://www.w3.org/ns/shacl#> . [] sh:pattern "abc" .', 'default');
SELECT count(*) FROM kb.shacl_validate('@prefix sh: <http://www.w3.org/ns/shacl#> . [] sh:property <urn:no-path> .', 'default');
SELECT kb.drop_mapping('validation');
DROP TABLE validation_catalog;
