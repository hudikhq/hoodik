import { test, expect } from '@playwright/test'

// The boot splash in index.html used to spin forever when the browser could
// not run the app (no WebAssembly, blocked storage) or when the bundle never
// arrived. These specs degrade the browser with init scripts, before any page
// script runs, and check that the page either works or says why it cannot.
// No account is needed: everything stops at the login page.

const registerStatus = /\/api\/auth\/register\/status$/

test.describe('Boot guard', () => {
  test.beforeEach(async ({ page }) => {
    await page.route(registerStatus, async (route) => {
      await route.fulfill({
        status: 200,
        contentType: 'application/json',
        body: JSON.stringify({ allow_register: true })
      })
    })
  })

  test('healthy boot reaches the login page without a failure panel', async ({ page }) => {
    await page.goto('/')
    await expect(page.locator('#email')).toBeVisible()
    await expect(page.locator('#boot')).toHaveCount(0)
    await expect(page.getByTestId('boot-failure')).toHaveCount(0)
  })

  test('missing WebAssembly shows the reason instead of spinning', async ({ page }) => {
    await page.addInitScript(() => {
      Object.defineProperty(window, 'WebAssembly', { value: undefined, configurable: true })
    })
    await page.goto('/')

    const panel = page.getByTestId('boot-failure')
    await expect(panel).toBeVisible()
    await expect(panel).toContainText('Hoodik could not start')
    await expect(panel).toContainText('WebAssembly is disabled or unavailable')
    await expect(panel.getByRole('button', { name: 'Reload' })).toBeVisible()
    await expect(panel.getByRole('button', { name: 'Copy details' })).toBeVisible()
    await expect(page.locator('#boot-spinner')).toHaveCount(0)
  })

  test('blocked localStorage and sessionStorage still reach the login page', async ({ page }) => {
    await page.addInitScript(() => {
      const blocked = () => {
        throw new DOMException('The operation is insecure.', 'SecurityError')
      }
      Object.defineProperty(window, 'localStorage', { get: blocked, configurable: true })
      Object.defineProperty(window, 'sessionStorage', { get: blocked, configurable: true })
    })
    await page.goto('/')

    await expect(page.locator('#email')).toBeVisible()
    await expect(page.locator('#boot')).toHaveCount(0)
    await expect(page.getByTestId('boot-failure')).toHaveCount(0)
  })

  test('null localStorage still reaches the login page', async ({ page }) => {
    await page.addInitScript(() => {
      Object.defineProperty(window, 'localStorage', { get: () => null, configurable: true })
    })
    await page.goto('/')

    await expect(page.locator('#email')).toBeVisible()
    await expect(page.getByTestId('boot-failure')).toHaveCount(0)
  })

  test('a bundle that never arrives trips the watchdog and lists the pending file', async ({
    page
  }) => {
    await page.addInitScript(() => {
      ;(window as unknown as { __BOOT_WATCHDOG_MS__: number }).__BOOT_WATCHDOG_MS__ = 1500
    })
    // Hold every boot asset open so the splash can never finish.
    await page.route(/\/assets\/main[^/]*\.js$/, () => {
      /* never fulfilled */
    })
    await page.goto('/', { waitUntil: 'commit' })

    const panel = page.getByTestId('boot-failure')
    await expect(panel).toBeVisible({ timeout: 10_000 })
    await expect(panel).toContainText('did not finish loading')
    await expect(panel).toContainText('Still waiting on /assets/main')
    await expect(panel.getByRole('button', { name: 'Reload' })).toBeVisible()
  })
})
