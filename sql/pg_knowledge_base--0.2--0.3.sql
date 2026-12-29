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
