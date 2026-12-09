import type { SignerPayloadRaw } from '@polkadot/types/types';

import { readFileSync } from 'node:fs';

import { GenericExtrinsicSignatureV4 } from '@polkadot/types';
import { hexToU8a, u8aToHex, u8aWrapBytes } from '@polkadot/util';
import { encodeAddress } from '@polkadot/util-crypto';

import type { QuipSignRequest } from '../src/index.js';

import {
  DevSeedProvider,
  patchExtrinsicSignFake,
  QuipSigner,
  QUIP_ENVELOPE_LEN,
  QUIP_PUBLIC_KEY_LEN
} from '../src/index.js';

function assert(condition: unknown, message: string): asserts condition {
  if (!condition) {
    throw new Error(message);
  }
}

async function rejects(action: () => Promise<unknown>, pattern: RegExp): Promise<void> {
  try {
    await action();
  } catch (error) {
    assert(pattern.test((error as Error).message), `unexpected error: ${(error as Error).message}`);

    return;
  }

  throw new Error(`expected rejection matching ${pattern}`);
}

function bytesHex(length: number, value: number): string {
  return u8aToHex(new Uint8Array(length).fill(value));
}

function raw(
  address: string,
  data: string,
  type: SignerPayloadRaw['type'] = 'payload'
): SignerPayloadRaw {
  return { address, data, type };
}

interface SigningFixture {
  accountIdHex: string;
  actualMessageToSignHex: string;
  envelopeLength: number;
  payloadBoundaryCases: Array<{
    length: number;
    messageToSignHex: string;
    rawPayloadHex: string;
    signatureEnvelopeHex: string;
  }>;
  publicKeyHex: string;
  rawSigningPayloadHex: string;
  signatureEnvelopeHex: string;
  signedExtrinsicHex: string;
  ss58Address: string;
}

const fixture = JSON.parse(readFileSync(
  new URL('../../../../runtime/tests/fixtures/hybrid-signing.json', import.meta.url),
  'utf8'
)) as SigningFixture;

assert(fixture.envelopeLength === QUIP_ENVELOPE_LEN, 'Rust/TypeScript envelope sizes differ');

// The extrinsic signing rule lives in Rust (Hacken WP2 F-2026-20584); the WASM export is
// checked against the runtime-generated fixture below, after the module is loaded.
for (const fixtureCase of fixture.payloadBoundaryCases) {
  assert(
    hexToU8a(fixtureCase.signatureEnvelopeHex).length === QUIP_ENVELOPE_LEN,
    `${fixtureCase.length}-byte fixture envelope has the wrong size`
  );
}

const signedExtrinsic = hexToU8a(fixture.signedExtrinsicHex);
const compactMode = signedExtrinsic[0] & 0b11;
const compactPrefixLength = compactMode === 0
  ? 1
  : compactMode === 1
    ? 2
    : compactMode === 2
      ? 4
      : 5 + (signedExtrinsic[0] >> 2);
const signedBody = signedExtrinsic.subarray(compactPrefixLength);
const signatureOffset = 1 + 1 + 32;
const fixtureEnvelope = hexToU8a(fixture.signatureEnvelopeHex);

assert(signedBody[0] === 0x84, 'fixture extrinsic must be signed version 4');
assert(signedBody[1] === 0, 'fixture signer must use MultiAddress::Id');
assert(
  u8aToHex(signedBody.subarray(2, 34)) === fixture.accountIdHex,
  'extrinsic signer does not match the fixture account'
);
assert(
  u8aToHex(signedBody.subarray(signatureOffset, signatureOffset + QUIP_ENVELOPE_LEN)) ===
    fixture.signatureEnvelopeHex,
  'signed extrinsic does not contain the raw hybrid envelope'
);
assert(
  u8aToHex(fixtureEnvelope.subarray(0, QUIP_PUBLIC_KEY_LEN)) === fixture.publicKeyHex,
  'envelope public key differs from the fixture identity'
);

