import type { Signer, SignerResult } from '@polkadot/api/types';
import type { SignerPayloadRaw } from '@polkadot/types/types';
import type { HexString } from '@polkadot/util/types';

import {
  hexToU8a,
  U8A_WRAP_POSTFIX,
  U8A_WRAP_PREFIX,
  u8aConcatStrict,
  u8aIsWrapped,
  u8aToHex
} from '@polkadot/util';
import { decodeAddress, encodeAddress } from '@polkadot/util-crypto';

type MaybePromise<T> = T | Promise<T>;
type Unsubscribe = () => void;

let nextSignerId = 0;
let signFakePatched = false;

interface SignFakeRegistry {
  createType: (type: string) => { encodedLength: number };
  createTypeUnsafe: (type: string, params: unknown[]) => unknown;
}

interface SignFakeProto {
  registry: SignFakeRegistry;
  createPayload: (method: unknown, options: unknown) => unknown;
  _injectSignature: (signer: unknown, signature: unknown, payload: unknown) => unknown;
  signFake: (method: unknown, address: unknown, options: unknown) => unknown;
}

export const QUIP_ACCOUNT_ID_LEN = 32;
/** A root seed, which the signer splits into component seeds. */
export const QUIP_ROOT_SEED_LEN = 32;
/** The sr25519 seed followed by the FN-DSA-512 seed. */
export const QUIP_COMPONENT_SEEDS_LEN = 64;
export const QUIP_PUBLIC_KEY_LEN = 929;
export const QUIP_SIGNATURE_LEN = 731;
export const QUIP_ENVELOPE_LEN = QUIP_PUBLIC_KEY_LEN + QUIP_SIGNATURE_LEN;

function nextResultId (): number {
  nextSignerId = nextSignerId === Number.MAX_SAFE_INTEGER
    ? 1
    : nextSignerId + 1;

  return nextSignerId;
}

/** Checks a hex string and returns its byte length without decoding it. */
function validateHex (name: string, value: string, expectedLength?: number): number {
  if (!/^0x(?:[0-9a-f]{2})*$/iu.test(value)) {
    throw new Error(`${name} must be a 0x-prefixed, even-length hex string`);
  }

  const length = (value.length - 2) / 2;
  if (expectedLength !== undefined && length !== expectedLength) {
    throw new Error(`${name} must decode to ${expectedLength} bytes (got ${length})`);
  }

  return length;
}

function decodeHex (name: string, value: string, expectedLength?: number): Uint8Array {
  validateHex(name, value, expectedLength);
  return hexToU8a(value);
}

function accountIdFromAddress (address: string): string {
  if (!address || typeof address !== 'string') {
    throw new Error('Quip signer address must be a non-empty SS58 address');
  }

  let decoded: Uint8Array;

  try {
    decoded = decodeAddress(address);
  } catch (error) {
    throw new Error(`Malformed Quip SS58 address: ${(error as Error).message}`);
  }

  if (decoded.length !== QUIP_ACCOUNT_ID_LEN) {
    throw new Error(
      `Quip SS58 address must decode to ${QUIP_ACCOUNT_ID_LEN} account-id bytes (got ${decoded.length})`
    );
  }

  return u8aToHex(decoded).toLowerCase();
}

/**
 * Make polkadot-js fee estimation work with Quip's large hybrid signature.
 *
 * `tx.paymentInfo(address)` builds a dummy-signed extrinsic via
 * `GenericExtrinsicSignatureV4.signFake`, which upstream fills from a hardcoded
 * 256-byte `FAKE_SIGNATURE`. Quip's runtime signature is
 * `HybridTxSignature { public: [u8;929], signature: [u8;731] }` (1660 bytes),
 * so SCALE-decoding the 256-byte fake into that struct throws:
 *
 *   decodeU8aStruct: failed ... on public (index 1/2): [u8;929]::
 *   Expected input with 929 bytes, found 256 bytes
 *
 * This overrides `signFake` to size the fake signature from the registry's real
 * `ExtrinsicSignature` type, so fee estimation produces a correctly sized
 * extrinsic. It is idempotent and leaves the real signing path untouched.
 */
