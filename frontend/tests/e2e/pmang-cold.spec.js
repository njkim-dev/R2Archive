import { expect, test } from '@playwright/test'
import { watchLayout } from './layout.js'

for (const width of [1440, 390]) test(`Pmang opens independently and account links load the Korean song at ${width}px`, async ({ page }) => {
  await page.setViewportSize({ width, height: 950 })
  page.on('pageerror', e => console.log('Page error', e.message.slice(0,130)))
  const kr = { id: 75, name: 'Korean fixture', artist: 'Test', level: 8, bpm: 160, combo: 700, time: '2:00', file_order: 1, aliases: [], artist_aliases: [], user_level_votes: 0 }
  let release
  const pending = new Promise(resolve => { release = resolve })
  const requests = []
  await page.route('**/api/**', async route => {
    const path = new URL(route.request().url()).pathname
    if (!path.startsWith('/api/')) return route.continue()
    requests.push(path)
    let json = []
    if (path === '/api/pmang-songs') {
      await pending
      json = [{ ...kr, id: 9, level: 16, name: 'Pmang fixture', game_index: 1, matched_song_id: 75 }]
    } else if (path === '/api/auth/me') json = { user: { id: 2, nickname: 'Tester', onboarded: true } }
    else if (path.endsWith('/admin-status')) json = { is_admin: false }
    else if (path.endsWith('/flags')) json = { favorites: [], played: [], played_all: [] }
    else if (path === '/api/users/me/records') json = { records: [{ id: 11, song_id: 75, song_name: kr.name, artist: kr.artist, song_level: 8, created_at: '2025-01-01', score: 80, judgment_percent: 93 }] }
    else if (path === '/api/users/me/comments') json = { comments: [] }
    else if (path === '/api/songs') json = [kr]
    else if (path === '/api/songs/75') json = kr
    else if (path === '/api/meta') json = { total_count: 1, level_min: 1, level_max: 12, bpm_min: 60, bpm_max: 400, top_artists: [] }
    await route.fulfill({ json })
  })
  await page.goto('/music/pmang-songs' + (width === 390 ? '/' : ''))
  const account = page.getByRole('button', { name: '마이페이지', exact: true }).first()
  await expect(page.locator(width === 390 ? '.mob-top' : '.topbar').first()).toBeVisible()
  const watch = await watchLayout(page, width === 390 ? ['.mob-top'] : ['.topbar'])
  release()
  await expect(page.locator('[data-song-id="9"]:visible').first()).toBeVisible()
  await watch.expectStable()
  await watch.stop()
  await page.evaluate(() => { window.location.hash = '#pmang-song=9' })
  const close = page.locator('.m-close:visible, .mob-detail-back:visible').first()
  await expect(close).toBeVisible()
  await close.click()
  await expect(page.locator('[data-song-id="9"]:visible').first()).toBeVisible()
  expect(requests.filter(p => p === '/api/pmang-songs')).toHaveLength(1)
  expect(requests.filter(p => ['/api/songs', '/api/meta'].includes(p))).toEqual([])
  if (width === 390) await page.getByRole('button', { name: '전체 메뉴 열기', exact: true }).click()
  await account.click()
  await page.getByText('Korean fixture', { exact: true }).first().click()
  await expect(page).toHaveURL(/\/music\/#song=75$/)
  await expect(page.locator('.m-close:visible, .mob-detail.open:visible').first()).toBeVisible()
  await expect.poll(() => requests.includes('/api/songs/75')).toBe(true)
})