const accountId = new Uint8Array(32).fill(0x42);
const address = encodeAddress(accountId, 42);
const alternatePrefixAddress = encodeAddress(accountId, 2);
const envelope = bytesHex(QUIP_ENVELOPE_LEN, 0xab);

const requests: QuipSignRequest[] = [];
const signer = new QuipSigner({
  sign: async (request) => {
    requests.push(request);

    return envelope;
  }
});
const firstPayload = bytesHex(257, 7);
const secondPayload = bytesHex(255, 8);
const [firstResult, secondResult] = await Promise.all([
  signer.signRaw(raw(address, firstPayload)),
  signer.signRaw(raw(address, secondPayload))
]);

assert(firstResult.id < secondResult.id, 'signer result ids must follow request order');
// The signer passes the original, unhashed payload; the provider applies the hash rule.
assert(
  requests[0].kind === 'payload' && requests[0].dataHex === firstPayload,
  'payload request did not reach the provider unhashed'
);
assert(
  requests[1].kind === 'payload' && requests[1].dataHex === secondPayload,
  'short payload request did not reach the provider unchanged'
);
assert(hexToU8a(firstResult.signature).length === QUIP_ENVELOPE_LEN, 'envelope length drifted');
assert(firstResult.signature === envelope, 'signer must return the raw envelope without a variant byte');

const publicHex = bytesHex(QUIP_PUBLIC_KEY_LEN, 0x11);
const accountIdHex = u8aToHex(accountId);
const seedHex = bytesHex(32, 0x07);
let verifyResult = true;
const wasm = {
  accountIdFromPublic: async () => accountIdHex,
  publicFromSeed: async () => publicHex,
  signExtrinsicPayloadFromSeed: async () => envelope,
  signPayloadFromSeed: async () => envelope,
  verifyExtrinsicEnvelope: async (
    payloadHex: string,
    envelopeHex: string,
    actualAccountIdHex: string
  ) => verifyResult &&
    payloadHex === secondPayload &&
    envelopeHex === envelope &&
    actualAccountIdHex === accountIdHex,
  verifyEnvelope: async (
    payloadHex: string,
    envelopeHex: string,
    actualAccountIdHex: string
  ) => verifyResult &&
    payloadHex === secondPayload &&
    envelopeHex === envelope &&
    actualAccountIdHex === accountIdHex
};
const { provider } = await DevSeedProvider.fromSeeds(wasm, [{ name: 'fixture', seedHex }]);

assert(provider.hasAccount(address), 'known account was not registered');
assert(provider.hasAccount(alternatePrefixAddress), 'seed lookup must be independent of SS58 prefix');
assert(await provider.sign({ address: alternatePrefixAddress, dataHex: secondPayload, kind: 'payload' }) === envelope, 'known account did not sign');

await rejects(
  () => provider.sign({
    address: encodeAddress(new Uint8Array(32).fill(0x24), 42),
    dataHex: secondPayload,
    kind: 'payload'
  }),
  /No Quip seed registered/u
);
await rejects(
  () => provider.sign({ address: 'not-an-address', dataHex: secondPayload, kind: 'payload' }),
  /Malformed Quip SS58 address/u
);

verifyResult = false;
await rejects(
  () => provider.sign({ address, dataHex: secondPayload, kind: 'payload' }),
  /invalid signature envelope/u
);

const { provider: missingVerifyProvider } = await DevSeedProvider.fromSeeds(
  {
    accountIdFromPublic: async () => accountIdHex,
    publicFromSeed: async () => publicHex,
    signExtrinsicPayloadFromSeed: async () => envelope,
    signPayloadFromSeed: async () => envelope,
    verifyExtrinsicEnvelope: async () => true
  },
  [{ name: 'fixture', seedHex }]
);
// The raw verify is optional in the module type; a `bytes` request needs it.
await rejects(
  () => missingVerifyProvider.sign({ address, dataHex: secondPayload, kind: 'bytes' }),
  /verifyEnvelope is not available/u
);

