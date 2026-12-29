/* SPDX-License-Identifier: Apache-2.0 */
/* Store-independent document processing. */
#include "postgres.h"

#include "funcapi.h"
#include "varatt.h"
#include "utils/builtins.h"
#include "utils/json.h"
#include "utils/jsonb.h"
#include "utils/memutils.h"
#include "utils/tuplestore.h"

#include "pg_knowledge_base.h"

PG_FUNCTION_INFO_V1(kb_parse);

typedef struct ParsedRows
{
	ReturnSetInfo *result;
	MemoryContext row;
} ParsedRows;

static KbStr
text_arg(FunctionCallInfo fcinfo, int index)
{
	text	   *value;

	if (PG_ARGISNULL(index))
		return kb_str(NULL);
	value = PG_GETARG_TEXT_PP(index);
	return kb_str_len(VARDATA_ANY(value), VARSIZE_ANY_EXHDR(value));
}

static void
put_quad(KbCall *call, void *arg)
{
	const KbStr *terms = arg;
	ParsedRows *rows = call->write_arg;
	MemoryContext old = MemoryContextSwitchTo(rows->row);
	Datum		values[4] = {0};
	bool		nulls[4];

	for (int i = 0; i < 4; i++)
	{
		nulls[i] = terms[i].ptr == NULL;
		if (!nulls[i])
			values[i] = PointerGetDatum(cstring_to_text_with_len(terms[i].ptr, terms[i].len));
	}
	tuplestore_putvalues(rows->result->setResult, rows->result->setDesc, values, nulls);
	MemoryContextSwitchTo(old);
	MemoryContextReset(rows->row);
}

static int32
parsed_quad(void *ctx, const KbStr *terms)
{
	return kb_call_guard(ctx, put_quad, unconstify(KbStr *, terms));
}

Datum
kb_parse(PG_FUNCTION_ARGS)
{
	ParsedRows	rows;
	KbError		err = {0};
	KbCall	   *call;
	int32		rc;

	InitMaterializedSRF(fcinfo, MAT_SRF_USE_EXPECTED_DESC);
	if (PG_ARGISNULL(0) || PG_ARGISNULL(1))
		return (Datum) 0;

	call = kb_call_begin(false, "parsing an RDF document");
	rows.result = (ReturnSetInfo *) fcinfo->resultinfo;
	rows.row = AllocSetContextCreate(call->mcxt, "kb.parse row", ALLOCSET_SMALL_SIZES);
	call->write_arg = &rows;
	call->host.parsed_quad = parsed_quad;
	rc = kb_api()->parse(&call->host, text_arg(fcinfo, 0), text_arg(fcinfo, 1),
						 text_arg(fcinfo, 2), false, &err);
	kb_call_check(call, rc, &err);
	kb_call_finish(call);
	return (Datum) 0;
}

PG_FUNCTION_INFO_V1(kb_convert);

Datum
kb_convert(PG_FUNCTION_ARGS)
{
	KbCall	   *call;
	KbError		err = {0};
	StringInfo	out;
	int32		rc;

	if (PG_ARGISNULL(0) || PG_ARGISNULL(1) || PG_ARGISNULL(2))
		PG_RETURN_NULL();

	out = makeStringInfo();
	call = kb_call_begin(false, "converting an RDF document");
	call->out = out;
	rc = kb_api()->convert(&call->host, text_arg(fcinfo, 0), text_arg(fcinfo, 1),
						   text_arg(fcinfo, 2), text_arg(fcinfo, 3), &err);
	kb_call_check(call, rc, &err);
	kb_call_finish(call);
	PG_RETURN_TEXT_P(cstring_to_text_with_len(out->data, out->len));
}

PG_FUNCTION_INFO_V1(kb_validate);

Datum
kb_validate(PG_FUNCTION_ARGS)
{
	KbCall	   *call;
	KbError		err = {0};
	int32		rc;

	if (PG_ARGISNULL(0) || PG_ARGISNULL(1))
		PG_RETURN_NULL();
	call = kb_call_begin(false, "validating RDF syntax");
	rc = kb_api()->parse(&call->host, text_arg(fcinfo, 0), text_arg(fcinfo, 1),
						 text_arg(fcinfo, 2), true, &err);
	/* Only malformed RDF is a negative result. Propagate configuration,
	 * memory and cancellation errors to PostgreSQL. */
	if (rc == KB_ERR_SYNTAX)
		kb_api()->free_string(err.message);
	else
		kb_call_check(call, rc, &err);
	kb_call_finish(call);
	PG_RETURN_BOOL(rc == KB_OK);
}

