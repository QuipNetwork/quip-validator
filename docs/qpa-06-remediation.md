# QPA-06 validator evidence

The fresh `local-v2` devnet activates H4 BABE VRF v2 at epoch 0. On
2026-11-30 Alice authored primary block 4 and a full node with its own database
imported the identical header and body over a reserved loopback peer connection.
The observer's BABE importer also rejected a valid v1 proof for Alice in the
same epoch and slot.

| Recorded item | Value |
| --- | --- |
| Validator source used for the node | `a9a341da7abda778810d5adb7b9b3e72055762ef` |
| Pinned Polkadot SDK | `f84aeaabda23e807b12be868eafbd65e273cb1c6` |
| Pinned pqhybridsign | `5d8fc9b1aa8d485ccd7bc2e80cd26efa0197fa4e` |
| Node binary SHA-256 | `75cbc53c9fde184eb553eb935d464af11a4ab22f08eafc3af6ecfa632ba02960` |
| Genesis hash on both nodes | `0xa8ba9d8fc0b77f2de3ab1bb3e3c641c407108aca576dd6c1ef398a3ec33ca46e` |
| Epoch / slot / block | `0 / 299347566 / 4` |
| Authored and imported v2 block | `0xab0b175a72d46d893a4b04aa07071dc9446f882e069138f7ed01e2a7f6fc18cd` |
| Rejected v1 control | `0x0f21bd649b8a422d42dfb88088c85bea5142c0333505cda6f7ff1a74b88cfecc` |

The check reads the primary header and epoch randomness from the author. It
verifies the authored VRF proof under v2, then uses Alice's dev key to produce
a v1 proof for that same input. Each proof verifies only under its respective
version. Both headers have valid v2 block seals.

The observer first imports the preceding blocks. Its `import-blocks` command
then exits with `VRF verification failed` for the v1 control hash. The check
reopens the same database as a full node, waits for it to fetch block 4 from
Alice, compares the entire block, and confirms the rejected header is absent.

## Reproduce on a fresh local devnet

From the repository root, use the [local-v2 build prerequisites](../README.md#fresh-local-devnet-with-v2-hybrid-signatures-and-babe-vrfs).

```sh
python3 scripts/build-local-v2.py
python3 scripts/build-local-v2.py -- build --locked -p quip-network-node --example local_v2_babe_control
run=$(mktemp -d)
python3 scripts/test-local-v2-babe.py "$run/devnet"
```

The runner creates both databases and retains `result.json`, `v1-import.log`,
and the node logs in the specified directory. Each run uses a new BABE slot,
so compare the v2 hashes between peers within that run.

## Closure scope

This run covers the published dependency pins on a fresh Alice-only devnet.
The runtime tests at the validator revision above cover genesis ownership of
Alice's complete H4 key and session-key registration and rotation. Independent
cryptographic review remains open. Each existing deployment still needs an
activation epoch, historical v1 verification and replay checks across its
activation boundary before rollout.
