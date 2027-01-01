/* SPDX-License-Identifier: Apache-2.0 */
/*-------------------------------------------------------------------------
 *
 * convert.c
 *	  RDF terms as the column types of kb.sparql()'s rows (docs/design.md
 *	  §2.3).
 *
 *	text, varchar, char, name	a literal's lexical form, an IRI, "_:" and a
 *								blank node's label, a triple term in N-Triples
 *	json, jsonb					the term as SPARQL's JSON results write it:
 *								{"type": "uri" | "bnode" | "literal" | "triple",
 *								 "value", "datatype", "xml:lang", "its:dir"}
 *	numbers, boolean, dates,	the literal's value through the type's input
 *	times, timestamps			function: XML Schema's lexical forms are the
 *								ISO forms PostgreSQL reads, but for INF and
 *								-INF, a date's time zone, and a negative
 *								duration, adapted here
 *	interval					an xsd:duration
 *	bytea						an xsd:hexBinary or xsd:base64Binary's bytes,
 *								any other value's UTF-8
 *	PostGIS geometry, geography	GeoSPARQL WKT and GeoJSON
 *	any other type				its input function over the lexical form
 *
 * An unbound variable is NULL.  A value the type does not take is an error,
 * with the column's name.
 *
 *-------------------------------------------------------------------------
 */
#include "postgres.h"

#include <ctype.h>

#include "catalog/dependency.h"
#include "catalog/objectaccess.h"
#include "catalog/pg_proc.h"
#include "catalog/pg_type.h"
#include "commands/extension.h"
#include "common/base64.h"
#include "fmgr.h"
#include "miscadmin.h"
#include "parser/parse_func.h"
#include "utils/acl.h"
#include "utils/builtins.h"
#include "utils/json.h"
#include "utils/jsonb.h"
#include "utils/lsyscache.h"
#include "utils/syscache.h"
#include "utils/timestamp.h"

#include "pg_knowledge_base.h"

#define XSD "http://www.w3.org/2001/XMLSchema#"
#define GEO "http://www.opengis.net/ont/geosparql#"
#define CRS84 "<http://www.opengis.net/def/crs/OGC/1.3/CRS84>"

static bool
str_eq(KbStr s, const char *c)
{
	size_t		len = strlen(c);

	return (size_t) s.len == len && memcmp(s.ptr, c, len) == 0;
}

/* The term's text: a literal's lexical form, an IRI, a blank node's "_:label". */
static char *
term_text(const KbTerm *term)
{
	if (term->kind == KB_TERM_BNODE)
		return psprintf("_:%.*s", (int) term->value.len, term->value.ptr);
	return kb_cstring(term->value);
}

/* SPARQL's JSON results form of a term (sparesults/src/json.rs). */
static void
append_term_json(StringInfo s, const KbTerm *term)
{
	if (term->kind == KB_TERM_TRIPLE)
	{
		check_stack_depth();
		appendStringInfoString(s, "{\"type\":\"triple\",\"value\":{\"subject\":");
		append_term_json(s, &term->triple[0]);
		appendStringInfoString(s, ",\"predicate\":");
		append_term_json(s, &term->triple[1]);
		appendStringInfoString(s, ",\"object\":");
		append_term_json(s, &term->triple[2]);
		appendStringInfoString(s, "}}");
		return;
	}
	appendStringInfoString(s, "{\"type\": ");
	switch (term->kind)
	{
		case KB_TERM_IRI:
			appendStringInfoString(s, "\"uri\"");
			break;
		case KB_TERM_BNODE:
			appendStringInfoString(s, "\"bnode\"");
			break;
		default:
			appendStringInfoString(s, "\"literal\"");
			break;
	}
	appendStringInfoString(s, ", \"value\": ");
	escape_json_with_len(s, term->value.ptr ? term->value.ptr : "", (int) term->value.len);
	if (term->kind == KB_TERM_LITERAL)
	{
		if (term->lang.len > 0)
		{
			appendStringInfoString(s, ", \"xml:lang\": ");
			escape_json_with_len(s, term->lang.ptr, (int) term->lang.len);
			if (term->direction.len > 0)
			{
				appendStringInfoString(s, ", \"its:dir\": ");
				escape_json_with_len(s, term->direction.ptr, (int) term->direction.len);
			}
		}
		else if (term->datatype.len > 0 && !str_eq(term->datatype, XSD "string"))
		{
			appendStringInfoString(s, ", \"datatype\": ");
			escape_json_with_len(s, term->datatype.ptr, (int) term->datatype.len);
		}
	}
	appendStringInfoChar(s, '}');
}

