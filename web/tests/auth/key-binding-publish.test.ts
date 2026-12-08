import { beforeEach, describe, expect, it, vi } from 'vitest'

import * as cryptfns from '../../services/cryptfns'
import type { KeyPair, User } from '../../types'

const posts: Array<{ path: string; body: unknown }> = []

vi.mock('../../services/api', () => ({
  default: {
    post: vi.fn(async (path: string, _query: unknown, body: unknown) => {
      posts.push({ path, body })
      const payload = body as { issued_at: number; wrap_alg: string; signature: string }
      return {
        body: {
          wrapping_key_binding: `v1.${payload.issued_at}.${payload.wrap_alg}.${payload.signature}`
        }
      }
    })
  }
}))

const USER_ID = '00000000-0000-4000-8000-0000000000bb'

function user(partial: Partial<User>): User {
  return {
    id: USER_ID,
    email: 'ada@example.com',
    pubkey: '',
    fingerprint: 'fp',
    created_at: 0,
    updated_at: 0,
    secret: false,
    key_type: 'curve25519',
    ...partial
  }
}

describe('publish wrapping key declaration', () => {
  beforeEach(() => {
    posts.length = 0
  })

  it('publishes when the declaration is missing and the local key matches', async () => {
    const identityPrivate = await cryptfns.ed25519.generatePrivateKey()
    const identityPublic = await cryptfns.ed25519.publicFromPrivate(identityPrivate)
    const wrappingPrivate = await cryptfns.wrapping.generatePrivateKey()
    const wrappingPublic = await cryptfns.wrapping.publicFromPrivate(wrappingPrivate)
    const account = user({ pubkey: identityPublic, wrapping_pubkey: wrappingPublic })
    const keypair = {
      input: identityPrivate,
      publicKey: identityPublic,
      keyType: 'curve25519',
      wrappingPublic
    } as KeyPair

    const { publishWrappingKeyBindingIfNeeded } = await import('../../services/auth/keyBinding')
    await publishWrappingKeyBindingIfNeeded(account, keypair)

    expect(posts).toHaveLength(1)
    expect(posts[0].path).toBe('/api/auth/wrapping-key-binding')
    expect(account.wrapping_key_binding?.startsWith('v1.')).toBe(true)
    const ok = await cryptfns.binding.verifyStored({
      userId: cryptfns.uint8.fromHex(USER_ID.replace(/-/g, '')),
      identityKeyPem: identityPublic,
      wrappingKeyPem: wrappingPublic,
      stored: account.wrapping_key_binding as string
    })
    expect(ok).toBe(true)
  })

  it('does not publish again when the stored declaration still matches', async () => {
    const identityPrivate = await cryptfns.ed25519.generatePrivateKey()
    const identityPublic = await cryptfns.ed25519.publicFromPrivate(identityPrivate)
    const wrappingPrivate = await cryptfns.wrapping.generatePrivateKey()
    const wrappingPublic = await cryptfns.wrapping.publicFromPrivate(wrappingPrivate)
    const signature = await cryptfns.binding.sign({
      userId: cryptfns.uint8.fromHex(USER_ID.replace(/-/g, '')),
      identityKeyPem: identityPublic,
      wrappingKeyPem: wrappingPublic,
      wrapAlg: cryptfns.binding.WRAP_ALG_X25519,
      issuedAt: 1_700_000_300,
      identityPrivateKey: identityPrivate
    })
    const account = user({
      pubkey: identityPublic,
      wrapping_pubkey: wrappingPublic,
      wrapping_key_binding: `v1.1700000300.x25519.${signature}`
    })
    const keypair = {
      input: identityPrivate,
      publicKey: identityPublic,
      keyType: 'curve25519',
      wrappingPublic
    } as KeyPair

    const { publishWrappingKeyBindingIfNeeded } = await import('../../services/auth/keyBinding')
    await publishWrappingKeyBindingIfNeeded(account, keypair)

    expect(posts).toHaveLength(0)
  })

  it('does not publish when the local wrapping key differs from the server row', async () => {
    const identityPrivate = await cryptfns.ed25519.generatePrivateKey()
    const identityPublic = await cryptfns.ed25519.publicFromPrivate(identityPrivate)
    const local = await cryptfns.wrapping.publicFromPrivate(
      await cryptfns.wrapping.generatePrivateKey()
    )
    const server = await cryptfns.wrapping.publicFromPrivate(
      await cryptfns.wrapping.generatePrivateKey()
    )
    const account = user({ pubkey: identityPublic, wrapping_pubkey: server })
    const keypair = {
      input: identityPrivate,
      publicKey: identityPublic,
      keyType: 'curve25519',
      wrappingPublic: local
    } as KeyPair

    const { publishWrappingKeyBindingIfNeeded } = await import('../../services/auth/keyBinding')
    await publishWrappingKeyBindingIfNeeded(account, keypair)

    expect(posts).toHaveLength(0)
    expect(account.wrapping_key_binding).toBeUndefined()
  })

  it('does not publish for an rsa account', async () => {
    const kp = await cryptfns.rsa.generateKeyPair()
    const account = user({
      pubkey: kp.publicKey as string,
      key_type: 'rsa',
      wrapping_pubkey: null
    })

    const { publishWrappingKeyBindingIfNeeded } = await import('../../services/auth/keyBinding')
    await publishWrappingKeyBindingIfNeeded(account, { ...kp, keyType: 'rsa' })

    expect(posts).toHaveLength(0)
  })
})
