use common_entity::{ExecutionErrorV4, LogEntry, StateSinkV4, StateSourceV4, execute_use_case_v4};
use example_core_use_case::pipe_line::cancel_spot_order::{
    CancelSpotOrderFsmV3Changes, CancelSpotOrderFsmV3Cmd, CancelSpotOrderFsmV3Error,
    CancelSpotOrderFsmV3UseCase,
};
use example_outbound_adapter::database::build_block_cancel_spot_order::CancelSpotOrderBuildBlockSinkError;
use example_outbound_adapter::database::{CancelSpotOrderBuildBlockSourceError, State4BuildBlock};

/// 使用共享 V4 runtime 执行 Cancel Spot Order，分别从 source 读取并向 sink replay。
pub fn execute_cancel_spot_order_v3_with_outbound<'a, S, K>(
    arena: &'a common_entity::Bump,
    command: &LogEntry<CancelSpotOrderFsmV3Cmd>,
    source: &S,
    sink: &mut K,
) -> Result<
    CancelSpotOrderFsmV3Changes<'a>,
    ExecutionErrorV4<CancelSpotOrderFsmV3Error, S::Error, K::Error>,
>
where
    S: StateSourceV4<CancelSpotOrderFsmV3UseCase>,
    K: StateSinkV4<CancelSpotOrderFsmV3UseCase>,
{
    execute_use_case_v4(arena, &CancelSpotOrderFsmV3UseCase, command, source, sink)
}

/// 在调用方独占的 build-block 状态上顺序执行取消，不持久化或发布 replay 事件。
pub fn execute_cancel_spot_order_v3_in_build_block<'a>(
    arena: &'a common_entity::Bump,
    command: &LogEntry<CancelSpotOrderFsmV3Cmd>,
    source: &State4BuildBlock,
    sink: &mut State4BuildBlock,
) -> Result<
    CancelSpotOrderFsmV3Changes<'a>,
    ExecutionErrorV4<
        CancelSpotOrderFsmV3Error,
        CancelSpotOrderBuildBlockSourceError,
        CancelSpotOrderBuildBlockSinkError,
    >,
> {
    common_entity::execute_use_case_v4(arena, &CancelSpotOrderFsmV3UseCase, command, source, sink)
}
