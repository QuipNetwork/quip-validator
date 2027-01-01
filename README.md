# Quip Network node

Quip Network solochain node (`quip-network-node`).

## Chain specs

Omit `--chain` to join the live public Quip Testnet (EIP-155 `20033`).
`--chain=local` is a disposable Alice-and-Bob chain. It is not the public testnet.

| Flag | Preset | Network | EIP-155 |
|------|--------|---------|--------:|
| (omit `--chain`) | `quip-testnet` | live public testnet | 20033 |
| `--chain=quip-testnet` | `quip-testnet` | live public testnet | 20033 |
| `--dev` or `--chain=dev` | Development | Alice-only local | 1337 |
| `--chain=local` | Local Testnet | Alice and Bob local | 1337 |
| `--chain=local3` | Local Testnet (3 Validators) | Alice, Bob, and Charlie local | 1337 |

Aliases for the public testnet: `quip_testnet`, `testnet`. A path argument loads that JSON file and uses the chain ID in its genesis.

Runtime 117 was the H2/H4 chain-wipe relaunch (history): it started from fresh
genesis rather than upgrading the earlier H1/H3 network, with fresh chain
databases, re-inserted H4 BABE and H2 GRANDPA keys, and `transaction_version` 7.
This line's runtime is spec 122 / `transaction_version` 8, a relaunch in the
same sense: fresh genesis and databases, and transactions signed for 7 are
not valid.

This line is relaunch only. Its runtime starts from fresh genesis; it is never
enacted as an in-place upgrade of the live testnet's spec 120/121 runtime, and
no existing chain database may be pointed at it. The runtime-121 in-place
hotfix notes (`docs/runtime-120-compatibility.md`) are retired with that path.

XQVM program admission is open. Runtime 121 paused it in the base call
filter (`Xqvm.store_program` returned `system.CallFiltered`); runtime 122 lifts
the pause after the xqvm 0.7.1 bump, and `store_program` is decided by
pallet-xqvm's own checks: the structural gate (W1-011), the program size,
block and loop-depth bounds, and the deposit.

## Getting Started

