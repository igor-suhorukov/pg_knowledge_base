-- SPDX-License-Identifier: Apache-2.0
-- Optional integration check with PostGIS 3 and pg_knowledge_base installed.
DO $sql$
DECLARE
    from_json geometry;
    from_wkt geometry;
BEGIN
    SELECT ST_GeomFromGeoJSON(center_json),
           ST_GeomFromText(regexp_replace(wkt,
               '^<http://www[.]opengis[.]net/def/crs/OGC/1[.]3/CRS84>[[:space:]]*', ''), 4326)
    INTO STRICT from_json, from_wkt
    FROM kb.sparql($$
        PREFIX geo: <http://www.opengis.net/ont/geosparql#>
        PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
        SELECT ?wkt (geof:asGeoJSON(?wkt) AS ?center_json) WHERE {
            BIND(geof:centroid("POLYGON((0 0,2 0,2 2,0 2,0 0))"^^geo:wktLiteral) AS ?wkt)
        }
    $$) AS t(wkt text, center_json text);
    IF (ST_SRID(from_json) = 4326 AND ST_Equals(from_json, from_wkt)
        AND ST_AsText(from_json) = 'POINT(1 1)'
        AND ST_Within(from_json, ST_MakeEnvelope(0,0,2,2,4326))) IS NOT TRUE THEN
        RAISE EXCEPTION 'Unexpected GeoSPARQL geometry';
    END IF;
END $sql$;

-- WKT from a constructor carries a CRS84 prefix. A bare WKT literal has
-- the same CRS by default. Both must be usable in PostGIS expressions.
DO $sql$
DECLARE
    g geometry;
    loc geography;
    missing geometry;
BEGIN
    SELECT * INTO STRICT g, loc, missing
    FROM kb.sparql($$
        PREFIX geo: <http://www.opengis.net/ont/geosparql#>
        PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
        SELECT ?g ?loc ?missing WHERE {
            BIND(geof:centroid("POLYGON((1 2,3 2,3 4,1 4,1 2))"^^geo:wktLiteral) AS ?g)
            BIND("POINT(2 3)"^^geo:wktLiteral AS ?loc)
        }
    $$) AS t(g geometry(Point,4326), loc geography, missing geometry);
    IF (ST_SRID(g) = 4326 AND ST_X(g) = 2 AND ST_Y(g) = 3
        AND ST_Distance(loc, g::geography) = 0 AND missing IS NULL) IS NOT TRUE THEN
        RAISE EXCEPTION 'Unexpected typed WKT result';
    END IF;
    BEGIN
        PERFORM * FROM kb.sparql($$
            PREFIX geo: <http://www.opengis.net/ont/geosparql#>
            SELECT ("<http://www.opengis.net/def/crs/EPSG/0/3857> POINT(1 2)"^^geo:wktLiteral AS ?g) WHERE {}
        $$) AS t(g geometry);
        RAISE EXCEPTION 'Relabeled projected coordinates as CRS84';
    EXCEPTION WHEN invalid_text_representation THEN NULL;
    END;
    BEGIN
        PERFORM * FROM kb.sparql($$
            PREFIX geo: <http://www.opengis.net/ont/geosparql#>
            SELECT ("POINT(1 2)"^^geo:wktLiteral AS ?g) WHERE {}
        $$) AS t(g geometry(Point,3857));
        RAISE EXCEPTION 'Ignored incompatible WKT SRID';
    EXCEPTION WHEN invalid_parameter_value THEN NULL;
    END;
END $sql$;

-- GeoJSON goes through the PostGIS parser even when the input is a
-- GeoSPARQL expression. Exercise unconstrained, constrained and geodetic types.
DO $sql$
DECLARE
    pt geometry;
    shape geometry;
    loc geography;
BEGIN
    SELECT * INTO STRICT pt, shape, loc
    FROM kb.sparql($$
        PREFIX geo: <http://www.opengis.net/ont/geosparql#>
        PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
        SELECT ?pt ?shape ?loc WHERE {
            BIND('{"type":"Point","coordinates":[2,3]}'^^geo:geoJSONLiteral AS ?pt)
            BIND(geof:asGeoJSON("POINT(2 3)"^^geo:wktLiteral) AS ?shape)
            BIND(geof:centroid(?pt) AS ?loc)
        }
    $$) AS t(pt geometry, shape geometry(Point,4326), loc geography(Point,4326));
    IF (ST_SRID(pt) = 4326 AND ST_X(pt) = 2 AND ST_Y(pt) = 3
        AND ST_Equals(pt, shape) AND ST_Distance(loc, pt::geography) = 0) IS NOT TRUE THEN
        RAISE EXCEPTION 'Unexpected typed GeoJSON result';
    END IF;
    BEGIN
        PERFORM * FROM kb.sparql($$
            PREFIX geo: <http://www.opengis.net/ont/geosparql#>
            SELECT ('{"type":"Point","coordinates":[2,3]}'^^geo:geoJSONLiteral AS ?g) WHERE {}
        $$) AS t(g geometry(Polygon,4326));
        RAISE EXCEPTION 'Ignored incompatible GeoJSON geometry type';
    EXCEPTION WHEN invalid_parameter_value THEN NULL;
    END;
END $sql$;

-- Only the disposable test/run.sh postgis cluster runs these role checks.
\if :{?kb_disposable}
BEGIN;
CREATE FUNCTION public.st_geomfromgeojson(text) RETURNS spatial.geometry
LANGUAGE sql IMMUTABLE AS $$ SELECT NULL::spatial.geometry $$;
CREATE ROLE kb_postgis_reader;
GRANT USAGE ON SCHEMA kb, spatial TO kb_postgis_reader;
GRANT SELECT ON kb.mappings, kb.sparql_functions, kb.quads, kb.terms, kb.graphs TO kb_postgis_reader;
SET LOCAL ROLE kb_postgis_reader;
DO $sql$
DECLARE
    g spatial.geometry;
BEGIN
    SELECT * INTO STRICT g FROM kb.sparql($$
        PREFIX geo: <http://www.opengis.net/ont/geosparql#>
        SELECT ('{"type":"Point","coordinates":[2,3]}'^^geo:geoJSONLiteral AS ?g) WHERE {}
    $$) AS t(g spatial.geometry);
    IF ST_X(g) IS DISTINCT FROM 2 THEN
        RAISE EXCEPTION 'Used a non-PostGIS GeoJSON function from search_path';
    END IF;
END $sql$;
RESET ROLE;
REVOKE EXECUTE ON FUNCTION spatial.st_geomfromgeojson(text) FROM PUBLIC;
SET LOCAL ROLE kb_postgis_reader;
DO $sql$
BEGIN
    PERFORM * FROM kb.sparql($$
        PREFIX geo: <http://www.opengis.net/ont/geosparql#>
        SELECT ('{"type":"Point","coordinates":[2,3]}'^^geo:geoJSONLiteral AS ?g) WHERE {}
    $$) AS t(g spatial.geometry);
    RAISE EXCEPTION 'Missing EXECUTE check for ST_GeomFromGeoJSON';
EXCEPTION WHEN insufficient_privilege THEN NULL;
END $sql$;
ROLLBACK;
\endif
