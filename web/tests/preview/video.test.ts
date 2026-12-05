import { readFileSync } from 'fs'
import path from 'path'
import { describe, expect, it } from 'vitest'
import { isFragmentedIsoBmff, mseBufferMime, playbackMime, readIsoBoxes, sniffContainer } from '../../services/preview/video'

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

function largeBox(type: string, payload: Uint8Array): Uint8Array {
  const size = 16 + payload.length
  const out = new Uint8Array(size)
  out.set(u32(1))
  out.set([type.charCodeAt(0), type.charCodeAt(1), type.charCodeAt(2), type.charCodeAt(3)], 4)
  out.set(u32(Math.floor(size / 0x100000000)), 8)
  out.set(u32(size >>> 0), 12)
  out.set(payload, 16)
  return out
}

const ftyp = box('ftyp', new Uint8Array(8))
const mvhd = box('mvhd', new Uint8Array(100))
const mvex = box('mvex', box('trex', new Uint8Array(24)))
const plainMoov = box('moov', mvhd)
const fragmentedMoov = box('moov', concat(mvhd, mvex))
const mdat = box('mdat', new Uint8Array([0x6d, 0x76, 0x65, 0x78, 0, 0, 0, 0]))
const plain = concat(ftyp, plainMoov, mdat)
const fragmented = concat(ftyp, fragmentedMoov, box('moof', new Uint8Array(8)), mdat)

const supportsAll = () => true
const supportsNone = () => false

describe('ISO BMFF box walk', () => {
  it('reads a 64-bit size and stops on a truncated box', () => {
    const wide = largeBox('moov', concat(mvhd, mvex))
    const boxes = readIsoBoxes(wide)
    expect(boxes).toHaveLength(1)
    expect(boxes[0].type).toBe('moov')
    expect(boxes[0].headerBytes).toBe(16)
    expect(boxes[0].truncated).toBe(false)
    expect(isFragmentedIsoBmff(wide)).toBe(true)

    const cut = wide.subarray(0, 24)
    const partial = readIsoBoxes(cut)
    expect(partial[0].truncated).toBe(true)
  })

  it('does not treat the letters mvex inside mdat as a movie extends box', () => {
    expect(isFragmentedIsoBmff(plain)).toBe(false)
    expect(isFragmentedIsoBmff(concat(ftyp, mdat, plainMoov))).toBe(false)
  })

  it('detects mvex inside moov and a top-level moof', () => {
    expect(isFragmentedIsoBmff(fragmented)).toBe(true)
    expect(isFragmentedIsoBmff(concat(ftyp, box('moof', new Uint8Array(4))))).toBe(true)
  })

  it('sees mvex when moov is cut off after that child', () => {
    const full = concat(ftyp, fragmentedMoov)
    const moovBox = readIsoBoxes(full).find((item) => item.type === 'moov')!
    const cutAt = moovBox.offset + moovBox.headerBytes + mvhd.length + mvex.length
    expect(isFragmentedIsoBmff(full.subarray(0, cutAt))).toBe(true)
  })

  it('does not guess fragmentation when moov is cut off before mvex', () => {
    const full = concat(ftyp, fragmentedMoov)
    const moovBox = readIsoBoxes(full).find((item) => item.type === 'moov')!
    const cutAt = moovBox.offset + moovBox.headerBytes + 40
    expect(isFragmentedIsoBmff(full.subarray(0, cutAt))).toBe(false)
  })
})

describe('playback MIME', () => {
  it('maps quicktime onto video/mp4 and sniffs an empty type', () => {
    expect(playbackMime('video/quicktime', plain, 'clip.mov')).toBe('video/mp4')
    expect(playbackMime('video/x-m4v', plain)).toBe('video/mp4')
    expect(playbackMime('', plain, 'clip.bin')).toBe('video/mp4')
    expect(playbackMime('application/octet-stream', new Uint8Array([0x1a, 0x45, 0xdf, 0xa3]))).toBe(
      'video/webm'
    )
    expect(playbackMime('', new Uint8Array(), 'take.webm')).toBe('video/webm')
    expect(playbackMime('video/mp4', plain)).toBe('video/mp4')
    expect(playbackMime('video/webm', new Uint8Array())).toBe('video/webm')
  })

  it('strips codec parameters before mapping', () => {
    expect(playbackMime('video/quicktime; codecs="avc1"', plain)).toBe('video/mp4')
  })
})

