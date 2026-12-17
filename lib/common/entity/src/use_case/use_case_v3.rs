#![allow(deprecated)]
//! 根据命令和已加载的状态，原地写入状态变更。
//! 调用方或执行器负责加载状态、预留 Arena 容量、校验事件和回放。

use std::fmt::Debug;

#[cfg(feature = "allocation-contract")]
use crate::harness::alloc_guard;
use crate::use_case::entity_changes_v3::ReplayableEntityChanged;
use crate::{Bump, LogEntry};

#[doc(hidden)]
#[deprecated(note = "请迁移至 UseCaseV4Kernel")]
pub trait UseCaseV3Kernel: Clone + Debug + Send + Sync {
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

    fn compute_state_changed_into_unchecked<'a>(
        &self,
        _arena: &'a Bump,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
        changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error>;
}

/// 仅成功返回后可回放输出。失败后须重新初始化或再次计算，禁止回放中间结果。
/// 业务方只实现 [`UseCaseV3Kernel`]，受检入口的执行顺序由框架固定。
#[deprecated(note = "请迁移至 UseCaseV4")]
pub trait UseCaseV3: UseCaseV3Kernel {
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

    /// 跳过业务校验，原地写入变更。启用分配检测时，错误路径也会检查。
    fn compute_state_changed_only_into<'a>(
        &self,
        arena: &'a Bump,
        cmd: &LogEntry<Self::Command>,
        given: &Self::StateGiven,
        changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        #[cfg(feature = "allocation-contract")]
        let before = alloc_guard::snapshot_if_enabled();

        let result = self.compute_state_changed_into_unchecked(arena, cmd, given, changed);

        #[cfg(feature = "allocation-contract")]
        alloc_guard::assert_unchanged("UseCaseV3::compute_state_changed_only_into", before);

        result
    }

    /// 依次校验命令和状态，均通过后才计算变更。
    fn compute_state_changed_into<'a>(
        &self,
        arena: &'a Bump,
        cmd: &LogEntry<Self::Command>,
        given: &Self::StateGiven,
        changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        self.check_command(cmd)?;
        self.validate_state_given(cmd, given)?;
        self.compute_state_changed_only_into(arena, cmd, given, changed)
    }
}

impl<T> UseCaseV3 for T where T: UseCaseV3Kernel {}
