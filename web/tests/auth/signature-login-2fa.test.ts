import { describe, it, expect, beforeEach, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'

import * as pk from '../../services/auth/pk'
import { installFakeIndexedDb } from './fakeIndexedDb'
import { encodeBundle } from '../../services/auth/bundle'

vi.mock('../../services/auth/pinKdf', () => ({
  derivePinAad: async (pin: string, salt: Uint8Array) => {
    const pinBytes = new TextEncoder().encode(pin)
    const buf = new Uint8Array(pinBytes.length + salt.length)
    buf.set(pinBytes)
    buf.set(salt, pinBytes.length)
    return new Uint8Array(await crypto.subtle.digest('SHA-256', buf))
  }
}))
import * as ed25519 from '../../services/cryptfns/ed25519'
import * as wrapping from '../../services/cryptfns/wrapping'

import type { Authenticated, PrivateKeyLogin } from '../../types'

const PIN = '1234'
const DEVICE_ID = 'device-signature-2fa'

interface CapturedSignatureRequest {
  fingerprint: string
  signature: string
  timestamp: number
  nonce: string
  remember: boolean
  token?: string
}

let signatureBody: Authenticated | null = null
let captured: CapturedSignatureRequest[] = []

function twoFactorRequired(): Error {
  return Object.assign(new Error('two_factor_required'), {
    status: 401,
    body: { message: 'two_factor_required' }
  })
}

vi.mock('../../services/api', () => ({
  default: {
    post: vi.fn(async (path: string, _query?: unknown, body?: unknown) => {
      if (path === '/api/auth/self') {
        return { body: signatureBody }
      }
      if (path === '/api/auth/signature') {
        const request = body as CapturedSignatureRequest
        captured.push(request)
        if (!request.token) {
          throw twoFactorRequired()
        }
        return { body: signatureBody }
      }
      return { body: null }
    })
  },
  ErrorResponse: class {}
}))

async function curveMaterial() {
  const edPriv = await ed25519.generatePrivateKey()
  const edPub = await ed25519.publicFromPrivate(edPriv)
  const xPriv = await wrapping.generatePrivateKey()
  const fingerprint = await ed25519.fingerprint(edPub)
  const material = encodeBundle({ identity: edPriv, wrapping: xPriv })
  return { edPriv, edPub, fingerprint, material }
}

function authenticatedFor(fingerprint: string): Authenticated {
  return {
    user: {
      id: 'u1',
      email: 'sig-2fa@test.com',
      pubkey: 'EDPUB',
      fingerprint,
      created_at: 0,
      updated_at: 0,
      secret: true
    },
    session: {
      id: 's1',
      user_id: 'u1',
      device_id: DEVICE_ID,
      ip: '127.0.0.1',
      refresh: false,
      user_agent: 'test',
      created_at: 0,
      updated_at: 0,
      expires_at: Date.now() + 3_600_000
    }
  }
}

async function stores() {
  const { store: loginStore } = await import('../../services/auth/login')
  const { store: cryptoStore } = await import('../../services/crypto')
  return { login: loginStore(), crypto: cryptoStore() }
}

describe('signature login — two factor retry', () => {
  beforeEach(async () => {
    installFakeIndexedDb()
    setActivePinia(createPinia())
    await pk.clearPin()
    pk.clearRememberMe()
    signatureBody = null
    captured = []
  })

  it('a private-key retry sends the token on a freshly signed nonce', async () => {
    const acct = await curveMaterial()
    const { login, crypto } = await stores()
    signatureBody = authenticatedFor(acct.fingerprint)

    await expect(login.withPrivateKey(crypto, { privateKey: acct.material })).rejects.toMatchObject({
      body: { message: 'two_factor_required' }
    })

    const retry = { privateKey: acct.material, token: '654321' } as PrivateKeyLogin
    await login.withPrivateKey(crypto, retry)

    expect(captured).toHaveLength(2)
    expect(captured[0].token).toBeUndefined()
    expect(captured[1].token).toBe('654321')
    expect(captured[1].nonce).not.toBe(captured[0].nonce)
    expect(captured[1].nonce).toMatch(/^[0-9a-f]{32}$/)

    for (const req of captured) {
      const canonical = `${req.fingerprint}:${req.timestamp}:${req.nonce}`
      expect(await ed25519.verify(canonical, req.signature, acct.edPub)).toBe(true)
    }
  })

  it('a PIN retry sends the token on a freshly signed nonce', async () => {
    const acct = await curveMaterial()
    await pk.pinEncryptAndStore(acct.material, PIN, 'sig-2fa@test.com')
    const { login, crypto } = await stores()
    signatureBody = authenticatedFor(acct.fingerprint)

    const unlock = login.withPin as unknown as (
      store: unknown,
      pin: string,
      token?: string
    ) => Promise<unknown>

    await expect(unlock(crypto, PIN)).rejects.toMatchObject({
      body: { message: 'two_factor_required' }
    })
    await unlock(crypto, PIN, '654321')

    expect(captured).toHaveLength(2)
    expect(captured[1].token).toBe('654321')
    expect(captured[1].nonce).not.toBe(captured[0].nonce)
    const canonical = `${captured[1].fingerprint}:${captured[1].timestamp}:${captured[1].nonce}`
    expect(await ed25519.verify(canonical, captured[1].signature, acct.edPub)).toBe(true)
  })

  it('self() retries with the token on a freshly signed nonce', async () => {
    const acct = await curveMaterial()
    await pk.setRememberMe(acct.material, DEVICE_ID)
    const { login, crypto } = await stores()
    signatureBody = authenticatedFor(acct.fingerprint)

    const retry = login.self as unknown as (store: unknown, token?: string) => Promise<unknown>

    await expect(retry(crypto)).rejects.toMatchObject({
      body: { message: 'two_factor_required' }
    })
    await retry(crypto, '654321')

    expect(captured).toHaveLength(2)
    expect(captured[1].token).toBe('654321')
    expect(captured[1].nonce).not.toBe(captured[0].nonce)
    const canonical = `${captured[1].fingerprint}:${captured[1].timestamp}:${captured[1].nonce}`
    expect(await ed25519.verify(canonical, captured[1].signature, acct.edPub)).toBe(true)
  })
})
