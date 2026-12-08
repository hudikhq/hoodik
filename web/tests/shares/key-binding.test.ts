import { beforeEach, describe, expect, it } from 'vitest'

import * as cryptfns from '../../services/cryptfns'
import * as shareCrypto from '../../services/shares/crypto'
import type { KeyTransitionRef } from '../../types/shares'

const USER_ID = '00000000-0000-4000-8000-0000000000aa'

function uuidBytes(id: string): Uint8Array {
  return cryptfns.uint8.fromHex(id.replace(/-/g, ''))
}

async function curveIdentity() {
  const privateKey = await cryptfns.ed25519.generatePrivateKey()
  const publicKey = await cryptfns.ed25519.publicFromPrivate(privateKey)
  return { privateKey, publicKey }
}

async function wrappingPair() {
  const privateKey = await cryptfns.wrapping.generatePrivateKey()
  const publicKey = await cryptfns.wrapping.publicFromPrivate(privateKey)
  return { privateKey, publicKey }
}

async function signedDeclaration(args: {
  userId?: string
  identityPrivate: string
  identityPublic: string
  wrappingPublic: string
  issuedAt?: number
}): Promise<string> {
  const issuedAt = args.issuedAt ?? 1_700_000_100
  const signature = await cryptfns.binding.sign({
    userId: uuidBytes(args.userId ?? USER_ID),
    identityKeyPem: args.identityPublic,
    wrappingKeyPem: args.wrappingPublic,
    wrapAlg: cryptfns.binding.WRAP_ALG_X25519,
    issuedAt,
    identityPrivateKey: args.identityPrivate
  })
  return `v1.${issuedAt}.${cryptfns.binding.WRAP_ALG_X25519}.${signature}`
}

