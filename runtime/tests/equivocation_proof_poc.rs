//! GregoAI 006: an equivocation report with an oversized key-ownership proof.
//!
//! The finding's PoC, ported to the fixed runtime. It runs the compiled Wasm
//! runtime through `sc_executor::WasmExecutor` with the node's default heap,
//! as nodes do: the pool's `validate_transaction`, one call per extrinsic for
//! the author, and one `Core_execute_block` for a peer's import. (On
//! polkadot-stable2609 a real peer imports on twice that heap, #11557; these
//! calls use the single heap, the stricter of the two.) Before the
//! fix, the pool accepted a 458,753-entry signed GRANDPA report that then
//! trapped the author ("Requested allocation size is too large"). A mixed
//! 458,752-entry report was included by the author, but no peer could import
//! the block ("Allocator ran out of space").
//!
//! The proof is now `BoundedMembershipProof`, so neither report decodes: the
//! pool refuses it, the author rejects it cleanly and keeps building, and a
//! block carrying it fails at decode. The runtime's call type can no longer
//! hold such a proof, so the report is encoded by hand. Each case has an
//! in-bound control built the same way, which decodes and is accepted.
//!
//! The native harness (the executor's Wasm compile, hybrid signing) is slow
//! in debug, so the test runs in release only, with `<package>` this copy's
//! runtime: `quip-protocol-runtime` for runtime/, `quip-testnet-runtime` for
//! runtime-testnet/ (one line for both copies, so the parity gate sees no
//! difference):
//! `cargo test --release -p <package> --test equivocation_proof_poc -- --nocapture`

use codec::{Compact, Decode, Encode};
use quip_protocol_runtime::{
    configs::key_owner_proof::BoundedMembershipProof, native_tx_extension, Address, Block, Header,
    Runtime, RuntimeCall, RuntimeGenesisConfig, Signature, SignedPayload, UncheckedExtrinsic,
    SLOT_DURATION, UNIT, WASM_BINARY,
};
use quip_transaction_crypto::{account_id_from_public, HybridPair, HybridTxSignature};
use sc_executor::WasmExecutor;
use sp_consensus_babe::{
    digests::{PreDigest, SecondaryPlainPreDigest},
    Slot, BABE_ENGINE_ID,
};
use sp_consensus_grandpa::{localized_payload, AuthorityPair as GrandpaPair, EquivocationProof};
use sp_core::{
    traits::{CallContext, CodeExecutor, RuntimeCode, WrappedRuntimeCode},
    Pair as _, H256,
};
use sp_io::{SubstrateHostFunctions, TestExternalities};
use sp_runtime::{
    generic,
    traits::Header as _,
    transaction_validity::{
        InvalidTransaction, TransactionSource, TransactionValidity, TransactionValidityError,
    },
    ApplyExtrinsicResult, BuildStorage, Digest, DigestItem, Storage,
};
use std::sync::Mutex;

/// The runtime's own error log. A Wasm runtime that panics logs the message
/// here, under target `runtime`, and then traps (`unreachable`), so the
/// executor's error alone does not say why.
static RUNTIME_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());

struct RuntimeLog;
impl log::Log for RuntimeLog {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.target() == "runtime" && metadata.level() <= log::Level::Error
    }
    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            RUNTIME_LOG.lock().unwrap().push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}
static LOGGER: RuntimeLog = RuntimeLog;

/// Two conflicting prevotes signed by a fresh key that belongs to no
/// validator.
fn equivocation() -> EquivocationProof<H256, u32> {
    let key = GrandpaPair::from_string("//NotAValidator", None).unwrap();
    let (set_id, round) = (0u64, 1u64);
    let mut bytes = set_id.encode();
    bytes.push(0); // Equivocation::Prevote
    bytes.extend(round.encode());
    bytes.extend(key.public().encode());
    for t in [1u8, 2] {
        let target = (H256::repeat_byte(t), 1u32);
        bytes.extend(target.encode());
        bytes.extend(
            key.sign(&localized_payload(
                round,
                set_id,
                &(0u8, target.0, target.1),
            ))
            .encode(),
        );
    }
    EquivocationProof::decode(&mut &bytes[..]).unwrap()
}

