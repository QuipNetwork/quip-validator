//! CPython bindings for Quip's hybrid (H4 = `sr25519 + FN-DSA-512`) transaction
//! signer.
//!
//! This is a thin PyO3 wrapper over `quip-transaction-crypto-core` — the same
//! `sp`-free byte engine the browser WASM signer is built from. Reusing it
//! keeps the native extension small and guarantees the Python signer, the
//! browser signer, and the runtime verifier emit byte-identical signatures.
//!
//! The public surface is `bytes`-oriented (not the hex-string JS API):
//! invalid input raises [`QuipSignerError`].

use pyo3::create_exception;
use pyo3::exceptions::PyException;
use pyo3::prelude::*;
use pyo3::types::PyBytes;

use quip_transaction_crypto_core::{
    account_id_from_public_bytes, checked_account_id_from_public, master_seed_from_secret_uri_into,
    public_key_from_seed, sign_payload_from_seed as core_sign_payload_from_seed,
    HybridTxCryptoError, HybridTxSignatureBytes, HYBRID_PUBLIC_LEN,
};
use zeroize::Zeroizing;

create_exception!(
    quip_signer,
    QuipSignerError,
    PyException,
    "Raised when the Quip hybrid signer rejects its input."
);

/// The core errors' `Display` carries no input, so a rejected secret URI
/// is never echoed into a Python exception or traceback.
fn map_err(error: HybridTxCryptoError) -> PyErr {
    QuipSignerError::new_err(error.to_string())
}

/// Derives serialized H4 public bytes (929B) from a 32-byte master seed.
#[pyfunction]
fn public_from_seed<'py>(py: Python<'py>, seed: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
    // PyO3 borrows these slices from immutable PyBytes for the duration of the call.
    let public = py
        .allow_threads(|| public_key_from_seed(seed))
        .map_err(map_err)?;
    Ok(PyBytes::new(py, &public))
}

/// Derives the compact 32-byte Quip account id from serialized H4 public bytes.
#[pyfunction]
fn account_id_from_public<'py>(py: Python<'py>, public: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
    let account_id = checked_account_id_from_public(public).map_err(map_err)?;
    Ok(PyBytes::new(py, &account_id))
}

/// Derives the 32-byte H4 master seed from a limited secret URI.
///
/// Accepts a `0x`-prefixed 64-digit hex seed, or an English BIP39 phrase
/// optionally followed by `///<password>`. Derivation junctions (`//`, `/`) are
/// rejected.
#[pyfunction]
fn seed_from_mnemonic<'py>(py: Python<'py>, secret_uri: &str) -> PyResult<Bound<'py, PyBytes>> {
    PyBytes::new_with(py, 32, |out| {
        master_seed_from_secret_uri_into(secret_uri, out.try_into().expect("32-byte allocation"))
            .map_err(map_err)
    })
}

/// Signs raw payload bytes with a 32-byte master seed, returning the
/// SCALE-encoded `HybridTxSignature` envelope.
///
/// `payload` is signed **exactly as given**: this binding never hashes and never
/// length-checks. The H4 domain prefix
/// (`0x01 || "hybrid-sr25519-falcon512-v1\0" || ...`) is applied intrinsically by
/// the signing scheme, so do NOT pre-apply it — doing so double-frames the
/// message and the runtime rejects the signature.
///
/// Substrate's `SignedPayload` rule — sign `blake2_256(payload)` instead of the
/// raw bytes when the SCALE-encoded payload exceeds 256 bytes — is an extrinsic
/// convention, not part of H4, and is therefore **the caller's responsibility**.
/// Passing a >256-byte extrinsic payload here verbatim yields a signature the
/// runtime silently rejects; hash it to 32 bytes first, then sign the digest.
#[pyfunction]
fn sign_payload_from_seed<'py>(
    py: Python<'py>,
    seed: &[u8],
    payload: &[u8],
) -> PyResult<Bound<'py, PyBytes>> {
    let envelope = py
        .allow_threads(|| core_sign_payload_from_seed(seed, payload))
        .map_err(map_err)?;
    Ok(PyBytes::new(py, &envelope.encode_envelope()))
}

