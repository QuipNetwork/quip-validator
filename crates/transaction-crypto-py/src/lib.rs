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
    account_id_from_public_bytes, checked_account_id_from_public, public_key_from_seed,
    seed_from_secret_uri_into, sign_extrinsic_payload as core_sign_extrinsic_payload,
    sign_payload_from_seed as core_sign_payload_from_seed,
    verify_extrinsic_envelope as core_verify_extrinsic_envelope, HybridTxCryptoError,
    HybridTxSignatureBytes, COMPONENT_SEEDS_LEN, HYBRID_PUBLIC_LEN,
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

/// Derives serialized H4 public bytes (929B) from a 32-byte root seed or
/// 64-byte component seeds.
#[pyfunction]
fn public_from_seed<'py>(py: Python<'py>, seed: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
    // FN-DSA-512 key generation is CPU-heavy, so release the GIL. PyO3
    // borrows this slice from an immutable `bytes` object for the whole call.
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

/// Derives the 64-byte H4 component seeds from a limited secret URI.
///
/// Accepts a `0x`-prefixed 64-digit hex root seed, 128-digit hex component
/// seeds, or an English BIP39 phrase optionally followed by `///<password>`.
/// Derivation junctions (`//`, `/`) are rejected. A phrase gives the same
/// seeds as the node's `Pair::from_phrase`.
#[pyfunction]
fn seed_from_mnemonic<'py>(py: Python<'py>, secret_uri: &str) -> PyResult<Bound<'py, PyBytes>> {
    PyBytes::new_with(py, COMPONENT_SEEDS_LEN, |out| {
        let out = out
            .try_into()
            .expect("PyBytes::new_with allocates the requested length");
        seed_from_secret_uri_into(secret_uri, out).map_err(map_err)
    })
}

/// Signs raw payload bytes with a 32-byte root seed or 64-byte component seeds,
/// returning the
/// SCALE-encoded `HybridTxSignature` envelope.
///
/// `payload` is signed **exactly as given**: the signer checks the H4 frame
/// length, never hashes, and signs the raw bytes. The H4 framing (suite label, public key and context) is
/// applied intrinsically by the signing scheme, so do NOT pre-apply it — doing so double-frames the
/// message and the runtime rejects the signature.
///
/// Substrate's `SignedPayload` rule — sign `blake2_256(payload)` instead of the
/// raw bytes when the SCALE-encoded payload exceeds 256 bytes — is an extrinsic
/// convention, not part of H4, and is therefore **the caller's responsibility**.
/// Passing a >256-byte extrinsic payload here verbatim yields a signature the
/// runtime silently rejects. This is raw-message signing: for extrinsic payloads use
/// `sign_extrinsic_payload_from_seed`, which applies the rule.
#[pyfunction]
fn sign_payload_from_seed<'py>(
    py: Python<'py>,
    seed: &[u8],
    payload: &[u8],
) -> PyResult<Bound<'py, PyBytes>> {
    // FN-DSA-512 key derivation and signing are CPU-heavy, so release the GIL.
    // PyO3 borrows both slices from immutable `bytes` objects for the call.
    let envelope = py
        .allow_threads(|| core_sign_payload_from_seed(seed, payload))
        .map_err(map_err)?;
    Ok(PyBytes::new(py, &envelope.encode_envelope()))
}

/// Signs a SCALE-encoded extrinsic payload with a 32-byte root seed or 64-byte
/// component seeds the way the runtime verifies it (`blake2_256` above 256 bytes,
/// verbatim otherwise; Hacken WP2 F-2026-20584) and returns the SCALE-encoded
/// envelope.
#[pyfunction]
fn sign_extrinsic_payload_from_seed<'py>(
    py: Python<'py>,
    seed: &[u8],
    payload: &[u8],
) -> PyResult<Bound<'py, PyBytes>> {
    // CPU-heavy, so release the GIL. PyO3 borrows both slices from immutable
    // `bytes` objects for the call, so no secret copy is made.
    let envelope = py
        .allow_threads(|| core_sign_extrinsic_payload(seed, payload))
        .map_err(map_err)?;
    Ok(PyBytes::new(py, &envelope.encode_envelope()))
}

