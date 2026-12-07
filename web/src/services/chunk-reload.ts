import type { Router } from 'vue-router'
import { notify } from '@kyvg/vue3-notification'
import { i18n } from '@/i18n'
import { safeSessionStorage } from '!/safe-storage'

/** sessionStorage key holding the timestamp of the last automatic reload. */
export const CHUNK_RELOAD_STORAGE_KEY = 'hoodik.chunk-reload-at'

/** A second automatic reload is allowed only after this long. */
export const CHUNK_RELOAD_WINDOW_MS = 60_000

const CHUNK_ERROR_PATTERNS = [
  'error loading dynamically imported module',
  'failed to fetch dynamically imported module',
  'importing a module script failed',
  'unable to preload css',
  'ns_error_corrupted_content',
  'disallowed mime type'
]

export interface ChunkReloadStorage {
  getItem(key: string): string | null
  setItem(key: string, value: string): void
}

export type ChunkReloadDecision =
  | { action: 'reload'; url: string }
  | { action: 'notify' }
  | { action: 'ignore' }

export interface ChunkReloadInput {
  error: unknown
  targetPath?: string | null
  currentHref: string
  now: number
  storage: ChunkReloadStorage | null
  windowMs?: number
}

export interface ChunkReloadDeps {
  now: () => number
  storage: () => ChunkReloadStorage | null
  currentHref: () => string
  assign: (url: string) => void
  reload: () => void
  notify: () => void
  listen: (type: string, handler: (event: Event) => void) => void
}

function errorText(error: unknown, depth = 0): string {
  if (error == null || depth > 2) return ''
  if (typeof error === 'string') return error
  if (typeof error !== 'object') return String(error)

  const record = error as { name?: unknown; message?: unknown; payload?: unknown }
  const parts = [record.name, record.message]
    .filter((part): part is string => typeof part === 'string')
  if ('payload' in record) parts.push(errorText(record.payload, depth + 1))
  return parts.join(' ')
}

/** True when a dynamic import or CSS preload failed the way a missing hashed chunk does. */
export function isChunkLoadError(error: unknown): boolean {
  const text = errorText(error).toLowerCase()
  return CHUNK_ERROR_PATTERNS.some((pattern) => text.includes(pattern))
}

/**
 * preventDefault on vite:preloadError makes the import resolve to undefined,
 * and vue-router then reports that the route component could not be resolved.
 * That follow-up is the same miss. It is not a second failure, and it should
 * not raise the generic request-failed toast while the reload guard is set.
 */
export function isChunkReloadFollowup(
  error: unknown,
  storage: ChunkReloadStorage | null,
  now: number,
  windowMs = CHUNK_RELOAD_WINDOW_MS
): boolean {
  const text = errorText(error).toLowerCase()
  if (!text.includes("couldn't resolve component") && !text.includes('could not resolve component')) {
    return false
  }
  if (!storage) return false
  try {
    const raw = storage.getItem(CHUNK_RELOAD_STORAGE_KEY)
    const last = raw ? Number(raw) : 0
    return Number.isFinite(last) && last > 0 && now - last < windowMs
  } catch {
    return false
  }
}

function reloadUrl(targetPath: string | null | undefined, currentHref: string): string {
  if (!targetPath) return currentHref
  try {
    const current = new URL(currentHref)
    const target = new URL(targetPath, current)
    if (target.origin !== current.origin) return currentHref
    return target.href
  } catch {
    return currentHref
  }
}

/**
 * First stale-chunk failure reloads once. A repeat inside the window surfaces
 * an error instead, so a chunk that is still missing cannot reload forever.
 * When sessionStorage cannot be read or written there is no way to remember
 * the reload, so this refuses to reload at all.
 */
export function decideChunkReload(input: ChunkReloadInput): ChunkReloadDecision {
  if (!isChunkLoadError(input.error)) return { action: 'ignore' }

  const url = reloadUrl(input.targetPath, input.currentHref)
  const storage = input.storage
  if (!storage) return { action: 'notify' }

  const windowMs = input.windowMs ?? CHUNK_RELOAD_WINDOW_MS
  let last = 0
  try {
    const raw = storage.getItem(CHUNK_RELOAD_STORAGE_KEY)
    if (raw) {
      const parsed = Number(raw)
      if (Number.isFinite(parsed)) last = parsed
    }
  } catch {
    return { action: 'notify' }
  }

  if (last > 0 && input.now - last < windowMs) return { action: 'notify' }

  try {
    storage.setItem(CHUNK_RELOAD_STORAGE_KEY, String(input.now))
  } catch {
    return { action: 'notify' }
  }

  return { action: 'reload', url }
}

function showStaleChunkNotice(): void {
  notify({
    text: i18n.global.t('errors.staleChunk'),
    type: 'error',
    duration: -1,
    data: { staleChunk: true }
  })
}

function browserStorage(): ChunkReloadStorage | null {
  // A memory fallback would not survive the reload it recorded, so the next
  // page would reload again. A store that fails the probe is treated as missing.
  if (!safeSessionStorage().persistent) return null

  try {
    const storage = window.sessionStorage
    storage.getItem(CHUNK_RELOAD_STORAGE_KEY)
    return storage
  } catch {
    return null
  }
}

function defaultDeps(): ChunkReloadDeps {
  return {
    now: () => Date.now(),
    storage: browserStorage,
    currentHref: () => window.location.href,
    assign: (url) => window.location.assign(url),
    reload: () => window.location.reload(),
    notify: showStaleChunkNotice,
    listen: (type, handler) => window.addEventListener(type, handler)
  }
}

let windowListenerInstalled = false

/**
 * Reload once when a lazy route chunk 404s after a deploy.
 * `vite:preloadError` covers the preload helper; `router.onError` covers the
 * dynamic import rejection that reaches the router (lock icon, sidebar links).
 * Both can fire for one click, so a same-turn repeat is ignored.
 */
export function installChunkReload(router: Router, overrides?: Partial<ChunkReloadDeps>): void {
  const deps: ChunkReloadDeps = { ...defaultDeps(), ...overrides }
  let pendingPath: string | null = null
  let handling = false

  const handle = (error: unknown, targetPath: string | null) => {
    if (handling) return
    const decision = decideChunkReload({
      error,
      targetPath,
      currentHref: deps.currentHref(),
      now: deps.now(),
      storage: deps.storage()
    })
    if (decision.action === 'ignore') return

    handling = true
    queueMicrotask(() => {
      handling = false
    })

    if (decision.action === 'notify') {
      deps.notify()
      return
    }

    if (decision.url === deps.currentHref()) deps.reload()
    else deps.assign(decision.url)
  }

  router.beforeEach((to) => {
    pendingPath = to.fullPath
  })
  router.afterEach(() => {
    pendingPath = null
  })
  router.onError((error, to) => {
    handle(error, to.fullPath)
  })

  if (!overrides?.listen && windowListenerInstalled) return
  if (!overrides?.listen) windowListenerInstalled = true

  deps.listen('vite:preloadError', (event) => {
    const payload = (event as Event & { payload?: unknown }).payload
    const error = payload === undefined ? event : payload
    if (!isChunkLoadError(error)) return
    event.preventDefault()
    handle(error, pendingPath)
  })
}
