-- SPDX-License-Identifier: Apache-2.0
-- Keep the document first, as in pg:xpath_value(document, path). A separate
-- two-text signature lets the SPARQL registry bind it by regprocedure.
CREATE FUNCTION kb.xpath_value(data xml, path text, namespaces text[])
RETURNS text LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
RETURN (pg_catalog.xpath(path, data, namespaces))[1]::text;

CREATE FUNCTION kb.xpath_value(data xml, path text)
RETURNS text LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
RETURN kb.xpath_value(data, path, '{}'::text[]);

CREATE FUNCTION kb.xpath_value(data text, path text, namespaces text[])
RETURNS text LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
RETURN kb.xpath_value(XMLPARSE(DOCUMENT data PRESERVE WHITESPACE), path, namespaces);

CREATE FUNCTION kb.xpath_value(data text, path text)
RETURNS text LANGUAGE sql IMMUTABLE STRICT PARALLEL SAFE
RETURN kb.xpath_value(data, path, '{}'::text[]);
