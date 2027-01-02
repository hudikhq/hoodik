import { ZxcvbnFactory } from '@zxcvbn-ts/core'

const zxcvbn = new ZxcvbnFactory()

export function isStrongPassword(password: string | undefined): boolean {
  return !!password && zxcvbn.check(password).score > 3
}
