import { expect, test } from '@playwright/test'
import { setup, shirt, version, root, hash, png } from './shopFixtures.js'
import { watchLayout } from './layout.js'
const id = '11111111-1111-4111-8111-111111111111'
const candidate = { ...shirt, thumbnail: `${root}/thumbnails/${hash}.webp` }
const correct = { ...candidate, id: '999', name: '후보 밖 정답 상의' }
const region = { bbox_xyxy: [100, 200, 900, 600], polygon_xy: [[100, 200], [900, 200], [900, 600], [100, 600]] }
const record = { id, user_id: 1, created_at: '2026-11-03T00:00:00Z', status: 'completed', sex: 'male', slot: 'top', catalog_revision: version, model: 'test-model', pipeline_version: 'v1', image_width: 300, image_height: 600, image_bytes: 1000, original_filename: 'sample.png', review_status: 'pending', review_version: 0, review_labels: {}, review_notes: '', likes: 0, dislikes: 1, image_url: `/api/shop/image-search/admin/history/${id}/image`, result: { groups: [{ slot: 'top', items: [candidate] }] }, votes: [{ slot: 'top', item_id: '200', value: -1 }], diagnostics: { localization: { top: region } }, actions: [], reviews: [] }
const listing = { items: [record], stats: { total: 1, pending: 1, approved: 0, examples: 0, image_bytes: 1000 }, has_more: false }
for (const loggedIn of [false, true]) test(`admin history is not requested by ${loggedIn ? 'members' : 'guests'}`, async ({ page }) => {
  const requests = await setup(page, { loggedIn, admin: false })
  await page.goto('/shop/admin')
  await expect(page.getByText('관리자만 이용할 수 있습니다.')).toBeVisible()
  await expect(page.getByRole('navigation', { name: '관리자 도구 메뉴' })).toHaveCount(0)
  expect(requests.filter(path => path.startsWith('/api/shop/image-search/admin'))).toEqual([])
})

test('admins reach statistics and repair management from admin tools on desktop and mobile', async ({ page }) => {
  if (page.viewportSize().width <= 800) await page.setViewportSize({ width: 390, height: 900 })
  await setup(page)
  await page.route('**/api/shop/image-search/admin/history?*', route => route.fulfill({ json: listing }))
  await page.route('**/api/admin/analytics/summary?*', route => route.fulfill({ json: {} }))
  await page.route('**/api/game-repair/status', route => route.fulfill({ json: { enabled: true, revision: 'initial' } }))
  await page.goto('/')
  const music = page.getByRole('navigation', { name: '음악 메뉴' })
  await music.getByRole('button', { name: '더보기' }).click()
  await expect(music.getByRole('link', { name: '미출시곡' })).toBeVisible()
  await expect(music.locator('a[href="/analytics"], a[href="/game-repair/admin"]')).toHaveCount(0)
  await page.keyboard.press('Escape')
  if (page.viewportSize().width <= 800) await page.getByRole('button', { name: '전체 메뉴 열기' }).click()
  await page.getByRole('link', { name: '관리자 도구', exact: true }).click()
  const tools = page.getByRole('navigation', { name: '관리자 도구 메뉴' })
  for (const [label, path, heading] of [
    ['접속 통계', '/analytics', '접속 통계'],
    ['게임 복구 관리', '/game-repair/admin', '복구 기능 관리'],
    ['이미지 검색 검수', '/shop/admin', '관리자 도구'],
  ]) {
    const link = tools.getByRole('link', { name: label })
    await link.click()
    await expect(page).toHaveURL(url => url.pathname === path)
    await expect(link).toHaveAttribute('aria-current', 'page')
    await expect(page.getByRole('heading', { name: heading, exact: true })).toBeVisible()
    await expect(music).toHaveCount(0)
  }
})

