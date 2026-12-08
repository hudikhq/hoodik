use crate::checksum;
use crate::config::{
    UploadHashOptions, CHUNK_SIZE_BYTES, CONCURRENT_UPLOADS_IN_FLIGHT,
    ENCRYPTED_CHUNKS_BUFFER_LIMIT, MAX_UPLOAD_RETRIES,
};
use crate::error::{Error, HttpError, Result};
use crate::platform::{DataSource, HttpClient, ProgressReporter};
use crate::types::{Auth, FileHashes, KeyedHashes};
use crate::upload_trace;
use digest::Digest;
use futures::future::{FutureExt, LocalBoxFuture};
use futures::stream::{FuturesUnordered, StreamExt};
use std::collections::{HashSet, VecDeque};
use std::str::FromStr;

/// Called for every plaintext chunk in order when SHA-256 (and optional other hashes) are
/// offloaded to a separate execution context (e.g. a dedicated Web Worker).
///
/// The host is responsible for feeding the received chunks into its own digest and calling
/// `PUT .../hashes` after the upload completes.  When this hook is provided together with
/// `UploadHashOptions { inline_sha256: false }`, the Rust upload pipeline deliberately skips
/// all inline hashing and calls this hook instead, enabling fully parallel hash computation.
pub trait PlaintextChunkHook {
    fn on_plaintext_chunk(&self, data: &[u8]);
}

/// Configuration and entry point for a chunked, client-side-encrypted file upload.
///
/// Build with [`Uploader::new`], optionally customise with the builder methods, then call
/// [`Uploader::run`] to execute the transfer.
///
/// # Example
/// ```rust,ignore
/// let hashes = Uploader::new(auth, file_id, encryption_key)
///     .with_already_uploaded(&[0, 2])      // resume: skip chunks 0 and 2
///     .with_hash_options(UploadHashOptions::default())
///     .run(&http, &source, &progress, None)
///     .await?;
/// ```
pub struct Uploader {
    auth: Auth,
    file_id: String,
    encryption_key: Vec<u8>,
    already_uploaded: HashSet<u64>,
    hash_options: UploadHashOptions,
    cipher: String,
    direct_urls: Option<Vec<String>>,
}

impl Uploader {
    /// Create a new uploader.  Defaults to all optional hashes enabled and inline SHA-256.
    pub fn new(auth: Auth, file_id: impl Into<String>, encryption_key: Vec<u8>) -> Self {
        Self {
            auth,
            file_id: file_id.into(),
            encryption_key,
            already_uploaded: HashSet::new(),
            hash_options: UploadHashOptions::default(),
            cipher: cryptfns::cipher::DEFAULT.to_string(),
            direct_urls: None,
        }
    }

    /// Mark chunks that have already been stored on the server (for resume support).
    ///
    /// These chunks are still read from `source` and hashed (so the final digest is correct),
    /// but they are not re-encrypted or re-uploaded.
    pub fn with_already_uploaded(mut self, chunks: &[u64]) -> Self {
        self.already_uploaded = chunks.iter().copied().collect();
        self
    }

    /// Override which content hashes are computed during the upload.
    ///
    /// Use [`UploadHashOptions::from_disable_mask`] to build this from the bitmask constants
    /// exported by the WASM API (e.g. `transferHashOffloadSha256 | transferHashDisableMd5`).
    pub fn with_hash_options(mut self, opts: UploadHashOptions) -> Self {
        self.hash_options = opts;
        self
    }

    /// Set the cipher to use for chunk encryption (e.g. `"ascon128a"`, `"chacha20poly1305"`).
    /// Defaults to [`cryptfns::cipher::DEFAULT`] when not called.
    pub fn with_cipher(mut self, cipher: impl Into<String>) -> Self {
        self.cipher = cipher.into();
        self
    }

    /// Presigned bucket URLs indexed by chunk, so those chunks are written
    /// straight into storage instead of through the server.
    ///
    /// Each URL is signed over the exact ciphertext length the chunk will
    /// have — see [`encrypted_chunk_sizes`], which is what the caller declared
    /// when it asked for them. An index this does not cover, or covers with an
    /// empty entry, keeps using the relaying route.
    pub fn with_direct_urls(mut self, urls: Vec<String>) -> Self {
        self.direct_urls = Some(urls);
        self
    }

