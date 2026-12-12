//! テスト用のメモリの [`WorldStore`]（feature `testing`）

use crate::store::{apply_changes, Change, Revision, SaveError, WorldSnapshot, WorldStore};
use async_trait::async_trait;
use std::collections::HashMap;
use tokio::sync::Mutex;

/// 世界ごとにファイルと版（書くたびに +1）を持つ
#[derive(Default)]
pub struct MemoryWorldStore {
    worlds: Mutex<HashMap<String, WorldSnapshot>>,
}

#[async_trait]
impl WorldStore for MemoryWorldStore {
    async fn create(&self, world: &str) -> anyhow::Result<()> {
        let mut worlds = self.worlds.lock().await;
        anyhow::ensure!(!worlds.contains_key(world), "world {world} already exists");
        worlds.insert(
            world.to_string(),
            WorldSnapshot {
                revision: Revision("0".to_string()),
                files: vec![],
            },
        );
        Ok(())
    }

    async fn load(&self, world: &str) -> anyhow::Result<WorldSnapshot> {
        self.worlds
            .lock()
            .await
            .get(world)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("world {world} not found"))
    }

    async fn save(
        &self,
        world: &str,
        base: &Revision,
        changes: Vec<Change>,
    ) -> Result<Revision, SaveError> {
        let mut worlds = self.worlds.lock().await;
        let snapshot = worlds
            .get_mut(world)
            .ok_or_else(|| anyhow::anyhow!("world {world} not found"))?;
        if &snapshot.revision != base {
            return Err(SaveError::Conflict {
                current: snapshot.revision.clone(),
            });
        }
        let next: u64 = snapshot.revision.0.parse::<u64>().unwrap_or(0) + 1;
        snapshot.files = apply_changes(snapshot, &changes);
        snapshot.revision = Revision(next.to_string());
        Ok(snapshot.revision.clone())
    }
}
