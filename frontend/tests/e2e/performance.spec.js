import { test, expect } from '@playwright/test'
import { watchLayout, waitForFrames } from './layout.js'

const song = {
  id: 1, name: 'Speed Song', artist: 'Test', level: 8, bpm: 160, combo: 600,
  time: '2:00', file_order: 1, play_count: 0, favorite_count: 0, aliases: [], artist_aliases: [],
}
const meta = { total_count: 1, level_min: 1, level_max: 12, bpm_min: 160, bpm_max: 160, top_artists: [] }

function gate() {
  let release
  const promise = new Promise(resolve => { release = resolve })
  return { promise, release }
}

async function intercept(page, catalog, ranking) {
  const counts = new Map()
  await page.route('**/api/**', async route => {
    const url = new URL(route.request().url())
    if (!url.pathname.startsWith('/api/')) return route.continue()
    const path = url.pathname.slice(5)
    counts.set(path, (counts.get(path) || 0) + 1)
    let json = []
    if (path === 'auth/me') json = { user: null }
    if (path === 'songs') {
      await catalog.promise
      json = [song]
    }
    if (path === 'meta') json = meta
    if (path === 'rankings/songs') {
      const speed = url.searchParams.get('speed') || 'all'
      if (speed === 'normal') await ranking.promise
      json = [{ song_id: 1, total_records: 1, group_top: null, top: {
        user_id: 7, nickname: 'Leader', judgment_percent: speed === 'normal' ? 91 : speed === 'fast' ? 95 : 99,
        visibility: 'public', speed: speed === 'all' ? 'ultra' : speed,
      } }]
    }
    await route.fulfill({ json })
  })
  return counts
}

for (const width of [1440, 390]) {
  test(`catalog and rankings stay stable with delayed responses at ${width}`, async ({ page }, info) => {
    test.skip(info.project.name !== (width === 390 ? 'chromium-768' : 'chromium-1920'))
    await page.setViewportSize({ width, height: 900 })
    const catalog = gate()
    const ranking = gate()
    const counts = await intercept(page, catalog, ranking)
    const scripts = []
    page.on('request', request => {
      if (request.resourceType() === 'script') scripts.push(request.url())
    })
    await page.goto('/')
    await expect(page.locator('.catalog-loading')).toBeVisible()
    const toolbar = await watchLayout(page, width === 390 ? ['.mob-top'] : ['.topbar', '.main'])
    await toolbar.expectStable()
    catalog.release()
    await expect(page.locator('[data-song-id="1"]')).toBeVisible()
    await toolbar.expectStable()
    await toolbar.stop()
    for (const key of ['songs', 'meta', 'auth/me', 'personal-categories/filters']) {
      expect(counts.get(key), key).toBe(1)
    }
    expect(scripts.some(url => /\/(SongModal|MyPageModal|FeedbackModal)[.-]/.test(url))).toBeFalsy()

    await page.goto('/rankings')
    const judge = page.locator('.judge:visible').first()
    await expect(judge).toContainText('99.000')
    expect(counts.get('rankings/songs')).toBe(1)
    const layout = await watchLayout(page, width === 390
      ? ['.mob-top', '.mob-rk-card', '.ranking-speed-tabs']
      : ['.rankings-topbar', '.tbl-header', '.tbl-row', '.ranking-speed-tabs'])
    const delayed = page.waitForResponse(r => r.url().includes('speed=normal'))
    await page.getByRole('button', { name: '보통만 보기' }).click()
    await expect.poll(() => counts.get('rankings/songs')).toBe(2)
    await layout.expectStable()
    await page.getByRole('button', { name: '고속만 보기', exact: true }).click()
    await expect(judge).toContainText('95.000')
    ranking.release()
    await delayed
    await waitForFrames(page)
    await expect(judge).toContainText('95.000')
    await layout.expectStable()
    await layout.stop()
  })
}
