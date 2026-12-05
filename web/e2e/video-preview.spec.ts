import { test, expect } from '@playwright/test'
import { randomEmail, randomPassword, createUser } from './helpers/auth'
import { execFileSync } from 'child_process'
import fs from 'fs'
import os from 'os'
import path from 'path'

const fixtures = path.join(__dirname, 'fixtures', 'video')
const chunkBytes = 4 * 1024 * 1024

const matrix: { file: string; mse: boolean }[] = [
  { file: 'moov-end.mp4', mse: false },
  { file: 'faststart.mp4', mse: false },
  { file: 'faststart.mov', mse: false },
  { file: 'fragmented.mp4', mse: true },
  { file: 'vp9.webm', mse: true }
]

async function uploadAndWait(page: import('@playwright/test').Page, fixturePath: string) {
  const filename = path.basename(fixturePath)
  await page.setInputFiles('[name="upload-file-input"]', fixturePath)
  await page
    .getByTestId(`file-row-${filename}`)
    .first()
    .waitFor({ state: 'visible', timeout: 60_000 })
  await page.getByTestId('upload-active').waitFor({ state: 'hidden', timeout: 120_000 })
}

/**
 * Copies a fixture with a 4MiB+ `free` box (MP4) or EBML Void element (WebM)
 * so the upload spans two storage chunks. The padding goes where it moves no
 * sample offset: before the trailing `moov`, or at the end of the file.
 * Needs no encoder, so it runs on every CI runner.
 */
function paddedFixture(file: string, at: 'before-last-box' | 'end'): string {
  const bytes = fs.readFileSync(path.join(fixtures, file))
  const padLength = chunkBytes + 64 * 1024
  let pad: Buffer
  if (file.endsWith('.webm')) {
    // Void (0xEC) with an 8-byte size (0x01 marker + 7 bytes).
    const body = padLength - 9
    pad = Buffer.alloc(padLength)
    pad[0] = 0xec
    pad[1] = 0x01
    pad.writeUIntBE(body, 3, 6)
  } else {
    pad = Buffer.alloc(padLength)
    pad.writeUInt32BE(padLength, 0)
    pad.write('free', 4, 'latin1')
  }
  let out: Buffer
  if (at === 'end') {
    out = Buffer.concat([bytes, pad])
  } else {
    let offset = 0
    let last = 0
    while (offset < bytes.length) {
      last = offset
      offset += bytes.readUInt32BE(offset)
    }
    out = Buffer.concat([bytes.subarray(0, last), pad, bytes.subarray(last)])
  }
  const ext = path.extname(file)
  const target = path.join(os.tmpdir(), `${path.basename(file, ext)}-2chunk-${process.pid}${ext}`)
  fs.writeFileSync(target, out)
  return target
}

/**
 * Records where chunk bytes came from. In direct mode (S3 with presigned
 * URLs) a preview must read the bucket, never the relaying route, or a broken
 * direct path would pass here by silently falling back.
 */
function watchChunkSources(page: import('@playwright/test').Page) {
  const urls: string[] = []
  const onRequest = (request: { url: () => string }) => urls.push(request.url())
  page.on('request', onRequest)
  return {
    stop: () => page.off('request', onRequest),
    fromBucket: () => urls.filter((url) => url.includes(':9000/')).length,
    relayed: () => urls.filter((url) => /\/api\/storage\/[0-9a-f-]{36}\?.*chunk=/.test(url)).length
  }
}

async function directTransfer(page: import('@playwright/test').Page): Promise<boolean> {
  const capabilities = await page.request.get('/api/capabilities')
  if (!capabilities.ok()) return false
  const body = await capabilities.json()
  return body.direct_transfer === true
}

function expectChunkSource(
  direct: boolean,
  sources: ReturnType<typeof watchChunkSources>,
  label: string
) {
  if (!direct) return
  expect(sources.fromBucket(), `${label}: chunks should come from the bucket`).toBeGreaterThan(0)
  expect(sources.relayed(), `${label}: no chunk should be relayed through Hoodik`).toBe(0)
}

