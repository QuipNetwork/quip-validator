// @ts-nocheck
// On-chain smoke test for the pallet-xqvm / locked XQuad integration.
//
// Replays XQuad conformance vectors through the running node and asserts the
// chain reproduces the toolchain's normative expectations exactly: the same
// output values, and -- since 0.4.0 meters work rather than instructions --
// the same step count. A divergence here is a consensus-relevant divergence
// between the pallet's embedded VM and the reference implementation.
//
// Prerequisites:
//   make wasm-signer && npm run build --prefix js/quip-signer
//   cargo build -p quip-network-node
//   target/debug/quip-network-node --dev
//   vectors assembled with the locked xqasm library into VECTORS_DIR
//
// `scripts/test-xqvm-onchain.sh` does all of this, including the node.
// To run this file on its own against a fresh disposable dev node already up:
//   QUIP_WS_URL=ws://127.0.0.1:9944 VECTORS_DIR=... XQVM_REFERENCE_BINARY=... node <this file>

import { ApiPromise, WsProvider } from '@polkadot/api';
import { GenericExtrinsicSignatureV4 } from '@polkadot/types';
import { u8aToHex } from '@polkadot/util';
import { addressEq, blake2AsHex } from '@polkadot/util-crypto';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

// This file lives at js/quip-signer/test/, three levels below the root.
const REPO_ROOT = process.env.QUIP_REPO || resolve(dirname(fileURLToPath(import.meta.url)), '../../..');
const { DevSeedProvider, patchExtrinsicSignFake, QuipSigner } = await import(
  `${REPO_ROOT}/js/quip-signer/dist/index.js`
);

const WS_URL = process.env.QUIP_WS_URL || 'ws://127.0.0.1:9944';
const VECTORS_DIR = process.env.VECTORS_DIR;
const REPO = REPO_ROOT;
assert(['127.0.0.1', 'localhost', '[::1]'].includes(new URL(WS_URL).hostname),
  'fixture provisioning requires loopback RPC on a disposable dev chain');

const ALICE = {
  name: 'Quip Alice',
  seedHex: '0xe5be9a5092b81bca64be81d212e7f2f9eba183bb7a90954f7b76361f6edb5c0a8feec431652456f16039edbfd929d3a3fa45d5ee4a7810d03b34d2cf8206f622'
};

let failures = 0;
let checks = 0;
let replayedVectors = 0;
const unsupportedCalldataVectors = [];

function check (condition, message) {
  checks += 1;
  if (condition) {
    console.log(`    ok   ${message}`);
  } else {
    failures += 1;
    console.log(`    FAIL ${message}`);
  }
}

/// Sign, submit, and wait for inclusion. Returns the events for this
/// extrinsic plus whether it succeeded.
async function submit (api, tx, account, signer) {
  await tx.signAsync(account.address, { nonce: -1, signer });

  const submittedHex = tx.toHex().toLowerCase();

  return new Promise((resolve, reject) => {
    let unsubscribe = () => undefined;
    let settled = false;
    let finished = false;
    const finish = (error, result) => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      unsubscribe();
      error ? reject(error) : resolve(result);
    };
    const timer = setTimeout(() => finish(new Error('extrinsic inclusion timed out')), 180_000);

    api.rpc.author.submitAndWatchExtrinsic.raw(submittedHex, (rawStatus) => {
      const status = api.createType('ExtrinsicStatus', rawStatus);

      if (status.isInvalid || status.isDropped || status.isUsurped || status.isFinalityTimeout) {
        finish(new Error(`submission failed with ${status.type}`));
      } else if (status.isInBlock && !settled) {
        settled = true;
        const blockHash = status.asInBlock;

        void (async () => {
          // The raw RPC result is inspected as hex: the runtime authors bare
          // V5 inherents that polkadot-js 16 cannot decode as V4 extrinsics.
          const rawBlock = await api.rpc.chain.getBlock.raw(blockHash);
          const index = rawBlock.block.extrinsics.findIndex(
            (encoded) => typeof encoded === 'string' && encoded.toLowerCase() === submittedHex
          );

          if (index === -1) {
            throw new Error('submitted extrinsic was not found in the block');
          }

          const blockApi = await api.at(blockHash);
          const all = await blockApi.query.system.events();
          const mine = all.filter(
            ({ phase }) => phase.isApplyExtrinsic && phase.asApplyExtrinsic.toNumber() === index
          );

          const ok = mine.some(({ event }) => api.events.system.ExtrinsicSuccess.is(event));
          const failed = mine.find(({ event }) => api.events.system.ExtrinsicFailed.is(event));

          return { ok, failed, events: mine.map(({ event }) => event), blockHash };
        })()
          .then((result) => finish(undefined, result))
          .catch(finish);
      }
    })
      .then((unsub) => { unsubscribe = unsub; if (finished) unsub(); })
      .catch(finish);
  });
}

