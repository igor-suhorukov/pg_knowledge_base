#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Each asset gets a fresh stock PostgreSQL image, with no build tree mounted.
set -euo pipefail

case "$1" in
    *.deb) dpkg -i "$1" ;;
    *.tar.gz) tar -xzf "$1" -C / ;;
    *) exit 1 ;;
esac

export PGHOST=/tmp PGDATABASE=postgres PGUSER=postgres
data=$(mktemp -d)
chown postgres "$data"
gosu postgres initdb -D "$data" -A trust -E UTF8 --locale=C.UTF-8 > /dev/null
gosu postgres pg_ctl -D "$data" -o "-k /tmp -h ''" -w start
trap 'gosu postgres pg_ctl -D "$data" -m fast -w stop' EXIT
psql -X -v ON_ERROR_STOP=1 <<'SQL'
CREATE EXTENSION pg_knowledge_base;
SELECT kb.load('<urn:alice> <urn:knows> <urn:bob> .');
DO $$
BEGIN
    IF (kb.sparql_json('ASK { <urn:alice> <urn:knows> <urn:bob> }') -> 'boolean')
        IS DISTINCT FROM 'true'::jsonb THEN
        RAISE EXCEPTION 'SPARQL smoke test failed';
    END IF;
END
$$;
SQL
