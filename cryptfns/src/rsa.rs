//! RSA cryptography functions
//! # Key description
//! Format: PKCS#1
//! Signing scheme: PSS
//! Signing algo: Sha256
//! Encryption scheme: PKCS#1 v1.5
//! Encryption scheme padding: RSA_PKCS1_PADDING
//!
//! Abstraction around [rsa](https://docs.rs/rsa) crate for use within this library.
use crate::error::{CryptoResult, Error};
use rsa::{
    pkcs1::LineEnding,
    pss::{Signature, SigningKey, VerifyingKey},
    sha2::{Digest, Sha256},
    signature::{RandomizedSigner, SignatureEncoding, Verifier},
    Pkcs1v15Encrypt,
};

pub use rsa::traits::PublicKeyParts;
pub type PrivateKey = rsa::PrivateKey;
pub type PublicKey = rsa::PublicKey;

/// `rand::thread_rng` is rand 0.8 (`rand_core` 0.6). rsa 0.10 takes
/// `rand_core` 0.10 (`TryCryptoRng`). `SysRng` is that, backed by the same
/// OS CSPRNG, including the wasm `wasm_js` backend.
fn os_rng() -> getrandom04::SysRng {
    getrandom04::SysRng
}

/// PSS salt length: the maximum the modulus leaves room for. That was the
/// rsa crate's default up to 0.8, so it is what every client has ever
/// signed with and what the stored share signatures carry. The crate now
/// defaults to the digest length and verifies strictly, so the length is
/// pinned here on both sides rather than following the default.
fn pss_salt_len(key: &impl PublicKeyParts) -> usize {
    key.size() - 2 - <Sha256 as Digest>::output_size()
}

/// Generate fingerprint from private or public key
pub fn fingerprint<T: PublicKeyParts>(key: T) -> CryptoResult<String> {
    // Trimmed big-endian modulus, no leading zeros. Same bytes as
    // `num_bigint::BigUint::to_bytes_be` on rsa 0.9.
    let n = key.n().to_be_bytes_trimmed_vartime();

    Ok(sha256::digest(hex::encode(n.as_ref())))
}

/// Operations performed with a private key
pub mod private {
    use rsa::{
        pkcs1::{DecodeRsaPrivateKey, EncodeRsaPrivateKey},
        Oaep,
    };

    use super::*;

    /// Generate a new private key.
    pub fn generate() -> CryptoResult<PrivateKey> {
        PrivateKey::new(&mut os_rng(), 2048).map_err(Error::from)
    }

    /// Convert a private key to string
    pub fn to_string(key: &PrivateKey) -> CryptoResult<String> {
        key.to_pkcs1_pem(LineEnding::LF)
            .map_err(Error::from)
            .map(|s| s.to_string())
    }

    /// Generate a new private key from string
    pub fn from_str(input: &str) -> CryptoResult<PrivateKey> {
        let input = input.replace("\r\n", "\n");
        PrivateKey::from_pkcs1_pem(&input).map_err(Error::from)
    }

    /// Sign raw bytes with a private key. Returns a base64-encoded signature.
    /// Sharing's signed-payload protocol requires signing DER-encoded
    /// payloads alongside a domain-prefix, which are not UTF-8 strings.
    pub fn sign_with_bytes(message: &[u8], key: PrivateKey) -> CryptoResult<String> {
        let salt_len = pss_salt_len(&key);
        let signing_key = SigningKey::<Sha256>::new_with_salt_len(key, salt_len);
        let mut rng = os_rng();
        let signature = signing_key.try_sign_with_rng(&mut rng, message)?;

        Ok(crate::base64::encode(signature.to_bytes()))
    }

    /// Sign a message with private key
    pub fn sign_with(message: &str, key: PrivateKey) -> CryptoResult<String> {
        sign_with_bytes(message.as_bytes(), key)
    }

    /// Sign a message with private key input string
    pub fn sign(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        sign_with(message, key)
    }

    /// Sign raw bytes with a PEM-encoded private key.
    pub fn sign_bytes(message: &[u8], key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        sign_with_bytes(message, key)
    }

    /// Decrypt some data with private key.
    ///
    /// PKCS#1 v1.5 in rsa 0.10 uses implicit rejection. A ciphertext of the
    /// right length under the wrong key, or with broken padding, can come
    /// back as synthetic plaintext rather than an error. `Ok` is not proof
    /// the ciphertext was made for this key. A wrong length still errors.
    pub fn decrypt_with(data: &[u8], key: PrivateKey) -> CryptoResult<Vec<u8>> {
        key.decrypt(Pkcs1v15Encrypt, data).map_err(Error::from)
    }

    /// Decrypt some data with private key (pkcs1_oaep)
    pub fn decrypt_oaep_with(data: &[u8], key: PrivateKey) -> CryptoResult<Vec<u8>> {
        let mut rng = os_rng();
        key.decrypt_blinded(&mut rng, Oaep::<Sha256>::new(), data)
            .map_err(Error::from)
    }

    /// Decrypt a base64 message with private key input string and output UTF8 string
    pub fn decrypt(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let decrypted = decrypt_with(crate::base64::decode(message)?.as_slice(), key)?;

        String::from_utf8(decrypted).map_err(Error::from)
    }

