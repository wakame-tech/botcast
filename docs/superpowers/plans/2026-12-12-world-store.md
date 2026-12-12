# 世界の保存（段階 1）Implementation Plan

> **改訂（2026-12-12）: 世界のファイルは Cloudflare Artifacts の repo に置く。** Task 1〜6 と Task 8 の前半（`world` コマンド）は実装済み。Task 7（`world-cms`）は実装したが Artifacts に移ったので消した（`world_files` も作らない）。残りは末尾の「改訂: Artifacts」の Task A1〜A7 で進める（元の Task 9〜12 は A4〜A7 に置き換える）。

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** worldline の世界（`chapters/*.pug` と `text/*.md`）を、git の作業ツリーと botcast-cms のどちらにも同じ抽象（`WorldStore`）で読み書きでき、CMS の世界を `worldline lint` にかけられるようにする。

**Architecture:** 型と trait だけの `world` crate を抽象化層にし、インフラ層の実装を crate に分ける: `world-fs`（git の作業ツリー。commit / push はしない）、`world-cms`（botcast-cms。生成物の `cms-client` を直接呼ぶ）、`worldline-runner`（`worldline` CLI の実行）。worker はこれらを組み合わせて、取り込み・書き出しの CLI（`world` バイナリ）とジョブ `lintWorld` を持つ。LLM のツールは読めるコレクションを許可リストで絞る。

**Tech Stack:** Rust 2021、async-trait、tokio、cms-client（openapi-generator の生成物）、worldline 0.8.0 の CLI、clap

**設計:** `docs/superpowers/specs/2026-12-12-world-design.md`

**範囲外（別の計画）:** web の章の編集、生成への組み込み（段階 2・3）、エピソードと章の結び付き（`episodes` 側に持たせる）

---

## 決めたこと（設計メモからの差分）

- **ファイルの集まりとして運ぶ。** 世界のディレクトリには `chapters/*.pug` のほかに本文 `text/*.md` があるので、trait は「章」でなく「ファイル」（`path` と `body`）を運ぶ。CMS のコレクションは `chapters` でなく `world_files`
- **botcast 固有の項目は世界のファイルに持たせない。** `status` / `episode_id` / `lint` は段階 3 で `episodes` 側に置く。CMS の更新は `data` を丸ごと置き換えるので、1 つのレコードを store と worker が別々に書くと項目が消えるため。`order` は `path`（`0012-ep.pug` の頭の番号）から導き、正本を二重にしない
- **版（`Revision`）は中身を問わない文字列。** CMS は `worlds` のレコードの `version`、作業ツリーは全ファイルの SHA-256。保存は「読んだ版のままなら書く」の楽観ロック
- **持ち主は trait に出さない。** CMS の実装のコンストラクタで `X-On-Behalf-Of` を受ける
- **`world-cms` は worker の `CmsClient` を使わない。** `CmsClient` は worker の `pub(crate)` で、worker がこの crate に依存するので逆向きは循環になる。collection の ID の解決・batch・`cms.request` の span は自前で持つ（`CmsClient` の切り出しは今回はしない）
- **章は `chapters/` の直下、本文は `text/` の直下だけ。** worldline 0.8.0 は `chapters/` の下の入れ子のディレクトリを読まない（入れ子に違反の章を置いても lint は 0 件だった）。本文の置き場は設定の章の `chapter(text=…)`（既定 `text`）で変えられるが、`text` だけを扱う。store と lint が同じファイルの集まりを見るように、`FilePath` で入れ子とほかの置き場を弾く
- **`worldline_version` は持たない。** 設計メモにあった `worlds.worldline_version` は、版ごとに保存を分ける仕組みが今は無いので落とす。代わりに worker の起動時に `worldline --version` をログに出す（無ければ warn）
- **LLM のツールは許可リストで絞る。** 台本生成の LLM が読んでよいコレクションを `podcasts` / `episodes` / `mails` に限る（世界と、`lintWorld` のジョブが本文を持つ `jobs` を読ませない。閉じる側に倒す）
- **lint の差は skill と同じ鍵で取る。** `{rule, sev, msg, data, facts（並べ替え）, who（並べ替え）}` の集合の差（worldline の `skill/SKILL.md`「PR の上で進める」の jq と同じ）

## ファイルの構成

| ファイル | 役割 |
|---|---|
| `crates/world/src/lib.rs` | 公開する型と trait の再公開 |
| `crates/world/src/path.rs` | `FilePath`（世界の中の相対パス。`chapters/*.pug` か `text/*.md`） |
| `crates/world/src/store.rs` | `WorldFile` / `Revision` / `WorldSnapshot` / `Change` / `SaveError` / `WorldStore` / `apply_changes` / `copy_world` |
| `crates/world/src/lint.rs` | `LintReport` / `LintCounts` / `LintDelta` / `delta` / `Linter` |
| `crates/world/src/memory.rs` | `MemoryWorldStore`（feature `testing`。他の crate のテスト用） |
| `crates/world-fs/src/lib.rs` | `FsWorldStore`（作業ツリー）と `write_snapshot`（一時ディレクトリへの書き出し） |
| `crates/world-cms/src/lib.rs` | `CmsConn` / `CmsWorldStore`、レコードの `data` を作る関数 |
| `crates/world-cms/src/trace.rs` | `cms.request` の span |
| `crates/worldline-runner/src/lib.rs` | `WorldlineCli`（`Linter` の実装） |
| `crates/worker/src/usecase/collections.rs` | `worlds` / `world_files` のスキーマと seed、`podcasts.world_id` |
| `crates/worker/src/bin/world.rs` | 取り込み・書き出しの CLI |
| `crates/worker/src/usecase/world_lint.rs` | ジョブ `lintWorld` |
| `crates/worker/src/usecase/job_queue.rs` / `worker.rs` | `lintWorld` を `interactive` のランナーに登録 |
| `crates/agent-kit/src/mcp_client.rs` | ツールの呼び出しの前に弾く guard |
| `crates/worker/src/usecase/mcp_client.rs` / `script_agent.rs` | 読めるコレクションの許可リストの guard を付ける |
| `deploy/selfhost/Dockerfile.worker` | `worldline` CLI を入れる |
| `CLAUDE.md` / `ARCHITECTURE.md` / 設計メモ | 構成と約束を書く |

テスト用の世界（2 つとも `worldline lint` 0.8.0 で確かめ済み。正常は終了コード 0・指摘なし、壊れたものは終了コード 1・`names` の error が 1 件）:

`crates/world/tests/fixtures/tiny/chapters/00-setting.pug`

```pug
doctype xml
chapter(unit="initial" title="設定集" text="text")
  place#W(type="root" name="全世界")
    place#studio(type="site" name="スタジオ" hours="always")
  person#mio(name="澪")
```

`crates/world/tests/fixtures/tiny/chapters/0001-ep.pug`

```pug
doctype xml
chapter(unit="ep1" title="第1回")
  scene(date="2026-12-12")
    ev.mio(at="studio" time="21:00") 澪が第1回を配信する
```

`crates/world/tests/fixtures/tiny/text/ep1.md`

```markdown
# 第1回
```

壊れた章（`0002-ep.pug`。テストの中で足す）:

```pug
doctype xml
chapter(unit="ep2" title="第2回")
  scene(date="2026-12-19")
    ev.mio(at="nowhere" time="21:00") 澪がどこでもない場所で配信する
```

---

### Task 1: `world` crate の骨組みと `FilePath`

**Files:**
- Create: `crates/world/Cargo.toml`
- Create: `crates/world/src/lib.rs`
- Create: `crates/world/src/path.rs`

- [ ] **Step 1: Cargo.toml を書く**

```toml
[package]
name = "world"
version = "0.1.0"
edition = "2021"
description = "worldline の世界をファイルの集まりとして読み書きする抽象（型と trait だけ。I/O の実装は world-fs / world-cms）"

[features]
# 他の crate のテストで使うメモリの WorldStore
testing = []

[dependencies]
anyhow = "1.0.86"
async-trait = "0.1.83"
serde = { version = "1.0", features = ["derive"] }
serde_json = "1.0"
thiserror = "1.0.64"
tokio = { version = "1.39.3", features = ["sync"] }

[dev-dependencies]
tokio = { version = "1.39.3", features = ["macros", "rt-multi-thread", "sync"] }
```

- [ ] **Step 2: 失敗するテストを書く**

`crates/world/src/path.rs`:

```rust
//! 世界の中のファイルの相対パス

use serde::{Deserialize, Serialize};
use std::fmt;

/// パスの長さの上限（バイト）
pub const MAX_PATH_LEN: usize = 200;

/// 世界の中のファイルの相対パス。`chapters/<名前>.pug`（章）か `text/<名前>.md`（本文）だけを許す。
/// 入れ子は不可（worldline は `chapters/` の入れ子を読まないので、store と lint の見るファイルを揃える）。
/// 絶対パス・`..`・`.`・空の要素・バックスラッシュも不可（書き出し先の外に書かせない）
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FilePath(String);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("invalid world file path {path:?}: {reason}")]
pub struct InvalidPath {
    pub path: String,
    pub reason: &'static str,
}

impl FilePath {
    pub fn new(path: impl Into<String>) -> Result<Self, InvalidPath> {
        todo!()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 章（`chapters/` の下の `.pug`）か
    pub fn is_chapter(&self) -> bool {
        self.0.starts_with("chapters/")
    }
}

impl fmt::Display for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for FilePath {
    type Error = InvalidPath;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::new(s)
    }
}

impl From<FilePath> for String {
    fn from(p: FilePath) -> Self {
        p.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_chapters_and_text() {
        assert!(FilePath::new("chapters/00-setting.pug").is_ok());
        assert!(FilePath::new("text/ep1.md").is_ok());
        assert!(FilePath::new("chapters/00.pug").unwrap().is_chapter());
        assert!(!FilePath::new("text/ep1.md").unwrap().is_chapter());
    }

    #[test]
    fn rejects_paths_outside_the_world() {
        for bad in [
            "",
            "/chapters/a.pug",
            "chapters/../a.pug",
            "chapters/./a.pug",
            "chapters//a.pug",
            "chapters\\a.pug",
            "chapters/a.md",
            "text/a.pug",
            "settings.json",
            "chapters/.pug",
            "chapters/sub/01.pug",
            "text/sub/a.md",
        ] {
            assert!(FilePath::new(bad).is_err(), "{bad} should be rejected");
        }
        let long = format!("chapters/{}.pug", "a".repeat(MAX_PATH_LEN));
        assert!(FilePath::new(long).is_err());
    }

    #[test]
    fn deserializes_with_validation() {
        let ok: FilePath = serde_json::from_str("\"text/a.md\"").unwrap();
        assert_eq!(ok.as_str(), "text/a.md");
        assert!(serde_json::from_str::<FilePath>("\"../a.md\"").is_err());
    }
}
```

`crates/world/src/lib.rs`:

```rust
//! worldline の世界（`chapters/*.pug` の章と `text/*.md` の本文）を、ファイルの集まりとして読み書きする抽象。
//! 置き場所の実装は別の crate（`world-fs`: git の作業ツリー、`world-cms`: botcast-cms）、
//! lint の実行は `worldline-runner`

pub mod path;

pub use path::{FilePath, InvalidPath, MAX_PATH_LEN};
```

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p world`
Expected: FAIL（`not yet implemented` で panic）

- [ ] **Step 4: 実装する**

`FilePath::new` を置き換える:

```rust
    pub fn new(path: impl Into<String>) -> Result<Self, InvalidPath> {
        let path = path.into();
        let err = |reason| InvalidPath {
            path: path.clone(),
            reason,
        };
        if path.is_empty() {
            return Err(err("empty"));
        }
        if path.len() > MAX_PATH_LEN {
            return Err(err("too long"));
        }
        if path.contains('\\') {
            return Err(err("backslash"));
        }
        let parts: Vec<&str> = path.split('/').collect();
        if parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == "..")
        {
            return Err(err("empty, '.' or '..' component"));
        }
        let ext = match parts[0] {
            "chapters" => ".pug",
            "text" => ".md",
            _ => return Err(err("must be under chapters/ or text/")),
        };
        if parts.len() != 2 {
            return Err(err("must be directly under chapters/ or text/"));
        }
        let file = parts[1];
        if !file.ends_with(ext) || file.len() == ext.len() {
            return Err(err("chapters/ needs .pug, text/ needs .md"));
        }
        Ok(Self(path))
    }
```

- [ ] **Step 5: 通ることを確かめる**

Run: `cargo test -p world`
Expected: PASS（3 件）

- [ ] **Step 6: Commit**

```bash
git add crates/world
git commit -m "feat(world): 世界のファイルの相対パス FilePath"
```

### Task 2: `WorldStore` の trait と、変更の適用・写し

**Files:**
- Create: `crates/world/src/store.rs`
- Create: `crates/world/src/memory.rs`
- Modify: `crates/world/src/lib.rs`

- [ ] **Step 1: 型と trait を書く（テストは Step 2）**

`crates/world/src/store.rs`:

```rust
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
    /// 空の世界を作り、その ID を返す
    async fn create(&self, title: &str) -> anyhow::Result<String>;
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
    todo!()
}

/// `from` の世界を `to` の世界に写す（`to` にだけあるファイルは消す）。`to` の新しい版を返す
pub async fn copy_world(
    from: &dyn WorldStore,
    from_world: &str,
    to: &dyn WorldStore,
    to_world: &str,
) -> Result<Revision, SaveError> {
    todo!()
}
```

`crates/world/src/memory.rs`:

```rust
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
    async fn create(&self, title: &str) -> anyhow::Result<String> {
        let mut worlds = self.worlds.lock().await;
        let id = format!("w{}-{title}", worlds.len() + 1);
        worlds.insert(
            id.clone(),
            WorldSnapshot {
                revision: Revision("0".to_string()),
                files: vec![],
            },
        );
        Ok(id)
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
```

`crates/world/src/lib.rs` を置き換える:

```rust
//! worldline の世界（`chapters/*.pug` の章と `text/*.md` の本文）を、ファイルの集まりとして読み書きする抽象。
//! 置き場所の実装は別の crate（`world-fs`: git の作業ツリー、`world-cms`: botcast-cms）、
//! lint の実行は `worldline-runner`

pub mod path;
pub mod store;
#[cfg(any(test, feature = "testing"))]
pub mod memory;

pub use path::{FilePath, InvalidPath, MAX_PATH_LEN};
pub use store::{
    apply_changes, copy_world, Change, Revision, SaveError, WorldFile, WorldSnapshot, WorldStore,
};
```

- [ ] **Step 2: 失敗するテストを書く**

`crates/world/src/store.rs` の末尾に足す:

```rust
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
                Change::Delete { path: p("text/x.md") },
                Change::Delete { path: p("text/missing.md") },
            ],
        );
        let got: Vec<(&str, &str)> = files
            .iter()
            .map(|f| (f.path.as_str(), f.body.as_str()))
            .collect();
        assert_eq!(got, vec![("chapters/00.pug", "new"), ("chapters/01.pug", "b")]);
    }

    #[tokio::test]
    async fn save_rejects_stale_revision() {
        let store = MemoryWorldStore::default();
        let id = store.create("t").await.unwrap();
        let base = store.load(&id).await.unwrap().revision;
        store.save(&id, &base, vec![put("chapters/a.pug", "1")]).await.unwrap();
        let err = store
            .save(&id, &base, vec![put("chapters/a.pug", "2")])
            .await
            .unwrap_err();
        assert!(matches!(err, SaveError::Conflict { .. }));
    }

    #[tokio::test]
    async fn copy_world_makes_target_equal_to_source() {
        let from = MemoryWorldStore::default();
        let to = MemoryWorldStore::default();
        let a = from.create("a").await.unwrap();
        let rev = from.load(&a).await.unwrap().revision;
        from.save(&a, &rev, vec![put("chapters/a.pug", "A"), put("text/t.md", "T")])
            .await
            .unwrap();
        let b = to.create("b").await.unwrap();
        let rev = to.load(&b).await.unwrap().revision;
        to.save(&b, &rev, vec![put("chapters/old.pug", "old")]).await.unwrap();

        copy_world(&from, &a, &to, &b).await.unwrap();

        assert_eq!(
            to.load(&b).await.unwrap().files,
            from.load(&a).await.unwrap().files
        );
    }
}
```

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p world`
Expected: FAIL（`apply_changes` / `copy_world` の `todo!()`）

- [ ] **Step 4: 実装する**

`apply_changes` と `copy_world` を置き換える:

```rust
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
```

- [ ] **Step 5: 通ることを確かめる**

Run: `cargo test -p world`
Expected: PASS（6 件）

- [ ] **Step 6: Commit**

```bash
git add crates/world
git commit -m "feat(world): WorldStore の trait と変更の適用・世界の写し"
```

### Task 3: lint の結果と差（`world::lint`）

**Files:**
- Create: `crates/world/src/lint.rs`
- Modify: `crates/world/src/lib.rs`

- [ ] **Step 1: 失敗するテストを書く**

`crates/world/src/lint.rs`:

```rust
//! `worldline lint --json` の結果と、2 つの結果の指摘の差

use async_trait::async_trait;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

/// `worldline lint` の終了コードの意味
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LintExit {
    /// 0: 指摘なし
    Clean,
    /// 1: 違反がある
    Violations,
    /// 2: 未規定（か、頼られている穴）だけ
    Unspecified,
}

/// lint の結果（`json` は `worldline lint --json` の標準出力そのもの）
#[derive(Debug, Clone)]
pub struct LintReport {
    pub exit: LintExit,
    pub json: Value,
}

/// 重さごとの指摘の数
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LintCounts {
    pub error: usize,
    pub warn: usize,
    pub unknown: usize,
}

/// 2 つの結果の指摘の差
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LintDelta {
    /// 新しく出た指摘
    pub added: Vec<Value>,
    /// 消えた指摘
    pub resolved: Vec<Value>,
}

impl LintDelta {
    /// 違反（`unknown` 以外）を新しく足したか
    pub fn adds_violation(&self) -> bool {
        self.added.iter().any(|d| d["sev"] != "unknown")
    }
}

impl LintReport {
    pub fn counts(&self) -> LintCounts {
        todo!()
    }
}

/// 指摘を比べる鍵（worldline の skill の jq と同じ: `{rule, sev, msg, data, facts（並べ替え）, who（並べ替え）}`）。
/// 番号の事実 id は行を足すとずれるので、ずれた分は差に出る（skill と同じ扱い）
fn keys(report: &LintReport) -> BTreeSet<String> {
    todo!()
}

/// `base` から `head` で増えた・消えた指摘
pub fn delta(base: &LintReport, head: &LintReport) -> LintDelta {
    todo!()
}

/// 書き出した世界のディレクトリを lint する（本番は `worldline-runner`）
#[async_trait]
pub trait Linter: Send + Sync {
    async fn lint(&self, dir: &Path) -> anyhow::Result<LintReport>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(diags: Value) -> LintReport {
        LintReport {
            exit: LintExit::Clean,
            json: json!({ "diags": diags }),
        }
    }

    fn diag(rule: &str, sev: &str, facts: &[&str]) -> Value {
        json!({ "rule": rule, "sev": sev, "msg": "m", "data": {}, "facts": facts, "who": [], "branch": ["first"] })
    }

    #[test]
    fn counts_by_severity() {
        let r = report(json!([
            diag("names", "error", &["a"]),
            diag("order", "warn", &["b"]),
            diag("order", "unknown", &["c"]),
            diag("order", "unknown", &["d"]),
        ]));
        assert_eq!(
            r.counts(),
            LintCounts {
                error: 1,
                warn: 1,
                unknown: 2
            }
        );
    }

    #[test]
    fn delta_ignores_order_of_facts_and_extra_fields() {
        let base = report(json!([diag("names", "error", &["a", "b"])]));
        let mut same = diag("names", "error", &["b", "a"]);
        same["branch"] = json!(["other"]);
        let head = report(json!([same, diag("order", "unknown", &["c"])]));
        let d = delta(&base, &head);
        assert!(d.resolved.is_empty());
        assert_eq!(d.added.len(), 1);
        assert_eq!(d.added[0]["rule"], "order");
        assert!(!d.adds_violation());
    }

    #[test]
    fn delta_reports_new_violation_and_resolved() {
        let base = report(json!([diag("order", "warn", &["x"])]));
        let head = report(json!([diag("names", "error", &["y"])]));
        let d = delta(&base, &head);
        assert!(d.adds_violation());
        assert_eq!(d.resolved.len(), 1);
    }
}
```

`crates/world/src/lib.rs` の `pub mod path;` の次に `pub mod lint;` を足し、再公開に足す:

```rust
pub use lint::{delta, LintCounts, LintDelta, LintExit, LintReport, Linter};
```

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p world lint`
Expected: FAIL（`todo!()`）

- [ ] **Step 3: 実装する**

```rust
impl LintReport {
    pub fn counts(&self) -> LintCounts {
        let mut c = LintCounts::default();
        for d in self.json["diags"].as_array().into_iter().flatten() {
            match d["sev"].as_str() {
                Some("error") => c.error += 1,
                Some("warn") => c.warn += 1,
                Some("unknown") => c.unknown += 1,
                _ => {}
            }
        }
        c
    }
}

fn sorted(v: &Value) -> Value {
    let mut items: Vec<String> = v
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| x.to_string())
        .collect();
    items.sort();
    Value::from(items)
}

fn key(d: &Value) -> String {
    json!({
        "rule": d["rule"],
        "sev": d["sev"],
        "msg": d["msg"],
        "data": d["data"],
        "facts": sorted(&d["facts"]),
        "who": sorted(&d["who"]),
    })
    .to_string()
}

fn keys(report: &LintReport) -> BTreeSet<String> {
    report.json["diags"]
        .as_array()
        .into_iter()
        .flatten()
        .map(key)
        .collect()
}

pub fn delta(base: &LintReport, head: &LintReport) -> LintDelta {
    let (b, h) = (keys(base), keys(head));
    let pick = |report: &LintReport, others: &BTreeSet<String>| -> Vec<Value> {
        let mut seen = BTreeSet::new();
        report.json["diags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| {
                let k = key(d);
                !others.contains(&k) && seen.insert(k)
            })
            .cloned()
            .collect()
    };
    LintDelta {
        added: pick(head, &b),
        resolved: pick(base, &h),
    }
}
```

（`serde_json` の `json!` のキーは `BTreeMap` で並ぶので、`to_string()` は同じ中身なら同じ文字列になる。`serde_json` に `preserve_order` を有効にしている crate は無いことを `cargo tree -e features -i serde_json | grep preserve_order` で確かめる。出たら鍵を並べ替えてから文字列にする）

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p world`
Expected: PASS（9 件）

- [ ] **Step 5: Commit**

```bash
git add crates/world
git commit -m "feat(world): lint の結果の数と、skill と同じ鍵での指摘の差"
```

### Task 4: `world-fs`（git の作業ツリー）

**Files:**
- Create: `crates/world-fs/Cargo.toml`
- Create: `crates/world-fs/src/lib.rs`
- Create: `crates/world/tests/fixtures/tiny/...`（上の「テスト用の世界」の 3 ファイル）

前提: 作業ツリーの読み書きだけを行い、commit・push はしない（git の操作は人か worldline の skill が行う）。版は全ファイルの SHA-256 で、外で書き換えられたら衝突になる。

- [ ] **Step 1: テスト用の世界を置く**

上の「テスト用の世界」の 3 ファイルをそのまま作る。

Run: `worldline lint crates/world/tests/fixtures/tiny`
Expected: `lint: 0 error, 0 warn, 0 unknown`、終了コード 0

- [ ] **Step 2: Cargo.toml を書く**

```toml
[package]
name = "world-fs"
version = "0.1.0"
edition = "2021"
description = "世界をディレクトリ（git の作業ツリー）に置く WorldStore。commit / push はしない"

[dependencies]
world = { path = "../world" }
anyhow = "1.0.86"
async-trait = "0.1.83"
hex = "0.4.3"
sha2 = "0.10.8"
tokio = { version = "1.39.3", features = ["fs", "sync"] }

[dev-dependencies]
tempfile = "3"
tokio = { version = "1.39.3", features = ["fs", "macros", "rt-multi-thread", "sync"] }
```

- [ ] **Step 3: 失敗するテストを書く**

`crates/world-fs/src/lib.rs`:

```rust
//! 世界をディレクトリに置く [`WorldStore`]。
//!
//! - `root` の下の `<世界の ID>/` が 1 つの世界（worldline の世界のディレクトリ。git の作業ツリーでよい）
//! - 読み書きするのは `chapters/*.pug` と `text/*.md` だけ。ほかのファイル（`.git`、設定など）には触れない
//! - 版は全ファイルの `path` と本文の SHA-256。外で書き換えられていたら保存は衝突になる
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
        todo!()
    }
}

/// ファイルの一覧（`path` の順）の版
pub fn revision_of(files: &[WorldFile]) -> Revision {
    todo!()
}

/// `dir` の下の `chapters/*.pug` と `text/*.md` を読む（`path` の順）
pub async fn read_files(dir: &Path) -> anyhow::Result<Vec<WorldFile>> {
    todo!()
}

/// ファイルを `dir` に書き出す（lint のための一時ディレクトリなど。`dir` は空であること）
pub async fn write_snapshot(dir: &Path, files: &[WorldFile]) -> anyhow::Result<()> {
    todo!()
}

#[async_trait]
impl WorldStore for FsWorldStore {
    async fn create(&self, title: &str) -> anyhow::Result<String> {
        todo!()
    }

    async fn load(&self, world: &str) -> anyhow::Result<WorldSnapshot> {
        todo!()
    }

    async fn save(
        &self,
        world: &str,
        base: &Revision,
        changes: Vec<Change>,
    ) -> Result<Revision, SaveError> {
        todo!()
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
            vec!["chapters/00-setting.pug", "chapters/0001-ep.pug", "text/ep1.md"]
        );
        assert_eq!(s.revision, revision_of(&s.files));
    }

    #[tokio::test]
    async fn save_writes_deletes_and_detects_outside_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let store = FsWorldStore::new(tmp.path());
        let id = store.create("my-world").await.unwrap();
        assert_eq!(id, "my-world");
        let base = store.load(&id).await.unwrap().revision;
        let rev = store
            .save(&id, &base, vec![put("chapters/a.pug", "A"), put("text/t.md", "T")])
            .await
            .unwrap();
        let rev = store
            .save(
                &id,
                &rev,
                vec![Change::Delete {
                    path: FilePath::new("text/t.md").unwrap(),
                }],
            )
            .await
            .unwrap();
        assert!(!tmp.path().join("my-world/text/t.md").exists());

        // 外で書き換えられたら衝突
        std::fs::write(tmp.path().join("my-world/chapters/a.pug"), "edited").unwrap();
        let err = store
            .save(&id, &rev, vec![put("chapters/b.pug", "B")])
            .await
            .unwrap_err();
        assert!(matches!(err, SaveError::Conflict { .. }));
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
```

`Cargo.toml` のワークスペースは `crates/*` を拾うので追加は要らない。

- [ ] **Step 4: 失敗を確かめる**

Run: `cargo test -p world-fs`
Expected: FAIL（`todo!()`）

- [ ] **Step 5: 実装する**

`todo!()` の 7 か所を置き換える:

```rust
    fn dir(&self, world: &str) -> anyhow::Result<PathBuf> {
        let ok = !world.is_empty()
            && world
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        anyhow::ensure!(ok, "invalid world id {world:?} (use [a-z0-9-]+)");
        Ok(self.root.join(world))
    }
```

```rust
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
            let Ok(path) = FilePath::new(format!("{top}/{name}")) else { continue };
            let body = tokio::fs::read_to_string(entry.path()).await?;
            files.push(WorldFile { path, body });
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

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
```

```rust
    async fn create(&self, title: &str) -> anyhow::Result<String> {
        let dir = self.dir(title)?;
        anyhow::ensure!(!dir.exists(), "world {title} already exists");
        tokio::fs::create_dir_all(dir.join("chapters")).await?;
        Ok(title.to_string())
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
                        tokio::fs::create_dir_all(parent).await.map_err(anyhow::Error::from)?;
                    }
                    tokio::fs::write(&p, body).await.map_err(anyhow::Error::from)?;
                }
                Change::Delete { path } => match tokio::fs::remove_file(dir.join(path.as_str())).await {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(anyhow::Error::from(e).into()),
                },
            }
        }
        Ok(revision_of(&apply_changes(&current, &changes)))
    }
```

（ディレクトリへの書き込みは途中で失敗すると一部だけ書かれる。作業ツリーなので git で戻せる前提とし、doc コメントに書く: `//! - 保存は途中で失敗すると一部だけ書かれる（git で戻す）`）

- [ ] **Step 6: 通ることを確かめる**

Run: `cargo test -p world-fs`
Expected: PASS（4 件）。`loads_chapters_and_text_only` の並びは `FilePath` の文字列の順（`-` は `0` より小さいので `00-setting` が `0001-ep` より前）

- [ ] **Step 7: Commit**

```bash
git add crates/world-fs crates/world/tests
git commit -m "feat(world-fs): 世界をディレクトリ（git の作業ツリー）に置く WorldStore"
```

### Task 5: `worldline-runner`（CLI の実行）

**Files:**
- Create: `crates/worldline-runner/Cargo.toml`
- Create: `crates/worldline-runner/src/lib.rs`

- [ ] **Step 1: Cargo.toml を書く**

```toml
[package]
name = "worldline-runner"
version = "0.1.0"
edition = "2021"
description = "worldline の CLI を実行する Linter"

[dependencies]
world = { path = "../world" }
anyhow = "1.0.86"
async-trait = "0.1.83"
serde_json = "1.0"
tokio = { version = "1.39.3", features = ["process"] }
tracing = "0.1.37"

[dev-dependencies]
world-fs = { path = "../world-fs" }
tempfile = "3"
tokio = { version = "1.39.3", features = ["macros", "process", "rt-multi-thread"] }
```

- [ ] **Step 2: 失敗するテストを書く**

`crates/worldline-runner/src/lib.rs`:

```rust
//! `worldline` の CLI を子プロセスで実行する [`Linter`]。
//! バイナリは `WORLDLINE_BIN`（既定 `worldline`）。終了コード 0 / 1 / 2 は結果、3 とそれ以外は実行のエラー

use async_trait::async_trait;
use std::path::{Path, PathBuf};
use tracing::Instrument;
use world::{LintExit, LintReport, Linter};

pub struct WorldlineCli {
    bin: PathBuf,
}

impl WorldlineCli {
    pub fn new(bin: impl Into<PathBuf>) -> Self {
        Self { bin: bin.into() }
    }

    pub fn from_env() -> Self {
        Self::new(std::env::var("WORLDLINE_BIN").unwrap_or_else(|_| "worldline".to_string()))
    }

    /// `worldline --version` の版（`worldline 0.8.0` → `0.8.0`）
    pub async fn version(&self) -> anyhow::Result<String> {
        todo!()
    }
}

#[async_trait]
impl Linter for WorldlineCli {
    async fn lint(&self, dir: &Path) -> anyhow::Result<LintReport> {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world_fs::{read_files, write_snapshot};

    fn fixture() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../world/tests/fixtures/tiny")
    }

    const BROKEN: &str = "doctype xml\nchapter(unit=\"ep2\" title=\"第2回\")\n  scene(date=\"2026-12-19\")\n    ev.mio(at=\"nowhere\" time=\"21:00\") 澪がどこでもない場所で配信する\n";

    // 手元に worldline が無ければ `cargo test -p worldline-runner -- --ignored` で回す
    #[tokio::test]
    #[ignore = "needs the worldline CLI"]
    async fn lints_clean_and_broken_worlds() {
        let cli = WorldlineCli::from_env();
        assert!(cli.version().await.unwrap().starts_with("0."));

        let clean = cli.lint(&fixture()).await.unwrap();
        assert_eq!(clean.exit, LintExit::Clean);
        assert_eq!(clean.counts().error, 0);

        let tmp = tempfile::tempdir().unwrap();
        let files = read_files(&fixture()).await.unwrap();
        write_snapshot(tmp.path(), &files).await.unwrap();
        std::fs::write(tmp.path().join("chapters/0002-ep.pug"), BROKEN).unwrap();
        let broken = cli.lint(tmp.path()).await.unwrap();
        assert_eq!(broken.exit, LintExit::Violations);
        assert_eq!(broken.counts().error, 1);
        assert!(world::delta(&clean, &broken).adds_violation());
    }

    #[tokio::test]
    async fn missing_binary_is_an_error() {
        let cli = WorldlineCli::new("/nonexistent/worldline");
        assert!(cli.lint(&fixture()).await.is_err());
    }
}
```

- [ ] **Step 3: 失敗を確かめる**

Run: `cargo test -p worldline-runner -- --include-ignored`
Expected: FAIL（`todo!()`）

- [ ] **Step 4: 実装する**

```rust
    pub async fn version(&self) -> anyhow::Result<String> {
        let out = tokio::process::Command::new(&self.bin)
            .arg("--version")
            .output()
            .await?;
        anyhow::ensure!(out.status.success(), "worldline --version failed");
        let text = String::from_utf8(out.stdout)?;
        text.split_whitespace()
            .nth(1)
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("unexpected version output {text:?}"))
    }
```

```rust
    async fn lint(&self, dir: &Path) -> anyhow::Result<LintReport> {
        // span の guard（`enter`）は await をまたげない（!Send）ので instrument で包む
        let span = tracing::info_span!("worldline.lint", exit_code = tracing::field::Empty);
        let out = tokio::process::Command::new(&self.bin)
            .arg("lint")
            .arg(dir)
            .arg("--json")
            .output()
            .instrument(span.clone())
            .await
            .map_err(|e| anyhow::anyhow!("failed to run {:?}: {e}", self.bin))?;
        let code = out.status.code();
        span.record("exit_code", code.unwrap_or(-1));
        let exit = match code {
            Some(0) => LintExit::Clean,
            Some(1) => LintExit::Violations,
            Some(2) => LintExit::Unspecified,
            _ => anyhow::bail!(
                "worldline lint failed ({:?}): {}",
                code,
                String::from_utf8_lossy(&out.stderr)
            ),
        };
        let json = serde_json::from_slice(&out.stdout)
            .map_err(|e| anyhow::anyhow!("worldline lint --json is not JSON: {e}"))?;
        Ok(LintReport { exit, json })
    }
```

（span にはディレクトリ名も本文も入れない。終了コードだけ）

- [ ] **Step 5: 通ることを確かめる**

Run: `cargo test -p worldline-runner -- --include-ignored`
Expected: PASS（2 件。手元の `worldline` 0.8.0 で）

- [ ] **Step 6: Commit**

```bash
git add crates/worldline-runner
git commit -m "feat(worldline-runner): worldline lint を実行する Linter"
```

### Task 6: CMS のコレクション `worlds` / `world_files`

**Files:**
- Modify: `crates/worker/src/usecase/collections.rs`

- [ ] **Step 1: 失敗するテストを書く**

`collections.rs` の `mod tests` に足す:

```rust
    #[test]
    fn worlds_and_world_files_schemas() {
        let w = worlds_schema();
        assert!(valid(&w, json!({ "title": "世界", "head": 0 })));
        assert!(!valid(&w, json!({ "head": 0 })));
        assert!(!valid(&w, json!({ "title": "世界", "head": -1 })));

        let f = world_files_schema("wc");
        assert_eq!(f["properties"]["world_id"]["x-ref"], "wc");
        assert!(valid(
            &f,
            json!({ "world_id": "w1", "path": "chapters/00-setting.pug", "body": "doctype xml" })
        ));
        assert!(valid(&f, json!({ "world_id": "w1", "path": "text/ep1.md", "body": "" })));
        assert!(!valid(&f, json!({ "world_id": "w1", "path": "../x.pug", "body": "" })));
        assert!(!valid(&f, json!({ "world_id": "w1", "path": "chapters/a.md", "body": "" })));
        assert!(!valid(&f, json!({ "world_id": "w1", "path": "chapters/sub/a.pug", "body": "" })));
    }

    #[test]
    fn podcasts_can_point_to_a_world() {
        let s = podcasts_schema("s1", "w1");
        assert_eq!(s["properties"]["world_id"]["x-ref"], "w1");
    }
```

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p worker collections`
Expected: FAIL（`worlds_schema` が無い。`podcasts_schema` の引数が違う）

- [ ] **Step 3: 実装する**

`collections.rs` に足す（`user_settings_access` の下）:

```rust
/// 世界: 裏設定を含むので、読めるのも持ち主（とサービス）だけ
fn worlds_access() -> Value {
    json!({ "read": "owner", "write": "owner" })
}

/// 世界のファイルのパス（`world::FilePath` と同じ規則。入れ子は不可）
const WORLD_FILE_PATH_PATTERN: &str = r"^(chapters/[^/]+\.pug|text/[^/]+\.md)$";

/// 世界（worldline）。`head` はファイルを書くたびに +1 する（保存は `version` の楽観ロック）
pub(crate) fn worlds_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "title": { "type": "string", "minLength": 1 },
            "head": { "type": "integer", "minimum": 0 }
        },
        "required": ["title", "head"],
        "additionalProperties": false
    })
}

/// 世界のファイル（`chapters/*.pug` の章と `text/*.md` の本文）
pub(crate) fn world_files_schema(worlds_id: &str) -> Value {
    json!({
        "type": "object",
        "properties": {
            "world_id": { "type": "string", "x-ref": worlds_id },
            "path": { "type": "string", "pattern": WORLD_FILE_PATH_PATTERN, "maxLength": 200 },
            "body": { "type": "string" }
        },
        "required": ["world_id", "path", "body"],
        "additionalProperties": false
    })
}
```

`podcasts_schema` の引数に `worlds_id: &str` を足し、`properties` に足す（`cast` の前）:

```rust
            // 番組の世界（worldline。任意）
            "world_id": { "type": "string", "x-ref": worlds_id },
```

`seed` の `podcasts` の作成の前で世界を作り、`podcasts_schema(&scripts, &worlds)` にする:

```rust
    let worlds = cms
        .ensure_collection("worlds", worlds_schema(), worlds_access())
        .await?;
    cms.ensure_collection("world_files", world_files_schema(&worlds), worlds_access())
        .await?;
```

既存のテストで `podcasts_schema("...")` を呼んでいる所を `podcasts_schema("...", "w1")` に直す（`grep -n "podcasts_schema(" crates/worker/src` で全部）。

CLAUDE.md の「CMS のコレクション」の一覧に `worlds` / `world_files` を足す。

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p worker collections`
Expected: PASS

- [ ] **Step 5: Commit**

```bash
git add crates/worker/src/usecase/collections.rs CLAUDE.md
git commit -m "feat(worker): 世界のコレクション worlds / world_files と podcasts.world_id"
```

### Task 7: `world-cms`（botcast-cms に置く `WorldStore`）

**Files:**
- Create: `crates/world-cms/Cargo.toml`
- Create: `crates/world-cms/src/lib.rs`
- Create: `crates/world-cms/src/trace.rs`
- Modify: `crates/worker/Cargo.toml`（dev-dependencies）
- Modify: `crates/worker/src/usecase/collections.rs`（スキーマを通るかのテスト）

- [ ] **Step 1: Cargo.toml を書く**

```toml
[package]
name = "world-cms"
version = "0.1.0"
edition = "2021"
description = "世界を botcast-cms（worlds / world_files）に置く WorldStore"

[dependencies]
world = { path = "../world" }
cms-client = { path = "../cms-client" }
anyhow = "1.0.86"
async-trait = "0.1.83"
reqwest = { version = "0.12.7", default-features = false }
serde_json = "1.0"
tokio = { version = "1.39.3", features = ["sync"] }
tracing = "0.1.37"

[dev-dependencies]
tokio = { version = "1.39.3", features = ["macros", "rt-multi-thread", "sync"] }
```

- [ ] **Step 2: span の helper を書く**

`crates/world-cms/src/trace.rs`（worker の `traced_cms_call_raw` と同じ形。CLAUDE.md の「span: CMS（`{METHOD} {パスのテンプレート}`）」の約束を守る）:

```rust
use cms_client::apis::Error as CmsError;
use tracing::Instrument;

/// CMS の呼び出し 1 回を span（`cms.request`）で包む。span にはメソッド・パスのテンプレート・失敗の状態コードだけを入れる
pub(crate) async fn traced<T, E>(
    method: &'static str,
    route: &'static str,
    call: impl std::future::Future<Output = Result<T, CmsError<E>>>,
) -> Result<T, CmsError<E>> {
    let span = tracing::info_span!(
        "cms.request",
        otel.name = format!("{method} {route}"),
        otel.kind = "client",
        http.request.method = method,
        url.template = route,
        http.response.status_code = tracing::field::Empty,
        otel.status_code = tracing::field::Empty,
    );
    let result = call.instrument(span.clone()).await;
    match &result {
        Ok(_) => {
            span.record("otel.status_code", "OK");
        }
        Err(e) => {
            if let CmsError::ResponseError(res) = e {
                span.record("http.response.status_code", res.status.as_u16());
            }
            span.record("otel.status_code", "ERROR");
        }
    }
    result
}

/// 生成クライアントのエラーを、状態コードと本文が分かる anyhow のエラーにする
pub(crate) fn cms_error<T: std::fmt::Debug>(e: CmsError<T>) -> anyhow::Error {
    match e {
        CmsError::ResponseError(res) => anyhow::anyhow!("CMS returned {}: {}", res.status, res.content),
        other => anyhow::Error::msg(other.to_string()).context("CMS request failed"),
    }
}
```

- [ ] **Step 3: レコードの形のテストを書く**

`crates/world-cms/src/lib.rs`:

```rust
//! 世界を botcast-cms に置く [`WorldStore`]。
//!
//! - 世界は `worlds` のレコード（`{ title, head }`）、ファイルは `world_files` のレコード（`{ world_id, path, body }`）
//! - 版は `worlds` のレコードの `version`。保存は batch 1 回（`worlds` の更新に `expected_version` を付け、
//!   ファイルの作成・更新・削除と一緒に、全部書くか何も書かない）
//! - 持ち主は [`CmsWorldStore::new`] の `owner`（`X-On-Behalf-Of`）。サービスのキーで持ち主として読み書きする
//! - スキーマの正本は worker の `collections.rs`。ここはその形のレコードを作るだけ

mod trace;

use async_trait::async_trait;
use cms_client::apis::{batch_api, collections_api, configuration::Configuration, record_api, Error as CmsError};
use cms_client::models;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;
use trace::{cms_error, traced};
use world::{Change, FilePath, Revision, SaveError, WorldFile, WorldSnapshot, WorldStore};

pub const WORLDS: &str = "worlds";
pub const WORLD_FILES: &str = "world_files";
/// 一覧を 1 回で読む件数
const PAGE: i32 = 200;

/// `worlds` のレコードの `data`
pub fn world_data(title: &str, head: i64) -> Value {
    json!({ "title": title, "head": head })
}

/// `world_files` のレコードの `data`
pub fn file_data(world_id: &str, file: &WorldFile) -> Value {
    json!({ "world_id": world_id, "path": file.path.as_str(), "body": file.body })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_data_shapes() {
        assert_eq!(world_data("t", 3), json!({ "title": "t", "head": 3 }));
        let f = WorldFile {
            path: FilePath::new("chapters/a.pug").unwrap(),
            body: "b".to_string(),
        };
        assert_eq!(
            file_data("w1", &f),
            json!({ "world_id": "w1", "path": "chapters/a.pug", "body": "b" })
        );
    }
}
```

worker の `Cargo.toml` の `[dependencies]` に足す（Task 8・9 でも使う）:

```toml
world = { path = "../world" }
world-fs = { path = "../world-fs" }
world-cms = { path = "../world-cms" }
worldline-runner = { path = "../worldline-runner" }
tempfile = "3"
```

`[dev-dependencies]` に足す:

```toml
world = { path = "../world", features = ["testing"] }
```

worker の `collections.rs` の `mod tests` に、store の作るレコードがスキーマを通るテストを足す:

```rust
    #[test]
    fn world_cms_records_match_schemas() {
        let file = world::WorldFile {
            path: world::FilePath::new("text/ep1.md").unwrap(),
            body: "# 第1回".to_string(),
        };
        assert!(valid(&worlds_schema(), world_cms::world_data("世界", 0)));
        assert!(valid(&world_files_schema("wc"), world_cms::file_data("w1", &file)));
    }
```

Run: `cargo test -p world-cms && cargo test -p worker world_cms_records`
Expected: PASS

- [ ] **Step 4: 接続と読み書きを実装する**

`lib.rs` の `world_data` の上に足す:

```rust
/// CMS の接続（設定とテナントと、コレクション名 → ID のキャッシュ）。持ち主ごとの [`CmsWorldStore`] で共有する
pub struct CmsConn {
    config: Configuration,
    tenant: String,
    collection_ids: Mutex<HashMap<String, String>>,
}

impl CmsConn {
    pub fn new(base_url: &str, tenant: &str, api_key: Option<String>) -> Self {
        let config = Configuration {
            base_path: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.map(|key| cms_client::apis::configuration::ApiKey { prefix: None, key }),
            ..Configuration::new()
        };
        Self {
            config,
            tenant: tenant.to_string(),
            collection_ids: Mutex::new(HashMap::new()),
        }
    }

    /// worker と同じ環境変数（`CMS_URL` / `CMS_TENANT` / `API_KEY`）
    pub fn from_env() -> Self {
        let base_url = std::env::var("CMS_URL").unwrap_or_else(|_| "http://localhost:3002".to_string());
        let tenant = std::env::var("CMS_TENANT").unwrap_or_else(|_| "botcast".to_string());
        Self::new(&base_url, &tenant, std::env::var("API_KEY").ok())
    }

    /// コレクション名を ID（`collection:` 接頭辞なし）にする
    pub async fn collection_id(&self, name: &str) -> anyhow::Result<String> {
        let mut ids = self.collection_ids.lock().await;
        if let Some(id) = ids.get(name) {
            return Ok(id.clone());
        }
        let collections = traced(
            "GET",
            "/t/{tenantId}/collections",
            collections_api::collection_api_list(
                &self.config,
                collections_api::CollectionApiListParams {
                    tenant_id: self.tenant.clone(),
                    x_on_behalf_of: None,
                },
            ),
        )
        .await
        .map_err(cms_error)?;
        *ids = collections
            .into_iter()
            .map(|c| {
                let id = c.id.strip_prefix("collection:").unwrap_or(&c.id).to_string();
                (c.name, id)
            })
            .collect();
        ids.get(name)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("CMS collection '{name}' not found"))
    }
}

/// 持ち主として世界を読み書きする
pub struct CmsWorldStore {
    conn: Arc<CmsConn>,
    owner: Option<String>,
}

impl CmsWorldStore {
    /// `owner` は `user:<id>`（`X-On-Behalf-Of`）。`None` ならサービスとして（API キーのユーザーとして）読み書きする
    pub fn new(conn: Arc<CmsConn>, owner: Option<String>) -> Self {
        Self { conn, owner }
    }

    async fn read_world(&self, world: &str) -> anyhow::Result<models::Record> {
        traced(
            "GET",
            "/t/{tenantId}/records/{collectionId}/{recordId}",
            record_api::record_api_read(
                &self.conn.config,
                record_api::RecordApiReadParams {
                    tenant_id: self.conn.tenant.clone(),
                    collection_id: self.conn.collection_id(WORLDS).await?,
                    record_id: world.to_string(),
                    x_on_behalf_of: self.owner.clone(),
                    eval: None,
                    input: None,
                    vars: None,
                },
            ),
        )
        .await
        .map_err(cms_error)
    }

    /// 世界のファイルのレコードを全部読む（`path` → (レコード ID, 本文)）
    async fn read_files(&self, world: &str) -> anyhow::Result<Vec<(String, WorldFile)>> {
        let collection_id = self.conn.collection_id(WORLD_FILES).await?;
        let mut out = Vec::new();
        let mut offset = 0;
        loop {
            let page = traced(
                "GET",
                "/t/{tenantId}/records/{collectionId}",
                record_api::record_api_list(
                    &self.conn.config,
                    record_api::RecordApiListParams {
                        tenant_id: self.conn.tenant.clone(),
                        collection_id: collection_id.clone(),
                        x_on_behalf_of: self.owner.clone(),
                        filter: Some(vec![format!("world_id:eq:{world}")]),
                        sort: Some("path".to_string()),
                        order: None,
                        limit: Some(PAGE),
                        offset: Some(offset),
                        eval: None,
                        input: None,
                        vars: None,
                    },
                ),
            )
            .await
            .map_err(cms_error)?;
            // CMS が limit を切り詰めても欠けないように、空のページが返るまで読む
            if page.is_empty() {
                break;
            }
            let n = page.len() as i32;
            for r in page {
                let path = r.data["path"].as_str().unwrap_or_default().to_string();
                let path = FilePath::new(path)?;
                let body = r.data["body"].as_str().unwrap_or_default().to_string();
                out.push((r.id, WorldFile { path, body }));
            }
            offset += n;
        }
        out.sort_by(|a, b| a.1.path.cmp(&b.1.path));
        // 同じ path のレコードが 2 件あると、どちらを書き換えるか決まらない
        if let Some(w) = out.windows(2).find(|w| w[0].1.path == w[1].1.path) {
            anyhow::bail!("world {world} has two records for {}", w[0].1.path);
        }
        Ok(out)
    }
}

fn op(kind: models::batch_operation::Op, collection_id: &str) -> models::BatchOperation {
    models::BatchOperation::new(kind, collection_id.to_string())
}

#[async_trait]
impl WorldStore for CmsWorldStore {
    async fn create(&self, title: &str) -> anyhow::Result<String> {
        let record = traced(
            "POST",
            "/t/{tenantId}/records/{collectionId}",
            record_api::record_api_create(
                &self.conn.config,
                record_api::RecordApiCreateParams {
                    tenant_id: self.conn.tenant.clone(),
                    collection_id: self.conn.collection_id(WORLDS).await?,
                    create_or_update_record: models::CreateOrUpdateRecord::new(world_data(title, 0)),
                    x_on_behalf_of: self.owner.clone(),
                },
            ),
        )
        .await
        .map_err(cms_error)?;
        Ok(record.id)
    }

    async fn load(&self, world: &str) -> anyhow::Result<WorldSnapshot> {
        let record = self.read_world(world).await?;
        let files = self.read_files(world).await?.into_iter().map(|(_, f)| f).collect();
        Ok(WorldSnapshot {
            revision: Revision(record.version.to_string()),
            files,
        })
    }

    async fn save(
        &self,
        world: &str,
        base: &Revision,
        changes: Vec<Change>,
    ) -> Result<Revision, SaveError> {
        let record = self.read_world(world).await?;
        let current = Revision(record.version.to_string());
        if &current != base {
            return Err(SaveError::Conflict { current });
        }
        let worlds_id = self.conn.collection_id(WORLDS).await?;
        let files_id = self.conn.collection_id(WORLD_FILES).await?;
        let existing: HashMap<FilePath, String> = self
            .read_files(world)
            .await?
            .into_iter()
            .map(|(id, f)| (f.path, id))
            .collect();

        let title = record.data["title"].as_str().unwrap_or_default().to_string();
        let head = record.data["head"].as_i64().unwrap_or(0) + 1;
        let mut ops = vec![{
            let mut o = op(models::batch_operation::Op::Update, &worlds_id);
            o.record_id = Some(world.to_string());
            o.data = Some(world_data(&title, head));
            o.expected_version = Some(record.version);
            o
        }];
        for change in &changes {
            match change {
                Change::Put { path, body } => {
                    let file = WorldFile { path: path.clone(), body: body.clone() };
                    let mut o = match existing.get(path) {
                        Some(id) => {
                            let mut o = op(models::batch_operation::Op::Update, &files_id);
                            o.record_id = Some(id.clone());
                            o
                        }
                        None => op(models::batch_operation::Op::Create, &files_id),
                    };
                    o.data = Some(file_data(world, &file));
                    ops.push(o);
                }
                Change::Delete { path } => {
                    if let Some(id) = existing.get(path) {
                        let mut o = op(models::batch_operation::Op::Delete, &files_id);
                        o.record_id = Some(id.clone());
                        ops.push(o);
                    }
                }
            }
        }

        let result = traced(
            "POST",
            "/t/{tenantId}/batch",
            batch_api::batch_api_execute(
                &self.conn.config,
                batch_api::BatchApiExecuteParams {
                    tenant_id: self.conn.tenant.clone(),
                    batch_request: models::BatchRequest::new(ops),
                    x_on_behalf_of: self.owner.clone(),
                },
            ),
        )
        .await;
        match result {
            Ok(res) => {
                let version = res
                    .results
                    .first()
                    .and_then(|r| r.record.as_ref())
                    .map(|r| r.version)
                    .ok_or_else(|| anyhow::anyhow!("batch returned no world record"))?;
                Ok(Revision(version.to_string()))
            }
            Err(CmsError::ResponseError(res)) if res.status == reqwest::StatusCode::PRECONDITION_FAILED => {
                let current = Revision(self.read_world(world).await?.version.to_string());
                Err(SaveError::Conflict { current })
            }
            Err(e) => Err(cms_error(e).into()),
        }
    }
}
```

注意:
- `BatchResponse.results` は操作の順に 1 件ずつ（生成物で確認済み）。先頭が `worlds` の更新
- batch の `collection_id` に REST のパスと同じ ID（接頭辞なし）を渡してよいかは Step 6 の結合テストで確かめる

- [ ] **Step 5: ビルドを確かめる**

Run: `cargo check -p world-cms && cargo test -p world-cms`
Expected: PASS

- [ ] **Step 6: 実物の CMS への結合テストを書く**

`lib.rs` の `mod tests` に足す:

```rust
    /// `CMS_URL=... CMS_TENANT=... API_KEY=...（service） CMS_TEST_OWNER=user:xxxx cargo test -p world-cms -- --ignored against_cms`
    /// （先に worker の seed でコレクションを作っておく）
    #[tokio::test]
    #[ignore = "needs a running botcast-cms"]
    async fn round_trip_against_cms() {
        let owner = std::env::var("CMS_TEST_OWNER").ok();
        let store = CmsWorldStore::new(Arc::new(CmsConn::from_env()), owner);
        let id = store.create("結合テスト").await.unwrap();
        let s = store.load(&id).await.unwrap();
        let put = |p: &str, b: &str| Change::Put { path: FilePath::new(p).unwrap(), body: b.to_string() };
        let rev = store.save(&id, &s.revision, vec![put("chapters/a.pug", "A"), put("text/t.md", "T")]).await.unwrap();
        let rev = store
            .save(&id, &rev, vec![put("chapters/a.pug", "A2"), Change::Delete { path: FilePath::new("text/t.md").unwrap() }])
            .await
            .unwrap();
        let s = store.load(&id).await.unwrap();
        assert_eq!(s.revision, rev);
        assert_eq!(s.files.len(), 1);
        assert_eq!(s.files[0].body, "A2");
        // 古い版では書けない
        let err = store.save(&id, &Revision("1".to_string()), vec![put("chapters/b.pug", "B")]).await.unwrap_err();
        assert!(matches!(err, SaveError::Conflict { .. }));
    }
```

Run（CMS を立てた手元で）: `CMS_URL=... CMS_TENANT=... API_KEY=... CMS_TEST_OWNER=user:xxxx cargo test -p world-cms -- --ignored against_cms`
Expected: PASS。立てられなければ実行していないことを PR に書く

- [ ] **Step 7: Commit**

```bash
git add crates/world-cms crates/worker/Cargo.toml crates/worker/src/usecase/collections.rs Cargo.lock
git commit -m "feat(world-cms): 世界を botcast-cms に置く WorldStore"
```

### Task 8: 取り込み・書き出しの CLI（`world` バイナリ）

**Files:**
- Create: `crates/worker/src/bin/world.rs`

- [ ] **Step 1: 書く**

```rust
//! 世界をディレクトリ（git の作業ツリー）と botcast-cms のあいだで写す。
//!
//! ```bash
//! # 取り込み: ../worldline-fixtures/isekai を CMS の新しい世界にする（持ち主は user:xxxx）
//! cargo run -p worker --bin world -- import ../worldline-fixtures/isekai --title 異世界 --owner user:xxxx
//! # 書き出し: CMS の世界をディレクトリに写す（ディレクトリの chapters/ と text/ は CMS と同じになる）
//! cargo run -p worker --bin world -- export <world_id> ./isekai-out --owner user:xxxx
//! # lint: CMS の世界を一時ディレクトリに書き出して worldline lint（ジョブ lintWorld と同じ道）
//! cargo run -p worker --bin world -- lint <world_id> --owner user:xxxx
//! ```
//!
//! CMS の接続は worker と同じ環境変数（`CMS_URL` / `CMS_TENANT` / `API_KEY`）

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::sync::Arc;
use world::{copy_world, Linter, WorldStore};
use world_cms::{CmsConn, CmsWorldStore};
use world_fs::FsWorldStore;
use worldline_runner::WorldlineCli;

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// ディレクトリの世界を CMS の新しい世界にする
    Import {
        dir: PathBuf,
        #[arg(long)]
        title: String,
        /// 持ち主（`user:<id>`）
        #[arg(long)]
        owner: String,
    },
    /// CMS の世界をディレクトリに写す（ディレクトリは既にあること）
    Export {
        world_id: String,
        dir: PathBuf,
        #[arg(long)]
        owner: String,
    },
    /// CMS の世界を lint する（指摘の数と、違反の一覧を出す）
    Lint {
        world_id: String,
        #[arg(long)]
        owner: String,
    },
}

/// `dir` を「親ディレクトリの store」と「世界の ID（ディレクトリ名）」に分ける
fn split(dir: &std::path::Path) -> anyhow::Result<(FsWorldStore, String)> {
    let dir = dir.canonicalize()?;
    let name = dir
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow::anyhow!("bad dir {dir:?}"))?
        .to_string();
    let parent = dir.parent().ok_or_else(|| anyhow::anyhow!("bad dir {dir:?}"))?;
    Ok((FsWorldStore::new(parent), name))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let conn = Arc::new(CmsConn::from_env());
    match cli.command {
        Command::Import { dir, title, owner } => {
            let (fs, name) = split(&dir)?;
            // 章が 1 つも無いディレクトリ（世界でないもの）を黙って取り込まない
            let source = fs.load(&name).await?;
            anyhow::ensure!(
                source.files.iter().any(|f| f.path.is_chapter()),
                "{} has no chapters/*.pug",
                dir.display()
            );
            let cms = CmsWorldStore::new(conn, Some(owner));
            let id = cms.create(&title).await?;
            let rev = copy_world(&fs, &name, &cms, &id).await?;
            let n = cms.load(&id).await?.files.len();
            println!("imported {n} files into world {id} (revision {})", rev.0);
        }
        Command::Export { world_id, dir, owner } => {
            let (fs, name) = split(&dir)?;
            let cms = CmsWorldStore::new(conn, Some(owner));
            let rev = copy_world(&cms, &world_id, &fs, &name).await?;
            println!("exported world {world_id} to {} (revision {})", dir.display(), rev.0);
        }
        Command::Lint { world_id, owner } => {
            let cms = CmsWorldStore::new(conn, Some(owner));
            let snapshot = cms.load(&world_id).await?;
            let tmp = tempfile::tempdir()?;
            world_fs::write_snapshot(tmp.path(), &snapshot.files).await?;
            let report = WorldlineCli::from_env().lint(tmp.path()).await?;
            let c = report.counts();
            println!(
                "revision {}: {:?} ({} error, {} warn, {} unknown)",
                snapshot.revision.0, report.exit, c.error, c.warn, c.unknown
            );
            for d in report.json["diags"].as_array().into_iter().flatten() {
                if d["sev"] != "unknown" {
                    println!("{} {} {}", d["sev"], d["rule"], d["msg"]);
                }
            }
        }
    }
    Ok(())
}
```

注意: `FsWorldStore` の世界の ID は `[a-z0-9-]+`。ディレクトリ名がそれに合わなければ（`isekai` は合う）エラーになる。

- [ ] **Step 2: ビルドを確かめる**

Run: `cargo build -p worker --bin world`
Expected: 成功

- [ ] **Step 3: 往復を確かめる（CMS を立てた手元で）**

```bash
cp -r crates/world/tests/fixtures/tiny "$TMPDIR/tiny"
cargo run -p worker --bin world -- import "$TMPDIR/tiny" --title tiny --owner "$CMS_TEST_OWNER"
mkdir "$TMPDIR/tiny-out"
cargo run -p worker --bin world -- export <表示された world_id> "$TMPDIR/tiny-out" --owner "$CMS_TEST_OWNER"
diff -r crates/world/tests/fixtures/tiny "$TMPDIR/tiny-out"
worldline lint "$TMPDIR/tiny-out"
cargo run -p worker --bin world -- lint <world_id> --owner "$CMS_TEST_OWNER"
```

Expected: `diff` が何も出さない。lint が 2 回とも `0 error, 0 warn, 0 unknown`（`world lint` は `revision …: Clean (0 error, 0 warn, 0 unknown)`）。もう一つ、手元の大きな世界（`~/dev/worldline-fixtures/isekai`）でも往復し、`worldline lint --json` の結果が元のディレクトリと同じになることを `diff <(worldline lint A --json) <(worldline lint B --json)` で確かめる（章を読む順がファイル名の順であることもここで分かる）

- [ ] **Step 4: Commit**

```bash
git add crates/worker/src/bin/world.rs
git commit -m "feat(worker): 世界をディレクトリと CMS のあいだで写す world コマンド"
```

### Task 9: ジョブ `lintWorld`

**Files:**
- Create: `crates/worker/src/usecase/world_lint.rs`
- Modify: `crates/worker/src/usecase/mod.rs`
- Modify: `crates/worker/src/usecase/job_queue.rs`
- Modify: `crates/worker/src/worker.rs`

引数: `{ "type": "lintWorld", "worldId": "...", "changes"?: [Change] }`（`Change` は `{ "op": "put", "path", "body" }` / `{ "op": "delete", "path" }`）。
結果: `{ "revision", "base": { "exit", "counts" }, "draft"?: { "exit", "counts", "added", "resolved", "addsViolation" } }`。

- [ ] **Step 1: 失敗するテストを書く**

`crates/worker/src/usecase/world_lint.rs`:

```rust
//! 世界の lint（ジョブ `lintWorld`。queue `interactive`）。
//! CMS の世界を一時ディレクトリに書き出して lint し、`changes` があれば当てた写しも lint して指摘の差を返す。
//! 何も保存しない（web が保存の前に確かめるのに使う）

use agent_kit::jobs::{JobHandler, JobOutput, JobRecord};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use world::{apply_changes, delta, Change, LintReport, Linter, WorldFile, WorldStore};

pub(crate) const LINT_WORLD: &str = "lintWorld";

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum LintArgs {
    #[serde(rename_all = "camelCase")]
    LintWorld {
        world_id: String,
        #[serde(default)]
        changes: Vec<Change>,
    },
}

/// 世界の持ち主（`worlds` のレコードの `owner_id`）
#[async_trait]
pub(crate) trait WorldOwners: Send + Sync {
    async fn world_owner(&self, world_id: &str) -> anyhow::Result<Option<String>>;
}

/// 持ち主として読む [`WorldStore`] を作る
pub(crate) trait WorldStores: Send + Sync {
    fn for_owner(&self, owner: &str) -> Arc<dyn WorldStore>;
}

pub(crate) struct LintWorldHandler {
    pub owners: Arc<dyn WorldOwners>,
    pub stores: Arc<dyn WorldStores>,
    pub linter: Arc<dyn Linter>,
}

fn summary(r: &LintReport) -> Value {
    json!({ "exit": r.exit, "counts": r.counts() })
}

impl LintWorldHandler {
    async fn lint_files(&self, files: &[WorldFile]) -> anyhow::Result<LintReport> {
        let dir = tempfile::tempdir()?;
        world_fs::write_snapshot(dir.path(), files).await?;
        self.linter.lint(dir.path()).await
    }
}

#[async_trait]
impl JobHandler for LintWorldHandler {
    async fn authorize(&self, job: &JobRecord) -> Result<(), String> {
        todo!()
    }

    async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
        todo!()
    }

    fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(120)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_kit::jobs::JobData;
    use std::collections::HashMap;
    use world::memory::MemoryWorldStore;
    use world::{FilePath, LintExit};

    struct Owners(HashMap<String, String>);
    #[async_trait]
    impl WorldOwners for Owners {
        async fn world_owner(&self, id: &str) -> anyhow::Result<Option<String>> {
            Ok(self.0.get(id).cloned())
        }
    }

    struct Stores(Arc<MemoryWorldStore>);
    impl WorldStores for Stores {
        fn for_owner(&self, _owner: &str) -> Arc<dyn WorldStore> {
            self.0.clone()
        }
    }

    /// `chapters/bad.pug` があれば違反 1 件、無ければ指摘なしを返すフェイク
    struct FakeLinter;
    #[async_trait]
    impl Linter for FakeLinter {
        async fn lint(&self, dir: &std::path::Path) -> anyhow::Result<LintReport> {
            let bad = dir.join("chapters/bad.pug").exists();
            Ok(LintReport {
                exit: if bad { LintExit::Violations } else { LintExit::Clean },
                json: if bad {
                    json!({ "diags": [{ "rule": "names", "sev": "error", "msg": "m", "data": {}, "facts": ["x"], "who": [] }] })
                } else {
                    json!({ "diags": [] })
                },
            })
        }
    }

    async fn fixture() -> (LintWorldHandler, String) {
        let store = Arc::new(MemoryWorldStore::default());
        let id = store.create("t").await.unwrap();
        let rev = store.load(&id).await.unwrap().revision;
        store
            .save(&id, &rev, vec![Change::Put { path: FilePath::new("chapters/a.pug").unwrap(), body: "A".into() }])
            .await
            .unwrap();
        let handler = LintWorldHandler {
            owners: Arc::new(Owners(HashMap::from([(id.clone(), "user:a".to_string())]))),
            stores: Arc::new(Stores(store)),
            linter: Arc::new(FakeLinter),
        };
        (handler, id)
    }

    fn job(owner: &str, args: Value) -> JobRecord {
        JobRecord {
            id: "j1".to_string(),
            owner_id: Some(owner.to_string()),
            version: 1,
            created_at: None,
            data: JobData::from_value(&json!({ "args": args, "status": "running", "queue": "interactive" })).unwrap(),
        }
    }

    #[tokio::test]
    async fn only_the_world_owner_can_lint() {
        let (h, id) = fixture().await;
        let args = json!({ "type": "lintWorld", "worldId": id });
        assert!(h.authorize(&job("user:a", args.clone())).await.is_ok());
        assert!(h.authorize(&job("user:b", args)).await.is_err());
        assert!(h.authorize(&job("user:a", json!({ "type": "lintWorld", "worldId": "missing" }))).await.is_err());
    }

    #[tokio::test]
    async fn reports_base_and_draft_delta_without_saving() {
        let (h, id) = fixture().await;
        let args = json!({ "type": "lintWorld", "worldId": id, "changes": [{ "op": "put", "path": "chapters/bad.pug", "body": "x" }] });
        let mut out = JobOutput::default();
        h.run(&job("user:a", args), &mut out).await.unwrap();
        let result = out.result.unwrap();
        assert_eq!(result["base"]["exit"], "clean");
        assert_eq!(result["draft"]["exit"], "violations");
        assert_eq!(result["draft"]["addsViolation"], true);
        assert_eq!(result["draft"]["added"].as_array().unwrap().len(), 1);
        // 保存していない
        let s = h.stores.for_owner("user:a").load(&id).await.unwrap();
        assert_eq!(s.files.len(), 1);
    }
}
```

`usecase/mod.rs` に `pub(crate) mod world_lint;` を足す。

（`JobData::from_value` は `status` だけが必須で、`queue` が無ければ `default`。`JobOutput` は `Default` を持つ。どちらも `crates/agent-kit/src/jobs.rs` で確認済み）

- [ ] **Step 2: 失敗を確かめる**

Run: `cargo test -p worker world_lint`
Expected: FAIL（`todo!()`）

- [ ] **Step 3: 実装する**

```rust
    async fn authorize(&self, job: &JobRecord) -> Result<(), String> {
        let LintArgs::LintWorld { world_id, .. } =
            serde_json::from_value(job.data.args.clone()).map_err(|e| format!("invalid args: {e}"))?;
        let owner = self
            .owners
            .world_owner(&world_id)
            .await
            .map_err(|e| format!("{e:#}"))?
            .ok_or("世界が見つかりません")?;
        if job.owner_id.as_deref() != Some(owner.as_str()) {
            return Err("世界の持ち主ではありません".to_string());
        }
        Ok(())
    }

    async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
        let LintArgs::LintWorld { world_id, changes } =
            serde_json::from_value(job.data.args.clone()).map_err(|e| format!("invalid args: {e}"))?;
        let owner = job.owner_id.as_deref().ok_or("持ち主がいません")?;
        let store = self.stores.for_owner(owner);
        let snapshot = store.load(&world_id).await.map_err(|e| format!("{e:#}"))?;
        let base = self.lint_files(&snapshot.files).await.map_err(|e| format!("{e:#}"))?;
        let mut result = json!({ "revision": snapshot.revision, "base": summary(&base) });
        if !changes.is_empty() {
            let files = apply_changes(&snapshot, &changes);
            let draft = self.lint_files(&files).await.map_err(|e| format!("{e:#}"))?;
            let d = delta(&base, &draft);
            let mut s = summary(&draft);
            s["added"] = json!(d.added);
            s["resolved"] = json!(d.resolved);
            s["addsViolation"] = json!(d.adds_violation());
            result["draft"] = s;
        }
        out.result = Some(result);
        Ok(())
    }
```

`LintExit` の serde は `camelCase` なので `"clean"` / `"violations"` / `"unspecified"` になる。

- [ ] **Step 4: 通ることを確かめる**

Run: `cargo test -p worker world_lint`
Expected: PASS（2 件）

- [ ] **Step 5: 本番の部品をつなぐ**

`world_lint.rs` に足す:

```rust
use super::cms_client::CmsClient;
use world_cms::{CmsConn, CmsWorldStore};

#[async_trait]
impl WorldOwners for CmsClient {
    async fn world_owner(&self, world_id: &str) -> anyhow::Result<Option<String>> {
        // サービスとして読む（持ち主を確かめるため）。404 は `None`（`get_record_as_service` が返す）
        Ok(self
            .get_record_as_service(world_cms::WORLDS, world_id)
            .await?
            .and_then(|record| record["owner_id"].as_str().map(str::to_string)))
    }
}

/// CMS の世界を持ち主として読む
pub(crate) struct CmsWorldStores(pub Arc<CmsConn>);

impl WorldStores for CmsWorldStores {
    fn for_owner(&self, owner: &str) -> Arc<dyn WorldStore> {
        Arc::new(CmsWorldStore::new(self.0.clone(), Some(owner.to_string())))
    }
}
```

`job_queue.rs` の `interactive_runner` に `lintWorld` を足す:

```rust
pub(crate) fn interactive_runner(
    handler: PreviewVoiceHandler,
    lint: super::world_lint::LintWorldHandler,
    store: Arc<dyn JobStore>,
    worker_id: String,
) -> JobRunner {
    let handlers: HashMap<String, Arc<dyn JobHandler>> = HashMap::from([
        (PREVIEW_VOICE.to_string(), Arc::new(handler) as Arc<dyn JobHandler>),
        (super::world_lint::LINT_WORLD.to_string(), Arc::new(lint) as Arc<dyn JobHandler>),
    ]);
    JobRunner::new(store, handlers, worker_id, INTERACTIVE_QUEUE, 1)
        .with_retention(PREVIEW_RETENTION)
}
```

`interactive_runner` を呼んでいるのは `worker.rs` だけ（テストは `JobRunner::new` を直接使う）。

**ジョブの種類を CMS と web に足す。** `jobs` のスキーマが種類を列挙しているので、足さないと作成が 400 になる。

`collections.rs` の `jobs_schema` の `args.type` の `enum`:

```rust
                        "enum": ["generateAudio", "generateScript", "generateEpisode", "previewVoice", "lintWorld"]
```

`collections.rs` の `mod tests` に足す:

```rust
    #[test]
    fn jobs_accept_lint_world() {
        let s = jobs_schema();
        assert!(valid(
            &s,
            json!({ "args": { "type": "lintWorld", "worldId": "w1" }, "status": "queued", "queue": "interactive" })
        ));
    }
```

（`jobs_schema` の名前と引数は `grep -n "fn jobs_schema" crates/worker/src/usecase/collections.rs` のとおりに合わせる）

queue は積む側が決める（web は `web/src/lib/job_client.ts` の `queueOf`）。`lintWorld` を `default` に積むと、`default` のランナーは種類を知らないので `failed`（「知らない種類」）になる。web の型と queue を足す:

```ts
	| { type: "previewVoice"; voiceId: string; text?: string; count?: number }
	| { type: "lintWorld"; worldId: string; changes?: ({ op: "put"; path: string; body: string } | { op: "delete"; path: string })[] };
```

```ts
/** 試聴と世界の lint は待たされないように専用の枠（worker の `INTERACTIVE_QUEUE`）で実行する */
const queueOf = (args: JobArgs) =>
	args.type === "previewVoice" || args.type === "lintWorld" ? "interactive" : "default";
