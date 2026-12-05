import { describe, expect, it, vi } from 'vitest'
import type { Router } from 'vue-router'
import {
  CHUNK_RELOAD_STORAGE_KEY,
  CHUNK_RELOAD_WINDOW_MS,
  decideChunkReload,
  installChunkReload,
  isChunkLoadError,
  isChunkReloadFollowup,
  type ChunkReloadDeps,
  type ChunkReloadStorage
} from '../src/services/chunk-reload'

const firefox = new Error(
  'error loading dynamically imported module: http://localhost/assets/NotesView-old.js'
)
const chrome = new Error(
  'Failed to fetch dynamically imported module: http://localhost/assets/FileView-old.js'
)
const safari = new Error('Importing a module script failed.')
const css = new Error('Unable to preload CSS for /assets/app-old.css')

class MemoryStorage implements ChunkReloadStorage {
  values = new Map<string, string>()
  getItem(key: string) {
    return this.values.get(key) ?? null
  }
  setItem(key: string, value: string) {
    this.values.set(key, value)
  }
}

class ThrowingStorage implements ChunkReloadStorage {
  getItem(): string | null {
    throw new Error('sessionStorage blocked')
  }
  setItem(): void {
    throw new Error('sessionStorage blocked')
  }
}

function input(
  overrides: Partial<Parameters<typeof decideChunkReload>[0]> = {}
): Parameters<typeof decideChunkReload>[0] {
  return {
    error: firefox,
    targetPath: '/notes',
    currentHref: 'http://localhost/',
    now: 1_000_000,
    storage: new MemoryStorage(),
    ...overrides
  }
}

describe('isChunkLoadError', () => {
  it('matches Firefox, Chrome, and Safari dynamic import failures', () => {
    expect(isChunkLoadError(firefox)).toBe(true)
    expect(isChunkLoadError(chrome)).toBe(true)
    expect(isChunkLoadError(safari)).toBe(true)
    expect(isChunkLoadError(css)).toBe(true)
    expect(isChunkLoadError('error loading dynamically imported module')).toBe(true)
  })

  it('matches a disallowed MIME type and NS_ERROR_CORRUPTED_CONTENT', () => {
    const corrupted = new Error('blocked')
    corrupted.name = 'NS_ERROR_CORRUPTED_CONTENT'
    expect(isChunkLoadError(corrupted)).toBe(true)
    expect(
      isChunkLoadError('Loading module was blocked because of a disallowed MIME type ("").')
    ).toBe(true)
  })

  it('ignores unrelated failures', () => {
    expect(isChunkLoadError(new Error('Request failed'))).toBe(false)
    expect(isChunkLoadError('network down')).toBe(false)
    expect(isChunkLoadError(null)).toBe(false)
  })

  it('treats the unresolved-component error as a follow-up only while the guard is set', () => {
    const unresolved = new Error('Couldn\'t resolve component "default" at "/auth/pin/lock"')
    expect(isChunkLoadError(unresolved)).toBe(false)

    const storage = new MemoryStorage()
    expect(isChunkReloadFollowup(unresolved, storage, 2_000)).toBe(false)

    storage.setItem(CHUNK_RELOAD_STORAGE_KEY, '1000')
    expect(isChunkReloadFollowup(unresolved, storage, 2_000)).toBe(true)
    expect(isChunkReloadFollowup(unresolved, storage, 1000 + CHUNK_RELOAD_WINDOW_MS)).toBe(false)
    expect(isChunkReloadFollowup(new Error('Request failed'), storage, 2_000)).toBe(false)
    expect(isChunkReloadFollowup(unresolved, null, 2_000)).toBe(false)
  })
})

describe('decideChunkReload', () => {
  it('reloads to the target route and stores the guard on the first failure', () => {
    const storage = new MemoryStorage()
    const decision = decideChunkReload(input({ storage, now: 5_000 }))

    expect(decision).toEqual({ action: 'reload', url: 'http://localhost/notes' })
    expect(storage.getItem(CHUNK_RELOAD_STORAGE_KEY)).toBe('5000')
  })

  it('does not reload again inside the window and asks for a visible error', () => {
    const storage = new MemoryStorage()
    decideChunkReload(input({ storage, now: 5_000 }))
    const second = decideChunkReload(input({ storage, now: 5_000 + CHUNK_RELOAD_WINDOW_MS - 1 }))

    expect(second).toEqual({ action: 'notify' })
    expect(storage.getItem(CHUNK_RELOAD_STORAGE_KEY)).toBe('5000')
  })

  it('reloads again once the window has passed', () => {
    const storage = new MemoryStorage()
    decideChunkReload(input({ storage, now: 5_000 }))
    const later = decideChunkReload(input({ storage, now: 5_000 + CHUNK_RELOAD_WINDOW_MS }))

    expect(later).toEqual({ action: 'reload', url: 'http://localhost/notes' })
    expect(storage.getItem(CHUNK_RELOAD_STORAGE_KEY)).toBe(String(5_000 + CHUNK_RELOAD_WINDOW_MS))
  })

  it('does not reload when sessionStorage is unavailable', () => {
    expect(decideChunkReload(input({ storage: null }))).toEqual({ action: 'notify' })
    expect(decideChunkReload(input({ storage: new ThrowingStorage() }))).toEqual({
      action: 'notify'
    })
  })

  it('reloads the current url when the failure has no target route', () => {
    const decision = decideChunkReload(input({ targetPath: null }))
    expect(decision).toEqual({ action: 'reload', url: 'http://localhost/' })
  })

  it('ignores errors that are not chunk load failures', () => {
    const storage = new MemoryStorage()
    const decision = decideChunkReload(input({ error: new Error('nope'), storage }))
    expect(decision).toEqual({ action: 'ignore' })
    expect(storage.getItem(CHUNK_RELOAD_STORAGE_KEY)).toBeNull()
  })
})

