# Family activation gate

Runtime 120 lists every canonical family in the family allowlist,
`Config::PowFamilies`, in both runtime crates. Root can register a topology
for any of the eight families. A registered family topology becomes mineable
only after the Root sequence in step 5 of the activation steps.

This page records what the gate is, the steps that make a family topology
mineable, the verifier costs that were measured, and how old and new software
behave across the boundary.

## Status

| Horizon | Item | Confidence |
|---------|------|------------|
| Now | The allowlist holds all eight families on `quip` and `quip-testnet`. | Committed |
| Now | The runtime charges family proofs by weight class, with reference-machine measurements. | Committed |
| Now | Every class fits the normal-class per-extrinsic limit. The square class carries a smaller margin to fit. | Committed |
| Now | Family proofs use the compact witness codecs from solver-core v0.0.14. | Implemented, awaiting activation |
| Next | A nonce sweep on the reference machine narrows the variance margin. | Directional |
| Next | Run `benchmark-weights` on the reference machine with compact witnesses. | Required before activation |
| Later | A side-aware weight for the square-lattice families. | Exploratory, not committed |

## What the gate controls

A family topology is a registered topology that carries a family descriptor.
The descriptor holds the family id and revision together with the canonical
parameter bytes. The chain draws
the Ising coefficients of each round through the canonical generator of that
family instead of through the allowed value sets. The descriptor is part of
the topology hash, so a proof names the challenge and nothing in a proof can
select or change a descriptor.

`register_topology` admits a descriptor through four checks, in this order:

1. The contract is on `Config::PowFamilies`. An absent contract fails with
   `FamilyRejected` before any parameter is parsed.
2. The parameters parse against the contract schema and are within its
   bounds. The parameter bytes are capped at 4,096 bytes.
3. The family topology check accepts the registered graph, and the instance
   sizes stay within `MaxNodes` and `MaxEdges`. Every instance that a nonce
   can produce is bounded by this step, so the verifier never regenerates
   beyond the configured limits.
4. The compact witness bound fits `BoundedVec<u8, MaxNodes>`.
   The bound is `ceil((N + 1) / 8)` bytes for the admitted maximum instance size.
   It covers soft fallback mode and conservatively bounds hard-family witnesses.

The allowlist decides which families Root can register. The mineable
whitelist decides which registered topology miners can mine. The benchmark
build and the release build use the same list.

## Activation steps

Promotion is a reviewed decision. Complete the steps in order and record the
decision with a link to the review.

1. **Accepted science.** The family revision has registry status `accepted`
   in solver-core, its golden vectors are vendored under
   `crates/quantum-validation/tests/fixtures/solver-core`, and the parity
   tests pass on the pinned generator revision.
2. **Measured verifier limits.** The family maps to a weight class in
   `FamilyWeightClass`, and the `benchmark-weights` job has run on the
   reference machine with that class fixture. A family outside the three
   classes needs a class and a fixture first. The charge must stay under the
   normal-class per-extrinsic limit of about 1.30 seconds. Record how many
   proofs fit in a block.
3. **Matching consumer releases.** Miners and coordinators that serve the
   family read runtime API version 3 and handle the `family` field of
   the mining snapshot. They encode family solutions with the matching compact codec.
   Pool judges and archive readers must decode that format.
   See the compatibility matrix below.
4. **Allowlist.** The contract is in `QuantumPowFamilies` in both runtime
   crates. Runtime 120 lists all eight families. A new family or revision
   needs a runtime upgrade that lists it in both trees. Bump `spec_version`
   only if the running specification has shipped.
5. **Root sequence.** Each call checks the one before it.

   | Step | Call | Check |
   |------|------|-------|
   | 1 | `register_topology` with the descriptor | admission, hash under the family domain tag |
   | 2 | `set_difficulty` | topology registered |
   | 3 | `set_topology_energy_band` | topology registered and is a family topology |
   | 4 | `add_mineable_topology` | band present, at most one topology besides the default |
   | 5 | `set_default_topology` | topology mineable |
   | 6 | `remove_mineable_topology` on the old topology | old topology is no longer the default |

6. **Explicit decision.** The activation is recorded as a decision with the
   measured limits, the consumer releases, and the block in which the
   switch is planned. Live activation and weight publication stay with the
   release process.