describe('MSE decision', () => {
  it('refuses a regular MP4 even when the browser supports the type', () => {
    const asked: string[] = []
    const chosen = mseBufferMime('video/mp4', plain, (mime) => {
      asked.push(mime)
      return true
    })
    expect(chosen).toBeNull()
    expect(asked).toEqual([])
    expect(mseBufferMime('video/quicktime', concat(ftyp, plainMoov), supportsAll)).toBeNull()
  })

  it('picks a fragmented MP4 codec string the browser accepts', () => {
    const avcC = box('avcC', new Uint8Array([1, 0x64, 0x00, 0x1f]))
    const avc1 = box('avc1', concat(new Uint8Array(78), avcC))
    const stsd = box('stsd', concat(new Uint8Array(8), avc1))
    const stbl = box('stbl', stsd)
    const minf = box('minf', stbl)
    const mdia = box('mdia', minf)
    const trak = box('trak', mdia)
    const moov = box('moov', concat(mvhd, trak, mvex))
    const bytes = concat(ftyp, moov, box('moof'))

    expect(mseBufferMime('video/mp4', bytes, supportsNone)).toBeNull()
    expect(mseBufferMime('video/mp4', bytes, (mime) => mime === 'video/mp4; codecs="avc1.64001F"')).toBe(
      'video/mp4; codecs="avc1.64001F"'
    )
    expect(mseBufferMime('video/mp4', fragmented, (mime) => mime === 'video/mp4')).toBe('video/mp4')
  })

  it('uses WebM for an EBML header and skips it when nothing is supported', () => {
    const header = new TextEncoder().encode('....V_VP9....A_OPUS')
    const bytes = concat(new Uint8Array([0x1a, 0x45, 0xdf, 0xa3]), header)
    expect(sniffContainer(bytes)).toBe('webm')
    expect(mseBufferMime('video/webm', bytes, supportsAll)).toBe('video/webm; codecs="vp9,opus"')
    expect(mseBufferMime('', bytes, (mime) => mime === 'video/webm')).toBe('video/webm')
    expect(mseBufferMime('video/webm', bytes, supportsNone)).toBeNull()
  })
})

describe('real fixture files', () => {
  const dir = path.join(process.cwd(), 'e2e/fixtures/video')

  function load(name: string): Uint8Array {
    return new Uint8Array(readFileSync(path.join(dir, name)))
  }

  it('classifies the committed playback fixtures', () => {
    expect(isFragmentedIsoBmff(load('moov-end.mp4'))).toBe(false)
    expect(isFragmentedIsoBmff(load('faststart.mp4'))).toBe(false)
    expect(isFragmentedIsoBmff(load('faststart.mov'))).toBe(false)
    expect(isFragmentedIsoBmff(load('fragmented.mp4'))).toBe(true)
    expect(sniffContainer(load('vp9.webm'))).toBe('webm')

    const fragmentedMime = mseBufferMime('video/mp4', load('fragmented.mp4'), supportsAll)
    expect(fragmentedMime).toMatch(/^video\/mp4; codecs="avc1\.[0-9A-F]{6},mp4a\.40\.2"$/)
    expect(mseBufferMime('video/mp4', load('faststart.mp4'), supportsAll)).toBeNull()
    expect(mseBufferMime('video/quicktime', load('faststart.mov'), supportsAll)).toBeNull()
    expect(playbackMime('video/quicktime', load('faststart.mov'), 'faststart.mov')).toBe('video/mp4')

    const webm = mseBufferMime('video/webm', load('vp9.webm'), supportsAll)
    expect(webm).toBe('video/webm; codecs="vp9,opus"')
  })
})