Depending on your operating system and Rust version, there might be additional
packages required to compile this template. Check the
[Install](https://docs.substrate.io/install/) instructions for your platform for
the most common dependencies. Alternatively, you can use one of the [alternative
installation](#alternatives-installations) options.

Fetch solochain template code:

```sh
git clone https://github.com/paritytech/polkadot-sdk-solochain-template.git solochain-template

cd solochain-template
```

### Build

🔨 Use the following command to build the node without launching it:

```sh
cargo build --release
```

### Join the live public testnet

Omit `--chain` to select `quip-testnet` (EIP-155 `20033`).

```sh
# Live public testnet (EIP-155 20033). Default if you omit --chain.
./target/release/quip-network-node
```

### Embedded Docs

After you build the project, you can use the following command to explore its
parameters and subcommands:

```sh
./target/release/solochain-template-node -h
```

You can generate and view the [Rust
Docs](https://doc.rust-lang.org/cargo/commands/cargo-doc.html) for this template
with this command:

```sh
cargo +nightly doc --open
```

### Single-Node Development Chain

The following command starts a single-node development chain that does not
persist state. `--dev` is the Alice-only local preset (EIP-155 `1337`), not
the public testnet.

```sh
# Alice-only local chain (EIP-155 1337)
./target/release/solochain-template-node --dev
```

To purge the development chain's state, run the following command:

```sh
# Alice-only local chain (EIP-155 1337)
./target/release/solochain-template-node purge-chain --dev
```

To start the development chain with detailed logging, run the following command:

```sh
# Alice-only local chain (EIP-155 1337)
RUST_BACKTRACE=1 ./target/release/solochain-template-node -ldebug --dev
```

Development chains (`--dev` / `--chain=dev`):

- Maintain state in a `tmp` folder while the node is running.
- Use the **Alice** account as the sole validator authority.
- Use the **Alice** account as the default `sudo` account.
- Are preconfigured with a genesis state (`/node/src/chain_spec.rs`) that
  includes several pre-funded development accounts.
- Use EIP-155 chain ID `1337`.


To persist chain state between runs, specify a base path by running a command
similar to the following:

```sh
// Create a folder to use as the db base path
$ mkdir my-chain-state

// Alice-only local chain (EIP-155 1337)
$ ./target/release/solochain-template-node --dev --base-path ./my-chain-state/

// Check the folder structure created inside the base path after running the chain
$ ls ./my-chain-state
chains
$ ls ./my-chain-state/chains/
dev
$ ls ./my-chain-state/chains/dev
db keystore network
```

### Connect with Polkadot-JS Apps Front-End

After you start the node template locally, you can interact with it using the
hosted version of the [Polkadot/Substrate
Portal](https://polkadot.js.org/apps/#/explorer?rpc=ws://localhost:9944)
front-end by connecting to the local node endpoint. A hosted version is also
available on [IPFS](https://dotapps.io/). You can
also find the source code and instructions for hosting your own instance in the
[`polkadot-js/apps`](https://github.com/polkadot-js/apps) repository.

Quip uses hybrid BABE and GRANDPA consensus keys. Polkadot.js Apps does not
require custom types for Quip anymore.

### Multi-Node Local Testnet

A scripted three-validator local network is available two ways.
Both use `--chain=local3` (EIP-155 `1337`). This is not the public testnet.

- **Native build:** `scripts/start-local3.sh` builds the debug binary and starts
  three validators (Alice/Bob/Charlie) against the embedded `local3` chain spec.
- **Docker:** `docker compose up --build` starts the same three-validator
  topology in containers. See the [Docker](#docker) section below.

Both paths use the same hardcoded libp2p node-keys and bootnode peer ID, so
they're interchangeable for development.

For background on multi-node consensus, see [Simulate a
network](https://docs.substrate.io/tutorials/build-a-blockchain/simulate-network/).

## Template Structure

A Substrate project such as this consists of a number of components that are
spread across a few directories.

### Node

A blockchain node is an application that allows users to participate in a
blockchain network. Substrate-based blockchain nodes expose a number of
capabilities:

- Networking: Substrate nodes use the [`libp2p`](https://libp2p.io/) networking
  stack to allow the nodes in the network to communicate with one another.
- Consensus: Blockchains must have a way to come to
  [consensus](https://docs.substrate.io/fundamentals/consensus/) on the state of
  the network. Substrate makes it possible to supply custom consensus engines
  and also ships with several consensus mechanisms that have been built on top
  of [Web3 Foundation
  research](https://research.web3.foundation/Polkadot/protocols/NPoS).
- RPC Server: A remote procedure call (RPC) server is used to interact with
  Substrate nodes.

  The node does not serve the BABE RPC (`babe_epochAuthorship`, Hacken WP2
  F-2026-20585): with hybrid keys it re-derives the key for every slot of the
  epoch. Tools that call it get "method not found"; read the epoch's
  authorities from runtime storage (`Babe.Authorities`) instead.

There are several files in the `node` directory. Take special note of the
following:

- [`chain_spec.rs`](./node/src/chain_spec.rs): A [chain
  specification](https://docs.substrate.io/build/chain-spec/) is a source code
  file that defines a Substrate chain's initial (genesis) state. Chain
  specifications are useful for development and testing, and critical when
  architecting the launch of a production chain. Take note of the
  `development_config` and `testnet_genesis` functions. These functions are
  used to define the genesis state for the local development chain
  configuration. These functions identify some [well-known
  accounts](https://docs.substrate.io/reference/command-line-tools/subkey/) and
  use them to configure the blockchain's initial state.
- [`service.rs`](./node/src/service.rs): This file defines the node
  implementation. Take note of the libraries that this file imports and the
  names of the functions it invokes. In particular, there are references to
  consensus-related topics, such as the [block finalization and
  forks](https://docs.substrate.io/fundamentals/consensus/#finalization-and-forks)
  and other [consensus
  mechanisms](https://docs.substrate.io/fundamentals/consensus/#default-consensus-models)
  such as BABE for block authoring and GRANDPA for finality.


### Runtime

In Substrate, the terms "runtime" and "state transition function" are analogous.
Both terms refer to the core logic of the blockchain that is responsible for
validating blocks and executing the state changes they define. The Substrate
project in this repository uses
[FRAME](https://docs.substrate.io/learn/runtime-development/#frame) to construct
a blockchain runtime. FRAME allows runtime developers to declare domain-specific
logic in modules called "pallets". At the heart of FRAME is a helpful [macro
language](https://docs.substrate.io/reference/frame-macros/) that makes it easy
to create pallets and flexibly compose them to create blockchains that can
address [a variety of needs](https://substrate.io/ecosystem/projects/).

Review the [FRAME runtime implementation](./runtime/src/lib.rs) included in this
template and note the following:

- This file configures several pallets to include in the runtime. Each pallet
  configuration is defined by a code block that begins with `impl
  $PALLET_NAME::Config for Runtime`.
- The pallets are composed into a single runtime by way of the
  [#[runtime]](https://paritytech.github.io/polkadot-sdk/master/frame_support/attr.runtime.html)
  macro, which is part of the [core FRAME pallet
  library](https://docs.substrate.io/reference/frame-pallets/#system-pallets).

### Required host functions

The runtime imports Quip-specific host functions that stock polkadot-sdk hosts
do not register (Hacken WP2 F-2026-20586):

- `ext_crypto_crypto_generate_version_1` (session-key generation),
- `ext_crypto_crypto_sign_with_version_1` (session-key proof of possession).

They are required executor imports. Missing host functions stay forbidden, so
an executor without them refuses to instantiate the runtime. Incompatible
today: stock `polkadot` and `polkadot-omni-node`, chopsticks and smoldot, and
`try-runtime` (CLI) built against upstream host functions. Use
`quip-network-node`, or a tool built with the Quip fork's
`sp_io::SubstrateHostFunctions`.

CI checks that every host function the release runtime Wasm imports is either
an upstream `polkadot-stable2612` host function
([list](./scripts/host-functions/upstream-polkadot-stable2612.txt)) or in the
documented [Quip allowlist](./scripts/host-functions/quip-allowlist.txt):

```sh
cargo build --release -p quip-protocol-runtime -p quip-testnet-runtime
python3 scripts/check-runtime-host-imports.py \
  target/release/wbuild/quip-protocol-runtime/quip_protocol_runtime.compact.wasm \
  target/release/wbuild/quip-testnet-runtime/quip_testnet_runtime.compact.wasm
python3 scripts/test-runtime-host-imports.py   # the gate's negative fixtures
```

A new host function must be added to the allowlist with its reason; anything
else fails the build.

### Custody vesting

Both runtimes include stock vesting at pallet index 32. Mainnet allocation
amounts, custody identity, recipients and tranche terms remain unresolved and
block mainnet export. Genesis creates no vesting schedules; later signed
multisig custody transfers issue one schedule per tranche.

Vesting constrains the recipient's **total balance**, including held stake:
ordinary transfers preserve `total >= frozen`. Held stake discounts the amount
that must stay free, so a pre-bonded account with enough held stake can transfer
a new grant immediately, even before its vesting start. Both initial `bond`
and `bond_extra` from vested funds are intentionally allowed. Guaranteeing that
the grant itself stays illiquid requires a new owner decision and a hold-based
design; the current pallet does not provide that guarantee.

The minimum vested transfer is `100 * EXISTENTIAL_DEPOSIT` (0.1 QUIP). This raises
the cost of filling an account's 28 schedule slots: at the former ED floor,
28 × ED (0.028 QUIP) could fill them, while council Root force-remove is denied.
The higher floor prices this attack; it does not prevent it. Completed schedules
can be cleaned up with `vest`/`vest_other`; merging requires the recipient.

The metadata gate is anchored at the reconciled relaunch tree (spec 122 /
transaction 8) in
[`tests/fixtures/metadata-anchor/manifest.json`](tests/fixtures/metadata-anchor/manifest.json).
It compares every metadata field exactly, including docs, paths, type names and
registry IDs, with no historical delta allowances. Future metadata changes
require a deliberate re-anchor. Reproduce the anchors with:

```bash
env -u SKIP_WASM_BUILD cargo test --locked \
  -p quip-protocol-runtime -p quip-testnet-runtime --test metadata_v16 \
  capture_metadata_anchor -- --ignored --exact --nocapture
```

This explicit capture overwrites each runtime's SCALE metadata and sorted
`*-storage.json` default-genesis key/value fixture, and writes their SHA-256
hashes and byte sizes into the manifest. Update capture provenance deliberately
when accepting a new baseline. Normal tests rebuild default-genesis storage
and require exact equality, with no omitted top-level keys; unexpected child
storage fails until the capture format is deliberately extended.
Normal tests only read the anchors and verify byte-for-byte reproduction from
both native metadata and the Wasm `Metadata_metadata` and
`Metadata_metadata_at_version(16)` APIs. Before accepting a
new capture, run `wasm_metadata_matches_metadata_anchor` in both runtimes
with `SKIP_WASM_BUILD` unset and record that result in the manifest.
The manifest test checks all four anchor SHA-256 digests and byte sizes and fails
on missing files or pins. The compiler and lockfile hash under `provenance`
are historical capture information only; they are not machine-enforced.
If `CI` is set, missing Wasm is a test failure; local builds may soft-skip it.

Attach `cargo run -p metadata-surface -- OLD.scale NEW.scale` output to the
re-anchor MR; add `--types` before the paths to expose named type layouts
(see [tool usage and limitations](crates/metadata-surface/README.md)).

Deploy a stable2612-compatible eth-rpc proxy in lockstep with this runtime:
`docker/revive-eth-rpc.Dockerfile` builds it from the same polkadot-sdk
revision this tree pins. `ReviveApi` v2 uses the SDK's versioned
payload/result types, and stable2612 changed revive's storage hashers
(`AccountInfoOf`, `NativeDepositOf`) and `eth_call`'s signature, so an older
proxy does not work against this runtime. The hasher change holds for the
relaunch's fresh genesis only: on a chain with revive state it would orphan
every existing entry without a storage migration. EIP-7702 (type 4)
transactions, which stable2612 added to revive, are refused on the relaunch
line by design (`MAX_EIP7702_AUTHORIZATIONS = 0`, `Invalid(Call)` in
validation); the owner wants them enabled soon, and
[docs/eip7702.md](docs/eip7702.md) lists what that change needs.

Since stable2612 a contract gets a provider reference when it is created,
not an existential deposit (ED): one instantiated without value holds no
balance, and the first value sent to it makes the transaction's origin pay
its ED, which stays on the contract (upstream #14151). A signed account
emptied to zero is still topped up by the sender (QUI-2810).

**EVM deployment is open (release note).** Any signed account can create EVM contracts: an
`eth_transact` create, or `Revive.instantiate_with_code` with EVM init code
(`ReviveInstantiateOrigin`). The creating account owns the created code and pays its storage deposits;
Root creates as `ReviveRootDeployer`, which governance must fund first. PVM code stays with Root and
Foundation members (`ReviveDeployOrigin`, QUI-2549): `upload_code` of any code, PVM creation, and
`instantiate` of a stored hash need it. Open EVM deployment is within the importer budget as
measured: its revive term (`REVIVE_SIGMA`) is the worst of attacker-sized EVM workloads plus a 25 %
margin, a measurement rather than a proof for every EVM program, and no PVM frame. This needs the SDK's
instantiate-origin policy, which this tree's pin carries.

We deliberately keep the SDK's permissionless `Revive.batch_map_accounts`
call. Explicit mapping remains the default with `AutoMap = false`, but this
batch call is not gated by that setting: any signed non-contract caller can
map eligible existing third-party accounts without a deposit. The call is
fee-free when at least 90% of entries create mappings or release held mapping
deposits. A batch caller may also release an existing mapping's held deposit
back to its owner; the mapping remains. With `OnKilledAccount = ()`, a mapping
outlives its account being reaped. Each account's owner can reverse its
mapping with `unmap_account`,
although a later batch can map it again. This is an accepted property;
`Revive.batch_map_accounts` remains permitted.

### Pallets

The runtime in this project is constructed using many FRAME pallets that ship
with [the Substrate
repository](https://github.com/paritytech/polkadot-sdk/tree/master/substrate/frame) and
Quip-specific pallets defined in the [`pallets`](./pallets) directory.

A FRAME pallet is comprised of a number of blockchain primitives, including:

- Storage: FRAME defines a rich set of powerful [storage
  abstractions](https://docs.substrate.io/build/runtime-storage/) that makes it
  easy to use Substrate's efficient key-value database to manage the evolving
  state of a blockchain.
- Dispatchables: FRAME pallets define special types of functions that can be
  invoked (dispatched) from outside of the runtime in order to update its state.
- Events: Substrate uses
  [events](https://docs.substrate.io/build/events-and-errors/) to notify users
  of significant state changes.
- Errors: When a dispatchable fails, it returns an error.

Each pallet has its own `Config` trait which serves as a configuration interface
to generically define the types and parameters it depends on.

### Compute mempool audit behavior

Open orders accept at most 32 distinct solvers. A solver already admitted to an
order can still improve its submission. At finalisation, the pallet removes
non-winners’ submissions and keeps the ranked winners’ answers. Read each
winner’s rows from `OrderSolutions(order_id, solver)` for 100 blocks starting
with the block that emits `OrderExpired`. A separate sweep removes answers
for up to eight orders per block beginning at finalisation plus 100. A backlog
can extend this window. Claiming immediately or leaving the order unpaid
does not change when the answers become eligible for removal.

Solver registration reserves one existential deposit and deregistration refunds it.
Payouts below that deposit are skipped and their shares stay with the proposer.
The runtime checks that the minimum reward covers the smallest 32-way weighted
share (1,893,939,393 units versus the 1,000,000,000-unit deposit).

Expiry processes at most eight orders and eight buckets per block. The oldest
bucket receives the first four-order share; later due buckets share the remaining
budget. Under overflow, the oldest bucket progresses while later due buckets
can settle before it empties. A large or sustained backlog still delays work;
there is no fixed wall-clock settlement guarantee independent of backlog size.

Closed orders and their remaining settlement records are automatically
removed after at least 28 eras of blocks: 403,200 blocks on the main runtime and
100,800 on the testnet runtime. This is independent of the staking unbonding
period. The cleanup hook processes at most eight records and eight buckets per
block, so backlog can extend retention. Unpaid expired orders retain their
records and escrow until settlement or reclaim. Poll results survive at least
their TTL, and order IDs are never reused. Archive consumers must retain closed
order history off chain before this window ends.

Open-order pagination (`QuantumComputeMempoolApi::open_order_ids`, API version 2) reads at most
`limit` index keys per page, capped at 1,000, in storage order, and decodes only those (QUIP-15;
residual R7 closed). A page also stops after the order that brings the encoded order bytes it has
read to 2 MiB (`MAX_OPEN_ORDER_PAGE_BYTES`), so one anonymous `state_call` reads at most that plus
one order, however large the orders. It returns the live ids among them and a `next` cursor; a page of stale or
expired entries can be empty and still continue. Ids come in `OpenOrders` storage order, not
numeric order. Version 1 returned a plain `Vec<u64>` in numeric order and enumerated and sorted
every key; clients must switch to the page type. Storage order supports a full scan, not "orders
newer than N": walk every page at one block hash for a consistent snapshot, since across blocks an
order opened during the walk can land behind the cursor and be missed until the next walk. New
orders are found from the pallet's events.

Before release, run the reference-machine benchmarks for the 32 maximum-size
solution deletions (QUIP-28), ED reserve/refund (QUIP-29), expiry fairness cursor
and look-ahead reads (QUIP-27), and the eight-order closed-record sweep plus
queue insertion (QUIP-30). Both finalisation benchmarks measure the expiry
pass alone. For each solved order, `finalise_expired_orders` retains 32
maximum-size payloads and queues them for later removal. The hook charges
the answer sweep separately based on the number of orders swept, even in
blocks without finalisations. The dedicated `sweep_answers` benchmark clears
eight due orders with 32 maximum-size payloads apiece. The hook scales the
measured weight by the fraction of the eight orders swept, rounding up.
For reference time and proof size separately, it charges the larger of that
share and the handwritten allowance. The test
`sweep_charge_covers_the_floor_and_the_measured_share` checks this rule.

Both pruning benchmarks measure the pruning pass alone. The hook uses the
larger of the measured weight and the per-order and per-bucket allowance for
each weight component. The handwritten CPU, database and proof allowances
remain unmeasured. The automatic weight-staleness warning does not validate
them. Regeneration must reconcile the generated measurements with these
wrappers and mirror runtime weights before the release gate passes.

QUIP-08 — **Accepted Low** (owner decision): a proposer freeze can prevent
reserved-reward settlement. The attacker costs itself the entire reward it
denies: `reclaim_order` is closed once a solution exists, so no funds reach the
attacker and the solver loses its expected payment. `claim_reward` retains
`unreserve` followed by `transfer`.

The evaluated `repatriate_reserved` replacement does not solve this at SDK
`d511a17`: `balances/src/impl_currency.rs` lines 725-733 call
`do_transfer_reserved` with `BestEffort, Polite`, which cannot move frozen
funds; `balances/src/lib.rs` line 1298 also rejects a new beneficiary with
`DeadAccount`. `slash_reserved` plus `resolve_creating` was rejected because
it emits a misleading `Balances::Slashed` event on every settlement
(`impl_currency.rs` lines 703-708). Escrow based on holds was rejected as
disproportionate for a Low finding.

## Alternatives Installations

Instead of installing dependencies and building this source directly, consider
the following alternatives.

### Nix

Install [nix](https://nixos.org/) and
[nix-direnv](https://github.com/nix-community/nix-direnv) for a fully
plug-and-play experience for setting up the development environment. To get all
the correct dependencies, activate direnv `direnv allow`.

### Docker

A multi-stage `Dockerfile` builds the `quip-network-node` binary on top of
`debian:bookworm-slim` (~80 MB runtime image). The image exposes the binary
directly as ENTRYPOINT, so any Substrate CLI flag works at `docker run` time.

#### Build

```sh
docker build -t quip-network-node:local .
```

The first build compiles the full workspace and takes a while. BuildKit cache
mounts (declared in the Dockerfile) keep the cargo registry and target
directory between local rebuilds.

#### Pre-built images

Every push to `main` and every git tag publishes an image to the project's
GitLab Container Registry, so you don't have to build locally:

```sh
docker pull registry.gitlab.com/quip.network/quip-validator/quip-network-node:latest
```

Tag scheme:

- `:latest` — tip of `main`. Floating, advances on every merge.
- `:sha-<short>` — pinned to a specific commit on `main` or to a tagged release.
- `:<git-tag>` — pinned to a release tag (e.g. `:v0.1.0`).

#### Run as a validator

```sh
# Three-validator local chain (EIP-155 1337). Not the public testnet.
docker run --rm -v quip-data:/data -p 9944:9944 -p 30333:30333 \
  quip-network-node:local \
  --chain=local3 --base-path=/data \
  --validator --alice \
  --unsafe-rpc-external --rpc-cors=all
```

`--unsafe-rpc-external` is required because Substrate refuses to combine
`--rpc-external` with `--validator` by default (a safety guard against
exposing a validator's RPC to the public internet). For local development
the unsafe flag is fine; for production validators you almost certainly do
not want any external RPC at all.

#### Run as a full node

Same command, omit `--validator` (and the `--alice/--bob/--charlie` shortcut):

```sh
# Three-validator local chain (EIP-155 1337). Not the public testnet.
docker run --rm -v quip-data:/data -p 9944:9944 -p 30333:30333 \
  quip-network-node:local \
  --chain=local3 --base-path=/data \
  --bootnodes=/dns/<bootnode-host>/tcp/30333/p2p/<peer-id> \
  --rpc-external --rpc-cors=all
```

#### Local 3-node network via docker-compose

`docker-compose.yml` reproduces `scripts/start-local3.sh` in containers.
Each service passes `--chain=local3` (EIP-155 `1337`). This is not the public
testnet.

```sh
docker compose up --build           # start local3 (EIP-155 1337)
docker compose down                 # stop, keep chain state
docker compose down -v              # stop and wipe state
```

Then connect Polkadot.js Apps to `ws://localhost:9944` (node1),
`ws://localhost:9945` (node2), or `ws://localhost:9946` (node3).

## Public testnet

`quip-testnet` is the live public testnet ("AGLS" tokens, 12 decimals,
EIP-155 `20033`). Omitting `--chain`, or using `quip-testnet`, `quip_testnet`
or `testnet`, loads the exact raw artifact embedded from
[`chain-specs/quip-testnet.json`](chain-specs/quip-testnet.json).
Its historical runtime and genesis storage are independent of the runtime
compiled into a new node binary.

The file is a byte-for-byte copy of the public testnet raw spec published as
[`chain-specs/aglais-network.json`](https://github.com/QuipNetwork/nodes.quip.network/-/raw/main/chain-specs/aglais-network.json)
in the `nodes.quip.network` repository. It is vendored here as
`quip-testnet.json` because the local filename identifies the network it
serves; the upstream name refers to the same network under its older AGLS
label. The upstream file's SHA-256 was verified against GitLab's reported
content hash at upstream commit
`d65ab5b7ad62dad2de603c2611c14a72b24c1537`.
Its pinned SHA-256 is
`0aeeddaf5b546a491d96c35fd636614c6ab42d4e5d9724126182b52c8c694ad4`;
its genesis hash is
`0x542a9915acf840b8940d35ca6de242f669a0c6e3b40f9a8d8c14b9bf7b8ebecb`.
The blocking `live-testnet-spec` CI job checks the file's exact bytes,
including formatting. Node tests check all four aliases and the genesis hash.

The registered runtime `quip_testnet` preset remains available through
GenesisBuilder for policy auditing. Exporting that preset with a newly
compiled runtime does **not** reproduce the published live genesis.
`dev`, `local`, `local3` and `rehearsal` continue to use their runtime builders.
The unfinished `quip-mainnet` and `quip-testnet-relaunch` presets have no
built-in node chain aliases.

Relaunch release inputs live in `runtime/src/relaunch-inputs.toml`, which is byte-identical in
`runtime-testnet/src/` (the parity gate checks it). They are the public values the holders send
back, with the field names `quip-network-node key derive-genesis` prints:
- the six operators, as `[[operator]]` tables with `tx_account_hex`, `babe_pub` and `grandpa_pub`
  (stash, BABE and GRANDPA key per operator, all fresh; see "Fresh keys per network"), plus the
  cross-checks `operator`, `hostname` and `tx_account_ss58`;
- `council`: three account hexes, and `council_ss58`: the same three as SS58 addresses;
- `faucet_authority` and `ising_spec_builder`, each with its `_ss58` companion;
- `launch_at`, in Unix seconds, after the rehearsal.

Every account is given twice, as `0x` hex and as its SS58 address, and the two must encode the same
account with prefix 42; each operator table also needs its `operator` number. A missing companion or
a mismatch keeps export blocked, so a mistyped hex value can't become a genesis account.

Each operator's stash (`tx_account_hex`) must be the account of its own `babe_pub`, which is what
`key derive-genesis` prints, and the six stashes must be distinct. Every hex value is `0x` and
exactly twice its byte length in hex digits: 64 for an account, and the hybrid public key's length for
`babe_pub` and `grandpa_pub`.

They are chosen at release. Every empty value keeps the `quip-testnet-relaunch` preset blocked with a
named error, and a malformed one is refused with an error naming the field: bad hex or length, a
`tx_account_ss58` (or `_ss58` companion) that doesn't encode its hex value with prefix 42, a hex value
without `0x` or with the wrong number of digits, an `operator` number that isn't its table's position,
a stash that isn't its `babe_pub`'s account, or two operators with the same stash.

**The file is frozen once the network launches.** Never edit it afterwards: the launched operators'
keys are forbidden on mainnet through this file, so editing it would drop them from that set. A later
relaunch adds a new inputs file and keeps the earlier keys forbidden. The commit that fills the file
for the launch also adds a test pinning those keys into mainnet's forbidden set. `cargo test` checks the file
(`the_shipped_relaunch_inputs_block_export`, `a_filled_relaunch_inputs_file_exports`). The faucet authority and spec builder must be non-operator accounts: the preset refuses any
privileged account that is the account of a genesis BABE key, because whoever holds
that key's keystore controls the account. Mainnet applies the same rule to validator
stashes as well; the testnet keeps stash = BABE-derived account by design. The
relaunch genesis endows only the six operators and the three council seats, with 50
million AGLS each (`TESTNET_RELAUNCH_ENDOWMENT`), and caps the faucet at 150 million
(`TESTNET_RELAUNCH_FAUCET_BUDGET`), a launch supply of 600 million. The council funds the
faucet authority and the Ising spec builder right after launch, since both sign
calls (Hacken WP2 F-2026-20487, decision 1). The relaunch release runbook (outside
this repo) must copy this step (QUI-2563).

Each holder derives their values with `quip-network-node key derive-genesis`, which prints TOML
that pastes into the file and never prints the mnemonic:

```sh
# An operator: fresh mnemonic in ./operator-2/mnemonic (mode 600), the [[operator]] lines on stdout
# and in ./operator-2/public.toml.
quip-network-node key derive-genesis --generate --out ./operator-2 --operator 2
# A council member, the faucet authority or the spec builder: the account lines only.
quip-network-node key derive-genesis --generate --out ./council-1 --account-only
# From an existing mnemonic file (or leave out --suri to be prompted).
quip-network-node key derive-genesis --suri ./operator-2/mnemonic --operator 2
```

The keys are the ones `insert-hybrid-key` later files for the same mnemonic, and the account is the
one the 0.2.0 browser and Python signers give for it. With a keystore password, add
`--password-file` (see "Keystore password" below). The command refuses a mnemonic with a path or an
inline password, the public development phrase, an empty password file or one with a line break, and
existing output files.

### Quickstart (built node)

```sh
cargo build --release -p quip-network-node
# Live public testnet (EIP-155 20033). Omit --chain for the same artifact.
./target/release/quip-network-node --chain=quip-testnet --base-path=./quip-data
```

The three canonical bootnodes (`bootnode-{1,2,3}.aglais.quip.network`) are
embedded in the raw file, with the live protocol ID `agls-network` and AGLS
properties unchanged.

### Using the raw file with an existing image

Explicit file loading also works with existing images; those images do not
acquire this new embedded-artifact behavior merely because this repository
changed. Validate the checked-out artifact before using its path:

```sh
python3 scripts/check-live-testnet-spec.py

docker run --rm -v "$PWD/chain-specs:/spec:ro" -v quip-data:/data \
  -p 9944:9944 -p 30333:30333 \
  registry.gitlab.com/quip.network/quip-validator/quip-network-node:v0.3.0 \
  --chain=/spec/quip-testnet.json --base-path=/data
```

The vendored path represents the public network currently selected by the
four aliases. A future approved relaunch must replace the artifact and update
its checksum, genesis-hash tests and provenance in the same reviewed activation
commit. The old artifact remains in Git history and release provenance. A new
genesis requires fresh databases; this change does not activate a relaunch.

CI also starts a non-validator against a temporary copy with **only bootnodes
removed**, checks its genesis over RPC, and restarts the same genesis-only DB.
Isolation relies on empty bootnodes and reserved-peer lists, disabled mDNS,
and disabled ordinary peers. The pinned litep2p backend still runs periodic
Kademlia queries. The smoke test therefore verifies empty bootnodes before
launch, observes at least ten seconds after RPC readiness, requires a Kademlia
query log marker, and rejects outbound dial logs across the full run. Missing
discovery logging fails the smoke test instead of silently shortening coverage.
This smoke test checks startup and DB reopen, not the shipped peer list, live
sync, consensus, or compatibility with an existing production DB.

### Running a validator

Operator validator slots are committed in
[`runtime/src/genesis_config_presets.rs`](runtime/src/genesis_config_presets.rs).
The [`scripts/derive-operator-keys.sh`](scripts/derive-operator-keys.sh) helper
derives operator keys.

**Disabled validators stop authoring (release note).** A validator that session
disables after an offence can no longer author blocks: BABE refuses its blocks in
`on_finalize` until it is re-enabled or rotated out. Consensus-visible on any network
that takes the upgrade; see
[SLASHING_RUNBOOK.md](SLASHING_RUNBOOK.md#disabled-validators-stop-authoring-release-note)
(Hacken WP2 F-2026-20545).

**Keystore password.** If the validator's keystore has a password, the keystore
stores the pair (phrase, password) and re-derives the key with that password on
every load. The genesis bundle must be derived the same way: run
`key derive-genesis --password-file <file>` with the keystore's password file (or derive from
`"<mnemonic>///<keystore password>"` with the `derive_genesis_keys` example;
`scripts/derive-operator-keys.sh` derives from the bare mnemonic only), insert the bare mnemonic with the node's
`--password` option, and never give `insert-hybrid-key` a `///` password together
with `--password` (it refuses that combination). Write a `--password-filename` with
`printf '%s'` so it has no trailing newline (the file is read verbatim). The stash
account needs `"<mnemonic>///<keystore password>"` in its signers as well. Without
a keystore password none of this applies.

Caution: a secret passed on the command line, such as
`"<mnemonic>///<keystore password>"`, is written to your shell history and is
visible to other users of the host in `ps` while the command runs.
`insert-hybrid-key --suri` also accepts a file path: put the SURI in a file
(mode 600) and pass the path, as does `key derive-genesis --suri`. `derive_genesis_keys` (and
`scripts/derive-operator-keys.sh`) take the SURI only as an argument; prefer `key derive-genesis`, or
run them on an offline machine and clear the shell history afterwards.

#### Fresh keys per network

No BABE or GRANDPA key or stash used on an earlier network may be reused on a new
one (key-ceremony rule; Hacken WP2 F-2026-20542). Consensus signatures do not bind
themselves to a chain, so a reused key lets a signature from the old network be
replayed on the new one. The relaunch and mainnet presets refuse the keys the repo
holds: the live testnet's operators, the dev keyring, the bare development phrase,
the pinned legacy dev keys and, for mainnet, the relaunch operators once set. Any
other reuse is something only the operator can prevent: generate fresh keys for
every network. The relaunch release runbook (outside this repo) must carry this
rule (QUI-2563).

#### Hybrid key derivation changed (release note)

Every hybrid key derived from a phrase or a junction path changes (Hacken WP2
F-2026-20496, GregoAI W2-003, CertiK QPA-01 to QPA-03). The hybrid key code is
pqhybridsign 0.2.0's, with CertiK's split derivation:
- **A phrase secret URI.** The classical half is the Substrate key of the same
  secret URI, as `subkey` derives it, junctions included. The FN-DSA-512 half
  is the QUIP HD v1 seed of the phrase, at the index that the junction path
  selects.
- **A raw seed with a hard junction** (`0x<seed>//name`). This derives a new
  root with pqhybridsign's HKDF junction (`pqhybridsign::derive::derive_hard_junction`).

So `//Alice`-style development keys, and any key written as `phrase//junction`,
differ from the keys of earlier releases, and a derived H4 key keeps its own
FN-DSA half. The details are in `docs/release-notes/quip-hd-v1.md`.

The development presets, fixtures and test seeds are regenerated. The
pre-change development keys stay forbidden at mainnet genesis (the pinned
legacy list). Insert keys with the new derivation: a keystore entry from
before this change derives a different key, and it does not match its
registered public key.

#### BABE seals are domain-separated (release note, consensus-breaking)

A BABE seal now signs `"quip/babe-seal/v1" ‖ pre_hash` (`sp_consensus_babe::seal_payload`),
not the bare 32-byte pre-hash (Hacken WP2 F-2026-20525, part 2). Block
authoring, import verification and `check_equivocation_proof` all use the same
helper. A seal over the bare pre-hash is rejected, so a signature an operator
was tricked into making over 32 bytes can no longer serve as a seal or as
equivocation evidence.

Consensus-breaking: nodes built before and after this change reject each
other's blocks. It ships only with a fresh genesis (the testnet relaunch and
mainnet), never as an upgrade of the live testnet. Until the relaunch the live
testnet has neither part: its nodes keep the bare pre-hash seal, and the portal
is not redeployed, so it does not get `quip-signer`'s refusal of short `payload`
requests (part 1) either (accepted interim residual, decision 5).

#### Reverting blocks

`quip-network-node revert <N>` (node stopped) removes the last `N`
unfinalized blocks together with their consensus data: BABE's epoch changes
and fork-choice weights, then GRANDPA's authority set (Hacken WP2
F-2026-20546). Finalized blocks are never reverted.

After a revert, a validator must not sign a different block or vote for a
range it already signed. Its keys may have sealed the reverted blocks, and a second,
conflicting seal for the same slot (or a conflicting GRANDPA vote) is an
equivocation, which is reported and slashed.

### XQVM pin

The workspace depends on the published crates.io release `xqvm = "=0.6.0"`
(QUI-2525). It replaces the temporary audit pin, xquad git commit
`ade13e6e6876ee49e9a6159ef6493842c78bc22d`, whose fixes are all in the release.
The published crate's `.cargo_vcs_info.json` names xquad tag `v0.6.0`, commit
`34f2b6aa259dc874369f9a87fcee8bc588b1d4bc`, and its `src/` is identical to that
tag's `xqvm/src`. Both execution pallets and both runtime test dependencies
inherit the same workspace dependency. The lockfile and resolved graph must
contain exactly one XQVM package, to prevent QUIP-19/O8 version drift.

0.6.0 renames the bytecode verifier to a checker (`xqvm::checker::check`,
`CheckerError`). Since QUI-2516, `store_program` runs the structural gate
(`pallet_xqvm::structural_gate`) instead of the full check: every instruction
decodes, every jump names an existing `TARGET`, loop nesting balances, and no
jump crosses a loop-body boundary (W1-011). Register, type and stack faults
are the VM's at `execute`, where the caller pays. The release also adds a
run-time fault, `NonBinaryModel`, for a constraint opcode applied to a model
that is not declared binary; the pallet reports it as `VmNonBinaryModel`.

Program admission was paused on main in runtime 121 (`e40cfba`); the
reconciled line lifts that pause in runtime 122, after xqvm 0.7.1. The `store_program` weight
still needs the reference-machine pass tracked by QUI-2353; dependency-only
changes do not trigger the pallet source staleness warning.

The dependency fixes QUIP-02/16/17 and O3/O7; its newer instruction and fault
handling also closes the version drift behind QUIP-19/O8. Signed regressions
store the audit programs -- the all-register cycle, unreachable reads and
transient stack peaks, including the 8192/8193 boundary -- and show that
`execute` faults within its step budget with the caller paying; the W1-011
jump across a loop boundary is still refused at store. The two-second
watchdog catches nontermination; it is not a benchmark or a weight estimate.

The on-chain xqvm conformance suite resolves the locked Cargo package graph.
For the registry release it fetches tag `v0.6.0` and checks the checkout
against the commit in the published crate's `.cargo_vcs_info.json`, so no
hard-coded commit has to be carried forward across a version bump. A git
dependency, if one is ever pinned again, fetches its exact commit. The
`XQUAD_DIR` override must match the same resolved source identity.

The on-chain replay uses the pinned `xqasm` library and `xqvm/tests/vectors`.
It compares every output slot in the pallet event format (unset slots become
zero), and checks memory rejection against the same native VM at the chain's
actual allocation limit. Vectors with unset calldata slots are reported as
outside the pallet's integer-only calldata API; they are not counted as
on-chain passes. Native conformance remains responsible for those host-only
inputs. This distinction also avoids treating upstream vectors with a 64 GiB
allocation budget as successful executions under the chain's 1 MiB bound
(`MaxVmMemory`; the replay reads the value from the runtime metadata).

### Audit SDK commission guard (QUIP-12)

SDK revision `3e74664a56c75e56ece2b894b989717d2ecd9a46` adds an increase-only commission guard for asynchronous election
providers. Active and ready rounds retain their snapshot commission; equal or
lower commission remains valid. Synchronous, zero-duration providers are
unchanged. During an active round an account with no current `Validators`
entry may only register at zero commission, subject to `MinCommission`.
Nonzero registration is accepted between rounds. This deliberately covers
re-entry after `chill` or `nominate`, including atomic batches, without changing
those exit calls or adding a per-round preference snapshot.

`CommissionChangeDuringElection` is appended at error index 34. The metadata
gate checks this exact addition on both sides of the immutable baseline;
previous errors, calls, storage and signed extensions are unchanged. Runtime
reward regressions cover direct raises and both batched re-entry paths, and
prove that a chilled nominator still receives its snapshotted reward share.

The additional phase read, 3,500 proof bytes and 5,000,000 picoseconds registered
for `validate` are conservative, unmeasured allowances. The SDK retains the
new-validator benchmark and adds `validate_commission_increase`; both require
a reference-machine pass before release. The manually registered allowance
is not detected by generated-weight staleness checks.

### Audit BABE randomness fix (QUIP-31 F1)

SDK revision `8fcc7e2d686806c0f104e768dd5c17f743704754` consumes the actively
filling randomness segment at epoch rotation, including an exactly full
256-output segment. Every segment is removed after consumption, so partial
outputs cannot carry over. The pinned revision is now
`744f1864921d26d5cf1feb90ea6387b7a38843e3`, which adds the revive dry-run
bounds (QUI-2541) on top of it. All SDK requirements use the pinned revision
and the committed lockfile contains one SDK source.

The fork includes separate test-harness and equivocation-fixture repairs. Five
regressions fail on the original `d511a17` production code and pass with F1:
one output, two outputs, 256 outputs, 257 outputs, and consecutive epochs.
There is no storage-layout, client or genesis change.

Runtime 120 also rejects session `set_keys` and `purge_keys` in the last
64 BABE slots of each epoch: 384 seconds, or 64/2400 (about 2.67%) of a
mainnet/dev epoch and 64/600 (about 10.67%) of a testnet epoch. The window
starts exactly at `epoch_start + epoch_duration - 64` and ends when the
next epoch begins. This reduces the final-primary-author key-selection
residual. Under the independent-slot model, let `α` be the honest-and-online
share of BABE weight and `c_h = 1 - (1 - c)^α` the probability of an honest,
online primary in a slot. The probability of a 64-slot tail with no such
primary is `(1 - c_h)^64 = (1 - c)^(64α)`. At the genesis configuration
`c = 1/4`, the approximately `1e-8` figure assumes **all validators are honest
and online** (`α = 1`):

| Honest-and-online share `α` | 1 | 4/5 | 2/3 | 3/5 | 1/2 |
|---|---:|---:|---:|---:|---:|
| Per-epoch tail probability | 1.0e-8 | 4.0e-7 | 4.7e-6 | 1.6e-5 | 1.0e-4 |

This is a probabilistic bound, not elimination of the residual. It does not
cover a coalition publishing or withholding its own tail primaries, whose
VRF outputs it knows in advance; that grinding opportunity is intrinsic to
BABE. Offline honest validators, network partitions or denial of service
against authors near epoch end reduce the honest-and-online share.
Equivocation adds no randomness. QUI-2352 tracks the separate deterministic
fix, a one-session key commitment delay, outside runtime 120. The residual
risk requires an explicit release decision until that fix lands.

Compile-time assertions pin the **genesis configuration**, not the live
configuration: raw Root can still call `plan_config_change`. Changing `c`
or the slot mode requires reviewing the cutoff. The council dispatcher rejects `Babe::plan_config_change`
at every epoch offset, including requests that repeat the current configuration.
Changing the primary probability or slot mode therefore requires a governed
runtime code upgrade that reviews this bound; the SDK Root-only API itself
remains present.

Operators see `system.CallFiltered` for either key call during the window;
retry after the next epoch boundary. Transaction-pool validation does not
apply `BaseCallFilter`, so a key call included during the window fails with
`CallFiltered` and still pays its transaction fee. Wrapped calls report that inner error
through their usual result/event (for example `utility.BatchInterrupted`
or `proxy.ProxyExecuted`; Revive emits `EthExtrinsicRevert` while its outer
extrinsic succeeds). Genesis session keys are installed normally,
and block 1 at epoch offset zero accepts key changes. No repository
onboarding script submits `set_keys` automatically, so no retry loop changes
are required here. This statement covers this repository only;
`quip-node-manager` has not been verified.

Raw Root dispatch bypasses the base call filter, but validators cannot
obtain Root on their own. The council's two-thirds `dispatch_as_root` path
also checks the window recursively, including utility calls that change
the dispatch origin, and rejects a blocked motion with `RootCallDenied`.
Governance can still replace runtime code through its existing upgrade
powers. Runtime upgrades take two steps: a two-thirds Foundation motion
`dispatch_as_root(authorize_upgrade(code_hash))`, then the code itself as an
unsigned `system.applyAuthorizedUpgrade(code)`. The one-step
`dispatch_as_root(set_code(code))` motion carries at most 1,965,762 B of code
on this SDK line (stable2612 counts a wrapped call's encoding twice), less
than a real runtime. The cutoff changes no storage layout, signed extensions, or call
indices. This line's runtime is spec 122 / transaction version 8.

Session call weights add a conservative allowance for the filter's five
storage reads, 8,000 proof bytes and 5,000,000 picoseconds of arithmetic.
The council filter reads the window once per call tree and charges the same
allowance once on every governed Root dispatch; BABE storage reads occur
only if the tree contains a matching key call. These allowances are
**UNMEASURED**, tracked by QUI-2353, and require reference-machine weight
validation before release; no generated weights were replaced.

The pinned SDK is a linear stack: the four F1 commits are replayed on the
reviewed QUIP-12 commission guard at `3e74664a`. Both fixes are present in this
one revision. The validator pin includes the reviewed commission metadata
gates and economic regressions. The original QUIP-12 and isolated F1 branches
remain available at their reviewed heads.

## License

Quip Validator is licensed under the GNU Affero General Public License,
version 3 only (`AGPL-3.0-only`). See [LICENSE](LICENSE) for the full text.
Files carrying separate third-party license notices retain those notices.
