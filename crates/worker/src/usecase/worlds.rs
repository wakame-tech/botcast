//! 番組の世界（worldline）の入口。
//!
//! - 持ち主と題名は CMS の `worlds`、ファイル（章と本文）は git の repo（本番は Cloudflare Artifacts、手元は bare repo）
//! - repo の名前は `worlds` のレコード ID から [`repo_name`] で決める。ジョブの引数や持ち主が書ける項目からは受け取らない
//!   （Cloudflare の API トークンは namespace の全 repo を開けるので、権限の境界は「持ち主として `worlds` を読めたか」だけ）
//! - 世界を開く道はここの [`WorldAccess::open_as`] だけにする（ハンドラーごとに持ち主を確かめない）
//! - 開けるのは持ち主と、持ち主が `readers` に入れたユーザー。`worlds` は CMS では `read: owner` なので、
//!   worker はレコードをサービスとして読み、ここで持ち主・`readers` を確かめる

use super::cms_client::CmsClient;
use async_trait::async_trait;
use std::path::Path;
use std::sync::Arc;
use world::{copy_world, LintReport, Linter, WorldSnapshot, WorldStore};
use world_artifacts::ArtifactsRemotes;
use world_git::{GitWorldStore, LocalRemotes};

pub(crate) const WORLDS: &str = "worlds";

/// `worlds` のレコード ID から repo の名前を決める。ID の字種 `[A-Za-z0-9_:-]` の `:` を `.` にする
/// （ID に `.` は無いので一対一。Artifacts の repo 名の規則: 先頭は英数字、以降は英数字と `.` `_` `-`）
pub fn repo_name(world_id: &str) -> anyhow::Result<String> {
    anyhow::ensure!(
        super::voice_preview::is_valid_record_id(world_id),
        "{world_id:?} is not a valid world id"
    );
    Ok(format!("w-{}", world_id.replace(':', ".")))
}

/// `worlds` のレコードのうち worker が使うもの
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct WorldInfo {
    pub owner_id: Option<String>,
    pub timezone: Option<String>,
    /// 持ち主のほかに世界を読めるユーザー（`user:xxxx`）
    pub readers: Vec<String>,
}

impl WorldInfo {
    /// `user` が開いてよい世界か（持ち主か `readers` にいる）
    fn readable_by(&self, user: &str) -> bool {
        self.owner_id.as_deref() == Some(user) || self.readers.iter().any(|r| r == user)
    }
}

/// `worlds` のレコードを読む窓口（本番は CMS、テストはフェイク）
#[async_trait]
pub(crate) trait WorldRecords: Send + Sync {
    /// サービスとして読んだレコード（無ければ `None`）。誰が開けるかは [`WorldAccess::open_as`] が確かめる
    async fn world(&self, world_id: &str) -> anyhow::Result<Option<WorldInfo>>;
    /// `owner` の世界を作り、ID を返す
    async fn create_world_as(&self, owner: &str, title: &str) -> anyhow::Result<String>;
}

#[async_trait]
impl WorldRecords for CmsClient {
    async fn world(&self, world_id: &str) -> anyhow::Result<Option<WorldInfo>> {
        Ok(self
            .get_record_as_service(WORLDS, world_id)
            .await?
            .map(|r| WorldInfo {
                owner_id: r["owner_id"].as_str().map(str::to_string),
                timezone: r["data"]["timezone"].as_str().map(str::to_string),
                readers: r["data"]["readers"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default(),
            }))
    }

    async fn create_world_as(&self, owner: &str, title: &str) -> anyhow::Result<String> {
        self.create_record_as(WORLDS, serde_json::json!({ "title": title }), Some(owner))
            .await
    }
}

/// 読めることの確認を済ませた世界（repo の名前）
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenWorld {
    pub repo: String,
    /// 世界の時刻を読むタイムゾーン（IANA 名）。無ければ `None`
    pub timezone: Option<String>,
}

pub(crate) struct WorldAccess {
    pub records: Arc<dyn WorldRecords>,
    pub store: Arc<dyn WorldStore>,
}

impl WorldAccess {
    /// `user` が持ち主か `readers` にいる世界なら開く。無い・読めない世界はエラー（どれかは言わない）。
    /// 世界の書き込みの道は無い（取り込みは [`Self::create`] で作った持ち主の世界だけ）
    pub(crate) async fn open_as(&self, user: &str, world_id: &str) -> anyhow::Result<OpenWorld> {
        let repo = repo_name(world_id)?;
        // サービスとして読むので、持ち主・readers をここで必ず確かめる（管理者・サービスでも他人の世界は開かない）
        let found = self.records.world(world_id).await?.unwrap_or_default();
        anyhow::ensure!(
            found.readable_by(user),
            "世界が見つからないか、ジョブを積んだ人が読める世界ではありません"
        );
        Ok(OpenWorld {
            repo,
            timezone: found.timezone,
        })
    }

