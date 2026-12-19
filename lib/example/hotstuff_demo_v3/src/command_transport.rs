use hotstuff_demo_v3::{Command, CommittedReceipt};

#[derive(Debug)]
pub(crate) enum SubmitError {
    InvalidId,
    Duplicate,
    Unavailable,
    InvalidReceipt,
}

pub(crate) trait CommandTransport: Clone + Send + Sync + 'static {
    fn submit_and_wait_commit(
        &self,
        command: Command,
    ) -> impl std::future::Future<Output = std::result::Result<CommittedReceipt, SubmitError>> + Send;
}