/// Verifies a SCALE-encoded envelope for the given payload and compact account
/// id (checks both that the embedded public key derives `account_id` and that
/// the hybrid signature is valid).
#[pyfunction]
fn verify_envelope(payload: &[u8], envelope: &[u8], account_id: &[u8]) -> PyResult<bool> {
    let envelope = HybridTxSignatureBytes::decode_envelope(envelope).map_err(map_err)?;
    Ok(envelope.derived_account_id().as_slice() == account_id && envelope.verify(payload))
}

/// A hybrid signer bound to one master seed.
///
/// Holds the 32-byte seed (zeroized on drop) and the derived public key, so
/// repeated signing avoids re-deriving the public key.
#[pyclass]
struct HybridSigner {
    seed: Box<Zeroizing<[u8; 32]>>,
    public: [u8; HYBRID_PUBLIC_LEN],
}

impl HybridSigner {
    fn with_seed(py: Python<'_>, seed: Box<Zeroizing<[u8; 32]>>) -> PyResult<Self> {
        let public = py
            .allow_threads(|| public_key_from_seed(&seed[..]))
            .map_err(map_err)?;
        Ok(Self { seed, public })
    }
}

#[pymethods]
impl HybridSigner {
    /// Builds a signer from a 32-byte master seed.
    #[staticmethod]
    fn from_seed(py: Python<'_>, seed: &[u8]) -> PyResult<Self> {
        let input: &[u8; 32] = seed.try_into().map_err(|_| {
            map_err(HybridTxCryptoError::InvalidLength {
                expected: 32,
                actual: seed.len(),
            })
        })?;
        let mut owned = Box::new(Zeroizing::new([0; 32]));
        owned.copy_from_slice(input);
        Self::with_seed(py, owned)
    }

    /// Builds a signer from a secret URI (BIP39 phrase or `0x`-hex seed).
    #[staticmethod]
    fn from_mnemonic(py: Python<'_>, secret_uri: &str) -> PyResult<Self> {
        let mut seed = Box::new(Zeroizing::new([0; 32]));
        master_seed_from_secret_uri_into(secret_uri, &mut seed).map_err(map_err)?;
        Self::with_seed(py, seed)
    }

    /// Serialized H4 public bytes (929B).
    #[getter]
    fn public_key<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &self.public)
    }

    /// Compact 32-byte Quip account id for this signer.
    #[getter]
    fn account_id<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, &account_id_from_public_bytes(&self.public))
    }

    /// Signs raw payload bytes, returning the SCALE-encoded envelope.
    ///
    /// `payload` is signed exactly as given: no hashing, no length check. The H4
    /// domain prefix is applied intrinsically by the scheme (do not pre-apply
    /// it). Applying Substrate's >256-byte `blake2_256` `SignedPayload` rule is
    /// the caller's responsibility — see [`sign_payload_from_seed`].
    fn sign<'py>(&self, py: Python<'py>, payload: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
        let envelope = py
            .allow_threads(|| core_sign_payload_from_seed(&self.seed[..], payload))
            .map_err(map_err)?;
        Ok(PyBytes::new(py, &envelope.encode_envelope()))
    }
}

#[pymodule]
fn _quip_signer(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("QuipSignerError", m.py().get_type::<QuipSignerError>())?;
    m.add_function(wrap_pyfunction!(public_from_seed, m)?)?;
    m.add_function(wrap_pyfunction!(account_id_from_public, m)?)?;
    m.add_function(wrap_pyfunction!(seed_from_mnemonic, m)?)?;
    m.add_function(wrap_pyfunction!(sign_payload_from_seed, m)?)?;
    m.add_function(wrap_pyfunction!(verify_envelope, m)?)?;
    m.add_class::<HybridSigner>()?;
    Ok(())
}
