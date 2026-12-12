//! 世界をディレクトリに置く [`WorldStore`]。
//!
//! - `root` の下の `<世界の ID>/` が 1 つの世界（worldline の世界のディレクトリ。git の作業ツリーでよい）
//! - 読み書きするのは `chapters/*.pug` と `text/*.md` だけ。ほかのファイル（`.git`、設定など）には触れない
//! - 版は全ファイルの `path` と本文の SHA-256。外で書き換えられていたら保存は衝突になる
//! - 保存は途中で失敗すると一部だけ書かれる（git で戻す）
//! - commit・push はしない

use async_trait::async_trait;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::sync::Mutex;
use world::{
    apply_changes, Change, FilePath, Revision, SaveError, WorldFile, WorldSnapshot, WorldStore,
};

pub struct FsWorldStore {
    root: PathBuf,
    /// 同じプロセスの中で保存を 1 本にする
    write: Mutex<()>,
}

impl FsWorldStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            write: Mutex::new(()),
        }
    }

    /// 世界の ID はディレクトリ名（英小文字・数字・`-` だけ。`root` の外を指させない）
    fn dir(&self, world: &str) -> anyhow::Result<PathBuf> {
        let ok = !world.is_empty()
            && world
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        anyhow::ensure!(ok, "invalid world id {world:?} (use [a-z0-9-]+)");
        Ok(self.root.join(world))
    }
}

/// ファイルの一覧（`path` の順）の版
pub fn revision_of(files: &[WorldFile]) -> Revision {
    let mut h = Sha256::new();
    for f in files {
        h.update(f.path.as_str().as_bytes());
        h.update([0]);
        h.update(f.body.as_bytes());
        h.update([0]);
    }
    Revision(format!("sha256:{}", hex::encode(h.finalize())))
}

/// `dir` の下の `chapters/*.pug` と `text/*.md` を読む（`path` の順）
pub async fn read_files(dir: &Path) -> anyhow::Result<Vec<WorldFile>> {
    let mut files = Vec::new();
    for top in ["chapters", "text"] {
        let mut entries = match tokio::fs::read_dir(dir.join(top)).await {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        while let Some(entry) = entries.next_entry().await? {
            if !entry.file_type().await?.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            // chapters/ の .pug と text/ の .md 以外（README、入れ子など）は世界のファイルでないので読まない
            let Ok(path) = FilePath::new(format!("{top}/{name}")) else {
                continue;
            };
            let body = tokio::fs::read_to_string(entry.path()).await?;
            files.push(WorldFile { path, body });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// ファイルを `dir` に書き出す（lint のための一時ディレクトリなど。`dir` は空であること）
pub async fn write_snapshot(dir: &Path, files: &[WorldFile]) -> anyhow::Result<()> {
    for f in files {
        let p = dir.join(f.path.as_str());
        if let Some(parent) = p.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(&p, &f.body).await?;
    }
    Ok(())
}

#[async_trait]
impl WorldStore for FsWorldStore {
    async fn create(&self, world: &str) -> anyhow::Result<()> {
        let dir = self.dir(world)?;
        anyhow::ensure!(!dir.exists(), "world {world} already exists");
        tokio::fs::create_dir_all(dir.join("chapters")).await?;
        Ok(())
    }

    async fn load(&self, world: &str) -> anyhow::Result<WorldSnapshot> {
        let dir = self.dir(world)?;
        anyhow::ensure!(dir.is_dir(), "world {world} not found");
        let files = read_files(&dir).await?;
        Ok(WorldSnapshot {
            revision: revision_of(&files),
            files,
        })
    }

    async fn save(
        &self,
        world: &str,
        base: &Revision,
        changes: Vec<Change>,
    ) -> Result<Revision, SaveError> {
        let _guard = self.write.lock().await;
        let dir = self.dir(world)?;
        let current = self.load(world).await?;
        if &current.revision != base {
            return Err(SaveError::Conflict {
                current: current.revision,
            });
        }
        for change in &changes {
            match change {
                Change::Put { path, body } => {
                    let p = dir.join(path.as_str());
                    if let Some(parent) = p.parent() {
                        tokio::fs::create_dir_all(parent)
                            .await
                            .map_err(anyhow::Error::from)?;
                    }
                    tokio::fs::write(&p, body)
                        .await
                        .map_err(anyhow::Error::from)?;
                }
                Change::Delete { path } => {
                    match tokio::fs::remove_file(dir.join(path.as_str())).await {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                        Err(e) => return Err(anyhow::Error::from(e).into()),
                    }
                }
            }
        }
        Ok(revision_of(&apply_changes(&current, &changes)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../world/tests/fixtures")
    }

    fn put(path: &str, body: &str) -> Change {
        Change::Put {
            path: FilePath::new(path).unwrap(),
            body: body.to_string(),
        }
    }

    #[tokio::test]
    async fn loads_chapters_and_text_only() {
        let store = FsWorldStore::new(fixture());
        let s = store.load("tiny").await.unwrap();
        let paths: Vec<&str> = s.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "chapters/00-setting.pug",
                "chapters/0001-ep.pug",
                "text/ep1.md"
            ]
        );
        assert_eq!(s.revision, revision_of(&s.files));
    }

    #[tokio::test]
    async fn save_writes_deletes_and_detects_outside_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsWorldStore::new(tmp.path());
        let id = "my-world";
        store.create(id).await.unwrap();
        let base = store.load(id).await.unwrap().revision;
        let rev = store
            .save(
                id,
                &base,
                vec![put("chapters/a.pug", "A"), put("text/t.md", "T")],
            )
            .await
            .unwrap();
        let rev = store
            .save(
                id,
                &rev,
                vec![Change::Delete {
                    path: FilePath::new("text/t.md").unwrap(),
                }],
            )
            .await
            .unwrap();
        assert!(!tmp.path().join("my-world/text/t.md").exists());
        assert_eq!(store.load(id).await.unwrap().revision, rev);

        // 外で書き換えられたら衝突
        std::fs::write(tmp.path().join("my-world/chapters/a.pug"), "edited").unwrap();
        let err = store
            .save(id, &rev, vec![put("chapters/b.pug", "B")])
            .await
            .unwrap_err();
        assert!(matches!(err, SaveError::Conflict { .. }));
    }

    #[tokio::test]
    async fn ignores_nested_and_other_files() {
        let tmp = tempfile::tempdir().unwrap();
        let w = tmp.path().join("w");
        std::fs::create_dir_all(w.join("chapters/sub")).unwrap();
        std::fs::write(w.join("chapters/a.pug"), "A").unwrap();
        std::fs::write(w.join("chapters/sub/b.pug"), "B").unwrap();
        std::fs::write(w.join("chapters/README.md"), "R").unwrap();
        std::fs::write(w.join("settings.json"), "{}").unwrap();
        let s = FsWorldStore::new(tmp.path()).load("w").await.unwrap();
        let paths: Vec<&str> = s.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["chapters/a.pug"]);
    }

    #[tokio::test]
    async fn rejects_world_ids_outside_root() {
        let store = FsWorldStore::new(fixture());
        for bad in ["../x", "a/b", "", "Tiny", "."] {
            assert!(store.load(bad).await.is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn write_snapshot_round_trips() {
        let store = FsWorldStore::new(fixture());
        let s = store.load("tiny").await.unwrap();
        let tmp = tempfile::tempdir().unwrap();
        write_snapshot(tmp.path(), &s.files).await.unwrap();
        assert_eq!(read_files(tmp.path()).await.unwrap(), s.files);
    }
}
