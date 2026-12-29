\set ECHO none
\pset format unaligned
\pset tuples_only on
BEGIN READ ONLY;
SELECT * FROM kb.parse('<s> <p> "Hi"@en .', 'ttl', 'https://example.org/');
SELECT * FROM kb.parse('<urn:s> <urn:p> "01"^^<http://www.w3.org/2001/XMLSchema#integer> <urn:g> .','nq');
SELECT count(*) FROM kb.parse('_:a <urn:p> 1 . _:a <urn:p> 1 .');
SELECT count(*) FROM kb.parse(NULL);
SELECT count(*) FROM kb.parse('');
COMMIT;
DO $$
BEGIN
    PERFORM kb.parse('<urn:s> <urn:p> 1 . broken');
    RAISE EXCEPTION 'invalid input accepted';
EXCEPTION WHEN syntax_error THEN NULL;
END $$;