A rollback runs step 5 in reverse. Add the old topology back to the whitelist
and repoint the default to it. Then remove the family topology. History does
not move. Each qblock keeps the
topology hash and the difficulty of its own round, and the nonce of an
old block re-derives from the stored proof hash. The test
`switching_the_mineable_topology_from_legacy_to_family_keeps_history` covers
that sequence.

## Families not to activate

Do not take these three families through the activation steps. A CPU
computes the exact optimum of every instance, so mining one would be a
classical race to a known answer, and no energy band can set a difficulty.

| Family | Why the optimum is classical |
|--------|------------------------------|
| polariton-static | One max flow on the public instance data gives a feasible state, and every feasible state has energy 0, the minimum. |
| flow-static | A min-cost flow solver returns the exact optimum. |
| defects-static | The side is at most 3, so an instance has 24 spins and exhaustive search finds the minimum. |

The runtime allowlist, `QuantumPowFamilies`, admits all three, so Root can
register a topology for each. Nothing in the code stops the Root sequence in
step 5. The activation steps are the only guard: step 1 requires registry
status `accepted`, and the Root holders must not run step 5 for these
families.

This is an accepted risk (owner, 2026-12-26): the families stay on the
allowlist and the safeguard is governance. The evidence is the family review
in `../audit-evidence/2026-12-25-validator-reconcile/claude_reviewer/family-r8/`,
a path from the repository root into the cross-repository workspace (finding
FR-G1).

## Compact witnesses and archived winners

`QuantumProof::solutions` contains compact family witnesses in the
`submit_proof` extrinsic body. Archive nodes keep those bodies.
The runtime stores the winning summary in `QBlocks`, without storing solutions.

The topology descriptor fixes the codec by `(family_id, revision)`.
Witness bytes carry no codec tag.
Hard-family codecs accept only feasible witnesses.
Soft-family codecs use structured mode or a canonical raw fallback.
Each spin vector has exactly one encoding.
Extra bytes, nonzero padding, invalid symbols, and alternate encodings fail with
`FamilyCodecInvalid`.

The verifier regenerates one instance and prepares one codec per proof.
It decodes each witness, checks feasibility and energy, then scores the decoded spins.
Allowed-value topologies still use `unpack_solution`.
Family topologies have no one-bit compatibility decoder.

To recover a winning solution:

1. Read the `QBlock` for the winning substrate block.
   Use `submitted_at` to fetch the archive block body and its historical metadata.
2. Decode successful `QuantumPow.submit_proof` calls.
   Match the signer to `miner`, and match `salt` and `topology_hash`.
   Inspect nested calls when a wrapper dispatched the proof.
3. Read the topology from `RegisteredTopologies[qblock.topology_hash]`.
   Keep its family descriptor, node order, and edge order.
   Historical state at the submission block supplies this context if needed.
4. Get `nonce` from `QuantumPowApi::winning_solution(submitted_at)`.
   Or call `derive_nonce(last_proof_block_hash, miner_hash, salt)`.
   Here `miner_hash = blake2_256(SCALE(miner))`.
   Use the proof hash stored in the `QBlock`, not a current block-hash lookup.
5. Admit the descriptor and topology with `FamilyChallenge::admit`.
   Call `decode_witnesses(nonce.to_big_endian(), solutions)`.
   Pass an iterator of compact byte slices.
   The helper regenerates the instance and returns instance-order spins and milli-energies.
6. Check that the minimum returned energy equals `qblock.energy_milli`.
   If two or more successful calls match, select the first call with that energy.
   The pallet replaces a winner only for a strictly lower energy.

For repeated decoding of an already regenerated instance, call
`FamilyChallenge::prepare_witness_codec` once and reuse its `decode` method.
Call `verify_witness` for each decoded vector.
The codec exposes `spin_count` and `max_encoded_len`.
Off-chain readers need the same generator revision and historical descriptor context.

Family topologies are not mineable before step 5. This replaced the old
family witness format without migration; the reconciled line launches as
spec 122 from fresh genesis.

## Measured verifier limits

The measurements below predate compact witness decoding.
Codec preparation and decoding need new reference-machine measurements.
Run `benchmark-weights` before activation and recheck the per-extrinsic limit.
This change leaves weight numbers unchanged.

