use common_entity::{ExecutionErrorV3, LogEntry, StateSinkV3, StateSourceV3, execute_use_case_v3};
use example_core_entity::PlaceSpotOrderPipelineV2Cmd;
use example_core_use_case::pipe::line::place_spot_order_pipeline_v2::{
    PlaceSpotOrderPipelineV2Changes, PlaceSpotOrderPipelineV2Error,
};
use example_core_use_case::pipe_line::place_spot_order_pipeline_v2::PlaceSpotOrderPipelineV2UseCase;
use example_outbound_adapter::database::State4BuildBlock;

type PlaceSpotOrderExecutionError<SourceError, SinkError> =
    ExecutionErrorV3<PlaceSpotOrderPipelineV2Error, SourceError, SinkError>;

/// 使用共享运行时执行 Place Spot Order V3，分别从 source 读取并向 sink replay。
pub fn execute_place_spot_order_v3_with_outbound<'a, S, K>(
    arena: &'a common_entity::Bump,
    command: &LogEntry<PlaceSpotOrderPipelineV2Cmd>,
    source: &S,
    state_changed: &mut PlaceSpotOrderPipelineV2Changes<'a>,
    sink: &mut K,
) -> Result<(), PlaceSpotOrderExecutionError<S::Error, K::Error>>
where
    S: StateSourceV3<PlaceSpotOrderPipelineV2UseCase>,
    K: StateSinkV3<PlaceSpotOrderPipelineV2UseCase>,
{
    execute_use_case_v3(
        arena,
        &PlaceSpotOrderPipelineV2UseCase,
        command,
        source,
        state_changed,
        sink,
    )
}

/// 在 build-block 投影上直接执行完整现货下单 pipeline。
pub fn execute_place_spot_order_v3<'a>(
    arena: &'a common_entity::Bump,
    command: &LogEntry<PlaceSpotOrderPipelineV2Cmd>,
    source: &State4BuildBlock,
    state_changed: &mut PlaceSpotOrderPipelineV2Changes<'a>,
    sink: &mut State4BuildBlock,
) -> Result<
    (),
    PlaceSpotOrderExecutionError<
        <State4BuildBlock as StateSourceV3<PlaceSpotOrderPipelineV2UseCase>>::Error,
        <State4BuildBlock as StateSinkV3<PlaceSpotOrderPipelineV2UseCase>>::Error,
    >,
> {
    execute_place_spot_order_v3_with_outbound(arena, command, source, state_changed, sink)
}