export function patchExtrinsicSignFake (
  signatureType: { prototype: unknown }
): void {
  if (signFakePatched) {
    return;
  }

  signFakePatched = true;

  const proto = signatureType.prototype as SignFakeProto;
  const upstreamSignFake = proto.signFake;

  proto.signFake = function (this: SignFakeProto, method, address, options) {
    if (!address) {
      throw new Error('Expected a valid address for signing');
    }

    let fakeLength: number;

    try {
      fakeLength = this.registry.createType('ExtrinsicSignature').encodedLength;
    } catch {
      return upstreamSignFake.call(this, method, address, options);
    }

    // This patch is installed by the opt-in Quip integration, but the Apps
    // registry can later reconnect to another chain in the same page. Preserve
    // upstream behavior unless metadata says the signature is exactly Quip's
    // fixed hybrid envelope.
    if (fakeLength !== QUIP_ENVELOPE_LEN) {
      return upstreamSignFake.call(this, method, address, options);
    }

    const payload = this.createPayload(method, options);
    const fake = new Uint8Array(fakeLength).fill(1);

    return this._injectSignature(
      this.registry.createTypeUnsafe('Address', [address]),
      this.registry.createTypeUnsafe('ExtrinsicSignature', [fake]),
      payload
    );
  };
}

export interface QuipWasmCrypto {
  accountIdFromPublic: (publicHex: string) => MaybePromise<string>;
  publicFromSeed: (seedHex: string) => MaybePromise<string>;
  seedFromMnemonic?: (secretUri: string) => MaybePromise<string>;
  /** Raw-message signing: signs the bytes as given. */
  signPayloadFromSeed: (seedHex: string, payloadHex: string) => MaybePromise<string>;
  /** Extrinsic signing: applies the runtime's rule (blake2-256 above 256 bytes) in Rust. */
  signExtrinsicPayloadFromSeed: (seedHex: string, payloadHex: string) => MaybePromise<string>;
  verifyExtrinsicEnvelope: (
    payloadHex: string,
    envelopeHex: string,
    accountIdHex: string
  ) => MaybePromise<boolean>;
  verifyEnvelope?: (
    payloadHex: string,
    envelopeHex: string,
    accountIdHex: string
  ) => MaybePromise<boolean>;
}

/**
 * What a signing request is (Hacken WP2 F-2026-20489):
 * - `payload`: a SCALE-encoded extrinsic payload. The provider applies the runtime's signing
 *   rule (`blake2_256` above 256 bytes) before signing.
 * - `bytes`: a message the signer has already wrapped as `<Bytes>…</Bytes>`. The provider signs
 *   it verbatim, at any length.
 */
export type QuipSignRequestKind = 'payload' | 'bytes';

export interface QuipSignRequest {
  address: string;
  kind: QuipSignRequestKind;
  /** The original, unhashed request data (hex). Hashing, if any, happens in the provider. */
  dataHex: string;
}

export interface QuipSecretProvider {
  sign: (request: QuipSignRequest) => Promise<string>;
}

export interface QuipInjectedAccount {
  address: string;
  genesisHash?: string | null;
  name?: string;
  type?: string;
}

export interface QuipSeedAccountInput {
  name: string;
  seedHex: string;
  genesisHash?: string | null;
}

export interface QuipMnemonicAccountInput {
  name: string;
  /**
   * An English BIP39 phrase, optionally followed by `///<password>`, or a
   * `0x`-prefixed hex root seed (64 digits) or component seeds (128 digits).
   * Derivation junctions are not supported.
   */
  mnemonic: string;
  genesisHash?: string | null;
}

export interface QuipSeedAccount extends QuipInjectedAccount {
  accountIdHex: string;
  publicHex: string;
}

export interface QuipInjectedAccounts {
  get: () => Promise<QuipInjectedAccount[]>;
  subscribe: (cb: (accounts: QuipInjectedAccount[]) => void) => Unsubscribe;
}

export interface QuipInjectedExtension {
  accounts: QuipInjectedAccounts;
  signer: Signer;
}

export interface QuipInjectedProvider {
  version: string;
  enable: (origin: string) => Promise<QuipInjectedExtension>;
}

export interface QuipInjectionOptions {
  accounts: QuipInjectedAccount[];
  signer: Signer;
  version?: string;
}

interface InjectedWeb3Global {
  injectedWeb3?: Record<string, QuipInjectedProvider>;
}

/**
 * A `payload` request of this many bytes or fewer is refused (normative, Hacken WP2
 * F-2026-20525). Every real signed payload is longer: the minimum, a 2-byte call, is 79 bytes
 * on this runtime (implicit extension data; a 3-byte `remark` gives 80, pinned by a runtime
 * test).
 * Shorter data is something else: a 32-byte hash, a 36-byte proof of possession or a 49-byte
 * BABE seal message, and signing it as a payload could forge a seal or an equivocation.
 */
export const MAX_REFUSED_PAYLOAD_LEN = 64;