const proto = GenericExtrinsicSignatureV4.prototype as unknown as {
  signFake: (method: unknown, address: unknown, options: unknown) => unknown;
};
const upstreamResult = { upstream: true };

proto.signFake = () => upstreamResult;
patchExtrinsicSignFake(GenericExtrinsicSignatureV4);

function fakeSignatureContext(signatureLength: number): {
  _injectSignature: (...values: unknown[]) => unknown;
  createPayload: () => unknown;
  registry: {
    createType: () => { encodedLength: number };
    createTypeUnsafe: (type: string, params: unknown[]) => unknown;
  };
} {
  return {
    _injectSignature: (...values) => values,
    createPayload: () => 'payload',
    registry: {
      createType: () => ({ encodedLength: signatureLength }),
      createTypeUnsafe: (type, params) => ({ params, type })
    }
  };
}

const standardResult = proto.signFake.call(fakeSignatureContext(65), 'method', address, {});

assert(standardResult === upstreamResult, 'non-Quip registries must retain upstream signFake behavior');

const quipResult = proto.signFake.call(
  fakeSignatureContext(QUIP_ENVELOPE_LEN),
  'method',
  address,
  {}
) as Array<{ params?: unknown[] }>;
const fakeSignature = quipResult[1].params?.[0];

assert(fakeSignature instanceof Uint8Array, 'Quip signFake did not inject signature bytes');
assert(fakeSignature.length === QUIP_ENVELOPE_LEN, 'Quip fake signature has the wrong size');

interface GeneratedWasm {
  accountIdFromPublic: (publicHex: string) => string;
  default: (input: { module_or_path: Uint8Array }) => Promise<unknown>;
  publicFromSeed: (seedHex: string) => string;
  signExtrinsicPayloadFromSeed: (seedHex: string, payloadHex: string) => string;
  signPayloadFromSeed: (seedHex: string, payloadHex: string) => string;
  verifyEnvelope: (payloadHex: string, envelopeHex: string, accountIdHex: string) => boolean;
  verifyExtrinsicEnvelope: (
    payloadHex: string,
    envelopeHex: string,
    accountIdHex: string
  ) => boolean;
}

const generatedWasm = await import(
  new URL(
    '../../../quip-transaction-crypto-wasm/quip_transaction_crypto_wasm.js',
    import.meta.url
  ).href
) as GeneratedWasm;
const wasmBytes = readFileSync(new URL(
  '../../../quip-transaction-crypto-wasm/quip_transaction_crypto_wasm_bg.wasm',
  import.meta.url
));

await generatedWasm.default({ module_or_path: wasmBytes });

const wasmPublic = generatedWasm.publicFromSeed(
  (JSON.parse(readFileSync(
    new URL('../../../../runtime/tests/fixtures/hybrid-signing.json', import.meta.url),
    'utf8'
  )) as { seedHex: string }).seedHex
);

assert(wasmPublic === fixture.publicKeyHex, 'generated WASM public key differs from Rust');
assert(
  generatedWasm.accountIdFromPublic(wasmPublic) === fixture.accountIdHex,
  'generated WASM account id differs from Rust'
);

for (const fixtureCase of fixture.payloadBoundaryCases) {
  const wasmEnvelope = generatedWasm.signPayloadFromSeed(
    (JSON.parse(readFileSync(
      new URL('../../../../runtime/tests/fixtures/hybrid-signing.json', import.meta.url),
      'utf8'
    )) as { seedHex: string }).seedHex,
    fixtureCase.messageToSignHex
  );

  assert(
    wasmEnvelope === fixtureCase.signatureEnvelopeHex,
    `${fixtureCase.length}-byte generated WASM envelope differs from Rust`
  );
  assert(
    generatedWasm.verifyEnvelope(
      fixtureCase.messageToSignHex,
      wasmEnvelope,
      fixture.accountIdHex
    ),
    `${fixtureCase.length}-byte generated WASM envelope did not verify`
  );
}


