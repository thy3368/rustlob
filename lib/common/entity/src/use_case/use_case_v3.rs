//! 根据命令和已加载的状态，原地写入状态变更。
//! 调用方或执行器负责加载状态、预留 Arena 容量、校验事件和回放。

use std::fmt::Debug;

#[cfg(feature = "allocation-contract")]
use crate::harness::alloc_guard;
use crate::{Bump, LogEntry, ReplayableEntityChanged};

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{LogEntrySequencer, ReplayableDomainEventV7};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        Command,
        State,
        Compute,
    }

    #[derive(Clone, Debug)]
    struct TestUseCase {
        fail_at: Option<Step>,
    }

    #[derive(Debug, Default)]
    struct Changed;

    impl ReplayableEntityChanged for Changed {
        fn replayable_events(&self) -> Vec<&ReplayableDomainEventV7<&Bump>> {
            Vec::default()
        }
    }

    impl UseCaseV3Kernel for TestUseCase {
        type Command = std::cell::Cell<u8>;
        type StateGiven = ();
        type Error = Step;
        type StateChanged<'a> = Changed;

        fn check_command_unchecked(&self, cmd: &LogEntry<Self::Command>) -> Result<(), Step> {
            assert_eq!(cmd.payload().replace(1), 0);
            if self.fail_at == Some(Step::Command) {
                return Err(Step::Command);
            }
            Ok(())
        }

        fn validate_state_given_unchecked(
            &self,
            cmd: &LogEntry<Self::Command>,
            _: &(),
        ) -> Result<(), Step> {
            assert_eq!(cmd.payload().replace(2), 1);
            if self.fail_at == Some(Step::State) {
                return Err(Step::State);
            }
            Ok(())
        }

        fn compute_state_changed_into_unchecked<'a>(
            &self,
            _: &'a Bump,
            cmd: &LogEntry<Self::Command>,
            _: &(),
            changed: &mut Self::StateChanged<'a>,
        ) -> Result<(), Step> {
            assert_eq!(cmd.payload().replace(3), 2);
            if self.fail_at == Some(Step::Compute) {
                return Err(Step::Compute);
            }
            *changed = Changed;
            Ok(())
        }
    }

    #[test]
    fn checked_entry_runs_each_step_once_until_first_error() {
        for (fail_at, calls) in [
            (Some(Step::Command), 1),
            (Some(Step::State), 2),
            (Some(Step::Compute), 3),
            (None, 3),
        ] {
            let cmd = LogEntrySequencer::from_metadata_with_topic(
                0,
                0,
                1,
                0,
                0,
                crate::PartyId::default(),
                std::cell::Cell::new(0),
            );
            let result = TestUseCase { fail_at }.compute_state_changed_into(
                &Bump::new(),
                &cmd,
                &(),
                &mut Changed,
            );
            assert_eq!(result.err(), fail_at);
            assert_eq!(cmd.payload().get(), calls);
        }
    }

    #[cfg(feature = "allocation-contract")]
    #[derive(Debug, Clone)]
    struct AllocatingUseCase {
        fail: bool,
    }

    #[cfg(feature = "allocation-contract")]
    impl UseCaseV3Kernel for AllocatingUseCase {
        type Command = ();
        type StateGiven = ();
        type Error = ();
        type StateChanged<'a> = Changed;

        fn compute_state_changed_into_unchecked<'a>(
            &self,
            _arena: &'a Bump,
            _cmd: &LogEntry<Self::Command>,
            _state_given: &Self::StateGiven,
            changed: &mut Self::StateChanged<'a>,
        ) -> Result<(), Self::Error> {
            std::hint::black_box(vec![1_u8]);
            if self.fail {
                return Err(());
            }
            *changed = Changed;
            Ok(())
        }
    }

    #[cfg(feature = "allocation-contract")]
    #[test]
    fn checked_use_case_hook_rejects_heap_allocation() {
        let arena = &Bump::new();
        let command = LogEntrySequencer::from_metadata_with_topic(
            0,
            0,
            1,
            0,
            0,
            crate::PartyId::default(),
            (),
        );
        for fail in [false, true] {
            crate::harness::alloc_guard::reset();
            crate::harness::alloc_guard::enable();
            #[expect(
                clippy::disallowed_methods,
                reason = "测试需要捕获分配断言，并在断言后关闭检测"
            )]
            let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                AllocatingUseCase { fail }.compute_state_changed_only_into(
                    arena,
                    &command,
                    &(),
                    &mut Changed,
                )
            }));
            crate::harness::alloc_guard::disable();
            assert!(panic.is_err(), "受检 use case 入口必须捕获堆分配");
        }
    }
}