/**
 * Wraps a message as `<Bytes>…</Bytes>`, unless it is already `<Bytes>`-wrapped (idempotent).
 * Unlike polkadot-js's `u8aWrapBytes`, an Ethereum-prefixed message (`\x19Ethereum Signed
 * Message:\n…`) is wrapped too, so every message the provider signs starts with `<` (0x3c).
 */
function wrapMessage (data: Uint8Array): Uint8Array {
  return u8aIsWrapped(data, false)
    ? data
    : u8aConcatStrict([U8A_WRAP_PREFIX, data, U8A_WRAP_POSTFIX]);
}

export class QuipSigner implements Signer {
  readonly #provider: QuipSecretProvider;

  public constructor(provider: QuipSecretProvider) {
    this.#provider = provider;
  }

  // Implemented as `signRaw` (not `signPayload`) on purpose: polkadot-js hands
  // `signRaw` the fully SCALE-encoded payload bytes via `toRaw()`, so the signer
  // needs no metadata-aware registry to reconstruct them. `SignerPayloadJSON`
  // has no raw-bytes field, so a `signPayload` implementation cannot sign
  // without rebuilding the payload from a registry.
  //
  // `type` decides what is signed (Hacken WP2 F-2026-20489): `payload` follows the extrinsic
  // rule; `bytes` (a message) is wrapped here as `<Bytes>…</Bytes>` (`wrapMessage`: idempotent
  // for `<Bytes>` input, and an Ethereum-prefixed message is wrapped too) and signed verbatim,
  // so a message request can never produce a transaction signature. A missing or unknown
  // `type` is refused.
  public async signRaw ({ address, data, type }: SignerPayloadRaw): Promise<SignerResult> {
    const id = nextResultId();
    accountIdFromAddress(address);
    decodeHex('raw signing payload', data);

    let request: QuipSignRequest;

    if (type === 'payload') {
      const length = hexToU8a(data).length;

      if (length <= MAX_REFUSED_PAYLOAD_LEN) {
        throw new Error(
          `Refusing a ${length}-byte payload: a transaction payload is longer than ` +
          `${MAX_REFUSED_PAYLOAD_LEN} bytes`
        );
      }

      request = { address, dataHex: data, kind: 'payload' };
    } else if (type === 'bytes') {
      request = { address, dataHex: u8aToHex(wrapMessage(hexToU8a(data))), kind: 'bytes' };
    } else {
      throw new Error(`Unsupported signRaw type ${String(type)}: expected 'payload' or 'bytes'`);
    }

    const signature = await this.#provider.sign(request);
    decodeHex('hybrid signature envelope', signature, QUIP_ENVELOPE_LEN);

    return {
      id,
      signature: signature as HexString
    };
  }
}

export class DevSeedProvider implements QuipSecretProvider {
  // Keyed by account-id hex (not the SS58 address) so lookups are independent
  // of the ss58 prefix the chain re-encodes signer addresses with.
  readonly #seedsByAccountId = new Map<string, string>();
  readonly #wasm: QuipWasmCrypto;
  readonly #ss58Format: number;

  private constructor(wasm: QuipWasmCrypto, ss58Format: number) {
    this.#wasm = wasm;
    this.#ss58Format = ss58Format;
  }

  public static async fromSeeds(
    wasm: QuipWasmCrypto,
    inputs: QuipSeedAccountInput[],
    ss58Format = 42
  ): Promise<{ accounts: QuipSeedAccount[]; provider: DevSeedProvider }> {
    const provider = new DevSeedProvider(wasm, ss58Format);
    const accounts = await Promise.all(
      inputs.map(({ genesisHash = null, name, seedHex }) =>
        provider.importSeed(name, seedHex, genesisHash)
      )
    );

    return { accounts, provider };
  }

  /**
   * Builds a provider from BIP39 mnemonics (or `0x` seed hex) by deriving each
   * account's component seeds with the WASM module. The derivation matches substrate's
   * `Pair::from_phrase`, so imported accounts resolve to the same addresses the
   * runtime recognizes.
   */
  public static async fromMnemonics(
    wasm: QuipWasmCrypto,
    inputs: QuipMnemonicAccountInput[],
    ss58Format = 42
  ): Promise<{ accounts: QuipSeedAccount[]; provider: DevSeedProvider }> {
    const provider = new DevSeedProvider(wasm, ss58Format);
    const accounts = await Promise.all(
      inputs.map(({ genesisHash = null, mnemonic, name }) =>
        provider.importMnemonic(name, mnemonic, genesisHash)
      )
    );

    return { accounts, provider };
  }