static char *
term_json(const KbTerm *term)
{
	StringInfoData s;

	initStringInfo(&s);
	append_term_json(&s, term);
	return s.data;
}

static Datum
input(Oid typid, int32 typmod, char *text)
{
	Oid			typinput;
	Oid			typioparam;

	getTypeInputInfo(typid, &typinput, &typioparam);
	return OidInputFunctionCall(typinput, text, typioparam, typmod);
}

/* Only types owned by the installed extension qualify, regardless of
 * search_path. No PostGIS headers or libraries are needed at build time. */
static Oid
postgis_type(Oid ext, Oid nsp, const char *name)
{
	Oid			type = GetSysCacheOid2(TYPENAMENSP, Anum_pg_type_oid,
									   CStringGetDatum(name), ObjectIdGetDatum(nsp));

	if (OidIsValid(type) && getExtensionOfObject(TypeRelationId, type) == ext)
		return type;
	return InvalidOid;
}

static bool
postgis_target(KbPostgis *gis, Oid base)
{
	if (!gis->checked)
	{
		Oid			ext = get_extension_oid("postgis", true);

		if (OidIsValid(ext))
		{
			Oid			nsp = get_extension_schema(ext);

			gis->geometry = postgis_type(ext, nsp, "geometry");
			gis->geography = postgis_type(ext, nsp, "geography");
		}
		gis->checked = true;
	}
	return base == gis->geometry || base == gis->geography;
}

/* GeoSPARQL defaults to CRS84. PostGIS uses the same longitude/latitude
 * order for SRID 4326. Never relabel coordinates from another CRS. */
static char *
postgis_wkt(const char *value, const char *column)
{
	while (isspace((unsigned char) *value))
		value++;
	if (*value == '<')
	{
		if (strncmp(value, CRS84, sizeof(CRS84) - 1) != 0)
			ereport(ERROR,
					(errcode(ERRCODE_INVALID_TEXT_REPRESENTATION),
					 errmsg("unsupported GeoSPARQL WKT reference system in column \"%s\"", column),
					 errhint("Use CRS84 or return the literal as text and convert it explicitly.")));
		value += sizeof(CRS84) - 1;
		while (isspace((unsigned char) *value))
			value++;
	}
	return psprintf("SRID=4326;%s", value);
}

/* PostGIS 3's ST_GeomFromGeoJSON defaults to SRID 4326. The geometry
 * input function alone can leave the SRID unknown, and geography's input
 * does not accept GeoJSON. Resolve only the extension's own text overload. */
static Datum
postgis_geojson(KbPostgis *gis, Oid typid, int32 typmod, const char *value)
{
	Datum		geom;
	Oid			out;
	bool		varlena;

	if (!OidIsValid(gis->from_geojson))
	{
		Oid			ext = get_extension_oid("postgis", false);
		char	   *schema = get_namespace_name(get_extension_schema(ext));
		List	   *name = list_make2(makeString(schema), makeString("st_geomfromgeojson"));
		Oid			arg = TEXTOID;
		Oid			fn = LookupFuncName(name, 1, &arg, false);

		if (getExtensionOfObject(ProcedureRelationId, fn) != ext ||
			get_func_rettype(fn) != gis->geometry)
			ereport(ERROR,
					(errcode(ERRCODE_UNDEFINED_FUNCTION),
					 errmsg("expected PostGIS function ST_GeomFromGeoJSON(text)")));
		if (object_aclcheck(ProcedureRelationId, fn, GetUserId(), ACL_EXECUTE) != ACLCHECK_OK)
			aclcheck_error(ACLCHECK_NO_PRIV, OBJECT_FUNCTION, "st_geomfromgeojson");
		InvokeFunctionExecuteHook(fn);
		gis->from_geojson = fn;
	}
	geom = OidFunctionCall1(gis->from_geojson, CStringGetTextDatum(value));
	if (typid == gis->geometry && typmod < 0)
		return geom;

	/* Pass lossless HEXEWKB through the requested type's input function
	 * to enforce geography, subtype, SRID and domain constraints. */
	getTypeOutputInfo(gis->geometry, &out, &varlena);
	return input(typid, typmod, OidOutputFunctionCall(out, geom));
}

static int
hexval(char c)
{
	if (c >= '0' && c <= '9')
		return c - '0';
	if (c >= 'a' && c <= 'f')
		return c - 'a' + 10;
	if (c >= 'A' && c <= 'F')
		return c - 'A' + 10;
	return -1;
}

