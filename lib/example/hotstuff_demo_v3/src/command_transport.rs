pub(crate) use hotstuff_demo_v3::SubmitError;
use hotstuff_demo_v3::{Command, CommittedExecution};

pub(crate) trait CommandTransport: Clone + Send + Sync + 'static {
    fn submit_and_wait_commit(
        &self,
        command: Command,
    ) -> impl std::future::Future<Output = std::result::Result<CommittedExecution, SubmitError>> + Send;
}