async function expectPlays(page: import('@playwright/test').Page, label: string, timeout: number) {
  let snap = { readyState: 0, currentTime: 0, buffered: 0, error: 'not read' as string | null }
  const deadline = Date.now() + timeout
  while (Date.now() < deadline) {
    snap = await playSnapshot(page)
    if (snap.readyState >= 2 && snap.currentTime > 0.15 && !snap.error) break
    await page.waitForTimeout(300)
  }
  expect(snap, label).toMatchObject({ error: null })
  expect(snap.readyState, `${label} ${JSON.stringify(snap)}`).toBeGreaterThanOrEqual(2)
  expect(snap.currentTime, `${label} ${JSON.stringify(snap)}`).toBeGreaterThan(0.15)
}

async function closePreview(page: import('@playwright/test').Page) {
  await page.locator('[name="preview-close"]').click()
  await page.waitForURL((url) => !url.pathname.startsWith('/p/'))
}

async function playSnapshot(page: import('@playwright/test').Page) {
  return page.evaluate(async () => {
    const video = document.querySelector('video') as HTMLVideoElement | null
    if (!video) return { readyState: 0, currentTime: 0, error: 'no video element' }
    video.muted = true
    try {
      await video.play()
    } catch {
      /* autoplay may already own the element */
    }
    await new Promise((resolve) => setTimeout(resolve, 400))
    return {
      readyState: video.readyState,
      currentTime: video.currentTime,
      buffered: video.buffered.length ? video.buffered.end(0) : 0,
      error: video.error ? `${video.error.code} ${video.error.message}` : null
    }
  })
}