```

Run: `cd web && npm run check`
Expected: PASS

CLAUDE.md の「ジョブ」の `args.type` の一覧と queue の説明に `lintWorld` を足す。

`worker.rs` の `start_job_runner` で渡す:

```rust
        job_queue::PreviewVoiceHandler { /* 今のまま */ },
        crate::usecase::world_lint::LintWorldHandler {
            owners: provider.cms.clone(),
            // 起動時に版をログに出す（下の `log_worldline_version`）
            stores: Arc::new(crate::usecase::world_lint::CmsWorldStores(Arc::new(
                world_cms::CmsConn::from_env(),
            ))),
            linter: Arc::new(worldline_runner::WorldlineCli::from_env()),
        },
```

`worker.rs` の `start_job_runner` の先頭に足す（worldline が無くても worker は動かす。`lintWorld` だけが失敗する）:

```rust
    tokio::spawn(async {
        match worldline_runner::WorldlineCli::from_env().version().await {
            Ok(v) => tracing::info!(worldline.version = %v, "worldline CLI found"),
            Err(e) => tracing::warn!("worldline CLI not available (lintWorld will fail): {e:#}"),
        }
    });
```

- [ ] **Step 6: 全体を確かめる**

Run: `cargo test -p worker && cargo clippy -p worker -- -D warnings`
Expected: PASS

- [ ] **Step 7: Commit**

```bash
git add crates/worker web/src/lib/job_client.ts CLAUDE.md
git commit -m "feat(worker): 世界の lint のジョブ lintWorld（保存せずに変更を試す）"
```

### Task 10: LLM が読めるコレクションを許可リストで絞る

**Files:**
- Modify: `crates/agent-kit/src/mcp_client.rs`
- Modify: `crates/worker/src/usecase/mcp_client.rs`
- Modify: `crates/worker/src/usecase/script_agent.rs`

台本生成の LLM は、番組の持ち主の代理で CMS の読み取りツールを持つ。持ち主が読めるものは全部読めるので、`world_files`（裏設定）と、`lintWorld` のジョブ（`args.changes` に章の本文、`result` の指摘に事実の本文を持つ `jobs`）にも届く。断るコレクションを並べる方式は、増えたときに漏れるので、**読んでよいコレクション（`podcasts` / `episodes` / `mails`）の許可リスト**にする。

- `collectionId`（パス）があるツールは、それが許可リストに無ければ断る
- `RecordApi_referencedBy` は、結果を絞る `collection_id` を必須にし、それも許可リストに無ければ断る（指定しないと、指しているレコードをコレクションを問わず返すため）
- `collectionId` の無いツール（`CollectionApi_list`。コレクションの名前とスキーマだけ）は通す

- [ ] **Step 1: agent-kit に guard を足す（失敗するテスト）**

`agent-kit/src/mcp_client.rs` に足す:

```rust
/// ツールを呼ぶ前に名前と引数を見て、断るならその理由を返す（LLM にはツールのエラーとして返す）
pub type ToolGuard = std::sync::Arc<dyn Fn(&str, &Value) -> Option<String> + Send + Sync>;

