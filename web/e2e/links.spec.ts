import { test, expect, type APIRequestContext, type APIResponse, type Browser, type Page } from '@playwright/test'
import { randomEmail, randomPassword, createUser, loginAsUser, logout } from './helpers/auth'
import path from 'path'
import fs from 'fs'
import os from 'os'

// The first account `seed_legacy` inserts is the instance admin. Logging in
// through the password API does not run the browser migration, so the
// account migration.spec.ts drives is still legacy afterwards.
const ADMIN_EMAIL = 'legacy-migrate@e2e.test'
const ADMIN_PASSWORD = 'legacy-password-1234'

function sessionCookie(response: APIResponse): string {
  return response
    .headersArray()
    .filter((header) => header.name.toLowerCase() === 'set-cookie')
    .map((header) => header.value.split(';')[0].trim())
    .filter(Boolean)
    .join('; ')
}

async function openAdmin(request: APIRequestContext) {
  const login = await request.post('/api/auth/login', {
    data: { email: ADMIN_EMAIL, password: ADMIN_PASSWORD }
  })
  const loginDetail = login.ok() ? '' : await login.text()
  expect(login.status(), loginDetail).toBe(200)
  const cookie = sessionCookie(login)
  expect(cookie, 'admin login did not set a session cookie').not.toBe('')

  const got = await request.get('/api/admin/settings', { headers: { cookie } })
  const gotDetail = got.ok() ? '' : await got.text()
  expect(got.status(), gotDetail).toBe(200)
  const settings = await got.json()

  return {
    original: (settings.sharing?.link_cipher as string | undefined) ?? 'ascon128a',
    async setLinkCipher(cipher: string) {
      settings.sharing.link_cipher = cipher
      const put = await request.put('/api/admin/settings', {
        headers: { cookie },
        data: settings
      })
      const detail = put.ok() ? '' : await put.text()
      expect(put.status(), detail).toBe(200)
    }
  }
}

async function serverIsDirect(request: APIRequestContext): Promise<boolean> {
  const response = await request.get('/api/capabilities')
  expect(response.status()).toBe(200)
  const body = await response.json()
  if (process.env.E2E_REQUIRE_DIRECT === 'true') {
    expect(
      body.direct_transfer,
      'E2E_REQUIRE_DIRECT is set but the server does not advertise direct transfer'
    ).toBe(true)
    return true
  }
  return body.direct_transfer === true
}

async function createPublicLink(page: Page, filename: string): Promise<{ url: string; cipher: string }> {
  // Every row keeps a sharing button in a hidden menu. A page-wide
  // `[name="sharing"]` matches the other row and waits forever.
  const row = page.getByTestId(`file-row-${filename}`)
  await row.locator('[name="actions-dropdown"]').click()
  await row.locator('[name="sharing"]').click()
  await page.getByTestId('sharing-modal-tab-link').click()

  const posted = page.waitForRequest(
    (r) => r.method() === 'POST' && new URL(r.url()).pathname === '/api/links'
  )
  await page.getByTestId('sharing-link-create').click()
  const cipher = ((await posted).postDataJSON() as { cipher?: string }).cipher ?? ''

  const linkField = page.locator('input[name="link"]')
  await expect(linkField).toHaveValue(/.+/, { timeout: 15_000 })
  const url = await linkField.inputValue()
  await page.getByTestId('sharing-modal-close').click()
  return { url, cipher }
}

async function guestDownload(
  browser: Browser,
  linkUrl: string,
  expected: Buffer,
  direct: boolean
) {
  const anonContext = await browser.newContext()
  const anonPage = await anonContext.newPage()
  const requested: { method: string; url: string }[] = []
  anonPage.on('request', (r) => requested.push({ method: r.method(), url: r.url() }))

  try {
    await anonPage.goto(linkUrl)
    await expect(anonPage.locator('[name="preview-download"]').first()).toBeVisible({
      timeout: 60_000
    })
    const [download] = await Promise.all([
      anonPage.waitForEvent('download'),
      anonPage.locator('[name="preview-download"]').first().click()
    ])
    const bytes = fs.readFileSync(await download.path())
    expect(bytes.equals(expected)).toBe(true)

    if (!direct) return

    expect(
      requested.filter(
        (r) => r.method === 'POST' && /\/api\/links\/[0-9a-f-]{36}\/chunk-urls/.test(r.url)
      ).length,
      'the guest should have asked for chunk URLs'
    ).toBeGreaterThan(0)
    expect(
      requested.filter((r) => r.url.includes(':9000/')).length,
      'chunks should have been fetched from the bucket'
    ).toBeGreaterThan(0)
    expect(
      requested.filter((r) => /\/api\/links\/[0-9a-f-]{36}\?.*chunk=/.test(r.url)),
      'no link chunk should have been relayed through the server'
    ).toEqual([])
  } finally {
    await anonContext.close()
  }
}

