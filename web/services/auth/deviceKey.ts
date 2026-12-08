/**
 * Non-extractable AES-GCM key for the lock screen. IndexedDB can hold a
 * CryptoKey the page cannot export. A copy of the wrapped record is not
 * enough to open it.
 */

const DB_NAME = 'hoodik'
const STORE = 'keys'
const DEVICE_KEY_ID = 'lock-screen'

function subtle(): SubtleCrypto | null {
  try {
    return globalThis.crypto?.subtle ?? null
  } catch {
    return null
  }
}

export function webCryptoAvailable(): boolean {
  return typeof subtle()?.generateKey === 'function'
}

export function indexedDbAvailable(): boolean {
  try {
    return typeof indexedDB !== 'undefined' && indexedDB !== null
  } catch {
    return false
  }
}

function openDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    let request: IDBOpenDBRequest
    try {
      request = indexedDB.open(DB_NAME, 1)
    } catch (error) {
      reject(error)
      return
    }
    request.onupgradeneeded = () => {
      const db = request.result
      if (!db.objectStoreNames.contains(STORE)) {
        db.createObjectStore(STORE)
      }
    }
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error ?? new Error('indexedDB open failed'))
  })
}

function requestToPromise<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error ?? new Error('indexedDB request failed'))
  })
}

export async function lockScreenStorageAvailable(): Promise<boolean> {
  if (!webCryptoAvailable() || !indexedDbAvailable()) return false
  try {
    const db = await openDb()
    db.close()
    return true
  } catch {
    return false
  }
}

export async function loadDeviceKey(): Promise<CryptoKey | null> {
  const db = await openDb()
  try {
    const tx = db.transaction(STORE, 'readonly')
    const value = await requestToPromise(tx.objectStore(STORE).get(DEVICE_KEY_ID))
    return (value as CryptoKey | undefined) ?? null
  } finally {
    db.close()
  }
}

export async function saveDeviceKey(key: CryptoKey): Promise<void> {
  const db = await openDb()
  try {
    const tx = db.transaction(STORE, 'readwrite')
    await requestToPromise(tx.objectStore(STORE).put(key, DEVICE_KEY_ID))
  } finally {
    db.close()
  }
}

export async function deleteDeviceKey(): Promise<void> {
  if (!indexedDbAvailable()) return
  try {
    const db = await openDb()
    try {
      const tx = db.transaction(STORE, 'readwrite')
      await requestToPromise(tx.objectStore(STORE).delete(DEVICE_KEY_ID))
    } finally {
      db.close()
    }
  } catch {
    // Missing storage has nothing to delete.
  }
}

export async function loadOrCreateDeviceKey(): Promise<CryptoKey> {
  const existing = await loadDeviceKey()
  if (existing) return existing
  const cryptoSubtle = subtle()
  if (!cryptoSubtle) {
    throw new Error('Lock screen is not available in this browser.')
  }
  const key = await cryptoSubtle.generateKey({ name: 'AES-GCM', length: 256 }, false, [
    'encrypt',
    'decrypt'
  ])
  await saveDeviceKey(key)
  return key
}