/// The signed `Grandpa::report_equivocation` call with this proof, encoded.
/// The proof is the call's last field: the call is encoded with an empty
/// bounded proof, whose bytes are then swapped for these nodes' plain
/// `sp_session::MembershipProof` encoding.
fn report(trie_nodes: Vec<Vec<u8>>) -> Vec<u8> {
    let empty = BoundedMembershipProof::default();
    let call: RuntimeCall = pallet_grandpa::Call::<Runtime>::report_equivocation {
        equivocation_proof: Box::new(equivocation()),
        key_owner_proof: empty.clone(),
    }
    .into();
    let encoded = call.encode();
    let tail = empty.encode();
    assert!(encoded.ends_with(&tail));
    let mut bytes = encoded[..encoded.len() - tail.len()].to_vec();
    bytes.extend(
        sp_session::MembershipProof {
            session: 0,
            trie_nodes,
            validator_count: 0,
        }
        .encode(),
    );
    bytes
}

/// `n` distinct 3-byte entries.
fn uniform(n: u32) -> Vec<Vec<u8>> {
    (0..n).map(|i| i.to_le_bytes()[..3].to_vec()).collect()
}

/// 458,752 distinct entries spread over several allocator size classes.
fn mixed() -> Vec<Vec<u8>> {
    (0..458_752u32)
        .map(|i| {
            let mut v = i.to_le_bytes()[..3].to_vec();
            match i {
                0 => v.resize(131_073, 1),
                1..=65_535 => v.truncate(2),
                65_536..=71_735 => v.resize(33, 1),
                _ => {}
            }
            v
        })
        .collect()
}

/// A call's bytes, encoded as they are, inside a payload or an extrinsic.
struct Raw<'a>(&'a [u8]);
impl Encode for Raw<'_> {
    fn size_hint(&self) -> usize {
        self.0.len()
    }
    fn encode_to<T: codec::Output + ?Sized>(&self, dest: &mut T) {
        dest.write(self.0);
    }
}

struct Harness {
    genesis: Storage,
    genesis_hash: H256,
    executor: WasmExecutor<SubstrateHostFunctions>,
    sender: HybridPair,
}

impl Harness {
    fn new() -> Self {
        log::set_logger(&LOGGER).expect("the only logger in this test binary");
        log::set_max_level(log::LevelFilter::Error);
        let sender = HybridPair::from_seed_slice(&[7; 32]).unwrap();
        let who = account_id_from_public(&sender.public());
        let genesis = RuntimeGenesisConfig {
            balances: pallet_balances::GenesisConfig {
                balances: vec![(who, 1_000 * UNIT)],
                ..Default::default()
            },
            ..Default::default()
        }
        .build_storage()
        .unwrap();
        let genesis_hash = TestExternalities::new(genesis.clone())
            .execute_with(|| frame_system::BlockHash::<Runtime>::get(0));
        Self {
            genesis,
            genesis_hash,
            executor: WasmExecutor::<SubstrateHostFunctions>::builder().build(),
            sender,
        }
    }

    /// One runtime call in a fresh instance, as each step of block authoring
    /// and each import is. A failed call's error carries the runtime's error
    /// log for it, where a runtime panic says why.
    fn call(
        &self,
        state: &mut TestExternalities,
        method: &str,
        data: &[u8],
    ) -> Result<Vec<u8>, String> {
        let wasm = WASM_BINARY.expect("tests build the Wasm runtime");
        let fetcher = WrappedRuntimeCode(wasm.into());
        let code = RuntimeCode {
            code_fetcher: &fetcher,
            heap_pages: None,
            hash: sp_io::hashing::blake2_256(wasm).to_vec(),
        };
        RUNTIME_LOG.lock().unwrap().clear();
        self.executor
            .call(
                &mut state.ext(),
                &code,
                method,
                data,
                CallContext::Onchain { import: false },
            )
            .0
            .map_err(|error| {
                let log = RUNTIME_LOG.lock().unwrap().join("\n");
                format!("{error}\nruntime log: {log}")
            })
    }

    fn state(&self) -> TestExternalities {
        TestExternalities::new(self.genesis.clone())
    }

    /// A V4 signed extrinsic carrying `call`'s bytes, encoded by hand: the
    /// signed payload hashes `(call, extension, implicit)` as `SignedPayload`
    /// does, and the extrinsic is the length-prefixed version byte, address,
    /// signature, extension and call.
    fn sign(&self, call: &[u8]) -> Vec<u8> {
        let who = account_id_from_public(&self.sender.public());
        let ext = native_tx_extension(generic::Era::Immortal, 0, 0);
        let implicit = self.state().execute_with(|| {
            let any: RuntimeCall = frame_system::Call::<Runtime>::remark { remark: vec![] }.into();
            SignedPayload::new(any, ext.clone())
                .unwrap()
                .deconstruct()
                .2
        });
        let payload = (Raw(call), &ext, &implicit).encode();
        let signature: Signature = if payload.len() > 256 {
            HybridTxSignature::sign(&self.sender, &sp_io::hashing::blake2_256(&payload))
        } else {
            HybridTxSignature::sign(&self.sender, &payload)
        };
        let mut body = vec![0b1000_0100u8]; // signed, V4
        body.extend(Address::Id(who).encode());
        body.extend(signature.encode());
        body.extend(ext.encode());
        body.extend_from_slice(call);
        let mut extrinsic = Compact(body.len() as u32).encode();
        extrinsic.extend(body);
        extrinsic
    }