// --- Hacken WP2 F-2026-20584: the extrinsic rule in Rust ------------------------------------
{
  const fixtureSeed = (JSON.parse(readFileSync(
    new URL('../../../../runtime/tests/fixtures/hybrid-signing.json', import.meta.url),
    'utf8'
  )) as { seedHex: string }).seedHex;

  // The representative transfer and the 255/256/257-byte boundary payloads, signed with the
  // extrinsic export, equal the runtime-generated envelopes and verify under the runtime rule.
  assert(
    generatedWasm.signExtrinsicPayloadFromSeed(fixtureSeed, fixture.rawSigningPayloadHex) ===
      fixture.signatureEnvelopeHex,
    'extrinsic export differs from the runtime fixture'
  );
  for (const fixtureCase of fixture.payloadBoundaryCases) {
    const extrinsicEnvelope = generatedWasm.signExtrinsicPayloadFromSeed(
      fixtureSeed,
      fixtureCase.rawPayloadHex
    );

    assert(
      extrinsicEnvelope === fixtureCase.signatureEnvelopeHex,
      `${fixtureCase.length}-byte extrinsic envelope differs from the runtime fixture`
    );
    assert(
      generatedWasm.verifyExtrinsicEnvelope(
        fixtureCase.rawPayloadHex,
        extrinsicEnvelope,
        fixture.accountIdHex
      ),
      `${fixtureCase.length}-byte extrinsic envelope did not verify`
    );
    if (fixtureCase.length <= 256) {
      assert(
        extrinsicEnvelope === generatedWasm.signPayloadFromSeed(fixtureSeed, fixtureCase.rawPayloadHex),
        `${fixtureCase.length}-byte extrinsic signing differs from raw signing`
      );
    }
  }

  // The provider path signs and self-verifies a > 256-byte payload with the real WASM.
  const { accounts, provider: extrinsicProvider } = await DevSeedProvider.fromSeeds(
    {
      accountIdFromPublic: generatedWasm.accountIdFromPublic,
      publicFromSeed: generatedWasm.publicFromSeed,
      signExtrinsicPayloadFromSeed: generatedWasm.signExtrinsicPayloadFromSeed,
      signPayloadFromSeed: generatedWasm.signPayloadFromSeed,
      verifyEnvelope: generatedWasm.verifyEnvelope,
      verifyExtrinsicEnvelope: generatedWasm.verifyExtrinsicEnvelope
    },
    [{ name: 'fixture', seedHex: fixtureSeed }]
  );
  const longPayload = bytesHex(300, 0x33);
  const longEnvelope = await extrinsicProvider.sign({
    address: accounts[0].address,
    dataHex: longPayload,
    kind: 'payload'
  });

  assert(
    generatedWasm.verifyExtrinsicEnvelope(longPayload, longEnvelope, fixture.accountIdHex),
    'provider envelope does not verify under the runtime rule'
  );
}

// --- Hacken WP2 F-2026-20489: request kinds -------------------------------------------------

const BYTES_PREFIX = u8aToHex(new TextEncoder().encode('<Bytes>'));
const BYTES_SUFFIX = u8aToHex(new TextEncoder().encode('</Bytes>')).slice(2);
// The highest pallet index in `runtime/src/lib.rs` (`#[runtime::pallet_index(32)]`). A call's
// first byte is its pallet index, so a message starting with `<` (0x3c = 60) is never a call.
const HIGHEST_PALLET_INDEX = 32;