The runtime bounds are 5,000 nodes and 50,000 edges. Every canonical family
builds on the Zephyr lattice `z(m, t)`, so the largest admitted instance is a
full lattice. The measurement ran the validation crate natively in release
mode on a developer machine on 2026-11-11. Native numbers show the shape of
the cost. The reference machine measures the Wasm numbers that become
weights.

### Cost per proof

The verifier runs admission and regeneration once per proof and the witness
check once per witness. Generation sets the cost. A witness costs about one
hundredth of it.

| Family | Fixture | Base nodes / edges | Instance nodes / edges | Admission | Regeneration |
|--------|---------|-------------------:|-----------------------:|----------:|-------------:|
| ice-glass | z(10,5) | 4,200 / 47,770 | 4,200 / 47,770 | 15 ms | 18 ms |
| ice-fields | z(10,5) | 4,200 / 47,770 | 4,200 / 47,770 | 16 ms | 18 ms |
| charged-ice | z(10,5) | 4,200 / 47,770 | 4,200 / 47,770 | 15 ms | 17 ms |
| twisted-ice-dimer | z(10,5) | 4,200 / 47,770 | 4,200 / 47,770 | 16 ms | 17 ms |
| two-commodity-routing, divisor 16 | z(10,5) | 4,200 / 47,770 | 2,040 / 5,224 | 35 ms | 35 ms |
| two-commodity-routing, divisor 4 | z(10,5) | 4,200 / 47,770 | no instance | 35 ms | 28 ms per skipped nonce |
| polariton-static, L=20, 81 pairs | z(12,4) | 4,800 / 45,864 | 840 / 2,166 | 6 ms | 9 ms, or 55 ms when skipped |
| polariton-static, L=40, 361 pairs | z(24,1) | 4,704 / 18,330 | 3,280 / 9,126 | 7 ms | 0.5 s to 1.3 s, every nonce skipped |
| polariton-static, L=40, 1 pair | z(24,1) | 4,704 / 18,330 | 3,280 / 9,126 | 7 ms | 0.11 s to 0.25 s |
| flow-static, L=40 | z(24,1) | 4,704 / 18,330 | 3,280 / 9,598 | 6 ms | 82 ms |
| defects-static, L=3 | z(24,1) | 4,704 / 18,330 | 24 / 52 | 14 ms | 7 ms |

Three facts follow from the table.

- The ice families cost the same within 10%. Their cost grows with
  the edge count, so the lattice with the most edges under the bounds is the
  worst case.
- Routing costs twice an ice family at the same lattice, although its
  instance is smaller. The terminal checks run a maximum flow per pair.
- Polariton costs up to twenty times an ice family. Each nonce draws charge
  labels up to four times and runs a maximum flow per draw. With many pairs
  every draw fails. The nonce is then skipped after the verifier has paid the
  full cost. Flow has no draw loop and stays near 0.1 s at the largest side.

### Cost per witness

| Instance nodes / edges | Feasibility and energy | Energy alone |
|-----------------------:|-----------------------:|-------------:|
| 4,200 / 47,770 (ice) | 0.07 ms | 0.07 ms |
| 2,040 / 5,224 (routing) | 0.013 ms | 0.009 ms |
| 3,280 / 9,126 (polariton) | 0.8 ms | 0.014 ms |

### Variance across nonces

A FRAME benchmark fixes one salt. The regeneration cost of a nonce varies
with the instance it draws. Across 24 nonces, under concurrent load:

| Fixture | Mean | Slowest | Slowest over mean |
|---------|-----:|--------:|------------------:|
| ice-fields, z(10,5) | 36 ms | 54 ms | 1.5 |
| routing, divisor 16, z(10,5) | 137 ms | 288 ms | 2.1 |
| polariton, L=24, 121 pairs, z(24,1), skipped nonces | 121 ms | 179 ms | 1.5 |

The weight wrapper scales the ice and routing weights by a margin of 150% to
cover nonces the benchmark did not draw. The square class carries 40%,
because 150% would put its charge over the per-extrinsic limit. The square
benchmark already measures the costliest path, a skipped nonce.