    /// Execute the upload.
    ///
    /// Streams chunks from `source`, hashes them (inline or via `plaintext_hook`), encrypts
    /// each chunk, and uploads them concurrently via `http`.  Progress and cancellation are
    /// reported/checked through `progress`.
    ///
    /// When `hash_options.inline_sha256 = false` (offload mode), `plaintext_hook` **must** be
    /// `Some`; every plaintext chunk is forwarded to the hook in order so the host can compute
    /// the file hash externally (e.g. in a dedicated Web Worker).  The returned [`FileHashes`]
    /// will contain an empty `sha256` string in that case — the host is responsible for
    /// submitting the real hash via `PUT .../hashes` after this call returns.
    pub async fn run(
        &self,
        http: &dyn HttpClient,
        source: &dyn DataSource,
        progress: &dyn ProgressReporter,
        plaintext_hook: Option<&dyn PlaintextChunkHook>,
    ) -> Result<FileHashes> {
        upload_file(
            http,
            source,
            progress,
            &self.auth,
            &self.file_id,
            &self.encryption_key,
            &self.already_uploaded.iter().copied().collect::<Vec<_>>(),
            self.hash_options,
            plaintext_hook,
            &self.cipher,
            self.direct_urls.as_deref(),
        )
        .await
    }
}

/// Incremental hash state accumulated over all plaintext chunks during upload.
///
/// Only handles the **inline** hashing path.  When `inline_sha256 = false` (offload mode),
/// [`HashState::update_inline`] is a no-op and [`HashState::finalize`] returns empty strings —
/// the host computes hashes externally via [`PlaintextChunkHook`].
struct HashState {
    h_sha256: sha2::Sha256,
    h_md5: Option<md5::Md5>,
    h_sha1: Option<sha1::Sha1>,
    h_blake2b: Option<blake2::Blake2b512>,
    /// When false the upload WASM does not compute hashes; the host handles it externally.
    inline_sha256: bool,
}

impl HashState {
    fn new(opts: &UploadHashOptions) -> Self {
        Self {
            h_sha256: sha2::Sha256::new(),
            h_md5: opts.md5.then(md5::Md5::new),
            h_sha1: opts.sha1.then(sha1::Sha1::new),
            h_blake2b: opts.blake2b.then(blake2::Blake2b512::new),
            inline_sha256: opts.inline_sha256,
        }
    }

    /// Feed a plaintext chunk into all active digest algorithms.
    ///
    /// No-op when `inline_sha256 = false` (offload mode) — the host is hashing externally.
    fn update_inline(&mut self, data: &[u8]) {
        if !self.inline_sha256 {
            return;
        }
        self.h_sha256.update(data);
        if let Some(ref mut h) = self.h_md5 {
            h.update(data);
        }
        if let Some(ref mut h) = self.h_sha1 {
            h.update(data);
        }
        if let Some(ref mut h) = self.h_blake2b {
            h.update(data);
        }
    }

    /// Finalise all digests and return the computed [`FileHashes`].
    ///
    /// In offload mode the `sha256` field (and optional hash fields) will be empty strings —
    /// the caller should not submit these to the server; the host will do so after obtaining
    /// the real hashes from the external hash worker.
    fn finalize(self) -> FileHashes {
        if self.inline_sha256 {
            FileHashes {
                md5: self.h_md5.map(|h| hex::encode(h.finalize())),
                sha1: self.h_sha1.map(|h| hex::encode(h.finalize())),
                sha256: hex::encode(self.h_sha256.finalize()),
                blake2b: self.h_blake2b.map(|h| hex::encode(h.finalize())),
            }
        } else {
            // Offload mode: hashes are computed externally by the host (e.g. hash-worker).
            FileHashes {
                md5: None,
                sha1: None,
                sha256: String::new(),
                blake2b: None,
            }
        }
    }
}