{
  const kindRequests: QuipSignRequest[] = [];
  const kindSigner = new QuipSigner({
    sign: async (request) => {
      kindRequests.push(request);

      return envelope;
    }
  });
  const transferPayload = fixture.rawSigningPayloadHex;

  // A `bytes` request is wrapped inside the signer and passed as `bytes`.
  await kindSigner.signRaw(raw(address, transferPayload, 'bytes'));
  const wrapped = kindRequests[0];

  assert(wrapped.kind === 'bytes', 'bytes request reached the provider as a payload');
  assert(wrapped.dataHex.startsWith(BYTES_PREFIX), 'bytes request was not wrapped');
  assert(wrapped.dataHex.endsWith(BYTES_SUFFIX), 'wrapped message must end with </Bytes>');
  assert(hexToU8a(wrapped.dataHex)[0] === 0x3c, 'wrapped message must start with 0x3c');
  assert(0x3c > HIGHEST_PALLET_INDEX, 'a pallet index reaches 0x3c: <Bytes> could be a call');
  assert(wrapped.dataHex !== transferPayload, 'bytes request passed the transaction payload through');

  // Wrapping is idempotent: an already wrapped message is passed unchanged.
  await kindSigner.signRaw(raw(address, wrapped.dataHex, 'bytes'));
  assert(kindRequests[1].dataHex === wrapped.dataHex, 'wrapping is not idempotent');

  // An Ethereum-prefixed message is wrapped too (polkadot-js's u8aWrapBytes leaves it as is,
  // starting with 0x19), so every message the provider signs starts with 0x3c.
  const ethereumMessage = u8aToHex(new Uint8Array([
    ...new TextEncoder().encode('\x19Ethereum Signed Message:\n'),
    ...hexToU8a(transferPayload)
  ]));
  await kindSigner.signRaw(raw(address, ethereumMessage, 'bytes'));
  const ethereumWrapped = kindRequests[2].dataHex;

  assert(ethereumWrapped.startsWith(BYTES_PREFIX), 'an Ethereum-prefixed message was not wrapped');
  assert(ethereumWrapped.endsWith(BYTES_SUFFIX), 'an Ethereum-prefixed message was not wrapped');
  assert(hexToU8a(ethereumWrapped)[0] === 0x3c, 'every signed message must start with 0x3c');

  // A missing or unknown type is refused.
  await rejects(
    () => kindSigner.signRaw({ address, data: transferPayload } as SignerPayloadRaw),
    /Unsupported signRaw type/u
  );
  await rejects(
    () => kindSigner.signRaw({ address, data: transferPayload, type: 'json' } as unknown as SignerPayloadRaw),
    /Unsupported signRaw type/u
  );
}

{
  // A `bytes` request is signed verbatim at any length (no 256-byte hashing).
  const signed: string[] = [];
  const extrinsicSigned: string[] = [];
  const verbatimWasm = {
    accountIdFromPublic: async () => accountIdHex,
    publicFromSeed: async () => publicHex,
    signExtrinsicPayloadFromSeed: async (_seed: string, payloadHex: string) => {
      extrinsicSigned.push(payloadHex);

      return envelope;
    },
    signPayloadFromSeed: async (_seed: string, payloadHex: string) => {
      signed.push(payloadHex);

      return envelope;
    },
    verifyEnvelope: async () => true,
    verifyExtrinsicEnvelope: async () => true
  };
  const { provider: verbatimProvider } = await DevSeedProvider.fromSeeds(
    verbatimWasm,
    [{ name: 'fixture', seedHex }]
  );
  const longMessage = u8aToHex(u8aWrapBytes(new Uint8Array(300).fill(9)));

  await verbatimProvider.sign({ address, dataHex: longMessage, kind: 'bytes' });
  assert(signed[0] === longMessage, 'a long bytes request was hashed');
  // A payload goes, unhashed, to the extrinsic export, which applies the rule in Rust.
  await verbatimProvider.sign({ address, dataHex: bytesHex(300, 9), kind: 'payload' });
  assert(extrinsicSigned[0] === bytesHex(300, 9), 'a payload did not reach the extrinsic export');
  assert(signed.length === 1, 'a payload went to the raw export');
}

