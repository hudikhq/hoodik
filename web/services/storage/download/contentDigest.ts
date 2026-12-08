import Api from '../../api'
import * as cryptfns from '!/cryptfns'
import * as logger from '!/logger'
import * as meta from '../meta'

import type { AppFile } from 'types'

/** Keyed content tag, hex. A bare SHA-256 is {@link BARE_SHA256_HEX_LENGTH}. */
export const KEYED_DIGEST_HEX_LENGTH = 32
export const BARE_SHA256_HEX_LENGTH = 64

export type ContentDigestShape = 'keyed' | 'bare' | 'absent' | 'other'

export class ContentDigestMismatch extends Error {
  constructor() {
    super('The downloaded file does not match its content digest.')
    this.name = 'ContentDigestMismatch'
  }
}

/**
 * `sha256` column shape. A keyed tag is 32 hex chars. A bare SHA-256 is 64.
 * Anything else is left untouched and does not fail the download.
 */
export function classifyContentDigest(value: string | null | undefined): ContentDigestShape {
  if (!value) return 'absent'
  if (!/^[0-9a-f]+$/i.test(value)) return 'other'
  if (value.length === KEYED_DIGEST_HEX_LENGTH) return 'keyed'
  if (value.length === BARE_SHA256_HEX_LENGTH) return 'bare'
  return 'other'
}

/**
 * After a full download: a keyed digest must match the plaintext. A missing
 * or bare digest does not fail the read. Those two are stored keyed when
 * `backfill` is set. A failed store does not fail the download.
 *
 * A keyed miss re-reads the current row before it refuses. The listing can
 * be older than an edit that reset the digest. A fresh missing or bare
 * digest follows the backfill rules above. A row whose version, size, or
 * chunk count moved is left unverified. A fresh tag that matches is kept.
 * The miss stands only when that row is unchanged and the tag still does
 * not match. A failed re-read refuses the download.
 */
export async function checkDownloadedDigest(
  file: AppFile,
  bareHex: string,
  options: { backfill?: boolean } = {}
): Promise<'verified' | 'unverified'> {
  const shape = classifyContentDigest(file.sha256)
  if (!(file.key instanceof Uint8Array)) {
    return 'unverified'
  }

  if (shape === 'keyed') {
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(file.key), bareHex)
    if (keyed.toLowerCase() !== file.sha256!.toLowerCase()) {
      return settleStaleKeyedDigest(file, bareHex, keyed, options)
    }
    return 'verified'
  }

  if (options.backfill && (shape === 'absent' || shape === 'bare')) {
    await storeKeyedDigest(file, bareHex)
  }
  return 'unverified'
}

/** Plain columns from `GET /api/storage/:id/metadata`. The name stays encrypted. */
interface FileDigestRow {
  id?: string
  sha256?: string | null
  active_version?: number | null
  size?: number | null
  chunks?: number | null
}

/**
 * Same metadata read as `meta.get`, without decrypting the name. `sha256`,
 * `active_version`, `size`, and `chunks` are stored in the clear.
 */
async function refetchFileRow(fileId: string): Promise<FileDigestRow> {
  const response = await Api.get<FileDigestRow>(`/api/storage/${fileId}/metadata`)
  if (!response?.body?.id) {
    throw new Error('Failed to get file metadata')
  }
  return response.body
}

function contentIdentityChanged(file: AppFile, fresh: FileDigestRow): boolean {
  return (
    fresh.active_version !== file.active_version ||
    (fresh.size ?? null) !== (file.size ?? null) ||
    (fresh.chunks ?? null) !== (file.chunks ?? null)
  )
}

/**
 * The in-memory keyed tag missed. Decide from the row the server has now.
 */
async function settleStaleKeyedDigest(
  file: AppFile,
  bareHex: string,
  keyed: string,
  options: { backfill?: boolean }
): Promise<'verified' | 'unverified'> {
  let fresh: FileDigestRow
  try {
    fresh = await refetchFileRow(file.id)
  } catch {
    throw new ContentDigestMismatch()
  }

  const freshShape = classifyContentDigest(fresh.sha256)
  if (freshShape === 'absent' || freshShape === 'bare') {
    if (options.backfill) {
      await storeKeyedDigest(file, bareHex)
    }
    return 'unverified'
  }

  // Checked before the tag. An edit swaps the version and replaces the
  // digest together; bytes fetched for the previous row are not a mismatch
  // against the new one.
  if (contentIdentityChanged(file, fresh)) {
    logger.warn('[download] content changed under the digest check', file.id)
    return 'unverified'
  }

  const freshSha = fresh.sha256
  if (freshShape === 'keyed' && freshSha && freshSha.toLowerCase() === keyed.toLowerCase()) {
    file.sha256 = freshSha
    return 'verified'
  }

  if (freshShape === 'keyed') {
    throw new ContentDigestMismatch()
  }

  return 'unverified'
}

async function storeKeyedDigest(file: AppFile, bareHex: string): Promise<void> {
  try {
    const keyed = cryptfns.searchTag(cryptfns.searchFileKey(file.key as Uint8Array), bareHex)
    const update: meta.KeyedHashesUpdate = {
      sha256: keyed,
      search_tokens_file: [`${keyed}:1`]
    }

    if (file.is_owner !== false) {
      try {
        const { store } = await import('../../crypto')
        const keypair = store().keypair
        if (keypair?.input) {
          update.search_tokens_root = [
            `${cryptfns.searchTag(cryptfns.searchRootKey(keypair), bareHex)}:1`
          ]
        }
      } catch (err) {
        logger.warn('[download] root digest tag skipped', err)
      }
    }

    await meta.updateHashes(file.id, update)
    file.sha256 = keyed
  } catch (err) {
    logger.warn('[download] content digest was not stored', err)
  }
}
