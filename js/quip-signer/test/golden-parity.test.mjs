// Golden parity for the browser signer's wasm build, through the real wasm
// exports rather than mocks: the H4 golden vectors that
// transaction-crypto-core and the Python signer are gated on.
// Needs the wasm module built first (`make wasm-signer`), as CI does.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import initWasm, * as wasm from '../../quip-transaction-crypto-wasm/quip_transaction_crypto_wasm.js';

const repo = new URL('../../../', import.meta.url);
const read = (path) => readFileSync(new URL(path, repo));

await initWasm({
  module_or_path: read('js/quip-transaction-crypto-wasm/quip_transaction_crypto_wasm_bg.wasm')
});

const bare = (hex) => hex.replace(/^0x/u, '');

// The browser signer accepts only what the node accepts. These forms were
// accepted before (an uppercase 0X seed; a ///password after a seed, which was
// ignored; a tab, a no-break space, a line break or a ligature in the phrase);
// the node refuses every one. transaction-crypto-core checks the full list.
const ROOT_HEX = '2a'.repeat(32);
const PHRASE = 'bottom drive obey lake curtain smoke basket hold race lonely fit walk';
const refused = [
  `0X${ROOT_HEX}`,
  `0x${ROOT_HEX}///`,
  `0x${ROOT_HEX}///pw`,
  `${PHRASE}///pw\nx`,
  PHRASE.replace(' ', '\t'),
  PHRASE.replace(' ', '\u00a0'),
  `${PHRASE}\n`,
  `\ufeff${PHRASE}`,
  PHRASE.replace('fit', '\ufb01t'),
  '',
  '//Alice'
];
for (const uri of refused) {
  assert.throws(() => wasm.seedFromMnemonic(uri), undefined, JSON.stringify(uri));
}

// H4 golden vectors (crates/transaction-crypto-core/tests/golden_vectors.txt).
const vectors = Object.fromEntries(
  read('crates/transaction-crypto-core/tests/golden_vectors.txt')
    .toString()
    .split('\n')
    .filter((line) => line.trim())
    .map((line) => line.trim().split('=', 2))
);
const TEST_PHRASE = 'bottom drive obey lake curtain smoke basket hold race lonely fit walk';
const seeds = {
  seed_01: '01'.repeat(32),
  seed_07: '07'.repeat(32),
  seed_09: '09'.repeat(32),
  seed_11: '0b'.repeat(32), // [11u8; 32]
  bip39: bare(wasm.seedFromMnemonic(TEST_PHRASE)),
  bip39_pw: bare(wasm.seedFromMnemonic(`${TEST_PHRASE}///hunter2`))
};
for (const [name, seed] of Object.entries(seeds)) {
  assert.equal(seed, vectors[`${name}_seed`], `${name}: seed`);
  assert.equal(bare(wasm.publicFromSeed(`0x${seed}`)), vectors[`${name}_public`], `${name}: public`);
}
const messages = {
  msg_quip: Buffer.from('quip-message'),
  msg_empty: Buffer.alloc(0),
  msg_fixture: Buffer.from('quip-signer-fixture')
};
for (const name of ['seed_07', 'bip39']) {
  for (const [messageName, message] of Object.entries(messages)) {
    const envelope = wasm.signPayloadFromSeed(`0x${seeds[name]}`, `0x${message.toString('hex')}`);
    assert.equal(bare(envelope), vectors[`${name}_${messageName}_envelope`], `${name}/${messageName}`);
  }
}

console.log(`golden parity passed (${refused.length} refused secret URIs, ${Object.keys(seeds).length} golden seeds)`);
