// SPDX-License-Identifier: Apache-2.0
import assert from 'node:assert/strict'
import { PGlite } from '@electric-sql/pglite'
import { pg_knowledge_base } from './index.js'

const db = new PGlite({ extensions: { pg_knowledge_base } })
try {
  await db.exec('CREATE EXTENSION pg_knowledge_base')
  await db.query('SELECT kb.load($1)', ['<urn:alice> <urn:knows> <urn:bob> .'])
  const ask = async () => {
    const result = await db.query(
      "SELECT kb.sparql_json($1) -> 'boolean' AS found",
      ['ASK { <urn:alice> <urn:knows> <urn:bob> }'],
    )
    return result.rows[0].found
  }
  assert.equal(await ask(), true)
  const { rows } = await db.query(
    'SELECT * FROM kb.sparql($1) AS t(friend text)',
    ['SELECT ?friend WHERE { <urn:alice> <urn:knows> ?friend }'],
  )
  assert.deepEqual(rows, [{ friend: 'urn:bob' }])
  await assert.rejects(db.query("SELECT kb.sparql_json('ASK {')"), { code: '42601' })
  assert.equal(await ask(), true)
  await db.query('SELECT kb.sparql_update($1)', [
    'DELETE DATA { <urn:alice> <urn:knows> <urn:bob> }',
  ])
  assert.equal(await ask(), false)
  await db.exec(`
    CREATE TABLE people (id integer, name text);
    INSERT INTO people VALUES (1, 'Alice');
    SELECT kb.add_mapping('contacts', $$
      @prefix rr: <http://www.w3.org/ns/r2rml#> .
      <#Person> rr:logicalTable [ rr:tableName "public.people" ] ;
        rr:subjectMap [ rr:template "urn:person:{id}" ] ;
        rr:predicateObjectMap [
          rr:predicate <urn:name> ; rr:objectMap [ rr:column "name" ]
        ] .
    $$, 'https://example.org/');
  `)
  const mapped = await db.query(
    "SELECT kb.sparql_json($1) -> 'boolean' AS found",
    ['ASK { <urn:person:1> <urn:name> "Alice" }'],
  )
  assert.equal(mapped.rows[0].found, true)
  await assert.rejects(db.query('SELECT kb.endpoint_request()'), { code: '0A000' })
  assert.equal(await ask(), false)
} finally {
  await db.close()
}
