# Development

## Prerequisites

- Rust (stable, >= 1.91) via [rustup](https://rustup.rs/)
- Node.js 22 (see [.nvmrc](.nvmrc)) and [Yarn](https://yarnpkg.com/) (`npm install -g yarn`)
- [wasm-pack](https://crates.io/crates/wasm-pack) (`cargo install --locked --force wasm-pack@0.15.1`)
- [bacon](https://crates.io/crates/bacon) (`cargo install --locked bacon`)
- [just](https://just.systems/) (`cargo install just`)
- Docker (for MinIO / PostgreSQL dev services)

## First-time setup

```shell
just setup
```

This installs JS dependencies, copies `.env.example` to `.env`, builds the WASM crates, and installs Playwright browsers.

## Running locally

```shell
just dev          # frontend (Vite :5173) + backend (:5443) with hot-reload
just dev-web      # Vite dev server only
just dev-api      # Rust backend only (bacon)
```

`just dev` builds the WASM crate, then starts both the Vite dev server and the Rust backend with auto-reload. Files are stored on the local filesystem in `DATA_DIR` by default.

To develop with S3 storage, start MinIO separately (`just minio-up`), configure the S3 env vars in `.env`, and run `just dev` as usual.

The frontend talks to the backend at `APP_URL` (default `https://localhost:5443`). The backend serves the compiled frontend as static files in production.

## Docker services

```shell
just minio-up     # Start MinIO (S3-compatible storage, console at http://localhost:9001)
just minio-down   # Stop MinIO
just db-up        # Start PostgreSQL
just db-down      # Stop PostgreSQL
```

MinIO credentials: `minioadmin` / `minioadmin`. The `minio-init` container automatically creates a `hoodik` bucket on first start.

## Building for production

```shell
just build        # WASM -> web bundle -> Rust binary
```

## Testing

```shell
just test              # Rust unit tests + frontend unit tests
just test-rust         # All Rust tests (unit + integration)
just test-rust-unit    # Rust unit tests only
just test-web          # Frontend unit tests (Vitest)
just test-watch        # Frontend tests in watch mode

just e2e               # E2E tests (Playwright) — builds backend, starts it, runs tests, cleans up
just e2e-ui            # Interactive Playwright UI for debugging
```

### Postgres parity

The Rust suite runs against SQLite by default — fast, no Docker required.
To exercise the Postgres code paths (functional dependency in `GROUP BY`,
strict type coercion, native `NULL` ordering, etc.) run the suite against
a throwaway Postgres container instead:

```shell
just test-rust-integration-pg   # docker compose up postgres-test, run integration tests, tear down
just ci-test-pg                 # clippy + unit tests + integration-pg
```

`test-rust-integration-pg` brings the `postgres-test` service up, sets
`TEST_DATABASE_URL=postgres://hoodik_test:hoodik_test@localhost:5433/hoodik_test`,
runs the same set as `test-rust-integration`, and tears the container
down on exit (success or failure). The container backs `/var/lib/postgresql/data`
with `tmpfs`, so startup is sub-second and nothing is persisted between runs.

## Code quality

```shell
just clippy            # Rust linting (warnings as errors)
just lint-web          # ESLint on the web frontend
just lint              # Both clippy + ESLint
just check-types       # TypeScript type-check (vue-tsc)
just check             # Clippy + TypeScript type-check
```

## Full CI pipeline

```shell
just ci-test           # Runs everything CI does:
                       # clippy -> unit tests -> integration tests ->
                       # WASM build -> frontend tests -> frontend build -> E2E
```