{
  // End to end with the real WASM: a `bytes` request whose data is a real transfer payload
  // never yields a signature the runtime accepts for that payload; the `payload` request does.
  const seed = (JSON.parse(readFileSync(
    new URL('../../../../runtime/tests/fixtures/hybrid-signing.json', import.meta.url),
    'utf8'
  )) as { seedHex: string }).seedHex;
  const { accounts, provider: realProvider } = await DevSeedProvider.fromSeeds(
    {
      accountIdFromPublic: generatedWasm.accountIdFromPublic,
      publicFromSeed: generatedWasm.publicFromSeed,
      signExtrinsicPayloadFromSeed: generatedWasm.signExtrinsicPayloadFromSeed,
      signPayloadFromSeed: generatedWasm.signPayloadFromSeed,
      verifyEnvelope: generatedWasm.verifyEnvelope,
      verifyExtrinsicEnvelope: generatedWasm.verifyExtrinsicEnvelope
    },
    [{ name: 'fixture', seedHex: seed }]
  );
  const realSigner = new QuipSigner(realProvider);
  const transfer = fixture.rawSigningPayloadHex;
  const asBytes = await realSigner.signRaw(raw(accounts[0].address, transfer, 'bytes'));
  const asPayload = await realSigner.signRaw(raw(accounts[0].address, transfer, 'payload'));

  assert(
    !generatedWasm.verifyExtrinsicEnvelope(transfer, asBytes.signature, fixture.accountIdHex),
    'a bytes request produced a signature the runtime accepts as a transaction'
  );
  assert(
    generatedWasm.verifyExtrinsicEnvelope(transfer, asPayload.signature, fixture.accountIdHex),
    'a payload request did not produce a valid transaction signature'
  );
}


// --- Hacken WP2 F-2026-20525 part 1: short payloads are refused -----------------------------
{
  const shortSigner = new QuipSigner({ sign: async () => envelope });
  const preHash = bytesHex(32, 0x5a);
  const sealMessage = u8aToHex(new Uint8Array([
    ...new TextEncoder().encode('quip/babe-seal/v1'),
    ...hexToU8a(preHash)
  ]));

  assert(hexToU8a(sealMessage).length === 49, 'seal message must be 49 bytes');
  await rejects(() => shortSigner.signRaw(raw(address, preHash, 'payload')), /Refusing a 32-byte payload/u);
  await rejects(() => shortSigner.signRaw(raw(address, sealMessage, 'payload')), /Refusing a 49-byte payload/u);
  await rejects(() => shortSigner.signRaw(raw(address, bytesHex(64, 1), 'payload')), /Refusing a 64-byte payload/u);
  // 65 bytes is above the bound.
  await shortSigner.signRaw(raw(address, bytesHex(65, 1), 'payload'));

  // As `bytes` the seal message is wrapped (#2) and never verifies as the seal message itself.
  const seed = (JSON.parse(readFileSync(
    new URL('../../../../runtime/tests/fixtures/hybrid-signing.json', import.meta.url),
    'utf8'
  )) as { seedHex: string }).seedHex;
  const { accounts, provider: realProvider } = await DevSeedProvider.fromSeeds(
    {
      accountIdFromPublic: generatedWasm.accountIdFromPublic,
      publicFromSeed: generatedWasm.publicFromSeed,
      signExtrinsicPayloadFromSeed: generatedWasm.signExtrinsicPayloadFromSeed,
      signPayloadFromSeed: generatedWasm.signPayloadFromSeed,
      verifyEnvelope: generatedWasm.verifyEnvelope,
      verifyExtrinsicEnvelope: generatedWasm.verifyExtrinsicEnvelope
    },
    [{ name: 'fixture', seedHex: seed }]
  );
  const asBytes = await new QuipSigner(realProvider).signRaw(raw(accounts[0].address, sealMessage, 'bytes'));

  assert(
    !generatedWasm.verifyEnvelope(sealMessage, asBytes.signature, fixture.accountIdHex),
    'a bytes request produced a signature over the BABE seal message'
  );
  assert(
    !generatedWasm.verifyEnvelope(preHash, asBytes.signature, fixture.accountIdHex),
    'a bytes request produced a signature over the bare pre-hash'
  );
}

console.log('quip-signer tests passed');
