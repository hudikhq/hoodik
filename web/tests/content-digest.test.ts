import { afterEach, describe, expect, it, vi } from 'vitest'

import Api from '../services/api'
import * as cryptfns from '../services/cryptfns'
import * as logger from '../services/logger'
import {
  checkDownloadedDigest,
  classifyContentDigest,
  ContentDigestMismatch
} from '../services/storage/download/contentDigest'
import { IncrementalSha256, sha256Hex } from '../services/storage/download/sha256Hex'
import { downloadAndDecrypt } from '../services/storage/download/sync'
import * as meta from '../services/storage/meta'
import { installCapabilities } from './helpers/capabilities'
import type { AppFile } from '../types'

function fileWith(overrides: Partial<AppFile> = {}): AppFile {
  return {
    id: 'file-1',
    key: new Uint8Array([1, 2, 3, 4]),
    active_version: 1,
    size: 4,
    chunks: 1,
    ...overrides
  } as AppFile
}

function metadata(row: Partial<AppFile>) {
  return {
    body: {
      id: 'file-1',
      active_version: 1,
      size: 4,
      chunks: 1,
      ...row
    }
  }
}

describe('content digest shape', () => {
  it('classifies a keyed tag, a bare sha256, and anything else', () => {
    expect(classifyContentDigest(undefined)).toBe('absent')
    expect(classifyContentDigest('')).toBe('absent')
    expect(classifyContentDigest('ab'.repeat(16))).toBe('keyed')
    expect(classifyContentDigest('ab'.repeat(32))).toBe('bare')
    expect(classifyContentDigest('ab'.repeat(20))).toBe('other')
    expect(classifyContentDigest('zz'.repeat(16))).toBe('other')
  })

  it('hashes incrementally to the same digest as one buffer', () => {
    const plaintext = new TextEncoder().encode('content digest plaintext')
    const incremental = new IncrementalSha256()
    incremental.update(plaintext.slice(0, 7))
    incremental.update(plaintext.slice(7))

    expect(incremental.hex()).toBe(sha256Hex(plaintext))
    expect(sha256Hex(new Uint8Array())).toBe(cryptfns.sha256.digest(new Uint8Array()))
    expect(new IncrementalSha256().hex()).toBe(sha256Hex(new Uint8Array()))
  })
})