    fn validate(&self, extrinsic: &[u8]) -> Result<TransactionValidity, String> {
        let args = (
            TransactionSource::External,
            Raw(extrinsic),
            self.genesis_hash,
        )
            .encode();
        self.call(
            &mut self.state(),
            "TaggedTransactionQueue_validate_transaction",
            &args,
        )
        .map(|out| TransactionValidity::decode(&mut &out[..]).unwrap())
    }

    fn header(&self) -> Header {
        let pre = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
            authority_index: 0,
            slot: Slot::from(1u64),
        });
        Header::new(
            1,
            H256::zero(),
            H256::zero(),
            self.genesis_hash,
            Digest {
                logs: vec![DigestItem::PreRuntime(BABE_ENGINE_ID, pre.encode())],
            },
        )
    }

    fn timestamp() -> UncheckedExtrinsic {
        generic::UncheckedExtrinsic::new_bare(
            pallet_timestamp::Call::<Runtime>::set { now: SLOT_DURATION }.into(),
        )
        .into()
    }

    /// The author applies the timestamp and then each extrinsic, one call at a
    /// time, keeping those that apply, then seals the block. Returns the
    /// block's bytes and each extrinsic's `apply_extrinsic` result.
    fn author(&self, extrinsics: &[Vec<u8>]) -> (Vec<u8>, Vec<Result<Vec<u8>, String>>) {
        let mut state = self.state();
        self.call(&mut state, "Core_initialize_block", &self.header().encode())
            .unwrap();
        let timestamp = Self::timestamp().encode();
        let out = self
            .call(&mut state, "BlockBuilder_apply_extrinsic", &timestamp)
            .unwrap();
        assert!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap().is_ok());
        let mut included = vec![timestamp];
        let mut results = Vec::new();
        for extrinsic in extrinsics {
            // As sc-block-builder does (`execute_in_transaction`): apply in a
            // transaction, keep it only on `Ok(Ok(_))`, and otherwise roll
            // back, so a failed apply leaves nothing in the sealed state.
            let depth = state.overlayed_changes().transaction_depth();
            state.execute_with(sp_io::storage::start_transaction);
            let result = self.call(&mut state, "BlockBuilder_apply_extrinsic", extrinsic);
            let applied = result.as_ref().is_ok_and(|out| {
                ApplyExtrinsicResult::decode(&mut &out[..]).is_ok_and(|applied| applied.is_ok())
            });
            // A trapped runtime can leave its own transactions open; the
            // client's `exit_runtime` rolls those back.
            while state.overlayed_changes().transaction_depth() > depth + 1 {
                state.execute_with(sp_io::storage::rollback_transaction);
            }
            if applied {
                state.execute_with(sp_io::storage::commit_transaction);
            } else {
                state.execute_with(sp_io::storage::rollback_transaction);
            }
            assert_eq!(state.overlayed_changes().transaction_depth(), depth);
            if applied {
                included.push(extrinsic.clone());
            }
            results.push(result);
        }
        let sealed = self
            .call(&mut state, "BlockBuilder_finalize_block", &[])
            .unwrap();
        let header = Header::decode(&mut &sealed[..]).unwrap();
        (block(&header, &included), results)
    }

    /// A peer imports the whole block in one runtime instance.
    fn import(&self, block: &[u8]) -> Result<Vec<u8>, String> {
        self.call(&mut self.state(), "Core_execute_block", block)
    }
}

/// A block's encoding from a header and already-encoded extrinsics.
fn block(header: &Header, extrinsics: &[Vec<u8>]) -> Vec<u8> {
    let mut bytes = header.encode();
    bytes.extend(Compact(extrinsics.len() as u32).encode());
    for extrinsic in extrinsics {
        bytes.extend_from_slice(extrinsic);
    }
    bytes
}

/// The runtime API `api` rejected its input at decode: the runtime's standard
/// rejection of undecodable input, a logged panic and then a trap.
fn bad_input(api: &str) -> String {
    format!("Bad input data provided to {api}: Codec error")
}