test.describe('Video playback', () => {
  test('plays mp4, mov, and webm previews', async ({ page }) => {
    test.setTimeout(180_000)
    await createUser(page, randomEmail(), randomPassword())
    const direct = await directTransfer(page)

    for (const { file, mse } of matrix) {
      const logs: string[] = []
      const onConsole = (msg: { text: () => string }) => logs.push(msg.text())
      page.on('console', onConsole)

      await uploadAndWait(page, path.join(fixtures, file))
      const sources = watchChunkSources(page)
      await page.getByTestId(`file-row-${file}`).dblclick({ force: true })
      await expect(page).toHaveURL(/\/p\//)
      await expect(page.locator('video')).toBeVisible({ timeout: 20_000 })

      let snap = { readyState: 0, currentTime: 0, buffered: 0, error: 'not read' }
      const deadline = Date.now() + 25_000
      while (Date.now() < deadline) {
        snap = await playSnapshot(page)
        if (snap.readyState >= 2 && snap.currentTime > 0.15 && !snap.error) break
        await page.waitForTimeout(300)
      }
      expect(snap, file).toMatchObject({ error: null })
      expect(snap.readyState, `${file} ${JSON.stringify(snap)}`).toBeGreaterThanOrEqual(2)
      expect(snap.currentTime, `${file} ${JSON.stringify(snap)}`).toBeGreaterThan(0.15)

      const text = logs.join('\n')
      expect(text, file).not.toContain('Could not load video')
      if (!mse) expect(text, file).not.toContain('MSE streaming failed')
      sources.stop()
      expectChunkSource(direct, sources, file)

      page.off('console', onConsole)
      await closePreview(page)
    }
  })

  test('plays mp4, mov, and webm previews that span two storage chunks', async ({ page }) => {
    test.setTimeout(240_000)
    const variants: { file: string; at: 'before-last-box' | 'end'; mse: boolean }[] = [
      { file: 'moov-end.mp4', at: 'before-last-box', mse: false },
      { file: 'faststart.mp4', at: 'end', mse: false },
      { file: 'faststart.mov', at: 'end', mse: false },
      { file: 'fragmented.mp4', at: 'end', mse: true },
      { file: 'vp9.webm', at: 'end', mse: true }
    ]
    await createUser(page, randomEmail(), randomPassword())
    const direct = await directTransfer(page)

    for (const { file, at, mse } of variants) {
      const padded = paddedFixture(file, at)
      try {
        expect(fs.statSync(padded).size).toBeGreaterThan(chunkBytes)
        const name = path.basename(padded)
        const logs: string[] = []
        const onConsole = (msg: { text: () => string }) => logs.push(msg.text())
        page.on('console', onConsole)

        await uploadAndWait(page, padded)
        const sources = watchChunkSources(page)
        await page.getByTestId(`file-row-${name}`).dblclick({ force: true })
        await expect(page).toHaveURL(/\/p\//)
        await expect(page.locator('video')).toBeVisible({ timeout: 30_000 })
        await expectPlays(page, name, 40_000)

        const text = logs.join('\n')
        expect(text, name).not.toContain('Could not load video')
        if (!mse) expect(text, name).not.toContain('MSE streaming failed')
        sources.stop()
        expectChunkSource(direct, sources, name)

        page.off('console', onConsole)
        await closePreview(page)
      } finally {
        fs.rmSync(padded, { force: true })
      }
    }
  })

  test('plays a regular mp4 that spans two storage chunks', async ({ page }) => {
    test.setTimeout(180_000)
    const ffmpeg = ['/opt/homebrew/bin/ffmpeg', 'ffmpeg'].find((bin) => {
      if (bin.includes('/')) return fs.existsSync(bin)
      try {
        execFileSync('which', [bin], { stdio: 'ignore' })
        return true
      } catch {
        return false
      }
    })
    test.skip(!ffmpeg, 'ffmpeg is not available')

    const outfile = path.join(os.tmpdir(), `hoodik-e2e-multichunk-${process.pid}.mp4`)
    try {
      // Random pixels so the encode stays above one 4MiB storage chunk.
      // A plain testsrc compresses to well under that.
      execFileSync(
        ffmpeg!,
        [
          '-y',
          '-f',
          'lavfi',
          '-i',
          "color=c=black:s=640x480:r=30,geq=lum='random(1)*255':cb='random(1)*255':cr='random(1)*255'",
          '-f',
          'lavfi',
          '-i',
          'sine=frequency=440:sample_rate=44100',
          '-t',
          '1',
          '-c:v',
          'libx264',
          '-preset',
          'ultrafast',
          '-pix_fmt',
          'yuv420p',
          '-crf',
          '18',
          '-c:a',
          'aac',
          '-b:a',
          '96k',
          '-movflags',
          '+faststart',
          outfile
        ],
        { stdio: 'ignore' }
      )
      const size = fs.statSync(outfile).size
      test.skip(size <= chunkBytes, `generated file is ${size} bytes, not larger than one chunk`)

      await createUser(page, randomEmail(), randomPassword())
      const logs: string[] = []
      page.on('console', (msg) => logs.push(msg.text()))
      await uploadAndWait(page, outfile)
      const filename = path.basename(outfile)
      await page.getByTestId(`file-row-${filename}`).dblclick({ force: true })
      await expect(page.locator('video')).toBeVisible({ timeout: 30_000 })

      let snap = { readyState: 0, currentTime: 0, error: 'not read' }
      const deadline = Date.now() + 40_000
      while (Date.now() < deadline) {
        snap = await playSnapshot(page)
        if (snap.readyState >= 2 && snap.currentTime > 0.15 && !snap.error) break
        await page.waitForTimeout(300)
      }
      expect(snap.readyState, JSON.stringify(snap)).toBeGreaterThanOrEqual(2)
      expect(snap.currentTime, JSON.stringify(snap)).toBeGreaterThan(0.15)
      expect(snap.error, JSON.stringify(snap)).toBeFalsy()
      expect(logs.join('\n')).not.toContain('MSE streaming failed')
    } finally {
      fs.rmSync(outfile, { force: true })
    }
  })
})
