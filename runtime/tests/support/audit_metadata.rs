//! The audit's reviewed metadata changes, as absolute assertions on the
//! current metadata and default genesis (architect Q1 (b+)).
//!
//! The audit line checked these as deltas against a pre-vesting capture; the
//! reconciled line anchors metadata byte for byte instead (`metadata_anchor`).
//! This file keeps, as named assertions, the decided values and the surface
//! listed below, so a re-anchor cannot silently move them. It is not every
//! value the delta checker held: docs, argument types other than the
//! key-owner proof, and the weight-derived constants are pinned only by the
//! anchor.
use serde_json::Value;

fn pallet<'a>(metadata: &'a Value, name: &str) -> &'a Value {
    metadata["pallets"]
        .as_array()
        .and_then(|pallets| pallets.iter().find(|p| p["name"] == name))
        .unwrap_or_else(|| panic!("missing pallet {name}"))
}

fn constant<'a>(metadata: &'a Value, pallet_name: &str, name: &str) -> &'a Value {
    pallet(metadata, pallet_name)["constants"]
        .as_array()
        .and_then(|constants| constants.iter().find(|c| c["name"] == name))
        .unwrap_or_else(|| panic!("missing constant {pallet_name}.{name}"))
}

fn storage_entry<'a>(metadata: &'a Value, pallet_name: &str, name: &str) -> &'a Value {
    pallet(metadata, pallet_name)["storage"]["entries"]
        .as_array()
        .and_then(|entries| entries.iter().find(|e| e["name"] == name))
        .unwrap_or_else(|| panic!("missing storage {pallet_name}.{name}"))
}

fn bytes(value: &Value) -> Vec<u8> {
    value
        .as_array()
        .expect("a byte array")
        .iter()
        .map(|b| u8::try_from(b.as_u64().expect("a byte")).expect("a byte"))
        .collect()
}

/// The variants of a pallet's `error`, `calls` or `event` enum.
fn variants<'a>(metadata: &'a Value, pallet_name: &str, kind: &str) -> &'a [Value] {
    let id = pallet(metadata, pallet_name)[kind]["ty"]
        .as_u64()
        .unwrap_or_else(|| panic!("missing {pallet_name} {kind} type"));
    metadata["types"]["types"]
        .as_array()
        .and_then(|types| types.iter().find(|ty| ty["id"].as_u64() == Some(id)))
        .and_then(|ty| ty.pointer("/type/def/variant/variants"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_else(|| panic!("missing {pallet_name} {kind} variants"))
}

fn variant<'a>(metadata: &'a Value, pallet_name: &str, kind: &str, name: &str) -> &'a Value {
    variants(metadata, pallet_name, kind)
        .iter()
        .find(|v| v["name"] == name)
        .unwrap_or_else(|| panic!("missing {pallet_name} {kind} {name}"))
}

fn field_names(variant: &Value) -> Vec<&str> {
    variant["fields"]
        .as_array()
        .expect("fields")
        .iter()
        .map(|f| f["name"].as_str().unwrap_or(""))
        .collect()
}

