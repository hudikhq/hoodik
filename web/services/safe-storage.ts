/**
 * Browser storage that does not throw.
 *
 * A cookie block or a locked-down private window can make localStorage and
 * sessionStorage throw SecurityError, or leave localStorage null. Reads and
 * writes then use an in-memory map for this page load. When the real store
 * works, every call hits it and the key names stay the same.
 *
 * `persistent` is false when the browser store cannot finish a read plus a
 * write. The stale-chunk guard treats that as "no store": a memory stamp
 * would not survive the reload it triggered, and the tab would reload again.
 */
export interface SafeStorage {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
  readonly persistent: boolean
}

interface StorageLike {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

const PROBE_KEY = '__hoodik_storage_probe__'

function probe(storage: StorageLike): boolean {
  let previous: string | null
  try {
    previous = storage.getItem(PROBE_KEY)
  } catch {
    return false
  }

  try {
    storage.setItem(PROBE_KEY, '1')
  } catch {
    return false
  }

  try {
    if (previous === null) storage.removeItem(PROBE_KEY)
    else storage.setItem(PROBE_KEY, previous)
  } catch {
    return false
  }

  return true
}

export function createSafeStorage(readNative: () => StorageLike | null): SafeStorage {
  const memory = new Map<string, string>()
  let persistent: boolean | null = null

  function read(): StorageLike | null {
    try {
      const storage = readNative()
      if (!storage) return null
      return storage
    } catch {
      return null
    }
  }

  return {
    get persistent() {
      if (persistent !== null) return persistent
      const storage = read()
      persistent = storage ? probe(storage) : false
      return persistent
    },

    getItem(key) {
      if (memory.has(key)) return memory.get(key) ?? null

      const storage = read()
      if (!storage) return null

      try {
        return storage.getItem(key)
      } catch {
        return null
      }
    },

    setItem(key, value) {
      const storage = read()
      if (!storage) {
        memory.set(key, value)
        persistent = false
        return
      }

      try {
        storage.setItem(key, value)
        memory.delete(key)
      } catch {
        memory.set(key, value)
        persistent = false
      }
    },

    removeItem(key) {
      memory.delete(key)
      const storage = read()
      if (!storage) return

      try {
        storage.removeItem(key)
      } catch {
        // The in-memory copy is already gone.
      }
    }
  }
}

let localStore: SafeStorage | undefined
let sessionStore: SafeStorage | undefined

export function safeLocalStorage(): SafeStorage {
  if (!localStore) localStore = createSafeStorage(() => window.localStorage)
  return localStore
}

export function safeSessionStorage(): SafeStorage {
  if (!sessionStore) sessionStore = createSafeStorage(() => window.sessionStorage)
  return sessionStore
}
