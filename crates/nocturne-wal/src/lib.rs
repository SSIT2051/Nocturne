//! Durable write-ahead queue.
//!
//! A relay or hosted client writes an item to disk before submission and
//! removes it only after the node accepts it. Restarting the process or losing
//! the RPC connection therefore delays settlement instead of dropping it.

use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use tokio::sync::Mutex;

/// A directory of serialized items awaiting submission.
pub struct DurableQueue<T> {
    dir: PathBuf,
    lock: Mutex<()>,
    _marker: PhantomData<T>,
}

impl<T> DurableQueue<T>
where
    T: Serialize + DeserializeOwned,
{
    /// Open (and create) a queue directory.
    pub fn new(dir: impl AsRef<Path>) -> Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("create durable queue {}", dir.display()))?;
        Ok(Self {
            dir,
            lock: Mutex::new(()),
            _marker: PhantomData,
        })
    }

    /// Persist an item before it is sent. Re-enqueuing the same value is
    /// idempotent because the file name is the content hash.
    pub async fn enqueue(&self, item: &T) -> Result<PathBuf> {
        let _guard = self.lock.lock().await;
        let bytes = bincode::serialize(item)?;
        let name = format!("{}.tx", blake3::hash(&bytes).to_hex());
        let path = self.dir.join(name);
        let tmp = path.with_extension("tx.tmp");
        tokio::fs::write(&tmp, bytes).await?;
        tokio::fs::rename(&tmp, &path).await?;
        Ok(path)
    }

    /// All pending items, oldest name first.
    pub async fn pending(&self) -> Result<Vec<(PathBuf, T)>> {
        let _guard = self.lock.lock().await;
        let mut entries = Vec::new();
        let mut dir = tokio::fs::read_dir(&self.dir).await?;
        while let Some(entry) = dir.next_entry().await? {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("tx") {
                continue;
            }
            let bytes = tokio::fs::read(&path).await?;
            if let Ok(item) = bincode::deserialize::<T>(&bytes) {
                entries.push((path, item));
            }
        }
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(entries)
    }

    /// Drop an item after the node accepted it.
    pub async fn remove(&self, path: &Path) -> Result<()> {
        let _guard = self.lock.lock().await;
        match tokio::fs::remove_file(path).await {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// Number of pending items.
    pub async fn len(&self) -> Result<usize> {
        Ok(self.pending().await?.len())
    }

    /// Whether the queue has no pending items.
    pub async fn is_empty(&self) -> Result<bool> {
        Ok(self.len().await? == 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, serde::Deserialize)]
    struct Item {
        nonce: u64,
        label: String,
    }

    fn temp_dir(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "nocturne-wal-{}-{}-{}",
            label,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[tokio::test]
    async fn enqueue_pending_and_remove_roundtrip() {
        let dir = temp_dir("roundtrip");
        let queue = DurableQueue::<Item>::new(&dir).unwrap();
        let item = Item {
            nonce: 7,
            label: "claim".into(),
        };
        let path = queue.enqueue(&item).await.unwrap();
        assert_eq!(queue.len().await.unwrap(), 1);
        let pending = queue.pending().await.unwrap();
        assert_eq!(pending[0].1, item);
        queue.remove(&path).await.unwrap();
        assert!(queue.is_empty().await.unwrap());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn duplicate_enqueue_is_idempotent() {
        let dir = temp_dir("duplicate");
        let queue = DurableQueue::<Item>::new(&dir).unwrap();
        let item = Item {
            nonce: 1,
            label: "same".into(),
        };
        queue.enqueue(&item).await.unwrap();
        queue.enqueue(&item).await.unwrap();
        assert_eq!(queue.len().await.unwrap(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn queue_survives_a_new_handle() {
        let dir = temp_dir("restart");
        let item = Item {
            nonce: 2,
            label: "durable".into(),
        };
        {
            let queue = DurableQueue::<Item>::new(&dir).unwrap();
            queue.enqueue(&item).await.unwrap();
        }
        let reopened = DurableQueue::<Item>::new(&dir).unwrap();
        assert_eq!(reopened.pending().await.unwrap()[0].1, item);
        let _ = std::fs::remove_dir_all(dir);
    }
}