    /// Decrypt a hex message with private key input string and output UTF8 string
    pub fn decrypt_hex(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let decrypted = decrypt_with(hex::decode(message)?.as_slice(), key)?;

        String::from_utf8(decrypted).map_err(Error::from)
    }

    /// Decrypt a base64 message with private key input string and output UTF8 string (pkcs1_oaep)
    pub fn decrypt_oaep(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let decrypted = decrypt_oaep_with(crate::base64::decode(message)?.as_slice(), key)?;

        String::from_utf8(decrypted).map_err(Error::from)
    }

    /// Decrypt a base64 message with private key input string and output UTF8 string (pkcs1_oaep)
    pub fn decrypt_oaep_hex(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let decrypted = decrypt_oaep_with(hex::decode(message)?.as_slice(), key)?;

        String::from_utf8(decrypted).map_err(Error::from)
    }
}

/// Operations performed with a public key
pub mod public {
    use std::convert::TryFrom;

    use rsa::{
        pkcs1::{DecodeRsaPublicKey, EncodeRsaPublicKey},
        Oaep,
    };

    use super::*;

    /// Convert a public key to string
    pub fn to_string(key: &PublicKey) -> CryptoResult<String> {
        key.to_pkcs1_pem(LineEnding::LF).map_err(Error::from)
    }

    /// Generate a public key from private key
    pub fn from_private(private_key: &PrivateKey) -> CryptoResult<PublicKey> {
        Ok(private_key.to_public_key())
    }

    /// Generate a public key from string
    pub fn from_str(input: &str) -> CryptoResult<PublicKey> {
        let input = input.replace("\r\n", "\n");
        PublicKey::from_pkcs1_pem(&input).map_err(Error::from)
    }

    /// PKCS#1 DER bytes of the public key — the raw octet string the
    /// `MemberSigPayloadV1` encoder needs. The PEM-stored form is just
    /// base64(DER) + armor, so the DER body is recovered without a
    /// re-encode by going through the typed `RsaPublicKey` first.
    pub fn to_pkcs1_der(input: &str) -> CryptoResult<Vec<u8>> {
        let key = from_str(input)?;
        let doc = key.to_pkcs1_der().map_err(Error::from)?;
        Ok(doc.as_bytes().to_vec())
    }

    /// Inverse of [`to_pkcs1_der`]: rebuild the armored PEM from the stored
    /// PKCS#1 DER so a superseded RSA key can be re-loaded for verification.
    pub fn pem_from_pkcs1_der(der: &[u8]) -> CryptoResult<String> {
        PublicKey::from_pkcs1_der(der)
            .map_err(Error::from)?
            .to_pkcs1_pem(LineEnding::LF)
            .map_err(Error::from)
    }

    /// Verify a signature over raw bytes with a public key. The sharing
    /// protocol signs DER bytes prefixed with a domain separator, so the
    /// server verifies against the exact bytes-as-received (sign-what-you-send).
    pub fn verify_with_bytes(
        message: &[u8],
        signature: &str,
        key: PublicKey,
    ) -> CryptoResult<()> {
        let signature_decoded = crate::base64::decode(signature)?;
        let signature = Signature::try_from(signature_decoded.as_slice())?;
        let salt_len = pss_salt_len(&key);
        let verifying_key = VerifyingKey::<Sha256>::new_with_salt_len(key, salt_len);

        verifying_key
            .verify(message, &signature)
            .map_err(Error::from)
    }

    /// Verify message with public key
    pub fn verify_with(message: &str, signature: &str, key: PublicKey) -> CryptoResult<()> {
        verify_with_bytes(message.as_bytes(), signature, key)
    }

    /// Sign a message with public key input string
    pub fn verify(message: &str, signature: &str, key: &str) -> CryptoResult<()> {
        let key = from_str(key)?;
        verify_with(message, signature, key)
    }

    /// Verify a signature over raw bytes with a PEM-encoded public key.
    pub fn verify_bytes(message: &[u8], signature: &str, key: &str) -> CryptoResult<()> {
        let key = from_str(key)?;
        verify_with_bytes(message, signature, key)
    }

    /// Encrypt a message with public key
    pub fn encrypt_with(data: &[u8], key: PublicKey) -> CryptoResult<Vec<u8>> {
        let mut rng = os_rng();
        key.encrypt(&mut rng, Pkcs1v15Encrypt, data)
            .map_err(Error::from)
    }

    /// Encrypt a message with public key (pksc1_oaep)
    pub fn encrypt_oaep_with(data: &[u8], key: PublicKey) -> CryptoResult<Vec<u8>> {
        let mut rng = os_rng();
        key.encrypt(&mut rng, Oaep::<Sha256>::new(), data)
            .map_err(Error::from)
    }

    /// Encrypt a message with public key
    pub fn encrypt(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let encrypted = encrypt_with(message.as_bytes(), key)?;

        Ok(crate::base64::encode(encrypted))
    }

    /// Encrypt a message with public key hex
    pub fn encrypt_hex(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let encrypted = encrypt_with(message.as_bytes(), key)?;

        Ok(hex::encode(encrypted))
    }

