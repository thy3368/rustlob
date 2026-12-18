use std::sync::{Arc, mpsc};

use ed25519_dalek::VerifyingKey;
use hotstuff_rs::networking::messages::Message;
use hotstuff_rs::networking::network::Network;
use hotstuff_rs::types::update_sets::ValidatorSetUpdates;
use hotstuff_rs::types::validator_set::ValidatorSet;
use tokio::sync::Mutex;

use super::NetworkFactory;

type Packet = (VerifyingKey, Message);
pub struct StubNetwork;
#[derive(Clone)]
pub struct Endpoint {
    me: VerifyingKey,
    peers: Arc<Vec<(VerifyingKey, mpsc::Sender<Packet>)>>,
    inbox: Arc<Mutex<mpsc::Receiver<Packet>>>,
}

impl NetworkFactory for StubNetwork {
    type Endpoint = Endpoint;
    fn create(self, keys: &[VerifyingKey]) -> crate::Result<Vec<Endpoint>> {
        let mut peers = Vec::with_capacity(keys.len());
        let mut inboxes = Vec::with_capacity(keys.len());
        for &key in keys {
            let (tx, rx) = mpsc::channel();
            peers.push((key, tx));
            inboxes.push((key, rx));
        }
        let peers = Arc::new(peers);
        Ok(inboxes
            .into_iter()
            .map(|(me, rx)| Endpoint {
                me,
                peers: Arc::clone(&peers),
                inbox: Arc::new(Mutex::new(rx)),
            })
            .collect())
    }
}

// 演示集群成员固定，广播也投递给发送方。
impl Network for Endpoint {
    fn init_validator_set(&mut self, _: ValidatorSet) {}
    fn update_validator_set(&mut self, _: ValidatorSetUpdates) {}
    fn send(&mut self, key: VerifyingKey, msg: Message) {
        if let Some((_, peer)) = self.peers.iter().find(|(id, _)| *id == key) {
            let _ = peer.send((self.me, msg));
        }
    }
    fn broadcast(&mut self, msg: Message) {
        for (_, peer) in self.peers.iter() {
            let _ = peer.send((self.me, msg.clone()));
        }
    }
    fn recv(&mut self) -> Option<Packet> {
        self.inbox.try_lock().ok()?.try_recv().ok()
    }
}
