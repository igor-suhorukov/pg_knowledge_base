-- SPDX-License-Identifier: Apache-2.0
CREATE FUNCTION kb.parse(data text, format text DEFAULT 'turtle', base_iri text DEFAULT NULL)
RETURNS TABLE(subject text, predicate text, object text, graph text)
AS 'MODULE_PATHNAME', 'kb_parse'
LANGUAGE C STABLE;

CREATE FUNCTION kb.convert(data text, format text, target text, base_iri text DEFAULT NULL)
RETURNS text AS 'MODULE_PATHNAME', 'kb_convert'
LANGUAGE C STABLE;

CREATE FUNCTION kb.validate(data text, format text DEFAULT 'turtle', base_iri text DEFAULT NULL)
RETURNS boolean AS 'MODULE_PATHNAME', 'kb_validate'
LANGUAGE C STABLE;

CREATE FUNCTION kb.parse_results(data text, format text DEFAULT 'json')
RETURNS SETOF jsonb AS 'MODULE_PATHNAME', 'kb_parse_results'
LANGUAGE C STRICT STABLE;

CREATE FUNCTION kb.delimited_rows(data text, format text DEFAULT 'csv')
RETURNS SETOF jsonb AS 'MODULE_PATHNAME', 'kb_delimited_rows'
LANGUAGE C STRICT STABLE;

-- Only the registry owner can publish functions by default.
CREATE TABLE kb.sparql_functions (
    iri text PRIMARY KEY CHECK (iri COLLATE "C" ~ '^urn:postgres:function:[A-Za-z_][A-Za-z0-9_.-]*$'),
    target regprocedure NOT NULL
);
GRANT SELECT ON kb.sparql_functions TO PUBLIC;
SELECT pg_catalog.pg_extension_config_dump('kb.sparql_functions', '');

CREATE FUNCTION kb.register_function(iri text, target regprocedure)
RETURNS void AS 'MODULE_PATHNAME', 'kb_register_function'
LANGUAGE C STRICT VOLATILE;
REVOKE EXECUTE ON FUNCTION kb.register_function(text, regprocedure) FROM PUBLIC;

CREATE FUNCTION kb.unregister_function(iri text) RETURNS boolean
LANGUAGE sql STRICT VOLATILE
BEGIN ATOMIC
    WITH removed AS (
        DELETE FROM kb.sparql_functions AS f WHERE f.iri = $1 RETURNING 1
    )
    SELECT EXISTS (SELECT FROM removed);
END;
REVOKE EXECUTE ON FUNCTION kb.unregister_function(text) FROM PUBLIC;
