//! 置き場所を問わない世界の読み書き

use crate::path::FilePath;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 世界の 1 つのファイル
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldFile {
    pub path: FilePath,
    pub body: String,
}

/// 世界の版。置き場所ごとに意味が違い（CMS は `worlds` のレコードの version、作業ツリーは中身のハッシュ）、
/// 等しいかだけを比べる
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Revision(pub String);

/// ある版の世界のファイルの全部（`path` の順）
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorldSnapshot {
    pub revision: Revision,
    pub files: Vec<WorldFile>,
}

/// 世界への変更 1 つ
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Change {
    /// 作るか置き換える
    Put { path: FilePath, body: String },
    /// 消す（無ければ何もしない）
    Delete { path: FilePath },
}

#[derive(Debug, thiserror::Error)]
pub enum SaveError {
    /// 読んだ版から変わっていた（別の書き込みが先に入った）。読み直してやり直す
    #[error("world changed since revision was read (now {current:?})")]
    Conflict { current: Revision },
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

/// 世界の置き場所
#[async_trait]
pub trait WorldStore: Send + Sync {
    /// `world` の ID で空の世界を作る（ID は呼ぶ側が決める。既にあればエラー）
    async fn create(&self, world: &str) -> anyhow::Result<()>;
    /// 世界の今の版を読む
    async fn load(&self, world: &str) -> anyhow::Result<WorldSnapshot>;
    /// `base` の版のままなら `changes` をまとめて書き、新しい版を返す（全部書くか、何も書かないか）
    async fn save(
        &self,
        world: &str,
        base: &Revision,
        changes: Vec<Change>,
    ) -> Result<Revision, SaveError>;
}

/// スナップショットに変更を当てたファイルの一覧（`path` の順。版は変えない）。
/// lint で「書かずに試す」ときに使う
pub fn apply_changes(snapshot: &WorldSnapshot, changes: &[Change]) -> Vec<WorldFile> {
    let mut files: BTreeMap<FilePath, String> = snapshot
        .files
        .iter()
        .map(|f| (f.path.clone(), f.body.clone()))
        .collect();
    for change in changes {
        match change {
            Change::Put { path, body } => {
                files.insert(path.clone(), body.clone());
            }
            Change::Delete { path } => {
                files.remove(path);
            }
        }
    }
    files
        .into_iter()
        .map(|(path, body)| WorldFile { path, body })
        .collect()
}

/// `from` の世界を `to` の世界に写す（`to` にだけあるファイルは消す）。`to` の新しい版を返す
pub async fn copy_world(
    from: &dyn WorldStore,
    from_world: &str,
    to: &dyn WorldStore,
    to_world: &str,
) -> Result<Revision, SaveError> {
    let source = from.load(from_world).await?;
    let target = to.load(to_world).await?;
    let mut changes: Vec<Change> = target
        .files
        .iter()
        .filter(|t| !source.files.iter().any(|s| s.path == t.path))
        .map(|t| Change::Delete {
            path: t.path.clone(),
        })
        .collect();
    changes.extend(source.files.into_iter().map(|f| Change::Put {
        path: f.path,
        body: f.body,
    }));
    to.save(to_world, &target.revision, changes).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::MemoryWorldStore;

    fn p(s: &str) -> FilePath {
        FilePath::new(s).unwrap()
    }

    fn put(path: &str, body: &str) -> Change {
        Change::Put {
            path: p(path),
            body: body.to_string(),
        }
    }

    fn snapshot(files: &[(&str, &str)]) -> WorldSnapshot {
        WorldSnapshot {
            revision: Revision("1".to_string()),
            files: files
                .iter()
                .map(|(path, body)| WorldFile {
                    path: p(path),
                    body: body.to_string(),
                })
                .collect(),
        }
    }

    #[test]
    fn apply_changes_puts_replaces_deletes_and_sorts() {
        let s = snapshot(&[("chapters/01.pug", "a"), ("text/x.md", "x")]);
        let files = apply_changes(
            &s,
            &[
                put("chapters/00.pug", "new"),
                put("chapters/01.pug", "b"),
                Change::Delete {
                    path: p("text/x.md"),
                },
                Change::Delete {
                    path: p("text/missing.md"),
                },
            ],
        );
        let got: Vec<(&str, &str)> = files
            .iter()
            .map(|f| (f.path.as_str(), f.body.as_str()))
            .collect();
        assert_eq!(
            got,
            vec![("chapters/00.pug", "new"), ("chapters/01.pug", "b")]
        );
    }

    #[test]
    fn change_serializes_with_op_tag() {
        let c: Change =
            serde_json::from_str(r#"{ "op": "put", "path": "text/a.md", "body": "x" }"#).unwrap();
        assert_eq!(c, put("text/a.md", "x"));
        assert!(
            serde_json::from_str::<Change>(r#"{ "op": "delete", "path": "../a.md" }"#).is_err()
        );
    }

    #[tokio::test]
    async fn save_rejects_stale_revision() {
        let store = MemoryWorldStore::default();
        let id = "t";
        store.create(id).await.unwrap();
        let base = store.load(id).await.unwrap().revision;
        store
            .save(id, &base, vec![put("chapters/a.pug", "1")])
            .await
            .unwrap();
        let err = store
            .save(id, &base, vec![put("chapters/a.pug", "2")])
            .await
            .unwrap_err();
        assert!(matches!(err, SaveError::Conflict { .. }));
    }

    #[tokio::test]
    async fn copy_world_makes_target_equal_to_source() {
        let from = MemoryWorldStore::default();
        let to = MemoryWorldStore::default();
        let a = "a";
        from.create(a).await.unwrap();
        let rev = from.load(a).await.unwrap().revision;
        from.save(
            a,
            &rev,
            vec![put("chapters/a.pug", "A"), put("text/t.md", "T")],
        )
        .await
        .unwrap();
        let b = "b";
        to.create(b).await.unwrap();
        let rev = to.load(b).await.unwrap().revision;
        to.save(b, &rev, vec![put("chapters/old.pug", "old")])
            .await
            .unwrap();

        copy_world(&from, a, &to, b).await.unwrap();

        assert_eq!(
            to.load(b).await.unwrap().files,
            from.load(a).await.unwrap().files
        );
    }
}
