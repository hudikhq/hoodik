import Api from '../api'
import * as cryptfns from '../cryptfns'
import * as logger from '!/logger'
import type { KeyPair, User } from 'types'

function uuidBytes(userId: string): Uint8Array | null {
  const hex = userId.replace(/-/g, '')
  if (hex.length !== 32 || !/^[0-9a-fA-F]+$/.test(hex)) {
    return null
  }
  return cryptfns.uint8.fromHex(hex)
}

/**
 * Publish this account's wrapping-key declaration when it is missing or no
 * longer matches the keys on the row. A failure here does not fail login.
 * The local wrapping key must already match the server row. RSA accounts
 * are skipped.
 */
export async function publishWrappingKeyBindingIfNeeded(
  user: User,
  keypair: KeyPair
): Promise<void> {
  try {
    if (keypair.keyType !== 'curve25519') {
      return
    }
    const identityPrivate = keypair.input
    const identityPublic = keypair.publicKey
    const wrappingPublic = keypair.wrappingPublic
    if (!identityPrivate || !identityPublic || !wrappingPublic || !user.id || !user.pubkey) {
      return
    }
    if (user.pubkey !== identityPublic) {
      return
    }
    if (user.wrapping_pubkey && user.wrapping_pubkey !== wrappingPublic) {
      return
    }
    const userId = uuidBytes(user.id)
    if (!userId) {
      return
    }
    if (user.wrapping_key_binding) {
      const current = await cryptfns.binding.verifyStored({
        userId,
        identityKeyPem: identityPublic,
        wrappingKeyPem: wrappingPublic,
        stored: user.wrapping_key_binding
      })
      if (current) {
        return
      }
    }
    const issuedAt = Math.floor(Date.now() / 1000)
    const signature = await cryptfns.binding.sign({
      userId,
      identityKeyPem: identityPublic,
      wrappingKeyPem: wrappingPublic,
      wrapAlg: cryptfns.binding.WRAP_ALG_X25519,
      issuedAt,
      identityPrivateKey: identityPrivate
    })
    const resp = await Api.post<{ issued_at: number; wrap_alg: string; signature: string }, User>(
      '/api/auth/wrapping-key-binding',
      undefined,
      {
        issued_at: issuedAt,
        wrap_alg: cryptfns.binding.WRAP_ALG_X25519,
        signature
      }
    )
    if (resp.body?.wrapping_key_binding) {
      user.wrapping_key_binding = resp.body.wrapping_key_binding
    }
  } catch (err) {
    logger.warn('[auth] wrapping key declaration was not published', err)
  }
}
