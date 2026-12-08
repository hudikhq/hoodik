//! How many bytes a file version may store.
//!
//! Quotas, per user and per instance, are charged on the `size` a client
//! declares at create or replace time. What it then uploads is ciphertext:
//! each chunk is its share of that plaintext plus the cipher's fixed overhead
//! (format tag, nonce, authentication tag). The upload routes keep every
//! version within `size + chunks * overhead`, and every chunk within
//! `min(size, MAX_CHUNK_SIZE_BYTES) + overhead`.
//!
//! Neither bound depends on how a client splits the file: chunk sizes stay
//! the client's choice, up to [`fs::MAX_CHUNK_SIZE_BYTES`].

use std::str::FromStr;

use cryptfns::cipher::Cipher;
use error::{AppResult, Error};

use crate::data::app_file::AppFile;

/// Per-chunk ciphertext overhead of a file's cipher, measured by
/// [`Cipher::overhead`]. A name the server does not know gets the largest
/// overhead of the ciphers it does, so it cannot loosen the bound.
pub(crate) fn chunk_overhead(cipher: &str) -> u64 {
    let measured = |c: Cipher| c.overhead().map(|o| o as u64).ok();
    Cipher::from_str(cipher)
        .ok()
        .and_then(measured)
        .unwrap_or_else(|| {
            [
                Cipher::Ascon128a,
                Cipher::ChaCha20Poly1305,
                Cipher::Aegis128L,
                Cipher::Aegis256,
            ]
            .into_iter()
            .filter_map(measured)
            .max()
            .unwrap_or(0)
        })
}

/// Most bytes the version being uploaded may hold in total.
pub(crate) fn version_allowance(file: &AppFile) -> u64 {
    let size = file.target_size().unwrap_or(0).max(0) as u64;
    let chunks = file.target_chunks().unwrap_or(0).max(0) as u64;
    size.saturating_add(chunks.saturating_mul(chunk_overhead(&file.cipher)))
}

/// Most bytes one chunk of the version being uploaded may hold.
pub(crate) fn chunk_allowance(file: &AppFile) -> u64 {
    let size = file.target_size().unwrap_or(0).max(0) as u64;
    size.min(fs::MAX_CHUNK_SIZE_BYTES)
        .saturating_add(chunk_overhead(&file.cipher))
}

/// Refuses chunk `chunk` of `len` bytes when it, or the version it lands in,
/// would exceed what the declared size allows. `stored` is what the version
/// already holds; a chunk being written again replaces its stored length.
pub(crate) fn check_chunk(
    file: &AppFile,
    stored: &[(i64, u64)],
    chunk: i64,
    len: u64,
) -> AppResult<()> {
    if len > chunk_allowance(file) {
        return Err(Error::as_validation("chunk", "chunk_exceeds_declared_size"));
    }
    let others: u64 = stored
        .iter()
        .filter(|(index, _)| *index != chunk)
        .map(|(_, bytes)| *bytes)
        .sum();
    check_total(file, others.saturating_add(len))
}

/// Refuses a version whose stored bytes exceed what the declared size allows.
pub(crate) fn check_total(file: &AppFile, total: u64) -> AppResult<()> {
    if total > version_allowance(file) {
        return Err(Error::as_validation("size", "stored_bytes_exceed_declared"));
    }
    Ok(())
}

/// Every chunk but the only chunk of an empty file carries at least one byte
/// of the declared plaintext, so a file cannot declare more chunks than bytes.
/// Without this bound the per-chunk overhead allowance would grow with a chunk
/// count the client is free to inflate.
pub(crate) fn chunks_fit_size(size: i64, chunks: i64) -> bool {
    chunks <= size.max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_ciphers_get_the_largest_overhead() {
        let known: Vec<u64> = ["ascon128a", "chacha20poly1305", "aegis128l", "aegis256"]
            .into_iter()
            .map(chunk_overhead)
            .collect();
        assert!(known.iter().all(|o| *o > 0));
        assert_eq!(chunk_overhead("not-a-cipher"), *known.iter().max().unwrap());
    }

    #[test]
    fn encrypted_chunks_fit_their_allowance_exactly() {
        for cipher in [
            Cipher::Ascon128a,
            Cipher::ChaCha20Poly1305,
            Cipher::Aegis128L,
            Cipher::Aegis256,
        ] {
            let key = cipher.generate_key().unwrap();
            let chunk = cipher.encrypt_chunk(&key, 0, 1, vec![7; 1000]).unwrap();
            assert_eq!(chunk.len() as u64, 1000 + chunk_overhead(cipher.as_str()));
        }
    }

    #[test]
    fn chunk_count_is_bounded_by_size() {
        assert!(chunks_fit_size(0, 1));
        assert!(chunks_fit_size(1, 1));
        assert!(!chunks_fit_size(1, 2));
        assert!(chunks_fit_size(10 * 1024 * 1024, 3));
        assert!(!chunks_fit_size(1, 100_000_000));
    }
}
