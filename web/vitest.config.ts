import { fileURLToPath } from 'node:url'
import { mergeConfig } from 'vite'
import { configDefaults, defineConfig } from 'vitest/config'
import viteConfig from './vite.config'

export default mergeConfig(
  viteConfig,
  defineConfig({
    // Tests exercise the wasm pipeline straight from the build output, so
    // they never depend on the copy step that syncs node_modules/transfer
    // for the dev server (and never run against a stale copy).
    // vite-plugin-wasm 3.6 detects Vitest by checking for a plugin named 'vitest',
    // which Vitest 5 no longer registers under that exact name. Register a no-op
    // marker plugin here (test-only) so .wasm imports keep using base64 data URIs.
    plugins: [{ name: 'vitest' }],
    resolve: {
      alias: {
        transfer: fileURLToPath(new URL('../transfer/pkg', import.meta.url))
      }
    },
    test: {
      // RSA-2048 keypair generation runs in the transfer WASM and is markedly
      // slower on CI than on dev hardware. The share fan-out suites mint several
      // keypairs per test (these files already run 15-30s locally), so the 5s
      // default times out on CI runners. 60s gives the slowest runner ample
      // headroom without masking a genuine hang.
      testTimeout: 60000,
      hookTimeout: 60000,
      server: {
        deps: {
          inline: ['transfer']
        }
      },
      setupFiles: ['./vitest.setup.ts'],
      environment: 'jsdom',
      exclude: [...configDefaults.exclude, 'e2e/*'],
      root: fileURLToPath(new URL('./', import.meta.url))
    }
  })
)
