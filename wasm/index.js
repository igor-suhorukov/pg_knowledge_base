// SPDX-License-Identifier: Apache-2.0
export const pg_knowledge_base = {
  name: 'pg_knowledge_base',
  async setup() {
    return {
      bundlePath: new URL('./build/pg_knowledge_base.tar.gz', import.meta.url),
    }
  },
}
