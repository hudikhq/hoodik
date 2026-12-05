import { describe, expect, it, vi, afterEach } from 'vitest'
import { mount, flushPromises } from '@vue/test-utils'
import type { Preview } from '../../services/preview'
import PreviewVideo from '../../src/components/preview/PreviewVideo.vue'

function u32(value: number): Uint8Array {
  return new Uint8Array([(value >>> 24) & 255, (value >>> 16) & 255, (value >>> 8) & 255, value & 255])
}

function box(type: string, payload: Uint8Array = new Uint8Array()): Uint8Array {
  const out = new Uint8Array(8 + payload.length)
  out.set(u32(8 + payload.length))
  out.set([type.charCodeAt(0), type.charCodeAt(1), type.charCodeAt(2), type.charCodeAt(3)], 4)
  out.set(payload, 8)
  return out
}

function concat(...parts: Uint8Array[]): Uint8Array {
  const out = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0))
  let offset = 0
  for (const part of parts) {
    out.set(part, offset)
    offset += part.length
  }
  return out
}

const plain = concat(box('ftyp', new Uint8Array(8)), box('moov', box('mvhd', new Uint8Array(16))), box('mdat', new Uint8Array(4)))
const fragmented = concat(
  box('ftyp', new Uint8Array(8)),
  box('moov', concat(box('mvhd', new Uint8Array(16)), box('mvex', box('trex', new Uint8Array(8))))),
  box('moof', new Uint8Array(4))
)

class FakeSourceBuffer extends EventTarget {
  buffered = { length: 0 }
  appendBuffer() {
    queueMicrotask(() => this.dispatchEvent(new Event('error')))
  }
}

class FakeMediaSource extends EventTarget {
  static constructed = 0
  static isTypeSupported(mime: string) {
    return mime === 'video/mp4' || mime.startsWith('video/mp4;')
  }
  readyState: ReadyState = 'closed'
  constructor() {
    super()
    FakeMediaSource.constructed += 1
    queueMicrotask(() => {
      this.readyState = 'open'
      this.dispatchEvent(new Event('sourceopen'))
    })
  }
  addSourceBuffer() {
    return new FakeSourceBuffer()
  }
  endOfStream() {
    this.readyState = 'ended'
  }
}

function previewOf(mime: string, chunks: Uint8Array[], name = 'clip.mp4') {
  return {
    name,
    mime,
    chunks: chunks.length,
    loadChunk: vi.fn(async (index: number, signal?: AbortSignal) => {
      if (signal?.aborted) throw new DOMException('Aborted', 'AbortError')
      return chunks[index]
    }),
    load: vi.fn()
  }
}

describe('PreviewVideo fallback', () => {
  const created: unknown[] = []

  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    created.length = 0
    FakeMediaSource.constructed = 0
  })

  function installBrowser() {
    vi.stubGlobal('MediaSource', FakeMediaSource)
    vi.spyOn(URL, 'createObjectURL').mockImplementation((value) => {
      created.push(value)
      return `blob:test-${created.length}`
    })
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)
  }

  async function shownVideo(preview: ReturnType<typeof previewOf>) {
    installBrowser()
    const wrapper = mount(PreviewVideo, { props: { modelValue: preview as unknown as Preview } })
    await vi.waitFor(() => {
      expect(created.at(-1)).toBeInstanceOf(Blob)
      expect(wrapper.find('video').attributes('src')).toBe(`blob:test-${created.length}`)
    })
    return wrapper
  }

  it('does not give a regular MP4 to MediaSource', async () => {
    const preview = previewOf('video/mp4', [plain, box('mdat', new Uint8Array([1, 2, 3]))])
    const wrapper = await shownVideo(preview)

    expect(FakeMediaSource.constructed).toBe(0)
    expect(preview.loadChunk).toHaveBeenCalledTimes(2)
    const signal = preview.loadChunk.mock.calls[1][1] as AbortSignal
    expect(signal.aborted).toBe(false)
    const blob = created.at(-1) as Blob
    expect(blob).toBeInstanceOf(Blob)
    expect(blob.type).toBe('video/mp4')
    expect(wrapper.find('video').attributes('src')).toBe(`blob:test-${created.length}`)
  })

  it('labels a quicktime blob as video/mp4', async () => {
    const preview = previewOf('video/quicktime', [plain], 'clip.mov')
    await shownVideo(preview)

    expect(FakeMediaSource.constructed).toBe(0)
    expect((created.at(-1) as Blob).type).toBe('video/mp4')
  })

  it('falls back to a blob URL when MSE append fails, without aborting the load', async () => {
    const preview = previewOf('video/mp4', [fragmented, box('mdat', new Uint8Array([9, 9]))])
    const wrapper = await shownVideo(preview)

    expect(FakeMediaSource.constructed).toBe(1)
    expect(preview.loadChunk).toHaveBeenCalledTimes(2)
    const signal = preview.loadChunk.mock.calls[1][1] as AbortSignal
    expect(signal.aborted).toBe(false)
    expect(preview.loadChunk.mock.calls[0][1]).toBe(signal)

    const blob = created.at(-1) as Blob
    expect(blob).toBeInstanceOf(Blob)
    expect(blob.type).toBe('video/mp4')
    expect(wrapper.find('video').attributes('src')).toBe(`blob:test-${created.length}`)
    expect(wrapper.text()).not.toContain('Could not load video')
  })

  it('falls back when the buffer accepts bytes but holds no media', async () => {
    class SilentBuffer extends FakeSourceBuffer {
      appendBuffer() {
        queueMicrotask(() => this.dispatchEvent(new Event('updateend')))
      }
    }
    class SilentSource extends FakeMediaSource {
      addSourceBuffer() {
        return new SilentBuffer()
      }
    }
    vi.stubGlobal('MediaSource', SilentSource)
    vi.spyOn(URL, 'createObjectURL').mockImplementation((value) => {
      created.push(value)
      return `blob:test-${created.length}`
    })
    vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => undefined)

    const preview = previewOf('video/mp4', [fragmented])
    const wrapper = mount(PreviewVideo, { props: { modelValue: preview as unknown as Preview } })
    await flushPromises()
    await vi.waitFor(() => {
      expect(wrapper.find('video').attributes('src')).toMatch(/^blob:test-/)
    })

    expect((created.at(-1) as Blob).type).toBe('video/mp4')
    expect(wrapper.find('video').attributes('src')).toBe(`blob:test-${created.length}`)
  })
})
