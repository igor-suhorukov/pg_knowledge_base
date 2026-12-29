\set ECHO none
\pset format unaligned
\pset tuples_only on
BEGIN;
SELECT kb.sparql_update('CLEAR ALL') IS NOT NULL;
CREATE SCHEMA rel;
CREATE TABLE rel.a(i int NOT NULL, k text NOT NULL, x int, label text);
CREATE TABLE rel.b(i bigint, k varchar, n int);
INSERT INTO rel.a VALUES
 (1,'a/b',7,'first'), (2,'a/b',9,'second'), (2,'a/b',9,'second'),
 (2,'a%2Fb',NULL,'other'), (3,'',3,'empty'), (4,'z',1,'last');
INSERT INTO rel.b VALUES
 (1,'a/b',1), (2,'a/b',2), (2,'a%2Fb',3), (2,NULL,4), (3,'',5), (4,'z',NULL);
DO $$
BEGIN
    PERFORM kb.add_mapping('rel', $ttl$
@prefix rr: <http://www.w3.org/ns/r2rml#> .
<#a> rr:logicalTable [ rr:tableName "rel.a" ] ;
 rr:subjectMap [ rr:template "https://ex.org/{i}/{k}" ; rr:class <urn:A> ;
    rr:graphMap [ rr:template "https://ex.org/g/{i}" ] ] ;
 rr:predicateObjectMap [ rr:predicate <urn:x> ; rr:objectMap [ rr:column "x" ] ] ;
 rr:predicateObjectMap [ rr:predicate <urn:l> ; rr:objectMap [ rr:column "label" ] ] .
<#b> rr:logicalTable [ rr:tableName "rel.b" ] ;
 rr:subjectMap [ rr:template "https://ex.org/{i}/{k}" ;
    rr:graphMap [ rr:template "https://ex.org/g/{i}" ] ] ;
 rr:predicateObjectMap [ rr:predicate <urn:n> ; rr:objectMap [ rr:column "n" ] ] .
<#c> rr:logicalTable [ rr:tableName "rel.b" ] ;
 rr:subjectMap [ rr:template "https://ex.org/else/{i}/{k}" ;
    rr:graphMap [ rr:template "https://ex.org/g/{i}" ] ] ;
 rr:predicateObjectMap [ rr:predicate <urn:n> ; rr:objectMap [ rr:column "n" ] ] .
<#d> rr:logicalTable [ rr:tableName "rel.a" ] ;
 rr:subjectMap [ rr:template "https://ex.org/{i}-{k}" ] ;
 rr:predicateObjectMap [ rr:predicate <urn:y> ; rr:objectMap [ rr:column "x" ] ] ;
 rr:predicateObjectMap [ rr:predicate <urn:z> ; rr:objectMap [ rr:column "label" ] ] .
$ttl$);
END $$;
CREATE FUNCTION rel.check_plan(q text, ordered boolean DEFAULT false) RETURNS text LANGUAGE plpgsql AS $$
DECLARE
    reference jsonb;
    pushed jsonb;
    plan text;
