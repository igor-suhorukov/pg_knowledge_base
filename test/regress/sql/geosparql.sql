\set ECHO none
\pset format unaligned
\pset tuples_only on
SELECT inside, hit, metres BETWEEN 111000 AND 112000, km2 BETWEEN 49000 AND 50000,
       center_point::jsonb->>'type', center_point::jsonb->'coordinates' = '[1,1]'::jsonb
FROM kb.sparql($$
    PREFIX geo: <http://www.opengis.net/ont/geosparql#>
    PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
    PREFIX uom: <http://www.opengis.net/def/uom/OGC/1.0/>
    SELECT ?inside ?hit ?metres ?km2 ?center_point WHERE {
        BIND("POINT(1 1)"^^geo:wktLiteral AS ?a)
        BIND("POLYGON((0 0,2 0,2 2,0 2,0 0))"^^geo:wktLiteral AS ?poly)
        BIND(geof:sfWithin(?a, ?poly) AS ?inside)
        BIND(geof:sfIntersects(?poly, ?a) AS ?hit)
        BIND(geof:distance("POINT(0 0)"^^geo:wktLiteral,
            '{"type":"Point","coordinates":[0,1]}'^^geo:geoJSONLiteral, uom:metre) AS ?metres)
        BIND(geof:area(?poly, uom:square_kilometre) AS ?km2)
        BIND(geof:asGeoJSON(geof:centroid(?poly)) AS ?center_point)
    }
$$) AS t(inside boolean, hit boolean, metres float8, km2 float8, center_point text);
SELECT * FROM kb.sparql($$
    PREFIX geo: <http://www.opengis.net/ont/geosparql#>
    PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
    SELECT ?dim ?overlap (BOUND(?bad) AS ?has_z) WHERE {
        BIND(geof:intersection("POLYGON((0 0,2 0,2 2,0 2,0 0))"^^geo:wktLiteral,
             "POLYGON((1 1,3 1,3 3,1 3,1 1))"^^geo:wktLiteral) AS ?cut)
        BIND(geof:dimension(?cut) AS ?dim)
        BIND(geof:sfContains(?cut, "POINT(1.5 1.5)"^^geo:wktLiteral) AS ?overlap)
        BIND(geof:dimension("POINT Z(1 2 3)"^^geo:wktLiteral) AS ?bad)
    }
$$) AS t(dim integer, overlap boolean, has_z boolean);
BEGIN;
DO $sql$
BEGIN
    PERFORM kb.sparql_update($$
        PREFIX geo: <http://www.opengis.net/ont/geosparql#>
        PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
        INSERT { ?place <urn:inside> <urn:zone> } WHERE {
            VALUES (?place ?point) {
                (<urn:a> "POINT(1 1)"^^geo:wktLiteral)
                (<urn:b> "POINT(3 4)"^^geo:wktLiteral)
            }
            FILTER(geof:sfWithin(?point, "POLYGON((0 0,2 0,2 2,0 2,0 0))"^^geo:wktLiteral))
        }
    $$);
END $sql$;
SELECT * FROM kb.sparql('SELECT ?s WHERE { ?s <urn:inside> <urn:zone> }') AS t(s text);
ROLLBACK;

-- A user-defined type named geometry is still read through its ordinary input function.
BEGIN;
CREATE TYPE public.geometry AS ENUM ('POINT(1 2)');
SELECT * FROM kb.sparql($$
    PREFIX geo: <http://www.opengis.net/ont/geosparql#>
    SELECT ("POINT(1 2)"^^geo:wktLiteral AS ?g) WHERE {}
$$) AS t(g public.geometry);
ROLLBACK;

-- The original GeoJSON lexical form and RDF metadata remain available without PostGIS.
SELECT g::jsonb->'coordinates', doc->>'datatype'
FROM kb.sparql($$
    PREFIX geo: <http://www.opengis.net/ont/geosparql#>
    SELECT ?g (?g AS ?doc) WHERE {
        BIND('{"type":"Point","coordinates":[2,3]}'^^geo:geoJSONLiteral AS ?g)
    }
$$) AS t(g text, doc jsonb);