function describeFailure (api, failedEvent) {
  const [dispatchError] = failedEvent.data;

  if (dispatchError.isModule) {
    const meta = api.registry.findMetaError(dispatchError.asModule);

    return `${meta.section}.${meta.name}`;
  }

  return dispatchError.toString();
}

// TEMPORARY for the runtime-121 admission pause. Once the reviewed XQVM
// verifier fix is integrated and ordinary admission is restored, remove this
// governed fixture setup and restore signed store_program round trips.
// Only test fixtures use this existing dev-council path;
// ordinary signed admission is tested separately below.
async function storeFixture (api, bytecode, account, signer, nonce = -1) {
  const store = api.tx.xqvm.storeProgram(u8aToHex(bytecode));
  const dispatch = api.tx.utility.dispatchAs({ system: { Signed: account.address } }, store.method);
  const root = api.tx.validatorAdmission.dispatchAsRoot(dispatch.method);
  const proposal = api.tx.foundation.propose(1, root.method, root.method.encodedLength);
  const receipt = await submit(api, proposal, account, signer, nonce);
  assert(receipt.ok, 'fixture proposal extrinsic failed');
  const executed = receipt.events.find((e) => api.events.foundation.Executed.is(e));
  assert(executed?.data[1].isOk, 'fixture Foundation execution failed');
  const rooted = receipt.events.find((e) => api.events.validatorAdmission.RootDispatched.is(e));
  assert(rooted?.data[0].isOk, 'fixture governed Root dispatch failed');
  const dispatched = receipt.events.find((e) => api.events.utility.DispatchedAs.is(e));
  assert(dispatched, 'fixture signed dispatch result missing');
  const result = dispatched.data[0];
  // Outer success does not imply that the inner store succeeded. Preserve the
  // exact error, including the corpus's permitted duplicate-program case.
  return { ...receipt, ok: result.isOk, failed: result.isErr ? { data: [result.asErr] } : undefined };
}

// ---------------------------------------------------------------- setup ----

const wasmBytes = readFileSync(
  join(REPO, 'js/quip-transaction-crypto-wasm/quip_transaction_crypto_wasm_bg.wasm')
);
const wasmModule = await import(
  join(REPO, 'js/quip-transaction-crypto-wasm/quip_transaction_crypto_wasm.js')
);

await wasmModule.default({ module_or_path: wasmBytes });
patchExtrinsicSignFake(GenericExtrinsicSignatureV4);

const { accounts, provider } = await DevSeedProvider.fromSeeds(wasmModule, [ALICE]);
const [alice] = accounts;
const signer = new QuipSigner(provider);

const api = await ApiPromise.create({ provider: new WsProvider(WS_URL) });

