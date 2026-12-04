import type { Account, Block, Relay, Status } from "./types";

/**
 * Deterministic sample data.
 *
 * The interface must render identically on the server and the client, so this
 * data is a pure function of an integer tick rather than `Math.random()`.
 */
const ALPHABET = "abcdefghijklmnopqrstuvwxyz234567";

function noise(seed: number): number {
  const x = Math.sin(seed * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
}

function fakeAddress(seed: number): string {
  let out = "noct1";
  for (let i = 0; i < 38; i += 1) {
    out += ALPHABET[Math.floor(noise(seed + i * 1.618) * 32)];
  }
  return out;
}

/** Fixed "now" for sample data so server and client render identically. */
export const DEMO_NOW = 1_796_256_000;

function fakeHash(seed: number): string {
  let out = "";
  for (let i = 0; i < 64; i += 1) {
    out += "0123456789abcdef"[Math.floor(noise(seed + i * 2.414) * 16)];
  }
  return out;
}

const RELAY_SEEDS = [
  { city: "Frankfurt", country: "DE", endpoint: "fra-01.nocturne.network:9000", price: 120, capacity: 2_400 },
  { city: "Amsterdam", country: "NL", endpoint: "ams-02.nocturne.network:9000", price: 95, capacity: 1_800 },
  { city: "Tokyo", country: "JP", endpoint: "tyo-01.nocturne.network:9000", price: 210, capacity: 3_200 },
  { city: "Singapore", country: "SG", endpoint: "sin-03.nocturne.network:9000", price: 180, capacity: 2_800 },
  { city: "Toronto", country: "CA", endpoint: "yyz-01.nocturne.network:9000", price: 140, capacity: 1_600 },
  { city: "São Paulo", country: "BR", endpoint: "gru-02.nocturne.network:9000", price: 165, capacity: 1_200 },
  { city: "Sydney", country: "AU", endpoint: "syd-01.nocturne.network:9000", price: 190, capacity: 1_400 },
  { city: "Reykjavík", country: "IS", endpoint: "kef-01.nocturne.network:9000", price: 150, capacity: 900 },
];

export function demoRelays(): Relay[] {
  return RELAY_SEEDS.map((relay, index) => ({
    address: fakeAddress(index * 37 + 5),
    endpoint: relay.endpoint,
    price_per_mb: relay.price,
    capacity_mbps: relay.capacity,
    region: relay.country === "SG" ? "SG" : relay.country === "DE" || relay.country === "NL" || relay.country === "IS" ? "EU" : "global",
    earned: Math.floor(noise(index * 91 + 3) * 420_000 * 100_000_000),
    registered_at: DEMO_NOW - 86_400 * (index + 3),
  }));
}

export function demoStatus(tick = 0): Status {
  const height = 128_450 + tick * 3;
  return {
    chain_id: 1313817428,
    height,
    finalized_height: height - 2,
    head_hash: fakeHash(tick + 1),
    state_root: fakeHash(tick + 99),
    total_supply: 16_905_000_000_000,
    total_minted: 16_905_000_000_000,
    total_burned: 124_500_000,
    circulating_supply: 16_780_500_000_000,
    mintable_headroom: 83_095_000_000_000,
    total_staked: 15_500_000_000_000,
    reward_pool: 8_420_000_000 + tick * 1_000_000_000,
    burned: 124_500_000,
    validators: 42,
    relays: RELAY_SEEDS.length,
    channels: 18,
    next_proposer: fakeAddress(tick + 7),
    mempool: 2 + (tick % 5),
    base_fee: 1,
    emission_pct: 125,
    epoch: 178,
    epoch_burn: 42_000_000,
    epoch_emission: 52_500_000,
    epoch_bytes: 812_000_000_000,
    max_supply: 100_000_000_000_000_000,
  };
}

export function demoBlocks(tick = 0, now = DEMO_NOW): Block[] {
  const head = 128_450 + tick * 3;
  return Array.from({ length: 14 }, (_, index) => {
    const height = head - index;
    return {
      height,
      hash: fakeHash(height),
      parent: fakeHash(height - 1),
      timestamp: now - index * 12,
      proposer: fakeAddress(height * 3),
      txs: Math.floor(noise(height) * 9),
      fee_total: Math.floor(noise(height + 5) * 4_000_000),
    };
  });
}

export function demoAccount(): Account {
  return {
    address: "noct1q9v4x7m2k8s5d3f6g1h0j4l2n8p6r3t5w7y9z",
    balance: 1_284_500_000_000,
    nonce: 412,
    stake: 25_000_000_000_000,
    unbonding: 0,
    unbonding_until: 0,
    is_validator: true,
  };
}

export function demoReceipts(now = DEMO_NOW) {
  return Array.from({ length: 6 }, (_, index) => ({
    id: fakeHash(index * 13 + 2).slice(0, 16),
    relay: RELAY_SEEDS[index % RELAY_SEEDS.length].city,
    bytes: 180_000_000 + Math.floor(noise(index) * 640_000_000),
    amount: 900 + Math.floor(noise(index + 4) * 3_200),
    at: now - 600 - index * 3_400,
  }));
}