BEGIN
    PERFORM set_config('kb.r2rml_pushdown', 'off', true);
    SELECT jsonb_agg(b ORDER BY CASE WHEN ordered THEN i END, b)
      INTO reference FROM jsonb_array_elements(kb.sparql_json(q) #> '{results,bindings}') WITH ORDINALITY t(b,i);
    PERFORM set_config('kb.r2rml_pushdown', 'on', true);
    SELECT jsonb_agg(b ORDER BY CASE WHEN ordered THEN i END, b)
      INTO pushed FROM jsonb_array_elements(kb.sparql_json(q) #> '{results,bindings}') WITH ORDINALITY t(b,i);
    IF pushed IS DISTINCT FROM reference THEN
        RAISE EXCEPTION 'different bindings: % <> %', pushed, reference;
    END IF;
    plan := kb.sparql_explain(q)::text;
    RETURN concat(coalesce(jsonb_array_length(pushed),0), ' ',
      CASE WHEN plan LIKE '%Service(<urn:x-pg-knowledge-base:r2rml:%' THEN 'SQL' ELSE 'local' END,
      CASE WHEN plan LIKE '%Aggregate(%' THEN ' aggregate' END,
      CASE WHEN plan LIKE '%Sort(%' THEN ' sort' END);
END $$;
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s <urn:l> ?v; <urn:n> ?n}}');
SELECT rel.check_plan('SELECT * WHERE {GRAPH <https://ex.org/g/2> {?s a <urn:A>; <urn:x> ?x}}');
SELECT rel.check_plan('SELECT * WHERE {?s <urn:y> ?v; <urn:z> ?n}');
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {<https://ex.org/2/a%2Fb> <urn:l> ?l; <urn:x> ?v}}');
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {<https://ex.org/02/a%2Fb> <urn:l> ?l; <urn:x> ?v}}');
SELECT rel.check_plan('SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:n> ?n}}');
DELETE FROM rel.a WHERE ctid IN (SELECT max(ctid) FROM rel.a GROUP BY i,k HAVING count(*) > 1);
ALTER TABLE rel.a ADD PRIMARY KEY(i,k);
ALTER TABLE rel.b ADD UNIQUE(i,k);
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s a <urn:A>; <urn:l> ?l; <urn:x> ?x}}');
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:n> ?n}}');
ALTER TABLE rel.a DROP CONSTRAINT a_pkey;
INSERT INTO rel.a VALUES (1,'a/b',8,'distinct');
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:x> ?x}}');
DELETE FROM rel.a WHERE label = 'distinct';
ALTER TABLE rel.a ADD UNIQUE(i,k) DEFERRABLE INITIALLY DEFERRED;
INSERT INTO rel.a VALUES (1,'a/b',8,'distinct');
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:x> ?x}}');
DELETE FROM rel.a WHERE label = 'distinct';
SET CONSTRAINTS ALL IMMEDIATE;
ALTER TABLE rel.a DROP CONSTRAINT a_i_k_key;
ALTER TABLE rel.a ADD PRIMARY KEY(i,k);
ALTER TABLE rel.b ADD FOREIGN KEY (i,k) REFERENCES rel.a(i,k);
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s a <urn:A>; <urn:n> ?n}}');
CREATE ROLE rel_reader;
GRANT USAGE ON SCHEMA rel,kb TO rel_reader;
GRANT SELECT ON kb.quads,kb.terms,kb.graphs,kb.mappings TO rel_reader;
GRANT SELECT ON rel.a,rel.b TO rel_reader;
ALTER TABLE rel.a ENABLE ROW LEVEL SECURITY;
CREATE POLICY visible ON rel.a FOR SELECT USING (i=1);
SET LOCAL ROLE rel_reader;
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s a <urn:A>; <urn:n> ?n}}');
RESET ROLE;
SELECT rel.check_plan('SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s a <urn:A>}}');
SELECT rel.check_plan('SELECT ?g (COUNT(?x) AS ?n) (MIN(?x) AS ?lo) (MAX(?x) AS ?hi)
                        WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:x> ?x}} GROUP BY ?g');
SELECT rel.check_plan('SELECT (COUNT(DISTINCT ?s) AS ?n) (MIN(?l) AS ?lo) (MAX(?l) AS ?hi)
                        WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:n> ?n}}');