    /// Encrypt a message with public key (pksc1_oaep)
    pub fn encrypt_oaep(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let encrypted = encrypt_oaep_with(message.as_bytes(), key)?;

        Ok(crate::base64::encode(encrypted))
    }

    /// Encrypt a message with public key (pksc1_oaep) hex
    pub fn encrypt_oaep_hex(message: &str, key: &str) -> CryptoResult<String> {
        let key = from_str(key)?;
        let encrypted = encrypt_oaep_with(message.as_bytes(), key)?;

        Ok(hex::encode(encrypted))
    }
}

#[cfg(feature = "mock")]
pub fn get_string_pubkey() -> CryptoResult<String> {
    public::to_string(&public::from_private(&private::generate().unwrap()).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn _write_file(filename: &str, content: &str) {
        use std::fs::File;
        use std::io::prelude::*;
        let mut file = File::create(filename).unwrap();
        file.write_all(content.as_bytes()).unwrap();
    }

    const PRINT_STUFF: bool = false;

    const TEST_PRIVATE_KEY: &str = "-----BEGIN RSA PRIVATE KEY-----
MIIEowIBAAKCAQEAsMvjT2NZNqJo/3AYHH3RIm5fwmOXabbYxduvtNp33JQQZSPu
S+bbqe97jJXVIRUaEPWf05sCwctmFvxcL77FtWLCxaU8TYz4K59LAPcGLGuQO3Hl
PVFAmBUSMDRaK3T3mwMk/Z3qDi8GyumEmN1UfZtxxfqFfMgIB2b8K6enPSHQHoiq
N7xm8MdaDhZGQnyzgjFAKhKFWiusjKwWHe6vvEOFQkIrdTPwhg7ELCmY+kOuW6g/
giE6XcVx2TPOtG5A5qBeJ+vW8XJHZYfCcLwsDZnirTwUTWORWM2omNbquNATh+Lt
3Vh2Rp/vTZJD4LIeR91o55BWr+NLY2I52eSY6QIDAQABAoIBACiQj3Y+qFCV0RuS
36Vh5ONOieAzM6GI15IGRvlrCwdsXZqnNNzrekkybpmiI0W07scnZGWL8oT+o0zw
2EIINprYrzHkKMLubl6r7OyqwRreDzjkeCGqi/SZGRRAXtQLwWgqv4kFe5eHiLpz
+/2LAwDS8rbnNUudJeJ06bUmgYPP5al+96zivJlXhAINss/t5DYwpwoOR7dPaMz0
Yb4qQW9HT5cMi0giDxF89RIV08rFGkDQEU10/31AqqEr8LYMOn/J/JTRqmqnL/DM
kAdwrO1cwU5tnVIgAjj7ouyukDTvxhhk9otrgAwCP6wSOf7V8P4j4AWMHoVYXDTx
fx0JdQUCgYEA2HlCiRLphR/LSil78B+cR3MCJEtn1gGsUei5R+wkw6rjP6UQaTiQ
X4WAAM04B+ZPlQvtnxt/B9+rmM6UcgfPoWLR8RVOp1XMyL/OTwbgljrQc3bWuBiE
OuoYe2QOEtFYg69V4f37+DnHC2gKbbitw62FhaNbZQHNMfC9soh480cCgYEA0RP5
g/l9K/DALiuRE8wkF8ByfRXsYxUGzOu9B5elvAg89wn/LDzsLFfPBZQ/5jml3r99
kvn+eMzavUbqCMKICgD/XZ4cJucoWm+lPtddj/dce27ePVhhWWC7nQ2IzGdswC0T
1O1n6HIa3cMkeruWg36p137E8AVORXxIoOFJSk8CgYBE7pAeYBRWXOJ6Mi2SMC6u
ndPPxOdCwXOi/Y2Kdorad983VBOevfFTSYqSNsch1NgAqTS4lqPj2PimhxnEGfKm
/HXH5DYQmQTF5DYI+jKoBAB+1BfZtYzdyc+T8y98FIewHzQk66DB0XwtiKrRd551
khrTjEo9Js61mWh+onCJXwKBgB0XeW2KpocZrbP+7eXiTtdbONL83PKAd3zGBHxs
9muufcUmB/KA25/j6/NryGRhexn+bRupW2Y1ou4ZUvE7GDDEKMQ+/s3O9kd3J3gS
AXvJwH2QVK4WgR0tn41f17wRXAl1fD/xdLbcQa6/u3C0b2IGmt1YT1DSfCyg+X4h
OtBzAoGBAMqMskbS24GqN21itBVoP+6njQzyXL8r3H3+MHNbhmzuC9MpfE7v4QMI
IKeXOea5ts/4MTXbxUmzFwzj5gFeThsEykJEdHuWK1fbYW2rxFehXH5spqbrzGQX
ejsNMbtGsAhQfwBrKb6qlyNR6d6bTixhCuqYCTYjRi7AnL9G/w9B
-----END RSA PRIVATE KEY-----";

    const TEST_PUBLIC_KEY: &str = "-----BEGIN RSA PUBLIC KEY-----
MIIBCgKCAQEAsMvjT2NZNqJo/3AYHH3RIm5fwmOXabbYxduvtNp33JQQZSPuS+bb
qe97jJXVIRUaEPWf05sCwctmFvxcL77FtWLCxaU8TYz4K59LAPcGLGuQO3HlPVFA
mBUSMDRaK3T3mwMk/Z3qDi8GyumEmN1UfZtxxfqFfMgIB2b8K6enPSHQHoiqN7xm
8MdaDhZGQnyzgjFAKhKFWiusjKwWHe6vvEOFQkIrdTPwhg7ELCmY+kOuW6g/giE6
XcVx2TPOtG5A5qBeJ+vW8XJHZYfCcLwsDZnirTwUTWORWM2omNbquNATh+Lt3Vh2
Rp/vTZJD4LIeR91o55BWr+NLY2I52eSY6QIDAQAB
-----END RSA PUBLIC KEY-----";

    // const FINGERPRINT: &str = "87ae936e11ec8a34f9d1c62687271ae8cd4b89189533c21e1bb7ddce84d37f86";
    const FINGERPRINT: &str = "2faedc21407fe722acb05ff8474417833337675d5e331249fdb09391377b346b";

    const TEST_SIGNATURE_MESSAGE: &str = "28004708";

    const TEST_ENCRYPTION_MESSAGE: &str = "hello world";

    // Produced by the web client's WASM build of this crate at rsa 0.8, so it
    // carries the maximum-length salt that every shipped client emits. It
    // has to keep verifying for as long as such signatures sit in databases.
    const TEST_SIGNATURE_BASE64: &str = "P2mRiP29GzFxByeERAcOgHqLM3vAR/buU+GohdIDDXBhghNMV1OBtMPmM94OJNuXEzpQFy/ZnsKbLIvOJmf8G1z23QkBqa5yy9K8Pdunks4jzCyoh9djaQGuRJL/VMrbT3QcRAHANmW+NEKz2o7DrJIFgfXcoN4d9F47Gr67OUTeiYoyBlBKsc3s1uo8QaAeZgRIzI+7+CSB7CDRohBYwAsJx/Sqc8Fl3KC7zB5yXwRLX9J8j5ikRvYGdesmN39AmIwLG1l5ntgX666BElbLaDjC9VDgqn43n60lEf1QJkNqlP2vAVYxVxpFhW5Nl0z0Z33HFE5TdCG6/hEkb9QYLg==";

    const _ENCRYPTED_BASE64: &str = "ADtuM6Ns6XIs0Xxw7PWDyZQCMQ/2xYYBtUueh/9LAskhQdGAI1AlhQ07VE78rzfMXWetg+oYm2Vus91UGrauJLgzXFyZqEKSLZ9ei6rxdS6ktxjMwBSlcrQtwiohnLpFhuy9H2FEoC8NxM+UhRqRqjCP7cRUsUpKT6fte4OsJ+UzCOUbaeZoMDRydRZvlfq8Zgk45M1SUnobpJfJ5bYNfwHZQ724NlwxnZIBgmA+XXpVM4nt9lb7Q4/796nKvKFu2/sEWaOsnOj09CE5EQE8vo19CugDTv95r1LcsKN1SjgIKHtLFXdJY0Gtp62F2zR1VjNLN/qT//1DMu/em/m/TA==";

    const _ENCRYPTED_BASE64_OAEP: &str = "FH07X7rxVqjo1w/XGyVCsaLDAO8B07M4WR5nHanBJdCOAKVFFGNpi5uX5NX9oj03iaueFDFnyZwatr68Wr/GZznjAtj7j08CIGCA73AALB5Gi0HMjpDG/BwZcTeRp92e5Qoa2gLee8wOT/NRBChniQ8vS7LqhlxxBHFMM2h/35yhwkfLQ+I6tHcOVjAKj40VWjtV6UvcOsT0ffZIpZNsUX3Fdxhvvf2DaEKRHEIF0j2aO4kaaxnPSoSUkeqj1CFQ+5BhGA2INrU77gnzO76sYdtDsS6Qcojj7y0trxtwhOIrfK2dm9OPCcL8lLiE8LHOCKkes18QQU2oK+zoOS2JMA==";

    fn run_fingerprint_test() {
        let private_key = private::from_str(TEST_PRIVATE_KEY).unwrap();

        let public_key = public::from_private(&private_key).unwrap();
        let public_key2 = public::from_str(TEST_PUBLIC_KEY).unwrap();

        let fingerprint_private = fingerprint(private_key).unwrap();
        let fingerprint_public = fingerprint(public_key).unwrap();
        let fingerprint_public2 = fingerprint(public_key2).unwrap();

        assert_eq!(fingerprint_private, fingerprint_public);
        assert_eq!(fingerprint_public, fingerprint_public2);
        assert_eq!(fingerprint_public2, FINGERPRINT);
    }

    #[test]
    fn get_rsa_key_size() {
        let private = private::generate().unwrap();

        if PRINT_STUFF {
            println!("KeySize from generated: {}", private.size() * 8);

            println!(
                "KeySize from test private key: {}",
                private::from_str(TEST_PRIVATE_KEY).unwrap().size() * 8
            );
        }

        assert_eq!(
            private::from_str(TEST_PRIVATE_KEY).unwrap().size() * 8,
            2048
        );
    }

    #[test]
    fn test_rsa_fingerprint() {
        run_fingerprint_test();
    }

    #[test]
    fn test_rsa_fingerprint_multi_thread() {
        let t1 = std::thread::spawn(run_fingerprint_test);
        let t2 = std::thread::spawn(run_fingerprint_test);
        let t3 = std::thread::spawn(run_fingerprint_test);
        t1.join().unwrap();
        t2.join().unwrap();
        t3.join().unwrap();
    }

    #[test]
    fn test_rsa_key_generating() {
        let private_key = private::generate().unwrap();
        let private_key_string = private::to_string(&private_key).unwrap();
        let private_key = private::from_str(&private_key_string).unwrap();

        let public_key = public::from_private(&private_key).unwrap();
        let public_key_string = public::to_string(&public_key).unwrap();
        let _public_key = public::from_str(&public_key_string).unwrap();
    }

    #[test]
    fn test_rsa_signing_and_verifying() {
        let private_key = private::generate().unwrap();
        let public_key = public::from_private(&private_key).unwrap();

        let signature = private::sign_with(TEST_SIGNATURE_MESSAGE, private_key).unwrap();

        public::verify_with(TEST_SIGNATURE_MESSAGE, &signature, public_key).unwrap();

        let signature = private::sign(TEST_SIGNATURE_MESSAGE, TEST_PRIVATE_KEY).unwrap();

        if PRINT_STUFF {
            println!("signature\n{}", &signature);
        }

        public::verify(TEST_SIGNATURE_MESSAGE, &signature, TEST_PUBLIC_KEY).unwrap();
    }

    #[test]
    fn test_rsa_signature_verification_from_wasm_build() {
        public::verify(
            TEST_SIGNATURE_MESSAGE,
            TEST_SIGNATURE_BASE64,
            TEST_PUBLIC_KEY,
        )
        .unwrap();
    }

    #[test]
    fn test_rsa_encrypt_and_decrypt() {
        let private_key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        let private_key_string = private::to_string(&private_key).unwrap();

        let public_key = public::from_private(&private_key).unwrap();
        let public_key_string = public::to_string(&public_key).unwrap();

        let encrypted = public::encrypt(TEST_ENCRYPTION_MESSAGE, &public_key_string).unwrap();

        if PRINT_STUFF {
            println!("encrypted");
            println!("{}", &encrypted);
        }

        assert_ne!(TEST_ENCRYPTION_MESSAGE, encrypted);

        let decrypted = private::decrypt(&encrypted, &private_key_string).unwrap();

        assert_eq!(TEST_ENCRYPTION_MESSAGE, decrypted);
    }

    #[test]
    fn test_rsa_encrypt_and_decrypt_oaep() {
        let private_key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        let private_key_string = private::to_string(&private_key).unwrap();

        let public_key = public::from_private(&private_key).unwrap();
        let public_key_string = public::to_string(&public_key).unwrap();

        let message = "hello world";
        let encrypted = public::encrypt_oaep(message, &public_key_string).unwrap();

        if PRINT_STUFF {
            println!("encrypted oaep");
            println!("{}", &encrypted);
        }

        assert_ne!(message, encrypted);

        let decrypted = private::decrypt_oaep(&encrypted, &private_key_string).unwrap();

        assert_eq!(message, decrypted);
    }

    #[test]
    fn test_rsa_decrypt_message_from_frontend() {
        let decrypted = private::decrypt(_ENCRYPTED_BASE64, TEST_PRIVATE_KEY)
            .expect("can decrypt message that was encrypted in javascript");

        assert_eq!(decrypted, "hello world");
    }

    #[test]
    #[ignore = "This test is ignored because no matter what I try the oaep encrypted message from javascript cannot be decrypted in rust - or vice versa for that matter"]
    fn test_rsa_decrypt_message_from_frontend_oaep() {
        let decrypted = private::decrypt_oaep(_ENCRYPTED_BASE64_OAEP, TEST_PRIVATE_KEY)
            .expect("can decrypt message that was encrypted in javascript");

        assert_eq!(decrypted, "hello world");
    }

    #[test]
    fn test_rsa_sign_verify_bytes_roundtrip() {
        let message: &[u8] = b"hoodik-share-v1\0\x30\x82\x01\x02\x03\xff\xfe";
        let signature = private::sign_bytes(message, TEST_PRIVATE_KEY).unwrap();
        public::verify_bytes(message, &signature, TEST_PUBLIC_KEY).unwrap();
    }

    #[test]
    fn test_rsa_sign_bytes_delegates_to_string_signing() {
        // String and bytes variants must produce mutually verifiable
        // signatures, since the str path now delegates to the bytes path.
        let message = "28004708";
        let s = private::sign(message, TEST_PRIVATE_KEY).unwrap();
        public::verify_bytes(message.as_bytes(), &s, TEST_PUBLIC_KEY).unwrap();

        let b = private::sign_bytes(message.as_bytes(), TEST_PRIVATE_KEY).unwrap();
        public::verify(message, &b, TEST_PUBLIC_KEY).unwrap();
    }

    #[test]
    fn test_rsa_verify_bytes_rejects_tampered_message() {
        let message: &[u8] = b"hoodik-share-v1\0\x30\x82";
        let signature = private::sign_bytes(message, TEST_PRIVATE_KEY).unwrap();

        let mut tampered = message.to_vec();
        tampered[0] ^= 0x01;
        assert!(public::verify_bytes(&tampered, &signature, TEST_PUBLIC_KEY).is_err());
    }

    // Golden vectors recorded on rsa 0.9.10, before the 0.10 port. They pin
    // every wire and storage format so a crate upgrade cannot silently
    // change what stored keys, ciphertexts and signatures mean.
    // The rsa 0.10 crate ships Wycheproof tests and we are not vendoring them here.
    const GOLDEN_PUBLIC_DER_HEX: &str = "3082010a0282010100b0cbe34f635936a268ff70181c7dd1226e5fc2639769b6d8c5dbafb4da77dc94106523ee4be6dba9ef7b8c95d521151a10f59fd39b02c1cb6616fc5c2fbec5b562c2c5a53c4d8cf82b9f4b00f7062c6b903b71e53d514098151230345a2b74f79b0324fd9dea0e2f06cae98498dd547d9b71c5fa857cc8080766fc2ba7a73d21d01e88aa37bc66f0c75a0e1646427cb38231402a12855a2bac8cac161deeafbc438542422b7533f0860ec42c2998fa43ae5ba83f82213a5dc571d933ceb46e40e6a05e27ebd6f172476587c270bc2c0d99e2ad3c144d639158cda898d6eab8d01387e2eddd5876469fef4d9243e0b21e47dd68e79056afe34b636239d9e498e90203010001";
    const GOLDEN_PKCS1_CIPHERTEXT: &str = "Zr1zYvSugqd+IS8i5E3yxDz5wof6HD5V2PyLWhVCiX5QwGfTaEgzkiHtlJSP9vxLRYqM87hLvlxwxISa8w76FQdJUuIDH5Pif8EBynqmQksy0OkRC5mlCVmCAex5QtjcIe9w3U7xTSB+SpHPoDPlY4qRw4KlbMA84GsoMq58eEAVKX/ds29h1PeSpoCv1ezoI1/+XMp6Y5kFqz4Qizcda0g9LMDE0GtfApdINl8oIaNBQAGB1VysxQE7Mr8Fzs44XINYXyBhJjwxV0JNUXatpP2ymTyq20GrfzcTEl88GlxtZxlCqgKJgLWbLbafD/eijDbDzjpCBzLN3epraOJbqg==";
    const GOLDEN_OAEP_SHA256_CIPHERTEXT: &str = "SG+08D9ta+Iwy2ZUM8ypXBD90l4E3XJx0BR7kPff/SdsA7hYXQF9023L9z/fM2OVec0SNQzVHvDnNI9rRBCS0WYkFgUcLVvuQud5u0JnmBYY02AVGmMFWNp3sjYYxsKEmMGrk2LCyJtxPNn5EPaY3uJOK+OMBA+s0dgffvrgBlzo7D+IwngrSsXD9hA8uGXwdzYd5ZhHLDKHrW/slJf5GnQT5/VHL7nNnZzIDSJjNL4Yu7HfvP7LF5+cqiGALScJ7gUhzYz6Okg1CAcf3xApyT2AhJeErjD4p22hDVRlNZ0hYOhs7ye2HERz51yQN3p+/culdCS4utVYecYe5ayR4A==";
    const GOLDEN_PSS_SIGNATURE: &str = "JwlbcJ1ElR+ZuWI56P6gUgVS/8VTEwTbFFR+FYUv/3bpry2eHGCbMtNEBEueZowyRSjwmdsdkKlrq35lkyXBcinIa5fRBgr6SBKdzB/Nm9G4C8pFQ0jxbU49diTLoEZMDRjB/ArXwF2e//8tAetHpVlqldrbRKauN4LU7fuO+P4lBFV6c09KKqpFZJoiYZO2/g5xXcYyZStAEQNZhdvG+o0tHcz7HkcRlKnEU4OttrtYqGWMhw/u3K1Dhkc8hzG4k9zbt+DtqeSb3McHY9JT4B+22YTqWHXDmit3D+qQOhElOJqdW41BoVOaTmaHl8SaJhVI03c2zxOxGORZRqtWpw==";

    #[test]
    fn golden_private_key_pem_round_trips_byte_identically() {
        let key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        assert_eq!(private::to_string(&key).unwrap().trim(), TEST_PRIVATE_KEY);
    }

    #[test]
    fn golden_private_key_accepts_crlf_pem() {
        let crlf = TEST_PRIVATE_KEY.replace('\n', "\r\n");
        let key = private::from_str(&crlf).unwrap();
        assert_eq!(fingerprint(key).unwrap(), FINGERPRINT);
    }

    #[test]
    fn golden_public_key_pem_and_der_formats() {
        let key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        let public = public::from_private(&key).unwrap();
        assert_eq!(public::to_string(&public).unwrap().trim(), TEST_PUBLIC_KEY);
        assert_eq!(
            hex::encode(public::to_pkcs1_der(TEST_PUBLIC_KEY).unwrap()),
            GOLDEN_PUBLIC_DER_HEX
        );
        let der = hex::decode(GOLDEN_PUBLIC_DER_HEX).unwrap();
        assert_eq!(
            public::pem_from_pkcs1_der(&der).unwrap().trim(),
            TEST_PUBLIC_KEY
        );
    }

    #[test]
    fn golden_key_parts() {
        let key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        assert_eq!(key.size(), 256);
        // `to_bytes_be` was `BigUint`. 0.10's equivalent is the trimmed
        // big-endian encoding (no leading zeros).
        assert_eq!(key.e().to_be_bytes_trimmed_vartime().to_vec(), vec![1, 0, 1]);
        let n = key.n().to_be_bytes_trimmed_vartime();
        assert_eq!(n.len(), 256);
        assert_eq!(n[0], 0xb0);
    }

    #[test]
    fn golden_pkcs1_v15_ciphertext_from_0_9_decrypts() {
        let plain = private::decrypt(GOLDEN_PKCS1_CIPHERTEXT, TEST_PRIVATE_KEY).unwrap();
        assert_eq!(plain, "golden pkcs1 message");
    }

    #[test]
    fn golden_oaep_sha256_ciphertext_from_0_9_decrypts() {
        let plain = private::decrypt_oaep(GOLDEN_OAEP_SHA256_CIPHERTEXT, TEST_PRIVATE_KEY).unwrap();
        assert_eq!(plain, "golden oaep message");
    }

    #[test]
    fn golden_pkcs1_v15_garbage_is_rejected() {
        let mut ct = crate::base64::decode(GOLDEN_PKCS1_CIPHERTEXT).unwrap();
        ct[10] ^= 0x01;
        let key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        // Either an error or (implicit rejection) a value that is not the plaintext.
        match private::decrypt_with(&ct, key) {
            Ok(v) => assert_ne!(v, b"golden pkcs1 message"),
            Err(_) => {}
        }
    }

    #[test]
    fn golden_oaep_wrong_hash_or_garbage_is_rejected() {
        let mut ct = crate::base64::decode(GOLDEN_OAEP_SHA256_CIPHERTEXT).unwrap();
        ct[10] ^= 0x01;
        let key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        assert!(private::decrypt_oaep_with(&ct, key).is_err());
    }

    #[test]
    fn golden_pss_signature_from_0_9_verifies_and_rejects_changes() {
        public::verify_bytes(b"golden pss message", GOLDEN_PSS_SIGNATURE, TEST_PUBLIC_KEY).unwrap();
        assert!(
            public::verify_bytes(b"golden pss messagE", GOLDEN_PSS_SIGNATURE, TEST_PUBLIC_KEY)
                .is_err()
        );
    }

    #[test]
    fn golden_new_signatures_use_max_salt_length() {
        // A signature made now must carry the max-length salt (emsa size
        // minus digest minus 2), which is what stored share signatures hold.
        let sig = private::sign_bytes(b"x", TEST_PRIVATE_KEY).unwrap();
        public::verify_bytes(b"x", &sig, TEST_PUBLIC_KEY).unwrap();
        let key = public::from_str(TEST_PUBLIC_KEY).unwrap();
        let sig_bytes = crate::base64::decode(&sig).unwrap();
        let signature = Signature::try_from(sig_bytes.as_slice()).unwrap();
        let strict_digest_salt = VerifyingKey::<Sha256>::new_with_salt_len(key, 32);
        assert!(strict_digest_salt.verify(b"x", &signature).is_err());
    }

    #[test]
    fn fresh_2048_roundtrip_fingerprint_and_width() {
        let private_key = private::generate().unwrap();
        assert_eq!(private_key.size() * 8, 2048);
        assert_eq!(private_key.size(), 256);

        let public_key = public::from_private(&private_key).unwrap();
        assert_eq!(
            fingerprint(private_key.clone()).unwrap(),
            fingerprint(public_key.clone()).unwrap()
        );

        let signature = private::sign_with_bytes(b"fresh", private_key.clone()).unwrap();
        assert_eq!(crate::base64::decode(&signature).unwrap().len(), 256);
        public::verify_with_bytes(b"fresh", &signature, public_key.clone()).unwrap();

        let pkcs1 = public::encrypt_with(b"pkcs1", public_key.clone()).unwrap();
        assert_eq!(pkcs1.len(), 256);
        assert_eq!(
            private::decrypt_with(&pkcs1, private_key.clone()).unwrap(),
            b"pkcs1"
        );

        let oaep = public::encrypt_oaep_with(b"oaep", public_key).unwrap();
        assert_eq!(oaep.len(), 256);
        assert_eq!(private::decrypt_oaep_with(&oaep, private_key).unwrap(), b"oaep");
    }

    /// rsa 0.10 PKCS#1 v1.5 decrypt uses implicit rejection. A right-length
    /// ciphertext with broken padding returns either an error or synthetic
    /// plaintext. It must not return the original message.
    #[test]
    fn pkcs1_v15_corrupt_ciphertext_is_not_the_plaintext() {
        let private_key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        let public_key = public::from_private(&private_key).unwrap();
        let original = b"original plaintext";
        let ct = public::encrypt_with(original, public_key).unwrap();
        let mut corrupt = ct;
        corrupt[10] ^= 0x01;
        match private::decrypt_with(&corrupt, private_key) {
            Ok(v) => assert_ne!(v, original),
            Err(_) => {}
        }
    }

    /// A 0.10 PSS-SHA256 signature (max salt, 222 bytes on a 2048-bit key)
    /// verifies in OpenSSL, and OpenSSL PKCS#1 v1.5 / OAEP-SHA256 ciphertexts
    /// decrypt here. Skips when `openssl` is not on `PATH`.
    #[test]
    fn openssl_pss_and_ciphertexts_interop() {
        let openssl = std::process::Command::new("openssl")
            .arg("version")
            .output();
        let Ok(version) = openssl else {
            eprintln!("openssl not on PATH, skipping");
            return;
        };
        if !version.status.success() {
            eprintln!("openssl not on PATH, skipping");
            return;
        }

        let private_key = private::from_str(TEST_PRIVATE_KEY).unwrap();
        let public_pem = public::to_string(&public::from_private(&private_key).unwrap()).unwrap();
        let message = b"openssl interop message";
        let signature = crate::base64::decode(
            &private::sign_with_bytes(message, private_key.clone()).unwrap(),
        )
        .unwrap();
        assert_eq!(signature.len(), 256);

        let dir = std::env::temp_dir().join(format!(
            "hoodik-rsa-openssl-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let pub_path = dir.join("pub.pem");
        let spki_path = dir.join("spki.pem");
        let msg_path = dir.join("msg.bin");
        let sig_path = dir.join("sig.bin");
        let ct_pkcs1 = dir.join("pkcs1.bin");
        let ct_oaep = dir.join("oaep.bin");
        std::fs::write(&pub_path, &public_pem).unwrap();
        std::fs::write(&msg_path, message).unwrap();
        std::fs::write(&sig_path, &signature).unwrap();

        // The crate emits PKCS#1 `BEGIN RSA PUBLIC KEY`. pkeyutl -pubin wants SPKI.
        let convert = std::process::Command::new("openssl")
            .args(["rsa", "-RSAPublicKey_in", "-pubout", "-in"])
            .arg(&pub_path)
            .arg("-out")
            .arg(&spki_path)
            .output()
            .unwrap();
        assert!(
            convert.status.success(),
            "openssl rsa -pubout failed: {}",
            String::from_utf8_lossy(&convert.stderr)
        );

        let verify = std::process::Command::new("openssl")
            .args([
                "pkeyutl",
                "-verify",
                "-pubin",
                "-inkey",
            ])
            .arg(&spki_path)
            .arg("-sigfile")
            .arg(&sig_path)
            .arg("-in")
            .arg(&msg_path)
            .args([
                // `-digest` hashes the message (`-pkeyopt digest:` only names
                // the PSS hash and would treat the file as an already-hashed digest).
                "-rawin",
                "-digest",
                "sha256",
                "-pkeyopt",
                "rsa_padding_mode:pss",
                "-pkeyopt",
                "rsa_pss_saltlen:222",
                "-pkeyopt",
                "rsa_mgf1_md:sha256",
            ])
            .output()
            .unwrap();
        assert!(
            verify.status.success(),
            "openssl pss verify failed: {}",
            String::from_utf8_lossy(&verify.stderr)
        );

        let enc_pkcs1 = std::process::Command::new("openssl")
            .args(["pkeyutl", "-encrypt", "-pubin", "-inkey"])
            .arg(&spki_path)
            .arg("-in")
            .arg(&msg_path)
            .arg("-out")
            .arg(&ct_pkcs1)
            .args(["-pkeyopt", "rsa_padding_mode:pkcs1"])
            .output()
            .unwrap();
        assert!(
            enc_pkcs1.status.success(),
            "openssl pkcs1 encrypt failed: {}",
            String::from_utf8_lossy(&enc_pkcs1.stderr)
        );
        let pkcs1 = std::fs::read(&ct_pkcs1).unwrap();
        assert_eq!(
            private::decrypt_with(&pkcs1, private_key.clone()).unwrap(),
            message
        );

        let enc_oaep = std::process::Command::new("openssl")
            .args(["pkeyutl", "-encrypt", "-pubin", "-inkey"])
            .arg(&spki_path)
            .arg("-in")
            .arg(&msg_path)
            .arg("-out")
            .arg(&ct_oaep)
            .args([
                "-pkeyopt",
                "rsa_padding_mode:oaep",
                "-pkeyopt",
                "rsa_oaep_md:sha256",
                "-pkeyopt",
                "rsa_mgf1_md:sha256",
            ])
            .output()
            .unwrap();
        assert!(
            enc_oaep.status.success(),
            "openssl oaep encrypt failed: {}",
            String::from_utf8_lossy(&enc_oaep.stderr)
        );
        let oaep = std::fs::read(&ct_oaep).unwrap();
        assert_eq!(
            private::decrypt_oaep_with(&oaep, private_key).unwrap(),
            message
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