/// Run a full chunked, encrypted upload of a file.
///
/// Reads and hashes chunks **in order** (streaming digests). Chunks are then encrypted and
/// queued for upload with two independent limits:
/// - max active HTTP uploads: [`CONCURRENT_UPLOADS_IN_FLIGHT`]
/// - max encrypted chunks buffered in memory (uploading + waiting): [`ENCRYPTED_CHUNKS_BUFFER_LIMIT`]
///   This keeps encryption flowing while bounding memory usage.
///
/// Use `hash_options` to skip optional algorithms; SHA-256 is always computed unless offloaded.
/// Chunks in `already_uploaded` are read for hashing but skip encryption and upload.
///
/// This free function is the backward-compatible entry point used by tests.
/// New code should prefer the [`Uploader`] builder API.
#[allow(clippy::too_many_arguments)]
pub async fn upload_file(
    http: &dyn HttpClient,
    source: &dyn DataSource,
    progress: &dyn ProgressReporter,
    auth: &Auth,
    file_id: &str,
    encryption_key: &[u8],
    already_uploaded: &[u64],
    hash_options: UploadHashOptions,
    plaintext_hook: Option<&dyn PlaintextChunkHook>,
    cipher: &str,
    direct_urls: Option<&[String]>,
) -> Result<FileHashes> {
    // When inline_sha256 = false and no hook is provided, all hash computation is skipped.
    // The caller is responsible for computing and submitting hashes via another mechanism.

    let total_size = source.total_size();
    let total_chunks = compute_chunk_count(total_size);
    let already_uploaded_set: HashSet<u64> = already_uploaded.iter().copied().collect();

    let mut hash_state = HashState::new(&hash_options);

    upload_trace::hash_log(&format!(
        "[transfer:hash] file_id={} inline_sha256={} md5={} sha1={} blake2b={} plaintext_hook={}",
        short_id(file_id),
        hash_options.inline_sha256,
        hash_options.md5,
        hash_options.sha1,
        hash_options.blake2b,
        plaintext_hook.is_some()
    ));

    // Run the main upload pipeline (reads, hashes, encrypts, uploads concurrently).
    run_upload_pipeline(
        http,
        source,
        progress,
        auth,
        file_id,
        encryption_key,
        &already_uploaded_set,
        total_size,
        total_chunks,
        &mut hash_state,
        plaintext_hook,
        cipher,
        direct_urls,
    )
    .await?;

    // A chunk written straight into the bucket tells this server nothing, so
    // the version is still uncommitted at this point. Whenever a direct
    // manifest is in play the client is the only party that can say "done" —
    // including a resume that found every chunk already stored and uploaded
    // nothing at all, which is exactly the run that exists to deliver the
    // finalize its predecessor never got to. The server treats a repeated
    // finalize as a no-op, so saying it once too often costs nothing, while
    // the old any-new-direct-chunk condition left fully-stored files
    // uncommitted forever.
    if direct_urls.is_some() {
        // Same bounded retry the chunks get. This is the one request that
        // commits a fully-stored upload, so a single transient failure must
        // not mark gigabytes of landed ciphertext as failed — and finalize is
        // idempotent, so a retry after an ambiguous outcome is safe.
        let mut attempt = 0;
        loop {
            match http.finalize_upload(auth, file_id).await {
                Ok(()) => break,
                Err(_) if attempt < MAX_UPLOAD_RETRIES => attempt += 1,
                Err(e) => {
                    // Reported the way a failed chunk is, not only returned:
                    // the host has already been told every chunk landed, and
                    // without this the upload it is watching simply stops
                    // producing events while the file stays uncommitted.
                    progress.on_error(file_id, &format!("Failed to commit the upload: {e}"));
                    return Err(e);
                }
            }
        }
    }

    let hashes = hash_state.finalize();

    upload_trace::hash_log(&format!(
        "[transfer:hash] file_id={} inline_sha256={} sha256_len={} md5={} sha1={} blake2b={}",
        short_id(file_id),
        hash_options.inline_sha256,
        hashes.sha256.len(),
        hashes.md5.is_some(),
        hashes.sha1.is_some(),
        hashes.blake2b.is_some(),
    ));

    // In inline mode the Rust side submits the sha256 keyed under the file's
    // search key. The other digests stay local. In offload mode the host
    // (e.g. sw.ts) submits the keyed digest after the hash-worker finalises,
    // so we skip the PUT here.
    if hash_options.inline_sha256 {
        match KeyedHashes::from_sha256(encryption_key, &hashes.sha256) {
            Ok(keyed) => {
                if let Err(e) = http.update_hashes(auth, file_id, &keyed).await {
                    progress.on_error(file_id, &format!("Failed to update hashes: {e}"));
                }
            }
            Err(e) => progress.on_error(file_id, &format!("Failed to key the content digest: {e}")),
        }
    }
    progress.on_complete(file_id);

    Ok(hashes)
}

