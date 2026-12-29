# GeoSPARQL in PostgreSQL

Version 0.3 includes Oxigraph's [GeoSPARQL 1.1 subset](https://github.com/oxigraph/oxigraph/tree/b5e679fdc61eb8917ee3847b2ada13af3855766a/lib/spargeo).
Use spatial expressions in SPARQL queries and update conditions, including
over [mapped rows](rml.md). No PostGIS installation or function registration
is required.

## Find places inside a delivery zone

The query returns `urn:a`. Replace `VALUES` with a graph pattern such as
`?place geo:hasGeometry/geo:asWKT ?point` to query your own data.

```sql
SELECT * FROM kb.sparql($$
  PREFIX geo: <http://www.opengis.net/ont/geosparql#>
  PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
  SELECT ?place WHERE {
    VALUES (?place ?point) {
      (<urn:a> "POINT(1 1)"^^geo:wktLiteral)
      (<urn:b> "POINT(3 4)"^^geo:wktLiteral)
    }
    FILTER(geof:sfWithin(?point, "POLYGON((0 0,2 0,2 2,0 2,0 0))"^^geo:wktLiteral))
  }
$$) AS t(place text);
```

## Measure the distance between points

WKT and GeoJSON can appear in the same expression. Both use two-dimensional
CRS84 coordinates in longitude, latitude order. This example returns about
111,195 metres.

```sql
SELECT * FROM kb.sparql($$
  PREFIX geo: <http://www.opengis.net/ont/geosparql#>
  PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
  PREFIX uom: <http://www.opengis.net/def/uom/OGC/1.0/>
  SELECT ?metres WHERE {
    BIND(geof:distance("POINT(0 0)"^^geo:wktLiteral,
      '{"type":"Point","coordinates":[0,1]}'^^geo:geoJSONLiteral,
      uom:metre) AS ?metres)
  }
$$) AS t(metres double precision);
```

## Supported operations and limits

- Test topology with Simple Features predicates such as `sfIntersects`,
  Egenhofer, RCC8 or `relate`. Polygon set operations, `centroid`,
  `convexHull` and `envelope` work in the coordinate plane.
- `distance` supports point pairs. It uses the haversine formula, as do
  `length` and `perimeter`. Use `uom:metre` or `uom:kilometre`. For geodesic
  `area`, use `uom:square_metre` or `uom:square_kilometre`.
- To use `geof:asGeoJSON` with SQL JSON operators, declare its result column
  as `text` and cast the value to `jsonb`. A `jsonb` result column directly
  from `kb.sparql` contains the entire RDF term.
- Extra coordinates and unsupported reference systems cause a SPARQL
  expression error. In a `BIND`, the variable stays unbound. There is no
  coordinate transformation, buffer, spatial index or automatic query rewrite.

## Use results in PostGIS

If PostGIS is installed, declare the SPARQL result column as `geometry` or
`geography`. The extension recognizes PostGIS types in any schema. It needs
no extra build flags or preloading. Without PostGIS, use `text` to read
the original literal or `jsonb` for the entire RDF term.

### WKT

The query returns `POINT(2 3)`, SRID `4326` and `true`. You can use the
same column in a spatial join with an indexed PostGIS table.

```sql
SELECT ST_AsText(g), ST_SRID(g), ST_Within(g, ST_MakeEnvelope(1,2,3,4,4326))
FROM kb.sparql($$
  PREFIX geo: <http://www.opengis.net/ont/geosparql#>
  PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
  SELECT (geof:centroid(?zone) AS ?g) WHERE {
    BIND("POLYGON((1 2,3 2,3 4,1 4,1 2))"^^geo:wktLiteral AS ?zone)
  }
$$) AS t(g geometry(Point,4326));
```

For `geo:wktLiteral`, the implicit CRS and the explicit
`<http://www.opengis.net/def/crs/OGC/1.3/CRS84>` prefix both map to SRID
4326 with longitude first. Other CRS prefixes raise an error. To work in
a different projection, use `ST_Transform(g, 3857)` on the returned geometry.
PostGIS enforces the declared subtype and SRID. Unbound variables return NULL.

### GeoJSON

Use the same column types for `geo:geoJSONLiteral`, including the result of
`geof:asGeoJSON`. This query returns `POINT(2 3)` and a distance of zero metres.

```sql
SELECT ST_AsText(pt), ST_Distance(pt::geography, loc)
FROM kb.sparql($$
  PREFIX geo: <http://www.opengis.net/ont/geosparql#>
  PREFIX geof: <http://www.opengis.net/def/function/geosparql/>
  SELECT ?pt ?loc WHERE {
    BIND('{"type":"Point","coordinates":[2,3]}'^^geo:geoJSONLiteral AS ?pt)
    BIND(geof:asGeoJSON("POINT(2 3)"^^geo:wktLiteral) AS ?loc)
  }
$$) AS t(pt geometry, loc geography(Point,4326));
```

The caller needs EXECUTE on PostGIS
[`ST_GeomFromGeoJSON(text)`](https://postgis.net/docs/ST_GeomFromGeoJSON.html).
PostGIS 3 defaults to SRID 4326 for GeoJSON geometries without a CRS.
For a Feature, extract its geometry first. Automatic conversion applies
only to the two GeoSPARQL datatypes. Ordinary string literals still use
the target type's standard input function.

### Integration test

Run `test/run.sh engine` and `test/run.sh postgis` for a disposable
PostgreSQL 19 server with PostGIS 3.7. Override the image with
`KB_POSTGIS_IMAGE`. To test an existing installation with both extensions
enabled, run `psql -X -v ON_ERROR_STOP=1 -f test/postgis.sql`.
