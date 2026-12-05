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
  await page.getByTestId(`file-row-${filename}`).first().waitFor({ state: 'visible', timeout: 60_000 })
  await page.getByTestId('upload-active').waitFor({ state: 'hidden', timeout: 120_000 })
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

    for (const { file, mse } of matrix) {
      const logs: string[] = []
      const onConsole = (msg: { text: () => string }) => logs.push(msg.text())
      page.on('console', onConsole)

      await uploadAndWait(page, path.join(fixtures, file))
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

      page.off('console', onConsole)
      await closePreview(page)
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