/// Inner upload pipeline: streams chunks, hashes them, encrypts, and manages the concurrent
/// HTTP upload queue.
///
/// Operates in two concurrent stages connected by a bounded in-memory queue:
/// 1. **Producer** (this loop): reads plaintext → hashes → encrypts → pushes to `encrypted_waiting`
/// 2. **Consumer** ([`pump_uploads`]): pops from `encrypted_waiting` → dispatches HTTP uploads
///
/// Two limits prevent unbounded memory growth:
/// - [`ENCRYPTED_CHUNKS_BUFFER_LIMIT`]: total encrypted chunks in memory (waiting + in-flight)
/// - [`CONCURRENT_UPLOADS_IN_FLIGHT`]: HTTP requests in flight simultaneously
#[allow(clippy::too_many_arguments)]
async fn run_upload_pipeline<'a>(
    http: &'a dyn HttpClient,
    source: &'a dyn DataSource,
    progress: &'a dyn ProgressReporter,
    auth: &'a Auth,
    file_id: &'a str,
    encryption_key: &'a [u8],
    already_uploaded: &'a HashSet<u64>,
    total_size: u64,
    total_chunks: u64,
    hash_state: &mut HashState,
    plaintext_hook: Option<&'a dyn PlaintextChunkHook>,
    cipher: &str,
    direct_urls: Option<&'a [String]>,
) -> Result<()> {
    let mut in_flight: FuturesUnordered<LocalBoxFuture<'a, Result<u64>>> = FuturesUnordered::new();
    let mut encrypted_waiting = VecDeque::<EncryptedChunk>::new();
    let in_flight_cap = CONCURRENT_UPLOADS_IN_FLIGHT;
    // Start HTTP uploads as soon as at least one encrypted chunk is buffered —
    // this prevents uploads from waiting until the full buffer is filled.
    let preparing_threshold = 1;
    let mut preparing = true;
    let t_upload_start = upload_trace::now_ms();
    let mut plaintext_hook_calls: u64 = 0;
    let mut first_hook_chunk_len: u64 = 0;
    let mut hooked_once = false;

    upload_trace::log(&format!(
        "[transfer:upload] start file_id={} total_chunks={} cap={}",
        short_id(file_id),
        total_chunks,
        in_flight_cap
    ));

    for chunk in 0..total_chunks {
        // Cooperative cancellation check — polled every 8 chunks to avoid call overhead.
        if chunk % 8 == 0 && progress.is_cancelled(file_id) {
            return Err(Error::Cancelled);
        }

        // Memory backpressure: wait for an upload slot when the buffer is full.
        while in_flight.len() + encrypted_waiting.len() >= ENCRYPTED_CHUNKS_BUFFER_LIMIT {
            preparing = false;
            pump_uploads(
                &mut in_flight,
                &mut encrypted_waiting,
                in_flight_cap,
                http,
                auth,
                file_id,
                total_chunks,
                progress,
                direct_urls,
            );
            let t_wait = upload_trace::now_ms();
            upload_trace::log(&format!(
                "[transfer:upload] memory backpressure file_id={} chunk={} uploading={} buffered={} (waiting)",
                short_id(file_id),
                chunk,
                in_flight.len(),
                encrypted_waiting.len()
            ));
            match in_flight.next().await {
                Some(Ok(done_chunk)) => {
                    let wait_ms = upload_trace::now_ms() - t_wait;
                    upload_trace::log(&format!(
                        "[transfer:upload] upload done file_id={} chunk={} after {:.1}ms (still on chunk {})",
                        short_id(file_id),
                        done_chunk,
                        wait_ms,
                        chunk
                    ));
                }
                Some(Err(e)) => {
                    progress.on_error(file_id, &format!("{e}"));
                    return Err(e);
                }
                None => break,
            }
        }

        // Read the next plaintext chunk from the data source.
        let offset = chunk * CHUNK_SIZE_BYTES;
        let length = if chunk == total_chunks - 1 {
            total_size - offset
        } else {
            CHUNK_SIZE_BYTES
        };

        let t_read = upload_trace::now_ms();
        let plaintext = source.read_chunk(offset, length).await?;
        let read_ms = upload_trace::now_ms() - t_read;

        // Hash the plaintext chunk.
        // Two mutually exclusive paths based on whether hashing is done inline or offloaded:
        //   Inline  → update running digests inside this WASM thread.
        //   Offload → forward raw bytes to the host (e.g. dedicated hash Web Worker) via hook.
        let t_hash = upload_trace::now_ms();
        hash_state.update_inline(&plaintext);
        if !hash_state.inline_sha256 {
            if let Some(hook) = plaintext_hook {
                hook.on_plaintext_chunk(&plaintext);
                plaintext_hook_calls += 1;
                if !hooked_once {
                    hooked_once = true;
                    first_hook_chunk_len = plaintext.len() as u64;
                }
            }
        }
        let hash_ms = upload_trace::now_ms() - t_hash;

        // Encrypt and queue the chunk (skip if already stored on the server).
        if !already_uploaded.contains(&chunk) {
            let t_enc = upload_trace::now_ms();
            let encrypted = cryptfns::cipher::Cipher::from_str(cipher)
                .map_err(Error::from)?
                .encrypt_chunk(encryption_key, chunk, total_chunks, plaintext)
                .map_err(Error::from)?;
            let enc_ms = upload_trace::now_ms() - t_enc;
            if encrypted.is_empty() {
                return Err(Error::Io(format!(
                    "Encryption produced empty output for chunk {chunk}"
                )));
            }

            let crc = checksum::crc16(&encrypted);
            encrypted_waiting.push_back(EncryptedChunk {
                chunk,
                encrypted,
                crc,
            });
            upload_trace::log(&format!(
                "[transfer:upload] chunk {} encrypted in {:.1}ms (buffered={})",
                chunk,
                enc_ms,
                encrypted_waiting.len()
            ));

            // Begin dispatching uploads once we have at least `preparing_threshold` buffered.
            if !preparing || encrypted_waiting.len() >= preparing_threshold {
                preparing = false;
                pump_uploads(
                    &mut in_flight,
                    &mut encrypted_waiting,
                    in_flight_cap,
                    http,
                    auth,
                    file_id,
                    total_chunks,
                    progress,
                    direct_urls,
                );
                if let Err(e) = poll_ready_uploads(&mut in_flight) {
                    progress.on_error(file_id, &format!("{e}"));
                    return Err(e);
                }
            }
        }

        if !already_uploaded.contains(&chunk) {
            upload_trace::log(&format!(
                "[transfer:upload] chunk {} read {:.1}ms hash {:.1}ms (uploading={} buffered={} elapsed {:.0}ms)",
                chunk,
                read_ms,
                hash_ms,
                in_flight.len(),
                encrypted_waiting.len(),
                upload_trace::now_ms() - t_upload_start
            ));
        } else {
            upload_trace::log(&format!(
                "[transfer:upload] chunk {} skip upload (already stored) read {:.1}ms hash {:.1}ms",
                chunk, read_ms, hash_ms
            ));
        }
    }

    // Dispatch any remaining buffered chunks that weren't dispatched in the loop above.
    pump_uploads(
        &mut in_flight,
        &mut encrypted_waiting,
        in_flight_cap,
        http,
        auth,
        file_id,
        total_chunks,
        progress,
        direct_urls,
    );
    upload_trace::log(&format!(
        "[transfer:upload] main loop done file_id={} draining uploading={} buffered={}",
        short_id(file_id),
        in_flight.len(),
        encrypted_waiting.len()
    ));

    // Drain: wait for all in-flight uploads and dispatch any still-waiting chunks.
    let t_drain = upload_trace::now_ms();
    while !encrypted_waiting.is_empty() || !in_flight.is_empty() {
        // The producer loop above polls for cancellation too, but it only
        // runs while the encrypted buffer is full — which for anything under
        // that buffer's worth never happens. A small file is read, hashed and
        // encrypted faster than a hand can reach the cancel button, and every
        // one of its uploads then happens here. Without this the file lands
        // and commits after the user cancelled it.
        if progress.is_cancelled(file_id) {
            return Err(Error::Cancelled);
        }

        pump_uploads(
            &mut in_flight,
            &mut encrypted_waiting,
            in_flight_cap,
            http,
            auth,
            file_id,
            total_chunks,
            progress,
            direct_urls,
        );
        let Some(result) = in_flight.next().await else {
            break;
        };
        match result {
            Ok(_) => {}
            Err(e) => {
                progress.on_error(file_id, &format!("{e}"));
                return Err(e);
            }
        }
    }
    upload_trace::log(&format!(
        "[transfer:upload] drain done file_id={} in {:.1}ms",
        short_id(file_id),
        upload_trace::now_ms() - t_drain
    ));

    upload_trace::hash_log(&format!(
        "[transfer:hash] pipeline done file_id={} offload_hook_calls={} first_hook_chunk_len={}",
        short_id(file_id),
        plaintext_hook_calls,
        first_hook_chunk_len
    ));

    Ok(())
}

