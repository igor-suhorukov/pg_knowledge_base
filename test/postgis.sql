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