for (const width of [1440, 390]) test(`admin opens a failed all-part search with missing outline at ${width}px`, async ({ page }) => {
  await page.setViewportSize({ width, height: 1000 })
  await setup(page, { admin: true, items: [candidate] })
  const failed = {
    ...record,
    status: 'failed', slot: 'all', result: {}, votes: [], error: '부위를 인식하지 못했습니다.',
    diagnostics: { localization: { top: region, shoes: { bbox_xyxy: null, polygon_xy: null } } },
  }
  let releaseDetail
  await page.route('**/api/shop/image-search/admin/**', async route => {
    const path = new URL(route.request().url()).pathname
    if (path.endsWith('/image')) return route.fulfill({ body: png, contentType: 'image/png' })
    if (path.endsWith('/history')) return route.fulfill({ json: { ...listing, items: [failed] } })
    await new Promise(resolve => { releaseDetail = resolve })
    return route.fulfill({ json: failed })
  })
  await page.goto('/shop/admin')
  const row = page.getByRole('button', { name: /검색 실패/ })
  await expect(row).toBeVisible()
  const watch = await watchLayout(page, ['nav[aria-label="관리자 도구 메뉴"]', '.shop-admin-filters', '.shop-admin-list-status', '.shop-admin-layout', '.shop-admin-history-list', '.shop-admin-detail'])
  await row.click()
  await expect.poll(() => !!releaseDetail).toBe(true)
  await expect(page.getByText('검색 내용을 불러오는 중입니다.')).toBeVisible()
  await watch.expectStable()
  releaseDetail()
  await expect(page.getByRole('alert')).toHaveText(failed.error)
  await expect(page.getByRole('heading', { name: '검색 기록', exact: true })).toBeVisible()
  await expect(page.locator('.image-review-part').filter({ has: page.getByRole('heading', { name: '상의', exact: true }) }).locator('polygon')).toHaveAttribute('points', '100,200 900,200 900,600 100,600')
  await expect(page.locator('.image-review-part').filter({ has: page.getByRole('heading', { name: '스케이트', exact: true }) }).locator('polygon')).toHaveAttribute('points', '0,0 1000,0 1000,1000 0,1000')
  await watch.expectStable()
  await watch.stop()
})

for (const width of [1440, 390]) test(`admin correction outside shortlist, approval, exclusion and deletion at ${width}px`, async ({ page }) => {
  await page.setViewportSize({ width, height: 1000 })
  await setup(page, { admin: true, items: [candidate, correct] })
  let releaseList, releaseDetail, firstList = true, firstDetail = true, reviews = [], deleted = false
  await page.route('**/api/shop/image-search/admin/**', async route => {
    const path = new URL(route.request().url()).pathname
    if (path.endsWith('/image')) return route.fulfill({ body: png, contentType: 'image/png' })
    if (path.endsWith('/feedback')) return route.fulfill({ json: { items: [record] } })
    if (path.endsWith('/history')) {
      if (firstList) { firstList = false; await new Promise(resolve => { releaseList = resolve }) }
      return route.fulfill({ json: { ...listing, items: deleted ? [] : [record] } })
    }
    if (route.request().method() === 'PUT') {
      const body = route.request().postDataJSON(); reviews.push(body)
      return route.fulfill({ json: { status: body.decision, review_version: body.expected_version + 1, examples: body.decision === 'approved' ? 1 : 0, generation: reviews.length } })
    }
    if (route.request().method() === 'DELETE') { deleted = true; return route.fulfill({ json: { deleted: true } }) }
    if (firstDetail) { firstDetail = false; await new Promise(resolve => { releaseDetail = resolve }) }
    return route.fulfill({ json: record })
  })
  await page.goto('/shop/admin')
  await expect.poll(() => !!releaseList).toBe(true)
  const watch = await watchLayout(page, ['.shop-admin-filters', '.shop-admin-list-status', '.shop-admin-layout', '.shop-admin-history-list', '.shop-admin-detail'])
  await watch.expectStable(); releaseList()
  const row = page.locator('.shop-admin-history-row').first()
  await expect(row).toBeVisible(); await watch.expectStable()
  await row.click(); await expect.poll(() => !!releaseDetail).toBe(true); await watch.expectStable()
  releaseDetail(); await expect(page.getByRole('button', { name: '승인', exact: true })).toBeDisabled(); await watch.expectStable(); await watch.stop()
  await expect(page.getByText('사용자 싫어요', { exact: true })).toBeVisible()
  await page.getByRole('textbox', { name: '상의 정답 아이템 검색', exact: true }).fill(correct.name)
  await page.getByRole('button', { name: `${correct.name} · #${correct.id}`, exact: true }).click()
  await expect(page.getByRole('button', { name: '승인', exact: true })).toBeEnabled()
  await page.getByRole('button', { name: '승인', exact: true }).click()
  await expect(page.getByText('승인했습니다. 1개 부위가 검색 자료에 반영됐습니다.')).toBeVisible()
  expect(reviews[0]).toMatchObject({ decision: 'approved', expected_version: 0, labels: { top: { item_id: '999', region } } })
  await page.getByRole('button', { name: '학습 제외', exact: true }).click()
  await expect(page.getByText('검색 자료에서 제외했습니다.')).toBeVisible()
  expect(reviews[1]).toMatchObject({ decision: 'excluded', expected_version: 1 })
  page.once('dialog', dialog => dialog.accept())
  await page.getByRole('button', { name: '기록과 원본 삭제', exact: true }).click()
  await expect(page.getByText('표시할 검색 기록이 없습니다.')).toBeVisible()
})

