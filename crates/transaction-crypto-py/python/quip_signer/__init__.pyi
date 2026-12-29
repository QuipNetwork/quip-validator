class QuipSignerError(Exception):
    """Raised when the Quip hybrid signer rejects its input."""

def public_from_seed(seed: bytes) -> bytes:
    """Derive H4 public bytes (929B) from a 32-byte root or 64-byte component seeds."""

def account_id_from_public(public: bytes) -> bytes:
    """Derive the compact 32-byte Quip account id from H4 public bytes."""

def seed_from_mnemonic(secret_uri: str) -> bytes:
    """Derive the 64-byte component seeds from a BIP39 phrase or `0x`-hex seed URI."""

def sign_payload_from_seed(seed: bytes, payload: bytes) -> bytes:
    """Raw-message signing with a 32- or 64-byte seed: sign the bytes as given; return the SCALE-encoded envelope."""

def sign_extrinsic_payload_from_seed(seed: bytes, payload: bytes) -> bytes:
    """Sign an extrinsic payload with a 32- or 64-byte seed and the runtime rule (blake2-256 above 256 bytes)."""

def verify_envelope(payload: bytes, envelope: bytes, account_id: bytes) -> bool:
    """Verify a SCALE-encoded envelope against a payload and compact account id."""

def verify_extrinsic_envelope(payload: bytes, envelope: bytes, account_id: bytes) -> bool:
    """Verify an envelope over an extrinsic payload with the runtime rule."""

class HybridSigner:
    @staticmethod
    def from_seed(seed: bytes) -> HybridSigner: ...
    @staticmethod
    def from_mnemonic(secret_uri: str) -> HybridSigner: ...
    @property
    def public_key(self) -> bytes: ...
    @property
    def account_id(self) -> bytes: ...
    def sign(self, payload: bytes) -> bytes: ...
    def sign_extrinsic_payload(self, payload: bytes) -> bytes: ...
