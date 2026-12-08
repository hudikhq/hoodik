import { describe, it, expect, beforeEach, vi } from 'vitest'

import * as pk from '../../services/auth/pk'
import * as aes from '../../services/cryptfns/aes'
import { loadDeviceKey } from '../../services/auth/deviceKey'
import { installFakeIndexedDb, removeFakeIndexedDb } from './fakeIndexedDb'

vi.mock('../../services/auth/pinKdf', () => ({
  derivePinAad: async (pin: string, salt: Uint8Array) => {
    const pinBytes = new TextEncoder().encode(pin)
    const buf = new Uint8Array(pinBytes.length + salt.length)
    buf.set(pinBytes)
    buf.set(salt, pinBytes.length)
    return new Uint8Array(await crypto.subtle.digest('SHA-256', buf))
  }
}))

const PIN = '123456'
const SHORT_PIN = '1234'

describe('lock screen store', () => {
  beforeEach(async () => {
    installFakeIndexedDb()
    await pk.clearPin()
  })

  it('stores a v2 record under a non-extractable device key', async () => {
    await pk.pinEncryptAndStore('bundle-v2', PIN, 'ada@test.com')

    const stored = pk.getPin()
    expect(stored).toMatchObject({ v: 2 })
    expect(typeof stored).toBe('object')
    expect(pk.getPinEmail()).toBe('ada@test.com')

    const key = await loadDeviceKey()
    expect(key).not.toBeNull()
    expect(key?.extractable).toBe(false)
    expect(key?.algorithm).toMatchObject({ name: 'AES-GCM' })

    expect(await pk.getPinAndDecrypt(PIN)).toBe('bundle-v2')
  })

  it('rejects a different pin and leaves the record in place', async () => {
    await pk.pinEncryptAndStore('bundle-v2', PIN, 'ada@test.com')
    await expect(pk.getPinAndDecrypt('000000')).rejects.toThrow('Could not unlock the lock screen')
    expect(pk.getPin()).toMatchObject({ v: 2 })
    expect(await pk.getPinAndDecrypt(PIN)).toBe('bundle-v2')
  })

  it('still accepts a short pin that was already stored', async () => {
    await pk.pinEncryptAndStore('legacy-length', SHORT_PIN, 'ada@test.com')
    expect(await pk.getPinAndDecrypt(SHORT_PIN)).toBe('legacy-length')
  })

  it('opens a previous record once and replaces it', async () => {
    const previous = await aes.encryptString('old-bundle', SHORT_PIN)
    const lscache = await import('lscache')
    lscache.set('PIN_SAVE_PRIVATE_KEY', previous)
    lscache.set('PIN_SAVE_PRIVATE_KEY_EMAIL', 'ada@test.com')
    expect(typeof pk.getPin()).toBe('string')

    expect(await pk.getPinAndDecrypt(SHORT_PIN)).toBe('old-bundle')
    expect(pk.getPin()).toMatchObject({ v: 2 })
    expect(await pk.getPinAndDecrypt(SHORT_PIN)).toBe('old-bundle')
  })

  it('does not store a new record when IndexedDB is missing', async () => {
    removeFakeIndexedDb()
    await expect(pk.pinEncryptAndStore('bundle-v2', PIN, 'ada@test.com')).rejects.toBeInstanceOf(
      pk.LockScreenUnavailable
    )
    expect(pk.hasPin()).toBe(false)
  })

  it('drops a previous record when it cannot be rewritten', async () => {
    const previous = await aes.encryptString('old-bundle', SHORT_PIN)
    const lscache = await import('lscache')
    lscache.set('PIN_SAVE_PRIVATE_KEY', previous)
    lscache.set('PIN_SAVE_PRIVATE_KEY_EMAIL', 'ada@test.com')
    removeFakeIndexedDb()

    expect(await pk.getPinAndDecrypt(SHORT_PIN)).toBe('old-bundle')
    expect(pk.hasPin()).toBe(false)
  })

  it('clear removes the record and the device key', async () => {
    await pk.pinEncryptAndStore('bundle-v2', PIN, 'ada@test.com')
    const saved = pk.getPin()
    await pk.clearPin()
    expect(pk.hasPin()).toBe(false)
    expect(await loadDeviceKey()).toBeNull()

    const lscache = await import('lscache')
    lscache.set('PIN_SAVE_PRIVATE_KEY', saved)
    await expect(pk.getPinAndDecrypt(PIN)).rejects.toThrow('Could not unlock the lock screen')
  })
})
