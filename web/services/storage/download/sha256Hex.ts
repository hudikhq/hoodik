import { Sha256 } from '@openpgp/asmcrypto.js'
import { toHex } from '!/cryptfns/uint8'

/** SHA-256 of `data`, lowercase hex. */
export function sha256Hex(data: Uint8Array): string {
  return toHex(Sha256.bytes(data) as Uint8Array)
}

/**
 * Incremental SHA-256. `hex()` finishes the hasher and can be called once.
 */
export class IncrementalSha256 {
  private hasher = new Sha256()
  private finished = false

  update(chunk: Uint8Array): void {
    if (this.finished) {
      throw new Error('digest already finished')
    }
    this.hasher.process(chunk)
  }

  hex(): string {
    if (this.finished) {
      throw new Error('digest already finished')
    }
    this.finished = true
    const result = this.hasher.finish().result as Uint8Array
    return toHex(result)
  }
}
