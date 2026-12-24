import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { gzipSync } from 'node:zlib'
import assert from 'node:assert/strict'

const dir = process.argv[2]
const html = readFileSync(join(dir, 'index.html'), 'utf8')
const paths = new Set([...html.matchAll(/(?:href|src)="(\/assets\/[^"]+\.js)"/g)].map(match => match[1]))
assert(paths.size)
let bytes = 0
let gzip = 0
for (const path of paths) {
  const file = readFileSync(join(dir, path))
  bytes += file.byteLength
  gzip += gzipSync(file).byteLength
}
console.log('Initial JS', dir, [...paths], { bytes, gzip })