describe('checkDownloadedDigest', () => {
  afterEach(() => {
    vi.restoreAllMocks()
  })

  it('accepts a keyed digest that matches the plaintext', async () => {
    const key = new Uint8Array([9, 8, 7, 6])
    const bare = sha256Hex(new TextEncoder().encode('matches'))
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(key), bare)
    const update = vi.spyOn(meta, 'updateHashes')
    const refetch = vi.spyOn(Api, 'get')

    const result = await checkDownloadedDigest(fileWith({ key, sha256: keyed }), bare, {
      backfill: true
    })

    expect(result).toBe('verified')
    expect(update).not.toHaveBeenCalled()
    expect(refetch).not.toHaveBeenCalled()
  })

  it('refuses a keyed digest that does not match the plaintext', async () => {
    const bare = sha256Hex(new TextEncoder().encode('one thing'))
    const other = sha256Hex(new TextEncoder().encode('another'))
    const key = new Uint8Array([9, 8, 7, 6])
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(key), other)
    vi.spyOn(Api, 'get').mockResolvedValue(metadata({ sha256: keyed }) as never)

    await expect(
      checkDownloadedDigest(fileWith({ key, sha256: keyed }), bare, { backfill: true })
    ).rejects.toBeInstanceOf(ContentDigestMismatch)
  })

  it('accepts a stale keyed row when the fresh row matches the bytes', async () => {
    const key = new Uint8Array([9, 8, 7, 6])
    const bare = sha256Hex(new TextEncoder().encode('current bytes'))
    const stale = cryptfns.searchTag(
      cryptfns.searchFileKey(key),
      sha256Hex(new TextEncoder().encode('listing bytes'))
    )
    const fresh = cryptfns.searchTag(cryptfns.searchFileKey(key), bare)
    const update = vi.spyOn(meta, 'updateHashes')
    vi.spyOn(Api, 'get').mockResolvedValue(metadata({ sha256: fresh }) as never)

    const file = fileWith({ key, sha256: stale })
    await expect(checkDownloadedDigest(file, bare, { backfill: true })).resolves.toBe('verified')
    expect(file.sha256).toBe(fresh)
    expect(update).not.toHaveBeenCalled()
  })

  it('leaves a changed version unverified instead of refusing', async () => {
    const key = new Uint8Array([9, 8, 7, 6])
    const bare = sha256Hex(new TextEncoder().encode('downloaded'))
    const stale = cryptfns.searchTag(
      cryptfns.searchFileKey(key),
      sha256Hex(new TextEncoder().encode('old'))
    )
    const warn = vi.spyOn(logger, 'warn').mockImplementation(() => {})
    vi.spyOn(Api, 'get').mockResolvedValue(
      metadata({ sha256: stale, active_version: 2 }) as never
    )

    const file = fileWith({ key, sha256: stale })
    await expect(checkDownloadedDigest(file, bare, { backfill: true })).resolves.toBe('unverified')
    expect(file.sha256).toBe(stale)
    expect(warn).toHaveBeenCalled()
  })

  it('refuses when the fresh row is the same version and still mismatches', async () => {
    const key = new Uint8Array([9, 8, 7, 6])
    const bare = sha256Hex(new TextEncoder().encode('downloaded'))
    const other = cryptfns.searchTag(
      cryptfns.searchFileKey(key),
      sha256Hex(new TextEncoder().encode('something else'))
    )
    vi.spyOn(Api, 'get').mockResolvedValue(metadata({ sha256: other, active_version: 1 }) as never)

    await expect(
      checkDownloadedDigest(fileWith({ key, sha256: other }), bare, { backfill: true })
    ).rejects.toBeInstanceOf(ContentDigestMismatch)
  })

  it('refuses when the file row cannot be re-read', async () => {
    const key = new Uint8Array([9, 8, 7, 6])
    const bare = sha256Hex(new TextEncoder().encode('downloaded'))
    const stale = cryptfns.searchTag(
      cryptfns.searchFileKey(key),
      sha256Hex(new TextEncoder().encode('old'))
    )
    vi.spyOn(Api, 'get').mockRejectedValue(new Error('network'))

    await expect(
      checkDownloadedDigest(fileWith({ key, sha256: stale }), bare, { backfill: true })
    ).rejects.toBeInstanceOf(ContentDigestMismatch)
  })

  it('backfills when the fresh digest is missing or bare', async () => {
    const key = new Uint8Array([9, 8, 7, 6])
    const bare = sha256Hex(new TextEncoder().encode('to store after a reset'))
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(key), bare)
    const stale = cryptfns.searchTag(
      cryptfns.searchFileKey(key),
      sha256Hex(new TextEncoder().encode('before the reset'))
    )
    const update = vi.spyOn(meta, 'updateHashes').mockResolvedValue({ id: 'file-1' } as AppFile)
    vi.spyOn(Api, 'get').mockResolvedValue(metadata({ sha256: null }) as never)

    const file = fileWith({ key, sha256: stale })
    await expect(checkDownloadedDigest(file, bare, { backfill: true })).resolves.toBe('unverified')
    expect(file.sha256).toBe(keyed)
    expect(update).toHaveBeenCalledTimes(1)
  })

  it('stores a keyed digest when the column is empty or bare, and keeps the bytes', async () => {
    const key = new Uint8Array([9, 8, 7, 6])
    const bare = sha256Hex(new TextEncoder().encode('to store'))
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(key), bare)
    const update = vi.spyOn(meta, 'updateHashes').mockResolvedValue({ id: 'file-1' } as AppFile)

    const missing = fileWith({ key })
    await expect(checkDownloadedDigest(missing, bare, { backfill: true })).resolves.toBe(
      'unverified'
    )
    expect(missing.sha256).toBe(keyed)

    const bareFile = fileWith({ key, sha256: 'ab'.repeat(32) })
    await expect(checkDownloadedDigest(bareFile, bare, { backfill: true })).resolves.toBe(
      'unverified'
    )
    expect(update).toHaveBeenCalledTimes(2)
    expect(update.mock.calls[0][1].sha256).toBe(keyed)
    expect(update.mock.calls[0][1].search_tokens_file).toEqual([`${keyed}:1`])
  })

  it('does not fail the download when storing the digest fails', async () => {
    vi.spyOn(meta, 'updateHashes').mockRejectedValue(new Error('offline'))

    await expect(
      checkDownloadedDigest(fileWith(), sha256Hex(new Uint8Array([1])), { backfill: true })
    ).resolves.toBe('unverified')
  })

  it('does not store over a digest it does not recognise', async () => {
    const update = vi.spyOn(meta, 'updateHashes')
    const file = fileWith({ sha256: 'not-a-digest' })

    await expect(
      checkDownloadedDigest(file, sha256Hex(new Uint8Array([1])), { backfill: true })
    ).resolves.toBe('unverified')
    expect(update).not.toHaveBeenCalled()
    expect(file.sha256).toBe('not-a-digest')
  })
})

describe('downloadAndDecrypt digest check', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    vi.restoreAllMocks()
  })

  it('returns the plaintext when the keyed digest matches and refuses when it does not', async () => {
    installCapabilities()
    vi.spyOn(meta, 'updateHashes').mockResolvedValue({ id: 'f1' } as AppFile)

    const plaintext = new TextEncoder().encode('downloaded with a digest')
    const cipher = cryptfns.cipher.defaultCipher()
    const key = await cryptfns.cipher.generateKey(cipher)
    const encrypted = await cryptfns.cipher.encrypt(cipher, plaintext, key, 0, 1)
    const bare = sha256Hex(plaintext)
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(key), bare)

    vi.stubGlobal('fetch', async () => new Response(encrypted))

    const file = {
      id: 'f1',
      chunks: 1,
      size: plaintext.length,
      cipher,
      key,
      sha256: keyed
    } as unknown as AppFile

    const data = await downloadAndDecrypt(file)
    expect(new TextDecoder().decode(data)).toBe('downloaded with a digest')

    file.sha256 = cryptfns.searchTag(cryptfns.searchFileKey(key), sha256Hex(new Uint8Array([0])))
    vi.spyOn(Api, 'get').mockResolvedValue({
      body: {
        id: file.id,
        sha256: file.sha256,
        active_version: file.active_version,
        size: file.size,
        chunks: file.chunks
      }
    } as never)
    await expect(downloadAndDecrypt(file)).rejects.toBeInstanceOf(ContentDigestMismatch)
  })
})
