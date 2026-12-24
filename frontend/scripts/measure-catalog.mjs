import { catalogAccept, decodeCatalog } from '../src/api/catalog.js'
import assert from 'node:assert/strict'
import { get } from 'node:https'
import { gunzipSync } from 'node:zlib'
import { setTimeout as delay } from 'node:timers/promises'

const compact = process.argv.includes('--compact')
function measure(path, accept) {
  return new Promise((resolve, reject) => {
    const start = performance.now()
    const headers = { 'X-R2Archive-Test': '1', 'Accept-Encoding': 'gzip', Accept: accept }
    get('https://r2archive.com/api/' + path, { headers, signal: AbortSignal.timeout(20000) }, res => {
      const first = performance.now()
      const parts = []
      res.on('error', reject)
      res.on('data', part => parts.push(part))
      res.on('end', () => {
        const end = performance.now()
        try {
          assert.equal(res.statusCode, 200)
          const body = Buffer.concat(parts)
          const raw = res.headers['content-encoding'] === 'gzip' ? gunzipSync(body) : body
          const data = JSON.parse(raw)
          const decoded = decodeCatalog(data)
          const count = decoded.length
          assert(count > 0)
          const timing = res.headers['server-timing'] || '-'
          console.log('CATALOG', path, accept, 'rows', count, 'headers_ms', Math.round(first-start),
            'body_ms', Math.round(end-first), 'total_ms', Math.round(end-start),
            'bytes', raw.length, 'wire', body.length, 'server', timing)
          if (Array.isArray(data)) {
            console.log('SHAPE', path, 'videos', data.filter(s => s.youtube_url).length,
              'distinct_urls', new Set(data.map(s => s.youtube_url)).size,
              'aliases', data.reduce((n,s) => n + s.aliases.length + s.artist_aliases.length, 0))
          }
          assert(decoded.every(s => !s.is_removed && typeof s.name === 'string' && Array.isArray(s.aliases)))
          if (accept === catalogAccept) {
            assert(data.columns && /cache;desc=(miss|hit)/.test(timing))
            assert.equal(res.headers['content-encoding'], 'gzip')
            if (timing.includes('cache;desc=miss')) assert.match(timing, /rust;dur=/)
          } else assert(Array.isArray(data))
          resolve(decoded)
        } catch (e) { reject(e) }
      })
    }).on('error', reject)
  })
}

for (let round = 0; round < 3; round++) {
  if (round) await delay(9500)
  for (const path of ['songs', 'xyx/songs']) {
    const data = await measure(path, compact ? catalogAccept : 'application/json')
    if (compact && round === 2) {
      const classic = await measure(path, 'application/json')
      assert.deepEqual(data.map(s => s.id), classic.map(s => s.id))
      for (let i = 0; i < data.length; i++) {
        for (const field of ['name', 'artist', 'korea_name', 'xyx_name', 'level', 'bpm', 'aliases', 'artist_aliases']) {
          assert.deepEqual(data[i][field], classic[i][field])
        }
      }
    }
  }
}
