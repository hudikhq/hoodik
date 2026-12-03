# Hoodik

<p align="center">
  <img src="./web/public/android-icon-192x192.png" alt="Hoodik" />
</p>

<p align="center">
  <a href="https://github.com/hudikhq/hoodik/actions/workflows/test.yml"><img src="https://github.com/hudikhq/hoodik/actions/workflows/test.yml/badge.svg" alt="CI" /></a>
  <a href="https://hub.docker.com/r/hudik/hoodik"><img src="https://img.shields.io/docker/v/hudik/hoodik?label=docker" alt="Docker Hub" /></a>
  <a href="./LICENSE.md"><img src="https://img.shields.io/badge/license-CC%20BY--NC%204.0-lightgrey.svg" alt="CC BY-NC 4.0 License" /></a>
</p>

Hoodik is a lightweight, self-hosted, end-to-end encrypted cloud storage server. All encryption and decryption happens in your browser — the server never sees your plaintext data. Built with Rust (Actix-web) on the backend and Vue 3 on the frontend.

🌐 **[hoodik.io](https://hoodik.io)** — Website &nbsp;|&nbsp; ☁️ **[Hoodik Cloud](https://hoodik.cloud)** &nbsp;|&nbsp; 📱 **[Android App](https://play.google.com/store/apps/details?id=com.hudikhq.hoodik)** &nbsp;|&nbsp; 🍎 **[iOS & macOS App](https://apps.apple.com/app/hoodik/id6761471179)** &nbsp;|&nbsp; ⚡ **[Self-Hosting Guide](https://hoodik.io/get-started)**

<p align="center">
  <img src="./screenshot.png" alt="Hoodik screenshot" />
</p>

---

## Features

- **End-to-end encryption** — files are encrypted in the browser with AEGIS-128L before upload and decrypted after download; file keys are wrapped with a quantum-resistant X25519 + ML-KEM-768 hybrid (RSA on legacy accounts)
- **Secure search** — file metadata is tokenized and tagged with a key the server never sees, so it can match a query without being able to read the index
- **Encrypted notes** — create and edit rich markdown notes with a WYSIWYG editor; content is encrypted, auto-saved, and searchable just like uploaded files
- **Public sharing links** — share files via a link; the recipient decrypts everything in their browser with the key in the URL fragment, and the server never decrypts a public link
- **Two-factor authentication** — optional TOTP-based 2FA per user
- **Admin dashboard** — manage users, sessions, invitations, and application settings
- **Chunked transfers** — files are split into encrypted chunks for concurrent upload/download
- **SQLite or PostgreSQL** — SQLite out of the box, PostgreSQL via a single environment variable
- **S3-compatible storage** — store encrypted chunks on any S3-compatible service (AWS, MinIO, Backblaze B2, Wasabi) instead of local disk
- **Docker-first** — single container deployment; multi-arch images (amd64, armv6, armv7, arm64)

---

## How encryption works

### File storage

Each user gets an Ed25519 identity key pair (for signing) and an X25519 + ML-KEM-768 wrapping key pair (for wrapping file keys) on registration. File keys are wrapped under both algorithms at once — a hybrid that stays secure even if a future quantum computer breaks the elliptic-curve half. Login uses OPAQUE, so your password never leaves the device; the private keys are stored envelope-encrypted under a key derived from the OPAQUE `export_key`, which only your password can produce — the server cannot read them. Accounts created before this scheme used an RSA-2048 key pair and are still supported; they migrate to the new keys automatically on the next login.

> ⚠️ **Store your private key somewhere safe** (e.g. a password manager). If you forget your password, the private key is the only way to recover your account and decrypt your files.

When you upload a file:
1. A random symmetric key is generated for the file (key size depends on the cipher).
2. The file is encrypted chunk-by-chunk with that key using the file's cipher (AEGIS-128L unless the admin picks a different default in the settings).
3. The cipher identifier and the encrypted key are stored in the database alongside the file, so old files can always be decrypted with the correct algorithm even after the default cipher changes.

Chunks move over one of two HTTP endpoints, both client-side encrypted:

- `POST /api/storage/{file_id}?chunk=N&checksum=...` — upload one encrypted chunk; the server verifies the CRC16 per chunk and stores it.
- `POST /api/storage/{file_id}?format=tar` — upload many chunks in one request as an uncompressed tar archive whose entries are named `{index:06}.enc`. Fewer HTTP round-trips on slow networks; the per-chunk integrity check is skipped (TLS + the file-level hash still cover transport and content).

Download mirrors the same split: `GET /api/storage/{file_id}?chunk=N` streams a single chunk, while `GET /api/storage/{file_id}?format=tar` streams every chunk as a single tar archive.

### Search

Searchable metadata (file names, and the contents of notes) is tokenized in the browser and each token is tagged with HMAC under a key derived from your private key. Only those tags are stored. When you search, the same tagging is applied to your query and the tags are matched server-side. No plaintext leaves the browser, and the key never does either, so the index cannot be read back into words by anyone holding the database.

### Public links

When you share a file:
1. A random link key is generated.
2. The file metadata and file key are encrypted with the link key.
3. The link key itself is wrapped under your own current key type (the X25519 + ML-KEM-768 hybrid on current accounts, RSA on legacy accounts) so only you can recover it.
4. The link key is appended to the share URL as a fragment: `https://…/links/{id}#link-key`.

The recipient's browser uses the fragment to decrypt the metadata and file key locally and does all decryption itself — the link key in the fragment never reaches the server. The server only ever serves encrypted bytes and never decrypts anything for a public link.

### Cryptographic primitives

| Primitive | Algorithm |
|-----------|-----------|
| Identity / signing | Ed25519 (legacy accounts: RSA-2048 PKCS#1) |
| Key wrapping | hybrid X25519 + ML-KEM-768 (post-quantum) — HKDF-SHA256 combiner, AEGIS-256 wrap AEAD (legacy accounts: RSA-2048) |
| Symmetric (default) | AEGIS-128L — hardware-accelerated AEAD via WASM SIMD128/relaxed-simd |
| Symmetric (supported) | AEGIS-256, Ascon-128a, ChaCha20-Poly1305 |
| Login | OPAQUE (RFC 9807, ristretto255-SHA512), Argon2id KSF — password never crosses the wire |
| Private-key wrap | envelope encryption under a KEK derived (HKDF-SHA512) from the OPAQUE `export_key` |

The cipher used to encrypt each file is stored in the database (`files.cipher`), so the correct algorithm is always used for decryption regardless of what the current default is.

---

## Hoodik Cloud

If you'd rather not run a server, [Hoodik Cloud](https://hoodik.cloud) is the managed version, run by us on the same publicly auditable code. The encryption is identical — files are encrypted in the browser and the server only ever stores ciphertext. There is no lock-in: you can export your whole instance at any time and get a runnable copy of Hoodik with your encrypted data inside, ready to self-host with Docker.

---

## Getting started

### Docker (quickstart)

```shell
docker run --name hoodik -d \
  -e DATA_DIR='/data' \
  -e APP_URL='https://my-app.example.com' \
  --volume "$(pwd)/data:/data" \
  -p 5443:5443 \
  hudik/hoodik:latest
```

The container listens with HTTPS. Use `https://` on port 5443. A request to `http://` shows garbage or fails, because those bytes are a TLS handshake. Hoodik generates a self-signed certificate in `DATA_DIR` (in `CONFIG_DIR` if you set that) unless you pass `SSL_CERT_FILE` and `SSL_KEY_FILE`. Browsers warn about the generated certificate. Set `SSL_DISABLED=true` to serve plain HTTP, which is what you want behind a reverse proxy that terminates TLS. For production, provide your own certificate (see [Configuration](#configuration)) or put Hoodik behind a reverse proxy such as [Nginx Proxy Manager](https://nginxproxymanager.com/).

`HTTP_PORT` (default 5443) and `HTTP_ADDRESS` (default `0.0.0.0` in the image, `localhost` when you start the binary yourself) are the listen port and bind address. The published Docker port has to match `HTTP_PORT`. For example, `HTTP_PORT=8080` with `-p 8080:8080`.

### Docker with email and custom TLS

```shell
docker run --name hoodik -d \
  -e DATA_DIR='/data' \
  -e APP_URL='https://my-app.example.com' \
  -e SSL_CERT_FILE='/data/my-cert.crt.pem' \
  -e SSL_KEY_FILE='/data/my-key.key.pem' \
  -e MAILER_TYPE='smtp' \
  -e SMTP_ADDRESS='smtp.gmail.com' \
  -e SMTP_USERNAME='you@gmail.com' \
  -e SMTP_PASSWORD='your-app-password' \
  -e SMTP_PORT='465' \
  -e SMTP_DEFAULT_FROM_EMAIL='you@gmail.com' \
  -e SMTP_DEFAULT_FROM_NAME='Hoodik Drive' \
  --volume "$(pwd)/data:/data" \
  -p 5443:5443 \
  hudik/hoodik:latest
```

> **Tip:** Set `JWT_SECRET` to a stable random string so sessions survive container restarts.

---

## Configuration

All configuration is done through environment variables. A full reference is in [`.env.example`](./.env.example).

### Core

| Variable | Default | Description |
|----------|---------|-------------|
| `DATA_DIR` | *(required)* | Directory for encrypted file blobs when using local storage. Also holds the SQLite database, `settings.json`, and generated TLS files unless `CONFIG_DIR` is set |
| `CONFIG_DIR` | `DATA_DIR` | Optional directory for the SQLite database, `settings.json`, and generated TLS key and certificate. Leave it unset and those files stay in `DATA_DIR`. Setting it does not move existing files. If `sqlite.db` is already in both directories, Hoodik uses the one in `CONFIG_DIR` and logs a warning about the database in `DATA_DIR` |
| `DATABASE_URL` | *(SQLite)* | PostgreSQL connection string — omit to use SQLite |
| `APP_URL` | `https://localhost:5443` | Public URL of the application |
| `APP_CLIENT_URL` | `APP_URL` | URL of the frontend (set to Vite dev server during development) |
| `HTTP_PORT` | `5443` | Port the server listens on. In Docker, publish this same port |
| `HTTP_ADDRESS` | `localhost` | Bind address (`0.0.0.0` in Docker) |

> **Database note:** SQLite and PostgreSQL databases are not interchangeable. Switching after data has been written will result in data loss.

To keep the database and generated certificate on a different disk from the encrypted blobs, set `CONFIG_DIR` and mount it separately. See [docker-compose.example.yml](./docker-compose.example.yml).

```yaml
services:
  hoodik:
    image: hudik/hoodik:latest
    environment:
      DATA_DIR: /data
      CONFIG_DIR: /config
      APP_URL: https://example.com
    volumes:
      - ./data:/data
      - ./config:/config
    ports:
      - "5443:5443"
```

Hoodik does not copy an existing database into `CONFIG_DIR`. If both directories contain `sqlite.db`, the file in `CONFIG_DIR` is the one that opens, and startup prints a warning that the database in `DATA_DIR` is ignored.

### TLS

| Variable | Default | Description |
|----------|---------|-------------|
| `SSL_DISABLED` | `false` | Set to `true` to serve plain HTTP. The default is HTTPS, including a self-signed certificate when no cert files are provided |
| `SSL_CERT_FILE` | `DATA_DIR/hoodik.crt.pem` | Path to the TLS certificate. A self-signed cert is generated if the file is missing. When `CONFIG_DIR` is set, the default path is `CONFIG_DIR/hoodik.crt.pem` |
| `SSL_KEY_FILE` | `DATA_DIR/hoodik.key.pem` | Path to the TLS private key, generated if missing. Same directory rule as `SSL_CERT_FILE` |

### Authentication & sessions

| Variable | Default | Description |
|----------|---------|-------------|
| `JWT_SECRET` | *(random)* | Secret for signing JWTs — **set this** or all sessions are invalidated on restart |
| `LONG_TERM_SESSION_DURATION_DAYS` | `30` | How many days an idle session stays alive |
| `SHORT_TERM_SESSION_DURATION_SECONDS` | `120` | How many seconds the short-lived access token lives; refreshed automatically while the user is active |
| `SESSION_COOKIE` | `hoodik_session` | Name of the session cookie |
| `REFRESH_COOKIE` | `hoodik_refresh` | Name of the refresh token cookie |
| `COOKIE_HTTP_ONLY` | `true` | Hide the session cookie from JavaScript |
| `COOKIE_SECURE` | `true` | Only send cookies over HTTPS |
| `COOKIE_SAME_SITE` | `Lax` | SameSite policy: `Lax`, `Strict`, or `None` |
| `COOKIE_DOMAIN` | *(from `APP_URL`)* | Override the cookie domain when your setup requires it |

#### Cross-domain / multi-domain setups — `USE_HEADERS_FOR_AUTH`

By default, Hoodik uses HttpOnly cookies for authentication. If your frontend and backend are on **different domains** (or you want to access the API from a separate app), cookies won't work reliably. Set:

```
USE_HEADERS_FOR_AUTH=true
```

With this enabled:
- The server issues tokens via response headers instead of cookies.
- The browser stores the tokens in **localStorage** rather than HttpOnly cookies, making them accessible to JavaScript.
- Each request must include the token in the `Authorization: Bearer <token>` header.

> **Security note:** localStorage-based tokens are accessible to any JavaScript on the page (XSS risk). Only enable this when a cookie-based setup is not possible. When using a single domain, leave it at the default `false`.

### Email (SMTP)

When `MAILER_TYPE=none` (the default), accounts are activated automatically and no emails are sent. Set `MAILER_TYPE=smtp` to enable email verification and file-share notifications. `SMTP_USERNAME` and `SMTP_PASSWORD` are optional. If both are unset, Hoodik connects without SMTP authentication. `SMTP_TLS_MODE` and the port-based TLS default stay the same.

| Variable | Default | Description |
|----------|---------|-------------|
| `MAILER_TYPE` | `none` | `smtp` to enable email, `none` to disable |
| `SMTP_ADDRESS` | | SMTP server hostname |
| `SMTP_USERNAME` | | SMTP username. Optional. Omit this and `SMTP_PASSWORD` to connect without authentication |
| `SMTP_PASSWORD` | | SMTP password. Optional. Set both username and password, or neither |
| `SMTP_PORT` | `465` | SMTP port (TLS mode is auto-detected from the port if `SMTP_TLS_MODE` is not set) |
| `SMTP_TLS_MODE` | *(auto)* | `implicit` (port 465), `starttls` (port 587), or `none` (port 25) |
| `SMTP_DEFAULT_FROM_EMAIL` | | Sender email address |
| `SMTP_DEFAULT_FROM_NAME` | | Sender display name (optional, defaults to `Hoodik`) |

### Storage provider

By default, encrypted file chunks are stored on the local filesystem inside `DATA_DIR`. Set `STORAGE_PROVIDER=s3` to use any S3-compatible object storage instead.

| Variable | Default | Description |
|----------|---------|-------------|
| `STORAGE_PROVIDER` | `local` | `local` or `s3` |
| `TAR_TRANSFER_DISABLED` | `false` | Refuse `?format=tar` so clients transfer one chunk per request. Set this behind a proxy that caps request size — Cloudflare Tunnel stops at 100 MB |
| `S3_BUCKET` | | Bucket name |
| `S3_REGION` | `us-east-1` | AWS region |
| `S3_ENDPOINT` | *(AWS default)* | Custom endpoint for S3-compatible services (MinIO, Backblaze B2, Wasabi, etc.) |
| `S3_ACCESS_KEY` | | Access key ID |
| `S3_SECRET_KEY` | | Secret access key |
| `S3_PATH_STYLE` | `false` | Path-style addressing (required for MinIO) |
| `S3_PREFIX` | | Optional key prefix to namespace objects within a shared bucket |
| `S3_DIRECT_TRANSFER` | `false` | Let clients read and write chunks straight from the bucket. See [Direct transfer](#direct-transfer) — it has requirements your bucket must meet |
| `S3_DIRECT_EXPIRY_SECS` | `604800` | How long a presigned chunk URL stays valid. Maximum is 604800 (7 days) |
| `S3_DIRECT_ALLOW_INSECURE` | `false` | Skip the HTTPS, certificate and private-address checks. For deployments where clients share a network with the bucket |

> **Note:** `DATA_DIR` is still required when using S3. Encrypted chunks go to the bucket. The SQLite database, `settings.json`, and generated TLS files stay on disk: in `CONFIG_DIR` if set, otherwise in `DATA_DIR`.

Example with MinIO:

```shell
docker run --name hoodik -d \
  -e DATA_DIR='/data' \
  -e APP_URL='https://my-app.example.com' \
  -e STORAGE_PROVIDER='s3' \
  -e S3_BUCKET='hoodik' \
  -e S3_ENDPOINT='http://minio:9000' \
  -e S3_ACCESS_KEY='minioadmin' \
  -e S3_SECRET_KEY='minioadmin' \
  -e S3_PATH_STYLE='true' \
  --volume "$(pwd)/data:/data" \
  -p 5443:5443 \
  hudik/hoodik:latest
```

> This example puts MinIO on a container hostname over plain HTTP, which is fine
> for the default setup where Hoodik relays every chunk. It cannot be used with
> `S3_DIRECT_TRANSFER`: browsers refuse plain HTTP from an HTTPS page, and no
> client outside the Docker network can resolve `minio`. See below.

### Direct transfer

With `S3_DIRECT_TRANSFER=true`, Hoodik hands clients short-lived signed URLs and
they move chunks to and from the bucket themselves. The server stops relaying
file data, which removes it as a bandwidth bottleneck. Encryption is unchanged:
the bucket only ever holds ciphertext, and file keys never leave the client.

Your bucket has to be usable **by the client**, not just by the server:

| Requirement | Why |
|-------------|-----|
| Reachable from clients | A signed URL is useless if it points somewhere only the server can reach |
| HTTPS | A page served over HTTPS cannot fetch plain HTTP, and there is no way for the user to override that |
| Publicly trusted certificate | Browsers and phones do not have your internal CA. Hoodik checks against public roots, not the host's trust store, because that is what a client does |
| CORS allowing your `APP_URL`, with `GET` and `PUT` | Without it the browser discards the response |
| One endpoint hostname that works from both sides | The signature covers the hostname, so the server cannot sign for an internal name and have the client substitute an external one |

Hoodik verifies all of this at startup, including a real CORS preflight against
your bucket. If anything fails it logs the reason, leaves the feature switched
off, and keeps relaying transfers as before — so a wrong setting costs you a log
line, not a broken client. Check what it decided at `/api/readiness`:

```shell
curl -s https://my-app.example.com/api/readiness
```

Set `S3_DIRECT_ALLOW_INSECURE=true` to skip the first three checks. That is
meant for a bucket on your own network with clients on that same network — a
home NAS, say. CORS is still required, because browsers enforce it regardless of
where the bucket sits.

### Migrating from local storage to S3

If you already have data stored locally and want to switch to S3:

> **Important:** Stop the Hoodik server before running the migration to avoid data inconsistencies. If files are being uploaded while chunks are being migrated, some chunks may be missed.

1. Stop the running Hoodik instance.

2. Add the S3 environment variables to your `docker-compose.yml` (keep `STORAGE_PROVIDER=local` for now).

3. Run the migration:

   ```shell
   docker exec hoodik hoodik migrate-storage
   ```

   Or as a one-off container:

   ```shell
   docker run --rm \
     -v hoodik-data:/data \
     -e DATA_DIR=/data \
     -e S3_BUCKET=my-bucket \
     -e S3_REGION=eu-central-1 \
     -e S3_ACCESS_KEY=... \
     -e S3_SECRET_KEY=... \
     hudik/hoodik migrate-storage
   ```

   The command uploads all chunk files from `DATA_DIR` to S3. It is idempotent — already-uploaded files are skipped, so it is safe to re-run if interrupted.

4. Set `STORAGE_PROVIDER=s3` and restart:

   ```shell
   docker compose up -d
   ```

5. Verify everything works. The local chunk files can be kept as a backup until you are confident.

---

## Development

See [DEVELOPMENT.md](./DEVELOPMENT.md) for setup instructions, available `just` recipes, testing, and CI.

---

## License

[CC BY-NC 4.0](./LICENSE.md) — free for personal and non-commercial use. For commercial licensing, contact [hello@hudik.eu](mailto:hello@hudik.eu).

---

## Authors

Created and maintained by [Tibor Hudik](https://github.com/htunlogic).

Community patches are welcome and appreciated. Everyone who has sent one is listed in the [contributors graph](https://github.com/hudikhq/hoodik/graphs/contributors).

Logo design by [Nikola Matošević — Your Dear Designer](https://yourdeardesigner.com/) ❤️
