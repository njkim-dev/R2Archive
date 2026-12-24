import assert from 'node:assert/strict'
import { createHash } from 'node:crypto'
import { readFile, writeFile } from 'node:fs/promises'
import { setTimeout as delay } from 'node:timers/promises'

const origin = 'https://r2archive.com'
const headers = { 'X-R2Archive-Test': '1', 'Cache-Control': 'no-cache' }

async function get(path) {
  const response = await fetch(new URL(path, origin), { headers, signal: AbortSignal.timeout(15000) })
  assert.equal(response.status, 200, path)
  return Buffer.from(await response.arrayBuffer())
}

async function shopAssets() {
  const html = (await get('/shop')).toString()
  const assets = new Set([...html.matchAll(/(?:src|href)=["'](\/assets\/[^"']+)["']/g)].map(match => match[1]))
  const entry = [...assets].find(path => /^\/assets\/index-[\w-]+\.js$/.test(path))
  assert.ok(entry, 'Shop HTML is missing its frontend entry')
  const bundle = (await get(entry)).toString()
  const shop = [...bundle.matchAll(/(?:\.\/|\/assets\/)(ShopPage-[\w-]+\.js)/g)]
  assert.ok(shop.length, 'Frontend entry is missing the shop bundle')
  for (const [, name] of shop) assets.add('/assets/' + name)
  const release = html.match(/<meta name="r2-release" content="([a-f0-9]{40})">/)?.[1]
  return { release, paths: [...assets].sort() }
}

async function fingerprints(paths) {
  return Object.fromEntries(await Promise.all(paths.map(async path => [path, createHash('sha256').update(await get(path)).digest('hex')])))
}

const [mode, file, expected] = process.argv.slice(2)
if (mode === 'capture') {
  const { paths } = await shopAssets()
  await writeFile(file, JSON.stringify(await fingerprints(paths)))
  console.log('Captured existing frontend assets', paths)
} else if (mode === 'watch') {
  const previous = JSON.parse(await readFile(file, 'utf8'))
  const oldPaths = Object.keys(previous)
  const deadline = Date.now() + 10 * 60_000
  while (true) {
    assert.deepEqual(await fingerprints(oldPaths), previous, 'Existing assets must remain available during rollout')
    const { paths, release } = await shopAssets()
    if (expected ? release === expected : paths.some(path => !Object.hasOwn(previous, path))) {
      if (expected) console.log('Verified web release', release)
      await fingerprints(paths)
      assert.equal(JSON.parse(await get('/api/health/ready')).status, 'ready')
      console.log('Verified existing and new frontend assets and API readiness', paths)
      break
    }
    assert.ok(Date.now() < deadline, 'New frontend assets did not roll out')
    await delay(6000)
  }
} else {
  throw new Error('Expected capture or watch')
}
