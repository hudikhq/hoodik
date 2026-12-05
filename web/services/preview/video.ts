/**
 * Decide how a previewed video should be played.
 *
 * Media Source Extensions only accept a fragmented MP4 (an init segment
 * whose moov contains mvex, then moof + mdat) or a WebM byte stream.
 * A regular MP4 or MOV, fast-start or not, is played from one blob.
 * The checks here look only at bytes the caller already decrypted.
 */

export type ContainerKind = 'mp4' | 'webm'

const ISO_CONTAINERS: Record<string, number> = {
  moov: 0,
  trak: 0,
  mdia: 0,
  minf: 0,
  stbl: 0,
  edts: 0,
  udta: 0,
  mvex: 0,
  // Sample description has an 8-byte version/count header before entries.
  stsd: 8,
  // Visual sample entries are 78 bytes, audio sample entries 28, then boxes.
  avc1: 78,
  avc3: 78,
  hev1: 78,
  hvc1: 78,
  encv: 78,
  mp4a: 28,
  enca: 28
}

export interface IsoBox {
  type: string
  /** Total size including the header. 0 means the box runs to the end of the file. */
  size: number
  headerBytes: number
  offset: number
  /** The declared payload runs past the buffer we have. */
  truncated: boolean
}

function readU32(data: Uint8Array, offset: number): number {
  return (
    ((data[offset] << 24) |
      (data[offset + 1] << 16) |
      (data[offset + 2] << 8) |
      data[offset + 3]) >>>
    0
  )
}

function readU64(data: Uint8Array, offset: number): number {
  const hi = readU32(data, offset)
  const lo = readU32(data, offset + 4)
  return hi * 0x100000000 + lo
}

function boxType(data: Uint8Array, offset: number): string {
  return String.fromCharCode(data[offset], data[offset + 1], data[offset + 2], data[offset + 3])
}

/**
 * Top-level ISO BMFF boxes in `data`, from `start` up to `end` (exclusive).
 * A box whose declared size runs past `end` is yielded once and the walk stops,
 * so a moov cut off by a storage chunk can still be inspected.
 */
export function readIsoBoxes(data: Uint8Array, start = 0, end = data.length): IsoBox[] {
  const boxes: IsoBox[] = []
  const limit = Math.min(end, data.length)
  let offset = start

  while (offset + 8 <= limit) {
    let size = readU32(data, offset)
    const type = boxType(data, offset + 4)
    let headerBytes = 8

    if (size === 1) {
      if (offset + 16 > limit) break
      size = readU64(data, offset + 8)
      headerBytes = 16
    }

    if (size !== 0 && size < headerBytes) break

    const truncated = size === 0 ? false : offset + size > limit
    boxes.push({ type, size, headerBytes, offset, truncated })

    if (size === 0 || truncated) break
    offset += size
  }

  return boxes
}

function payloadRange(data: Uint8Array, box: IsoBox, end: number): [number, number] {
  const start = box.offset + box.headerBytes
  const declared = box.size === 0 ? end : box.offset + box.size
  return [start, Math.min(declared, end, data.length)]
}

function moovHasMvex(data: Uint8Array, moov: IsoBox): boolean {
  const [start, end] = payloadRange(data, moov, data.length)
  return readIsoBoxes(data, start, end).some((box) => box.type === 'mvex')
}

/**
 * True when the bytes we have are a fragmented MP4: a top-level moof, or a
 * moov that contains mvex. A plain ftyp + moov + mdat file is false, including
 * when moov sits in front of mdat.
 */
export function isFragmentedIsoBmff(data: Uint8Array): boolean {
  for (const box of readIsoBoxes(data)) {
    if (box.type === 'moof') return true
    if (box.type === 'moov' && moovHasMvex(data, box)) return true
    if (box.truncated || box.size === 0) break
  }
  return false
}

export function sniffContainer(data: Uint8Array): ContainerKind | null {
  if (data.length >= 4 && data[0] === 0x1a && data[1] === 0x45 && data[2] === 0xdf && data[3] === 0xa3) {
    return 'webm'
  }
  for (const box of readIsoBoxes(data)) {
    if (box.type === 'ftyp' || box.type === 'styp') return 'mp4'
    // A QuickTime file may lead with wide/free/mdat. Stop once a real
    // movie box shows up without an ftyp; the samples are still ISO BMFF.
    if (box.type === 'moov' || box.type === 'moof') return 'mp4'
    if (box.truncated || box.size === 0) break
  }
  return null
}

function baseMime(declared: string): string {
  return (declared || '').split(';', 1)[0].trim().toLowerCase()
}

