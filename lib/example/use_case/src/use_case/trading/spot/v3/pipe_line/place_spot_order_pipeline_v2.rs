use std::collections::BTreeMap;

use common_entity::{LogEntry, UseCaseV3};
use example_core_entity::{BalanceV2, PartyId, PlaceSpotOrderPipelineV2Cmd, SpotOrderV7};

use crate::use_case::trading::spot::v3::pipe::line::place_spot_order_pipeline_v2::{
    PlaceSpotOrderPipelineV2Changes, PlaceSpotOrderPipelineV2Error, place_spot_order_pipeline_v2,
    validate_place_spot_order_pipeline_v2_command, validate_place_spot_order_pipeline_v2_state,
};
/// 独立下单所需的 authoritative 撮合与结算快照。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaceSpotOrderPipelineV2State {
    pub maker_orders: Vec<SpotOrderV7>,
    pub base_balances: BTreeMap<PartyId, BalanceV2>,
    pub quote_balances: BTreeMap<PartyId, BalanceV2>,
    pub trade_id_start: u64,
    pub maker_fee_bps: u64,
    pub taker_fee_bps: u64,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PlaceSpotOrderPipelineV2UseCase;

impl common_entity::UseCaseV3Kernel for PlaceSpotOrderPipelineV2UseCase {
    type Command = PlaceSpotOrderPipelineV2Cmd;
    type StateGiven = PlaceSpotOrderPipelineV2State;
    type Error = PlaceSpotOrderPipelineV2Error;
    type StateChanged<'a> = PlaceSpotOrderPipelineV2Changes<'a>;

    fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        validate_place_spot_order_pipeline_v2_command(&cmd.payload())?;
        if cmd.payload().party_id.as_ref() != cmd.party_id() {
            return Err(PlaceSpotOrderPipelineV2Error::InvalidInput(
                "command party id does not match log user identity".to_owned(),
            ));
        }
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        validate_place_spot_order_pipeline_v2_state(
            &cmd.payload(),
            &state.maker_orders,
            &state.base_balances,
            &state.quote_balances,
            state.trade_id_start,
            cmd.lsn(),
        )
    }

    fn compute_state_changed_only_into_unchecked<'a>(
        &self,
        arena: &'a common_entity::Bump,
        cmd: &LogEntry<Self::Command>,
        state: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        let changed = (|| -> Result<Self::StateChanged<'a>, Self::Error> {
            place_spot_order_pipeline_v2(
                arena,
                cmd.clone(),
                &state.maker_orders,
                &state.base_balances,
                &state.quote_balances,
                state.trade_id_start,
                state.maker_fee_bps,
                state.taker_fee_bps,
            )
        })()?;
        *state_changed = changed;
        Ok(())
    }
}
