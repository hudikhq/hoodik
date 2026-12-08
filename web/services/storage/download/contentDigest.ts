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
      throw new ContentDigestMismatch()
    }
    return 'verified'
  }

  if (options.backfill && (shape === 'absent' || shape === 'bare')) {
    await storeKeyedDigest(file, bareHex)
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
