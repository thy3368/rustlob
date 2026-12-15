//! 业务 use case 的纯计算契约。
//!
//! core 仅负责根据 command 与已加载的 authoritative state 原地推导唯一的 after truth；
//! 状态加载、目标缓冲准备、事件 contract 校验与 replay 等职责由调用方或 executor 承担。

use std::fmt::Debug;

use crate::{LogEntry, ReplayableEntityChanged};

/// 根据 command 与 authoritative state 原地推导 after truth 的 use case 契约。
pub trait UseCaseV3: Clone + Debug + Send + Sync {
    type Command;
    type StateGiven;
    type Error;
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

    ///注意 0分配检查
    fn compute_state_changed_only_into(
        &self,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error>;

    fn compute_state_changed(
        &self,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
        state_changed: &mut Self::StateChanged,
    ) -> Result<(), Self::Error> {
        self.check_command(cmd)?;
        self.validate_state_given(cmd, state_given)?;
        self.compute_state_changed_only_into(cmd, state_given, state_changed)
    }
}