function extensionOf(name: string): string {
  const dot = name.lastIndexOf('.')
  return dot === -1 ? '' : name.slice(dot + 1).toLowerCase()
}

/**
 * MIME type for a blob URL the video element will play directly.
 * video/quicktime is the same ISO BMFF bytes as an MP4, and Firefox will
 * not always decode a blob labelled quicktime.
 */
export function playbackMime(declared: string, head: Uint8Array, name = ''): string {
  const mime = baseMime(declared)
  if (mime === 'video/quicktime' || mime === 'video/x-m4v') return 'video/mp4'
  if (mime === 'video/x-matroska' || mime === 'audio/webm') return 'video/webm'
  if (mime === 'video/mp4' || mime === 'video/webm') return mime

  const sniffed = sniffContainer(head)
  if (!mime || mime === 'application/octet-stream') {
    if (sniffed === 'webm') return 'video/webm'
    if (sniffed === 'mp4') return 'video/mp4'
  } else if (sniffed) {
    return sniffed === 'webm' ? 'video/webm' : 'video/mp4'
  }

  const ext = extensionOf(name)
  if (ext === 'webm') return 'video/webm'
  if (ext === 'mp4' || ext === 'm4v' || ext === 'mov') return 'video/mp4'
  return mime || 'application/octet-stream'
}

function containerOf(declared: string, head: Uint8Array): ContainerKind | null {
  const mime = baseMime(declared)
  if (mime === 'video/webm' || mime === 'video/x-matroska' || mime === 'audio/webm') return 'webm'
  if (
    mime === 'video/mp4' ||
    mime === 'video/quicktime' ||
    mime === 'video/x-m4v' ||
    mime === 'audio/mp4'
  ) {
    return 'mp4'
  }
  if (!mime || mime === 'application/octet-stream') return sniffContainer(head)
  return sniffContainer(head)
}

function enterOffset(type: string): number | null {
  return Object.prototype.hasOwnProperty.call(ISO_CONTAINERS, type) ? ISO_CONTAINERS[type] : null
}

function findChildBoxes(data: Uint8Array, type: string, start: number, end: number): IsoBox[] {
  const found: IsoBox[] = []
  for (const box of readIsoBoxes(data, start, end)) {
    if (box.type === type) found.push(box)
    const skip = enterOffset(box.type)
    if (skip === null) continue
    const [payload, payloadEnd] = payloadRange(data, box, end)
    const childStart = payload + skip
    if (childStart < payloadEnd) found.push(...findChildBoxes(data, type, childStart, payloadEnd))
    if (box.truncated || box.size === 0) break
  }
  return found
}

function hexByte(value: number): string {
  return value.toString(16).toUpperCase().padStart(2, '0')
}

function avcCodec(payload: Uint8Array): string | null {
  // avcC: configurationVersion, profile, compatibility, level.
  if (payload.length < 4 || payload[0] !== 1) return null
  return `avc1.${hexByte(payload[1])}${hexByte(payload[2])}${hexByte(payload[3])}`
}

interface Descriptor {
  tag: number
  start: number
  end: number
}

function readDescriptor(data: Uint8Array, offset: number, limit: number): Descriptor | null {
  if (offset >= limit) return null
  const tag = data[offset++]
  let length = 0
  for (let i = 0; i < 4 && offset < limit; i++) {
    const byte = data[offset++]
    length = (length << 7) | (byte & 0x7f)
    if ((byte & 0x80) === 0) break
  }
  const start = offset
  return { tag, start, end: Math.min(limit, start + length) }
}

/**
 * AAC audio codec from an esds box payload (the full-box body, version/flags included).
 * Returns null when the descriptor is not MPEG-4 audio.
 */
function aacCodecFromEsds(payload: Uint8Array): string | null {
  if (payload.length < 5) return null
  const es = readDescriptor(payload, 4, payload.length)
  if (!es || es.tag !== 0x03) return null

  let cursor = es.start + 2
  if (cursor >= es.end) return null
  const flags = payload[cursor++]
  if (flags & 0x80) cursor += 2
  if (flags & 0x40) {
    if (cursor >= es.end) return null
    cursor += 1 + payload[cursor]
  }
  if (flags & 0x20) cursor += 2

  const config = readDescriptor(payload, cursor, es.end)
  if (!config || config.tag !== 0x04 || config.start >= config.end) return null
  const objectType = payload[config.start]
  if (objectType !== 0x40 && objectType !== 0x67) return null

  // DecoderConfigDescriptor's fixed fields are 13 bytes, then child descriptors.
  const specific = readDescriptor(payload, config.start + 13, config.end)
  if (!specific || specific.tag !== 0x05 || specific.start >= specific.end) return 'mp4a.40.2'

  let audioObjectType = payload[specific.start] >> 3
  if (audioObjectType === 31 && specific.start + 1 < specific.end) {
    audioObjectType = 32 + (((payload[specific.start] & 0x07) << 3) | (payload[specific.start + 1] >> 5))
  }
  if (!audioObjectType) return 'mp4a.40.2'
  return `mp4a.40.${audioObjectType}`
}

