import { expect, test } from '@playwright/test'
import { setup, shirt, version } from './shopFixtures.js'
import { watchLayout } from './layout.js'

export const searchId = '11111111-1111-4111-8111-111111111111'
export async function imageBytes(page) {
  return page.evaluate(() => {
    const canvas = document.createElement('canvas'); canvas.width = 300; canvas.height = 600
    const context = canvas.getContext('2d'); context.fillStyle = 'pink'; context.fillRect(0, 0, 300, 600)
    return canvas.toDataURL('image/png').split(',')[1]
  })
}
async function upload(page, method = 'upload') {
  const encoded = await imageBytes(page)
  if (method === 'upload') await page.getByLabel('검색 이미지', { exact: true }).setInputFiles({ name: 'character.png', mimeType: 'image/png', buffer: Buffer.from(encoded, 'base64') })
  else if (method === 'paste') {
    await page.context().grantPermissions(['clipboard-read', 'clipboard-write'])
    await page.evaluate(async encoded => {
      delete navigator.clipboard
      const blob = new Blob([Uint8Array.from(atob(encoded), c => c.charCodeAt(0))], { type: 'image/png' })
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })])
    }, encoded)
    await page.keyboard.press('Control+V')
  } else {
    const data = await page.evaluateHandle(encoded => {
      const transfer = new DataTransfer()
      transfer.items.add(new File([Uint8Array.from(atob(encoded), c => c.charCodeAt(0))], 'desktop.png', { type: 'image/png' }))
      return transfer
    }, encoded)
    await page.locator('.shop-image-search-workspace').dispatchEvent('drop', { dataTransfer: data })
  }
  await expect(page.getByAltText('검색할 캐릭터 원본 이미지')).toBeVisible()
  await expect(page.getByText('검색에 사용할 부분을 지정해주세요', {exact:true})).toBeVisible()
  await page.getByRole('button', {name:'전체 이미지 사용',exact:true}).click()
}
const candidate = { ...shirt, version, name: '토끼 민트 상의(남)', is_unreleased: true }
const hair = { ...shirt, id: '220', name: '테스트 머리(남)', slot: 'hair', version }
const result = { search_id: searchId, items: [hair, candidate], version, groups: ['hair', 'top', 'bottom', 'shoes'].map(slot => ({ slot, items: slot === 'hair' ? [hair] : slot === 'top' ? [candidate] : [], exact_match_supported: true })) }