/// guard が断れば、ツールのエラーとして返す本文
fn denied(guard: Option<&ToolGuard>, name: &str, arguments: &Value) -> Option<String> {
    guard.and_then(|g| g(name, arguments))
}
```

`McpClient` に `guard: Option<ToolGuard>` を足し（`spawn` では `None`）、足す:

```rust
    /// ツールを呼ぶ前の guard を付ける
    pub fn with_guard(mut self, guard: ToolGuard) -> Self {
        self.guard = Some(guard);
        self
    }
```

`call_tool_inner` の先頭（`merge_args` の前。LLM の引数を見る）に足す:

```rust
        if let Some(reason) = denied(self.guard.as_ref(), &name, &arguments) {
            return Ok((reason, true));
        }
```

`mod tests` に足す:

```rust
    #[test]
    fn denied_uses_guard_and_passes_without_one() {
        let guard: ToolGuard = std::sync::Arc::new(|name: &str, _args: &Value| {
            (name == "secret").then(|| "no".to_string())
        });
        assert_eq!(denied(Some(&guard), "secret", &Value::Null), Some("no".to_string()));
        assert_eq!(denied(Some(&guard), "ok", &Value::Null), None);
        assert_eq!(denied(None, "secret", &Value::Null), None);
    }
```

（`call_tool_inner` を子プロセス無しで呼ぶ仕組みは agent-kit に無いので、判定は `denied` で確かめ、呼び出しへのつなぎは Step 5 の結合テストで確かめる）

Run: `cargo test -p agent-kit denied`
Expected: PASS

- [ ] **Step 2: worker の guard を書く（失敗するテスト）**

`worker/src/usecase/mcp_client.rs` に足す:

```rust
/// 台本生成の LLM が読んでよいコレクションの名前
pub(crate) const LLM_READABLE_COLLECTIONS: &[&str] = &["podcasts", "episodes", "mails"];

