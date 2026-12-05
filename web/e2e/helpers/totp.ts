import { generateSync } from 'otplib'

/**
 * TOTP for a base32 secret. Same parameters the server checks with
 * google-authenticator: SHA-1, 6 digits, 30 second step.
 * Registration secrets are 32 base32 characters (20 bytes).
 */
export function totpCode(secret: string, epochSeconds?: number): string {
  return generateSync({
    secret,
    algorithm: 'sha1',
    digits: 6,
    period: 30,
    ...(epochSeconds === undefined ? {} : { epoch: epochSeconds }),
  })
}
