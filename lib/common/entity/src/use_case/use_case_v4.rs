//! 根据命令和已加载的状态，按值返回状态变更。
//! 调用方或执行器负责加载状态、预留 Arena 容量、校验事件和回放。

use std::fmt::Debug;

#[cfg(feature = "allocation-contract")]
use crate::harness::alloc_guard;
use crate::use_case::entity_changes_v3::ReplayableEntityChanged;
use crate::{Bump, LogEntry};

#[doc(hidden)]
pub trait UseCaseV4Kernel: Clone + Debug {
    type Command;
    type StateGiven;
    type Error;
    type StateChanged<'a>: ReplayableEntityChanged;

    fn check_command_unchecked(&self, _cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        Ok(())
    }

    fn validate_state_given_unchecked(
        &self,
        _cmd: &LogEntry<Self::Command>,
        _state_given: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn compute_state_changed_unchecked<'a>(
        &self,
        arena: &'a Bump,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
    ) -> Result<Self::StateChanged<'a>, Self::Error>;
}

/// 成功时返回可回放的状态变更，失败时仅返回错误。
/// 业务方只实现 [`UseCaseV4Kernel`]，受检入口的执行顺序由框架固定。
pub trait UseCaseV4: UseCaseV4Kernel {
    /// 校验命令本身。
    fn check_command(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        self.check_command_unchecked(cmd)
    }

    /// 校验当前状态是否允许执行命令。
    fn validate_state_given(
        &self,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        self.validate_state_given_unchecked(cmd, state_given)
    }

    /// 跳过业务校验，按值返回变更。启用分配检测时，错误路径也会检查。
    fn compute_state_changed_only<'a>(
        &self,
        arena: &'a Bump,
        cmd: &LogEntry<Self::Command>,
        given: &Self::StateGiven,
    ) -> Result<Self::StateChanged<'a>, Self::Error> {
        #[cfg(feature = "allocation-contract")]
        let before = alloc_guard::snapshot_if_enabled();

        let result = self.compute_state_changed_unchecked(arena, cmd, given);

        #[cfg(feature = "allocation-contract")]
        alloc_guard::assert_unchanged("UseCaseV4::compute_state_changed_only", before);

        result
    }

    /// 依次校验命令和状态，均通过后才计算变更。返回值的借用期仅绑定到 arena。
    fn compute_state_changed<'a>(
        &self,
        arena: &'a Bump,
        cmd: &LogEntry<Self::Command>,
        given: &Self::StateGiven,
    ) -> Result<Self::StateChanged<'a>, Self::Error> {
        self.check_command(cmd)?;
        self.validate_state_given(cmd, given)?;
        self.compute_state_changed_only(arena, cmd, given)
    }
}

impl<T> UseCaseV4 for T where T: UseCaseV4Kernel {}