If the setup finds no skipped nonce, it uses a zero-charge descriptor on the same graph.
That fallback encodes a feasible compact witness.
The constants and their calibration notes live in `pallets/quantum-pow/src/weights.rs`.

### Weight model

The pre-dispatch weight of `submit_proof` on a family topology depends on
the family id and the witness count. It does not read the instance, because
admission bounds every instance by `MaxNodes` and `MaxEdges` and each class
is benchmarked at the largest lattice those bounds admit.

| Class | Families | Benchmark | Fixture |
|-------|----------|-----------|---------|
| Ice | ice-glass, twisted-ice-dimer, charged-ice, ice-fields | `submit_family_proof_ice(s)` | ice-glass on the lattice with the most edges |
| Routing | two-commodity-routing | `submit_family_proof_routing(s)` | divisor 16 on the lattice with the most edges and `t >= 3` |
| Square | polariton-static, flow-static, defects-static | `submit_family_proof_square()` | polariton with the largest side and the most pairs that admit, on a skipped nonce |
| Unknown | any other id | maximum of the three | |

`register_topology` with a descriptor adds `register_family_topology`, the
admission cost of the routing fixture, to the legacy registration weight.

The values in `benchmark_weights.rs` come from the `benchmark-weights` job on
the reference machine. The margin applies to the whole weight. The charges
with the margin applied are in this table.

| Class | Measured weight | Margin | Charge with margin |
|-------|-----------------|-------:|--------------------|
| Ice | 61.5 ms + 0.19 ms per solution | 150% | 0.16 to 0.17 seconds |
| Routing | 119 ms + 0.07 ms per solution | 150% | about 0.30 seconds |
| Square | 902 ms | 40% | about 1.26 seconds |

The normal-class block budget is 1.5 seconds. One extrinsic can use about
1.30 seconds of it, after the on-initialize reserve and the extrinsic base
weight. The budget holds about eight ice proofs, four routing proofs, or one
square proof. The runtime test
`every_allowed_family_proof_fits_the_normal_extrinsic_limit` fails if an
allowed family charges more than the per-extrinsic limit.
A square-lattice family with a small side pays the large-side weight until a
side-aware weight exists. A square nonce that costs more than 1.4 times the
benchmark runs over its charge. The native spread was 1.5 times the mean.

### Rejection order

A rejected proof on a cheap path never pays for an instance. The verifier first
checks the miner registration and the proof limit of the block. It then
requires at least one solution, a registered and mineable topology, the
minimum graph size, and the expected nonce. Only then does it admit the
descriptor and regenerate. A nonce the
family skips, a witness of the wrong length, and an infeasible witness are
rejected after regeneration and pay the full generation cost, which the
weight already charges.

## Compatibility matrix

"Old" software predates this change. It speaks runtime API version 2, where
the mining snapshot and the topology record have no `family` field, and it
sends `register_topology` with six arguments. "New" software is this change.

| Peer | Against a legacy topology | Against a family topology |
|------|---------------------------|---------------------------|
| Old miner, new chain | Mines as before. | Not supported. The miner draws `h` and `J` from the value sets, and sends the wrong witness format. Family mining requires a matching consumer release. |
| New miner, old chain | Mines as before. The snapshot has no `family` field and the miner treats the topology as legacy. | Does not arise. An old chain has no family topologies. |
| Old coordinator, new chain | Reads the snapshot and topology record as before. | Not supported. The coordinator cannot see the descriptor and hands miners a legacy challenge. |
| New coordinator, old chain | Reads the snapshot and topology record. | Does not arise. |
| Old root tooling, new chain | `register_topology` must send the seventh argument, `None`. A six-argument call fails to decode. | Cannot register a family topology. |

Old peers are not supported on a family topology. A family activation
requires the consumer releases in step 3 of the activation steps, and the
miner registry should refuse to route a family challenge to a miner that
reports an API version below 3.

## Verification

The commands below ran on the branch on 2026-11-11.

```text
cargo test -p pallet-quantum-pow family_
cargo test -p pallet-quantum-pow --features runtime-benchmarks
cargo test -p quantum-validation
vale docs/family-activation.md
```

The benchmark preflight job runs every benchmark, including the four family
benchmarks, against the production runtime constants. The Wasm runtime
build and the node crate are covered by CI only on this branch.