/// Poll the in-flight uploads once, without waiting for any of them.
///
/// An `async fn` does nothing until it is first polled, so a request pushed
/// into `in_flight` is not sent until something polls the set. The producer
/// loop only awaited the set under memory backpressure, which meant the first
/// [`ENCRYPTED_CHUNKS_BUFFER_LIMIT`] chunks were read and encrypted before a
/// single request left, and a file smaller than that buffer was uploaded
/// strictly after it had been encrypted in full. Polling right after each
/// dispatch starts the request immediately, so the network works while the
/// next chunk is encrypted, and settles uploads that have already finished.
///
/// Completions that arrive later are not lost: `FuturesUnordered` queues every
/// woken future and the next poll of the set, here or in an `.await`, runs it.
fn poll_ready_uploads(
    in_flight: &mut FuturesUnordered<LocalBoxFuture<'_, Result<u64>>>,
) -> Result<()> {
    while let Some(Some(result)) = in_flight.next().now_or_never() {
        result?;
    }
    Ok(())
}

/// Move as many chunks as possible from `encrypted_waiting` into `in_flight`,
/// up to `in_flight_cap` concurrent requests.
#[allow(clippy::too_many_arguments)]
fn pump_uploads<'a>(
    in_flight: &mut FuturesUnordered<LocalBoxFuture<'a, Result<u64>>>,
    encrypted_waiting: &mut VecDeque<EncryptedChunk>,
    in_flight_cap: usize,
    http: &'a dyn HttpClient,
    auth: &'a Auth,
    file_id: &'a str,
    total_chunks: u64,
    progress: &'a dyn ProgressReporter,
    direct_urls: Option<&'a [String]>,
) {
    while in_flight.len() < in_flight_cap {
        let Some(next) = encrypted_waiting.pop_front() else {
            break;
        };
        upload_trace::log(&format!(
            "[transfer:upload] dispatch chunk {} (uploading={} buffered={})",
            next.chunk,
            in_flight.len() + 1,
            encrypted_waiting.len()
        ));
        in_flight.push(Box::pin(upload_encrypted(
            http,
            auth,
            file_id,
            next.chunk,
            total_chunks,
            next.crc,
            next.encrypted,
            progress,
            0,
            direct_url(direct_urls, next.chunk),
        )));
    }
}