/// The values the audit decided, each with its finding.
pub fn check_constant_values(metadata: &Value) {
    let pinned: [(&str, &str, &[u8], &str); 6] = [
        // `PerDispatchClass<u32>` Normal / Operational / Mandatory, then
        // `max_header_size: None`: 3.5 / 3.75 / 5 MiB.
        (
            "System",
            "BlockLength",
            &[0, 0, 56, 0, 0, 0, 60, 0, 0, 0, 80, 0, 0],
            "QUI-2548",
        ),
        (
            "Staking",
            "BondingDuration",
            &[30, 0, 0, 0],
            "bonding duration",
        ),
        (
            "Grandpa",
            "MaxSetIdSessionEntries",
            &[181, 0, 0, 0, 0, 0, 0, 0],
            "bonding duration",
        ),
        // 1 MiB, u64 little-endian.
        ("Xqvm", "MaxVmMemory", &[0, 0, 16, 0, 0, 0, 0, 0], "W1-002"),
        (
            "QuantumComputeMempool",
            "MinBlockWait",
            &[4, 0, 0, 0],
            "W3-001",
        ),
        (
            "QuantumComputeMempool",
            "MaxCommitmentCleanupPerBlock",
            &[0, 16, 0, 0],
            "W3-001",
        ),
    ];
    for (pallet_name, name, want, finding) in pinned {
        assert_eq!(
            bytes(&constant(metadata, pallet_name, name)["value"]),
            want,
            "{pallet_name}.{name} ({finding})"
        );
    }
    // W1-009: participation retention 5040 qblocks (u64) and at most 1000
    // participation entries pruned per block (u32).
    assert_eq!(
        bytes(&constant(metadata, "MinerRegistry", "ParticipationRetention")["value"]),
        [0xb0, 0x13, 0, 0, 0, 0, 0, 0],
        "MinerRegistry.ParticipationRetention (W1-009)"
    );
    assert_eq!(
        bytes(&constant(metadata, "MinerRegistry", "MaxParticipationPrunePerBlock")["value"]),
        [0xe8, 0x03, 0, 0],
        "MinerRegistry.MaxParticipationPrunePerBlock (W1-009)"
    );
    // W3-009: at most 400 proof submitters per block (u32 little-endian).
    assert_eq!(
        bytes(&constant(metadata, "QuantumPow", "MaxProofSubmittersPerBlock")["value"]),
        [0x90, 0x01, 0, 0],
        "QuantumPow.MaxProofSubmittersPerBlock (W3-009)"
    );
    assert_eq!(
        bytes(&storage_entry(metadata, "SlashPolicy", "BudgetWindow")["default"]),
        [30, 0, 0, 0],
        "SlashPolicy.BudgetWindow default (bonding duration)"
    );
    // QUIP-30: order retention is 28 x 6 epochs of the network's epoch length.
    let epoch = u64::from_le_bytes(
        bytes(&constant(metadata, "Babe", "EpochDuration")["value"])
            .try_into()
            .expect("u64"),
    );
    let retention = u32::from_le_bytes(
        bytes(&constant(metadata, "QuantumComputeMempool", "OrderRetentionBlocks")["value"])
            .try_into()
            .expect("u32"),
    );
    assert_eq!(
        u64::from(retention),
        28 * 6 * epoch,
        "OrderRetentionBlocks (QUIP-30)"
    );
    // W3-006: the order deposit rates are revive's stored-item rates, in type
    // and value.
    for (mempool, revive) in [
        ("OrderDepositPerItem", "DepositPerItem"),
        ("OrderDepositPerByte", "DepositPerByte"),
    ] {
        let ours = constant(metadata, "QuantumComputeMempool", mempool);
        let theirs = constant(metadata, "Revive", revive);
        assert_eq!(ours["ty"], theirs["ty"], "{mempool} type");
        assert_eq!(ours["value"], theirs["value"], "{mempool} value");
    }
}