    /// `owner` の世界を作る（`worlds` のレコードと、空の repo）
    pub(crate) async fn create(&self, owner: &str, title: &str) -> anyhow::Result<String> {
        let id = self.records.create_world_as(owner, title).await?;
        self.store.create(&repo_name(&id)?).await?;
        Ok(id)
    }

    pub(crate) async fn load(&self, world: &OpenWorld) -> anyhow::Result<WorldSnapshot> {
        self.store.load(&world.repo).await
    }
}

/// 環境変数から世界の置き場所を作る。
/// `CLOUDFLARE_ACCOUNT_ID` と `CLOUDFLARE_API_TOKEN` があれば Artifacts、
/// 無くて `WORLD_GIT_ROOT` があればそのディレクトリの bare repo（開発用）、どちらも無ければ `None`
pub(crate) fn world_store_from_env() -> Option<Arc<dyn WorldStore>> {
    if let Some(remotes) = ArtifactsRemotes::from_env() {
        return Some(Arc::new(GitWorldStore::new(remotes)));
    }
    let root = std::env::var("WORLD_GIT_ROOT").ok()?;
    Some(Arc::new(GitWorldStore::new(LocalRemotes::new(root))))
}

/// 世界のファイルを一時ディレクトリに書き出して lint する
pub(crate) async fn lint_files(
    linter: &dyn Linter,
    files: &[world::WorldFile],
) -> anyhow::Result<LintReport> {
    let dir = tempfile::tempdir()?;
    world_fs::write_snapshot(dir.path(), files).await?;
    linter.lint(dir.path()).await
}

/// `world` コマンド（`src/bin/world.rs`）の中身。CMS と世界の置き場所は環境変数から
pub mod cli {
    use super::*;
    use world_fs::FsWorldStore;
    use worldline_runner::WorldlineCli;

    fn access() -> anyhow::Result<WorldAccess> {
        let store = world_store_from_env().ok_or_else(|| {
            anyhow::anyhow!(
                "世界の置き場所がありません（CLOUDFLARE_ACCOUNT_ID と CLOUDFLARE_API_TOKEN、または WORLD_GIT_ROOT）"
            )
        })?;
        Ok(WorldAccess {
            records: Arc::new(CmsClient::from_env()),
            store,
        })
    }

    /// `dir` を「親ディレクトリの store」と「世界の ID（ディレクトリ名）」に分ける
    fn split(dir: &Path) -> anyhow::Result<(FsWorldStore, String)> {
        let dir = dir.canonicalize()?;
        let name = dir
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| anyhow::anyhow!("bad dir {dir:?}"))?
            .to_string();
        let parent = dir
            .parent()
            .ok_or_else(|| anyhow::anyhow!("bad dir {dir:?}"))?;
        Ok((FsWorldStore::new(parent), name))
    }

    /// ディレクトリの世界を `owner` の新しい世界にし、ID を返す
    pub async fn import(dir: &Path, title: &str, owner: &str) -> anyhow::Result<String> {
        let (fs, name) = split(dir)?;
        // 章が 1 つも無いディレクトリ（世界でないもの）を黙って取り込まない
        let source = fs.load(&name).await?;
        anyhow::ensure!(
            source.files.iter().any(|f| f.path.is_chapter()),
            "{} has no chapters/*.pug",
            dir.display()
        );
        let access = access()?;
        let id = access.create(owner, title).await?;
        let world = access.open_as(owner, &id).await?;
        copy_world(&fs, &name, access.store.as_ref(), &world.repo).await?;
        Ok(id)
    }