struct EncryptedChunk {
    chunk: u64,
    encrypted: Vec<u8>,
    crc: String,
}

/// The presigned URL for `chunk`, when the manifest covers it.
///
/// Manifests are indexed by chunk number, so a chunk they do not cover
/// arrives as an empty entry rather than as a shorter array. Either way the
/// chunk keeps using the relaying route, which is what makes a partial
/// manifest usable instead of fatal.
fn direct_url(direct_urls: Option<&[String]>, chunk: u64) -> Option<&str> {
    direct_urls
        .and_then(|urls| urls.get(chunk as usize))
        .map(String::as_str)
        .filter(|url| !url.is_empty())
}

/// Upload one encrypted chunk, retrying on CRC16 checksum mismatch.
///
/// With a presigned URL the chunk goes straight into the bucket, which
/// answers with bytes-accepted and nothing else: there is no checksum to
/// disagree about and no stored count to read back, so neither retry arm
/// below applies. Without one it goes through the server as it always has.
#[allow(clippy::too_many_arguments)]
async fn upload_encrypted(
    http: &dyn HttpClient,
    auth: &Auth,
    file_id: &str,
    chunk: u64,
    total_chunks: u64,
    crc: String,
    encrypted: Vec<u8>,
    progress: &dyn ProgressReporter,
    attempt: u32,
    direct_url: Option<&str>,
) -> Result<u64> {
    let t0 = upload_trace::now_ms();

    if let Some(url) = direct_url {
        match http.put_chunk_direct(url, &encrypted).await {
            Ok(()) => {
                upload_trace::log(&format!(
                    "[transfer:upload] chunk {} direct ok total {:.1}ms",
                    chunk,
                    upload_trace::now_ms() - t0
                ));
                progress.on_chunk_uploaded(file_id, chunk, total_chunks, false);
                return Ok(chunk);
            }
            // Buckets shed load with transient 5xx answers that every S3 SDK
            // retries, so one of those must not sink a multi-gigabyte upload
            // on its last chunk. Retry the same URL a bounded number of
            // times, then let the chunk fall through to the relaying route:
            // a direct-path failure degrades to a slower upload, not a dead
            // one.
            Err(_) if attempt < MAX_UPLOAD_RETRIES => {
                return Box::pin(upload_encrypted(
                    http,
                    auth,
                    file_id,
                    chunk,
                    total_chunks,
                    crc,
                    encrypted,
                    progress,
                    attempt + 1,
                    Some(url),
                ))
                .await;
            }
            Err(e) => {
                upload_trace::log(&format!(
                    "[transfer:upload] chunk {} direct failed after {} attempts, relaying: {}",
                    chunk,
                    attempt + 1,
                    e
                ));
            }
        }
    }

    let t_http = upload_trace::now_ms();
    match http
        .upload_chunk(auth, file_id, chunk, &crc, &encrypted)
        .await
    {
        Ok(resp) => {
            let http_ms = upload_trace::now_ms() - t_http;
            upload_trace::log(&format!(
                "[transfer:upload] chunk {} HTTP ok http {:.1}ms total {:.1}ms",
                chunk,
                http_ms,
                upload_trace::now_ms() - t0
            ));
            let stored = resp.chunks_stored.unwrap_or(0) as u64;
            let is_done = stored == total_chunks;
            progress.on_chunk_uploaded(file_id, chunk, total_chunks, is_done);
            Ok(chunk)
        }
        // Checksum mismatch — server received corrupted bytes; retry the same encrypted data.
        Err(Error::Http(HttpError { validation, .. }))
            if validation
                .as_ref()
                .is_some_and(|v| v.contains_key("checksum"))
                && attempt < MAX_UPLOAD_RETRIES =>
        {
            Box::pin(upload_encrypted(
                http,
                auth,
                file_id,
                chunk,
                total_chunks,
                crc,
                encrypted,
                progress,
                attempt + 1,
                None,
            ))
            .await
        }
        // Chunk already stored — treat as success (idempotent).
        Err(Error::Http(HttpError { validation, .. }))
            if validation
                .as_ref()
                .is_some_and(|v| v.get("chunk").is_some_and(|v| v == "chunk_already_exists")) =>
        {
            progress.on_chunk_uploaded(file_id, chunk, total_chunks, false);
            Ok(chunk)
        }
        Err(e) => Err(e),
    }
}

