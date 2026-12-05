import { expect, test } from '@playwright/test'

test.use({ extraHTTPHeaders: { 'X-R2Archive-Test': '1' } })

test('Encore links are hidden and old URLs show the closure', async ({ page }) => {
  test.skip(!process.env.LIVE_CHECK_ENCORE, 'Run with the Encore release verification')
  await page.goto('/')
  await expect(page.getByRole('link', { name: /의상 입어보기/ })).toBeVisible()
  await expect(page.locator('a[href="/shop/encore"]')).toHaveCount(0)

  await page.goto('/shop/encore')
  await expect(page.getByText('앙코르 상점 이벤트가 종료되었습니다.')).toBeVisible()
  await expect(page.locator('.encore-offer')).toHaveCount(0)
  await page.getByRole('link', { name: '일반 상점으로 이동' }).click()
  await expect(page.getByRole('heading', { name: '아이템 상점' })).toBeVisible()
  await expect(page.locator('a[href="/shop/encore"]')).toHaveCount(0)
  await expect(page.locator('.shop-card').first()).toBeVisible()
})
