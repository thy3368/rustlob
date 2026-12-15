//! 业务 use case 的纯计算契约。
//!
//! core 仅负责根据 command 与已加载的 authoritative state 推导唯一的 after truth；
//! 状态加载、事件 contract 校验与 replay 等运行时职责由 executor/adapter 承担。

use std::fmt::Debug;

use crate::{LogEntry, ReplayableEntityChanged};

/// 根据 command 与 authoritative state 推导 after truth 的 use case 契约。
pub trait UseCaseV3: Clone + Debug + Send + Sync {
    type Command;
    type StateGiven;
    type Error;
    ///todo 好像可以优化
    type StateChanged: ReplayableEntityChanged;

    fn check_command(&self, _cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        Ok(())
    }

    fn validate_state_given(
        &self,
        _cmd: &LogEntry<Self::Command>,
        _state_given: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn compute_state_changed_only(
        &self,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
    ) -> Result<Self::StateChanged, Self::Error>;

    fn compute_state_changed(
        &self,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
    ) -> Result<Self::StateChanged, Self::Error> {
        self.check_command(cmd)?;
        self.validate_state_given(cmd, state_given)?;
        self.compute_state_changed_only(cmd, state_given)
    }
}
