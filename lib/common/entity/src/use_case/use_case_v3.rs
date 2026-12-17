//! 业务 use case 的纯计算契约。
//!
//! core 仅负责根据 command 与已加载的 authoritative state 原地推导唯一的 after truth；
//! 状态加载、目标缓冲准备、事件 contract 校验与 replay 等职责由调用方或 executor 承担。

use std::fmt::Debug;

use crate::{LogEntry, ReplayableEntityChanged};

#[doc(hidden)]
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

    fn compute_state_changed_only_into_unchecked<'a>(
        &self,
        _arena: &'a crate::Bump,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error>;
}

/// 根据 command 与 authoritative state 原地推导 after truth 的受检 use case 契约。
///
/// 实现方只能实现 [`UseCaseV3Kernel`]；公共入口由 blanket implementation 固定。
pub trait UseCaseV3: UseCaseV3Kernel {
    fn check_command(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Self::Error> {
        UseCaseV3Kernel::check_command_unchecked(self, cmd)
    }

    fn validate_state_given(
        &self,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
    ) -> Result<(), Self::Error> {
        UseCaseV3Kernel::validate_state_given_unchecked(self, cmd, state_given)
    }

    fn compute_state_changed_only_into<'a>(
        &self,
        arena: &'a crate::Bump,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        #[cfg(feature = "allocation-contract")]
        {
            let before = crate::harness::alloc_guard::snapshot_if_enabled();
            let result = self.compute_state_changed_only_into_unchecked(
                arena,
                cmd,
                state_given,
                state_changed,
            );
            crate::harness::alloc_guard::assert_unchanged(
                "UseCaseV3::compute_state_changed_only_into",
                before,
            );
            result
        }
        #[cfg(not(feature = "allocation-contract"))]
        {
            self.compute_state_changed_only_into_unchecked(arena, cmd, state_given, state_changed)
        }
    }

    fn compute_state_changed<'a>(
        &self,
        arena: &'a crate::Bump,
        cmd: &LogEntry<Self::Command>,
        state_given: &Self::StateGiven,
        state_changed: &mut Self::StateChanged<'a>,
    ) -> Result<(), Self::Error> {
        UseCaseV3::check_command(self, cmd)?;
        UseCaseV3::validate_state_given(self, cmd, state_given)?;
        self.compute_state_changed_only_into(arena, cmd, state_given, state_changed)
    }
}

impl<T> UseCaseV3 for T where T: UseCaseV3Kernel {}

#[cfg(all(test, feature = "allocation-contract"))]
mod tests {
    use super::*;
    use crate::{LogEntrySequencer, ReplayableDomainEventV7};

    #[derive(Debug, Clone)]
    struct AllocatingUseCase;

    #[derive(Debug, Default)]
    struct Changed;

    impl ReplayableEntityChanged for Changed {
        fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&crate::Bump>> {
            Vec::new()
        }
    }

    impl UseCaseV3Kernel for AllocatingUseCase {
        type Command = ();
        type StateGiven = ();
        type Error = ();
        type StateChanged<'a> = Changed;

        fn compute_state_changed_only_into_unchecked<'a>(
            &self,
            _arena: &'a crate::Bump,
            _cmd: &LogEntry<Self::Command>,
            _state_given: &Self::StateGiven,
            _state_changed: &mut Self::StateChanged<'a>,
        ) -> Result<(), Self::Error> {
            std::hint::black_box(vec![1_u8]);
            Ok(())
        }
    }

    #[test]
    fn checked_use_case_hook_rejects_heap_allocation() {
        let arena = &crate::Bump::new();
        let command = LogEntrySequencer::from_metadata_with_topic(
            0,
            0,
            1,
            0,
            0,
            crate::PartyId::default(),
            (),
        );
        let mut changed = Changed;
        crate::harness::alloc_guard::reset();
        crate::harness::alloc_guard::enable();
        let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            AllocatingUseCase.compute_state_changed_only_into(arena, &command, &(), &mut changed)
        }));
        crate::harness::alloc_guard::disable();
        assert!(panic.is_err(), "受检 use case 入口必须捕获堆分配");
    }
}
