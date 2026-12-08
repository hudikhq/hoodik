import { describe, it, expect, beforeEach, vi } from 'vitest'
import { createPinia, setActivePinia } from 'pinia'

import * as cryptfns from '../../services/cryptfns'
import * as ed25519 from '../../services/cryptfns/ed25519'
import * as wrapping from '../../services/cryptfns/wrapping'
import * as envelope from '../../services/cryptfns/envelope'
import { encodeBundle } from '../../services/auth/bundle'
import * as pk from '../../services/auth/pk'
import {
  clearOpaqueAccounts,
  isOpaqueAccount,
  rememberOpaqueAccount,
  legacyPasswordDecision,
  LegacySignInRequired,
  OpaqueAccountRefused,
  SignInStartFailed,
  LEGACY_SIGN_IN_MESSAGE
} from '../../services/auth/opaqueAccounts'

const posts: Array<{ path: string; body: unknown }> = []

const SESSION = { device_id: 'dev1', expires_at: Date.now() + 3_600_000 }
const SERVER_KSF = { m_cost: 32 * 1024, t_cost: 4, p_cost: 2 }
const EXPORT_KEY = cryptfns.uint8.toBase64(new Uint8Array(32).fill(7))

type StartMode = 'opaque' | 'password' | 'incomplete' | 'unknown' | '404' | 'empty'

const control = vi.hoisted(() => ({ mode: 'opaque' as StartMode }))

vi.mock('../../services/api', () => {
  class ErrorResponse extends Error {
    status: number
    constructor(status: number) {
      super('fail')
      this.status = status
    }
  }
  return {
    default: {
      post: vi.fn(async (path: string, _query: unknown, body: unknown) => {
        posts.push({ path, body })
        if (path === '/api/auth/login/start') {
          if (control.mode === '404') throw new ErrorResponse(404)
          if (control.mode === 'empty') return { body: null }
          if (control.mode === 'password') return { body: { method: 'password' } }
          if (control.mode === 'incomplete')
            return { body: { method: 'opaque', login_id: 'only-id' } }
          if (control.mode === 'unknown') return { body: { method: 'other' } }
          return {
            body: {
              method: 'opaque',
              login_id: 'login-1',
              credential_response: 'srv-cred-resp',
              ksf: SERVER_KSF
            }
          }
        }
        if (path === '/api/auth/login/finish') {
          return { body: { user: opaqueUser, session: SESSION } }
        }
        if (path === '/api/auth/login') {
          return { body: { user: { email: 'legacy@test.com' }, session: SESSION } }
        }
        return { body: null }
      })
    },
    ErrorResponse
  }
})

vi.mock('../../services/cryptfns/opaque', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../../services/cryptfns/opaque')>()
  return {
    ...actual,
    clientLoginStart: vi.fn(async () => ({ message: 'login-req', state: 'login-st' })),
    clientLoginFinish: vi.fn(async () => ({
      finalization: 'fin',
      sessionKey: 'sk',
      exportKey: EXPORT_KEY
    }))
  }
})

let opaqueUser: Record<string, unknown> | null = null

function loginPosts() {
  return posts.filter((p) => p.path === '/api/auth/login')
}

describe('login method handling', () => {
  beforeEach(async () => {
    posts.length = 0
    control.mode = 'opaque'
    clearOpaqueAccounts()
    pk.clearRememberMe()
    setActivePinia(createPinia())

    const edPriv = await ed25519.generatePrivateKey()
    const edPub = await ed25519.publicFromPrivate(edPriv)
    const xPriv = await wrapping.generatePrivateKey()
    const xPub = await wrapping.publicFromPrivate(xPriv)
    const kek = await envelope.deriveKek(cryptfns.uint8.fromBase64(EXPORT_KEY))
    const env = await envelope.seal(
      kek,
      new TextEncoder().encode(encodeBundle({ identity: edPriv, wrapping: xPriv }))
    )
    opaqueUser = {
      id: '00000000-0000-0000-0000-000000000009',
      email: 'migrated@test.com',
      pubkey: edPub,
      wrapping_pubkey: xPub,
      fingerprint: await ed25519.fingerprint(edPub),
      key_type: 'curve25519',
      encrypted_private_key: env,
      security_version: 1,
      secret: false,
      created_at: 0,
      updated_at: 0
    }
  })

  async function attempt(extra: Record<string, unknown> = {}) {
    const { store: loginStore } = await import('../../services/auth/login')
    const { store: cryptoStore } = await import('../../services/crypto')
    return loginStore().withCredentials(cryptoStore(), {
      email: 'migrated@test.com',
      password: 'pw-123',
      ...extra
    })
  }

  it('remembers an account after an opaque login', async () => {
    const authenticated = await attempt()
    expect(authenticated.user.email).toBe('migrated@test.com')
    expect(isOpaqueAccount('migrated@test.com')).toBe(true)
    expect(isOpaqueAccount('MIGRATED@test.com')).toBe(true)
    expect(loginPosts()).toHaveLength(0)
  })

  it('does not send the password when login/start is missing', async () => {
    control.mode = '404'
    await expect(attempt()).rejects.toBeInstanceOf(SignInStartFailed)
    expect(loginPosts()).toHaveLength(0)
  })

  it('does not send the password when the opaque answer is incomplete', async () => {
    control.mode = 'incomplete'
    await expect(attempt()).rejects.toBeInstanceOf(SignInStartFailed)
    expect(loginPosts()).toHaveLength(0)
  })

  it('does not send the password when the method is unknown or the body is empty', async () => {
    control.mode = 'unknown'
    await expect(attempt()).rejects.toBeInstanceOf(SignInStartFailed)
    control.mode = 'empty'
    await expect(attempt()).rejects.toThrow('No response from login/start')
    expect(loginPosts()).toHaveLength(0)
  })

  it('asks before the older password method and then sends it', async () => {
    control.mode = 'password'
    await expect(attempt()).rejects.toBeInstanceOf(LegacySignInRequired)
    await expect(attempt()).rejects.toThrow(LEGACY_SIGN_IN_MESSAGE)
    expect(loginPosts()).toHaveLength(0)

    await expect(attempt({ allowLegacyPassword: true })).rejects.toThrow()
    expect(loginPosts()).toHaveLength(1)
    const body = loginPosts()[0].body as Record<string, unknown>
    expect(body.allowLegacyPassword).toBeUndefined()
    expect(body.password).toBe('pw-123')
  })

  it('never uses the older password method for a remembered account', async () => {
    control.mode = 'password'
    rememberOpaqueAccount('migrated@test.com')
    await expect(attempt({ allowLegacyPassword: true })).rejects.toBeInstanceOf(
      OpaqueAccountRefused
    )
    expect(loginPosts()).toHaveLength(0)
    expect(isOpaqueAccount('other@test.com')).toBe(false)
  })

  it('keeps remembered accounts separate per server origin', () => {
    rememberOpaqueAccount('ada@test.com', 'https://a.example')
    expect(isOpaqueAccount('ada@test.com', 'https://a.example')).toBe(true)
    expect(isOpaqueAccount('ada@test.com', 'https://b.example')).toBe(false)
  })

  it('refuses a remembered account on the older password change and confirms the rest', () => {
    expect(legacyPasswordDecision('ada@test.com', false)).toBe('confirm')
    expect(legacyPasswordDecision('ada@test.com', true)).toBe('send')
    rememberOpaqueAccount('ada@test.com')
    expect(legacyPasswordDecision('ada@test.com', true)).toBe('refuse')
    expect(legacyPasswordDecision('Ada@test.com', false)).toBe('refuse')
  })
})