/// `allowed`（コレクションの ID）以外を指す呼び出しを断る guard。
/// `RecordApi_referencedBy` は結果のコレクション（`collection_id`）も許可リストに入っていること
pub(crate) fn allow_collections(allowed: Vec<String>) -> agent_kit::mcp_client::ToolGuard {
    std::sync::Arc::new(move |name: &str, args: &Value| {
        let ok = |key: &str| {
            args[key]
                .as_str()
                .map(|c| c.strip_prefix("collection:").unwrap_or(c))
                .is_some_and(|c| allowed.iter().any(|a| a == c))
        };
        let path_ok = args.get("collectionId").is_none() || ok("collectionId");
        let refs_ok = name != "RecordApi_referencedBy" || ok("collection_id");
        (!(path_ok && refs_ok)).then(|| {
            format!(
                "このコレクションは読めません（読めるのは {} だけ）",
                LLM_READABLE_COLLECTIONS.join(" / ")
            )
        })
    })
}
```

`mod tests` に足す:

```rust
    #[test]
    fn guard_allows_only_listed_collections() {
        let g = allow_collections(vec!["p".to_string(), "e".to_string(), "m".to_string()]);
        let j = |v: serde_json::Value| v;
        assert!(g("RecordApi_list", &j(serde_json::json!({ "collectionId": "e" }))).is_none());
        assert!(g("RecordApi_read", &j(serde_json::json!({ "collectionId": "collection:p", "recordId": "r" }))).is_none());
        assert!(g("CollectionApi_list", &j(serde_json::json!({}))).is_none());
        // 世界・ジョブ・知らないコレクションは断る
        assert!(g("RecordApi_list", &j(serde_json::json!({ "collectionId": "world_files_id" }))).is_some());
        assert!(g("RecordApi_list", &j(serde_json::json!({ "collectionId": "jobs_id" }))).is_some());
        // referencedBy は結果のコレクションの指定が要る
        assert!(g("RecordApi_referencedBy", &j(serde_json::json!({ "collectionId": "p", "recordId": "r" }))).is_some());
        assert!(g("RecordApi_referencedBy", &j(serde_json::json!({ "collectionId": "p", "recordId": "r", "collection_id": "e" }))).is_none());
        assert!(g("RecordApi_referencedBy", &j(serde_json::json!({ "collectionId": "p", "recordId": "r", "collection_id": "jobs_id" }))).is_some());
    }