const imageFixture = path.join(__dirname, 'fixtures', 'test-image.png')

async function setup(page: Parameters<typeof createUser>[0]) {
  const email = randomEmail()
  const password = randomPassword()
  await createUser(page, email, password)
}

test.describe('Public links', () => {
  test('can create a public link for a file and view it without authentication', async ({ page, browser }) => {
    await setup(page)

    // Upload a file
    await page.setInputFiles('[name="upload-file-input"]', imageFixture)
    await page.getByTestId('upload-active').waitFor({ state: 'hidden', timeout: 30_000 })
    await expect(page.getByTestId('file-row-test-image.png')).toBeVisible()

    // Open actions dropdown and click "Sharing", then switch to the
    // Link tab inside the unified modal.
    await page.getByTestId('file-row-test-image.png').locator('[name="actions-dropdown"]').click()
    await page.locator('[name="sharing"]').first().click()
    await page.getByTestId('sharing-modal-tab-link').click()

    // Create the link
    await page.getByTestId('sharing-link-create').click()

    // Read the generated link URL
    const linkUrl = await page.locator('input[name="link"]').inputValue()
    expect(linkUrl).toBeTruthy()

    // Open the link in a fresh browser context (unauthenticated)
    const anonContext = await browser.newContext()
    const anonPage = await anonContext.newPage()
    await anonPage.goto(linkUrl)

    // The linked file's image should be visible without logging in
    await expect(anonPage.locator('img[name="original"]')).toBeVisible({ timeout: 30_000 })
    await expect(anonPage.locator('img[name="original"]')).toHaveAttribute('alt', 'test-image.png')

    await anonContext.close()
  })
})

test.describe('Public link download is zero-knowledge', () => {
  test('a multi-chunk download streams ciphertext and never carries the link key', async ({
    page,
    browser
  }) => {
    const email = randomEmail()
    const password = randomPassword()
    await createUser(page, email, password)

    // Larger than one 4 MB chunk so the chunked download path runs — every
    // other web e2e uses a single-chunk file. The marker fill lets us prove the
    // streamed bytes are ciphertext and not the plaintext we uploaded.
    const marker = Buffer.from('HOODIK-PLAINTEXT-MARKER')
    const bigFile = path.join(os.tmpdir(), `hoodik-e2e-${Date.now()}.bin`)
    fs.writeFileSync(bigFile, Buffer.alloc(5 * 1024 * 1024, marker))

    try {
      const filename = path.basename(bigFile)
      await page.setInputFiles('[name="upload-file-input"]', bigFile)
      await page.getByTestId('upload-active').waitFor({ state: 'hidden', timeout: 60_000 })
      await expect(page.getByTestId(`file-row-${filename}`)).toBeVisible()

      await page.getByTestId(`file-row-${filename}`).locator('[name="actions-dropdown"]').click()
      await page.locator('[name="sharing"]').first().click()
      await page.getByTestId('sharing-modal-tab-link').click()
      await page.getByTestId('sharing-link-create').click()

      const linkUrl = await page.locator('input[name="link"]').inputValue()
      const linkKeyHex = new URL(linkUrl).hash.replace('#', '')
      expect(linkKeyHex).toBeTruthy()

      const anonContext = await browser.newContext()
      const anonPage = await anonContext.newPage()

      // The invariant is transport-independent — whoever serves the bytes
      // serves ciphertext and never sees the link key — so capture both
      // shapes: relayed chunks (`/api/links/{id}?chunk=`) and direct bucket
      // reads. Which one carries the download depends on the deployment
      // under test.
      const chunks: { url: string; postData: string | null; body: Promise<Buffer> }[] = []
      anonPage.on('response', (resp) => {
        const url = resp.url()
        if (/\/api\/links\/[0-9a-f-]+\?chunk=/i.test(url) || url.includes(':9000/')) {
          chunks.push({ url, postData: resp.request().postData(), body: resp.body() })
        }
      })

      await anonPage.goto(linkUrl)
      await expect(anonPage.locator('[name="preview-download"]')).toBeVisible({ timeout: 30_000 })
      await Promise.all([
        anonPage.waitForEvent('download'),
        anonPage.locator('[name="preview-download"]').click()
      ])
      await Promise.all(chunks.map((c) => c.body))

      // More than one chunk was fetched, no request leaked the link key, and
      // a relayed request carried nothing but the chunk index.
      expect(chunks.length).toBeGreaterThan(1)
      for (const chunk of chunks) {
        if (!chunk.url.includes(':9000/')) {
          expect([...new URL(chunk.url).searchParams.keys()]).toEqual(['chunk'])
        }
        expect(chunk.url).not.toContain(linkKeyHex)
        expect(chunk.postData ?? '').not.toContain(linkKeyHex)
        // Stored ciphertext either way; the plaintext marker must be absent.
        expect((await chunk.body).includes(marker)).toBe(false)
      }

      await anonContext.close()
    } finally {
      fs.rmSync(bigFile, { force: true })
    }
  })
})

