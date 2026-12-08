/**
 * Accounts this browser has already signed in with OPAQUE, keyed by server
 * origin and email. A remembered account never takes the older password
 * method, including after a reload.
 */

export const LEGACY_SIGN_IN_MESSAGE =
  'This server asks for the old sign-in method, which sends your password to the server. Continue only if your account was created before v2'

export const CURRENT_METHOD_MESSAGE = 'This account uses the current sign-in method.'

export const SIGN_IN_START_FAILED = 'Sign-in could not be started.'

const STORAGE_KEY = 'hoodik.opaqueAccounts'

export class LegacySignInRequired extends Error {
  constructor() {
    super(LEGACY_SIGN_IN_MESSAGE)
    this.name = 'LegacySignInRequired'
  }
}

export class OpaqueAccountRefused extends Error {
  constructor() {
    super(CURRENT_METHOD_MESSAGE)
    this.name = 'OpaqueAccountRefused'
  }
}

export class SignInStartFailed extends Error {
  constructor() {
    super(SIGN_IN_START_FAILED)
    this.name = 'SignInStartFailed'
  }
}

export type LegacyPasswordDecision = 'send' | 'confirm' | 'refuse'

function storage(): Storage | null {
  try {
    return globalThis.localStorage ?? null
  } catch {
    return null
  }
}

export function opaqueAccountKey(origin: string, email: string): string {
  return `${origin}\n${email.trim().toLowerCase()}`
}

function readMap(): Record<string, true> {
  const store = storage()
  if (!store) return {}
  try {
    const raw = store.getItem(STORAGE_KEY)
    if (!raw) return {}
    const parsed = JSON.parse(raw) as Record<string, unknown>
    const out: Record<string, true> = {}
    for (const [key, value] of Object.entries(parsed)) {
      if (value === true) out[key] = true
    }
    return out
  } catch {
    return {}
  }
}

function writeMap(map: Record<string, true>): void {
  const store = storage()
  if (!store) return
  store.setItem(STORAGE_KEY, JSON.stringify(map))
}

export function isOpaqueAccount(email: string, origin = location.origin): boolean {
  return readMap()[opaqueAccountKey(origin, email)] === true
}

export function rememberOpaqueAccount(email: string, origin = location.origin): void {
  const map = readMap()
  map[opaqueAccountKey(origin, email)] = true
  writeMap(map)
}

export function clearOpaqueAccounts(): void {
  storage()?.removeItem(STORAGE_KEY)
}

/**
 * The older password-change request sends the password to the server.
 * Remembered accounts never take it. Everyone else confirms once.
 */
export function legacyPasswordDecision(email: string, confirmed: boolean): LegacyPasswordDecision {
  if (isOpaqueAccount(email)) return 'refuse'
  if (!confirmed) return 'confirm'
  return 'send'
}
