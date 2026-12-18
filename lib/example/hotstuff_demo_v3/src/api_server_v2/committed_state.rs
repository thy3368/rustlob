use std::io::Write;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use example_outbound_adapter::database::{State4BuildBlock, decode_build_block_state};
use hotstuff_rs::block_tree::accessors::public::BlockTreeCamera;
use hotstuff_rs::replica::Replica;
use hotstuff_rs::types::data_types::CryptoHash;
use tokio::sync::watch;

use crate::storage::Store;

type Camera = BlockTreeCamera<Store>;
#[derive(PartialEq, Eq)]
struct Raw {
    // 创世状态和第一个提交块（高度 0）必须区分。
    height: Option<u64>,
    hash: Option<CryptoHash>,
    bytes: Vec<u8>,
}
fn read(camera: &Camera) -> Option<Raw> {
    let snapshot = camera.snapshot();
    let hash = snapshot.highest_committed_block().ok()?;
    let height = match &hash {
        Some(h) => Some(snapshot.block_height(h).ok()??.int()),
        None => None,
    };
    Some(Raw {
        height,
        hash,
        bytes: snapshot.committed_app_state(b"spot")?,
    })
}
pub struct Snapshot {
    pub height: Option<u64>,
    pub state: Arc<State4BuildBlock>,
}
#[derive(Clone)]
pub struct CommittedStateReader(watch::Receiver<Arc<Snapshot>>);
impl CommittedStateReader {
    pub fn start(nodes: &[Replica<Store>]) -> crate::Result<Self> {
        let cameras: Vec<_> = nodes
            .iter()
            .map(|n| n.block_tree_camera().clone())
            .collect();
        let mut current = select(&cameras, None)?.ok_or("缺少创世状态")?;
        let mut state =
            Arc::new(decode_build_block_state(&current.bytes).map_err(|e| e.to_string())?);
        let (tx, rx) = watch::channel(Arc::new(Snapshot {
            height: current.height,
            state: Arc::clone(&state),
        }));
        thread::Builder::new()
            .name("spot-commits".into())
            .spawn(move || {
                while !tx.is_closed() {
                    thread::park_timeout(Duration::from_millis(20));
                    let next = match select(&cameras, Some(&current)) {
                        Ok(Some(raw)) => raw,
                        Ok(None) => continue,
                        Err(e) => {
                            let _ = writeln!(std::io::stderr(), "{e}");
                            break;
                        }
                    };
                    // 空块复用上次解码结果。此时所有 Store 读锁均已释放。
                    if next.bytes != current.bytes {
                        match decode_build_block_state(&next.bytes) {
                            Ok(decoded) => state = Arc::new(decoded),
                            Err(e) => {
                                let _ = writeln!(std::io::stderr(), "提交状态解码失败 {e}");
                                continue;
                            }
                        }
                    }
                    current = next;
                    tx.send_replace(Arc::new(Snapshot {
                        height: current.height,
                        state: Arc::clone(&state),
                    }));
                }
            })?;
        Ok(Self(rx))
    }
    pub fn latest(&self) -> Result<Arc<Snapshot>, &'static str> {
        self.0
            .has_changed()
            .map_err(|_| "Committed state unavailable")?;
        Ok(self.0.borrow().clone())
    }
    pub async fn visible(&self, height: u64) -> Result<(), &'static str> {
        let mut rx = self.0.clone();
        rx.wait_for(|s| s.height >= Some(height))
            .await
            .map_err(|_| "Committed state unavailable")?;
        Ok(())
    }
}
fn select(cameras: &[Camera], previous: Option<&Raw>) -> Result<Option<Raw>, &'static str> {
    choose(cameras.iter().filter_map(read).collect(), previous)
}
fn choose(mut heads: Vec<Raw>, previous: Option<&Raw>) -> Result<Option<Raw>, &'static str> {
    heads.sort_by_key(|r| r.height);
    if heads
        .array_windows::<2>()
        .any(|[a, b]| a.height == b.height && a != b)
        || previous.is_some_and(|p| heads.iter().any(|r| r.height == p.height && r != p))
    {
        return Err("同一提交高度的区块哈希或状态不一致");
    }
    Ok(heads
        .pop()
        .filter(|r| previous.is_none_or(|p| r.height > p.height)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monotonic_and_conflict_detection() -> crate::Result<()> {
        let head = |height, byte| Raw {
            height: Some(height),
            hash: None,
            bytes: vec![byte],
        };
        let previous = head(3, 1);
        assert!(choose(vec![head(2, 0), head(3, 1)], Some(&previous))?.is_none());
        assert!(choose(vec![head(3, 2)], Some(&previous)).is_err());
        assert!(choose(vec![head(4, 1), head(4, 2)], Some(&previous)).is_err());
        assert_eq!(
            choose(vec![head(5, 3), head(4, 2)], Some(&previous))?.and_then(|r| r.height),
            Some(5)
        );
        Ok(())
    }
}
