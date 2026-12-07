import { afterEach, describe, expect, it } from 'vitest'
import { createSafeStorage, safeLocalStorage, safeSessionStorage } from '../services/safe-storage'

interface MemoryStore {
  values: Map<string, string>
  getItem(key: string): string | null
  setItem(key: string, value: string): void
  removeItem(key: string): void
}

function mapStorage(): MemoryStore {
  const values = new Map<string, string>()
  return {
    values,
    getItem(key) {
      return values.has(key) ? (values.get(key) ?? null) : null
    },
    setItem(key, value) {
      values.set(key, value)
    },
    removeItem(key) {
      values.delete(key)
    }
  }
}

const insecure = () => {
  throw new Error('The operation is insecure')
}

describe('safe storage', () => {
  afterEach(() => {
    localStorage.removeItem('hoodik-safe-storage-test')
    sessionStorage.removeItem('hoodik-safe-storage-test')
  })

  it('reads and writes the real store when storage works', () => {
    const native = mapStorage()
    const safe = createSafeStorage(() => native)

    safe.setItem('locale', 'de')

    expect(native.values.get('locale')).toBe('de')
    expect(safe.getItem('locale')).toBe('de')
    expect(safe.persistent).toBe(true)

    safe.removeItem('locale')

    expect(safe.getItem('locale')).toBeNull()
    expect(native.values.has('locale')).toBe(false)
    expect(native.values.has('__hoodik_storage_probe__')).toBe(false)
  })

  it('does not throw when getItem throws', () => {
    const native = mapStorage()
    const safe = createSafeStorage(() => ({
      getItem(): string | null {
        throw new Error('The operation is insecure')
      },
      setItem(key, value) {
        native.setItem(key, value)
      },
      removeItem(key) {
        native.removeItem(key)
      }
    }))

    expect(() => safe.getItem('locale')).not.toThrow()
    expect(safe.getItem('locale')).toBeNull()
    expect(safe.persistent).toBe(false)
  })

  it('keeps the value in memory when setItem throws', () => {
    const native = mapStorage()
    const safe = createSafeStorage(() => ({
      getItem: (key) => native.getItem(key),
      setItem() {
        insecure()
      },
      removeItem: (key) => native.removeItem(key)
    }))

    expect(() => safe.setItem('locale', 'hr')).not.toThrow()
    expect(safe.getItem('locale')).toBe('hr')
    expect(native.values.has('locale')).toBe(false)
    expect(safe.persistent).toBe(false)

    safe.removeItem('locale')
    expect(safe.getItem('locale')).toBeNull()
  })

  it('falls back to memory when the store cannot be opened', () => {
    const throwing = createSafeStorage(() => {
      throw new Error('The operation is insecure')
    })

    throwing.setItem('lightMode', '1')
    expect(throwing.getItem('lightMode')).toBe('1')
    throwing.removeItem('lightMode')
    expect(throwing.getItem('lightMode')).toBeNull()
    expect(throwing.persistent).toBe(false)

    const missing = createSafeStorage(() => null)
    missing.setItem('locale', 'fr')
    expect(missing.getItem('locale')).toBe('fr')
    expect(missing.persistent).toBe(false)
  })

  it('uses the window stores for the shared helpers', () => {
    safeLocalStorage().setItem('hoodik-safe-storage-test', '1')
    safeSessionStorage().setItem('hoodik-safe-storage-test', '1')

    expect(localStorage.getItem('hoodik-safe-storage-test')).toBe('1')
    expect(sessionStorage.getItem('hoodik-safe-storage-test')).toBe('1')

    safeLocalStorage().removeItem('hoodik-safe-storage-test')
    safeSessionStorage().removeItem('hoodik-safe-storage-test')

    expect(localStorage.getItem('hoodik-safe-storage-test')).toBeNull()
    expect(sessionStorage.getItem('hoodik-safe-storage-test')).toBeNull()
  })
})
