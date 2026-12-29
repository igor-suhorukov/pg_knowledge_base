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

SELECT * FROM kb.parse(kb.convert('{"@id":"urn:x","https://example.org/name":"Ana"}',
                                  'jsonld','turtle'));
SELECT * FROM kb.parse(kb.convert(kb.convert('<x> <name> "Ana" .', 'ttl','rdfxml',
                          'https://example.org/'), 'rdfxml','jsonld'), 'jsonld');
SELECT * FROM kb.parse(kb.convert('<urn:g> { <urn:s> <urn:p> "abc" }', 'trig', 'nq'), 'nq');
DO $$
BEGIN
    PERFORM kb.convert('<urn:g> { <urn:s> <urn:p> 1 }','trig','nt');
    RAISE EXCEPTION 'lost a graph';
EXCEPTION WHEN invalid_parameter_value THEN NULL;
END $$;

SELECT kb.validate('<s> <p> "ok" .','ttl','https://example.org/'),
       kb.validate('<urn:s> <urn:p> "ok" . broken'),
       kb.validate('{"@id":', 'jsonld'), kb.validate('<bad>', 'rdfxml'),
       kb.validate(''), kb.validate(NULL) IS NULL;
DO $$
BEGIN
    PERFORM kb.validate('', 'bogus');
    RAISE EXCEPTION 'unknown format accepted';
EXCEPTION WHEN invalid_parameter_value THEN NULL;
END $$;

SELECT fmt, b->'x'->>'value', b->'x'->>'xml:lang', b ? 'absent', b->'u'->>'type'
FROM (VALUES ('xml'), ('tsv'), ('json')) f(fmt),
LATERAL kb.parse_results(kb.sparql_text(
    'SELECT ?x ?absent ?u WHERE { VALUES (?x ?u) { ("hi"@en <urn:1>) } }', fmt), fmt) b
ORDER BY fmt;
SELECT b->'result'->>'value' FROM kb.parse_results('{"head":{},"boolean":false}') b;
SELECT b FROM kb.parse_results('{"head":{"vars":[]},"results":{"bindings":[{}]}}') b;
DO $$
BEGIN
    PERFORM kb.parse_results('x','csv');
    RAISE EXCEPTION 'lossy CSV accepted';
EXCEPTION WHEN syntax_error THEN NULL;
END $$;

SELECT r->>'id', r->>'title' FROM kb.delimited_rows(E'id,title\r\n007,"One, ""two"""') r;
SELECT r->>'id', r->>'title' = E'With\nnewline'
FROM kb.delimited_rows(E'id\ttitle\n8\t"With\nnewline"', 'tsv') r;
DO $$
BEGIN
    PERFORM kb.delimited_rows(E'a,a\n1,2');
    RAISE EXCEPTION 'duplicate header';
EXCEPTION WHEN invalid_parameter_value THEN NULL;
END $$;
DO $$
BEGIN
    PERFORM kb.delimited_rows(E'a,b\n1,2,3');
    RAISE EXCEPTION 'wrong width';
EXCEPTION WHEN syntax_error THEN NULL;
END $$;
