-- SPDX-License-Identifier: Apache-2.0
-- Compile a Turtle shapes document into a read-only query, evaluated below
-- with the caller's graph selection, snapshot, and privileges.
CREATE FUNCTION kb.shacl_query(shapes text) RETURNS text
AS 'MODULE_PATHNAME', 'kb_shacl_query'
LANGUAGE C STRICT STABLE;

CREATE FUNCTION kb.shacl_validate(shapes text, data_graph text)
RETURNS TABLE(focus_node jsonb, result_path text, component text, source_shape text, value_node jsonb)
LANGUAGE sql STABLE STRICT
SET kb.union_default_graph = off
BEGIN ATOMIC
    SELECT * FROM kb.sparql(kb.shacl_query(shapes),
        default_graphs => CASE WHEN data_graph <> 'default' THEN ARRAY[data_graph] END)
        AS violation(focus_node jsonb, result_path text, component text, source_shape text, value_node jsonb);
END;
