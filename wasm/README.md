# pg_knowledge_base for PGlite

The PGlite build links the Rust engine directly into the PostgreSQL extension.
Use SQL for loading RDF, querying and updating the graph. The native HTTP/TLS
worker requires a postmaster. In PGlite, `kb.endpoint_request()` raises
`feature_not_supported`. The engine is fixed at build time, so the setting
`kb.engine_library` is unavailable. R2RML mappings use the in-memory cache.
The shared file cache is disabled for PGlite's single backend.

The Rust build uses `panic=abort` to avoid importing an exception tag from
the main module. An internal Rust panic can terminate the instance. Ordinary
query errors still return through the extension's error API.

## GitHub Actions

The [PGlite WASM workflow](../.github/workflows/wasm.yml) runs when you publish
a stable GitHub release tagged `vMAJOR.MINOR.PATCH`, such as `v0.4.0`.
After the Node.js smoke test passes, the workflow attaches two files to the
release under **Assets**.

- `pg_knowledge_base.tar.gz` is the compressed extension bundle. Serve it from
  your site or a CORS-enabled host and register its URL in the browser with
  `new PGlite({ extensions: { pg_knowledge_base: new URL('/pg_knowledge_base.tar.gz', location.origin) } })`.
- `pg_knowledge_base-wasm.zip` includes the JavaScript wrapper and the same
  bundle. Extract it into `wasm/` for the example below. Keep the inner
  `build/pg_knowledge_base.tar.gz` compressed. The ZIP is also available
  under **Artifacts** in the workflow run.

## Local build

Use Rust 1.99 or later, Emscripten 6.0.13 on PATH, Node.js 20 or later,
and the PostgreSQL 19 source tree from PGlite 0.6.4's `postgres-pglite`
submodule. To generate headers in a fresh checkout of that submodule, install
Bison, Flex, Perl and Make, activate the Emscripten SDK and run

```sh
CFLAGS="-m32 -fPIC -D__PGLITE__ -O2 -sSUPPORT_LONGJMP=emscripten" \
  emconfigure ./configure ac_cv_exeext=.js --host=wasm32-unknown-emscripten \
  --disable-spinlocks --disable-largefile --without-readline --without-icu \
  --without-zlib --with-template=emscripten --prefix=/pglite
emmake make -C src/backend generated-headers
```

From the root of pg_knowledge_base run

```sh
rustup target add wasm32-unknown-emscripten
bash wasm/build.sh /path/to/pglite/postgres-pglite
npm install --prefix wasm --no-package-lock
npm test --prefix wasm
```

The bundle contains the side module, control file and all SQL versions.
Keep `wasm/index.js` beside its `build/pg_knowledge_base.tar.gz` asset.
Browser bundlers must serve the archive at the URL resolved by the wrapper.

```js
import { PGlite } from '@electric-sql/pglite'
import { pg_knowledge_base } from './wasm/index.js'

const db = new PGlite({ extensions: { pg_knowledge_base } })
await db.exec('CREATE EXTENSION IF NOT EXISTS pg_knowledge_base')
await db.query('SELECT kb.load($1)', ['<urn:alice> <urn:knows> <urn:bob> .'])
const { rows } = await db.query('SELECT kb.sparql_json($1) AS result', [
  'ASK { <urn:alice> <urn:knows> <urn:bob> }',
])
console.log(rows[0].result.boolean)
await db.close()
```
