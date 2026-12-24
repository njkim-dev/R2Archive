import test from 'node:test'
import assert from 'node:assert/strict'
import { decodeCatalog } from '../src/api/catalog.js'

test('catalog columns preserve order, duplicates, empty values and aliases', () => {
  const rows = [
    { id: 5, name: '곡', aliases: ['A', 'B'], real_bpm: null, is_removed: false, play_count: 0 },
    { id: 2, name: '곡', aliases: [], real_bpm: 151.25, is_removed: true, play_count: 42 },
  ]
  const columns = Object.fromEntries(Object.keys(rows[0]).map(key => [key, rows.map(row => row[key])]))
  assert.deepEqual(decodeCatalog({ columns }), rows)
  assert.deepEqual(decodeCatalog({ columns: {} }), [])
  assert.equal(decodeCatalog(rows), rows)
})

test('reject incomplete or unsafe columns', () => {
  for (const columns of [{ name: [] }, { id: [1], name: [] }, { id: [1], ['__proto__']: [{}] }]) {
    assert.throws(() => decodeCatalog({ columns }), TypeError)
  }
})
