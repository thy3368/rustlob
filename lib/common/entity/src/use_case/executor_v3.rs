#![allow(deprecated)]
pub use super::executor_v4::UseCaseContractError;
use crate::{LogEntry, UseCaseV3};
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecutionErrorV3<BE, LE, OE> {
    Business(BE),
    Contract(UseCaseContractError),
    LoadState(LE),
    Replay(OE),
}

pub trait StateSourceV3<F>: Send + Sync
where
    F: UseCaseV3,
{
    type Error: std::error::Error;
    fn load_given_state(
        &self,
        command: &LogEntry<F::Command>,
    ) -> Result<F::StateGiven, Self::Error>;
}

/// Outbound 通过权威 `StateChanged` 完成唯一一次 replay/写入。
pub trait StateSinkV3<F: UseCaseV3>: Send + Sync {
    type Error: std::error::Error;
    fn replay(&mut self, state_changed: &F::StateChanged<'_>) -> Result<(), Self::Error>;
}

/// 从独立 source 装载权威状态，再由 sink 顺序执行可变副作用。
#[allow(clippy::type_complexity)]
#[deprecated(note = "请迁移至 execute_use_case_v4")]
pub fn execute_use_case_v3<'a, F, S, K>(
    arena: &'a crate::Bump,
    use_case: &F,
    command: &LogEntry<F::Command>,
    source: &S,
    changed: &mut F::StateChanged<'a>,
    sink: &mut K,
) -> Result<(), ExecutionErrorV3<F::Error, S::Error, K::Error>>
where
    F: UseCaseV3,
    S: StateSourceV3<F>,
    K: StateSinkV3<F>,
{
    execute_use_case_v3_with_buffer(arena, use_case, command, source, |_| changed, sink).map(|_| ())
}

/// 校验和加载各一次，允许按已验证的快照准备输出槽。
#[allow(clippy::type_complexity)]
#[deprecated(note = "请迁移至 execute_use_case_v4")]
pub fn execute_use_case_v3_with_buffer<'a, F, S, K, B>(
    arena: &'a crate::Bump,
    use_case: &F,
    command: &LogEntry<F::Command>,
    source: &S,
    prepare: impl FnOnce(&F::StateGiven) -> B,
    sink: &mut K,
) -> Result<B, ExecutionErrorV3<F::Error, S::Error, K::Error>>
where
    B: std::borrow::BorrowMut<F::StateChanged<'a>>,
    F: UseCaseV3,
    S: StateSourceV3<F>,
    K: StateSinkV3<F>,
{
    use_case
        .check_command(command)
        .map_err(ExecutionErrorV3::Business)?;
    let state_given = source
        .load_given_state(command)
        .map_err(ExecutionErrorV3::LoadState)?;
    use_case
        .validate_state_given(command, &state_given)
        .map_err(ExecutionErrorV3::Business)?;
    let mut buffer = prepare(&state_given);
    let changed = buffer.borrow_mut();
    use_case
        .compute_state_changed_only_into(arena, command, &state_given, changed)
        .map_err(ExecutionErrorV3::Business)?;
    sink.replay(changed).map_err(ExecutionErrorV3::Replay)?;
    Ok(buffer)
}