try {
  // ------------------------------------------------------- node liveness ----
  console.log('== node liveness ==');
  const runtime = api.runtimeVersion;
  const chain = (await api.rpc.system.chain()).toString();
  console.log(`    chain: ${chain}  runtime: ${runtime.specName}/${runtime.specVersion}`);
  assert.equal(chain, 'Development', 'fixture provisioning requires a disposable --dev chain');
  assert.equal(runtime.specName.toString(), 'quip');
  assert.equal(runtime.specVersion.toNumber(), 121, 'revisit temporary admission-pause coverage');
  const members = await api.query.foundation.members();
  assert.equal(members.length, 1, 'fixture provisioning requires the single-member dev council');
  assert(addressEq(members[0].toString(), alice.address), 'dev council must be Alice');
  assert.equal((await api.query.xqvm.programs.keys()).length, 0, 'use a fresh disposable dev chain');

  const startHead = await api.rpc.chain.getHeader();
  const start = startHead.number.toNumber();

  const advanced = await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('no new block within 45s')), 45_000);

    api.rpc.chain.subscribeNewHeads((header) => {
      if (header.number.toNumber() > start) {
        clearTimeout(timer);
        resolve(header.number.toNumber());
      }
    }).then((unsub) => setTimeout(unsub, 46_000)).catch(reject);
  });

  check(advanced > start, `chain authored a new block (#${start} -> #${advanced})`);

  // ------------------------------------------- runtime constants exposed ----
  console.log('== pallet constants ==');
  const maxStepLimit = api.consts.xqvm.maxStepLimit.toBigInt();
  const maxProgramSize = api.consts.xqvm.maxProgramSize.toNumber();
  const maxVmMemory = api.consts.xqvm.maxVmMemory.toBigInt();

  console.log(
    `    MaxStepLimit=${maxStepLimit}  MaxProgramSize=${maxProgramSize}  MaxVmMemory=${maxVmMemory}`
  );
  check(maxStepLimit > 0n, 'MaxStepLimit is derived and non-zero');
  check(
    maxVmMemory > 0n && maxVmMemory <= 32n * 1024n * 1024n,
    `MaxVmMemory is set and under the runtime heap (${maxVmMemory} bytes)`
  );

  console.log('== ordinary admission is paused ==');
  const probe = readFileSync(join(VECTORS_DIR, 'admission_probe.xqb'));
  const probeHash = blake2AsHex(probe, 256);
  const refused = await submit(api, api.tx.xqvm.storeProgram(u8aToHex(probe)), alice, signer);
  assert(!refused.ok && describeFailure(api, refused.failed.event ?? refused.failed) === 'system.CallFiltered',
    'ordinary benign upload must fail specifically with system.CallFiltered');
  check(!refused.events.some((e) => api.events.xqvm.ProgramStored.is(e)), 'refused upload emitted no ProgramStored');
  const atRefusal = await api.at(refused.blockHash);
  check((await atRefusal.query.xqvm.programs(probeHash)).isNone, 'refused upload stored no program');
  check((await atRefusal.query.xqvm.programOwner(probeHash)).isNone, 'refused upload stored no owner');
  check((await atRefusal.query.xqvm.programDeposit(probeHash)).isNone, 'refused upload stored no deposit');

  // ------------------------------------------------ conformance replays ----
  const names = readdirSync(VECTORS_DIR)
    .filter((f) => f.endsWith('.expected.json'))
    .map((f) => f.replace(/\.expected\.json$/u, ''))
    .sort();

  for (const name of names) {
    console.log(`== vector ${name} ==`);

    const bytecode = readFileSync(join(VECTORS_DIR, `${name}.xqb`));
    const expected = JSON.parse(readFileSync(join(VECTORS_DIR, `${name}.expected.json`), 'utf8'));
    const inputs = JSON.parse(readFileSync(join(VECTORS_DIR, `${name}.inputs.json`), 'utf8'));
    // XQVM's host API can represent RegVal::Unset calldata, but this pallet's
    // Vec<i64> call cannot. Report that coverage boundary explicitly instead
    // of letting polkadot-js coerce null to integer zero.
    if (inputs.calldata.some((value) => value === null)) {
      unsupportedCalldataVectors.push(name);
      console.log('    OUT OF DOMAIN: unset calldata slots cannot be encoded by the pallet');
      continue;
    }
    replayedVectors += 1;
    const hash = blake2AsHex(bytecode, 256);

    // ---- store_program (a governed dev fixture while admission is paused)
    const stored = await storeFixture(api, bytecode, alice, signer);

    if (!stored.ok) {
      const reason = describeFailure(api, stored.failed.event ?? stored.failed);

      check(reason === 'xqvm.ProgramAlreadyExists', `store_program: ${reason}`);
    } else {
      const event = stored.events.find((e) => api.events.xqvm.ProgramStored.is(e));

      check(Boolean(event), 'store_program emitted ProgramStored');
      if (event) {
        check(
          event.data[0].toHex() === hash,
          `stored hash matches blake2-256 of the bytecode (${hash.slice(0, 18)}...)`
        );
        check(
          addressEq(event.data[1].toString(), alice.address),
          'ProgramStored names the submitting account as owner'
        );
        check(
          event.data[2].toNumber() === bytecode.length,
          `stored size is ${bytecode.length} bytes`
        );
      }
    }

    // A byte-for-byte comparison, not a presence check: the wire format
    // drifting between the assembler and the pallet is exactly what this
    // suite exists to catch.
    const onChain = await api.query.xqvm.programs(hash);
    check(
      onChain.isSome && u8aToHex(onChain.unwrap()) === u8aToHex(bytecode),
      'stored bytes read back from chain storage byte for byte'
    );

    // ---- execute
    const stepLimit = BigInt(expected.steps) + 100n;
    const outputSlots = inputs.output_slots ?? 16;
    // The chain's fixed memory budget is smaller than some upstream vectors'
    // declared budget. Ask the same pinned VM to classify that exact run;
    // never assume that a large declared budget requires a memory rejection.
    const referenceOutcome = execFileSync(process.env.XQVM_REFERENCE_BINARY, [
      'check-memory', join(VECTORS_DIR, `${name}.xqb`),
      join(VECTORS_DIR, `${name}.inputs.json`), String(maxVmMemory), String(stepLimit)
    ], { encoding: 'utf8' }).trim();
    if (!['ok', 'memory-limit'].includes(referenceOutcome)) {
      throw new Error(`unexpected native reference outcome: ${referenceOutcome}`);
    }
    const executed = await submit(
      api,
      api.tx.xqvm.execute(hash, inputs.calldata, outputSlots, stepLimit),
      alice,
      signer
    );

    if (referenceOutcome === 'memory-limit') {
      check(
        !executed.ok &&
          describeFailure(api, executed.failed.event ?? executed.failed) === 'xqvm.VmMemoryLimitExceeded',
        'memory rejection matches the pinned native VM at the chain allocation limit'
      );
      continue;
    }

    if (!executed.ok) {
      check(false, `execute failed: ${describeFailure(api, executed.failed.event ?? executed.failed)}`);
      continue;
    }

    const event = executed.events.find((e) => api.events.xqvm.ProgramExecuted.is(e));

    if (!event) {
      check(false, 'execute emitted ProgramExecuted');
      continue;
    }

    const outputs = event.data[3].toJSON().map((v) => Number(v));
    const stepsUsed = event.data[2].toBigInt();

    // Vectors omit trailing unset slots and use null for holes. The pallet's
    // i64 event retains every slot and maps unset values to zero.
    if (expected.outputs.length > outputSlots) throw new Error('vector outputs exceed its slots');
    const expectedOutputs = Array.from({ length: outputSlots }, (_, i) => expected.outputs[i] ?? 0);
    check(
      JSON.stringify(outputs) === JSON.stringify(expectedOutputs),
      `outputs ${JSON.stringify(outputs)} match the vector in the pallet event format`
    );
    check(
      stepsUsed === BigInt(expected.steps),
      `steps_used ${stepsUsed} matches the vector's ${expected.steps}`
    );
  }

  check(replayedVectors > 0, 'at least one conformance vector was replayed');
  console.log(`== replayed ${replayedVectors}/${names.length} vectors; ${unsupportedCalldataVectors.length} outside the integer calldata API ==`);
  for (const name of unsupportedCalldataVectors) console.log(`    unsupported calldata: ${name}`);

  // -------------------------------------------------- negative controls ----
  console.log('== negative controls ==');

  const runaway = readFileSync(join(VECTORS_DIR, 'runaway.xqb'));
  const runawayHash = blake2AsHex(runaway, 256);

  const storedRunaway = await storeFixture(api, runaway, alice, signer);

  check(
    storedRunaway.ok ||
      describeFailure(api, storedRunaway.failed.event ?? storedRunaway.failed) ===
        'xqvm.ProgramAlreadyExists',
    'non-halting program stores (it is statically valid)'
  );

  const bounded = await submit(
    api,
    api.tx.xqvm.execute(runawayHash, [], 0, 500n),
    alice,
    signer
  );

  check(
    !bounded.ok &&
      describeFailure(api, bounded.failed.event ?? bounded.failed) === 'xqvm.VmStepLimitExceeded',
    'a non-halting program is stopped by the step limit, not by the block'
  );

  const zero = await submit(api, api.tx.xqvm.execute(runawayHash, [], 0, 0n), alice, signer);

  check(
    !zero.ok && describeFailure(api, zero.failed.event ?? zero.failed) === 'xqvm.ZeroStepLimit',
    'a zero step limit is rejected up front'
  );

  const overLimit = await submit(
    api,
    api.tx.xqvm.execute(runawayHash, [], 0, maxStepLimit + 1n),
    alice,
    signer
  );

  check(
    !overLimit.ok &&
      describeFailure(api, overLimit.failed.event ?? overLimit.failed) === 'xqvm.StepLimitTooHigh',
    'a step limit above MaxStepLimit is rejected'
  );

  // The allocation budget (QUI-1012): a program that asks for more memory
  // than MaxVmMemory must be refused by the budget, not by the step limit
  // and not by a runtime trap. Before the budget was set this program ran
  // against xqvm's 1 GiB off-chain default.
  const overBudget = readFileSync(join(VECTORS_DIR, 'alloc_over_budget.xqb'));
  const overBudgetHash = blake2AsHex(overBudget, 256);

  const storedOverBudget = await storeFixture(
    api,
    overBudget,
    alice,
    signer
  );

  check(
    storedOverBudget.ok ||
      describeFailure(api, storedOverBudget.failed.event ?? storedOverBudget.failed) ===
        'xqvm.ProgramAlreadyExists',
    'an over-allocating program stores (it is statically valid)'
  );

  // ~2.1M steps of headroom: the step bound must not be what stops this.
  const allocRun = await submit(
    api,
    api.tx.xqvm.execute(overBudgetHash, [], 0, 3_000_000n),
    alice,
    signer
  );

  check(
    !allocRun.ok &&
      describeFailure(api, allocRun.failed.event ?? allocRun.failed) ===
        'xqvm.VmMemoryLimitExceeded',
    'an allocation above MaxVmMemory is refused by the budget'
  );

  // The chain must still be authoring after all of that.
  const endHead = await api.rpc.chain.getHeader();

  check(endHead.number.toNumber() > start, `chain still authoring at #${endHead.number.toNumber()}`);
} finally {
  await api.disconnect();
}

console.log(`\n${checks - failures}/${checks} checks passed`);
process.exit(failures === 0 ? 0 : 1);
