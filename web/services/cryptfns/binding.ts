import { init, key_binding_sign, key_binding_verify } from './wasm'

/** Wire name of the only v1 wrap algorithm. */
export const WRAP_ALG_X25519 = 'x25519'

/**
 * Stored declaration: `v1.<issuedAt>.<wrapAlg>.<signature>`.
 * The signature is standard base64 and contains no `.`.
 */
export function parseStored(
  stored: string
): { issuedAt: number; wrapAlg: string; signature: string } | null {
  const parts = stored.split('.')
  if (parts.length !== 4 || parts[0] !== 'v1' || parts[3].length === 0) {
    return null
  }
  if (!/^-?\d+$/.test(parts[1])) {
    return null
  }
  return { issuedAt: Number(parts[1]), wrapAlg: parts[2], signature: parts[3] }
}

/**
 * Sign a wrapping-key declaration with the identity private key.
 * `userId` is the 16 UUID bytes. Returns the standard-base64 signature.
 */
export async function sign(args: {
  userId: Uint8Array
  identityKeyPem: string
  wrappingKeyPem: string
  wrapAlg: string
  issuedAt: number
  identityPrivateKey: string
}): Promise<string> {
  await init()
  const signature = key_binding_sign(
    args.userId,
    args.identityKeyPem,
    args.wrappingKeyPem,
    args.wrapAlg,
    BigInt(args.issuedAt),
    args.identityPrivateKey
  )
  if (!signature) {
    throw new Error('key_binding_sign failed')
  }
  return signature
}

/**
 * Verify a declaration reconstructed from the user id, identity PEM, wrapping
 * PEM, algorithm, and issued time. A mismatch on any of those fails.
 */
export async function verify(args: {
  userId: Uint8Array
  identityKeyPem: string
  wrappingKeyPem: string
  wrapAlg: string
  issuedAt: number
  signature: string
}): Promise<boolean> {
  await init()
  return key_binding_verify(
    args.userId,
    args.identityKeyPem,
    args.wrappingKeyPem,
    args.wrapAlg,
    BigInt(args.issuedAt),
    args.signature
  )
}

/** Verify the stored `v1.<issuedAt>.<wrapAlg>.<signature>` form. */
export async function verifyStored(args: {
  userId: Uint8Array
  identityKeyPem: string
  wrappingKeyPem: string
  stored: string
}): Promise<boolean> {
  const parsed = parseStored(args.stored)
  if (!parsed) {
    return false
  }
  return verify({
    userId: args.userId,
    identityKeyPem: args.identityKeyPem,
    wrappingKeyPem: args.wrappingKeyPem,
    wrapAlg: parsed.wrapAlg,
    issuedAt: parsed.issuedAt,
    signature: parsed.signature
  })
}
