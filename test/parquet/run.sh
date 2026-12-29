#!/bin/bash
# SPDX-License-Identifier: Apache-2.0
# Sourced from run.sh. Build with PGXS, then mount just the binaries and
# extension scripts into the matching PostgreSQL 19 Parquet image.
set -e
need_images
work=$(mktemp -d "$KB_CACHE/runs/parquet-XXXXXXXX")
chmod 755 "$work"
if [ "$KB_UID" = 0 ]; then chown 999 "$work"; fi
KB_WORK="$work" compose --profile run run --rm -T vanilla bash -ec '
    . /src/test/build.sh
    cp "$(pg_config --pkglibdir)/pg_knowledge_base.so" /work/
'
files=()
for file in "$ROOT"/sql/*.sql "$ROOT"/pg_knowledge_base.control; do
    files+=(-v "$file:/usr/share/postgresql/19/extension/${file##*/}:ro")
done
docker run --rm --network none --user postgres --entrypoint bash \
    -v "$work/pg_knowledge_base.so:/usr/lib/postgresql/19/lib/pg_knowledge_base.so:ro" \
    -v "$KB_ENGINE_BUILD/lib/libkb_engine.so:/usr/lib/postgresql/19/lib/libkb_engine.so:ro" \
    -v "$ROOT/test/parquet/check.sql:/check.sql:ro" "${files[@]}" \
    "${KB_PARQUET_IMAGE:-ghcr.io/igor-suhorukov/pg_vexec:v0.7.0-parquet}" -ec '
    export PGDATA=/tmp/data PGHOST=/tmp
    initdb -D "$PGDATA" -A trust -E UTF8 --locale=C.UTF-8 >/dev/null
    pg_ctl -D "$PGDATA" -o "-k /tmp -c listen_addresses= -c shared_preload_libraries=vexec_parquet" -w start
    psql -X -v ON_ERROR_STOP=1 -f /check.sql
    pg_ctl -D "$PGDATA" -m fast -w stop
' 2>&1 | tee "$work/output.log"
