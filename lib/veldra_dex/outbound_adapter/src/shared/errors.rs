use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StoreError {
    #[error("store unavailable")]
    StoreUnavailable,
    #[error("invalid persisted balance: {0}")]
    InvalidBalance(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlaceOrderOutboundError {
    #[error("raft error: {0}")]
    Raft(String),
    #[error("balance not found")]
    BalanceNotFound,
    #[error("spot order not found")]
    OrderNotFound,
    #[error("market rules not found")]
    MarketRulesNotFound,
    #[error("failed to decode replayable event")]
    EventDecodeFailed,
    #[error("outbound sequence overflow")]
    SequenceOverflow,
    #[error("broker publish failed")]
    BrokerPublishFailed,
    #[error("unsupported spot order Internet branch")]
    UnsupportedCommandBranch,
    #[error("failed to build spot order v2 given state: {0}")]
    BuildSpotOrderV2State(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DepositQuoteOutboundError {
    #[error("balance not found")]
    BalanceNotFound,
    #[error("failed to decode replayable event")]
    EventDecodeFailed,
    #[error(transparent)]
    Store(#[from] StoreError),
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum WithdrawQuoteOutboundError {
    #[error("balance not found")]
    BalanceNotFound,
    #[error("failed to decode replayable event")]
    EventDecodeFailed,
    #[error(transparent)]
    Store(#[from] StoreError),
}