function mp4Codecs(data: Uint8Array): { video: string | null; audio: string | null } {
  let video: string | null = null
  let audio: string | null = null

  for (const avc of findChildBoxes(data, 'avcC', 0, data.length)) {
    const [start, end] = payloadRange(data, avc, data.length)
    video = avcCodec(data.subarray(start, end))
    if (video) break
  }

  if (!audio) {
    for (const esds of findChildBoxes(data, 'esds', 0, data.length)) {
      const [start, end] = payloadRange(data, esds, data.length)
      audio = aacCodecFromEsds(data.subarray(start, end))
      if (audio) break
    }
  }

  if (!audio && findChildBoxes(data, 'mp4a', 0, data.length).length) {
    audio = 'mp4a.40.2'
  }

  return { video, audio }
}

const WEBM_CODECS: { marker: string; codec: string; kind: 'video' | 'audio' }[] = [
  { marker: 'V_VP9', codec: 'vp9', kind: 'video' },
  { marker: 'V_VP8', codec: 'vp8', kind: 'video' },
  { marker: 'V_AV1', codec: 'av1', kind: 'video' },
  { marker: 'A_OPUS', codec: 'opus', kind: 'audio' },
  { marker: 'A_VORBIS', codec: 'vorbis', kind: 'audio' }
]

function indexOfBytes(data: Uint8Array, needle: number[], from: number, to: number): number {
  const last = Math.min(to, data.length) - needle.length
  for (let i = from; i <= last; i++) {
    let match = true
    for (let j = 0; j < needle.length; j++) {
      if (data[i + j] !== needle[j]) {
        match = false
        break
      }
    }
    if (match) return i
  }
  return -1
}

function webmHeaderEnd(data: Uint8Array): number {
  // Clusters are media, not header. Codec IDs live in the Tracks element before the first one.
  const cluster = indexOfBytes(data, [0x1f, 0x43, 0xb6, 0x75], 0, Math.min(data.length, 512 * 1024))
  if (cluster !== -1) return cluster
  return Math.min(data.length, 64 * 1024)
}

function webmCodecs(data: Uint8Array): { video: string | null; audio: string | null } {
  const end = webmHeaderEnd(data)
  const head = new TextDecoder('latin1').decode(data.subarray(0, end))
  let video: string | null = null
  let audio: string | null = null
  for (const entry of WEBM_CODECS) {
    if (!head.includes(entry.marker)) continue
    if (entry.kind === 'video' && !video) video = entry.codec
    if (entry.kind === 'audio' && !audio) audio = entry.codec
  }
  return { video, audio }
}

function codecMimes(container: 'video/mp4' | 'video/webm', video: string | null, audio: string | null): string[] {
  const codecs: string[] = []
  if (video && audio) codecs.push(`${video},${audio}`)
  if (video) codecs.push(video)
  else if (audio) codecs.push(audio)

  const mimes = codecs.map((codec) => `${container}; codecs="${codec}"`)
  mimes.push(container)
  return mimes
}

/**
 * SourceBuffer MIME, or null when this buffer should not be given to Media Source.
 * `supports` is MediaSource.isTypeSupported. A non-fragmented MP4 returns null
 * even when the browser claims to support video/mp4.
 */
export function mseBufferMime(
  declared: string,
  head: Uint8Array,
  supports: (mime: string) => boolean
): string | null {
  const container = containerOf(declared, head)
  if (!container) return null

  let candidates: string[] = []
  if (container === 'webm') {
    const codecs = webmCodecs(head)
    candidates = codecMimes('video/webm', codecs.video, codecs.audio)
  } else if (isFragmentedIsoBmff(head)) {
    const codecs = mp4Codecs(head)
    candidates = codecMimes('video/mp4', codecs.video, codecs.audio)
  }

  for (const candidate of candidates) {
    try {
      if (supports(candidate)) return candidate
    } catch {
      // isTypeSupported throws on a MIME it cannot parse. Try the next one.
    }
  }
  return null
}
