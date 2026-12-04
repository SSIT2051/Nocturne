//! Ledger and consensus errors.

/// Errors produced while validating or applying chain data.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ChainError {
    #[error("wrong chain id: expected {expected}, got {actual}")]
    WrongChainId { expected: u32, actual: u32 },
    #[error("transaction nonce mismatch: expected {expected}, got {actual}")]
    Nonce { expected: u64, actual: u64 },
    #[error("insufficient balance")]
    InsufficientBalance,
    #[error("insufficient stake")]
    InsufficientStake,
    #[error("funds are still unbonding")]
    StillUnbonding,
    #[error("account public key does not match its address")]
    KeyMismatch,
    #[error("invalid transaction signature")]
    BadSignature,
    #[error("invalid block signature")]
    BadBlockSignature,
    #[error("relay is not registered")]
    UnknownRelay,
    #[error("relay price is outside the allowed range")]
    BadRelayPrice,
    #[error("relay endpoint is invalid")]
    BadEndpoint,
    #[error("insufficient relay stake")]
    InsufficientRelayStake,
    #[error("receipt is invalid: {0}")]
    BadReceipt(String),
    #[error("receipt has already been claimed")]
    ReceiptReused,
    #[error("receipt epoch is outside the claim window")]
    ReceiptEpoch,
    #[error("receipt price does not match the relay's advertised price")]
    ReceiptPriceMismatch,
    #[error("epoch claim limit exceeded")]
    ClaimLimit,
    #[error("reward pool is empty")]
    EmptyRewardPool,
    #[error("block height is not the next height")]
    BadHeight,
    #[error("block does not extend the current head")]
    BadParent,
    #[error("block timestamp is not after the parent")]
    BadTimestamp,
    #[error("proposer is not the selected validator")]
    WrongProposer,
    #[error("proposer is not a validator")]
    NotAValidator,
    #[error("state root mismatch")]
    StateRoot,
    #[error("transaction root mismatch")]
    TxRoot,
    #[error("block fee total mismatch")]
    FeeTotal,
    #[error("block has too many transactions")]
    TooManyTransactions,
    #[error("validator double signed at height {0}")]
    DoubleSign(u64),
    #[error("finalized blocks cannot be replaced")]
    Finalized,
    #[error("genesis already initialized")]
    AlreadyInitialized,
    #[error("boost amount must be greater than zero")]
    BadBoost,
    #[error("bid is not well formed")]
    BadBid,
    #[error("value overflow")]
    Overflow,
    #[error("fee is below the base fee: required {required}, got {actual}")]
    FeeTooLow { required: u64, actual: u64 },
    #[error("escrow channel does not exist")]
    UnknownChannel,
    #[error("escrow channel is closed")]
    ChannelClosed,
    #[error("escrow channel has expired")]
    ChannelExpired,
    #[error("escrow channel is still live")]
    ChannelNotExpired,
    #[error("only the channel relay may settle")]
    NotChannelRelay,
    #[error("escrow channel is not well formed")]
    BadChannel,
    #[error("voucher is invalid: {0}")]
    BadVoucher(String),
    #[error("relay has already been slashed")]
    RelaySlashed,
    #[error("fraud proof is invalid: {0}")]
    BadFraudProof(String),
    #[error("relay region does not match the channel")]
    RegionMismatch,
    #[error("a geo probe for this relay and epoch already exists")]
    ProbeAlreadyRecorded,
    #[error("no geo probe for this relay and epoch")]
    ProbeNotFound,
    #[error("the geo probe challenge window is closed")]
    ProbeWindowClosed,
    #[error("a probe cannot be challenged by its own reporter")]
    ProbeReporterConflict,
    #[error("the challenge does not prove an unhealthy probe")]
    BadProbeChallenge,
}