  /** Registers a root seed or component seeds and returns the derived Quip account. */
  public async importSeed (
    name: string,
    seedHex: string,
    genesisHash: string | null = null
  ): Promise<QuipSeedAccount> {
    const seedLength = validateHex('seed', seedHex);

    if (seedLength !== QUIP_ROOT_SEED_LEN && seedLength !== QUIP_COMPONENT_SEEDS_LEN) {
      throw new Error(
        `seed must decode to ${QUIP_ROOT_SEED_LEN} or ${QUIP_COMPONENT_SEEDS_LEN} bytes (got ${seedLength})`
      );
    }

    const publicHex = await this.#wasm.publicFromSeed(seedHex);
    decodeHex('H4 public key', publicHex, QUIP_PUBLIC_KEY_LEN);

    const accountIdHex = await this.#wasm.accountIdFromPublic(publicHex);
    const accountId = decodeHex('Quip account id', accountIdHex, QUIP_ACCOUNT_ID_LEN);
    const normalizedAccountId = u8aToHex(accountId).toLowerCase();
    const address = encodeAddress(accountId, this.#ss58Format);

    this.#seedsByAccountId.set(normalizedAccountId, seedHex);

    return { accountIdHex: normalizedAccountId, address, genesisHash, name, publicHex };
  }

  /**
   * Derives component seeds from a BIP39 phrase (or `0x` seed hex), registers it,
   * and returns the derived Quip account. Suitable for runtime account import.
   */
  public async importMnemonic (
    name: string,
    mnemonic: string,
    genesisHash: string | null = null
  ): Promise<QuipSeedAccount> {
    if (!this.#wasm.seedFromMnemonic) {
      throw new Error('seedFromMnemonic is not available in the supplied Quip WASM module');
    }

    const seedHex = await this.#wasm.seedFromMnemonic(mnemonic);

    return this.importSeed(name, seedHex, genesisHash);
  }

  /**
   * Signs a request: a `payload` with the WASM extrinsic export (the runtime's rule, applied
   * once, in Rust; Hacken WP2 F-2026-20584), `bytes` verbatim with the raw export. The
   * self-check verifies the envelope with the matching verify.
   */
  public async sign({ address, dataHex, kind }: QuipSignRequest): Promise<string> {
    const accountIdHex = accountIdFromAddress(address);
    decodeHex('request data', dataHex);

    if (kind !== 'payload' && kind !== 'bytes') {
      throw new Error(`Unsupported sign request kind ${String(kind)}`);
    }

    const seedHex = this.#seedsByAccountId.get(accountIdHex);

    if (!seedHex) {
      throw new Error(`No Quip seed registered for ${address}`);
    }

    let envelopeHex: string;
    let isValid: boolean;

    if (kind === 'payload') {
      envelopeHex = await this.#wasm.signExtrinsicPayloadFromSeed(seedHex, dataHex);
      decodeHex('hybrid signature envelope', envelopeHex, QUIP_ENVELOPE_LEN);
      isValid = await this.#wasm.verifyExtrinsicEnvelope(dataHex, envelopeHex, accountIdHex);
    } else {
      if (!this.#wasm.verifyEnvelope) {
        throw new Error('verifyEnvelope is not available in the supplied Quip WASM module');
      }

      envelopeHex = await this.#wasm.signPayloadFromSeed(seedHex, dataHex);
      decodeHex('hybrid signature envelope', envelopeHex, QUIP_ENVELOPE_LEN);
      isValid = await this.#wasm.verifyEnvelope(dataHex, envelopeHex, accountIdHex);
    }

    if (!isValid) {
      throw new Error(`Quip WASM returned an invalid signature envelope for ${address}`);
    }

    return envelopeHex;
  }

  public hasAccount(address: string): boolean {
    try {
      return this.#seedsByAccountId.has(accountIdFromAddress(address));
    } catch {
      return false;
    }
  }
}

export function createInjectedQuipProvider({
  accounts,
  signer,
  version = '0.1.0'
}: QuipInjectionOptions): QuipInjectedProvider {
  const injectedAccounts = accounts.map((account) => ({ ...account }));

  return {
    version,
    enable: async (_origin: string): Promise<QuipInjectedExtension> => ({
      accounts: {
        get: async () => injectedAccounts,
        subscribe: (cb): Unsubscribe => {
          cb(injectedAccounts);

          return () => undefined;
        }
      },
      signer
    })
  };
}

export function injectQuip(options: QuipInjectionOptions): void {
  const root = globalThis as typeof globalThis & InjectedWeb3Global;

  root.injectedWeb3 = {
    ...root.injectedWeb3,
    quip: createInjectedQuipProvider(options)
  };
}