```

Run: `cargo test -p worker guard_allows`
Expected: 実装前は `allow_collections` が無くて FAIL、実装後 PASS

- [ ] **Step 3: 台本生成でつなぐ**

`cms_mcp_client` の引数に `allowed_collections: Option<Vec<String>>` を足し（`None` は絞らない。結合テスト用）、最後を次にする:

```rust
    let client = McpClient::spawn(command, fixed_args).await?;
    Ok(match allowed_collections {
        Some(ids) => client.with_guard(allow_collections(ids)),
        None => client,
    })
```

`script_agent.rs` の `prepare` で ID を引いて渡す:

```rust
        let mut allowed = Vec::new();
        for name in super::mcp_client::LLM_READABLE_COLLECTIONS {
            allowed.push(self.cms.collection_id(name).await?);
        }
        let mcp_client = cms_mcp_client(&mcp_cmd, &mcp_args, owner, Some(allowed))
```

ほかの `cms_mcp_client` の呼び出し（`mcp_client.rs` の結合テスト 3 か所）は `None` を渡す。

システムプロンプト（`task_service.rs` の `script_system_prompt`）の「MCPツール（読み取り専用）で番組・エピソード・前回のエピソード・お便りなどを読み」はそのままでよい（読めるものと一致する）。

- [ ] **Step 4: 確かめる**

Run: `cargo test -p agent-kit && cargo test -p worker && cargo clippy --workspace -- -D warnings`
Expected: PASS

- [ ] **Step 5: 実物の MCP で断られることを確かめる**

`mcp_client.rs` の結合テスト（`mcp_` で始まる `#[ignore]` のもの）の隣に足す:

