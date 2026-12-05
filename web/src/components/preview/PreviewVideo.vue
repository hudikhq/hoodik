<script setup lang="ts">
import { ref, watch, onUnmounted } from 'vue'
import type { Preview } from '!/preview'
import SpinnerIcon from '../ui/SpinnerIcon.vue'
import * as logger from '!/logger'
import { mseBufferMime, playbackMime } from '!/preview/video'

const props = defineProps<{
  modelValue: Preview
}>()

const blobUrl = ref<string>()
const progress = ref(0)
const error = ref<string>()
const videoKey = ref(0)

let mediaSource: MediaSource | null = null
let abortController: AbortController | null = null
let loadGeneration = 0

function releasePlayback() {
  videoKey.value += 1
  const url = blobUrl.value
  blobUrl.value = undefined
  if (url) URL.revokeObjectURL(url)
  if (mediaSource?.readyState === 'open') {
    try {
      mediaSource.endOfStream()
    } catch {
      /* endOfStream throws if the stream is already closed */
    }
  }
  mediaSource = null
}

function cleanup() {
  abortController?.abort()
  abortController = null
  releasePlayback()
}

function supportsMime(mime: string): boolean {
  return typeof MediaSource !== 'undefined' && MediaSource.isTypeSupported(mime)
}

function concatBytes(parts: Uint8Array[]): Uint8Array {
  const total = parts.reduce((sum, part) => sum + part.length, 0)
  const combined = new Uint8Array(total)
  let offset = 0
  for (const part of parts) {
    combined.set(part, offset)
    offset += part.length
  }
  return combined
}

function onVideoError(event: Event) {
  if (mediaSource) return
  const video = event.target as HTMLVideoElement
  const src = video.currentSrc || video.src
  if (!blobUrl.value || src !== blobUrl.value || !video.error) return
  error.value = video.error.message || `Media error ${video.error.code}`
  logger.error('[video-preview] playback failed', video.error)
}

async function load() {
  cleanup()
  const generation = ++loadGeneration
  progress.value = 0
  error.value = undefined

  abortController = new AbortController()
  const signal = abortController.signal
  const current = () => generation === loadGeneration && !signal.aborted

  const preview = props.modelValue
  const totalChunks = preview.chunks

  logger.debug(`[video-preview] opening "${preview.name}" — mime=${preview.mime} chunks=${totalChunks}`)

  if (!totalChunks) {
    logger.debug('[video-preview] no chunk API available — falling back to preview.load()')
    try {
      const data = await preview.load()
      if (!current()) return
      showBlob(data, playbackMime(preview.mime, data, preview.name))
      progress.value = 100
    } catch (e) {
      if (!current()) return
      error.value = e instanceof Error ? e.message : 'Failed to load video'
      logger.error('[video-preview] preview.load() failed', e)
    }
    return
  }

  let chunk0: Uint8Array
  try {
    chunk0 = await preview.loadChunk(0, signal)
  } catch (e) {
    if (!current()) return
    error.value = e instanceof Error ? e.message : 'Failed to load video'
    logger.error('[video-preview] chunk 0 failed', e)
    return
  }
  if (!current()) return
  progress.value = Math.round((1 / totalChunks) * 100)

  const mime = playbackMime(preview.mime, chunk0, preview.name)
  const codecMime = mseBufferMime(preview.mime, chunk0, supportsMime)
  if (!codecMime) {
    logger.debug(`[video-preview] not an MSE stream — full download as ${mime}`)
    await downloadFull(preview, totalChunks, [chunk0], signal, generation, mime)
    return
  }

  logger.debug(`[video-preview] streaming via MSE with "${codecMime}"`)
  const attempt = await streamMSE(preview, totalChunks, codecMime, signal, generation, chunk0)
  if (!current()) return
  if (attempt.ok) return

  // The MediaSource is already gone. `signal` is still live, so the chunks
  // MSE already decrypted are reused instead of aborted and fetched again.
  logger.error(
    '[video-preview] streamMSE: MSE streaming failed — falling back to full download',
    attempt.reason
  )
  await downloadFull(preview, totalChunks, attempt.parts, signal, generation, mime)
}

function appendChunk(sb: SourceBuffer, chunk: Uint8Array, signal: AbortSignal): Promise<void> {
  return new Promise((resolve, reject) => {
    if (signal.aborted) {
      reject(new DOMException('Aborted', 'AbortError'))
      return
    }

    const finish = (error?: unknown) => {
      sb.removeEventListener('updateend', onUpdate)
      sb.removeEventListener('error', onError)
      signal.removeEventListener('abort', onAbort)
      if (error) reject(error)
      else resolve()
    }
    const onUpdate = () => finish()
    const onError = (event: Event) => finish(event)
    const onAbort = () => finish(new DOMException('Aborted', 'AbortError'))

    sb.addEventListener('updateend', onUpdate)
    sb.addEventListener('error', onError)
    signal.addEventListener('abort', onAbort)
    try {
      sb.appendBuffer(chunk)
    } catch (e) {
      finish(e)
    }
  })
}

