use common_entity::fsm_v2::Fsm;
use common_entity::{Entity, EntityError, EntityFieldChange, ReplayableDomainEvent, TrackDiff};
use rust_decimal::Decimal;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use thiserror::Error;

use crate::support::concat3;

const BALANCE_V2_ENTITY_TYPE: u8 = 12;
const MAX_PARTY_ID_LEN: usize = 42;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InlinePartyId {
    bytes: [u8; MAX_PARTY_ID_LEN],
    len: u8,
}

impl InlinePartyId {
    fn new(value: &str) -> Result<Self, BalanceV2Error> {
        let len = value.len();
        if len > MAX_PARTY_ID_LEN {
            return Err(BalanceV2Error::PartyIdTooLong {
                length: len,
                max: MAX_PARTY_ID_LEN,
            });
        }

        let mut bytes = [0; MAX_PARTY_ID_LEN];
        bytes[..len].copy_from_slice(value.as_bytes());
        Ok(Self {
            bytes,
            len: len as u8,
        })
    }

    fn as_str(&self) -> &str {
        // 仅能通过已验证 UTF-8 的 `str` 构造，且后续不暴露可变字节视图。
        unsafe { std::str::from_utf8_unchecked(&self.bytes[..usize::from(self.len)]) }
    }
}

impl std::fmt::Display for InlinePartyId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl Serialize for InlinePartyId {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for InlinePartyId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        Self::new(&value).map_err(de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BalanceV2Error {
    #[error("party id is {length} bytes, exceeding the maximum of {max} bytes")]
    PartyIdTooLong { length: usize, max: usize },
    #[error("replay projection failed: {0}")]
    Replay(#[from] EntityError),
    #[error("balance amount must be greater than zero")]
    InvalidAmount,
    #[error("available balance is insufficient")]
    InsufficientAvailableBalance,
    #[error("frozen balance is insufficient")]
    InsufficientFrozenBalance,
    #[error("balance is closed")]
    BalanceClosed,
    #[error("arithmetic overflow while deriving balance transition")]
    ArithmeticOverflow,
    #[error("balance cannot be closed while available or frozen funds remain")]
    CannotCloseNonZeroBalance,
    #[error("incoming lsn {incoming_lsn} is older than current lsn {current_lsn}")]
    StaleLsn { incoming_lsn: u64, current_lsn: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BalanceV2Status {
    #[default]
    Open,
    Closed,
}
impl BalanceV2Status {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum BalanceV2Command {
    Freeze {
        amount: Decimal,
    },
    UnfreezeAndPay {
        unfreeze_amount: Decimal,
        payment_amount: Decimal,
    },
    ///todo DebitFrozen应该没有用
    DebitFrozen {
        amount: Decimal,
    },
    CreditAvailable {
        amount: Decimal,
    },
    DebitAvailable {
        amount: Decimal,
    },
    Close,
}

/// 可变余额实体，同时承载稳定身份、生命周期和 replay 字段。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceV2 {
    party_id: InlinePartyId,
    account_id: u64,
    coin_idx: u64,
    available: Decimal,
    frozen: Decimal,
    status: BalanceV2Status,
    lsn: u64,
    command_index: u32,
    created_at: u64,
    updated_at: u64,
}
impl BalanceV2 {
    pub fn with_position(mut self, lsn: u64, command_index: u32) -> Self {
        self.lsn = lsn;
        self.command_index = command_index;
        self
    }
    /// 返回账户与币种组成的稳定业务身份。
    pub fn business_entity_id(&self) -> String {
        concat3(
            &self.account_id.to_string(),
            ":",
            &self.coin_idx.to_string(),
        )
    }
    pub fn belongs_to_account(&self, account_id: u64) -> bool {
        self.account_id == account_id
    }
    pub fn is_coin(&self, coin_idx: u64) -> bool {
        self.coin_idx == coin_idx
    }
    pub fn total(&self) -> Option<Decimal> {
        self.available.checked_add(self.frozen)
    }
    pub fn party_id(&self) -> &str {
        self.party_id.as_str()
    }
    pub fn account_id(&self) -> u64 {
        self.account_id
    }
    pub fn coin_idx(&self) -> u64 {
        self.coin_idx
    }
    pub fn available(&self) -> Decimal {
        self.available
    }
    pub fn frozen(&self) -> Decimal {
        self.frozen
    }
    pub fn position(&self) -> (u64, u32) {
        (self.lsn, self.command_index)
    }
    pub fn version(&self) -> u64 {
        self.lsn
    }
    pub fn created_at(&self) -> u64 {
        self.created_at
    }
    pub fn updated_at(&self) -> u64 {
        self.updated_at
    }
    pub fn status(&self) -> BalanceV2Status {
        self.status
    }
}

impl BalanceV2 {
    pub fn new<P, A, F>(
        party_id: P,
        account_id: u64,
        coin_idx: u64,
        available: A,
        frozen: F,
        lsn: u64,
        created_at: u64,
    ) -> Result<Self, BalanceV2Error>
    where
        P: AsRef<str>,
        A: Into<Decimal>,
        F: Into<Decimal>,
    {
        Ok(Self {
            party_id: InlinePartyId::new(party_id.as_ref())?,
            account_id,
            coin_idx,
            available: available.into(),
            frozen: frozen.into(),
            status: BalanceV2Status::Open,
            lsn,
            command_index: 0,
            created_at,
            updated_at: created_at,
        })
    }
}

impl common_entity::fsm_v2::FsmKernel for BalanceV2 {
    type Command = BalanceV2Command;
    type Error = BalanceV2Error;

    fn derive_transition_into_unchecked(
        &self,
        metadata: &common_entity::LogEntryMetadata,
        command: Self::Command,
        after: &mut Self,
    ) -> Result<(), Self::Error> {
        let position = (metadata.lsn(), metadata.command_index());
        let logical_ts = metadata.logical_ts();
        if self.status() == BalanceV2Status::Closed {
            return Err(BalanceV2Error::BalanceClosed);
        }
        if position < (self.lsn, self.command_index) {
            return Err(BalanceV2Error::StaleLsn {
                incoming_lsn: position.0,
                current_lsn: self.lsn,
            });
        }
        let (available, frozen, status) = match command {
            BalanceV2Command::Freeze { amount } => {
                positive(amount)?;
                if self.available() < amount {
                    return Err(BalanceV2Error::InsufficientAvailableBalance);
                };
                (
                    checked_sub(self.available(), amount)?,
                    checked_add(self.frozen(), amount)?,
                    self.status(),
                )
            }
            BalanceV2Command::UnfreezeAndPay {
                unfreeze_amount,
                payment_amount,
            } => {
                positive(unfreeze_amount)?;
                if payment_amount < Decimal::ZERO {
                    return Err(BalanceV2Error::InvalidAmount);
                }
                let consumed = checked_add(unfreeze_amount, payment_amount)?;
                if self.frozen() < consumed {
                    return Err(BalanceV2Error::InsufficientFrozenBalance);
                };
                (
                    checked_add(self.available(), unfreeze_amount)?,
                    checked_sub(self.frozen(), consumed)?,
                    self.status(),
                )
            }
            BalanceV2Command::DebitFrozen { amount } => {
                positive(amount)?;
                if self.frozen() < amount {
                    return Err(BalanceV2Error::InsufficientFrozenBalance);
                };
                (
                    self.available(),
                    checked_sub(self.frozen(), amount)?,
                    self.status(),
                )
            }
            BalanceV2Command::CreditAvailable { amount } => {
                positive(amount)?;
                (
                    checked_add(self.available(), amount)?,
                    self.frozen(),
                    self.status(),
                )
            }
            BalanceV2Command::DebitAvailable { amount } => {
                positive(amount)?;
                if self.available() < amount {
                    return Err(BalanceV2Error::InsufficientAvailableBalance);
                };
                (
                    checked_sub(self.available(), amount)?,
                    self.frozen(),
                    self.status(),
                )
            }
            BalanceV2Command::Close => {
                if self.available() != Decimal::ZERO || self.frozen() != Decimal::ZERO {
                    return Err(BalanceV2Error::CannotCloseNonZeroBalance);
                };
                (self.available(), self.frozen(), BalanceV2Status::Closed)
            }
        };
        after.party_id = self.party_id;
        after.account_id = self.account_id;
        after.coin_idx = self.coin_idx;
        after.available = available;
        after.frozen = frozen;
        after.status = status;
        after.lsn = position.0;
        after.command_index = position.1;
        after.created_at = self.created_at;
        after.updated_at = logical_ts;
        Ok(())
    }

    fn event_type(command: &Self::Command) -> u8 {
        match command {
            BalanceV2Command::Freeze { .. } => 1,
            BalanceV2Command::UnfreezeAndPay { .. } => 2,
            BalanceV2Command::DebitFrozen { .. } => 3,
            BalanceV2Command::CreditAvailable { .. } => 4,
            BalanceV2Command::DebitAvailable { .. } => 5,
            BalanceV2Command::Close => 6,
        }
    }
}
fn positive(amount: Decimal) -> Result<(), BalanceV2Error> {
    if amount <= Decimal::ZERO {
        Err(BalanceV2Error::InvalidAmount)
    } else {
        Ok(())
    }
}
fn checked_add(a: Decimal, b: Decimal) -> Result<Decimal, BalanceV2Error> {
    a.checked_add(b).ok_or(BalanceV2Error::ArithmeticOverflow)
}
fn checked_sub(a: Decimal, b: Decimal) -> Result<Decimal, BalanceV2Error> {
    a.checked_sub(b).ok_or(BalanceV2Error::ArithmeticOverflow)
}

impl TrackDiff for BalanceV2 {
    const MAX_FIELD_CHANGES: usize = 8;

    fn created_field_changes(&self) -> Vec<EntityFieldChange> {
        vec![
            EntityFieldChange::new("party_id", "", self.party_id.to_string()),
            change("account_id", "", self.account_id),
            change("coin_idx", "", self.coin_idx),
            EntityFieldChange::new("available", "", self.available.to_string()),
            EntityFieldChange::new("frozen", "", self.frozen.to_string()),
            EntityFieldChange::new("status", "", self.status.as_str()),
            change("created_at", "", self.created_at),
            change("updated_at", "", self.updated_at),
        ]
    }
    fn diff(&self, o: &Self) -> Vec<EntityFieldChange> {
        let f = [
            (
                "party_id",
                self.party_id.to_string(),
                o.party_id.to_string(),
            ),
            (
                "account_id",
                self.account_id.to_string(),
                o.account_id.to_string(),
            ),
            (
                "coin_idx",
                self.coin_idx.to_string(),
                o.coin_idx.to_string(),
            ),
            (
                "available",
                self.available.to_string(),
                o.available.to_string(),
            ),
            ("frozen", self.frozen.to_string(), o.frozen.to_string()),
            (
                "status",
                self.status.as_str().into(),
                o.status.as_str().into(),
            ),
            (
                "created_at",
                self.created_at.to_string(),
                o.created_at.to_string(),
            ),
            (
                "updated_at",
                self.updated_at.to_string(),
                o.updated_at.to_string(),
            ),
        ];
        f.into_iter()
            .filter(|(_, a, b)| a != b)
            .map(|(n, a, b)| EntityFieldChange::new(n, a, b))
            .collect()
    }
    fn track_update_event_from_into(
        &self,
        old: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEvent,
    ) -> Result<(), common_entity::EntityError> {
        common_entity::prepare_update_event(self, old, metadata, event)?;
        let changes = &mut event.field_changes;
        common_entity::push_replay_display_change(
            changes,
            "party_id",
            &old.party_id,
            &self.party_id,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "account_id",
            &old.account_id,
            &self.account_id,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "coin_idx",
            &old.coin_idx,
            &self.coin_idx,
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "available",
            &old.available,
            &self.available,
            0,
        );
        common_entity::push_replay_display_change(changes, "frozen", &old.frozen, &self.frozen, 0);
        common_entity::push_replay_display_change(
            changes,
            "status",
            &old.status.as_str(),
            &self.status.as_str(),
            0,
        );
        common_entity::push_replay_display_change(
            changes,
            "created_at",
            &old.created_at,
            &self.created_at,
            1,
        );
        common_entity::push_replay_display_change(
            changes,
            "updated_at",
            &old.updated_at,
            &self.updated_at,
            1,
        );
        common_entity::finish_update_event::<Self>(event)
    }
}
fn change(name: &'static str, before: &str, after: u64) -> EntityFieldChange {
    EntityFieldChange::new(name, before, after.to_string())
}
impl BalanceV2 {
    pub fn partition(&self) -> u8 {
        (self.account_id % 256) as u8
    }
}
impl Entity for BalanceV2 {
    fn entity_id(&self) -> u64 {
        common_entity::stable_formatted_entity_id(format_args!(
            "{}:{}",
            self.account_id, self.coin_idx
        ))
    }

    fn owner_id(&self) -> String {
        todo!()
    }

    fn op_id(&self) -> String {
        todo!()
    }

    fn created_at(&self) -> u64 {
        todo!()
    }

    fn updated_at(&self) -> u64 {
        todo!()
    }

    fn is_derived() -> bool {
        true
    }
    fn entity_type() -> u8 {
        BALANCE_V2_ENTITY_TYPE
    }
    fn lsn(&self) -> u64 {
        self.lsn
    }
    fn command_index(&self) -> u32 {
        self.command_index
    }
    fn replay_field_type(f: &str) -> u8 {
        match f {
            "available" | "frozen" => 1,
            _ => 0,
        }
    }
}

const _: () = assert!(!std::mem::needs_drop::<BalanceV2>());

#[cfg(test)]
mod inline_party_id_tests {
    use super::*;

    fn balance(party_id: &str) -> Result<BalanceV2, BalanceV2Error> {
        BalanceV2::new(party_id, 7, 1, 100, 0, 1, 0)
    }

    #[test]
    fn accepts_regular_party_id() {
        let balance = balance("alice").unwrap();
        assert_eq!(balance.party_id(), "alice");
    }

    #[test]
    fn accepts_42_byte_party_id() {
        let party_id = "0x0123456789012345678901234567890123456789";
        let balance = balance(party_id).unwrap();
        assert_eq!(balance.party_id(), party_id);
    }

    #[test]
    fn rejects_party_id_longer_than_42_bytes() {
        assert_eq!(
            balance(&"a".repeat(43)).unwrap_err(),
            BalanceV2Error::PartyIdTooLong {
                length: 43,
                max: MAX_PARTY_ID_LEN,
            }
        );
    }

    #[test]
    fn serde_keeps_party_id_as_string() {
        let balance = balance("alice").unwrap();
        let json = serde_json::to_value(&balance).unwrap();
        assert_eq!(json["party_id"], "alice");
        assert_eq!(serde_json::from_value::<BalanceV2>(json).unwrap(), balance);
    }

    #[test]
    fn serde_rejects_overlong_party_id() {
        let balance = balance("alice").unwrap();
        let mut json = serde_json::to_value(balance).unwrap();
        json["party_id"] = serde_json::Value::String("a".repeat(43));
        let error = serde_json::from_value::<BalanceV2>(json).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("exceeding the maximum of 42 bytes")
        );
    }

    #[test]
    fn balance_v2_does_not_need_drop() {
        assert!(!std::mem::needs_drop::<BalanceV2>());
    }
}