```rust
    #[tokio::test]
    #[ignore = "needs MCP_SERVER_ARGS and a running botcast-cms"]
    async fn mcp_guard_denies_world_files() {
        let args_str = std::env::var("MCP_SERVER_ARGS").expect("MCP_SERVER_ARGS is not set");
        let args: Vec<&str> = args_str.split_whitespace().collect();
        let cms = crate::usecase::cms_client::CmsClient::from_env();
        let episodes = cms.collection_id("episodes").await.unwrap();
        let files = cms.collection_id("world_files").await.unwrap();
        let client = cms_mcp_client("node", &args, &test_owner(), Some(vec![episodes.clone()]))
            .await
            .unwrap();
        let denied = client
            .call_tool("RecordApi_list", serde_json::json!({ "collectionId": files }))
            .await
            .unwrap();
        assert!(denied.contains("読めません"), "{denied}");
        client
            .call_tool("RecordApi_list", serde_json::json!({ "collectionId": episodes }))
            .await
            .unwrap();
        client.close().await.unwrap();
    }
```

Run: `MCP_SERVER_ARGS=.../mcp/build/index.js CMS_URL=... CMS_TENANT=... API_KEY=... CMS_TEST_OWNER=user:xxxx cargo test -p worker -- --ignored mcp_guard`
Expected: PASS。立てられなければ実行していないことを PR に書く

- [ ] **Step 6: Commit**

```bash
git add crates/agent-kit crates/worker
git commit -m "feat: 台本生成の LLM が読めるコレクションを podcasts / episodes / mails に絞る"
```

### Task 11: worker のイメージに worldline を入れる

**Files:**
- Modify: `deploy/selfhost/Dockerfile.worker`
- Modify: CI のイメージのビルド（`grep -rn "Dockerfile.worker" .github` で場所を探す）

worldline のリポジトリは private なので、ビルド時に読めるトークンを BuildKit の secret で渡す。

- [ ] **Step 1: Dockerfile にビルドの段を足す**

`FROM chef AS builder` の前に足す:

```dockerfile
# worldline の CLI（世界の lint）。private のリポジトリを BuildKit の secret `worldline_token` で取る
FROM chef AS worldline
ARG WORLDLINE_TAG=v0.8.0
RUN apk add --no-cache git
RUN --mount=type=secret,id=worldline_token \
    git clone --depth 1 --branch "${WORLDLINE_TAG}" \
      "https://x-access-token:$(cat /run/secrets/worldline_token)@github.com/wakame-tech/worldline.git" /worldline \
 && cargo install --locked --path /worldline/crates/cli --root /out \
 && rm -rf /worldline
```

