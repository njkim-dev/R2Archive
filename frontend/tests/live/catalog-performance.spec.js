import { test, expect } from '@playwright/test'

test.use({ extraHTTPHeaders: { 'X-R2Archive-Test': '1', 'Cache-Control': 'no-cache' } })
test.skip(!process.env.LIVE_CATALOG, 'Run with the catalog rollout workflow')

test('health and public catalog response consistency', async ({ request }, info) => {
  test.skip(info.project.name !== 'live-1440')
  async function get(path) {
    const start = performance.now()
    const response = await request.get('/api/' + path)
    expect(response.status(), path).toBe(200)
    console.log(path, Math.round(performance.now() - start), 'ms')
    return response.json()
  }
  expect((await get('health/live')).status).toBe('ok')
  expect((await get('health/ready')).status).toBe('ready')
  const pmang = await get('pmang-songs')
  expect(pmang.length).toBeGreaterThan(0)
  expect(pmang.every(s => Number.isInteger(s.id) && Array.isArray(s.aliases) &&
    (s.matched_song_id === null || Number.isInteger(s.matched_song_id)))).toBe(true)
  expect(pmang.some(s => s.matched_song_id !== null)).toBe(true)
  console.log('Pmang rows', pmang.length, 'matched', pmang.filter(s => s.matched_song_id !== null).length)
  const search = await get('shop/image-search/status')
  expect(typeof search.available).toBe('boolean')
  expect(Array.isArray(search.slots)).toBe(true)
  console.log('Search availability', search.available, 'automatic', search.automatic)
  for (const prefix of ['', 'xyx/']) {
    const meta = await get(prefix + 'meta')
    const songs = await get(prefix + 'songs')
    expect(songs.length).toBeGreaterThan(0)
    expect(songs).toHaveLength(meta.total_count)
    expect(songs.some(song => song.is_removed)).toBe(false)
    expect(songs.filter(s => s.is_change)).toHaveLength(meta.change_count)
    expect(songs.filter(s => s.is_new)).toHaveLength(meta.new_count)
    const again = await get(prefix + 'songs')
    expect(again.map(s => s.id)).toEqual(songs.map(s => s.id))
    const denied = await request.get('/api/' + prefix + 'songs/removed')
    expect([401, 403]).toContain(denied.status())
    if (!prefix) {
      const combined = await get('songs?include_removed=true')
      expect(combined.filter(s => !s.is_removed)).toHaveLength(songs.length)
      expect(combined.some(s => s.is_removed)).toBe(true)
    }
  }
  for (const speed of ['all', 'normal', 'fast', 'ultra']) {
    const rows = await get('rankings/songs?speed=' + speed)
    if (speed === 'all') expect(rows.length).toBeGreaterThan(0)
    expect(new Set(rows.map(r => r.song_id)).size).toBe(rows.length)
    expect(rows.every(r => r.total_records > 0 && r.top.visibility === 'public' && !r.top.is_mine &&
      r.group_top === null && (speed === 'all' || r.top.speed === speed))).toBe(true)
  }
})

test('music pages render rows and load detail on demand', async ({ page }) => {
  const errors = []
  page.on('pageerror', e => errors.push(e.message))
  for (const path of ['/music/', '/xyx/']) {
    const start = performance.now()
    await page.goto(path, { waitUntil: 'domcontentloaded' })
    const row = page.locator('[data-song-id]:visible').first()
    await expect(row).toBeVisible({ timeout: 20000 })
    console.log('Visible catalog row', path, Math.round(performance.now() - start), 'ms')
    const timing = await page.evaluate(() => {
      const resources = performance.getEntriesByType('resource')
      const requests = resources.filter(r => /\/api\/(xyx\/)?songs$/.test(new URL(r.name).pathname))
      const main = resources.find(r => /\/assets\/index-[\w-]+\.js$/.test(new URL(r.name).pathname))
      return { count: requests.length, start: Math.round(requests[0]?.startTime),
        end: Math.round(requests[0]?.responseEnd), mainEnd: Math.round(main?.responseEnd) }
    })
    expect(timing.count).toBe(1)
    console.log('Catalog waterfall', path, timing)
    expect(await page.evaluate(() => performance.getEntriesByType('resource').some(e =>
      e.name.includes('/assets/SongModal-')))).toBe(false)
    const id = await row.getAttribute('data-song-id')
    const detail = page.waitForResponse(r => new URL(r.url()).pathname.endsWith('/songs/' + id))
    await row.click()
    expect((await detail).status()).toBe(200)
    await expect(page.locator('.m-close:visible, .mob-detail.open:visible').first()).toBeVisible()
  }
  await page.goto('/music/rankings', { waitUntil: 'domcontentloaded' })
  await expect(page.locator('.tbl-row:visible, .mob-rk-card:visible').first()).toBeVisible({ timeout: 20000 })
  const response = page.waitForResponse(r => r.url().includes('rankings/songs') && r.url().includes('speed=normal'))
  await page.getByRole('button', { name: '보통만 보기' }).click()
  expect((await response).status()).toBe(200)
  expect(errors).toEqual([])
})

test('Pmang catalog search recovers and shop lists items', async ({ page }) => {
  const errors = []
  page.on('pageerror', e => errors.push(e.name))
  const response = page.waitForResponse(r => new URL(r.url()).pathname === '/api/pmang-songs')
  await page.goto('/music/pmang-songs', { waitUntil: 'domcontentloaded' })
  const rows = await (await response).json()
  const first = page.locator('[data-song-id]:visible').first()
  await expect(first).toBeVisible({ timeout: 20000 })
  const id = Number(await first.getAttribute('data-song-id'))
  const entry = rows.find(s => s.id === id)
  expect(entry).toBeTruthy()
  const search = page.getByPlaceholder(/검색어 입력/).first()
  await search.fill('R2ArchiveNoPmangMatch561270')
  await expect(first).not.toBeVisible()
  await search.fill(entry.name)
  await expect(page.locator(`[data-song-id="${id}"]:visible`).first()).toBeVisible()
  await search.fill('')
  await expect(first).toBeVisible()
  await page.goto('/shop', { waitUntil: 'domcontentloaded' })
  await expect(page.locator('.shop-card:visible').first()).toBeVisible({ timeout: 30000 })
  await expect(page.getByLabel('아이템 이름으로 검색', { exact: true })).toBeVisible()
  expect(errors).toEqual([])
})
