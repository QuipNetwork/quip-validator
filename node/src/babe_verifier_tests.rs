//! Hacken WP2 F-2026-20544 (decision 30 item 1, amended 2026-11-30: owner Q3 = (c)): the node's
//! BABE import verifier refuses forged hybrid blocks and accepts an honest one.
//!
//! The blocks go through the node's own import queue (`service::new_partial`: the
//! `BabeVerifier` the node service builds, then its `BabeBlockImport`), as a block from the
//! network would, on the Quip runtime after SDK repin B. Every case is a child of genesis. The
//! primary cases use a slot Alice (the dev chain's only authority) claims as primary, the
//! secondary-plain cases a slot she does not (decision 30, addition for auditor N1). Each
//! rejected case changes one thing in the honest block of its kind.

use crate::{revert_tests::node_run, service};
use futures::{channel::mpsc, StreamExt};
use quip_protocol_runtime::opaque::Block;
use sc_consensus::import_queue::{
    BlockImportError, BlockImportStatus, ImportQueue, IncomingBlock, Link,
};
use sc_consensus_babe::{authorship, Epoch};
use sp_blockchain::HeaderBackend;
use sp_consensus::{BlockOrigin, Environment, ProposeArgs, Proposer};
use sp_consensus_babe::{
    digests::{CompatibleDigestItem, PreDigest, PrimaryPreDigest},
    AuthorityPair, AuthoritySignature, Slot,
};
use sp_core::crypto::{Pair as _, VrfSecret, Wraps};
use sp_inherents::InherentDataProvider;
use sp_keystore::Keystore;
use sp_runtime::{
    codec::{Decode, Encode},
    traits::{Block as _, Header as _, NumberFor},
    Digest, DigestItem,
};
use std::time::Duration;

type Hash = <Block as sp_runtime::traits::Block>::Hash;
type Header = <Block as sp_runtime::traits::Block>::Header;
type Extrinsic = <Block as sp_runtime::traits::Block>::Extrinsic;
type ImportResults = Vec<(
    Result<BlockImportStatus<NumberFor<Block>>, BlockImportError>,
    Hash,
)>;

/// Forwards the import queue's results to the test.
struct Results(mpsc::UnboundedSender<ImportResults>);

impl Link<Block> for Results {
    fn blocks_processed(&self, _imported: usize, _count: usize, results: ImportResults) {
        let _ = self.0.unbounded_send(results);
    }
}

/// A block body for `slot` on `parent`, with `pre_digest`, from the node's proposer.
async fn unsealed(
    node: &service::Service,
    parent: Hash,
    slot: Slot,
    pre_digest: PreDigest,
) -> (Header, Vec<Extrinsic>) {
    let parent_header = node.client.header(parent).unwrap().unwrap();
    let mut factory = sc_basic_authorship::ProposerFactory::new(
        node.task_manager.spawn_handle(),
        node.client.clone(),
        node.transaction_pool.clone(),
        None,
        None,
    );
    let proposer = factory.init(&parent_header).await.unwrap();
    let (_, _, babe_link, _, _) = &node.other;
    let timestamp = u64::from(slot) * babe_link.config().slot_duration().as_millis();
    let inherent_data = (
        sp_timestamp::InherentDataProvider::new(timestamp.into()),
        sp_consensus_babe::inherents::InherentDataProvider::new(slot),
    )
        .create_inherent_data()
        .await
        .unwrap();
    let proposal = proposer
        .propose(ProposeArgs {
            inherent_data,
            inherent_digests: Digest {
                logs: vec![DigestItem::babe_pre_digest(pre_digest)],
            },
            max_duration: Duration::from_secs(30),
            ..Default::default()
        })
        .await
        .unwrap();
    proposal.block.deconstruct()
}

/// Appends a BABE seal made of `signature` and returns the block for the import queue.
fn incoming(
    mut header: Header,
    body: Vec<Extrinsic>,
    signature: AuthoritySignature,
) -> IncomingBlock<Block> {
    header.digest_mut().push(DigestItem::babe_seal(signature));
    IncomingBlock {
        hash: header.hash(),
        header: Some(header),
        body: Some(body),
        indexed_body: None,
        justifications: None,
        origin: None,
        allow_missing_state: false,
        skip_execution: false,
        import_existing: false,
        state: None,
    }
}

