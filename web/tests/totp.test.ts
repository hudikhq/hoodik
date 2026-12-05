import { describe, expect, it } from 'vitest'

import { totpCode } from '../e2e/helpers/totp'

// RFC 6238 appendix B, SHA-1, 8-byte time steps of 30 seconds.
// The secret is the base32 form of ASCII "12345678901234567890".
// These same codes are what otplib 12 `authenticator.generate` produced
// when its epoch was the unix time in milliseconds.
const SECRET = 'GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ'

describe('totp', () => {
  it('matches the RFC 6238 SHA1 vectors', () => {
    expect(totpCode(SECRET, 59)).toBe('287082')
    expect(totpCode(SECRET, 1111111109)).toBe('081804')
    expect(totpCode(SECRET, 1111111111)).toBe('050471')
    expect(totpCode(SECRET, 1234567890)).toBe('005924')
    expect(totpCode(SECRET, 2000000000)).toBe('279037')
    expect(totpCode(SECRET, 20000000000)).toBe('353130')
  })

  it('matches otplib 12 on a 32-character base32 secret', () => {
    expect(totpCode('I3VFM3JKMNDJCDH5BMBEEQAW6KJ6NOE3', 1523610659)).toBe('224124')
  })
})