describe('wrap for recipient declaration', () => {
  beforeEach(() => {
    shareCrypto.clearUnverifiedWrappingKeys()
  })

  it('wraps when no declaration is present and marks the key unverified', async () => {
    const identity = await curveIdentity()
    const wrapping = await wrappingPair()
    const fileKey = await cryptfns.aes.generateKey()
    const fileKeyHex = cryptfns.uint8.toHex(fileKey)

    const blob = await shareCrypto.wrapForRecipient(fileKeyHex, {
      user_id: USER_ID,
      pubkey: identity.publicKey,
      key_type: 'curve25519',
      wrapping_pubkey: wrapping.publicKey
    })

    expect(await cryptfns.wrapping.unwrap(blob, wrapping.privateKey)).toEqual(fileKey)
    expect(shareCrypto.unverifiedWrappingKeyIds()).toEqual([USER_ID])
  })

  it('wraps when the declaration matches the wrapping key', async () => {
    const identity = await curveIdentity()
    const wrapping = await wrappingPair()
    const stored = await signedDeclaration({
      identityPrivate: identity.privateKey,
      identityPublic: identity.publicKey,
      wrappingPublic: wrapping.publicKey
    })
    const fileKey = await cryptfns.aes.generateKey()
    const fileKeyHex = cryptfns.uint8.toHex(fileKey)

    const blob = await shareCrypto.wrapForRecipient(fileKeyHex, {
      user_id: USER_ID,
      pubkey: identity.publicKey,
      key_type: 'curve25519',
      wrapping_pubkey: wrapping.publicKey,
      wrapping_key_binding: stored
    })

    expect(await cryptfns.wrapping.unwrap(blob, wrapping.privateKey)).toEqual(fileKey)
    expect(shareCrypto.unverifiedWrappingKeyIds()).toEqual([])
  })

  it('stops when the declaration was signed by a different identity', async () => {
    const identity = await curveIdentity()
    const other = await curveIdentity()
    const wrapping = await wrappingPair()
    const stored = await signedDeclaration({
      identityPrivate: other.privateKey,
      identityPublic: other.publicKey,
      wrappingPublic: wrapping.publicKey
    })

    await expect(
      shareCrypto.wrapForRecipient(cryptfns.uint8.toHex(await cryptfns.aes.generateKey()), {
        user_id: USER_ID,
        pubkey: identity.publicKey,
        key_type: 'curve25519',
        wrapping_pubkey: wrapping.publicKey,
        wrapping_key_binding: stored
      })
    ).rejects.toThrow("This recipient's wrapping key declaration does not match their signing key.")
  })

  it('stops when a declaration is present but the account id is missing', async () => {
    const identity = await curveIdentity()
    const wrapping = await wrappingPair()
    const stored = await signedDeclaration({
      identityPrivate: identity.privateKey,
      identityPublic: identity.publicKey,
      wrappingPublic: wrapping.publicKey
    })

    await expect(
      shareCrypto.wrapForRecipient(cryptfns.uint8.toHex(await cryptfns.aes.generateKey()), {
        pubkey: identity.publicKey,
        key_type: 'curve25519',
        wrapping_pubkey: wrapping.publicKey,
        wrapping_key_binding: stored
      })
    ).rejects.toThrow("This recipient's wrapping key declaration could not be checked.")
  })

  it('stops when the declaration does not parse', async () => {
    const identity = await curveIdentity()
    const wrapping = await wrappingPair()

    await expect(
      shareCrypto.wrapForRecipient(cryptfns.uint8.toHex(await cryptfns.aes.generateKey()), {
        user_id: USER_ID,
        pubkey: identity.publicKey,
        key_type: 'curve25519',
        wrapping_pubkey: wrapping.publicKey,
        wrapping_key_binding: 'not-a-declaration'
      })
    ).rejects.toThrow("This recipient's wrapping key declaration does not match their signing key.")
  })

  it('accepts a key transition whose new wrapping key matches', async () => {
    const old = await curveIdentity()
    const next = await curveIdentity()
    const wrapping = await wrappingPair()
    const issuedAt = 1_700_000_200
    const signatures = await cryptfns.transition.sign({
      userId: uuidBytes(USER_ID),
      oldKeyType: 'curve25519',
      oldKeyPem: old.publicKey,
      oldFingerprint: await cryptfns.ed25519.fingerprint(old.publicKey),
      newIdentityKeyPem: next.publicKey,
      newWrappingKeyPem: wrapping.publicKey,
      newFingerprint: await cryptfns.ed25519.fingerprint(next.publicKey),
      issuedAt: BigInt(issuedAt),
      oldPrivateKey: old.privateKey,
      newIdentityPrivateKey: next.privateKey
    })
    const transition: KeyTransitionRef = {
      old_key_pem: old.publicKey,
      old_key_type: 'curve25519',
      old_fingerprint: await cryptfns.ed25519.fingerprint(old.publicKey),
      new_identity_key_pem: next.publicKey,
      new_wrapping_key_pem: wrapping.publicKey,
      new_fingerprint: await cryptfns.ed25519.fingerprint(next.publicKey),
      old_signature: signatures.oldSignature,
      new_signature: signatures.newSignature,
      issued_at: issuedAt
    }
    const fileKey = await cryptfns.aes.generateKey()

    const blob = await shareCrypto.wrapForRecipient(cryptfns.uint8.toHex(fileKey), {
      user_id: USER_ID,
      pubkey: next.publicKey,
      key_type: 'curve25519',
      wrapping_pubkey: wrapping.publicKey,
      key_transition: transition
    })

    expect(await cryptfns.wrapping.unwrap(blob, wrapping.privateKey)).toEqual(fileKey)
    expect(shareCrypto.unverifiedWrappingKeyIds()).toEqual([])
  })

  it('stops when a key transition names a different wrapping key', async () => {
    const old = await curveIdentity()
    const next = await curveIdentity()
    const declared = await wrappingPair()
    const current = await wrappingPair()
    const issuedAt = 1_700_000_200
    const signatures = await cryptfns.transition.sign({
      userId: uuidBytes(USER_ID),
      oldKeyType: 'curve25519',
      oldKeyPem: old.publicKey,
      oldFingerprint: await cryptfns.ed25519.fingerprint(old.publicKey),
      newIdentityKeyPem: next.publicKey,
      newWrappingKeyPem: declared.publicKey,
      newFingerprint: await cryptfns.ed25519.fingerprint(next.publicKey),
      issuedAt: BigInt(issuedAt),
      oldPrivateKey: old.privateKey,
      newIdentityPrivateKey: next.privateKey
    })
    const transition: KeyTransitionRef = {
      old_key_pem: old.publicKey,
      old_key_type: 'curve25519',
      old_fingerprint: await cryptfns.ed25519.fingerprint(old.publicKey),
      new_identity_key_pem: next.publicKey,
      new_wrapping_key_pem: declared.publicKey,
      new_fingerprint: await cryptfns.ed25519.fingerprint(next.publicKey),
      old_signature: signatures.oldSignature,
      new_signature: signatures.newSignature,
      issued_at: issuedAt
    }

    await expect(
      shareCrypto.wrapForRecipient(cryptfns.uint8.toHex(await cryptfns.aes.generateKey()), {
        user_id: USER_ID,
        pubkey: next.publicKey,
        key_type: 'curve25519',
        wrapping_pubkey: current.publicKey,
        key_transition: transition
      })
    ).rejects.toThrow("This recipient's key change does not match their wrapping key.")
  })
})
