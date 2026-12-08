import { describe, expect, it } from 'vitest'
import * as aes from '../services/cryptfns/aes'
import * as chacha from '../services/cryptfns/chacha'

describe('byte helpers', () => {
  it('does not export generateRandomUint8Array', () => {
    expect('generateRandomUint8Array' in aes).toBe(false)
    expect('generateRandomUint8Array' in chacha).toBe(false)
  })
})