PG_FUNCTION_INFO_V1(kb_parse_results);

typedef struct ParsedSolution
{
	int32		n;
	const KbStr *names;
	const KbTerm *terms;
} ParsedSolution;

static void
put_solution(KbCall *call, void *arg)
{
	ParsedSolution *solution = arg;
	ParsedRows *rows = call->write_arg;
	MemoryContext old = MemoryContextSwitchTo(rows->row);
	StringInfoData json;
	Datum		value;
	bool		isnull = false;

	initStringInfo(&json);
	appendStringInfoChar(&json, '{');
	for (int i = 0; i < solution->n; i++)
	{
		KbStr		name = solution->names[i];

		if (i)
			appendStringInfoChar(&json, ',');
		escape_json_with_len(&json, name.ptr, name.len);
		appendStringInfoChar(&json, ':');
		appendStringInfoString(&json, kb_term_json(&solution->terms[i]));
	}
	appendStringInfoChar(&json, '}');
	value = DirectFunctionCall1(jsonb_in, CStringGetDatum(json.data));
	tuplestore_putvalues(rows->result->setResult, rows->result->setDesc, &value, &isnull);
	MemoryContextSwitchTo(old);
	MemoryContextReset(rows->row);
}

static int32
parsed_solution(void *ctx, int32 n, const KbStr *names, const KbTerm *terms)
{
	ParsedSolution solution = {n, names, terms};

	return kb_call_guard(ctx, put_solution, &solution);
}

Datum
kb_parse_results(PG_FUNCTION_ARGS)
{
	ParsedRows	rows;
	KbError		err = {0};
	KbCall	   *call;
	int32		rc;

	InitMaterializedSRF(fcinfo, MAT_SRF_USE_EXPECTED_DESC);
	call = kb_call_begin(false, "parsing SPARQL results");
	rows.result = (ReturnSetInfo *) fcinfo->resultinfo;
	rows.row = AllocSetContextCreate(call->mcxt, "kb.parse_results row", ALLOCSET_SMALL_SIZES);
	call->write_arg = &rows;
	call->host.parsed_solution = parsed_solution;
	rc = kb_api()->parse_results(&call->host, text_arg(fcinfo, 0), text_arg(fcinfo, 1), &err);
	kb_call_check(call, rc, &err);
	kb_call_finish(call);
	return (Datum) 0;
}

PG_FUNCTION_INFO_V1(kb_delimited_rows);

/* The engine calls write once per record inside kb_call_guard. */
static bool
put_json_row(void *arg, const char *data, size_t len)
{
	ParsedRows *rows = arg;
	MemoryContext old = MemoryContextSwitchTo(rows->row);
	Datum		value = DirectFunctionCall1(jsonb_in, CStringGetDatum(pnstrdup(data, len)));
	bool		isnull = false;

	tuplestore_putvalues(rows->result->setResult, rows->result->setDesc, &value, &isnull);
	MemoryContextSwitchTo(old);
	MemoryContextReset(rows->row);
	return true;
}

Datum
kb_delimited_rows(PG_FUNCTION_ARGS)
{
	ParsedRows	rows;
	KbError		err = {0};
	KbCall	   *call;
	int32		rc;

	InitMaterializedSRF(fcinfo, MAT_SRF_USE_EXPECTED_DESC);
	call = kb_call_begin(false, "parsing delimited records");
	rows.result = (ReturnSetInfo *) fcinfo->resultinfo;
	rows.row = AllocSetContextCreate(call->mcxt, "kb.delimited_rows row", ALLOCSET_SMALL_SIZES);
	call->write_arg = &rows;
	call->write_fn = put_json_row;
	rc = kb_api()->delimited_rows(&call->host, text_arg(fcinfo, 0), text_arg(fcinfo, 1), &err);
	kb_call_check(call, rc, &err);
	kb_call_finish(call);
	return (Datum) 0;
}
