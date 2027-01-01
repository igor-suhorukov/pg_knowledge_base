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

-- Round-trip RDF 1.2 terms through the document and result parsers.
DO $$
DECLARE
    doc text := '<urn:r> <urn:p> <<( <urn:s> <urn:p> "cat"@en--rtl )>> .';
    fmt text;
    result jsonb;
BEGIN
    FOREACH fmt IN ARRAY ARRAY['ttl', 'nt', 'rdfxml'] LOOP
        IF (SELECT array_agg(t) FROM kb.parse(kb.convert(doc, 'ttl', fmt), fmt) t)
           IS DISTINCT FROM (SELECT array_agg(t) FROM kb.parse(doc) t) THEN
            RAISE EXCEPTION 'RDF 1.2 round-trip failed for %', fmt;
        END IF;
    END LOOP;
    SELECT b INTO STRICT result FROM kb.parse_results(kb.sparql_text(
        'SELECT (TRIPLE(<urn:s>, <urn:p>, "cat"@en--rtl) AS ?t) WHERE {}', 'json'), 'json') b;
    IF result#>>'{t,value,object,its:dir}' IS DISTINCT FROM 'rtl' THEN
        RAISE EXCEPTION 'lost direction in SPARQL JSON: %', result;
    END IF;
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

-- XPath directly over XML and text columns, without a mapping or SPARQL binding.
BEGIN;
CREATE TEMP TABLE incoming(id integer, payload xml, raw text);
INSERT INTO incoming VALUES
    (1, '<book id="b1"><price>25</price><price>30</price></book>', '<book id="b1"/>'),
    (2, '<book id="b2"/>', NULL);
CREATE ROLE kb_xml_reader;
GRANT USAGE ON SCHEMA kb TO kb_xml_reader;
GRANT SELECT ON incoming TO kb_xml_reader;
SET LOCAL ROLE kb_xml_reader;
SELECT id, kb.xpath_value(payload, '/book/@id'),
       kb.xpath_value(payload, '/book/price/text()')::numeric,
       kb.xpath_value(payload, 'count(/book/price)'),
       kb.xpath_value(raw, '/book/@id')
FROM incoming ORDER BY id;
RESET ROLE;
SELECT kb.xpath_value('<b xmlns="urn:books"><p>42</p></b>'::xml,
                      '/b:b/b:p/text()', ARRAY[['b','urn:books']]),
       kb.xpath_value('<b xmlns="urn:books" id="7"/>',
                      '/b:b/@id', ARRAY[['b','urn:books']]);
SELECT kb.xpath_value('<b>A &amp; B</b>', '/b/text()'),
       kb.xpath_value('<a><b>1</b></a>', '/a/b'),
       kb.xpath_value('<a/>', NULL) IS NULL,
       kb.xpath_value(NULL::xml, '/a') IS NULL;
DO $$
BEGIN
    PERFORM kb.xpath_value('<broken>', '/a');
    RAISE EXCEPTION 'invalid XML accepted';
EXCEPTION WHEN invalid_xml_document THEN NULL;
END $$;
DO $$
BEGIN
    PERFORM kb.xpath_value('<a/>', '/a[');
    RAISE EXCEPTION 'invalid XPath accepted';
EXCEPTION WHEN invalid_argument_for_xquery THEN NULL;
END $$;
ROLLBACK;
