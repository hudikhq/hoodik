import * as lscache from 'lscache'
import * as cryptfns from '../cryptfns'
import { derivePinAad } from './pinKdf'
import {
  deleteDeviceKey,
  loadDeviceKey,
  loadOrCreateDeviceKey,
  lockScreenStorageAvailable
} from './deviceKey'

const REMEMBER_ME_PRIVATE_KEY = 'REMEMBER_ME_PRIVATE_KEY'
const PIN_SAVE_PRIVATE_KEY = 'PIN_SAVE_PRIVATE_KEY'
const PIN_SAVE_PRIVATE_KEY_EMAIL = 'PIN_SAVE_PRIVATE_KEY_EMAIL'

/**
 * Clear the private key stored for the remember me feature
 */
export function clearRememberMe() {
  if (hasRememberMe()) {
    lscache.remove(REMEMBER_ME_PRIVATE_KEY)
  }
}

/**
 * Do we have the private key stored for the remember me feature?
 */
export function hasRememberMe() {
  return !!lscache.get(REMEMBER_ME_PRIVATE_KEY)
}

/**
 * Decrypt the stored remember-me material. Returns the raw private material —
 * an RSA PEM for legacy accounts, a `v1|ed:|x:` bundle for curve25519 accounts.
 * The caller verifies it against the authenticated user's fingerprint, since
 * that derivation differs per key type.
 */
export async function getRememberMe(deviceId: string): Promise<string | null> {
  const encrypted = lscache.get(REMEMBER_ME_PRIVATE_KEY) || null

  if (!encrypted) {
    return null
  }

  const material = await cryptfns.aes.decryptString(encrypted, deviceId)

  if (!material) {
    clearRememberMe()
    return null
  }

  return material
}

/**
 * Encrypt and set remember me key in localStorage
 */
export async function setRememberMe(privateKey: string, deviceId: string) {
  lscache.set(REMEMBER_ME_PRIVATE_KEY, await cryptfns.aes.encryptString(privateKey, deviceId))
}

/**
 * New lock-screen PINs are at least this long. A PIN that is already stored
 * keeps working as long as it is in the current format.
 */
export const MIN_LOCK_PIN_LENGTH = 6

const SALT_BYTES = 16
const NONCE_BYTES = 12

/**
 * v2 lock-screen record. `wrappedBundle` is AES-GCM under the device key,
 * with Argon2id(PIN, salt) as additional data. `salt` and `nonce` are base64.
 */
export interface PinRecordV2 {
  v: 2
  salt: string
  nonce: string
  wrappedBundle: string
}

/**
 * The stored lock-screen record cannot be used any more: it is in an older
 * format, it cannot be read, or its device key is gone. The record has been
 * cleared. The caller sends the user straight to the normal sign-in.
 */
export class LockScreenReset extends Error {
  constructor() {
    super('The lock screen was reset.')
    this.name = 'LockScreenReset'
  }
}

export class LockScreenUnavailable extends Error {
  constructor() {
    super('Lock screen is not available in this browser.')
    this.name = 'LockScreenUnavailable'
  }
}

/**
 * Get email of the user who has stored private key and encrypted it with a pin
 */
export function getPinEmail(): string | null {
  return lscache.get(PIN_SAVE_PRIVATE_KEY_EMAIL)
}

/**
 * The stored lock-screen record as it is in storage. A string is an older
 * format that {@link hasPin} and {@link getPinAndDecrypt} clear.
 */
export function getPin(): string | PinRecordV2 | null {
  return lscache.get(PIN_SAVE_PRIVATE_KEY) || null
}

/**
 * Do we have private key encrypted with the pin?
 */
export function hasPin(): boolean {
  const stored = getPin()

  if (!stored) {
    return false
  }

  if (isPinRecordV2(stored)) {
    return true
  }

  // Anything that is not the current record format is dropped.
  dropPinRecord()
  void deleteDeviceKey().catch(() => undefined)
  return false
}

export async function lockScreenAvailable(): Promise<boolean> {
  return lockScreenStorageAvailable()
}

function isPinRecordV2(value: unknown): value is PinRecordV2 {
  if (!value || typeof value !== 'object') return false
  const record = value as PinRecordV2
  return (
    record.v === 2 &&
    typeof record.salt === 'string' &&
    typeof record.nonce === 'string' &&
    typeof record.wrappedBundle === 'string'
  )
}

/**
 * Remove the private key that was encrypted with a pin (for quick login).
 * Drops both record formats and the device key.
 */
export async function clearPin(): Promise<void> {
  lscache.remove(PIN_SAVE_PRIVATE_KEY)
  lscache.remove(PIN_SAVE_PRIVATE_KEY_EMAIL)
  await deleteDeviceKey()
}

function dropPinRecord(): void {
  lscache.remove(PIN_SAVE_PRIVATE_KEY)
  lscache.remove(PIN_SAVE_PRIVATE_KEY_EMAIL)
}

async function wrapWithDeviceKey(material: string, pin: string): Promise<PinRecordV2> {
  const salt = crypto.getRandomValues(new Uint8Array(SALT_BYTES))
  const nonce = crypto.getRandomValues(new Uint8Array(NONCE_BYTES))
  const aad = await derivePinAad(pin, salt)
  const key = await loadOrCreateDeviceKey()
  const wrapped = await crypto.subtle.encrypt(
    { name: 'AES-GCM', iv: nonce, additionalData: aad },
    key,
    new TextEncoder().encode(material)
  )
  return {
    v: 2,
    salt: cryptfns.uint8.toBase64(salt),
    nonce: cryptfns.uint8.toBase64(nonce),
    wrappedBundle: cryptfns.uint8.toBase64(new Uint8Array(wrapped))
  }
}

/**
 * Store the private material for the lock screen.
 * Refuses when IndexedDB or WebCrypto cannot hold a device key.
 */
export async function pinEncryptAndStore(material: string, pin: string, email: string) {
  if (!(await lockScreenAvailable())) {
    throw new LockScreenUnavailable()
  }
  const record = await wrapWithDeviceKey(material, pin)
  lscache.set(PIN_SAVE_PRIVATE_KEY, record)
  lscache.set(PIN_SAVE_PRIVATE_KEY_EMAIL, email)
  clearRememberMe()
}

async function reset(): Promise<never> {
  await clearPin()
  throw new LockScreenReset()
}

async function openV2(record: PinRecordV2, pin: string): Promise<string> {
  const key = await loadDeviceKey().catch(() => null)
  if (!key) {
    return reset()
  }

  let aad: Uint8Array
  try {
    aad = await derivePinAad(pin, cryptfns.uint8.fromBase64(record.salt))
  } catch {
    return reset()
  }

  try {
    const plain = await crypto.subtle.decrypt(
      {
        name: 'AES-GCM',
        iv: cryptfns.uint8.fromBase64(record.nonce),
        additionalData: aad
      },
      key,
      cryptfns.uint8.fromBase64(record.wrappedBundle)
    )
    return new TextDecoder().decode(plain)
  } catch {
    throw new Error('Could not unlock the lock screen')
  }
}

/**
 * Open the stored private material with the PIN. A wrong PIN is an error and
 * leaves the record in place. A record in an older format, one that cannot
 * be read, or one whose device key is gone is cleared and reported as
 * {@link LockScreenReset}.
 */
export async function getPinAndDecrypt(pin: string): Promise<string> {
  const stored = getPin()

  if (!stored) {
    throw new Error('No encrypted private key found')
  }

  if (!isPinRecordV2(stored)) {
    return reset()
  }

  return openV2(stored, pin)
}
