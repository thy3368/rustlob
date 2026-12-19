use common_entity::{ExecutionErrorV4, LogEntry, StateSinkV4, StateSourceV4, execute_use_case_v4};
use example_core_entity::PlaceSpotOrderPipelineV2Cmd;
use example_core_use_case::pipe::line::place_spot_order_pipeline_v2::{
    PlaceSpotOrderPipelineV2Changes, PlaceSpotOrderPipelineV2Error,
};
use example_core_use_case::pipe_line::place_spot_order_pipeline_v2::PlaceSpotOrderPipelineV2UseCase;
use example_outbound_adapter::database::State4BuildBlock;

type PlaceSpotOrderExecutionError<SourceError, SinkError> =
    ExecutionErrorV4<PlaceSpotOrderPipelineV2Error, SourceError, SinkError>;

/// 使用共享运行时执行 Place Spot Order V3，分别从 source 读取并向 sink replay。
pub fn execute_place_spot_order_v3_with_outbound<'a, S, K>(
    arena: &'a common_entity::Bump,
    command: &LogEntry<PlaceSpotOrderPipelineV2Cmd>,
    source: &S,
    sink: &mut K,
) -> Result<PlaceSpotOrderPipelineV2Changes<'a>, PlaceSpotOrderExecutionError<S::Error, K::Error>>
where
    S: StateSourceV4<PlaceSpotOrderPipelineV2UseCase>,
    K: StateSinkV4<PlaceSpotOrderPipelineV2UseCase>,
{
    execute_use_case_v4(
        arena,
        &PlaceSpotOrderPipelineV2UseCase,
        command,
        source,
        sink,
    )
}

/// 在 build-block 投影上直接执行完整现货下单 pipeline。
pub fn execute_place_spot_order_v3<'a>(
    arena: &'a common_entity::Bump,
    command: &LogEntry<PlaceSpotOrderPipelineV2Cmd>,
    source: &State4BuildBlock,
    sink: &mut State4BuildBlock,
) -> Result<
    PlaceSpotOrderPipelineV2Changes<'a>,
    PlaceSpotOrderExecutionError<
        <State4BuildBlock as StateSourceV4<PlaceSpotOrderPipelineV2UseCase>>::Error,
        <State4BuildBlock as StateSinkV4<PlaceSpotOrderPipelineV2UseCase>>::Error,
    >,
> {
    execute_place_spot_order_v3_with_outbound(arena, command, source, sink)
}
