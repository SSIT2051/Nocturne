export type Status = {
  chain_id: number;
  height: number;
  finalized_height: number;
  head_hash: string;
  state_root: string;
  total_supply: number;
  total_minted?: number;
  total_burned?: number;
  circulating_supply?: number;
  mintable_headroom?: number;
  total_staked: number;
  reward_pool: number;
  burned: number;
  validators: number;
  relays: number;
  channels?: number;
  next_proposer: string | null;
  mempool: number;
  base_fee?: number;
  emission_pct?: number;
  epoch?: number;
  epoch_burn?: number;
  epoch_emission?: number;
  epoch_bytes?: number;
  max_supply?: number;
};

export type Relay = {
  address: string;
  endpoint: string;
  price_per_mb: number;
  capacity_mbps: number;
  earned: number;
  registered_at: number;
  boosted?: number;
  boost_multiplier_pct?: number;
};

export type Block = {
  height: number;
  hash: string;
  parent: string;
  timestamp: number;
  proposer: string;
  txs: number;
  fee_total: number;
};

export type Account = {
  address: string;
  balance: number;
  nonce: number;
  stake: number;
  unbonding: number;
  unbonding_until: number;
  is_validator: boolean;
};

export type ConnectionState = "disconnected" | "connecting" | "connected";

export type SessionStats = {
  down: number;
  up: number;
  latency: number;
  uptime: number;
  totalDown: number;
  totalUp: number;
};

export type Sample = {
  t: number;
  down: number;
  up: number;
};
