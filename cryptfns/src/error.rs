use ascon_aead::Error as AsconError;
use base64::DecodeError;
use der::Error as DerError;
use getrandom::Error as RandomError;
use hex::FromHexError;
use rsa::{
    errors::Error as RSAError, pkcs1::Error as PKCS1Error, pkcs8::spki::Error as SpkiError,
    pkcs8::Error as PKCS8Error, signature::Error as SignatureError,
};
use std::string::FromUtf8Error;

pub type CryptoResult<T> = Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    RSAError(RSAError),
    PKCS1Error(PKCS1Error),
    SpkiError(SpkiError),
    PKCS8Error(PKCS8Error),
    SignatureError(SignatureError),
    FromUtf8Error(FromUtf8Error),
    FromHexError(FromHexError),
    DecodeError(DecodeError),
    DerError(DerError),
    AsconError(AsconError),
    RandomError(RandomError),
    UnknownCipher(String),
    /// A chunk failed validation before any cryptographic work: an index past
    /// the chunk count, or a body too short to hold the declared layout.
    InvalidChunk(&'static str),
    InvalidLength(&'static str),
    /// Key parsing/encoding failures from the Curve25519 PKCS#8/SPKI stack,
    /// which uses a newer `der` major than the RSA-era variants above.
    KeyEncoding(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::UnknownCipher(s) => write!(f, "CryptoError: UnknownCipher({s})"),
            other => write!(f, "CryptoError: {other:?}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<RSAError> for Error {
    fn from(error: RSAError) -> Self {
        Error::RSAError(error)
    }
}

impl From<PKCS1Error> for Error {
    fn from(error: PKCS1Error) -> Self {
        Error::PKCS1Error(error)
    }
}

impl From<SpkiError> for Error {
    fn from(error: SpkiError) -> Self {
        Error::SpkiError(error)
    }
}

impl From<PKCS8Error> for Error {
    fn from(error: PKCS8Error) -> Self {
        Error::PKCS8Error(error)
    }
}

impl From<SignatureError> for Error {
    fn from(error: SignatureError) -> Self {
        Error::SignatureError(error)
    }
}

impl From<ed25519_dalek::SignatureError> for Error {
    fn from(error: ed25519_dalek::SignatureError) -> Self {
        // rsa 0.10 re-exports signature 3. ed25519-dalek stays on signature 2,
        // so the impl above no longer covers its verify and parse errors.
        Error::SignatureError(SignatureError::from_source(error))
    }
}

impl From<FromUtf8Error> for Error {
    fn from(error: FromUtf8Error) -> Self {
        Error::FromUtf8Error(error)
    }
}

impl From<FromHexError> for Error {
    fn from(error: FromHexError) -> Self {
        Error::FromHexError(error)
    }
}

impl From<DecodeError> for Error {
    fn from(error: DecodeError) -> Self {
        Error::DecodeError(error)
    }
}

impl From<DerError> for Error {
    fn from(error: DerError) -> Self {
        Error::DerError(error)
    }
}

impl From<AsconError> for Error {
    fn from(error: AsconError) -> Self {
        Error::AsconError(error)
    }
}

impl From<RandomError> for Error {
    fn from(error: RandomError) -> Self {
        Error::RandomError(error)
    }
}
