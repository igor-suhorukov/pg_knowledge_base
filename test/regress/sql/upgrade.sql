\set ECHO none
\pset format unaligned
\pset tuples_only on
-- Test the upgrade path without carrying the extension into the fresh install test.
BEGIN;
CREATE EXTENSION pg_knowledge_base VERSION '0.1';
SELECT kb.load('<urn:before> <urn:name> "kept" .');
ALTER EXTENSION pg_knowledge_base UPDATE TO '0.2';
-- Backends can load the new binaries before a database has the registry.
SELECT * FROM kb.sparql('SELECT (STR(?x) AS ?label) WHERE { <urn:before> <urn:name> ?x }')
  AS t(label text);
ALTER EXTENSION pg_knowledge_base UPDATE TO '0.3';
SELECT extversion FROM pg_extension WHERE extname = 'pg_knowledge_base';
SELECT object FROM kb.parse(kb.dump('nq'), 'nq');
DO $$ BEGIN
  PERFORM kb.register_function('urn:postgres:function:upper', 'pg_catalog.upper(text)');
END $$;
SELECT * FROM kb.sparql('SELECT (<urn:postgres:function:upper>(?x) AS ?label)
                         WHERE { <urn:before> <urn:name> ?x }') AS t(label text);
ALTER EXTENSION pg_knowledge_base UPDATE TO '0.4';
SELECT extversion, kb.xpath_value('<doc id="7"/>', '/doc/@id')
FROM pg_extension WHERE extname = 'pg_knowledge_base';
SELECT * FROM kb.sparql('SELECT (<urn:postgres:function:upper>(?x) AS ?label)
                         WHERE { <urn:before> <urn:name> ?x }') AS t(label text);
ROLLBACK;