/// Verifies an envelope over a SCALE-encoded extrinsic payload with the runtime's rule, and
/// that its public key derives `account_id`.
#[pyfunction]
fn verify_extrinsic_envelope(payload: &[u8], envelope: &[u8], account_id: &[u8]) -> PyResult<bool> {
    let envelope = HybridTxSignatureBytes::decode_envelope(envelope).map_err(map_err)?;
    Ok(envelope.derived_account_id().as_slice() == account_id
        && core_verify_extrinsic_envelope(&envelope, payload))
}

/// Verifies a SCALE-encoded envelope for the given payload and compact account
/// id (checks both that the embedded public key derives `account_id` and that
/// the hybrid signature is valid).
#[pyfunction]
fn verify_envelope(payload: &[u8], envelope: &[u8], account_id: &[u8]) -> PyResult<bool> {
    let envelope = HybridTxSignatureBytes::decode_envelope(envelope).map_err(map_err)?;
    Ok(envelope.derived_account_id().as_slice() == account_id && envelope.verify(payload))
}

/// A hybrid signer bound to one seed.
///
/// Holds the 32-byte root seed or 64-byte component seeds (zeroized on drop) and the derived public key, so
/// repeated signing avoids re-deriving the public key.
#[pyclass]
struct HybridSigner {
    seed: Zeroizing<Vec<u8>>,
    public: [u8; HYBRID_PUBLIC_LEN],
}

impl HybridSigner {
    /// Derives the public key before the signer keeps the seed. FN-DSA-512
    /// derivation is CPU-heavy, so the GIL is released while it runs.
    fn with_seed(py: Python<'_>, seed: Zeroizing<Vec<u8>>) -> PyResult<Self> {
        let public = py
            .allow_threads(|| public_key_from_seed(&seed))
            .map_err(map_err)?;
        Ok(Self { seed, public })
    }
}

#[pymethods]
impl HybridSigner {
    /// Builds a signer from a 32-byte root seed or 64-byte component seeds.
    #[staticmethod]
    fn from_seed(py: Python<'_>, seed: &[u8]) -> PyResult<Self> {
        Self::with_seed(py, Zeroizing::new(seed.to_vec()))
    }

    /// Builds a signer from a secret URI (BIP39 phrase or `0x`-hex seed).
    #[staticmethod]
    fn from_mnemonic(py: Python<'_>, secret_uri: &str) -> PyResult<Self> {
        let mut seed = Zeroizing::new(vec![0; COMPONENT_SEEDS_LEN]);
        let out = (&mut seed[..])
            .try_into()
            .expect("the buffer has the component seed length");
        seed_from_secret_uri_into(secret_uri, out).map_err(map_err)?;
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
    /// `payload` is length-checked and signed verbatim, with no hashing. The H4
    /// domain prefix is applied intrinsically by the scheme (do not pre-apply
    /// it). Applying Substrate's >256-byte `blake2_256` `SignedPayload` rule is
    /// the caller's responsibility — see [`sign_payload_from_seed`].
    fn sign<'py>(&self, py: Python<'py>, payload: &[u8]) -> PyResult<Bound<'py, PyBytes>> {
        // FN-DSA-512 signing is CPU-heavy, so release the GIL. The seed and
        // the payload are borrowed, so no secret copy is made.
        let seed = &self.seed;
        let envelope = py
            .allow_threads(|| core_sign_payload_from_seed(seed, payload))
            .map_err(map_err)?;
        Ok(PyBytes::new(py, &envelope.encode_envelope()))
    }

    /// Signs a SCALE-encoded extrinsic payload with the runtime's rule (`blake2_256` above
    /// 256 bytes), returning the SCALE-encoded envelope.
    fn sign_extrinsic_payload<'py>(
        &self,
        py: Python<'py>,
        payload: &[u8],
    ) -> PyResult<Bound<'py, PyBytes>> {
        // The seed and the payload are borrowed, so no secret copy is made.
        let seed = &self.seed;
        let envelope = py
            .allow_threads(|| core_sign_extrinsic_payload(seed, payload))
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
    m.add_function(wrap_pyfunction!(sign_extrinsic_payload_from_seed, m)?)?;
    m.add_function(wrap_pyfunction!(verify_extrinsic_envelope, m)?)?;
    m.add_class::<HybridSigner>()?;
    Ok(())
}