/// The runtime rejected its input at decode, with `expected` in its log, and
/// not on an allocation failure. The Wasm codec error carries no description;
/// `native_cause` shows which bound it was.
fn assert_decode_failure(error: &str, expected: &str, what: &str) {
    let log = error
        .split_once("runtime log: ")
        .map(|(_, log)| log)
        .unwrap_or("");
    println!("{what}: {log}");
    assert!(log.contains(expected), "{what}: {error}");
    for allocation in ["Allocator ran out of space", "allocation size is too large"] {
        assert!(!error.contains(allocation), "{what}: {error}");
    }
}

/// The same bytes decoded natively, where codec errors are described: the
/// proof's node list is over its bound.
fn native_cause<T: Decode>(bytes: &[u8]) -> String {
    let error = T::decode(&mut &bytes[..]).err().expect("does not decode");
    let cause = error.to_string();
    assert!(cause.contains("BoundedVec exceeds its limit"), "{cause}");
    assert!(cause.contains("trie_nodes"), "{cause}");
    cause
}

#[test]
#[cfg_attr(debug_assertions, ignore = "slow in debug: run with --release")]
fn oversized_equivocation_proof() {
    let node = Harness::new();

    // The control: an in-bound report, built by hand the same way, decodes.
    // The pool accepts it (a signed report pays its fees; the proof is checked
    // at dispatch), the author includes it, and a peer imports the block.
    let control = node.sign(&report(uniform(3)));
    assert!(
        UncheckedExtrinsic::decode(&mut &control[..]).is_ok(),
        "the hand-built control decodes"
    );
    assert!(
        node.validate(&control).unwrap().is_ok(),
        "pool accepts the control"
    );
    let (control_block, results) = node.author(&[control.clone()]);
    let out = results[0].as_ref().expect("the author applies the control");
    assert!(ApplyExtrinsicResult::decode(&mut &out[..]).unwrap().is_ok());
    node.import(&control_block)
        .expect("a peer imports the control block");

    // The author's `Ok(Err(_))` branch: the control twice. The second is stale
    // (its nonce is spent), so the author rolls it back and leaves it out. The
    // block is the control block byte for byte, so the rollback left no trace,
    // and it imports.
    let (twice, results) = node.author(&[control.clone(), control.clone()]);
    let second = results[1].as_ref().expect("the runtime answers");
    assert_eq!(
        ApplyExtrinsicResult::decode(&mut &second[..]).unwrap(),
        Err(TransactionValidityError::Invalid(InvalidTransaction::Stale))
    );
    assert_eq!(twice, control_block, "the stale apply left no trace");
    node.import(&twice)
        .expect("a peer imports the block without the stale copy");

    // 1. One entry over 458,752: the pool refuses it at decode. The author's
    //    `apply_extrinsic` rejects it at decode too, not on an allocation, and
    //    the author drops it and still seals a block that imports.
    let oversized = node.sign(&report(uniform(458_753)));
    native_cause::<UncheckedExtrinsic>(&oversized);
    let refused = node.validate(&oversized).unwrap_err();
    assert_decode_failure(
        &refused,
        &bad_input("validate_transaction"),
        "458,753 entries: pool",
    );
    let (block_without, results) = node.author(&[oversized.clone()]);
    assert_decode_failure(
        results[0].as_ref().unwrap_err(),
        &bad_input("apply_extrinsic"),
        "458,753 entries: author",
    );
    node.import(&block_without)
        .expect("the author's block, without the report, imports");

    // 2. 458,752 entries of mixed sizes: the author rejects it, and a block
    //    carrying it anyway fails at decode on import.
    let mixed = node.sign(&report(mixed()));
    native_cause::<UncheckedExtrinsic>(&mixed);
    assert_decode_failure(
        &node.validate(&mixed).unwrap_err(),
        &bad_input("validate_transaction"),
        "458,752 mixed: pool",
    );
    let (_, results) = node.author(&[mixed.clone()]);
    assert_decode_failure(
        results[0].as_ref().unwrap_err(),
        &bad_input("apply_extrinsic"),
        "458,752 mixed: author",
    );
    // The control block with the control report's bytes swapped for these.
    let header = Header::decode(&mut &control_block[..]).unwrap();
    let carrying = block(&header, &[Harness::timestamp().encode(), mixed]);
    println!("block cause: {}", native_cause::<Block>(&carrying));
    let failed = node.import(&carrying).unwrap_err();
    // `execute_block` takes a lazy block and decodes each extrinsic in turn:
    // the timestamp applies, then this one fails to decode
    // (`ExecutiveError::UnableToDecodeExtrinsic`).
    assert_decode_failure(
        &failed,
        "The extrinsic could not be decoded correctly",
        "458,752 mixed: peer import",
    );
}
