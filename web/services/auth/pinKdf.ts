import { argon2id_derive, init } from '../cryptfns/wasm'

/**
 * Argon2id(PIN, salt) with fixed lock-screen parameters.
 * The bytes are AES-GCM additional data for the lock-screen wrap.
 */
export async function derivePinAad(pin: string, salt: Uint8Array): Promise<Uint8Array> {
  await init()
  const derived = argon2id_derive(pin, salt, 32)
  if (!derived) {
    throw new Error('Could not open the lock screen')
  }
  return derived instanceof Uint8Array ? derived : new Uint8Array(derived)
}
