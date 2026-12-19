use std::collections::BTreeMap;
use std::sync::Arc;

use hotstuff_rs::block_tree::pluggables::{KVGet, KVStore, WriteBatch};
use tokio::sync::{RwLock, RwLockReadGuard};

type Map = BTreeMap<Vec<u8>, Vec<u8>>;
#[derive(Clone, Default)]
pub struct Store(Arc<RwLock<Map>>);
pub struct Snapshot<'a>(RwLockReadGuard<'a, Map>);
pub struct Batch(BTreeMap<Vec<u8>, Option<Vec<u8>>>);

impl WriteBatch for Batch {
    fn new() -> Self {
        Self(BTreeMap::new())
    }
    fn set(&mut self, key: &[u8], value: &[u8]) {
        self.0.insert(key.to_vec(), Some(value.to_vec()));
    }
    fn delete(&mut self, key: &[u8]) {
        self.0.insert(key.to_vec(), None);
    }
}
impl KVGet for Snapshot<'_> {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.0.get(key).cloned()
    }
}
impl KVGet for Store {
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        self.snapshot().get(key)
    }
}
impl KVStore for Store {
    type WriteBatch = Batch;
    type Snapshot<'a> = Snapshot<'a>;
    fn snapshot(&self) -> Snapshot<'_> {
        Snapshot(self.0.blocking_read())
    }
    fn clear(&mut self) {
        self.0.blocking_write().clear();
    }
    fn write(&mut self, batch: Batch) {
        let mut map = self.0.blocking_write();
        for (key, value) in batch.0 {
            if let Some(bytes) = value {
                map.insert(key, bytes);
            } else {
                map.remove(&key);
            }
        }
    }
}