for (const width of [1440, 390]) test(`admin receives saved feedback without losing edits at ${width}px`, async ({ page }) => {
  await page.setViewportSize({ width, height: 1000 })
  await setup(page, { admin: true, items: [candidate] })
  let feedbackCalls = 0, release, changed = false
  await page.route('**/api/shop/image-search/admin/**', async route => {
    const url = new URL(route.request().url()), path = url.pathname
    if (path.endsWith('/image')) return route.fulfill({ body: png, contentType: 'image/png' })
    if (path.endsWith('/feedback')) {
      feedbackCalls++; expect(url.searchParams.getAll('ids')).toEqual([id])
      if (changed) await new Promise(resolve => { release = resolve })
      return route.fulfill({ json: { items: [{ id, likes: changed ? 1 : 0, dislikes: changed ? 0 : 1, votes: [{ slot: 'top', item_id: candidate.id, value: changed ? 1 : -1 }], preview_votes: changed ? [{ item_ids: [candidate.id], value: -1, created_at: '2026-11-03T00:00:00Z', updated_at: '2026-11-03T00:01:00Z' }] : [] }] } })
    }
    return route.fulfill({ json: path.endsWith('/history') ? listing : record })
  })
  await page.goto('/shop/admin')
  const row = page.locator('.shop-admin-history-row').first()
  await row.click()
  await page.getByLabel('검수 메모', { exact: true }).fill('저장하지 않은 검수 메모')
  await page.locator('.image-review-candidates button').first().click()
  await expect(page.getByText('사용자 싫어요', { exact: true })).toBeVisible()
  changed = true
  const watch = await watchLayout(page, ['.shop-admin-filters', '.shop-admin-list-status', '.shop-admin-layout', '.shop-admin-detail-heading', '.shop-admin-review-actions', '.shop-admin-review-notes', '.image-review-candidates'])
  await page.evaluate(() => { const channel = new BroadcastChannel('r2-shop-image-feedback'); channel.postMessage('11111111-1111-4111-8111-111111111111'); channel.close() })
  await expect.poll(() => !!release).toBe(true)
  await watch.expectStable(); release()
  await expect(row).toContainText('좋아요 1 · 싫어요 0')
  await expect(page.getByText('사용자 좋아요', { exact: true })).toBeVisible()
  await expect(row).toContainText('미리보기 맞아요 0 · 아니에요 1')
  await expect(page.getByRole('region', { name: '미리보기 평가 기록' })).toContainText('아니에요')
  await expect(page.getByRole('region', { name: '미리보기 평가 기록' })).toContainText(candidate.name)
  await expect(page.getByLabel('검수 메모', { exact: true })).toHaveValue('저장하지 않은 검수 메모')
  await expect(page.getByRole('button', { name: '승인', exact: true })).toBeEnabled()
  await watch.expectStable(); await watch.stop()
  expect(feedbackCalls).toBeGreaterThan(0)
})