/// The exact ciphertext length of every chunk of a `total_size`-byte file
/// encrypted with `cipher`, indexed by chunk.
///
/// A caller asking for presigned upload URLs has to declare these before it
/// has encrypted anything, because the server signs each length into its URL
/// and the bucket refuses a body of any other size. Chunking here is the same
/// arithmetic [`run_upload_pipeline`] runs, and the per-chunk overhead comes
/// from the cipher itself, so the two cannot disagree.
pub fn encrypted_chunk_sizes(cipher: &str, total_size: u64) -> Result<Vec<u64>> {
    let overhead = cryptfns::cipher::Cipher::from_str(cipher)
        .map_err(Error::from)?
        .overhead()
        .map_err(Error::from)? as u64;

    let total_chunks = compute_chunk_count(total_size);

    Ok((0..total_chunks)
        .map(|chunk| {
            let offset = chunk * CHUNK_SIZE_BYTES;
            let plaintext = (total_size - offset).min(CHUNK_SIZE_BYTES);
            plaintext + overhead
        })
        .collect())
}

/// Compute the number of chunks required to upload `total_size` bytes.
/// An empty file still requires one (empty) chunk.
pub(crate) fn compute_chunk_count(total_size: u64) -> u64 {
    if total_size == 0 {
        return 1;
    }
    total_size.div_ceil(CHUNK_SIZE_BYTES)
}

