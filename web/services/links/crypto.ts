import * as cryptfns from '!/cryptfns'
import type { AppLink, EncryptedAppLink, KeyPair } from 'types'

/**
 * Cipher for a newly created public link. Name, thumbnail and file key are
 * encrypted under a link key from `cryptfns.cipher.generateKey` for this
 * cipher. The key is hex in the URL fragment.
 *
 * The value is the server's `link_cipher` advertisement. Absent or unknown
 * stays on Ascon-128a, which shipped apps can still list.
 *
 * `cipher == null` on a link is the legacy path: Ascon-128a, including
 * ciphertext that still uses the key's embedded nonce. `decryptString`
 * tries the per-field nonce first and falls back to that layout.
 */

/** Links stored before `links.cipher` existed. */
export const LEGACY_LINK_CIPHER = 'ascon128a'

export function createLinkCipher(): string {
  const advertised = cryptfns.cipher.linkCipher()
  if (advertised === 'ascon128a' || advertised === 'aegis256') return advertised
  return LEGACY_LINK_CIPHER
}

/** Link-key blob size, key and embedded nonce together. */
const LINK_KEY_BYTES: Record<string, number> = {
  ascon128a: 32,
  aegis256: 64
}

/** Hex length of that blob in the URL fragment. */
const LINK_KEY_HEX_LENGTHS = [64, 128]

export function linkCipher(link: { cipher?: string | null }): string {
  return link.cipher ?? LEGACY_LINK_CIPHER
}

/**
 * The link key has to be the blob the cipher was created with. A shorter
 * or longer key must not be padded or truncated into a different cipher.
 */
export function assertLinkKeyLength(cipher: string, key: Uint8Array): void {
  const expected = LINK_KEY_BYTES[cipher]
  if (expected === undefined || key.length !== expected) {
    throw new Error('Link key length does not match the link cipher')
  }
}

/**
 * Pull a link key out of a URL fragment. Accepts the legacy 32-byte Ascon
 * key (64 hex chars) and the 64-byte AEGIS-256 key (128 hex chars).
 */
export function parseLinkKeyFragment(hash: string | null | undefined): string | undefined {
  if (!hash) return undefined
  const hex = (hash.startsWith('#') ? hash.slice(1) : hash).trim()
  if (!LINK_KEY_HEX_LENGTHS.includes(hex.length)) return undefined
  if (!/^[0-9a-fA-F]+$/.test(hex)) return undefined
  return hex.toLowerCase()
}

/**
 * True for a curve25519 key PEM. RSA PEMs carry "RSA" in their armor; the
 * Ed25519 and hybrid wrapping PEMs our generators emit do not, so the absence of "RSA"
 * is the discriminator — the same test `storage/meta.ts` uses on file keys.
 */
export function isCurveKey(pem: string): boolean {
  // Decide by the PEM armor label only. RSA keys carry "RSA" in the label
  // ("RSA PRIVATE KEY" / "RSA PUBLIC KEY"); the Ed25519 identity key and the
  // HOODIK WRAPPING key do not. Scanning the whole PEM is wrong — a large
  // hybrid X25519+ML-KEM wrapping key's random base64 body contains "RSA"
  // ~5% of the time, misrouting a curve key down the RSA path (link create /
  // decrypt then throws "Invalid key").
  const label = pem.match(/-----BEGIN ([^-]+)-----/)?.[1] ?? ''
  return !!pem && !label.toUpperCase().includes('RSA')
}

/**
 * Verify the owner's signature over the link's `file_id`. curve25519 owners
 * sign with Ed25519, RSA owners with RSA-PSS, so dispatch on the owner's key
 * type — otherwise a valid curve signature is reported as invalid.
 */
export async function verifyOwnerSignature(link: EncryptedAppLink): Promise<boolean> {
  if (link.owner_key_type === 'curve25519') {
    return cryptfns.ed25519.verify(link.file_id, link.signature, link.owner_pubkey)
  }
  return cryptfns.rsa.verify(link.signature, link.file_id, link.owner_pubkey)
}

/**
 * Unwrap the link key from the owner's own wrap of it, returning it as hex.
 *
 * RSA accounts stored it as an RSA encryption of the hex string; curve25519
 * accounts stored it as a hybrid wrap blob under the owner's wrapping key.
 */
export async function unwrapOwnLinkKey(encryptedLinkKey: string, kp: KeyPair): Promise<string> {
  const wrapPriv = kp.wrappingPrivate || kp.input
  if (!wrapPriv) {
    throw new Error('Cannot unwrap link key without a private key')
  }
  if (isCurveKey(wrapPriv)) {
    const keyBytes = await cryptfns.wrapping.unwrap(encryptedLinkKey, wrapPriv)
    return cryptfns.uint8.toHex(keyBytes)
  }
  return cryptfns.rsa.decryptMessage(kp, encryptedLinkKey)
}

/**
 * Take the encrypted link and decrypt it as its owner.
 */
export async function decryptOwnLink(link: EncryptedAppLink, kp: KeyPair): Promise<AppLink> {
  const link_key_hex = await unwrapOwnLinkKey(link.encrypted_link_key, kp)
  return decryptLink(link, link_key_hex)
}

/**
 * Take the encrypted link file and decrypt it
 */
export async function decryptLink(link: EncryptedAppLink, link_key_hex: string): Promise<AppLink> {
  const cipher = linkCipher(link)
  const link_key = cryptfns.uint8.fromHex(link_key_hex)
  assertLinkKeyLength(cipher, link_key)

  const name = await cryptfns.cipher.decryptString(cipher, link.encrypted_name, link_key)

  const thumbnail = link.encrypted_thumbnail
    ? await cryptfns.cipher.decryptString(cipher, link.encrypted_thumbnail, link_key)
    : undefined

  let key: Uint8Array | undefined
  if (link.encrypted_file_key) {
    const fileKeyHex = await cryptfns.cipher.decryptString(cipher, link.encrypted_file_key, link_key)
    key = cryptfns.uint8.fromHex(fileKeyHex)
  }

  return {
    ...link,
    name,
    thumbnail,
    link_key,
    link_key_hex,
    key
  }
}
