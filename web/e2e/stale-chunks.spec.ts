import { test, expect, type Page } from '@playwright/test'
import { createUser, loginAsUser, logout, randomEmail, randomPassword } from './helpers/auth'

/**
 * A tab that loaded build A keeps requesting build A's hashed chunks after
 * build B replaces them. The server answers 404 with an empty body. The app
 * should reload once onto the link the user clicked, and if that chunk is
 * still missing it should stop and show an error.
 *
 * Chromium only: CI installs Chromium and the Playwright config has no
 * Firefox project. The two-build reproduction covered Firefox separately.
 */

const LOAD_KEY = 'e2e-doc-loads'

async function signedIn(page: Page) {
  const email = randomEmail()
  const password = randomPassword()
  await createUser(page, email, password)
  await logout(page)
  await loginAsUser(page, email, password, { remember: true })
}

function trackScripts(page: Page) {
  const loaded = new Set<string>()
  page.on('response', (response) => {
    const url = new URL(response.url())
    if (response.ok() && /\/assets\/.+\.js$/.test(url.pathname)) loaded.add(url.pathname)
  })
  return loaded
}

async function failUnseenScripts(page: Page, loaded: Set<string>, persistent: boolean) {
  let armed = true
  await page.route(/\/assets\/.+\.js$/, async (route) => {
    const path = new URL(route.request().url()).pathname
    if (!armed || loaded.has(path)) {
      await route.continue()
      return
    }
    if (!persistent) armed = false
    await route.fulfill({
      status: 404,
      body: '',
      headers: { 'content-type': '' }
    })
  })
}

async function armLoadCounter(page: Page) {
  await page.evaluate((key) => sessionStorage.setItem(key, '0'), LOAD_KEY)
  await page.addInitScript((key) => {
    const next = Number(sessionStorage.getItem(key) || '0') + 1
    sessionStorage.setItem(key, String(next))
  }, LOAD_KEY)
}

async function loadCount(page: Page) {
  return page.evaluate((key) => sessionStorage.getItem(key), LOAD_KEY)
}

test.describe('stale chunks after a deploy', () => {
  test('reloads once and lands on the clicked route', async ({ page }) => {
    const loaded = trackScripts(page)
    await signedIn(page)
    await armLoadCounter(page)
    await failUnseenScripts(page, loaded, false)

    await page.locator('aside').getByText('Notes', { exact: true }).first().click({ noWaitAfter: true })
    await page.waitForURL('**/notes')
    await expect(page.getByRole('heading', { name: 'Notes' })).toBeVisible()
    expect(await loadCount(page)).toBe('1')
  })

  test('does not reload in a loop when the chunk stays missing', async ({ page }) => {
    const loaded = trackScripts(page)
    await signedIn(page)
    await armLoadCounter(page)
    await failUnseenScripts(page, loaded, true)

    await page.locator('aside').getByText('Notes', { exact: true }).first().click({ noWaitAfter: true })
    await page.waitForURL('**/notes')
    const toast = page.locator('.vue-notification').filter({
      hasText: 'A new version of Hoodik is available but could not be loaded'
    })
    await expect(toast).toBeVisible()
    await expect(page.locator('.vue-notification').filter({ hasText: 'Request failed' })).toHaveCount(0)
    await expect(page.getByTestId('stale-chunk-reload')).toBeVisible()

    await page.waitForTimeout(1500)
    expect(await loadCount(page)).toBe('1')
    await expect(page).toHaveURL(/\/notes$/)
  })
})
