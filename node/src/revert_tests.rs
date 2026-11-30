//! Hacken WP2 F-2026-20546: `revert` across a BABE epoch boundary.
//!
//! Three node runs on one database, as an operator would do it: author blocks into the next
//! epoch; stop and run the node's `revert` command; restart, author a different chain over the
//! reverted boundary, re-import the reverted blocks and author past the old announcement.
//!
//! Without BABE's revert the epoch-changes tree keeps the reverted block's announcement, and
//! authoring on the new chain fails: the epoch lookup needs the reverted header (`UnknownBlock`).
//! Re-importing the *same* blocks alone would pass either way: `EpochChanges::import` accepts a
//! duplicate announcement (`sc-consensus-epochs`), so the test does both.

use crate::{cli::Cli, service};
use clap::Parser;
use quip_protocol_runtime::opaque::Block;
use sc_cli::SubstrateCli;
use sc_consensus::{BlockImport, BlockImportParams, ImportResult, StateAction, StorageChanges};
use sc_consensus_babe::{BabeIntermediate, INTERMEDIATE_KEY};
use sp_blockchain::HeaderBackend;
use sp_consensus::{BlockOrigin, Environment, ProposeArgs, Proposer};
use sp_consensus_babe::{
    digests::{CompatibleDigestItem, PreDigest, SecondaryPlainPreDigest},
    Slot,
};
use sp_inherents::InherentDataProvider;
use sp_runtime::{
    traits::{Block as _, Header as _},
    Digest, DigestItem,
};
use std::{future::Future, path::Path, time::Duration};

type Hash = <Block as sp_runtime::traits::Block>::Hash;

/// One node run: a fresh tokio runtime and `new_partial` on the dev chain at `base`; everything,
/// including the database, is closed when it returns.
fn node_run<R, Fut: Future<Output = R>>(
    base: &Path,
    run: impl FnOnce(service::Service) -> Fut,
) -> R {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let cli = Cli::try_parse_from([
        "quip-network-node",
        "--dev",
        "--base-path",
        base.to_str().unwrap(),
    ])
    .unwrap();
    let config = cli
        .create_configuration(&cli.run, runtime.handle().clone())
        .unwrap();
    let result = runtime.block_on(async { run(service::new_partial(&config).unwrap()).await });
    drop(config);
    drop(runtime);
    result
}

/// Authors a block on `parent` at `slot` with a secondary claim for the dev chain's only
/// authority (Alice), and imports it through the node's BABE block import.
async fn author(
    node: &service::Service,
    parent: Hash,
    slot: Slot,
) -> (Hash, Result<ImportResult, sp_consensus::Error>) {
    let client = &node.client;
    let (block_import, _, babe_link, _, _) = &node.other;
    let parent_header = client.header(parent).unwrap().unwrap();

    let mut factory = sc_basic_authorship::ProposerFactory::new(
        node.task_manager.spawn_handle(),
        client.clone(),
        node.transaction_pool.clone(),
        None,
        None,
    );
    let proposer = factory.init(&parent_header).await.unwrap();
    let timestamp = u64::from(slot) * babe_link.config().slot_duration().as_millis();
    let inherent_data = (
        sp_timestamp::InherentDataProvider::new(timestamp.into()),
        sp_consensus_babe::inherents::InherentDataProvider::new(slot),
    )
        .create_inherent_data()
        .await
        .unwrap();
    let pre_digest = PreDigest::SecondaryPlain(SecondaryPlainPreDigest {
        authority_index: 0,
        slot,
    });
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

    let epoch_descriptor = babe_link
        .epoch_changes()
        .shared_data()
        .epoch_descriptor_for_child_of(
            sc_consensus_epochs::descendent_query(&**client),
            &parent,
            *parent_header.number(),
            slot,
        )
        .unwrap()
        .unwrap();
    let (header, body) = proposal.block.deconstruct();
    let hash = header.hash();
    let mut import = BlockImportParams::new(BlockOrigin::Own, header);
    import.body = Some(body);
    import.state_action =
        StateAction::ApplyChanges(StorageChanges::Changes(proposal.storage_changes));
    import.insert_intermediate(
        INTERMEDIATE_KEY,
        BabeIntermediate::<Block> { epoch_descriptor },
    );
    (hash, block_import.import_block(import).await)
}

fn imported(result: Result<ImportResult, sp_consensus::Error>) {
    match result {
        Ok(ImportResult::Imported(_)) => {}
        other => panic!("block import failed: {other:?}"),
    }
}

#[test]
fn revert_across_an_epoch_boundary_allows_reimport_and_authoring() {
    let base = std::env::temp_dir().join(format!("quip-revert-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);

    // Run 1: blocks 1-2 in epoch 0, blocks 3-4 in epoch 1 (block 3 announces epoch 2). Slots
    // are in the past, so every timestamp passes the inherent check; the gaps cross epochs.
    let (hashes, genesis, epoch_length, genesis_slot) = node_run(&base, |node| async move {
        let (_, _, babe_link, _, _) = &node.other;
        let epoch_length = babe_link.config().epoch_length;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let genesis_slot =
            now / babe_link.config().slot_duration().as_millis() - 3 * epoch_length - 10;
        let genesis = node.client.info().genesis_hash;
        let mut hashes = vec![];
        let mut parent = genesis;
        for offset in [0, 1, epoch_length, epoch_length + 1] {
            let (hash, result) = author(&node, parent, Slot::from(genesis_slot + offset)).await;
            imported(result);
            hashes.push(hash);
            parent = hash;
        }
        assert_eq!(node.client.info().best_number, 4);
        (hashes, genesis, epoch_length, genesis_slot)
    });
    let slot = |offset: u64| Slot::from(genesis_slot + offset);

    // Run 2: the node's `revert 2` command (the same hook as `command.rs`) to block 2, before
    // the boundary.
    let reverted = hashes.clone();
    node_run(&base, |node| async move {
        let hashes = reverted;
        let cmd = sc_cli::RevertCmd::try_parse_from(["revert", "2"]).unwrap();
        cmd.run(
            node.client.clone(),
            node.backend.clone(),
            Some(Box::new(service::revert_consensus)),
        )
        .await
        .unwrap();
        assert_eq!(node.client.info().best_number, 2);
        assert_eq!(node.client.info().best_hash, hashes[1]);
        // BABE's fork-choice weights above the revert point are gone.
        assert!(sc_consensus_babe::block_weight(&*node.client, hashes[2])
            .unwrap()
            .is_none());
    });

    // Run 3: a different chain 3'-4' over the reverted boundary; then the same blocks 3 and 4
    // again, and a block in epoch 2, past the old announcement.
    node_run(&base, |node| async move {
        assert_eq!(node.client.info().genesis_hash, genesis);
        let mut parent = hashes[1];
        for offset in [epoch_length + 5, epoch_length + 6] {
            let (hash, result) = author(&node, parent, slot(offset)).await;
            assert!(!hashes.contains(&hash), "expected a new block");
            imported(result);
            parent = hash;
        }

        let mut parent = hashes[1];
        for (index, offset) in [(2, epoch_length), (3, epoch_length + 1)] {
            let (hash, result) = author(&node, parent, slot(offset)).await;
            assert_eq!(hash, hashes[index], "the re-authored block differs");
            imported(result);
            parent = hash;
        }
        let (_, result) = author(&node, parent, slot(2 * epoch_length)).await;
        imported(result);
        assert_eq!(node.client.info().best_number, 5);
    });

    let _ = std::fs::remove_dir_all(&base);
}