/// Flips one bit of the signature's SCALE encoding at `index`.
fn corrupt(signature: &AuthoritySignature, index: usize) -> AuthoritySignature {
    let mut bytes = signature.encode();
    bytes[index] ^= 0x01;
    AuthoritySignature::decode(&mut &bytes[..]).unwrap()
}

#[test]
fn babe_verifier_rejects_forged_hybrid_blocks_and_accepts_an_honest_one() {
    let dir = tempfile::tempdir().unwrap();
    node_run(dir.path(), |node| async move {
        let alice = AuthorityPair::from_string("//Alice", None).unwrap();
        node.keystore_container
            .keystore()
            .insert(
                sp_consensus_babe::KEY_TYPE,
                "//Alice",
                sp_core::crypto::ByteArray::as_slice(&alice.public()),
            )
            .unwrap();
        let genesis = node.client.info().genesis_hash;
        let (_, _, babe_link, _, _) = &node.other;

        // A slot in the past (the inherent check accepts its timestamp) that Alice claims as
        // primary: the VRF output is below the threshold (c = 1/4, one authority).
        let now_slot = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
            / babe_link.config().slot_duration().as_millis();
        let keystore = node.keystore_container.keystore();
        let claim_at = |slot: Slot| {
            let epoch = babe_link
                .epoch_changes()
                .shared_data()
                .epoch_data_for_child_of(
                    sc_consensus_epochs::descendent_query(&*node.client),
                    &genesis,
                    0,
                    slot,
                    |slot| Epoch::genesis(babe_link.config(), slot),
                )
                .unwrap()
                .unwrap();
            let (pre_digest, _) = authorship::claim_slot(slot, &epoch, &keystore)
                .expect("the only authority claims every slot (primary or secondary-plain)");
            (slot, epoch, pre_digest)
        };
        let slots = (0..1_000u64).map(|offset| Slot::from(now_slot - 1_000 + offset));
        let (slot, epoch, honest_pre_digest) = slots
            .clone()
            .map(claim_at)
            .find(|(_, _, pre_digest)| matches!(pre_digest, PreDigest::Primary(_)))
            .expect("Alice claims a primary slot within 1000 slots");
        let (secondary_slot, _, secondary_pre_digest) = slots
            .map(claim_at)
            .find(|(_, _, pre_digest)| matches!(pre_digest, PreDigest::SecondaryPlain(_)))
            .expect("Alice has a secondary-plain slot within 1000 slots");
        let PreDigest::Primary(honest_primary) = honest_pre_digest.clone() else {
            unreachable!()
        };
        let seal_of =
            |header: &Header| alice.sign(&sp_consensus_babe::seal_payload(header.hash().as_ref()));

        let (header, body) = unsealed(&node, genesis, slot, honest_pre_digest.clone()).await;
        let honest_seal = seal_of(&header);

        // Rejected: one change each.
        // (case, expected `VerificationFailed` message, block)
        let mut cases: Vec<(&str, &str, IncomingBlock<Block>)> = vec![];
        // 1. A seal over the bare pre-hash, without `seal_payload` (#5 part 2).
        cases.push((
            "seal over the bare pre-hash",
            "Bad signature",
            incoming(
                header.clone(),
                body.clone(),
                alice.sign(header.hash().as_ref()),
            ),
        ));
        // 2. The seal's classical (sr25519) half is invalid: its first byte is flipped.
        cases.push((
            "seal with an invalid classical half",
            "Bad signature",
            incoming(header.clone(), body.clone(), corrupt(&honest_seal, 0)),
        ));
        // 3. The seal's PQ (FN-DSA-512) half is invalid: a byte past the classical half.
        cases.push((
            "seal with an invalid PQ half",
            "Bad signature",
            incoming(header.clone(), body.clone(), corrupt(&honest_seal, 200)),
        ));
        // 4. A primary pre-digest whose VRF proof is for the next slot.
        {
            let transcript = sp_consensus_babe::make_vrf_transcript(
                &epoch.randomness,
                slot + 1,
                epoch.epoch_index,
            );
            let pre_digest = PreDigest::Primary(PrimaryPreDigest {
                vrf_signature: alice.as_ref().vrf_sign(&transcript.into()),
                ..honest_primary.clone()
            });
            let (header, body) = unsealed(&node, genesis, slot, pre_digest).await;
            let seal = seal_of(&header);
            cases.push((
                "VRF proof for another slot",
                "VRF verification failed",
                incoming(header, body, seal),
            ));
        }
        // 5. The primary proof's PQ binding is altered (#25 item 2); the sr25519 part, and so
        //    the VRF output, is unchanged.
        {
            let mut vrf_signature = honest_primary.vrf_signature.clone();
            vrf_signature.pq_signature[2] ^= 0x01;
            let pre_digest = PreDigest::Primary(PrimaryPreDigest {
                vrf_signature,
                ..honest_primary.clone()
            });
            let (header, body) = unsealed(&node, genesis, slot, pre_digest).await;
            let seal = seal_of(&header);
            cases.push((
                "altered PQ binding",
                "VRF verification failed",
                incoming(header, body, seal),
            ));
        }

        // 6. A secondary-plain block sealed over the bare pre-hash (auditor N1: the secondary
        //    path checks its seal separately from the primary path).
        let (secondary_header, secondary_body) =
            unsealed(&node, genesis, secondary_slot, secondary_pre_digest).await;
        let secondary_seal = seal_of(&secondary_header);
        cases.push((
            "secondary-plain seal over the bare pre-hash",
            "Bad signature",
            incoming(
                secondary_header.clone(),
                secondary_body.clone(),
                alice.sign(secondary_header.hash().as_ref()),
            ),
        ));

        // The seal layout cases 2 and 3 rely on, from the encoding: `classical (64 bytes) ‖ delta
        // (1) ‖ FN-DSA-512 signature`, zero-padded to the fixed size. The delta byte encodes the PQ
        // signature's length, so `real_len - bytes[64]` is one constant over every seal; and
        // byte 200 lies before `real_len`, inside the PQ signature (byte 0 is classical).
        {
            let seals = [
                honest_seal.clone(),
                secondary_seal.clone(),
                alice.sign(b"one"),
                alice.sign(b"two"),
                alice.sign(&[7u8; 500]),
            ];
            let offsets: std::collections::BTreeSet<usize> = seals
                .iter()
                .map(|seal| {
                    let real_len = seal.as_inner_ref().to_suite_signature().unwrap().real_len();
                    assert!(200 < real_len, "byte 200 must be inside the signature");
                    real_len - usize::from(seal.encode()[64])
                })
                .collect();
            assert_eq!(
                offsets.len(),
                1,
                "the PQ length byte is at offset 64: {offsets:?}"
            );
            assert!(*offsets.iter().next().unwrap() > 65);
        }

        // The import queue, run as the node runs it.
        let queue = node.import_queue;
        let mut service = queue.service();
        let (tx, mut rx) = mpsc::unbounded();
        tokio::spawn(async move { queue.run(&Results(tx)).await });
        let mut import = |block: IncomingBlock<Block>| {
            service.import_blocks(BlockOrigin::NetworkBroadcast, vec![block]);
        };

        for (case, expected, block) in cases {
            let hash = block.hash;
            import(block);
            let results = rx.next().await.expect("the import queue answers");
            assert_eq!(results.len(), 1, "{case}");
            assert_eq!(results[0].1, hash, "{case}");
            match &results[0].0 {
                Err(BlockImportError::VerificationFailed(_, message)) => {
                    assert!(message.contains(expected), "{case}: {message}")
                }
                other => panic!("{case}: not rejected by the verifier: {other:?}"),
            }
            assert_eq!(node.client.info().best_number, 0, "{case}");
        }

        // Accepted: the honest hybrid primary block.
        let block = incoming(header, body, honest_seal);
        let hash = block.hash;
        import(block);
        let results = rx.next().await.expect("the import queue answers");
        assert_eq!(results.len(), 1, "honest primary block");
        assert_eq!(results[0].1, hash, "honest primary block");
        assert!(
            matches!(
                results[0].0,
                Ok(BlockImportStatus::ImportedUnknown(1, _, _))
            ),
            "honest primary block: {:?}",
            results[0].0
        );
        assert_eq!(node.client.info().best_hash, hash);

        // Accepted: the honest secondary-plain block, a sibling at height 1 (it need not become
        // best: a primary block weighs more).
        let block = incoming(secondary_header, secondary_body, secondary_seal);
        let hash = block.hash;
        import(block);
        let results = rx.next().await.expect("the import queue answers");
        assert_eq!(results.len(), 1, "honest secondary-plain block");
        assert_eq!(results[0].1, hash, "honest secondary-plain block");
        assert!(
            matches!(
                results[0].0,
                Ok(BlockImportStatus::ImportedUnknown(1, _, _))
            ),
            "honest secondary-plain block: {:?}",
            results[0].0
        );
    });
}