/// The errors, calls, events and storage the audit added, with the call
/// arguments that clients sign.
pub fn check_surface(metadata: &Value) {
    let errors: [(&str, &[&str]); 5] = [
        (
            "QuantumComputeMempool",
            &[
                "BlockWaitTooShort",
                "DeadlineTooShort",
                "OrderSolverCapReached",
                "SolutionNotImproved",
                "DepositNotAvailable",
            ],
        ),
        (
            "QuantumComputeMempool",
            &["CommitmentNotFound", "RevealTooEarly", "CommitmentMismatch"],
        ),
        (
            "Staking",
            &["CommissionChangeDuringElection", "BondLockedForElection"],
        ),
        (
            "QuantumPow",
            &[
                "ProofAlreadySubmittedThisBlock",
                "ProofNotBetterThanBest",
                "ProofLimitReached",
            ],
        ),
        (
            "Xqvm",
            &[
                "VerifierAnalysisBudgetExceeded",
                "NonCanonicalProgram",
                "VerifierJumpAcrossLoopBoundary",
                "VmNonBinaryModel",
            ],
        ),
    ];
    for (pallet_name, names) in errors {
        for name in names {
            variant(metadata, pallet_name, "error", name);
        }
    }
    // W3-001: commit, then reveal, at the call indices clients sign.
    for (name, index) in [("commit_answer", 10), ("reveal_solution", 11)] {
        assert_eq!(
            variant(metadata, "QuantumComputeMempool", "calls", name)["index"],
            index,
            "{name} call index"
        );
    }
    assert_eq!(
        field_names(variant(
            metadata,
            "QuantumComputeMempool",
            "calls",
            "commit_answer"
        )),
        ["order_id", "commitment"]
    );
    assert_eq!(
        field_names(variant(
            metadata,
            "QuantumComputeMempool",
            "calls",
            "reveal_solution"
        )),
        ["order_id", "solutions", "payee", "salt"]
    );
    for name in [
        "AnswerCommitted",
        "OrderDepositReleased",
        "SolutionEvicted",
        "SolutionDisplaced",
    ] {
        variant(metadata, "QuantumComputeMempool", "event", name);
    }
    let storage: [(&str, &[&str]); 3] = [
        (
            "QuantumComputeMempool",
            &[
                "AnswerCommitments",
                "CommitmentCleanupQueue",
                "CommitmentCleanupCounter",
                "OrderAnswers",
                "OrderDeposit",
                "NextSubmissionSeq",
                "OrderRowOwners",
                "AnswerCleanupQueue",
                "AnswerCleanupCounter",
            ],
        ),
        ("QuantumPow", &["TopologySummary", "BlockSubmitters"]),
        ("MinerRegistry", &["PruneCursor"]),
    ];
    for (pallet_name, names) in storage {
        for name in names {
            storage_entry(metadata, pallet_name, name);
        }
    }
    // W1-009: the paged participants API is version 2.
    let api = metadata["apis"]
        .as_array()
        .and_then(|apis| apis.iter().find(|api| api["name"] == "MinerRegistryApi"))
        .expect("MinerRegistryApi");
    assert_eq!(api["version"], 2, "MinerRegistryApi version (W1-009)");
    // GregoAI 006 / F-2026-20514: both equivocation reports take the bounded
    // key-owner proof, not the unbounded sp_session::MembershipProof.
    for pallet_name in ["Babe", "Grandpa"] {
        for call in ["report_equivocation", "report_equivocation_unsigned"] {
            let field = variant(metadata, pallet_name, "calls", call)["fields"]
                .as_array()
                .expect("fields")
                .iter()
                .find(|f| f["name"] == "key_owner_proof")
                .unwrap_or_else(|| panic!("{pallet_name}.{call} key_owner_proof"));
            let path = metadata["types"]["types"]
                .as_array()
                .and_then(|types| {
                    types
                        .iter()
                        .find(|ty| ty["id"] == field["type"])
                        .map(|ty| ty["type"]["path"].clone())
                })
                .expect("key_owner_proof type");
            assert_eq!(
                path.as_array().and_then(|segments| segments.last()),
                Some(&serde_json::json!("BoundedMembershipProof")),
                "{pallet_name}.{call}: {path}"
            );
        }
    }
    // QUI-2811's self-vote check in the multi-block verifier.
    let feasibility = metadata["types"]["types"]
        .as_array()
        .expect("registry")
        .iter()
        .filter(|ty| {
            ty["type"]["path"]
                == serde_json::json!([
                    "pallet_election_provider_multi_block",
                    "verifier",
                    "FeasibilityError"
                ])
        })
        .collect::<Vec<_>>();
    assert_eq!(feasibility.len(), 1, "one FeasibilityError type");
    assert!(feasibility[0]
        .pointer("/type/def/variant/variants")
        .and_then(Value::as_array)
        .expect("variants")
        .iter()
        .any(|v| v["name"] == "SelfVoteMissing"));
}
