\set ECHO none
\pset format unaligned
\pset tuples_only on
BEGIN;
CREATE FUNCTION public.price(text, text) RETURNS numeric
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT (jsonb_path_query_first($1::jsonb, $2::jsonpath) #>> '{}')::numeric
$$;
DO $$
BEGIN
    PERFORM kb.register_function('urn:postgres:function:price','public.price(text,text)');
    PERFORM kb.register_function('urn:postgres:function:upper','pg_catalog.upper(text)');
    PERFORM kb.register_function('urn:postgres:function:length','pg_catalog.length(text)');
END $$;
SELECT * FROM kb.sparql($$
    PREFIX pg: <urn:postgres:function:>
    SELECT ?label ?price (pg:length(?label) AS ?n) WHERE {
        VALUES ?item { '{"price":299}' '{"price":25}' }
        BIND(pg:upper("Bob's") AS ?label)
        BIND(pg:price(?item,"$.price") AS ?price)
        FILTER(?price > 100)
    }
$$) AS t(label text, price numeric, n integer);
SELECT * FROM kb.sparql($$
    SELECT (BOUND(?x) AS ?v) WHERE { BIND(<urn:postgres:function:price>("{}", "$.x") AS ?x) }
$$) AS t(v boolean);
DO $$
BEGIN
    PERFORM kb.sparql_update('INSERT { <urn:f> <urn:result> ?x } WHERE { BIND(<urn:postgres:function:upper>("ok") AS ?x) }');
END $$;
SELECT * FROM kb.sparql('SELECT ?x WHERE { <urn:f> <urn:result> ?x }') AS t(x text);
DO $$
BEGIN
    PERFORM kb.register_function('urn:postgres:function:bad','pg_catalog.random()');
    RAISE EXCEPTION 'registered volatile function';
EXCEPTION WHEN invalid_function_definition THEN NULL;
END $$;
DO $$
BEGIN
    PERFORM kb.sparql_json('SELECT (<urn:postgres:function:price>("bad","$.p") AS ?p) WHERE {}');
    RAISE EXCEPTION 'lost function error';
EXCEPTION WHEN invalid_text_representation THEN NULL;
END $$;
CREATE ROLE kb_scalar_reader;
GRANT USAGE ON SCHEMA kb TO kb_scalar_reader;
GRANT SELECT ON kb.mappings, kb.quads, kb.terms, kb.graphs TO kb_scalar_reader;
REVOKE EXECUTE ON FUNCTION public.price(text,text) FROM PUBLIC;
SET ROLE kb_scalar_reader;
DO $$
BEGIN
    PERFORM kb.sparql_json('SELECT (<urn:postgres:function:price>("{}","$.p") AS ?p) WHERE {}');
    RAISE EXCEPTION 'missing EXECUTE check';
EXCEPTION WHEN insufficient_privilege THEN NULL;
END $$;
DO $$
BEGIN
    PERFORM kb.register_function('urn:postgres:function:bad','pg_catalog.upper(text)');
    RAISE EXCEPTION 'unprivileged registration';
EXCEPTION WHEN insufficient_privilege THEN NULL;
END $$;
RESET ROLE;
ALTER FUNCTION public.price(text,text) SECURITY DEFINER;
DO $$
BEGIN
    PERFORM kb.sparql_json('SELECT (<urn:postgres:function:price>("{}","$.p") AS ?p) WHERE {}');
    RAISE EXCEPTION 'security definer accepted';
EXCEPTION WHEN invalid_function_definition THEN NULL;
END $$;
ROLLBACK;

BEGIN;
DO $$ BEGIN
    PERFORM kb.register_function('urn:postgres:function:upper', 'pg_catalog.upper(text)');
END $$;
SAVEPOINT before_removal;
\set VERBOSITY terse
SELECT kb.unregister_function('urn:postgres:function:upper');
SELECT kb.unregister_function('urn:postgres:function:upper');
SELECT * FROM kb.sparql('SELECT (BOUND(?x) AS ?v) WHERE {
  BIND(<urn:postgres:function:upper>("ok") AS ?x) }') AS t(v boolean);
ROLLBACK TO before_removal;
SELECT * FROM kb.sparql('SELECT (<urn:postgres:function:upper>("ok") AS ?x) WHERE {}') AS t(x text);
ROLLBACK;

BEGIN;
CREATE FUNCTION public.xpath_value(text, text) RETURNS text
LANGUAGE sql STABLE STRICT AS $$
    SELECT (xpath($2, $1::xml))[1]::text
$$;
DO $$ BEGIN
    PERFORM kb.register_function('urn:postgres:function:xpath_value', 'public.xpath_value(text,text)');
END $$;
SELECT * FROM kb.sparql($$
    PREFIX pg: <urn:postgres:function:>
    SELECT (UCASE(SUBSTR("Book",1,2)) AS ?label) ?price (BOUND(?missing) AS ?found) WHERE {
        BIND("<book><price>25</price><price>30</price></book>" AS ?data)
        BIND(pg:xpath_value(?data, "/book/price/text()") AS ?price)
        BIND(pg:xpath_value(?data, "/book/discount/text()") AS ?missing)
    }
$$) AS t(label text, price numeric, found boolean);
ROLLBACK;
