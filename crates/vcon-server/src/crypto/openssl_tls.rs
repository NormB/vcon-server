// SPDX-License-Identifier: MIT OR Apache-2.0
// SPDX-FileCopyrightText: The vcon-server contributors

//! rustls's provider on OpenSSL: the one of `rustls-openssl`, and ML-DSA,
//! which that crate leaves out, for the certificates of either end (FIPS
//! 204, RFC 9881, draft-ietf-tls-mldsa).

use std::fmt;
use std::sync::{Arc, LazyLock};

use openssl::md_ctx::MdCtx;
use openssl::pkey::{KeyType, PKey, Private};
use rustls::crypto::{CryptoProvider, KeyProvider, WebPkiSupportedAlgorithms};
use rustls::pki_types::{
    AlgorithmIdentifier, InvalidSignature, PrivateKeyDer, SignatureVerificationAlgorithm,
    SubjectPublicKeyInfoDer, alg_id,
};
use rustls::sign::{Signer, SigningKey};
use rustls::{SignatureAlgorithm, SignatureScheme};
pub(crate) use rustls_openssl::{cipher_suite, kx_group};

/// One parameter set of ML-DSA.
struct MlDsa {
    scheme: SignatureScheme,
    id: AlgorithmIdentifier,
    openssl: KeyType,
    /// The DER encoding of a `SubjectPublicKeyInfo` up to the raw key.
    spki: &'static [u8],
    key_len: usize,
    signature_len: usize,
}

static ML_DSA_44: MlDsa = MlDsa {
    scheme: SignatureScheme::ML_DSA_44,
    id: alg_id::ML_DSA_44,
    openssl: KeyType::ML_DSA_44,
    spki: b"\x30\x82\x05\x32\x30\x0b\x06\x09\x60\x86\x48\x01\x65\x03\x04\x03\x11\
        \x03\x82\x05\x21\x00",
    key_len: 1312,
    signature_len: 2420,
};
static ML_DSA_65: MlDsa = MlDsa {
    scheme: SignatureScheme::ML_DSA_65,
    id: alg_id::ML_DSA_65,
    openssl: KeyType::ML_DSA_65,
    spki: b"\x30\x82\x07\xb2\x30\x0b\x06\x09\x60\x86\x48\x01\x65\x03\x04\x03\x12\
        \x03\x82\x07\xa1\x00",
    key_len: 1952,
    signature_len: 3309,
};
static ML_DSA_87: MlDsa = MlDsa {
    scheme: SignatureScheme::ML_DSA_87,
    id: alg_id::ML_DSA_87,
    openssl: KeyType::ML_DSA_87,
    spki: b"\x30\x82\x0a\x32\x30\x0b\x06\x09\x60\x86\x48\x01\x65\x03\x04\x03\x13\
        \x03\x82\x0a\x21\x00",
    key_len: 2592,
    signature_len: 4627,
};
static ML_DSA: [&MlDsa; 3] = [&ML_DSA_44, &ML_DSA_65, &ML_DSA_87];

impl fmt::Debug for MlDsa {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("MlDsa").field(&self.scheme).finish()
    }
}

impl SignatureVerificationAlgorithm for MlDsa {
    fn verify_signature(
        &self,
        public_key: &[u8],
        message: &[u8],
        signature: &[u8],
    ) -> Result<(), InvalidSignature> {
        // OpenSSL reads a key that is longer than its header says.
        if public_key.len() != self.key_len || signature.len() != self.signature_len {
            return Err(InvalidSignature);
        }
        let verify = || {
            let key = PKey::public_key_from_der(&[self.spki, public_key].concat())?;
            let mut context = MdCtx::new()?;
            // The context string is empty, as TLS and X.509 have it.
            context.digest_verify_init(None, &key)?;
            context.digest_verify(message, signature)
        };
        match verify() {
            Ok(true) => Ok(()),
            _ => Err(InvalidSignature),
        }
    }

    fn public_key_alg_id(&self) -> AlgorithmIdentifier {
        self.id
    }

    fn signature_alg_id(&self) -> AlgorithmIdentifier {
        self.id
    }
}

type Algorithm = &'static dyn SignatureVerificationAlgorithm;

