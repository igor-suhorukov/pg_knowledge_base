#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Build in isolation so a native PGXS build never reuses a wasm object.
set -euo pipefail
cd "$(dirname "$0")/.."
pg=${1:?usage: bash wasm/build.sh /path/to/configured/postgres-pglite}
headers="$pg/src/include"
if ! grep -q '^#define SIZEOF_VOID_P 4$' "$headers/pg_config.h" ||
   ! grep -Eq '^#define PG_VERSION_NUM 19[0-9]{4}$' "$headers/pg_config.h" ||
   [[ ! -f "$headers/utils/errcodes.h" ]]; then
    echo "Generate the WASM server headers for postgres-pglite 19 first." >&2
    exit 1
fi

target=wasm32-unknown-emscripten
out="$PWD/wasm/build"
stage="$out/stage"
lib=lib/postgresql
sql=share/postgresql/extension
mkdir -p "$stage/$lib" "$stage/$sql"

# Only the final link is a side module. Compile dependencies as PIC too.
cargo rustc --manifest-path engine/Cargo.toml --locked --release \
    --target "$target" --target-dir "$out" --crate-type staticlib \
    --config 'target.wasm32-unknown-emscripten.rustflags=["-Crelocation-model=pic","-Cpanic=abort"]'

# Pull only the extra Rust runtime dependencies from the PIC C library.
embuilder build libc --pic
libc=$(emcc -sSIDE_MODULE=2 --print-file-name=libc.a)
runtime=$(mktemp -d "$out/runtime.XXXXXXXX")
trap 'rm -rf "$runtime"' EXIT
(cd "$runtime" && emar x "$libc" logf.o logf_data.o log1p.o __math_divzerof.o __math_invalidf.o \
    dirfd.o writev.o wasi-helpers.o library_pthread_stub.o \
    pthread_attr_{init,destroy,setstacksize}.o pthread_condattr_{init,destroy,setclock}.o \
    default_attr.o emscripten_yield_stub.o sched_yield.o)

emcc -O2 -fPIC -sSUPPORT_LONGJMP=emscripten -shared -sSIDE_MODULE=2 -Wl,--export-dynamic \
    -D__PGLITE__ -DKB_PGLITE -Dlongjmp=pgl_longjmp -Dsiglongjmp=pgl_siglongjmp \
    -include limits.h -I"$headers" -Iinclude -Isrc \
    "$pg"/src/common/{base64,d2s}.c "$pg"/src/port/strlcat.c \
    wasm/compat.c src/{call,documents,convert,engine,functions,module,sql,store,trace}.c \
    "$out/$target/release/libkb_engine.a" "$runtime"/*.o -o "$stage/$lib/pg_knowledge_base.so"

cp pg_knowledge_base.control sql/pg_knowledge_base--*.sql "$stage/$sql/"
(cd "$stage" && tar -czf "$out/pg_knowledge_base.tar.gz" \
    "$lib/pg_knowledge_base.so" "$sql"/pg_knowledge_base.control "$sql"/pg_knowledge_base--*.sql)
