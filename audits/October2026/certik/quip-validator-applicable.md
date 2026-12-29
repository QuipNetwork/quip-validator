# CertiK audit, October 2026: Findings that apply to `quip-validator`

The source is the CertiK report *Quip - PQHybridSign audit* (`CertiK-PRE-Quip---PQHybridSign-audit__preliminary-20261120T011929Z.pdf` in this folder).
It holds preliminary comments. CertiK assessed the library on 2026-11-19 and published the comments on 2026-11-20.

CertiK reviewed the `pqhybridsign` Rust library at commit `91b962c` with the
features `alloc`, `std`, and `vrf`. The Quip runtime and pallets, the Substrate
wrappers, and the language bindings are outside that scope.

No finding targets this repository. This file reproduces the 12 of 13 findings that reach
`quip-validator` through its use of the library.
The text is converted from the PDF and keeps the wording of the report. The PDF is the
authoritative copy. Every finding has the status Pending in the preliminary report.

## Applicable findings

| ID | Title | Category | Severity | Why it applies to this repository |
|---|---|---|---|---|
| [QPA-01](#qpa-01) | Weak Ed25519 Public Keys Remove Classical Protection From Hybrid Signatures | Volatile Code, Inconsistency | High | The genesis session keys and the node accept GRANDPA keys with an ed25519 classical half that the library verifies. |
| [QPA-02](#qpa-02) | Sr25519 Identity Public Keys Remove Classical Protection From Hybrid Signatures | Volatile Code, Inconsistency | High | Accounts and the transaction signers use H4 keys with an sr25519 classical half that the library verifies. |
| [QPA-03](#qpa-03) | Additional Secret Copies Remain Outside Zeroization Coverage | Coding Issue | Medium | The signers and `insert-hybrid-key` derive keys and hold secret seeds through the library. |
| [QPA-04](#qpa-04) | Failed Budget Reads Can Reset The Stateless Signing Counter | Logical Issue | Medium | The runtimes and signers pin the library, and the fix reaches this repository through that pin. |
| [QPA-05](#qpa-05) | Hybrid Signatures Can Be Spliced Across Composite Identities | Volatile Code, Inconsistency | Medium | Transaction signatures carry the composite identity that the library builds. |
| [QPA-06](#qpa-06) | Hybrid VRF Proof Can Be Rebound To An Unauthorized Composite Key Pair | Volatile Code, Inconsistency | Medium | The runtimes use the H4 hybrid VRF of the library for BABE slot assignment. |
| [QPA-07](#qpa-07) | Entropy Failures Bypass Error Handling In Hedged Signing And VRF Generation | Coding Issue | Low | The signers call hedged signing in the library. |
| [QPA-08](#qpa-08) | Custom Suite Labels Can Pass Validation And Fail Key Derivation | Volatile Code | Low | The signers derive keys with the suite labels of the library. |
| [QPA-09](#qpa-09) | Oversized H4 Transcript Fields Reach A Panicking Length Assertion | Volatile Code | Low | The signers build H4 transcripts from transaction payloads through the library. |
| [QPA-10](#qpa-10) | Delta Signature Decoding Occurs After Message Framing | Coding Issue | Informational | The runtimes verify H2 and H4 signatures through the delta decoder of the library. |
| [QPA-11](#qpa-11) | Missing Key-Length Prechecks In Direct Falcon Component APIs | Logical Issue | Informational | The signers call the Falcon component through the library. |
| [QPA-12](#qpa-12) | Verifier Builds Can Disagree On Valid Signatures For Longer Messages | Inconsistency | Informational | The runtimes verify transaction signatures over payloads of any length through the library. |

## Findings that do not apply

- QPA-13 (Discussion On Same-Key Usage Of Raw Ed25519 Signing And ECVRF). The chain uses H2 only for ordinary GRANDPA signatures and does not use the H2 hybrid VRF, so no key in this repository both signs raw Ed25519 messages and makes ECVRF proofs.

## Detailed findings

<a id="qpa-01"></a>

### QPA-01: Weak Ed25519 Public Keys Remove Classical Protection From Hybrid Signatures

| Field | Value |
|---|---|
| Category | Volatile Code, Inconsistency |
| Severity | High |
| Location | crates/pqhybridsign/src/classical/ed25519.rs: 138-149 |
| Status | Pending (preliminary report) |

#### Description

A weak Ed25519 key is admitted for an authority or other trusted signer. For example, a signature with  R = identity  and
s = 0  requires no  Ed25519  secret, yet verifies for different messages.
pqhybridsign/src/classical/ed25519.rs

```text
let Ok(vk) = VerificationKey::try_from(pk) else {
return Choice::from(0u8);
};
Choice::from(u8::from(vk.verify(&sig.into(), msg).is_ok()))
```

The wrapper checks length and parsing but does not reject small-order public keys. This follows its documented  ZIP-215
acceptance policy; the security failure occurs when a protocol trusts such a key as an independent classical factor.
The hybrid verifier requires both results, but the weak key makes the classical result publicly reproducible.
pqhybridsign/src/composite_delta.rs

```text
let classical_ok = <S::Classical as ClassicalScheme>::verify(
&pk[..c_pk], m, S::LABEL, &decoded.classical[..],
);
let pq_ok = <S::Pq as PqScheme>::verify(&pk[c_pk..], m, decoded.pq);
Ok(classical_ok & pq_ok)
```

Reachability in Quip
The validator pins  polkadot-sdk  v0.4.0. Its H2 suite maps to  EdFn512 , and its public-key parser accepts an  Ed25519
key when  ed25519-zebra  decodes it.
polkadot-sdk  v0.4.0,  quip/primitives/crypto-core/src/suite/ed25519_fndsa512.rs

```text
type LibrarySuite = EdFn512;
fn classical_public_is_valid(bytes: &[u8]) -> bool {
let Ok(bytes): core::result::Result<[u8; 32], _> = bytes.try_into() else {
return false;
};
VerificationKey::try_from(bytes).is_ok()
}
```

That H2 type is GRANDPA’s authority key and signature type. GRANDPA verifies a vote against an authority in its voter set.
The validator’s session keys contain H2 GRANDPA and H4 BABE keys.
The admission controls limit exploitation:  set_keys  is signed and verifies an owner-bound proof for both session keys; the
H2 proof requires a full hybrid signature. Election requires an approved account, staking-validator status, and registered
session keys. XQuad transaction signing uses H4, so this  Ed25519  finding does not reach that path.

#### Proof of Concept

1. Save the following as pqhybridsign/crates/pqhybridsign/tests/ed25519_weak_key_repro.rs:

```text
//! Reproduces weak Ed25519 key acceptance in both hybrid suites.
use curve25519_dalek::edwards::CompressedEdwardsY;
use pqhybridsign::classical::Ed25519;
use pqhybridsign::component::ClassicalScheme;
use pqhybridsign::suite::{DeltaSuite, Suite};
use pqhybridsign::{composite, composite_delta, EdFn512, EdMl44};
const LABEL: &[u8] = b"hybrid-ed25519-mldsa44-v1\0";
fn weak_ed25519() -> ([u8; 32], [u8; 64]) {
let mut pk = [0u8; 32];
pk[0] = 1; // Compressed Edwards25519 identity.
let mut sig = [0u8; 64];
sig[0] = 1; // R = identity, s = 0.
(pk, sig)
}
#[test]
fn fixed_classical_signature_verifies_for_multiple_messages() {
let (weak_pk, weak_sig) = weak_ed25519();
assert!(CompressedEdwardsY(weak_pk).decompress().unwrap().is_small_order());
for msg in [b"first".as_slice(), b"second".as_slice(), b"".as_slice()] {
assert!(bool::from(Ed25519::verify(&weak_pk, msg, LABEL, &weak_sig)));
}
// Control: the fixed signature does not work under a generated key.
let (mut sk, mut pk) = ([0u8; 64], [0u8; 32]);
Ed25519::derive(&[0x42; 32], &mut sk, &mut pk).unwrap();
assert!(!CompressedEdwardsY(pk).decompress().unwrap().is_small_order());
let mut sig = [0u8; 64];
Ed25519::sign_deterministic(&sk, b"first", b"nonce", LABEL, &mut sig).unwrap();
assert!(bool::from(Ed25519::verify(&pk, b"first", LABEL, &sig)));
assert!(!bool::from(Ed25519::verify(&pk, b"second", LABEL, &sig)));
assert!(!bool::from(Ed25519::verify(&pk, b"first", LABEL, &weak_sig)));
}
#[test]
fn edml44_requires_a_valid_ml_dsa_signature() {
let mut sk = vec![0u8; EdMl44::SECRET_KEY_LEN];
let mut pk = vec![0u8; EdMl44::PUBLIC_KEY_LEN];
composite::keypair_from_seed::<EdMl44>(&[0x7b; 32], &mut sk, &mut pk).unwrap();
let msg = b"EdMl44 weak-key proof";
let ctx = b"poc";
let mut sig = vec![0u8; EdMl44::SIGNATURE_LEN];
composite::sign_deterministic::<EdMl44>(&sk, msg, ctx, b"nonce", &mut
sig).unwrap();
let (weak_pk, weak_sig) = weak_ed25519();
pk[..32].copy_from_slice(&weak_pk);
sig[..EdMl44::SPLIT].copy_from_slice(&weak_sig);
assert!(composite::verify::<EdMl44>(&pk, msg, ctx, &sig));
assert!(!composite::verify::<EdMl44>(&pk, b"other message", ctx, &sig));
sig[EdMl44::SPLIT + 10] ^= 1;
assert!(!composite::verify::<EdMl44>(&pk, msg, ctx, &sig));
}
#[test]
fn h2_edfn512_requires_a_valid_fn_dsa_signature() {
let mut sk = vec![0u8; EdFn512::SECRET_KEY_LEN];
let mut pk = vec![0u8; EdFn512::PUBLIC_KEY_LEN];
composite_delta::keypair_from_seed::<EdFn512>(&[0x5a; 32], &mut sk, &mut pk)
.unwrap();
let msg = b"GRANDPA H2 weak-key proof";
let ctx = b"quip/substrate-pair-signature/v1";
let mut sig = vec![0u8; EdFn512::MAX_SIGNATURE_LEN];
let len = composite_delta::sign_deterministic::<EdFn512>(
&sk, msg, ctx, b"", &mut sig,
)
.unwrap();
sig.truncate(len);
let (weak_pk, weak_sig) = weak_ed25519();
pk[..32].copy_from_slice(&weak_pk);
sig[..64].copy_from_slice(&weak_sig);
assert!(composite_delta::verify::<EdFn512>(&pk, msg, ctx, &sig));
assert!(!composite_delta::verify::<EdFn512>(
&pk, b"other message", ctx, &sig,
));
sig[65] ^= 1; // First FN-DSA byte, after Ed25519 and the length byte.
assert!(!composite_delta::verify::<EdFn512>(&pk, msg, ctx, &sig));
}
#[test]
fn checked_in_testnet_grandpa_keys_are_not_small_order() {
for raw in [
include_str!("operator_1_grandpa.hex"),
include_str!("operator_2_grandpa.hex"),
include_str!("operator_3_grandpa.hex"),
] {
let bytes = hex::decode(raw.trim()).unwrap();
assert_eq!(bytes.len(), EdFn512::PUBLIC_KEY_LEN);
let key: [u8; 32] = bytes[..32].try_into().unwrap();
let point = CompressedEdwardsY(key).decompress().unwrap();
assert!(!point.is_small_order());
}
}
```

2. From ed25519-weak-key-repro/, copy the pinned genesis fixtures and run the test:

```text
cp quip-validator/runtime/src/genesis_quip_testnet/operator_[123]_grandpa.hex \
pqhybridsign/crates/pqhybridsign/tests/
cd pqhybridsign
cargo +1.95.0 test --locked --no-default-features --features std \
-p pqhybridsign --test ed25519_weak_key_repro -- --nocapture
```

3. Result:
running 4 tests
test checked_in_testnet_grandpa_keys_are_not_small_order ... ok
test fixed_classical_signature_verifies_for_multiple_messages ... ok
test h2_edfn512_requires_a_valid_fn_dsa_signature ... ok
test edml44_requires_a_valid_ml_dsa_signature ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
in 0.02s
The test demonstrates that a weak classical key makes the  Ed25519  half publicly forgeable, while both composite suites still
reject a changed message or damaged post-quantum signature. The genesis-key check covers checked-in keys, not live
rotated authorities.

#### Recommendation

Reject small-order  Ed25519  public keys at external-key admission and in the SDK’s  H2  public-key parser. Audit existing
authority keys and coordinate a versioned consensus rule before applying the same rejection in  Ed25519::verify , which is
shared by the  Ed25519 -based hybrid suites.

<a id="qpa-02"></a>

### QPA-02: Sr25519 Identity Public Keys Remove Classical Protection From Hybrid Signatures

| Field | Value |
|---|---|
| Category | Volatile Code, Inconsistency |
| Severity | High |
| Location | crates/pqhybridsign/src/classical/sr25519.rs: 74-83 |
| Status | Pending (preliminary report) |

#### Description

The  Ristretto  identity public key is 32 zero bytes. A fixed  sr25519  signature with  R = identity ,  s = 0 , and
schnorrkel’s required  0x80  format bit verifies under that key for different messages and signing labels. It requires no
sr25519  signing secret.
pqhybridsign/crates/pqhybridsign/src/classical/sr25519.rs

```text
fn verify(pk: &[u8], msg: &[u8], label: &'static [u8], sig: &[u8]) -> Choice {
let Ok(public) = PublicKey::from_bytes(pk) else {
return Choice::from(0u8);
};
let Ok(signature) = Signature::from_bytes(sig) else {
return Choice::from(0u8);
};
let ctx = signing_context(label);
Choice::from(u8::from(public.verify(ctx.bytes(msg), &signature).is_ok()))
}
```

The parser accepts the identity. After schnorrkel removes the format bit, verification compares  sB − kA  with  R . With  A =
R = identity  and  s = 0 , that equation holds regardless of the message-dependent challenge  k .
The result reaches the hybrid suites, although the post-quantum signature remains mandatory.
pqhybridsign/crates/pqhybridsign/src/composite_delta.rs

```text
let classical_ok = <S::Classical as ClassicalScheme>::verify(
&pk[..c_pk], m, S::LABEL, &decoded.classical[..],
);
let pq_ok = <S::Pq as PqScheme>::verify(&pk[c_pk..], m, decoded.pq);
Ok(classical_ok & pq_ok)
```

#### Proof of Concept

1. Save the following as crates/pqhybridsign/tests/sr25519_identity_poc.rs:

```text
//! Reproduces sr25519 identity-key acceptance through the direct and hybrid APIs.
use pqhybridsign::classical::Sr25519;
use pqhybridsign::component::ClassicalScheme;
use pqhybridsign::suite::{DeltaSuite, Suite};
use pqhybridsign::{composite, composite_delta, SrFn512, SrMl44};
const LABEL_A: &[u8] = b"hybrid-sr25519-mldsa44-v1\0";
const LABEL_B: &[u8] = b"another-label";
fn identity_pair() -> ([u8; 32], [u8; 64]) {
let pk = [0u8; 32]; // Compressed Ristretto identity.
let mut sig = [0u8; 64]; // R=identity, s=0.
sig[63] = 0x80; // schnorrkel signature format bit.
(pk, sig)
}
#[test]
fn direct_identity_accepts_any_message_and_label() {
let (weak_pk, weak_sig) = identity_pair();
for (msg, label) in [
(b"first".as_slice(), LABEL_A),
(b"second".as_slice(), LABEL_A),
(b"first".as_slice(), LABEL_B),
(b"".as_slice(), LABEL_B),
] {
assert!(bool::from(Sr25519::verify(&weak_pk, msg, label, &weak_sig)));
}
let mut unmarked = weak_sig;
unmarked[63] = 0;
assert!(!bool::from(Sr25519::verify(
&weak_pk, b"first", LABEL_A, &unmarked
)));
let mut sk = [0u8; 64];
let mut pk = [0u8; 32];
Sr25519::derive(&[0x42u8; 32], &mut sk, &mut pk).unwrap();
assert_ne!(pk, weak_pk);
let mut sig = [0u8; 64];
Sr25519::sign_deterministic(&sk, b"first", b"nonce", LABEL_A, &mut
sig).unwrap();
assert!(bool::from(Sr25519::verify(&pk, b"first", LABEL_A, &sig)));
assert!(!bool::from(Sr25519::verify(&pk, b"second", LABEL_A, &sig)));
assert!(!bool::from(Sr25519::verify(&pk, b"first", LABEL_B, &sig)));
assert!(!bool::from(Sr25519::verify(&pk, b"first", LABEL_A, &weak_sig)));
}
#[test]
fn srml44_requires_a_valid_mldsa_half() {
let mut sk = vec![0u8; SrMl44::SECRET_KEY_LEN];
let mut pk = vec![0u8; SrMl44::PUBLIC_KEY_LEN];
composite::keypair_from_seed::<SrMl44>(&[0x5au8; 32], &mut sk, &mut
pk).unwrap();
let msg = b"srml44 identity-key proof";
let ctx = b"poc";
let mut sig = vec![0u8; SrMl44::SIGNATURE_LEN];
composite::sign_deterministic::<SrMl44>(&sk, msg, ctx, b"nonce", &mut
sig).unwrap();
let (weak_pk, weak_sig) = identity_pair();
pk[..32].copy_from_slice(&weak_pk);
sig[..64].copy_from_slice(&weak_sig);
assert!(composite::verify::<SrMl44>(&pk, msg, ctx, &sig));
assert!(!composite::verify::<SrMl44>(&pk, b"other", ctx, &sig));
sig[74] ^= 1; // Tamper with the ML-DSA half.
assert!(!composite::verify::<SrMl44>(&pk, msg, ctx, &sig));
}
#[test]
fn srfn512_requires_a_valid_fndsa_half() {
let mut sk = vec![0u8; SrFn512::SECRET_KEY_LEN];
let mut pk = vec![0u8; SrFn512::PUBLIC_KEY_LEN];
composite_delta::keypair_from_seed::<SrFn512>(&[0x6bu8; 32], &mut sk, &mut
pk).unwrap();
let msg = b"srfn512 H4 identity-key proof";
let ctx = b"quip/substrate-pair-signature/v1";
let mut sig = vec![0u8; SrFn512::MAX_SIGNATURE_LEN];
let len =
composite_delta::sign_deterministic::<SrFn512>(&sk, msg, ctx, b"", &mut
sig).unwrap();
sig.truncate(len);
let (weak_pk, weak_sig) = identity_pair();
pk[..32].copy_from_slice(&weak_pk);
sig[..64].copy_from_slice(&weak_sig);
assert!(composite_delta::verify::<SrFn512>(&pk, msg, ctx, &sig));
assert!(!composite_delta::verify::<SrFn512>(&pk, b"other", ctx, &sig));
sig[65] ^= 1; // Tamper with the FN-DSA half.
assert!(!composite_delta::verify::<SrFn512>(&pk, msg, ctx, &sig));
}
```

2. Run the tests from the repository root:

```text
RUSTUP_TOOLCHAIN=1.95.0 cargo test --locked -q -p pqhybridsign \
--test sr25519_identity_poc -- --nocapture
```

3. Result:
running 3 tests
...
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished
in 0.01s
The tests show that the identity key removes the  sr25519  check while each hybrid suite still requires its valid post-quantum
half. They exercise library APIs; they do not submit a transaction or block to Quip.

#### Recommendation

Reject the Ristretto identity public key in  Sr25519::verify . Reject externally supplied identity keys at  sr25519  hybrid key-
import and admission boundaries, including  H4  parsing and validator session-key admission. Ristretto is a prime-order
group, so identity is the only low-order public point.

<a id="qpa-03"></a>

### QPA-03: Additional Secret Copies Remain Outside Zeroization Coverage

| Field | Value |
|---|---|
| Category | Coding Issue |
| Severity | Medium |
| Location | crates/pqhybridsign/src/classical/ed25519.rs: 477-486; crates/pqhybridsign/src/classical/sr25519.rs: 114-129; crates/pqhybridsign/src/derive.rs: 215-218, 254-260; crates/pqhybridsign/src/pq/falcon.rs: 48-58; crates/pqhybridsign/src/seeded_rng.rs: 56-65 |
| Status | Pending (preliminary report) |

#### Description

Several secret-handling paths erase their guarded objects or named buffers while leaving additional secret-bearing stack
storage outside that cleanup. An optimized release build of the audited commit confirms these storage locations on normal
successful execution paths. Public API checks exercise the corresponding derivation, signing, key-generation, and VRF
paths successfully, and inspection of the generated code identifies the copies that are not erased before the relevant function
returns.
The common cause is incomplete coverage of the secret's storage lifecycle. Wiping an owning object does not erase an
earlier source buffer, a temporary return payload, a separate arithmetic operand/result, or an independent hashing buffer.
The confirmed cases are:
1. Hard-derived child seeds and path temporaries
In  crates/pqhybridsign/src/derive.rs:215–218 ,  derive_hard_junction  fills a local 32-byte  child  array and returns
it as  Ok(child) :

```text
let mut child = [0u8; 32];
hk.expand(&info, &mut child)
.map_err(|_| Error::ComponentFailure)?;
Ok(child)
```

The release build copies this array into the return object but does not erase its separate source slot.
In  derive_hard_junction_path  ( derive.rs:254–260 ), each successful call also writes its child seed into a temporary
Result  payload before that seed is copied into the guarded  current  value:

```text
let next = derive_hard_junction(&current.0, chain_code)?;
current.0.zeroize();
current.0 = next;
```

The explicit wipe and destructor cover  current , but not the separate payload. The legitimate returned seed remains usable
as intended; the defect is the additional source storage outside cleanup.
2. ECVRF response arithmetic
In  crates/pqhybridsign/src/classical/ed25519.rs:482 , the response is computed as:

```text
let s = k.0 + challenge_scalar(&c) * secret.0.x;
```

The release build creates a separate 32-byte copy of the nonce for the addition and a separate 32-byte secret-dependent
multiplication result. Neither slot is erased on the successful return path. The original nonce and expanded secret are
guarded and erased, but their guards do not cover these other slots. The public response  s  is not itself the cleanup defect.
3. Deterministic RNG state copied into hashing storage
In  crates/pqhybridsign/src/seeded_rng.rs:56–65 ,  Sha512Counter::generate  hashes  self.state  and the counter,
then wipes the digest. The release build also stores the original 32-byte state in separate hashing storage that is not erased
by this digest wipe or by the RNG owner's drop-time cleanup.
This has a concrete key-generation use:  Falcon512::derive  constructs  SeededRng  from the component seed and
passes it to  KeyPairGenerator512::keygen  ( crates/pqhybridsign/src/pq/falcon.rs:55–57 ). Its state remains the
original seed while the counter advances.
4. Complete Sr25519 secret key retained in SHA-512 buffering
In  crates/pqhybridsign/src/classical/sr25519.rs:114–129 ,  nonce_seed_in  hashes the complete 64-byte classical
secret key and explicitly wipes the resulting digest. In the verified release build, finalization operates on a copy of the hasher,
leaving the original input buffer outside that wipe.
A concrete high-level H4 path is deterministic signing with an empty caller nonce, context, and application message. The
classical component receives the 30-byte framed message  M′ . Processing this input leaves the complete 64-byte secret
key in the original hash buffer at the helper return. The high-level signing and verification calls were executed successfully
with these inputs. The same buffer and cleanup layout was confirmed in the linked validation executable.
This is a copy of the classical secret key itself, rather than merely an external RNG seed. Its persistence after later signing
calls, and after eventual cleanup of the caller's original key, has not been measured.
Security impact
Exploitation requires a separate ability to read the relevant process memory, a memory-containing crash dump, or a host
snapshot before the affected storage is overwritten. The extra copies increase the locations where secrets remain exposed
and can undermine cleanup applied to their intended owners.
A recovered child master seed can regenerate that child's classical and post-quantum keys. A recovered
intermediate path seed can derive subsequent children when the remaining path is known. This does not imply
recovery of the parent seed or unrelated siblings.
A recovered ECVRF nonce or secret multiplication result, together with the matching public proof and the required
nonzero challenge, can compromise the classical secret scalar.
RNG state recovered from the matching Falcon key-generation operation can reproduce its deterministic random
stream and, with the same implementation and other inputs, regenerate the corresponding post-quantum key.
A recovered complete Sr25519 secret key compromises the corresponding classical signing and VRF key.
Compromise of one component does not by itself establish forgery of a complete hybrid signature or proof. Recovery of
Falcon signing randomness alone has not been shown to recover its private key. Likewise, schnorrkel mixes an additional
secret nonce seed into signing and VRF proving, so predicting the external  SeededRng  stream alone is not equivalent to
learning the final Schnorr nonce or DLEQ witness.

#### Proof of Concept

The audit team rebuilt the unmodified library, executed the affected public API paths using test-only keys, and inspected the
generated code.
1. Build configuration
Use source commit  91b962c138bd5a9a2e576acd6c864c0802fdd30a , its unchanged  Cargo.lock , rustc  1.99.1
( 58cf8f9c35b355199727627d07ae34a4e2846d67 ), LLVM  23.1.1 , and target  x86_64-unknown-linux-gnu . Run from the
repository root. Fetch locked dependencies first if they are not cached.
rustc --version --verbose
CARGO_TARGET_DIR=target/mem003-repro cargo rustc --locked --offline -p pqhybridsign
--no-default-features --features alloc,std,vrf --lib --release -- --emit=llvm-ir,asm
The recorded release build completed with exit code 0. Use a fresh target directory; the repository's  stable  selection alone
does not pin the compiler to the version above.
2. Exercise the affected paths
Save the following complete source as  mem003_call_paths.rs  in the repository root:

```text
use pqhybridsign::{
classical::Ed25519,
component::ClassicalScheme,
composite_delta, derive, message,
suite::DeltaSuite,
vrf::ClassicalVrf,
SrFn512,
};
fn main() {
// All key material is generated solely for this validation.
let master = [0x31; 32];
let path = [[0x42; 32], [0x53; 32]];
let child = derive::derive_hard_junction(&master, &path[0]).expect("first
child");
let expected = derive::derive_hard_junction(&child, &path[1]).expect("second
child");
let actual = derive::derive_hard_junction_path(&master, &path).expect("path");
assert_eq!(actual, expected);
println!("PASS hard derivation: two-junction path equals successive
derivations");
let framed = message::m_prime(SrFn512::LABEL, b"", b"").expect("M-prime");
assert_eq!(SrFn512::LABEL.len(), 28);
assert_eq!(framed.len(), 30);
let mut sk = vec![0; SrFn512::SECRET_KEY_LEN];
let mut pk = vec![0; SrFn512::PUBLIC_KEY_LEN];
composite_delta::keypair_from_seed::<SrFn512>(&master, &mut sk, &mut pk)
.expect("H4 keygen (including Falcon SeededRng)");
let mut sig = vec![0; SrFn512::MAX_SIGNATURE_LEN];
let len = composite_delta::sign_deterministic::<SrFn512>(
&sk, b"", b"", b"", &mut sig,
).expect("H4 empty-input deterministic signature");
assert!(composite_delta::verify::<SrFn512>(&pk, b"", b"", &sig[..len]));
assert!(!composite_delta::verify::<SrFn512>(&pk, b"different", b"",
&sig[..len]));
println!("PASS H4: empty nonce/context/message, 30-byte M-prime, signature
verifies; changed message rejects");
let mut repeated_sk = vec![0; SrFn512::SECRET_KEY_LEN];
let mut repeated_pk = vec![0; SrFn512::PUBLIC_KEY_LEN];
composite_delta::keypair_from_seed::<SrFn512>(&master, &mut repeated_sk, &mut
repeated_pk)
.expect("repeat H4 keygen");
assert_eq!(sk, repeated_sk);
assert_eq!(pk, repeated_pk);
println!("PASS Falcon keygen: same test master reproduces the composite
keypair");
let mut ed_sk = [0; Ed25519::SECRET_KEY_LEN];
let mut ed_pk = [0; Ed25519::PUBLIC_KEY_LEN];
Ed25519::derive(&[0x64; 32], &mut ed_sk, &mut ed_pk).expect("Ed25519 derive");
let mut pre = [0; 32];
let mut proof = [0; Ed25519::PROOF_LEN];
Ed25519::vrf_evaluate_deterministic(&ed_sk, b"audit/test/v1\0", b"input", &mut
pre, &mut proof)
.expect("ECVRF prove");
assert!(bool::from(Ed25519::vrf_verify(&ed_pk, b"audit/test/v1\0", b"input",
&pre, &proof)));
assert!(!bool::from(Ed25519::vrf_verify(&ed_pk, b"audit/test/v1\0", b"changed",
&pre, &proof)));
println!("PASS ECVRF: successful proof exercises response arithmetic; changed
input rejects");
println!("These checks exercise successful public API paths; they do not measure
memory residue or its lifetime.");
}
```

Run the following Python script from the same directory. It compiles and executes the source against the release library, then
prints the complete relevant functions from the reader's own LLVM IR and assembly. It discovers generated filenames
instead of relying on a particular Cargo artifact suffix.
from pathlib import Path
import subprocess
deps = Path("target/mem003-repro/release/deps")
rlibs = list(deps.glob("libpqhybridsign-*.rlib"))

```text
assert len(rlibs) == 1, "Use a fresh target directory"
binary = str(Path("mem003_call_paths").resolve())
subprocess.run([
"rustc", "--edition=2021", "-O", "mem003_call_paths.rs",
"--extern", "pqhybridsign=" + str(rlibs[0]),
"-L", "dependency=" + str(deps), "-o", binary
], check=True)
subprocess.run([binary], check=True)
patterns = {
"hard_child": ("6derive20derive_hard_junction",),
"hard_path": ("6derive25derive_hard_junction_path",),
"sr_nonce": ("sr2551913nonce_seed_in",),
"rng": ("13Sha512Counter", "8generate"),
"ecvrf": ("ed255198vrf_impl", "26vrf_evaluate_deterministic"),
}
for ext in ("ll", "s"):
files = list(deps.glob("pqhybridsign-*." + ext))
assert len(files) == 1, "Use a fresh target directory"
lines = files[0].read_text().splitlines()
for name, parts in patterns.items():
starts = [
i for i, line in enumerate(lines)
if (
(ext == "ll" and line.startswith("define "))
or (ext == "s" and line.startswith("_R") and line.endswith(":"))
) and all(part in line for part in parts)
]
assert len(starts) == 1, (ext, name, starts)
first = starts[0]
last = next(
i for i in range(first + 1, len(lines))
if (lines[i] == "}" if ext == "ll"
else lines[i].strip() == ".cfi_endproc")
)
print(f"\n=== {ext}: {name}, lines {first+1}-{last+1} ===")
print("\n".join(lines[first:last+1]))
```

The execution checks completed with exit code 0 and produced:
PASS hard derivation: two-junction path equals successive derivations
PASS H4: empty nonce/context/message, 30-byte M-prime, signature verifies; changed
message rejects
PASS Falcon keygen: same test master reproduces the composite keypair
PASS ECVRF: successful proof exercises response arithmetic; changed input rejects
These checks exercise successful public API paths; they do not measure memory
residue or its lifetime.
3. Inspect the storage and cleanup
In the complete generated functions printed by the script, trace each secret-bearing slot through its writes, consumers,
cleanup, and successful return. The verified configuration gives the following results. Stack offsets are relative to the stack
pointer after allocation of the relevant function's frame.
Function / material  Secret-bearing storage  Observed cleanup gap
HKDF fills the slot; the success path
copies it into the return object and
derive_hard_junction: child seed  [rsp+48,rsp+80)
releases the frame without erasing the
source
The payload is copied into guarded
derive_hard_junction_path:
current; cleanup covers current
[rsp+33,rsp+65)
temporary successful payload
at [rsp,rsp+32), not the payload
Addition reads this copy; the nonce
ECVRF response: additional nonce
[rsp+944,rsp+976)  guard erases the original at
operand
[rsp+624,rsp+656)
Multiplication writes this slot and
ECVRF response: secret multiplication
[rsp+1136,rsp+1168)
addition consumes it; subsequent
result
guards do not erase it
The digest wipe covers
Sha512Counter::generate:
[rsp+320,rsp+352)  [rsp,rsp+64); the separate original-
original RNG state copy
state copy is not erased
The original hasher is copied into a
Sr25519::nonce_seed_in:  [rsp+363,rsp+427) with
separate finalization object; padding
complete secret-key copy  the signing domain  and digest cleanup do not erase the
original key slot
For example, the hard-junction success path contains:
movaps 48(%rsp), %xmm0
movaps 64(%rsp), %xmm1
movups %xmm1, 17(%rbx)
movups %xmm0, 1(%rbx)
The subsequent epilogue releases the frame without wiping that source region.
For the Sr25519 example, the signing domain is 35 bytes. With an empty nonce, the prefix before the message is  35 + 8 +

```text
64 + 8 + 8 = 123  bytes. The complete secret key occupies input-buffer offsets  [43,107) . The 30-byte H4  M′  supplies
five bytes to complete a 128-byte block, then overwrites only buffer offsets  [0,25)  with its remaining bytes. The key region
remains intact. Finalization copies the original 224-byte hasher at  [rsp+240,rsp+464)  into another object, and the digest
wipe covers only  [rsp,rsp+64) . The original key slot is not erased before the helper returns.
```

The linked validation executable can also be inspected directly:
objdump -Cd ./mem003_call_paths
Inspect the same functions and their complete return paths. LLVM  lifetime.end  markers are not erasure instructions, and
a wipe of one owner does not cover a separate slot.
Artifact names, labels, and offsets can differ with compiler or optimization changes. The execution checks establish
successful API paths; the generated-code inspection establishes the specific cleanup gaps. This procedure does not
demonstrate an attacker-accessible memory read or measure how long the residue survives subsequent calls.

#### Recommendation

Wipe the child-seed and path-result copies in  derive.rs , the ECVRF nonce and multiplication temporaries in
ed25519.rs , and the secret-bearing SHA-512 buffers in  seeded_rng.rs  and  sr25519.rs .
Preserve intended return values and deterministic vectors. Verify cleanup in final linked builds on supported targets, and
document any copies the compiler or dependencies prevent you from erasing.

<a id="qpa-04"></a>

### QPA-04: Failed Budget Reads Can Reset The Stateless Signing Counter

| Field | Value |
|---|---|
| Category | Logical Issue |
| Severity | Medium |
| Location | crates/pqhybridsign/src/vrf.rs: 967-971 |
| Status | Pending (preliminary report) |

#### Description

The Python and JavaScript budget adapters return  None  when  consumed()  throws or returns an invalid count. They save
the error for later, but their  record()  methods still call the backing store. See  crates/pqhybridsign-py/src/vrf.rs:65–

```text
94  and  crates/pqhybridsign-wasm/src/lib.rs:974–1008 .
```

Python adapter in  crates/pqhybridsign-py/src/vrf.rs

```text
69 Err(err) => {
70  self.record_error(err);
71  return None;
72 }
```

The Rust budget helper treats  None  as an untracked key.
Budget helper in  crates/pqhybridsign/src/budget.rs

```text
180 let consumed = store.consumed(&key).unwrap_or(0);
```

The helper then writes  1  as the new total. A store that replaces the count as documented can overwrite a higher count,
even for an exhausted key. The VRF path proceeds to post-quantum signing, and the wrapper raises the saved error without
returning the proof. The write persists, so later successful calls can exceed the key material’s lifetime usage limit. The same
defect affects Python’s  StatefulSecretKey.sign_stateless  and both JavaScript  signStateless  entry points. See
crates/pqhybridsign/src/budget.rs:174–194  and  crates/pqhybridsign/src/vrf.rs:967–974 .

#### Recommendation

Make  consumed()  return  Result<u64, Self::Error> . Return  Ok(0)  for a confirmed missing entry and propagate read
or conversion errors before writing or signing.

<a id="qpa-05"></a>

### QPA-05: Hybrid Signatures Can Be Spliced Across Composite Identities

| Field | Value |
|---|---|
| Category | Volatile Code, Inconsistency |
| Severity | Medium |
| Location | crates/pqhybridsign/src/composite.rs: 181-185; crates/pqhybridsign/src/message.rs: 17-22 |
| Status | Pending (preliminary report) |

#### Description

Both signature components sign a message frame containing the suite, context, and message, but neither public-key half.
The frame’s size is defined in
pqhybridsign/crates/pqhybridsign/src/message.rs:17 :

```text
pub fn m_prime_len(label: &[u8], ctx: &[u8], msg: &[u8]) -> Result<usize> {
if ctx.len() > 255 {
return Err(Error::ContextTooLong);
}
Ok(1 + label.len() + 1 + ctx.len() + msg.len())
}
```

The  pqhybridsign/crates/pqhybridsign/src/composite.rs:180  checks each signature half against only its matching key
half:

```text
let classical_ok =
<S::Classical as ClassicalScheme>::verify(&pk[..c_pk], m, S::LABEL,
&sig[..split]);
let pq_ok = <S::Pq as PqScheme>::verify(&pk[c_pk..], m, &sig[split..]);
// Bitwise AND, never `&&`: no short circuit, no timing signal.
Ok(classical_ok & pq_ok)
```

The  pqhybridsign/crates/pqhybridsign/src/composite_delta.rs:161  follows the same pattern. A classical signature
from one identity and a post-quantum signature from another can therefore verify under a public key assembled from their
corresponding halves.
Impact:
If two trusted identities reuse a component, a signature obtained from one can help authorize a message under the other
when the attacker controls the opposite component. A verifier that accepts a newly assembled composite key can also
attribute a spliced signature to a pair neither original signer authorized. Exploitation depends on that key reuse or acceptance
of the mixed pair.

#### Recommendation

Version the signature format and make both components sign a transcript containing the canonical complete
composite public key.
Derive that key from the signing secrets, or validate both halves before signing.

<a id="qpa-06"></a>

### QPA-06: Hybrid VRF Proof Can Be Rebound To An Unauthorized Composite Key Pair

| Field | Value |
|---|---|
| Category | Volatile Code, Inconsistency |
| Severity | Medium |
| Location | crates/pqhybridsign/src/vrf.rs: 295-306, 698-707 |
| Status | Pending (preliminary report) |

#### Description

The hybrid VRF joins a classical proof and an FN-DSA binding signature, but neither component authenticates the complete
composite public key. The FN-DSA binding message includes the suite label, VRF input, and classical pre-output; it omits
both public-key halves.
pqhybridsign/crates/pqhybridsign/src/vrf.rs:295

```text
pub fn binding_message(label: &[u8], input: &[u8], pre_output: &[u8]) -> [u8;
BINDING_MESSAGE_LEN] {
let mut hasher = Sha256::new();
hasher.update(BINDING_DOMAIN);
hasher.update((label.len() as u64).to_be_bytes());
hasher.update(label);
hasher.update((input.len() as u64).to_be_bytes());
hasher.update(input);
hasher.update(pre_output);
let mut out = [0u8; BINDING_MESSAGE_LEN];
out.copy_from_slice(&hasher.finalize());
out
}
```

The  signing path  signs that message with the FN-DSA secret. Verification checks the classical proof against the first
public-key half and the binding signature against the second half. It never checks that the halves were authorized as one
identity.
pqhybridsign/crates/pqhybridsign/src/vrf.rs:698 :

```text
let classical_ok = <S::Classical as ClassicalVrf>::vrf_verify(
&pk[..c_pk],
S::LABEL,
input,
pre_output,
classical,
);
let message = binding_message(S::LABEL, input, pre_output);
let binding_ok = <S::Pq as PqScheme>::verify(&pk[c_pk..], &message, binding);
bool::from(classical_ok & binding_ok)
```

An attacker who observes a valid proof for a fixed input can keep its classical pre-output and proof, generate a new FN-DSA
key, sign the same binding message, and present the result under  victim_classical_pk || attacker_fndsa_pk .
verify_delta  accepts that pairing.  make_bytes_delta  verifies it and derives the same output as the victim’s proof for the
same input, context, and requested length.

#### Impact and preconditions

The library accepts a proof as belonging to a composite identity that the classical-key owner never authorized. This can
misattribute a VRF result if a relying system accepts or registers the attacker-selected mixed public key without independent
proof of possession of both halves.
The attacker needs an observed valid victim proof for the same suite and input, and the ability to submit or register the mixed
public key. No victim secret is needed. This does not forge a proof under the victim’s original complete public key or let the
attacker choose a different VRF output.

#### Recommendation

1. Version the proof format and bind a canonical digest of the complete composite public key into the classical VRF
transcript on both evaluation and verification. An observed classical proof would then be unusable under a newly
paired FN-DSA key.
2. Bind the same complete-key digest into the FN-DSA binding message. Changing only that message is insufficient
because the attacker can sign it with their replacement FN-DSA key.
3. At independent key-registration boundaries, require authorization or proof of possession for both halves and
authenticate the complete pair.

<a id="qpa-07"></a>

### QPA-07: Entropy Failures Bypass Error Handling In Hedged Signing And VRF Generation

| Field | Value |
|---|---|
| Category | Coding Issue |
| Severity | Low |
| Location | crates/pqhybridsign/src/classical/sr25519.rs: 53-57, 209-220; crates/pqhybridsign/src/pq/falcon.rs: 69-73 |
| Status | Pending (preliminary report) |

#### Description

The hedged Sr25519 signing, Sr25519 VRF-generation, and Falcon signing adapters obtain a 32-byte seed through
RngCore::fill_bytes . When the supplied entropy source fails, this call can panic instead of propagating the failure
through the library's normal  Result  error channel.
crates/pqhybridsign/src/pq/falcon.rs:69–73 — Falcon hedged signing

```text
69 let mut seed = [0u8; 32];
70 rng.fill_bytes(&mut seed);
71 let result = sign_with_seed(sk, msg, &seed, sig_out);
72 seed.zeroize();
73 result
crates/pqhybridsign/src/classical/sr25519.rs:53–57 — Sr25519 hedged signing
53 let mut seed = [0u8; 32];
54 rng.fill_bytes(&mut seed);
55 let result = sign_with_rng(sk, msg, label, &mut SeededRng::new(seed), sig_out);
56 seed.zeroize();
57 result
crates/pqhybridsign/src/classical/sr25519.rs:209–220 — Sr25519 hedged VRF generation
209 let mut seed = [0u8; 32];
210 rng.fill_bytes(&mut seed);
211 let result = evaluate_with_rng(
212  sk,
213  label,
214  input,
215  &mut SeededRng::new(seed),
216  pre_output_out,
217  proof_out,
218 );
219 seed.zeroize();
220 result
```

In the locked  rand_core 0.6.4 ,  OsRng::fill_bytes  calls  try_fill_bytes  and explicitly panics if it returns an error.
Although this behavior is permitted by the dependency's contract, using the available fallible interface would allow the library
to preserve normal error propagation and caller control.
The affected paths include H2 and H4 hedged signing and H4 hedged VRF generation. These paths are directly reachable
with valid keys, ordinary messages, and correctly sized output buffers. H2 hedged VRF generation does not consume
external randomness, and the H2/H4 deterministic signing and VRF entry points are not affected by this mechanism.
A panic bypasses ordinary error handling and may terminate an operation, task, thread, or process, depending on the caller's
panic strategy and isolation boundaries. An entropy failure already prevents completion of the affected hedged operation; the
additional availability risk is that a manageable failure may be amplified into broader or persistent service interruption.
During composite signing, the classical signature half may already have been written before Falcon's entropy request fails.
The call does not return success, and this does not establish successful production of a new complete hybrid signature or a
verification bypass.
Entropy-source failures are generally uncommon for a normally operating  OsRng , and no attacker-controlled trigger has
been established. The confirmed issue is incomplete error propagation; remote denial of service, production-node
termination, and consensus disruption have not been demonstrated.

#### Recommendation

Use  try_fill_bytes  at the affected seed draws and propagate its returned errors through an appropriate library error,
such as  Error::ComponentFailure . Protect temporary seeds with a drop guard so cleanup also covers early error returns.
Where practical, validate deterministic input lengths before requesting entropy, and document that callers must discard
output from unsuccessful operations. Using  try_fill_bytes  handles its reported errors; it does not guarantee that arbitrary
caller-supplied RNG implementations cannot panic.

<a id="qpa-08"></a>

### QPA-08: Custom Suite Labels Can Pass Validation And Fail Key Derivation

| Field | Value |
|---|---|
| Category | Volatile Code |
| Severity | Low |
| Location | crates/pqhybridsign/src/derive.rs: 20-21, 59-60, 156-157 |
| Status | Pending (preliminary report) |

#### Description

The three suite declaration macros check at compile time that the composed name matches the registry literal, the declared
byte count includes the trailing NUL, and the name tokens match the components. Those checks can accept a custom suite
label that exceeds the capacity of the HKDF derivation buffer. See  crates/pqhybridsign/src/suite.rs:60–95 ,  :175–

```text
225 , and  :301–349 .
```

Component seed derivation in  crates/pqhybridsign/src/derive.rs

```text
56 let mut info = [0u8; MAX_INFO];
57 let write_info = |info: &mut [u8; MAX_INFO], prefix: &[u8]| -> Result<usize> {
58  let n = prefix.len() + label.len();
59  if n > MAX_INFO {
60  return Err(Error::OutputBufferTooSmall {
61  needed: n,
62  actual: MAX_INFO,
63  });
64  }
```

The private buffer holds 80 bytes. The 10-byte  classical/  prefix leaves 70 bytes for the suite label, including its trailing
NUL. At 71 bytes or more,  composite::keypair_from_seed ,  composite_delta::keypair_from_seed , and
stateful_composite::keygen  all fail when they reach this check for their respective suite types. See
crates/pqhybridsign/src/derive.rs:13–20  and  :56–77 .
The 14-byte  vrf-stateless/  prefix leaves 66 bytes. A stateful suite with a 67–70-byte label can generate its ordinary key.
With the  vrf  feature enabled,  vrf::derive_stateless_key  fails while deriving the dedicated seed, before it calls
stateful_composite::keygen . At the first failing length on either path,  OutputBufferTooSmall  reports 81 bytes needed
and 80 available. The counts describe internal storage that the caller cannot resize. All shipped derivation labels fit. See
crates/pqhybridsign/src/derive.rs:98  and  :151–169 , and  crates/pqhybridsign/src/vrf.rs:1119–1128 .

#### Recommendation

Use  Hkdf::expand_multi_info  in both derivation helpers and pass the prefix and the complete NUL-terminated label as
separate slices.  HKDF  processes the same bytes in the same order, preserving existing derived keys and removing the
buffer limit without allocating.

<a id="qpa-09"></a>

### QPA-09: Oversized H4 Transcript Fields Reach A Panicking Length Assertion

| Field | Value |
|---|---|
| Category | Volatile Code |
| Severity | Low |
| Location | crates/pqhybridsign/src/classical/sr25519.rs: 81-82 |
| Status | Pending (preliminary report) |

#### Description

The H4 VRF verifier passes its input to schnorrkel’s transcript after checking the public-key length and proof structure. The
relevant call is in  pqhybridsign/crates/pqhybridsign/src/classical/sr25519.rs .

```text
fn verify(pk: &[u8], msg: &[u8], label: &'static [u8], sig: &[u8]) -> Choice {
let Ok(public) = PublicKey::from_bytes(pk) else {
return Choice::from(0u8);
};
let Ok(signature) = Signature::from_bytes(sig) else {
return Choice::from(0u8);
};
@>  let ctx = signing_context(label);
@>  Choice::from(u8::from(public.verify(ctx.bytes(msg), &signature).is_ok()))
}
```

Schnorrkel passes that slice to Merlin. Merlin 3.0.0 converts transcript lengths to  u32  using an assertion:

```text
assert!(x <= (u32::max_value() as usize));
```

On a 64-bit caller, an input of  u32::MAX + 1  bytes reaches that assertion and panics before the verifier can return  false .
Ordinary H4 signing and verification also pass their framed message to a schnorrkel transcript.
Impact:
A direct caller that accepts a single field larger than 4 GiB can encounter a panic through an API that normally returns  bool
or  Result . Whether that panic terminates the process depends on its panic configuration. Supplying such a field requires
substantial address space.

#### Recommendation

Check field lengths before passing H4 inputs to schnorrkel. Return  false  from verification or a length error from fallible
APIs when a transcript field exceeds  u32::MAX .
Apply the check to the computed ordinary-signature frame, VRF input, output context, and requested output length.
Protocol callers should enforce smaller operational limits at ingress.

<a id="qpa-10"></a>

### QPA-10: Delta Signature Decoding Occurs After Message Framing

| Field | Value |
|---|---|
| Category | Coding Issue |
| Severity | Informational |
| Location | crates/pqhybridsign/src/composite.rs: 266-275; crates/pqhybridsign/src/composite_delta.rs: 167-171 |
| Status | Pending (preliminary report) |

#### Description

composite_delta::verify , used by the H2 and H4 suites, constructs the complete framed message  M′  before decoding
the signature structure. With a correctly sized public key and an accepted context length, even an empty, truncated, or
otherwise structurally invalid signature can therefore trigger message processing before rejection.
crates/pqhybridsign/src/composite_delta.rs. Signature decoding occurs inside the message-framing callback.

```text
167 @>  let outcome = with_m_prime::<Choice>(S::LABEL, msg, ctx, |m| {
168  // Decoding rejects a bad length field, a truncated body and
169  // trailing bytes before anything below reads the post-quantum
170  // signature (`crate::encoding_delta`'s own decode order).
171 @>  let decoded = encoding_delta::decode_delta(sig, S::MIN_PQ_SIG_LEN)?;
```

For H2/H4, the framed length is  msg.len() + ctx.len() + 30 . Frames exceeding 512 bytes select the heap branch when
alloc  is enabled, including in the frozen chain configuration. The helper allocates the full frame and copies the message
before invoking the callback that performs signature decoding.
crates/pqhybridsign/src/composite.rs. Heap allocation and message construction precede callback execution.

```text
266  #[cfg(feature = "alloc")]
267  {
268 @>  let mut buf = alloc::vec![0u8; needed];
269  let out = match write_m_prime(&mut buf, label, ctx, msg) {
270 @>  Ok(n) => f(&buf[..n]),
271  Err(e) => Err(e),
272  };
273  buf.zeroize();
274  out
275  }
```

The existing  encoding_delta::decode_delta  function borrows the signature and performs no allocation. Its structural
checks depend only on the signature and the suite's minimum post-quantum signature length, so they can run before
message framing. For example, an empty signature can be rejected immediately without allocating or copying any message
data.
The current ordering introduces avoidable message-sized allocation, copying, and subsequent wiping for requests whose
signature structure already determines rejection. Shorter messages also incur unnecessary framing work, although they use
the stack buffer rather than a heap allocation.

#### Recommendation

Decode and validate the delta signature structure immediately after checking the public-key length, returning  false  on
decoding failure before entering  with_m_prime . Reuse the existing decoder and preserve its accepted encoding range
rather than hardcoding the current backend's signature length.
Retain the existing non-short-circuit combination of the two cryptographic verification results for structurally valid signatures.
Callers should continue enforcing appropriate message-size and concurrency limits, since early structural rejection does not
bound the cost of well-formed inputs.

<a id="qpa-11"></a>

### QPA-11: Missing Key-Length Prechecks In Direct Falcon Component APIs

| Field | Value |
|---|---|
| Category | Logical Issue |
| Severity | Informational |
| Location | crates/pqhybridsign/src/pq/falcon.rs: 79-84, 86-91, 94-100 |
| Status | Pending (preliminary report) |

#### Description

The public  Falcon512  component does not check key lengths before key-dependent preparation in its direct verification
and signing adapters. Consequently, inputs whose lengths already make them invalid can trigger avoidable hashing before
rejection. Signing also reports incorrect secret-key lengths as a generic component failure.
crates/pqhybridsign/src/pq/falcon.rs. Direct verification forwards the public key to the backend without a length
precheck.

```text
86  fn verify(pk: &[u8], msg: &[u8], sig: &[u8]) -> Choice {
87 @>  let Some(vk) = VerifyingKey512::decode(pk) else {
88  return Choice::from(0u8);
89  };
90  Choice::from(u8::from(vk.verify(sig, &EMPTY_DOMAIN, &HASH_ID_RAW, msg))
)
91  }
```

For the pinned  fn-dsa  0.4.0 implementation, a Falcon-512 public key must be exactly 897 bytes. However,
VerifyingKey512::decode  computes  hashed_vrfykey_from_vrfykey(src)  before the header and exact-length checks.
This helper absorbs the entire supplied slice into SHAKE256. An oversized public key therefore incurs avoidable
O(pk.len())  CPU work before rejection.
crates/pqhybridsign/src/pq/falcon.rs. Deterministic signing derives its seed before validating the secret key.

```text
79  fn sign_deterministic(sk: &[u8], msg: &[u8], nonce: &[u8], sig_out: &mut [
u8]) -> Result<()> {
80 @>  let mut seed = nonce_seed(sk, nonce, msg);
81  let result = sign_with_seed(sk, msg, &seed, sig_out);
82  seed.zeroize();
83  result
84  }
A Falcon-512 secret key must be exactly 1345 bytes. Nevertheless,  nonce_seed  at  falcon.rs:125–138  hashes the
complete supplied secret key, nonce, and message before the backend decoder can reject an incorrect key length. The
deterministic entry point therefore performs avoidable  O(sk.len() + nonce.len() + msg.len())  hashing on such calls.
crates/pqhybridsign/src/pq/falcon.rs. The shared signing helper checks the output length but maps every secret-
key decoding failure to ComponentFailure.
94 fn sign_with_seed(sk: &[u8], msg: &[u8], seed: &[u8; 32], sig_out: &mut [u8])
-> Result<()> {
95  check_len(sig_out, Falcon512::SIGNATURE_LEN)?;
96 @>  let mut signing_key = SigningKey512::decode(sk).ok_or(Error::
ComponentFailure)?;
Secret-key decoding failures, including incorrect lengths, are mapped to ComponentFailure without distinguishing length
errors. The unnecessary secret-key hashing before rejection occurs only in the deterministic signing adapter.
```

These issues affect direct Falcon component calls. H2/H4 composite and hybrid VRF entry points already enforce aggregate
key lengths before passing component keys to Falcon.
The confirmed impact is avoidable hashing and inconsistent error classification. Incorrect-length keys remain rejected, and
no practical denial of service has been demonstrated.

#### Recommendation

Check the public-key length at the start of  Falcon512::verify , before invoking  VerifyingKey512::decode , and preserve
the existing  Choice::from(0u8)  rejection result for incorrect lengths.
Check secret-key and signature-output lengths at the beginning of both signing entry points, before external seed acquisition
or deterministic nonce-seed derivation. Return  Error::BadLength  with the expected and actual lengths for size
mismatches, and retain defensive length checks in the shared helper. Continue using  ComponentFailure  for correctly sized
keys whose encodings the backend rejects.
Preserve the existing high-level aggregate-length checks and the cryptographic behavior for valid inputs. These checks can
be implemented in the component adapter without changing the underlying signature algorithms.

<a id="qpa-12"></a>

### QPA-12: Verifier Builds Can Disagree On Valid Signatures For Longer Messages

| Field | Value |
|---|---|
| Category | Inconsistency |
| Severity | Informational |
| Location | crates/pqhybridsign/src/composite.rs: 276-277 |
| Status | Pending (preliminary report) |

#### Description

Composite signing and verification build a framed message in a 512-byte stack buffer. Frames above that size use heap
allocation when the  alloc  feature is enabled. Without it, the shared frame builder returns  OutputBufferTooSmall  before
either signature component runs. See  crates/pqhybridsign/src/composite.rs:250–283 .
Frame builder in  crates/pqhybridsign/src/composite.rs

```text
276 #[cfg(not(feature = "alloc"))]
277 {
278  Err(Error::OutputBufferTooSmall {
279  needed,
280  actual: STACK_M_PRIME,
281  })
282 }
```

Both public verifiers convert that capacity error into  false , making it indistinguishable from an invalid signature. On the
Falcon path, the failure occurs before signature decoding. See  crates/pqhybridsign/src/composite.rs:180–192  and
crates/pqhybridsign/src/composite_delta.rs:167–192 .
Verification result in  crates/pqhybridsign/src/composite.rs

```text
188 match outcome {
189  // The only conversion to `bool`, at the API boundary.
190  Ok(choice) => bool::from(choice),
191  Err(_) => false,
192 }
EdMl44  and  SrMl44  add 28 framing bytes, so context and message fit together up to 484 bytes.  EdFn512  and  SrFn512
add 30, leaving 482 bytes. With an empty context, a 485-byte ML-DSA message or a 483-byte Falcon message crosses the
limit. An allocating build can sign and verify either normally, while a no-alloc verifier rejects the identical input. Both hedged
and deterministic signing use this frame builder.
```

If allocating and no-alloc verifiers must agree on the same decisions, and their protocol permits these lengths, honest peers
can disagree over ordinary generated keys and signatures. The bindings enable allocation; an affected deployment mixing
verifier configurations has not been established.

#### Recommendation

Make supported input lengths consistent across verifier builds, for example by accepting caller-provided scratch storage in
no-alloc builds. Report capacity failures separately from invalid signatures. If a protocol intentionally limits frame size, enforce
the same limit on every participant.
