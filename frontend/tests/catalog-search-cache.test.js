import assert from 'node:assert/strict'
import test from 'node:test'
import { filterSongs, matchSong, songMatcher } from '../src/utils/helpers.js'

const songs = [
  { id: 1, name: 'A', aliases: ['Linked'], level: 8, artist: 'B', artist_aliases: ['Singer'] },
  { id: 2, name: 'Linked', level: 3, artist: 'C' },
  { id: 3, name: 'D', level: 5, artist: 'Linked' },
]

test('reused searches keep filters, modes and catalog revisions independent', () => {
  const ids = (overrides, data = songs) =>
    filterSongs(data, { artists: new Set(), search: 'Linked', ...overrides }).exact.map(s => s.id)
  assert.deepEqual(ids({ category: 'sun' }), [1])
  assert.deepEqual(ids({ category: 'star' }), [2])
  assert.deepEqual(ids({ searchMode: 'name' }), [1, 2])
  assert.deepEqual(ids({ searchMode: 'artist' }), [3])
  assert.deepEqual(ids({ searchMode: 'name', excludeSearch: true }), [3])
  assert.deepEqual(ids({ search: 'SINGER, A' }), [1])
  assert.deepEqual(ids({}, songs.slice(1)), [2, 3])
  assert.deepEqual(ids({}), [1, 2, 3])
  for (const text of ['Linked', 'Singer, Z', '!', 'A', '']) {
    assert.deepEqual(songs.filter(songMatcher(text)), songs.filter(s => matchSong(s, text)))
  }
})
