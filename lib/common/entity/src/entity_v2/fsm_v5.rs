use crate::{EntityError, LogAttr, LogEntryMetadata, ReplayableDomainEvent, Shard, TrackDiff};

/// v2 FSM 唯一接受的业务命令 envelope。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequencedCommand<C> {
    pub metadata: LogEntryMetadata,
    pub payload: C,
}

impl<C> SequencedCommand<C> {
    pub const fn new(metadata: LogEntryMetadata, payload: C) -> Self {
        Self { metadata, payload }
    }

    pub fn into_parts(self) -> (LogEntryMetadata, C) {
        (self.metadata, self.payload)
    }
}

impl<C> Shard for SequencedCommand<C> {
    fn topic(&self) -> u8 {
        self.metadata.topic()
    }

    fn partition(&self) -> u8 {
        self.metadata.partition()
    }

    fn party_id(&self) -> String {
        self.metadata.party_id()
    }
}

impl<C> LogAttr for SequencedCommand<C> {
    fn lsn(&self) -> u64 {
        self.metadata.lsn()
    }

    fn logical_ts(&self) -> u64 {
        self.metadata.logical_ts()
    }
}

/// FSM v2：只接受已定序 command envelope 的单一路径。
///
/// 该契约独立定义完整执行路径。实现方必须提供 v2 自己的无提交业务迁移入口；
/// 新调用方显式构造 [`SequencedCommand`]。
pub trait Fsm: TrackDiff + Sized {
    type State;
    type Command;

    type Error: From<EntityError>;

    /// 基于当前实体只读推导迁移后的完整实体、状态和业务输出。
    ///
    /// 实现不得修改当前实体、发布事件或产生外部副作用。
    #[doc(hidden)]
    fn derive_transition(&mut self, command: SequencedCommand<Self::Command>);

    /// 返回 command 对应的稳定、非零业务事件码。
    fn event_type(command: &Self::Command) -> u8;

    /// 先纯计算 after entity，再完成 replay 投影；全部成功后才原子替换原实体。
    fn verify(&self, command: SequencedCommand<Self::Command>) -> Result<(), Self::Error>;

    /// 先纯计算 after entity，再完成 replay 投影；全部成功后才原子替换原实体。
    fn transition(
        &mut self,
        command: SequencedCommand<Self::Command>,
    ) -> Result<ReplayableDomainEvent, Self::Error> {
        self.verify(command);
        self.derive_transition(command.metadata, command.event);
        ///主要问题，可能不原子， error报错，但self已经改了,先检查，再转移
        todo!()
    }
}
