mod stub;
use ed25519_dalek::VerifyingKey;
use hotstuff_rs::networking::network::Network;
pub use stub::StubNetwork;

pub trait NetworkFactory {
    type Endpoint: Network + 'static;
    /// 按传入的验证器顺序创建各自的网络端点。
    fn create(self, keys: &[VerifyingKey]) -> crate::Result<Vec<Self::Endpoint>>;
}
