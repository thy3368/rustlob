use super::wire::*;
use crate::endpoint::INVALID;
impl ExchangeAction {
    pub fn validate(&self) -> Result<(), &'static str> {
        let len = match self {
            Self::Order(v) => v.orders.len(),
            Self::Cancel(v) => v.cancels.len(),
            Self::CancelByCloid(v) => v.cancels.len(),
            Self::BatchModify(v) => v.modifies.len(),
            Self::MultiSig(v) => {
                if matches!(v.payload.action, Self::MultiSig(_))
                    || !(1..=16).contains(&v.signatures.len())
                {
                    return Err(INVALID);
                }
                return v.payload.action.validate();
            }
            _ => 1,
        };
        (1..=1000).contains(&len).then_some(()).ok_or(INVALID)
    }
}