function fakeRouter() {
  let onError: (error: unknown, to: { fullPath: string }) => void = () => {}
  let beforeEach: (to: { fullPath: string }) => void = () => {}
  const router = {
    beforeEach(guard: (to: { fullPath: string }) => void) {
      beforeEach = guard
    },
    afterEach() {},
    onError(handler: (error: unknown, to: { fullPath: string }) => void) {
      onError = handler
    }
  }
  return {
    router: router as unknown as Router,
    fireBefore: (path: string) => beforeEach({ fullPath: path }),
    fireError: (error: unknown, path: string) => onError(error, { fullPath: path })
  }
}

function harness(now = 10_000) {
  const storage = new MemoryStorage()
  const assigned: string[] = []
  const reloaded: string[] = []
  const notices: number[] = []
  const listeners = new Map<string, (event: Event) => void>()
  const deps: Partial<ChunkReloadDeps> = {
    now: () => now,
    storage: () => storage,
    currentHref: () => 'http://localhost/',
    assign: (url) => assigned.push(url),
    reload: () => reloaded.push('reload'),
    notify: () => notices.push(1),
    listen: (type, handler) => listeners.set(type, handler)
  }
  return { storage, assigned, reloaded, notices, listeners, deps }
}

describe('installChunkReload', () => {
  it('reloads to the router target from router.onError', () => {
    const { router, fireError } = fakeRouter()
    const bag = harness()
    installChunkReload(router, bag.deps)

    fireError(firefox, '/account')

    expect(bag.assigned).toEqual(['http://localhost/account'])
    expect(bag.notices).toEqual([])
    expect(bag.storage.getItem(CHUNK_RELOAD_STORAGE_KEY)).toBe('10000')
  })

  it('handles vite:preloadError by preventing the throw and reloading the pending route', () => {
    const { router, fireBefore } = fakeRouter()
    const bag = harness()
    installChunkReload(router, bag.deps)
    fireBefore('/notes')

    const event = new Event('vite:preloadError', { cancelable: true })
    ;(event as Event & { payload?: unknown }).payload = firefox
    bag.listeners.get('vite:preloadError')?.(event)

    expect(event.defaultPrevented).toBe(true)
    expect(bag.assigned).toEqual(['http://localhost/notes'])
  })

  it('treats a vite event and a router error in the same turn as one reload', async () => {
    const { router, fireBefore, fireError } = fakeRouter()
    const bag = harness()
    installChunkReload(router, bag.deps)
    fireBefore('/notes')

    const event = new Event('vite:preloadError', { cancelable: true })
    ;(event as Event & { payload?: unknown }).payload = firefox
    bag.listeners.get('vite:preloadError')?.(event)
    fireError(firefox, '/notes')

    expect(bag.assigned).toEqual(['http://localhost/notes'])
    expect(bag.notices).toEqual([])

    await vi.waitFor(() => {
      expect(bag.assigned).toEqual(['http://localhost/notes'])
    })
  })

  it('shows the error instead of reloading when the guard is already set', async () => {
    const { router, fireError } = fakeRouter()
    const bag = harness()
    installChunkReload(router, bag.deps)

    fireError(chrome, '/share/public')
    await Promise.resolve()
    fireError(safari, '/share/public')

    expect(bag.assigned).toEqual(['http://localhost/share/public'])
    expect(bag.notices).toEqual([1])
  })

  it('does not reload when sessionStorage throws', () => {
    const { router, fireError } = fakeRouter()
    const bag = harness()
    bag.deps.storage = () => new ThrowingStorage()
    installChunkReload(router, bag.deps)

    fireError(firefox, '/notes')

    expect(bag.assigned).toEqual([])
    expect(bag.reloaded).toEqual([])
    expect(bag.notices).toEqual([1])
  })
})