test.describe('Link cipher from the admin setting', () => {
  test('a guest downloads an Ascon-128a link and an AEGIS-256 link', async ({
    page,
    browser,
    request
  }) => {
    test.setTimeout(180_000)

    const direct = await serverIsDirect(request)
    const admin = await openAdmin(request)
    const bigFile = path.join(os.tmpdir(), `hoodik-e2e-link-cipher-${Date.now()}.bin`)
    const bigBytes = Buffer.alloc(5 * 1024 * 1024, Buffer.from('HOODIK-LINK-CIPHER'))
    fs.writeFileSync(bigFile, bigBytes)

    try {
      if (admin.original !== 'ascon128a') {
        await admin.setLinkCipher('ascon128a')
      }

      const email = randomEmail()
      const password = randomPassword()
      await createUser(page, email, password)

      await page.setInputFiles('[name="upload-file-input"]', imageFixture)
      await page.getByTestId('upload-active').waitFor({ state: 'hidden', timeout: 60_000 })
      const ascon = await createPublicLink(page, 'test-image.png')
      expect(ascon.cipher).toBe('ascon128a')
      expect(new URL(ascon.url).hash.replace(/^#/, '')).toMatch(/^[0-9a-fA-F]{64}$/)
      await guestDownload(browser, ascon.url, fs.readFileSync(imageFixture), direct)

      await admin.setLinkCipher('aegis256')
      const advertised = await request.get('/api/capabilities')
      expect((await advertised.json()).link_cipher).toBe('aegis256')

      // The open page already applied the old advertisement. A fresh login
      // fetches capabilities again and picks up the new link cipher.
      await logout(page)
      const capsDelivered = page.waitForResponse(
        (r) => /\/api\/capabilities$/.test(r.url()) && r.ok(),
        { timeout: 30_000 }
      )
      await loginAsUser(page, email, password)
      expect(await (await capsDelivered).json()).toMatchObject({ link_cipher: 'aegis256' })

      const filename = path.basename(bigFile)
      await page.setInputFiles('[name="upload-file-input"]', bigFile)
      await page.getByTestId('upload-active').waitFor({ state: 'hidden', timeout: 90_000 })
      const aegis = await createPublicLink(page, filename)
      expect(aegis.cipher).toBe('aegis256')
      expect(new URL(aegis.url).hash.replace(/^#/, '')).toMatch(/^[0-9a-fA-F]{128}$/)
      await guestDownload(browser, aegis.url, bigBytes, direct)
    } finally {
      await admin.setLinkCipher(admin.original)
      fs.rmSync(bigFile, { force: true })
    }
  })
})
