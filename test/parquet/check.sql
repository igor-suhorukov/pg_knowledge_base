-- SPDX-License-Identifier: Apache-2.0
CREATE EXTENSION vexec_parquet;
CREATE EXTENSION pg_knowledge_base;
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
DO $$
BEGIN
    IF (SELECT array_agg(t ORDER BY s) FROM kb.sparql(
           'SELECT ?s ?t { ?s <urn:temperature> ?t }') AS r(s text, t integer))
       IS DISTINCT FROM ARRAY[18,24] OR EXISTS (SELECT FROM kb.quads) THEN
        RAISE EXCEPTION 'Parquet mapping mismatch';
    END IF;
END $$;
