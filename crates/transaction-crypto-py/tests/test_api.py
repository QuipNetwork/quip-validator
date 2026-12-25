"""Behavioral tests for the Python signer API."""

import pytest

import quip_signer

TEST_PHRASE = "bottom drive obey lake curtain smoke basket hold race lonely fit walk"
HEX_SEED = "0x" + "07" * 32


def test_sign_verify_roundtrip() -> None:
    seed = quip_signer.seed_from_mnemonic(HEX_SEED)
    public = quip_signer.public_from_seed(seed)
    account = quip_signer.account_id_from_public(public)
    envelope = quip_signer.sign_payload_from_seed(seed, b"quip-message")

    assert len(envelope) == 1660
    assert quip_signer.verify_envelope(b"quip-message", envelope, account)
    assert not quip_signer.verify_envelope(b"wrong-message", envelope, account)


def test_account_id_is_32_bytes() -> None:
    public = quip_signer.public_from_seed(bytes([7]) * 32)
    account = quip_signer.account_id_from_public(public)
    assert isinstance(account, bytes)
    assert len(account) == 32


def test_hybrid_signer_class() -> None:
    signer = quip_signer.HybridSigner.from_mnemonic(TEST_PHRASE)

    assert len(signer.public_key) == 929
    assert len(signer.account_id) == 32

    envelope = signer.sign(b"quip-message")
    assert quip_signer.verify_envelope(b"quip-message", envelope, signer.account_id)

    # The class and the free functions agree.
    seed = quip_signer.seed_from_mnemonic(TEST_PHRASE)
    assert signer.public_key == quip_signer.public_from_seed(seed)
    assert signer.sign(b"x") == quip_signer.sign_payload_from_seed(seed, b"x")


def test_from_seed_accepts_component_seeds() -> None:
    seed = quip_signer.seed_from_mnemonic(TEST_PHRASE)
    assert len(seed) == 64

    signer = quip_signer.HybridSigner.from_seed(seed)
    assert signer.public_key == quip_signer.HybridSigner.from_mnemonic(TEST_PHRASE).public_key


@pytest.mark.parametrize("prefix", [bytes(32), bytes([0xff]) * 32])
def test_account_id_rejects_invalid_sr25519_key(prefix: bytes) -> None:
    public = quip_signer.public_from_seed(bytes([7]) * 32)
    with pytest.raises(quip_signer.QuipSignerError, match="invalid hybrid public key"):
        quip_signer.account_id_from_public(prefix + public[32:])


def test_from_seed_requires_a_seed_length() -> None:
    with pytest.raises(quip_signer.QuipSignerError):
        quip_signer.HybridSigner.from_seed(bytes([1]) * 31)
    with pytest.raises(quip_signer.QuipSignerError):
        quip_signer.public_from_seed(bytes([1]) * 31)


@pytest.mark.parametrize("length", [0, 31, 33, 63, 65])
def test_from_seed_rejects_wrong_length(length: int) -> None:
    # `from_seed` must validate the seed length before retaining it. Any length
    # other than a 32-byte root or 64-byte component seeds raises rather than
    # constructing a signer over a malformed seed.
    with pytest.raises(quip_signer.QuipSignerError):
        quip_signer.HybridSigner.from_seed(bytes([1]) * length)


def test_mnemonic_rejects_derivation_junctions() -> None:
    with pytest.raises(quip_signer.QuipSignerError) as excinfo:
        quip_signer.seed_from_mnemonic(f"{TEST_PHRASE}//0")
    # The message says what the signer takes (a phrase or a 0x seed) and does
    # not echo the phrase.
    message = str(excinfo.value)
    assert message.startswith("derivation paths"), message
    assert "0x" in message
    assert "bottom" not in message and "walk" not in message


ROOT_HEX = "2a" * 32


# The Python signer accepts only what the node accepts. These forms were
# accepted before (an uppercase 0X seed; a ///password after a seed, which was
# ignored; a tab, a no-break space, a line break or a ligature in the phrase);
# the node refuses every one. transaction-crypto-core checks the full list.
@pytest.mark.parametrize(
    "uri",
    [
        f"0X{ROOT_HEX}",
        f"0x{ROOT_HEX}///",
        f"0x{ROOT_HEX}///pw",
        f"{TEST_PHRASE}///pw\nx",
        TEST_PHRASE.replace(" ", "\t", 1),
        TEST_PHRASE.replace(" ", "\u00a0", 1),
        f"{TEST_PHRASE}\n",
        f"\ufeff{TEST_PHRASE}",
        TEST_PHRASE.replace("fit", "\ufb01t"),
        "",
        "//Alice",
    ],
)
def test_mnemonic_accepts_only_what_the_node_accepts(uri: str) -> None:
    with pytest.raises(quip_signer.QuipSignerError) as excinfo:
        quip_signer.seed_from_mnemonic(uri)
    message = str(excinfo.value)
    assert "bottom" not in message and "walk" not in message


def test_invalid_mnemonic_raises() -> None:
    with pytest.raises(quip_signer.QuipSignerError):
        quip_signer.seed_from_mnemonic("not a real mnemonic phrase at all")


def test_verify_rejects_malformed_envelope() -> None:
    with pytest.raises(quip_signer.QuipSignerError):
        quip_signer.verify_envelope(b"payload", b"too-short", bytes(32))