SELECT rel.check_plan('SELECT (COUNT(*) AS ?n) (MAX(?x) AS ?h)
                        WHERE {GRAPH <https://ex.org/g/5> {?s <urn:x> ?x}}');
SELECT rel.check_plan('SELECT (SUM(?x) AS ?n) WHERE {GRAPH ?g {?s <urn:x> ?x}}');
SELECT rel.check_plan('SELECT (COUNT(?missing) AS ?n) WHERE {GRAPH ?g {?s <urn:x> ?x}}');
SELECT rel.check_plan('SELECT ?s WHERE {GRAPH ?g {?s <urn:x> ?x}} ORDER BY DESC(?x) LIMIT 2 OFFSET 1', true);
SELECT rel.check_plan('SELECT ?l ?x WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:x> ?x}} ORDER BY ?l DESC(?x)', true);
SELECT rel.check_plan('SELECT ?g (MIN(?x) AS ?m) WHERE {GRAPH ?g {?s <urn:x> ?x}}
                        GROUP BY ?g ORDER BY DESC(?m) LIMIT 3', true);
SELECT rel.check_plan('SELECT ?x WHERE {GRAPH ?g {?s <urn:x> ?x}} ORDER BY ?x LIMIT 0', true);
SELECT rel.check_plan('SELECT ?s WHERE {GRAPH ?g {?s <urn:x> ?x}} ORDER BY ?s LIMIT 2', true);
SELECT rel.check_plan('SELECT DISTINCT ?g WHERE {GRAPH ?g {?s <urn:l> ?l}}');
SELECT rel.check_plan('SELECT DISTINCT ?s WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:n> ?n}}');
SELECT rel.check_plan('SELECT DISTINCT ?x WHERE {GRAPH ?g {?s <urn:x> ?x}} ORDER BY ?x LIMIT 2 OFFSET 1', true);
SELECT rel.check_plan('SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:x> ?x FILTER(?l = "first")}}');
SELECT rel.check_plan('SELECT ?s WHERE {GRAPH ?g {?s <urn:x> ?x} FILTER(2 < ?x && ?x IN (3,7,7))}');
SELECT rel.check_plan('SELECT ?x WHERE {GRAPH ?g {?s <urn:x> ?x} FILTER(?s IN (<https://ex.org/1/a%2Fb>))}');
SELECT rel.check_plan('SELECT ?s WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:x> ?x}
                        VALUES (?x ?l) {(7 "first") (7 "first") (3 "last")}}');
SELECT rel.check_plan('SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s <urn:x> ?x} VALUES ?x {7 7}}');
SELECT rel.check_plan('SELECT ?s WHERE {GRAPH ?g {?s <urn:x> ?x} VALUES ?x {UNDEF 7}}');
SELECT rel.check_plan('SELECT ?s ?x WHERE {GRAPH ?g {?s a <urn:A> OPTIONAL {?s <urn:x> ?x}}}');
SELECT rel.check_plan('SELECT ?g (COUNT(*) AS ?n) (COUNT(?x) AS ?m) (COUNT(DISTINCT ?x) AS ?d)
                        WHERE {GRAPH ?g {?s a <urn:A> OPTIONAL {?s <urn:x> ?x}}} GROUP BY ?g');
SELECT rel.check_plan('SELECT * WHERE {GRAPH <https://ex.org/g/2> {?s <urn:l> ?l OPTIONAL {?s <urn:x> ?x}}}');
SELECT rel.check_plan('SELECT * WHERE {GRAPH ?g {?s a <urn:A>} OPTIONAL {GRAPH ?g {?s <urn:x> ?x}} FILTER(BOUND(?x))}');
SELECT rel.check_plan('SELECT (COUNT(DISTINCT *) AS ?n) WHERE {GRAPH ?g {?s <urn:x> ?x} VALUES ?x {7 7}}');
SELECT rel.check_plan('SELECT * WHERE {
    {SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s <urn:x> ?x}}}
    UNION {SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s <urn:l> ?x}}}}');
SELECT rel.check_plan('SELECT (SUM(?x) AS ?n) WHERE {GRAPH ?g {?s <urn:x> ?x; <urn:l> ?l}}');
SELECT rel.check_plan('SELECT ?s WHERE {GRAPH ?g {?s <urn:x> ?x; <urn:l> ?l} FILTER(STRLEN(?l)>4)}');
DO $$
BEGIN
    PERFORM kb.load('<https://ex.org/1/a%2Fb> <urn:x> "7"^^<http://www.w3.org/2001/XMLSchema#integer> <https://ex.org/g/1> .
                     <https://ex.org/1/a%2Fb> <urn:x> "11"^^<http://www.w3.org/2001/XMLSchema#integer> <https://ex.org/g/1> .','nq');
END $$;
SELECT rel.check_plan('SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s <urn:x> ?x}}');
SELECT rel.check_plan('SELECT (COUNT(*) AS ?n) WHERE {GRAPH ?g {?s <urn:l> ?l; <urn:x> ?x}}');
ROLLBACK;