最後の段に足す:

```dockerfile
COPY --from=worldline /out/bin/worldline /usr/local/bin/worldline
ENV WORLDLINE_BIN=/usr/local/bin/worldline
```

- [ ] **Step 2: 手元でビルドを確かめる**

```bash
docker build -f deploy/selfhost/Dockerfile.worker --secret id=worldline_token,env=GH_TOKEN -t botcast-worker:wl .
docker run --rm --entrypoint worldline botcast-worker:wl --version
```

Expected: `worldline 0.8.0`

- [ ] **Step 3: CI に secret を渡す**

イメージのビルドの step（`docker/build-push-action` なら `secrets: worldline_token=${{ secrets.WORLDLINE_TOKEN }}`）に足し、リポジトリの secret `WORLDLINE_TOKEN`（worldline を読める fine-grained token）の登録をユーザーに頼む（Claude は登録しない）。

- [ ] **Step 4: Commit**

```bash
git add deploy/selfhost/Dockerfile.worker .github
git commit -m "build(worker): イメージに worldline の CLI を入れる"
```

### Task 12: ドキュメント

**Files:**
- Modify: `CLAUDE.md`
- Modify: `ARCHITECTURE.md`
- Modify: `docs/superpowers/specs/2026-12-12-world-design.md`

- [ ] **Step 1: CLAUDE.md に「世界（worldline）」の節を足す**

```markdown
## 世界（worldline）

- 番組の世界（worldline の `chapters/**.pug` の章と `text/**.md` の本文）は CMS の `worlds`（`title`・`head`）と `world_files`（`world_id`・`path`・`body`）。`read: owner` / `write: owner`（裏設定を含む）。番組は `podcasts.world_id` で指す
- 抽象は `crates/world`（`WorldStore`: 作る・読む・版付きで書く。`Linter`: lint。型と trait だけ）。実装は crate を分ける: `world-fs`（ディレクトリ = git の作業ツリー。commit / push はしない。版は中身の SHA-256）、`world-cms`（版は `worlds` の `version`。保存は batch 1 回）、`worldline-runner`（CLI。`WORLDLINE_BIN`、既定 `worldline`）
- `world-cms` は worker の `CmsClient` を使わず `cms-client` を直接呼ぶ（worker が依存する側なので）。span は同じ `cms.request`
- 取り込み・書き出し: `cargo run -p worker --bin world -- import <dir> --title <t> --owner user:xxxx` / `export <world_id> <dir> --owner user:xxxx`
- ジョブ `lintWorld`（queue `interactive`。`{ worldId, changes? }`）: 世界を一時ディレクトリに書き出して lint し、`changes` を当てた写しとの指摘の差（skill と同じ鍵）を `result` に書く。保存しない
- 台本生成の LLM が MCP で読めるのは `podcasts` / `episodes` / `mails` だけ（`mcp_client.rs` の `LLM_READABLE_COLLECTIONS` と `allow_collections`。世界と `jobs` に届かせない）
- 環境変数: `WORLDLINE_BIN`（worker）。イメージには worldline（`WORLDLINE_TAG`、既定 v0.8.0）をビルド時の secret `worldline_token` で入れる
```

- [ ] **Step 2: ARCHITECTURE.md の Component に足す**

`Component (worker)` の図に `Component(world, "world / world-fs / world-cms / worldline-runner", "crate", "世界の読み書きと lint")` と `Rel(world, cms, "worlds / world_files")` を足す。

- [ ] **Step 3: 設計メモを直す**

`docs/superpowers/specs/2026-12-12-world-design.md` の:
- `chapters` コレクションの節を `world_files`（`world_id` / `path` / `body`）に書き換え、`status` / `episode_id` / `lint` は段階 3 で `episodes` 側に持たせると書く
- 「worker の変更」の `usecase/world.rs` を、この計画の crate の分け（`world` / `world-fs` / `world-cms` / `worldline-runner`）に書き換える
- 生成の流れの手順 4 の「別の写しに置いて lint」が `world::apply_changes` + `world_fs::write_snapshot` + `world::delta` であることを書く

- [ ] **Step 4: Commit**

```bash
git add CLAUDE.md ARCHITECTURE.md docs/superpowers/specs/2026-12-12-world-design.md
git commit -m "docs: 世界の保存の crate と約束を書く"
```

---

## 確かめること（実装の途中で）

- `serde_json` の `preserve_order` が有効な crate が無いか（Task 3 の鍵の文字列化）
- batch の `collection_id` に REST と同じ ID を渡してよいか（Task 7 の結合テスト）
- 取り込んだ世界の `worldline lint --json` が元のディレクトリと同じか（Task 8。章を読む順もここで分かる）


---

## 改訂: Artifacts

### 決めたこと

- **ファイルの正本は Artifacts の repo。** 1 つの世界 = 1 つの repo。版は `main` の HEAD の commit、保存は「新しい clone に変更を当てて commit し push」、push が断られたら `Conflict`
- **CMS の `worlds` は持ち主と題名だけ。** `{ title }`、`read: owner` / `write: owner`。`world_files` と `head` は使わない
- **repo の名前は `worlds` のレコード ID から決める（項目に持たない）。** Cloudflare の API トークンは namespace の全 repo のトークンを出せるので、権限の境界は「持ち主として `worlds` のレコードを読めたか」だけ。持ち主が書ける項目に repo の名前を置くと、他人の repo を指せてしまう。名前は `w-<ID>`（ID の `:` を `.` にする。ID の字種 `[A-Za-z0-9_:-]` に `.` は無いので一対一）。ジョブの引数からは repo の名前を受け取らない
- **namespace はテナントごと**（環境変数 `ARTIFACTS_NAMESPACE`、既定は `botcast-<CMS_TENANT>`）
- **git の仕組みと Artifacts 固有の部分を分ける。** `world-git`: remote の URL と認証を受ける `WorldStore`（テストは手元の bare repo）。`world-artifacts`: repo の作成と短い TTL のトークンの発行だけ（REST）。読みも git に揃え、REST の tree / commit は使わない
- **トークンは argv にも remote の URL にも入れない。** `GIT_CONFIG_COUNT` / `GIT_CONFIG_KEY_0` / `GIT_CONFIG_VALUE_0` で `http.extraHeader` を渡す。ログ・span・エラーにも出さない
- **commit の作者は固定の bot**（`botcast <bot@botcast.invalid>`）。ユーザーのメールを外に送らない
- **`WorldStore::create` は呼ぶ側が ID を決める**（`create(&self, world: &str)`）。repo の名前を CMS の ID から決めるため
- **LLM の許可リスト（Task 10）はそのまま要る。** 世界は CMS から消えるが、`lintWorld` のジョブが `jobs` に章の本文を持つ
- **イメージに `git` を足す**（Artifacts の push は git 2.32 以上）

### 実物でしか分からないこと（`--ignored` のテストで確かめる）

> **2026-12-12 に実物で確認済み**（`world-artifacts` の `against_artifacts`、namespace `botcast-test`）: 作った repo（最初の commit を push 済み）を `--depth 1` で clone でき、浅い clone からの push も通り、先を越された push は標準の git と同じく `! [rejected] HEAD -> main (fetch first)` で断られた（楽観ロックが成り立つ）

- 2 つの clone から続けて push したとき、後の方が断られるか（文書に無い。断られないなら楽観ロックが成り立たない）
- 空の repo を clone できるか（できなくても困らないように、`create` で空の最初の commit を push する）
- `--depth 1` の clone と、そこからの push が通るか（`filter` は非対応と文書にある）

手元では `wrangler dev`（4.163.0 以上）の Artifacts のシミュレータで、REST の無い代わりに小さな Worker（`env.ARTIFACTS.create()` が remote とトークンを返す）を立てて確かめられる。本番の確かめは、ユーザーが用意した API トークン（Artifacts > Edit）で、ユーザーの OK を得てから行う。

### Task A1: `WorldStore::create` を呼ぶ側の ID にする

- `world::WorldStore::create(&self, world: &str) -> anyhow::Result<()>` に変える
- `MemoryWorldStore` / `FsWorldStore` を合わせる（Fs はディレクトリ名 = ID）
- `world-cms` は ID をサーバーが決めるので、trait の `create` はエラー（「`CmsWorldStore::create_world` を使う」）にし、題名から作る `create_world(title) -> id` を inherent に持つ
- `world` コマンドの `import` を合わせる

### Task A2: `world-git`（git の remote に置く `WorldStore`）

- `GitRemote { url, bearer: Option<String> }` と trait `GitRemotes { async fn remote(&self, repo: &str, write: bool) -> Result<GitRemote>; async fn create_repo(&self, repo: &str) -> Result<()> }`
- `GitWorldStore<R: GitRemotes>`:
  - `create`: `create_repo` → 一時ディレクトリで `git init -b main`、空の commit、`push origin main`
  - `load`: `git clone --depth 1 --branch main` → `git rev-parse HEAD` が版、`world_fs::read_files`
  - `save`: clone → HEAD が `base` でなければ `Conflict` → 変更を当てる → `git add -A chapters text` → 差が無ければ `base` を返す → commit → `push origin HEAD:main`。断られたら（終了コードが 0 でなく、stderr に `rejected` / `non-fast-forward` / `fetch first`）`git ls-remote` で今の HEAD を読み `Conflict`
- テスト（手元の bare repo を `file://` で）: 作る・読む・書く・消す、古い版での保存が `Conflict`、2 つの store から続けて保存すると後が `Conflict`、トークンが argv に出ない（`GitRemote` の `bearer` は環境変数で渡ることを、`git` の代わりに引数を書き出すスクリプトで確かめる）

### Task A3: `world-artifacts`（REST）

- `ArtifactsRemotes { account_id, namespace, api_token }`（環境変数 `CLOUDFLARE_ACCOUNT_ID` / `ARTIFACTS_NAMESPACE` / `CLOUDFLARE_API_TOKEN`。トークンは Debug で伏せる）が `GitRemotes` を実装
  - `create_repo`: `POST .../artifacts/namespaces/{ns}/repos` `{ name, default_branch: "main" }`。`ALREADY_EXISTS`（10201）はエラー
  - `remote`: `POST .../tokens` `{ repo, scope: "read" | "write", ttl: 600 }` → `result.plaintext`。URL は `https://{account}.artifacts.cloudflare.net/git/{ns}/{repo}.git`
- 応答の envelope（`success` / `errors[].code` / `result`）を型で受ける
- テスト: フェイクの HTTP サーバー（axum）で要求の形と応答の解釈。実物は `--ignored`

### Task A4: worker の世界の入口（持ち主の確認を 1 か所に）

- `worlds` のスキーマを `{ title }` にし、`world_files` の seed をやめる（コレクションは消さない。既に作った環境では残る）
- `usecase/worlds.rs`: `Worlds { cms, store: Arc<dyn WorldStore> }` に `open_as(owner, world_id) -> Result<OwnedWorld>`（持ち主として `worlds` のレコードを読めたら repo の名前を返す。読めなければ「世界が見つかりません」）と `create(owner, title) -> world_id`（レコードを作り、ID から repo を作る）。repo の名前の関数 `repo_name(world_id)` はここだけ
- `world` コマンドは worker の lib の `worlds` を使う（bin から `CmsClient` に届くように、`pub` の薄い関数を lib に置く）

### Task A5: ジョブ `lintWorld`（元の Task 9）

- 元の Task 9 と同じ。ただし `WorldStores` / `WorldOwners` の代わりに `Worlds::open_as` を使う（`authorize` も `run` も同じ入口）
- 種類を `jobs` のスキーマ・web の `queueOf`・CLAUDE.md に足すのは元の Task 9 のとおり

### Task A6: LLM の許可リスト（元の Task 10 のまま）

### Task A7: イメージ・ドキュメント（元の Task 11・12）

- Dockerfile: 最後の段の `apk add` に `git` を足す。worldline の段は元のとおり
- 環境変数（CLAUDE.md）: `CLOUDFLARE_ACCOUNT_ID` / `CLOUDFLARE_API_TOKEN`（Artifacts > Edit）/ `ARTIFACTS_NAMESPACE`
- 設計メモ: 正本を「CMS（`worlds`）+ Artifacts（ファイル）」に直す
