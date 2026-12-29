# Calling PostgreSQL functions from SPARQL

In version 0.3, a database administrator can expose a scalar PostgreSQL
function to SPARQL expressions, including queries over HTTP and the WHERE
clause of a SPARQL update. Use a trusted schema for the function.

## kb.register_function

`kb.register_function(iri text, target regprocedure)` binds a function IRI
to one overload in the current database. The IRI starts with
`urn:postgres:function:` followed by an ASCII identifier that starts with
a letter or underscore and can contain letters, digits, dots, hyphens and
underscores. Use a schema-qualified signature to identify the overload.

```sql
CREATE FUNCTION public.price(text, text) RETURNS numeric
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT (jsonb_path_query_first($1::jsonb, $2::jsonpath) #>> '{}')::numeric
$$;
SELECT kb.register_function('urn:postgres:function:price', 'public.price(text,text)');

SELECT * FROM kb.sparql($$
    PREFIX pg: <urn:postgres:function:>
    SELECT ?price WHERE {
        VALUES ?item { '{"price":299}' '{"price":25}' }
        BIND(pg:price(?item, "$.price") AS ?price)
        FILTER(?price > 100)
    }
$$) AS t(price numeric);
```

The result is 299. Arguments are text, using the lexical value for a
literal, the absolute IRI for a resource, or the blank node label with
`_:`. Wrap JSONB, XML or other typed functions in a SQL function that takes
text. A result can be text, a boolean, a standard integer, decimal or
floating-point number, a date, time, timestamp or bytea. Results follow
the [R2RML datatype conversion](design.md#42-compilation). SQL NULL produces
an unbound expression. A PostgreSQL error aborts the statement.

Only fixed-arity, scalar, security invoker functions marked STABLE or
IMMUTABLE are eligible. Review each function and its owner before registration.
Publication requires EXECUTE on `kb.register_function` and INSERT on
`kb.sparql_functions`. The caller needs USAGE on the target schema and
EXECUTE on the target function at call time. Registration never grants those
permissions. A duplicate IRI fails. List the bindings with
`SELECT iri, target FROM kb.sparql_functions`. Remove a binding before dropping
its target. Registrations store function OIDs and follow renames.

## kb.unregister_function

`kb.unregister_function(iri text)` returns true when it removes a binding
and false when the IRI is absent. It requires EXECUTE on the helper and
DELETE on the registry. The underlying SQL function remains available.
Changes to the registry are transactional.

```sql
SELECT kb.unregister_function('urn:postgres:function:price');
```