static Datum
to_bytea(const KbTerm *term)
{
	bytea	   *out;

	if (term->kind == KB_TERM_LITERAL && str_eq(term->datatype, XSD "hexBinary"))
	{
		int64		i;

		if (term->value.len % 2 != 0)
			ereport(ERROR,
					(errcode(ERRCODE_INVALID_TEXT_REPRESENTATION),
					 errmsg("invalid xsd:hexBinary value")));
		out = palloc(VARHDRSZ + term->value.len / 2);
		SET_VARSIZE(out, VARHDRSZ + term->value.len / 2);
		for (i = 0; i < term->value.len; i += 2)
		{
			int			hi = hexval(term->value.ptr[i]);
			int			lo = hexval(term->value.ptr[i + 1]);

			if (hi < 0 || lo < 0)
				ereport(ERROR,
						(errcode(ERRCODE_INVALID_TEXT_REPRESENTATION),
						 errmsg("invalid xsd:hexBinary value")));
			((unsigned char *) VARDATA(out))[i / 2] = (unsigned char) (hi * 16 + lo);
		}
		return PointerGetDatum(out);
	}
	if (term->kind == KB_TERM_LITERAL && str_eq(term->datatype, XSD "base64Binary"))
	{
		int			maxlen = pg_b64_dec_len((int) term->value.len);
		int			len;

		out = palloc(VARHDRSZ + maxlen);
		len = pg_b64_decode(term->value.ptr, (int) term->value.len,
							(uint8 *) VARDATA(out), maxlen);
		if (len < 0)
			ereport(ERROR,
					(errcode(ERRCODE_INVALID_TEXT_REPRESENTATION),
					 errmsg("invalid xsd:base64Binary value")));
		SET_VARSIZE(out, VARHDRSZ + len);
		return PointerGetDatum(out);
	}
	return PointerGetDatum(cstring_to_text_with_len(term->value.ptr ? term->value.ptr : "",
													(int) term->value.len));
}

Datum
kb_term_datum(const KbTerm *term, Oid typid, int32 typmod, bool *isnull, const char *column,
			  KbPostgis *gis)
{
	Oid			base;
	char	   *value;

	if (term->kind == KB_TERM_NONE)
	{
		*isnull = true;
		return (Datum) 0;
	}
	*isnull = false;
	base = getBaseType(typid);
	switch (base)
	{
		case TEXTOID:
			if (base == typid)
				return PointerGetDatum(cstring_to_text(term_text(term)));
			return input(typid, typmod, term_text(term));
		case VARCHAROID:
		case BPCHAROID:
		case NAMEOID:
			return input(typid, typmod, term_text(term));
		case JSONBOID:
		case JSONOID:
			return input(typid, typmod, term_json(term));
		case BYTEAOID:
			return to_bytea(term);
		default:
			break;
	}
	if (term->kind != KB_TERM_LITERAL)
	{
		/* an IRI or a blank node only where the type reads it */
		if (base != UUIDOID && base != TEXTOID)
		{
			value = term_text(term);
			ereport(ERROR,
					(errcode(ERRCODE_DATATYPE_MISMATCH),
					 errmsg("column \"%s\" of type %s cannot hold the %s %s",
							column, format_type_be(typid),
							term->kind == KB_TERM_IRI ? "IRI" :
							term->kind == KB_TERM_TRIPLE ? "triple term" : "blank node", value)));
		}
	}
	value = kb_cstring(term->value);
	if (gis && str_eq(term->datatype, GEO "wktLiteral") && postgis_target(gis, base))
		return input(typid, typmod, postgis_wkt(value, column));
	if (gis && str_eq(term->datatype, GEO "geoJSONLiteral") && postgis_target(gis, base))
		return postgis_geojson(gis, typid, typmod, value);
	switch (base)
	{
		case FLOAT4OID:
		case FLOAT8OID:
		case NUMERICOID:
			if (strcmp(value, "INF") == 0 || strcmp(value, "+INF") == 0)
				value = "Infinity";
			else if (strcmp(value, "-INF") == 0)
				value = "-Infinity";
			break;
		case DATEOID:
			{
				/* an xsd:date may end with its time zone, which a date has not */
				char	   *tz = value + strlen(value);

				if (tz > value && tz[-1] == 'Z')
					tz[-1] = '\0';
				else if (strlen(value) > 6 && (value[strlen(value) - 6] == '+' ||
											   value[strlen(value) - 6] == '-') &&
						 value[strlen(value) - 3] == ':')
					value[strlen(value) - 6] = '\0';
				break;
			}
		case INTERVALOID:
			if (value[0] == '-')
			{
				Datum		positive = input(typid, typmod, value + 1);

				return DirectFunctionCall1(interval_um, positive);
			}
			break;
		default:
			break;
	}
	return input(typid, typmod, value);
}

char *
kb_term_json(const KbTerm *term)
{
	return term_json(term);
}