    /// `owner` の世界をディレクトリに写す（ディレクトリは既にあること）。写した版を返す
    pub async fn export(world_id: &str, dir: &Path, owner: &str) -> anyhow::Result<String> {
        let (fs, name) = split(dir)?;
        let access = access()?;
        let world = access.open_as(owner, world_id).await?;
        let rev = copy_world(access.store.as_ref(), &world.repo, &fs, &name).await?;
        Ok(rev.0)
    }

    /// `owner` の世界を lint する（ジョブ `lintWorld` と同じ道）。版と結果を返す
    pub async fn lint(world_id: &str, owner: &str) -> anyhow::Result<(String, LintReport)> {
        let access = access()?;
        let world = access.open_as(owner, world_id).await?;
        let snapshot = access.load(&world).await?;
        let report = lint_files(&WorldlineCli::from_env(), &snapshot.files).await?;
        Ok((snapshot.revision.0, report))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::collections::HashMap;
    use std::sync::Mutex;

    /// ID → 世界（持ち主・readers）
    #[derive(Default)]
    pub(crate) struct FakeRecords(pub Mutex<HashMap<String, WorldInfo>>);

    impl FakeRecords {
        /// `id` の世界の readers を足す
        pub(crate) fn add_reader(&self, id: &str, user: &str) {
            if let Some(w) = self.0.lock().unwrap().get_mut(id) {
                w.readers.push(user.to_string());
            }
        }
    }

    #[async_trait]
    impl WorldRecords for FakeRecords {
        async fn world(&self, id: &str) -> anyhow::Result<Option<WorldInfo>> {
            Ok(self.0.lock().unwrap().get(id).cloned())
        }

        async fn create_world_as(&self, owner: &str, _title: &str) -> anyhow::Result<String> {
            let mut m = self.0.lock().unwrap();
            let id = format!("w{}", m.len() + 1);
            m.insert(
                id.clone(),
                WorldInfo {
                    owner_id: Some(owner.to_string()),
                    ..Default::default()
                },
            );
            Ok(id)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::FakeRecords;
    use super::*;
    use world::memory::MemoryWorldStore;

    #[test]
    fn repo_names_come_from_record_ids() {
        assert_eq!(repo_name("abc123").unwrap(), "w-abc123");
        assert_eq!(repo_name("worlds:abc").unwrap(), "w-worlds.abc");
        assert!(repo_name("../x").is_err());
        assert!(repo_name("").is_err());
    }

    #[tokio::test]
    async fn the_owner_and_readers_open_a_world() {
        let records = Arc::new(FakeRecords::default());
        let access = WorldAccess {
            records: records.clone(),
            store: Arc::new(MemoryWorldStore::default()),
        };
        let id = access.create("user:a", "世界").await.unwrap();
        let world = access.open_as("user:a", &id).await.unwrap();
        assert_eq!(world.repo, format!("w-{id}"));
        assert!(access.load(&world).await.unwrap().files.is_empty());
        assert!(access.open_as("user:b", &id).await.is_err());
        assert!(access.open_as("user:a", "missing").await.is_err());
        // 持ち主が readers に入れた人は開ける。ほかの人は開けない
        records.add_reader(&id, "user:b");
        assert_eq!(
            access.open_as("user:b", &id).await.unwrap().repo,
            world.repo
        );
        assert!(access.open_as("user:c", &id).await.is_err());
    }

    /// fixture を手元の bare repo の世界に写し、本物の worldline で lint する（CMS は使わない）
    /// `cargo test -p worker -- --ignored git_world_lints_with_worldline`
    #[tokio::test]
    #[ignore = "needs the worldline CLI and git"]
    async fn git_world_lints_with_worldline() {
        let tmp = tempfile::tempdir().unwrap();
        let access = WorldAccess {
            records: Arc::new(FakeRecords::default()),
            store: Arc::new(GitWorldStore::new(LocalRemotes::new(tmp.path()))),
        };
        let id = access.create("user:a", "tiny").await.unwrap();
        let world = access.open_as("user:a", &id).await.unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../world/tests/fixtures");
        let fs = world_fs::FsWorldStore::new(&fixtures);
        copy_world(&fs, "tiny", access.store.as_ref(), &world.repo)
            .await
            .unwrap();
        let snapshot = access.load(&world).await.unwrap();
        assert_eq!(snapshot.files.len(), 3);
        let report = lint_files(&worldline_runner::WorldlineCli::from_env(), &snapshot.files)
            .await
            .unwrap();
        assert_eq!(report.exit, world::LintExit::Clean);
    }
}