for (const width of [1440, 390]) {
  test(`guest IP exhaustion survives cookie deletion and private browsing without moving the catalog at ${width}px`, async ({ page, browser }) => {
    await page.setViewportSize({ width, height: 1000 })
    await setup(page, { loggedIn: false, admin: false })
    let release, used = 0
    const gate = new Promise(resolve => { release = resolve })
    await page.route('**/api/shop/image-search/access', async route => {
      await gate
      await route.fulfill({ json: { authenticated: false, limit: 5, used, remaining: 5-used } })
    })
    await page.goto('/shop?sex=male')
    const button = page.getByRole('button', { name: '이미지로 찾기', exact: true })
    await expect(button).toBeDisabled()
    await expect.poll(() => !!release).toBe(true)
    const layout = await watchLayout(page, ['.shop-search-tools', '.shop-grid'])
    release(); await expect(button).toBeEnabled(); await layout.expectStable(); await layout.stop()
    used = 5
    await page.evaluate(() => window.dispatchEvent(new Event('focus')))
    await expect(button).toBeDisabled()
    await page.locator('.shop-image-search-open-anchor').hover()
    await expect(page.getByRole('tooltip')).toContainText('비로그인 사용자는 이미지 검색이 5회로 제한됩니다')
    await page.context().clearCookies()
    await page.reload()
    await expect(button).toBeDisabled()
    await page.locator('.shop-image-search-open-anchor').hover()
    await expect(page.getByRole('tooltip')).toHaveText('비로그인 사용자는 이미지 검색이 5회로 제한됩니다')
    const privateContext = await browser.newContext({ viewport: { width, height: 1000 }, extraHTTPHeaders: { 'X-R2Archive-Test': '1' } })
    try {
      const privatePage = await privateContext.newPage()
      await setup(privatePage, { loggedIn: false, admin: false })
      await privatePage.route('**/api/shop/image-search/access', route => route.fulfill({json:{authenticated:false,limit:5,used,remaining:5-used}}))
      await privatePage.goto('/shop?sex=male')
      await expect(privatePage.getByRole('button', { name: '이미지로 찾기', exact: true })).toBeDisabled()
      await privatePage.locator('.shop-image-search-open-anchor').hover()
      await expect(privatePage.getByRole('tooltip')).toHaveText('비로그인 사용자는 이미지 검색이 5회로 제한됩니다')
    } finally { await privateContext.close() }
  })
  test(`guests can complete five searches, retry a failure and view the final result at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1000 })
    await setup(page, { loggedIn: false, admin: false, items: [candidate, hair] })
    let used = 0, calls = 0
    await page.route('**/api/shop/image-search/access', route => route.fulfill({json:{authenticated:false,limit:5,used,remaining:5-used}}))
    await page.route('**/api/shop/image-search', route => {
      calls++
      if (calls === 1) return route.fulfill({status:503,json:{detail:'잠시 후 다시 시도해주세요.'}})
      used++
      return route.fulfill({json:{...result,guest_usage:{authenticated:false,limit:5,used,remaining:5-used}}})
    })
    await page.goto('/shop?sex=male')
    await page.getByRole('button', {name:'이미지로 찾기',exact:true}).click()
    const modal=page.getByRole('dialog',{name:'이미지로 아이템 찾기'})
    for(let index=0;index<5;index++) {
      await modal.getByLabel('검색할 캐릭터 성별',{exact:true}).selectOption('male')
      await upload(page)
      await modal.getByRole('button',{name:'비슷한 아이템 찾기',exact:true}).click()
      if(index===0) {
        await expect(modal.getByRole('alert')).toContainText('잠시 후 다시 시도해주세요.')
        await expect(modal.getByRole('button',{name:'비슷한 아이템 찾기',exact:true})).toBeEnabled()
        await modal.getByRole('button',{name:'비슷한 아이템 찾기',exact:true}).click()
      }
      await expect(modal.getByRole('button',{name:`${candidate.name} 선택`,exact:true})).toBeVisible()
      const restart=modal.getByRole('button',{name:'다시 찾기',exact:true})
      if(index<4) { await expect(restart).toBeEnabled(); await restart.click() }
      else {
        await expect(restart).toBeDisabled()
        await restart.locator('..').hover()
        await expect(page.getByRole('tooltip')).toHaveText('비로그인 사용자는 이미지 검색이 5회로 제한됩니다')
        await modal.getByRole('button',{name:`${candidate.name} 선택`,exact:true}).click()
        await expect(modal.getByRole('button',{name:'선택한 의상 미리보기',exact:true})).toBeEnabled()
        await expect(modal.getByRole('button',{name:'선택한 의상 즐겨찾기',exact:true})).toBeDisabled()
      }
    }
    expect(calls).toBe(6)
    await modal.getByRole('button',{name:'이미지 검색 닫기',exact:true}).click()
    await expect(page.getByRole('button',{name:'이미지로 찾기',exact:true})).toBeDisabled()
  })
  test(`empty results preserve the final guest search and partial results consume it at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1000 })
    await setup(page, { loggedIn: false, admin: false, items: [candidate] })
    let used = 4, calls = 0, release
    await page.route('**/api/shop/image-search/access', route => route.fulfill({json:{authenticated:false,limit:5,used,remaining:5-used}}))
    await page.route('**/api/shop/image-search', async route => {
      calls++
      if (calls === 1) await new Promise(resolve => { release = resolve })
      else used++
      await route.fulfill({json:{...result,items:calls===1?[]:[candidate],groups:result.groups.map(group=>({...group,items:calls===1?[]:group.slot==='top'?[candidate]:[]})),guest_usage:{authenticated:false,limit:5,used,remaining:5-used}}})
    })
    await page.goto('/shop?sex=male')
    await page.getByRole('button',{name:'이미지로 찾기',exact:true}).click()
    const modal=page.getByRole('dialog',{name:'이미지로 아이템 찾기'})
    await modal.getByLabel('검색할 캐릭터 성별',{exact:true}).selectOption('male')
    await upload(page)
    const submit=modal.getByRole('button',{name:'비슷한 아이템 찾기',exact:true})
    await submit.scrollIntoViewIfNeeded()
    const watch=await watchLayout(page,['.shop-image-search-workspace','.shop-image-search-controls','.shop-image-search-submit','.shop-image-search-status','.shop-image-search-actions'])
    await submit.click(); await expect.poll(()=>!!release).toBe(true); await watch.expectStable(); await watch.stop()
    release()
    await expect(modal.getByText('일치하는 후보를 찾지 못했습니다.',{exact:true})).toHaveCount(4)
    const restart=modal.getByRole('button',{name:'다시 찾기',exact:true})
    await expect(restart).toBeEnabled(); await restart.click()
    await modal.getByLabel('검색할 캐릭터 성별',{exact:true}).selectOption('male')
    await upload(page)
    await submit.click()
    await expect(modal.getByRole('button',{name:`${candidate.name} 선택`,exact:true})).toBeVisible()
    await expect(restart).toBeDisabled()
    await restart.locator('..').hover()
    await expect(page.getByRole('tooltip')).toHaveText('비로그인 사용자는 이미지 검색이 5회로 제한됩니다')
    expect(calls).toBe(2)
  })
  test(`member search preserves layout through failure and retry at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1000 })
    await setup(page, { admin: false, items: [candidate, hair] })
    let release, calls = 0
    await page.route('**/api/shop/image-search', async route => {
      calls++
      const body = route.request().postDataBuffer().toString('latin1')
      for (const value of ['name="image"', '\r\nterra\r\n', '\r\nmale\r\n', 'name="include_unreleased"\r\n\r\ntrue']) expect(body).toContain(value)
      await new Promise(resolve => { release = resolve })
      return calls === 1 ? route.fulfill({ status: 429, json: { detail: '검색 요청이 많습니다' } }) : route.fulfill({ json: result })
    })
    await page.goto('/shop?sex=male')
    await page.getByRole('button', { name: '이미지로 찾기', exact: true }).click()
    const modal = page.getByRole('dialog', { name: '이미지로 아이템 찾기' })
    await expect(modal.getByText('검색 전 캐릭터 성별을 먼저 선택해주세요.', {exact:true})).toBeVisible()
    await expect(modal.locator('.shop-image-search-sex')).toHaveClass(/is-required/)
    await upload(page, 'paste')
    const search = modal.getByRole('button', { name: '비슷한 아이템 찾기', exact: true })
    await expect(search).toBeDisabled()
    await modal.locator('.shop-image-search-submit-anchor').hover()
    await expect(page.getByRole('tooltip')).toHaveText('캐릭터 성별을 먼저 선택해주세요.')
    await expect(search).not.toHaveAttribute('title', /.+/)
    await page.mouse.move(1,1)
    await expect(page.getByRole('tooltip')).toHaveCount(0)
    await modal.getByLabel('검색할 캐릭터 성별', { exact: true }).scrollIntoViewIfNeeded()
    const genderWatch = await watchLayout(page, ['.shop-image-search-sex-notice', '.shop-image-search-controls', '.shop-image-search-workspace', '.shop-image-search-submit'])
    await modal.getByLabel('검색할 캐릭터 성별', { exact: true }).selectOption('male')
    await expect(modal.locator('.shop-image-search-sex')).not.toHaveClass(/is-required/)
    await expect(modal.locator('.shop-image-search-sex-notice')).toHaveText('선택 완료남성 캐릭터를 선택했습니다.')
    await expect(modal.locator('.shop-image-search-submit-anchor')).not.toHaveAttribute('data-tooltip', /.+/)
    await expect(search).toBeEnabled()
    await genderWatch.expectStable(); await genderWatch.stop()
    await expect(modal.getByLabel('미출시 아이템 포함')).toHaveCount(0)
    await search.scrollIntoViewIfNeeded()
    const watch = await watchLayout(page, ['.shop-image-search-workspace', '.shop-image-search-controls', '.shop-image-search-submit', '.shop-image-search-status', '.shop-image-search-actions'])
    await search.click(); await expect.poll(() => calls).toBe(1); await watch.expectStable()
    release(); await expect(modal.getByRole('alert')).toContainText('검색 요청이 많습니다'); await watch.expectStable()
    await search.click(); await expect.poll(() => calls).toBe(2); await watch.expectStable()
    await watch.stop(); release(); await expect(modal.getByRole('button', { name: '다시 찾기', exact: true })).toBeVisible()
    await expect(modal.getByRole('heading', { level: 3 })).toHaveCount(4)
    await expect(modal.getByText('AI 검색 결과는 정확하지 않을 수 있습니다.', { exact: false })).toBeVisible()
    await expect(modal.getByRole('button', { name: '선택한 의상 미리보기', exact: true })).toBeDisabled()
    await modal.getByRole('button', { name: `${candidate.name} 선택`, exact: true }).click()
    await expect(modal).toBeVisible()
    await expect(modal.getByRole('button', { name: '선택한 의상 미리보기', exact: true })).toBeEnabled()
    await modal.getByRole('button', { name: `${candidate.name} 선택`, exact: true }).click()
    await expect(modal.getByRole('button', { name: '선택한 의상 즐겨찾기', exact: true })).toBeDisabled()
    await modal.getByRole('button', { name: '다시 찾기', exact: true }).click()
    await expect(modal.getByAltText('검색할 캐릭터 원본 이미지')).toHaveCount(0)
    await expect(modal.getByLabel('검색할 캐릭터 성별', { exact: true })).toHaveValue('')
    await expect(modal.getByText('검색할 이미지를 끌어오세요. Ctrl + V로 붙여넣을 수도 있습니다.')).toBeVisible()
  })
  test(`drop upload, optional votes, favorites and stacked preview persist at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 1000 })
    const requests = await setup(page, { admin: false, items: [candidate, hair] })
    await page.route('**/api/shop/image-search', route => route.fulfill({ json: result }))
    let voting = 0, releaseVote
    await page.route(`**/image-search/history/${searchId}/votes`, async route => {
      voting++
      if (voting <= 2) await new Promise(resolve => { releaseVote = resolve })
      return route.fulfill(voting === 1 ? { status: 503, json: { detail: '평가 저장 실패' } } : { json: route.request().postDataJSON() })
    })
    await page.goto('/shop?sex=male')
    await page.getByRole('button', { name: '이미지로 찾기', exact: true }).click()
    const modal = page.getByRole('dialog', { name: '이미지로 아이템 찾기' })
    await upload(page, 'drop'); await modal.getByLabel('검색할 캐릭터 성별', { exact: true }).selectOption('male')
    await modal.getByRole('button', { name: '비슷한 아이템 찾기', exact: true }).click()
    const like = modal.getByRole('button', { name: `${candidate.name} 좋아요`, exact: true })
    await like.scrollIntoViewIfNeeded()
    const voteWatch = await watchLayout(page, ['.shop-image-search-candidate', '.shop-image-search-votes', '.shop-image-search-vote-status'])
    const saved = modal.getByRole('status', { name: `${candidate.name} 평가 저장 상태`, exact: true })
    await like.click(); await expect.poll(() => voting).toBe(1)
    await expect(like).toBeDisabled(); await expect(saved).toHaveText('저장 중…'); await voteWatch.expectStable()
    releaseVote(); await expect(modal.getByRole('alert')).toContainText('평가 저장 실패'); await expect(like).toHaveAttribute('aria-pressed', 'false'); await expect(saved).toHaveText('저장 실패'); await voteWatch.expectStable()
    await like.click(); await expect.poll(() => voting).toBe(2)
    await expect(saved).toHaveText('저장 중…'); await voteWatch.expectStable()
    releaseVote(); await expect(like).toHaveAttribute('aria-pressed', 'true'); await expect(like).toBeEnabled(); await expect(saved).toHaveText('평가 저장됨'); await voteWatch.expectStable(); await voteWatch.stop()
    await modal.getByRole('button', { name: `${candidate.name} 싫어요`, exact: true }).click()
    await expect(like).toHaveAttribute('aria-pressed', 'false')
    for (const item of [hair, candidate]) await modal.getByRole('button', { name: `${item.name} 선택`, exact: true }).click()
    await modal.getByRole('button', { name: '선택한 의상 즐겨찾기', exact: true }).click()
    await expect(modal.getByText('선택한 의상을 즐겨찾기에 등록했습니다.')).toBeVisible()
    await modal.getByRole('button', { name: '선택한 의상 즐겨찾기', exact: true }).click()
    await expect(modal.getByRole('button', { name: '선택한 의상 즐겨찾기', exact: true })).toBeEnabled()
    expect(requests.filter(path => path === '/api/shop/favorites/200')).toHaveLength(1)
    expect(requests.filter(path => path === '/api/shop/favorites/220')).toHaveLength(1)
    await modal.getByRole('button', { name: '선택한 의상 미리보기', exact: true }).click()
    await expect(modal).toBeVisible()
    const restore = page.getByRole('button', { name: /이미지 검색 다시 열기/ })
    await expect(restore).toHaveCount(0)
    await expect(page.getByRole('dialog', { name: '의상 미리보기', exact: true })).toBeVisible()
    await expect(page.locator('.shop-image-preview-items').getByText(candidate.name, { exact: true })).toHaveCount(1)
    await page.getByRole('button', { name: '의상 미리보기 닫기', exact: true }).click()
    for (const item of [hair, candidate]) await expect(modal.getByRole('button', { name: `${item.name} 선택`, exact: true })).toHaveAttribute('aria-pressed', 'true')
    await expect(modal.getByRole('button', { name: `${candidate.name} 싫어요`, exact: true })).toHaveAttribute('aria-pressed', 'true')
    await modal.getByRole('button', { name: '이미지 검색 닫기', exact: true }).click()
    await expect(restore).toHaveCount(0)
  })
}
for (const width of [1440, 390]) test(`all image results use one dialog scroll and restore its position at ${width}px`, async ({ page }, testInfo) => {
  await page.setViewportSize({ width, height: 1000 })
  const groups = ['hair', 'top', 'bottom', 'shoes'].map((slot, group) => ({ slot, items: Array.from({ length: 4 }, (_, index) => ({ ...shirt, version, id: String(1000 + group * 10 + index), slot, name: `${slot} 검색 후보 ${index + 1}` })) }))
  const items = groups.flatMap(group => group.items)
  await setup(page, { admin: false, items })
  let release
  await page.route('**/api/shop/image-search', async route => {
    await new Promise(resolve => { release = resolve })
    return route.fulfill({ json: { search_id: searchId, version, groups, items } })
  })
  await page.goto('/shop?sex=male')
  const pageScroll = await page.evaluate(() => window.scrollY)
  await page.getByRole('button', { name: '이미지로 찾기', exact: true }).click()
  const modal = page.getByRole('dialog', { name: '이미지로 아이템 찾기' }), results = modal.locator('.shop-image-search-results')
  await upload(page); await modal.getByLabel('검색할 캐릭터 성별', { exact: true }).selectOption('male')
  const search = modal.getByRole('button', { name: '비슷한 아이템 찾기', exact: true })
  await search.scrollIntoViewIfNeeded()
  const disclosure = modal.locator('.shop-image-search-privacy')
  await expect(disclosure).toContainText('OpenAI')
  await expect(disclosure).toContainText('R2Archive')
  const noticeBox = await disclosure.boundingBox()
  expect(noticeBox.y + noticeBox.height).toBeLessThanOrEqual((await modal.locator('.shop-image-search-controls').boundingBox()).y + .5)
  const anchor = await results.boundingBox()
  const watch = await watchLayout(page, ['.shop-image-search-dialog', '.shop-image-search-controls', '.shop-image-search-workspace', '.shop-image-search-submit', '.shop-image-search-status', '.shop-image-search-actions'])
  await search.click(); await expect.poll(() => !!release).toBe(true); await watch.expectStable()
  await watch.stop(); release(); await expect(modal.locator('.shop-image-search-candidate')).toHaveCount(16)
  const expanded = await results.boundingBox()
  for (const key of ['x', 'width']) expect(Math.abs(expanded[key] - anchor[key])).toBeLessThanOrEqual(.5)
  expect(expanded.y).toBeLessThan(anchor.y)
  const spacing = await modal.evaluate(node => {
    const box = selector => node.querySelector(selector).getBoundingClientRect()
    return { imageGap: box('.shop-image-search-submit button').top - box('.shop-image-search-workspace').bottom,
      actionGap: box('.shop-image-search-actions').top - box('.shop-image-search-status > span').bottom }
  })
  expect(spacing.imageGap).toBeGreaterThanOrEqual(0); expect(spacing.imageGap).toBeLessThanOrEqual(16)
  expect(spacing.actionGap).toBeGreaterThanOrEqual(0); expect(spacing.actionGap).toBeLessThanOrEqual(20)
  const resultWatch = await watchLayout(page, ['.shop-image-search-dialog', '.shop-image-search-submit', '.shop-image-search-status', '.shop-image-search-actions'])
  await resultWatch.expectStable(); await resultWatch.stop()
  expect(expanded.height).toBeGreaterThan(800)
  await expect(results).toHaveCSS('overflow-y', 'visible')
  await expect(modal.locator('.shop-image-search-status')).toHaveCSS('overflow-y', 'visible')
  const first = modal.getByRole('button', { name: `${items[0].name} 선택`, exact: true })
  await first.scrollIntoViewIfNeeded(); await first.hover()
  const beforeWheel = await modal.evaluate(node => node.scrollTop)
  await page.mouse.wheel(0, 500)
  await expect.poll(() => modal.evaluate(node => node.scrollTop)).toBeGreaterThan(beforeWheel + 100)
  expect(await results.evaluate(node => node.scrollTop)).toBe(0)
  const last = modal.getByRole('button', { name: `${items.at(-1).name} 선택`, exact: true })
  await last.scrollIntoViewIfNeeded(); await last.click()
  const lastBounds = await last.boundingBox(), modalBounds = await modal.boundingBox()
  expect(lastBounds.y + lastBounds.height).toBeLessThanOrEqual(modalBounds.y + modalBounds.height)
  const owners = await modal.evaluate(node => [node, ...node.querySelectorAll('*')].filter(element => /^(auto|scroll)$/.test(getComputedStyle(element).overflowY) && element.scrollHeight > element.clientHeight + 1).map(element => element.className))
  expect(owners).toEqual(['shop-image-search-dialog'])
  await page.screenshot({ path: testInfo.outputPath('single-scroll-bottom.png') })
  const savedScroll = await modal.evaluate(node => node.scrollTop)
  await modal.getByRole('button', { name: '이미지 검색 최소화', exact: true }).click()
  await page.getByRole('button', { name: /이미지 검색 다시 열기/ }).click()
  await expect(last).toHaveAttribute('aria-pressed', 'true')
  expect(Math.abs(await modal.evaluate(node => node.scrollTop) - savedScroll)).toBeLessThanOrEqual(1)
  expect(await page.evaluate(() => window.scrollY)).toBe(pageScroll)
  await modal.getByRole('button', { name: '이미지 검색 닫기', exact: true }).click()
  expect(await page.evaluate(() => document.body.style.overflow)).not.toBe('hidden')
})

test('search continues while minimized and restores completed results', async ({ page }) => {
  await setup(page, { admin: false })
  let release
  await page.route('**/api/shop/image-search', async route => { await new Promise(resolve => { release = resolve }); return route.fulfill({ json: result }) })
  await page.goto('/shop?sex=male'); await page.getByRole('button', { name: '이미지로 찾기', exact: true }).click()
  await upload(page); await page.getByLabel('검색할 캐릭터 성별', { exact: true }).selectOption('male')
  await page.getByRole('button', { name: '비슷한 아이템 찾기', exact: true }).click(); await expect.poll(() => !!release).toBe(true)
  await page.getByRole('button', { name: '이미지 검색 최소화', exact: true }).click()
  await expect(page.getByRole('button', { name: /이미지 검색 다시 열기.*검색 중/ })).toBeVisible()
  release(); await page.getByRole('button', { name: /이미지 검색 다시 열기.*결과 보기/ }).click()
  await expect(page.getByRole('button', { name: `${candidate.name} 선택`, exact: true })).toBeVisible()
})