/// What `rustls-openssl` verifies, then ML-DSA, as rustls's own provider on
/// AWS-LC has them.
static ALGORITHMS: LazyLock<Vec<Algorithm>> = LazyLock::new(|| {
    let others = rustls_openssl::SUPPORTED_SIG_ALGS.all.iter().copied();
    others
        .chain(ML_DSA.iter().map(|set| *set as Algorithm))
        .collect()
});
static ML_DSA_ALGORITHMS: [[Algorithm; 1]; 3] = [[&ML_DSA_44], [&ML_DSA_65], [&ML_DSA_87]];
static SCHEMES: LazyLock<Vec<(SignatureScheme, &'static [Algorithm])>> = LazyLock::new(|| {
    let others = rustls_openssl::SUPPORTED_SIG_ALGS.mapping.iter().copied();
    let ml_dsa = ML_DSA.iter().zip(&ML_DSA_ALGORITHMS);
    others
        .chain(ml_dsa.map(|(set, algorithm)| (set.scheme, &algorithm[..])))
        .collect()
});

pub(crate) fn default_provider() -> CryptoProvider {
    super::set_up();
    CryptoProvider {
        signature_verification_algorithms: WebPkiSupportedAlgorithms {
            all: &ALGORITHMS,
            mapping: &SCHEMES,
        },
        key_provider: &Keys,
        ..rustls_openssl::default_provider()
    }
}

/// The keys of `rustls-openssl`, and ML-DSA's.
#[derive(Debug)]
struct Keys;

impl KeyProvider for Keys {
    fn load_private_key(
        &self,
        der: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn SigningKey>, rustls::Error> {
        let PrivateKeyDer::Pkcs8(pkcs8) = &der else {
            return rustls_openssl::KeyProvider.load_private_key(der);
        };
        let set = |key: &PKey<Private>| ML_DSA.iter().find(|set| key.is_a(set.openssl));
        match PKey::private_key_from_pkcs8(pkcs8.secret_pkcs8_der()) {
            Ok(key) => match set(&key) {
                Some(set) => MlDsaKey::new(key, set).map(|key| Arc::new(key) as _),
                None => rustls_openssl::KeyProvider.load_private_key(der),
            },
            Err(_) => Err(rustls::Error::General(
                "the private key is not one OpenSSL can read".to_owned(),
            )),
        }
    }
}

struct MlDsaKey {
    key: Arc<PKey<Private>>,
    set: &'static MlDsa,
    spki: SubjectPublicKeyInfoDer<'static>,
}

impl MlDsaKey {
    fn new(key: PKey<Private>, set: &'static MlDsa) -> Result<Self, rustls::Error> {
        let spki = key.public_key_to_der().map_err(|_| {
            rustls::Error::General("OpenSSL gives no public key for the private one".to_owned())
        })?;
        Ok(Self {
            key: Arc::new(key),
            set,
            spki: spki.into(),
        })
    }
}

impl fmt::Debug for MlDsaKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MlDsaKey")
            .field("scheme", &self.set.scheme)
            .finish_non_exhaustive()
    }
}

impl SigningKey for MlDsaKey {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn Signer>> {
        offered.contains(&self.set.scheme).then(|| {
            Box::new(MlDsaSigner {
                key: Arc::clone(&self.key),
                scheme: self.set.scheme,
            }) as _
        })
    }

    fn public_key(&self) -> Option<SubjectPublicKeyInfoDer<'_>> {
        Some(self.spki.clone())
    }

    fn algorithm(&self) -> SignatureAlgorithm {
        // rustls has no name for it, and its own provider says the same.
        SignatureAlgorithm::Unknown(0)
    }
}

struct MlDsaSigner {
    key: Arc<PKey<Private>>,
    scheme: SignatureScheme,
}

impl fmt::Debug for MlDsaSigner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MlDsaSigner")
            .field("scheme", &self.scheme)
            .finish_non_exhaustive()
    }
}

impl Signer for MlDsaSigner {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, rustls::Error> {
        let sign = || {
            let mut context = MdCtx::new()?;
            context.digest_sign_init(None, &self.key)?;
            let mut signature = Vec::new();
            context.digest_sign_to_vec(message, &mut signature)?;
            Ok::<_, openssl::error::ErrorStack>(signature)
        };
        sign().map_err(|e| rustls::Error::General(format!("OpenSSL did not sign: {e}")))
    }

    fn scheme(&self) -> SignatureScheme {
        self.scheme
    }
}
