use common_entity::{Entity, EntityError};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::PartyId;
use crate::support::concat3;

const BALANCE_V2_ENTITY_TYPE: u8 = 12;
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum BalanceV2Error {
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceV2 {
    party_id: PartyId,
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
    pub fn party_id(&self) -> &PartyId {
        &self.party_id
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
    pub fn new<A, F>(
        party_id: PartyId,
        account_id: u64,
        coin_idx: u64,
        available: A,
        frozen: F,
        lsn: u64,
        created_at: u64,
    ) -> Self
    where
        A: Into<Decimal>,
        F: Into<Decimal>,
    {
        Self {
            party_id,
            account_id,
            coin_idx,
            available: available.into(),
            frozen: frozen.into(),
            status: BalanceV2Status::Open,
            lsn,
            command_index: 0,
            created_at,
            updated_at: created_at,
        }
    }
}

impl common_entity::fsm_v3::FsmKernel for BalanceV2 {
    const MAX_FIELD_CHANGES: usize = Self::FIELD_COUNT as usize;
    fn write_changes(
        &self,
        after: &Self,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        after.write_fields(Some(self), event)
    }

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

impl BalanceV2 {
    pub const FIELD_COUNT: u16 = 8;
    pub const AVAILABLE_FIELD: u16 = 4;
    pub const FROZEN_FIELD: u16 = 5;
    fn write_fields(
        &self,
        before: Option<&Self>,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::ReplayErrorV7> {
        if before.is_none_or(|old| old.party_id != self.party_id) {
            event.add_str(
                1,
                before.map(|old| old.party_id.as_str()),
                Some(self.party_id.as_str()),
            )?;
        }
        if before.is_none_or(|old| old.account_id != self.account_id) {
            event.add_u64(2, before.map(|old| old.account_id), Some(self.account_id))?;
        }
        if before.is_none_or(|old| old.coin_idx != self.coin_idx) {
            event.add_u64(3, before.map(|old| old.coin_idx), Some(self.coin_idx))?;
        }
        if before.is_none_or(|old| old.available != self.available) {
            event.add_u128(
                Self::AVAILABLE_FIELD,
                before.map(|old| u128::from_le_bytes(old.available.serialize())),
                Some(u128::from_le_bytes(self.available.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.frozen != self.frozen) {
            event.add_u128(
                Self::FROZEN_FIELD,
                before.map(|old| u128::from_le_bytes(old.frozen.serialize())),
                Some(u128::from_le_bytes(self.frozen.serialize())),
            )?;
        }
        if before.is_none_or(|old| old.status != self.status) {
            event.add_u32(
                6,
                before.map(|old| old.status as u32),
                Some(self.status as u32),
            )?;
        }
        if before.is_none_or(|old| old.created_at != self.created_at) {
            event.add_u64(7, before.map(|old| old.created_at), Some(self.created_at))?;
        }
        if before.is_none_or(|old| old.updated_at != self.updated_at) {
            event.add_u64(8, before.map(|old| old.updated_at), Some(self.updated_at))?;
        }

        Ok(())
    }
    pub fn create_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        event.reset_header(self, metadata, common_entity::EntityChangeTypeV7::Created);
        self.write_fields(None, &mut event)?;
        Ok(event)
    }
    pub fn write_update(
        &self,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
        event: &mut common_entity::ReplayableDomainEventV7<&common_entity::Bump>,
    ) -> Result<(), common_entity::EntityError> {
        if common_entity::Entity::entity_id(self) != common_entity::Entity::entity_id(before) {
            return Err(common_entity::EntityError::Static("entity ID mismatch"));
        }
        event.reset_header(before, metadata, common_entity::EntityChangeTypeV7::Updated);
        self.write_fields(Some(before), event)?;
        if event.field_change_count() == 0 {
            return Err(common_entity::EntityError::NoChangesDetected);
        }
        Ok(())
    }
    pub fn update_event<'a>(
        &self,
        arena: &'a common_entity::Bump,
        before: &Self,
        metadata: &common_entity::LogEntryMetadata,
    ) -> Result<
        common_entity::ReplayableDomainEventV7<&'a common_entity::Bump>,
        common_entity::EntityError,
    > {
        let mut event = common_entity::ReplayableDomainEventV7::slot(arena, Self::FIELD_COUNT);
        self.write_update(before, metadata, &mut event)?;
        Ok(event)
    }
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

    fn owner_id(&self) -> common_entity::PartyId {
        self.party_id
    }

    fn op_id(&self) -> common_entity::PartyId {
        self.owner_id()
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
}

const fn assert_copy<T: Copy>() {}

const _: () = {
    assert_copy::<BalanceV2>();
};

#[cfg(test)]
mod party_id_tests {
    use super::*;

    fn balance(party_id: &str) -> BalanceV2 {
        BalanceV2::new(PartyId::new(party_id).unwrap(), 7, 1, 100, 0, 1, 0)
    }

    #[test]
    fn accepts_regular_party_id() {
        let balance = balance("alice");
        assert_eq!(balance.party_id().as_ref(), "alice");
    }

    #[test]
    fn accepts_42_byte_party_id() {
        let party_id = "0x0123456789012345678901234567890123456789";
        let balance = balance(party_id);
        assert_eq!(balance.party_id().as_ref(), party_id);
    }

    #[test]
    fn serde_keeps_party_id_as_string() {
        let balance = balance("alice");
        let json = serde_json::to_value(&balance).unwrap();
        assert_eq!(json["party_id"], "alice");
        assert_eq!(serde_json::from_value::<BalanceV2>(json).unwrap(), balance);
    }

    #[test]
    fn serde_rejects_overlong_party_id() {
        let balance = balance("alice");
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
    fn assignment_copies_balance_v2_and_keeps_both_values_readable() {
        let original = balance("alice");
        let copied = original;

        assert_eq!(original, copied);
        assert_eq!(original.party_id().as_ref(), "alice");
        assert_eq!(copied.party_id().as_ref(), "alice");
    }
}

impl From<common_entity::ReplayErrorV7> for BalanceV2Error {
    fn from(e: common_entity::ReplayErrorV7) -> Self {
        common_entity::EntityError::from(e).into()
    }
}