fn short_id(id: &str) -> &str {
    id.get(..8).unwrap_or(id)
}

#[cfg(test)]
mod hash_vectors {
    use super::HashState;
    use crate::config::UploadHashOptions;

    /// Plaintext digests computed with the digest 0.10 crates
    /// (md-5 0.10.6, sha1 0.10.6, sha2 0.10.9, blake2 0.10.6)
    /// before this crate moved to 0.11. `update` is split in half so a
    /// change in incremental hashing fails even when one-shot still matches.
    struct Vector {
        data: &'static [u8],
        md5: &'static str,
        sha1: &'static str,
        sha256: &'static str,
        blake2b: &'static str,
    }

    const VECTORS: &[Vector] = &[
        Vector {
            data: b"",
            md5: "d41d8cd98f00b204e9800998ecf8427e",
            sha1: "da39a3ee5e6b4b0d3255bfef95601890afd80709",
            sha256: "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            blake2b: "786a02f742015903c6c6fd852552d272912f4740e15847618a86e217f71f5419d25e1031afee585313896444934eb04b903a685b1448b755d56f701afe9be2ce",
        },
        Vector {
            data: b"abc",
            md5: "900150983cd24fb0d6963f7d28e17f72",
            sha1: "a9993e364706816aba3e25717850c26c9cd0d89d",
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            blake2b: "ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923",
        },
        Vector {
            data: b"hoodik-hash-kat-v1",
            md5: "bfc05a290445467b08d6395174670e41",
            sha1: "e73df79adc2cc7d9f744892163823a5a31cb6160",
            sha256: "7933a7d89be83851d5628e67513146985a15db09d2623f4c5791fa6383c9a6ba",
            blake2b: "b76a1a267a6e9764b7dc824d17dac3f84cfe9b252fbb364a1f49133471145cf9c619e18ecec0ddd37bf892090b461477a249d4f4e6e4f8da66adb4ffb38bf632",
        },
        Vector {
            data: b"The quick brown fox jumps over the lazy dog",
            md5: "9e107d9d372bb6826bd81d3542a419d6",
            sha1: "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12",
            sha256: "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592",
            blake2b: "a8add4bdddfd93e4877d2746e62817b116364a1fa7bc148d95090bc7333b3673f82401cf7aa2e4cb1ecd90296e3f14cb5413f8ed77be73045b13914cdcd6a918",
        },
    ];

    fn hash_split(data: &[u8]) -> crate::types::FileHashes {
        let mut state = HashState::new(&UploadHashOptions::default());
        if data.is_empty() {
            state.update_inline(data);
        } else {
            let mid = data.len() / 2;
            state.update_inline(&data[..mid]);
            state.update_inline(&data[mid..]);
        }
        state.finalize()
    }

    #[test]
    fn incremental_hashes_match_digest_0_10() {
        for vector in VECTORS {
            let got = hash_split(vector.data);
            assert_eq!(got.md5.as_deref(), Some(vector.md5), "md5");
            assert_eq!(got.sha1.as_deref(), Some(vector.sha1), "sha1");
            assert_eq!(got.sha256, vector.sha256, "sha256");
            assert_eq!(got.blake2b.as_deref(), Some(vector.blake2b), "blake2b");
        }
    }
}