async function streamMSE(
  preview: Preview,
  totalChunks: number,
  codecMime: string,
  signal: AbortSignal,
  generation: number,
  chunk0: Uint8Array
): Promise<{ ok: boolean; parts: Uint8Array[]; reason?: unknown }> {
  const parts: Uint8Array[] = []
  const current = () => generation === loadGeneration && !signal.aborted
  mediaSource = new MediaSource()
  const ms = mediaSource
  blobUrl.value = URL.createObjectURL(ms)

  try {
    const sb = await new Promise<SourceBuffer>((resolve, reject) => {
      ms.addEventListener(
        'sourceopen',
        () => {
          logger.debug('[video-preview] streamMSE: sourceopen fired — adding SourceBuffer')
          try {
            resolve(ms.addSourceBuffer(codecMime))
          } catch (e) {
            logger.error('[video-preview] streamMSE: addSourceBuffer failed', e)
            reject(e)
          }
        },
        { once: true }
      )
      ms.addEventListener(
        'error',
        (e) => {
          logger.error('[video-preview] streamMSE: MediaSource error event', e)
          reject(e)
        },
        { once: true }
      )
      signal.addEventListener('abort', () => reject(new DOMException('Aborted', 'AbortError')), { once: true })
    })

    for (let i = 0; i < totalChunks; i++) {
      if (!current()) return { ok: false, parts }
      const chunk = i === 0 ? chunk0 : await preview.loadChunk(i, signal)
      if (!current()) return { ok: false, parts }
      parts.push(chunk)
      logger.debug(`[video-preview] streamMSE: appending chunk ${i + 1}/${totalChunks} (${chunk.length} bytes)`)
      await appendChunk(sb, chunk, signal)
      progress.value = Math.round(((i + 1) / totalChunks) * 100)
    }

    // Firefox reports a successful append for a non-fragmented MP4 and then
    // buffers nothing. That is a failed stream, not a playable one.
    if (sb.buffered.length === 0) {
      throw new Error('SourceBuffer buffered nothing')
    }

    if (ms.readyState === 'open') ms.endOfStream()
    return { ok: true, parts }
  } catch (reason) {
    if (!current()) return { ok: false, parts }
    releasePlayback()
    return { ok: false, parts, reason }
  }
}

function showBlob(data: Uint8Array, type: string) {
  videoKey.value += 1
  blobUrl.value = URL.createObjectURL(new Blob([data], { type }))
}

async function downloadFull(
  preview: Preview,
  totalChunks: number,
  have: Uint8Array[],
  signal: AbortSignal,
  generation: number,
  mime: string
) {
  logger.debug(`[video-preview] downloadFull: starting full download — totalChunks=${totalChunks} have=${have.length}`)
  const current = () => generation === loadGeneration && !signal.aborted
  try {
    const parts = have.slice()
    for (let i = parts.length; i < totalChunks; i++) {
      if (!current()) return
      const chunk = await preview.loadChunk(i, signal)
      if (!current()) return
      parts.push(chunk)
      progress.value = Math.round(((i + 1) / totalChunks) * 100)
    }
    if (!current()) return
    showBlob(concatBytes(parts), mime)
    progress.value = 100
  } catch (e) {
    if (!current()) return
    error.value = e instanceof Error ? e.message : 'Failed to load video'
    logger.error('[video-preview] downloadFull: failed', e)
  }
}

watch(() => props.modelValue, load, { immediate: true })
onUnmounted(cleanup)
</script>

<template>
  <!-- Full-download loading state: shown until blob URL is ready -->
  <div v-if="!blobUrl && !error" class="flex flex-col items-center justify-center w-full h-full gap-4">
    <SpinnerIcon />
    <div class="text-sm text-brownish-50">{{ $t('preview.video.loading', { progress }) }}</div>
    <div class="w-64 h-2 bg-brownish-700 rounded-full overflow-hidden">
      <div class="h-full bg-greeny-400 transition-all" :style="{ width: `${progress}%` }" />
    </div>
  </div>

  <div v-else-if="error" class="flex flex-col items-center justify-center w-full h-full gap-2 text-redish-100">
    <span>{{ $t('preview.video.loadError', { error }) }}</span>
  </div>

  <!-- Video visible: in MSE mode this appears immediately; in fallback mode after full download -->
  <div v-else class="flex flex-col items-center w-full h-full">
    <video
      :key="videoKey"
      :src="blobUrl"
      controls
      autoplay
      class="max-w-full max-h-[calc(100%-2.5rem)]"
      @error="onVideoError"
    />
    <!-- Progress bar shown while MSE is still streaming remaining chunks -->
    <div v-if="progress < 100" class="w-64 h-2 bg-brownish-700 rounded-full overflow-hidden mt-2">
      <div class="h-full bg-greeny-400 transition-all" :style="{ width: `${progress}%` }" />
    </div>
  </div>
</template>
