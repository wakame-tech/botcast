//! 世界を git の remote に置く [`WorldStore`]（1 世界 = 1 repo。remote の解決は [`GitRemotes`]。本番は `world-artifacts`）。
//!
//! - 版は `main` の HEAD の commit
//! - 読み: 一時ディレクトリに `git clone --depth 1 --branch main` し、`chapters/*.pug` と `text/*.md` を読む
//! - 書き: 新しい clone の HEAD が読んだ版のままなら、変更を当てて commit し `main` に push する。
//!   push が断られた（先に別の push が入った）ら [`SaveError::Conflict`]
//! - 認証のトークンは argv にも remote の URL にも入れない（`GIT_CONFIG_*` の環境変数で `http.extraHeader` を渡す）。
//!   ログ・span・エラーにも出さない
//! - commit の作者は固定の bot（ユーザーのメールを外に送らない）

use async_trait::async_trait;
use std::path::Path;
use tokio::process::Command;
use world::{apply_changes, Change, Revision, SaveError, WorldSnapshot, WorldStore};

/// push する branch
pub const BRANCH: &str = "main";
const AUTHOR_NAME: &str = "botcast";
const AUTHOR_EMAIL: &str = "bot@botcast.invalid";

/// repo の remote
#[derive(Clone)]
pub struct GitRemote {
    pub url: String,
    /// `Authorization: Bearer` に入れるトークン（無ければ認証しない。手元の bare repo など）
    pub bearer: Option<String>,
}

impl std::fmt::Debug for GitRemote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitRemote")
            .field("url", &self.url)
            .field("bearer", &self.bearer.as_ref().map(|_| "***"))
            .finish()
    }
}

/// repo の作成と、remote の解決（書くなら書けるトークン）
#[async_trait]
pub trait GitRemotes: Send + Sync {
    async fn create_repo(&self, repo: &str) -> anyhow::Result<()>;
    async fn remote(&self, repo: &str, write: bool) -> anyhow::Result<GitRemote>;
}

pub struct GitWorldStore<R> {
    remotes: R,
    git: String,
}

impl<R: GitRemotes> GitWorldStore<R> {
    pub fn new(remotes: R) -> Self {
        Self {
            remotes,
            git: "git".to_string(),
        }
    }

    /// 使う git のバイナリ（テスト用）
    pub fn with_git(mut self, git: impl Into<String>) -> Self {
        self.git = git.into();
        self
    }

    fn cmd(&self, dir: &Path, remote: &GitRemote) -> Command {
        let mut c = Command::new(&self.git);
        c.current_dir(dir)
            .env("GIT_TERMINAL_PROMPT", "0")
            // push が断られたかを stderr の英語で見るので、ロケールで訳させない
            .env("LC_ALL", "C")
            .env("GIT_AUTHOR_NAME", AUTHOR_NAME)
            .env("GIT_AUTHOR_EMAIL", AUTHOR_EMAIL)
            .env("GIT_COMMITTER_NAME", AUTHOR_NAME)
            .env("GIT_COMMITTER_EMAIL", AUTHOR_EMAIL)
            // 手元の git の設定（署名・フックなど）に左右されない
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        match &remote.bearer {
            Some(token) => {
                c.env("GIT_CONFIG_COUNT", "1")
                    .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                    .env(
                        "GIT_CONFIG_VALUE_0",
                        format!("Authorization: Bearer {token}"),
                    );
            }
            None => {
                c.env("GIT_CONFIG_COUNT", "0");
            }
        }
        c
    }

    /// git を実行し、標準出力を返す。失敗したら stderr を付けたエラー（トークンは argv に無いので出ない）
    async fn run(&self, dir: &Path, remote: &GitRemote, args: &[&str]) -> anyhow::Result<String> {
        let out = self.cmd(dir, remote).args(args).output().await?;
        if !out.status.success() {
            anyhow::bail!(
                "git {} failed: {}",
                args.first().copied().unwrap_or_default(),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    /// `main` を浅く clone して、その HEAD を返す
    async fn clone(&self, dir: &Path, remote: &GitRemote) -> anyhow::Result<Revision> {
        self.run(
            dir,
            remote,
            &[
                "clone",
                "--quiet",
                "--depth",
                "1",
                "--branch",
                BRANCH,
                &remote.url,
                ".",
            ],
        )
        .await?;
        Ok(Revision(
            self.run(dir, remote, &["rev-parse", "HEAD"]).await?,
        ))
    }

    async fn remote_head(&self, dir: &Path, remote: &GitRemote) -> anyhow::Result<Revision> {
        let out = self
            .run(
                dir,
                remote,
                &["ls-remote", &remote.url, &format!("refs/heads/{BRANCH}")],
            )
            .await?;
        let sha = out
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
        anyhow::ensure!(!sha.is_empty(), "remote has no {BRANCH}");
        Ok(Revision(sha))
    }
}

/// push が「先に別の push が入った」ことで断られたか
fn is_rejected(stderr: &str) -> bool {
    ["rejected", "non-fast-forward", "fetch first", "stale info"]
        .iter()
        .any(|m| stderr.contains(m))
}

#[async_trait]
impl<R: GitRemotes> WorldStore for GitWorldStore<R> {
    async fn create(&self, world: &str) -> anyhow::Result<()> {
        self.remotes.create_repo(world).await?;
        let remote = self.remotes.remote(world, true).await?;
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        // 空の repo の clone に頼らないよう、空の最初の commit を push しておく
        self.run(dir, &remote, &["init", "--quiet", "-b", BRANCH])
            .await?;
        self.run(
            dir,
            &remote,
            &["commit", "--quiet", "--allow-empty", "-m", "世界を作る"],
        )
        .await?;
        self.run(
            dir,
            &remote,
            &["push", "--quiet", &remote.url, &format!("HEAD:{BRANCH}")],
        )
        .await?;
        Ok(())
    }

    async fn load(&self, world: &str) -> anyhow::Result<WorldSnapshot> {
        let remote = self.remotes.remote(world, false).await?;
        let tmp = tempfile::tempdir()?;
        let revision = self.clone(tmp.path(), &remote).await?;
        let files = world_fs::read_files(tmp.path()).await?;
        Ok(WorldSnapshot { revision, files })
    }

    async fn save(
        &self,
        world: &str,
        base: &Revision,
        changes: Vec<Change>,
    ) -> Result<Revision, SaveError> {
        let remote = self.remotes.remote(world, true).await?;
        let tmp = tempfile::tempdir().map_err(anyhow::Error::from)?;
        let dir = tmp.path();
        let head = self.clone(dir, &remote).await?;
        if &head != base {
            return Err(SaveError::Conflict { current: head });
        }
        let current = WorldSnapshot {
            revision: head.clone(),
            files: world_fs::read_files(dir).await?,
        };
        // 変更を当てた後の世界のファイルで、chapters/ と text/ の中を置き換える
        for top in ["chapters", "text"] {
            match tokio::fs::remove_dir_all(dir.join(top)).await {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(anyhow::Error::from(e).into()),
            }
        }
        world_fs::write_snapshot(dir, &apply_changes(&current, &changes)).await?;
        self.run(dir, &remote, &["add", "-A", "--", "."]).await?;
        let status = self.run(dir, &remote, &["status", "--porcelain"]).await?;
        if status.is_empty() {
            return Ok(head);
        }
        self.run(dir, &remote, &["commit", "--quiet", "-m", "世界を更新する"])
            .await?;
        let out = self
            .cmd(dir, &remote)
            .args(["push", "--quiet", &remote.url, &format!("HEAD:{BRANCH}")])
            .output()
            .await
            .map_err(anyhow::Error::from)?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if is_rejected(&stderr) {
                let current = self.remote_head(dir, &remote).await?;
                return Err(SaveError::Conflict { current });
            }
            return Err(anyhow::anyhow!("git push failed: {}", stderr.trim()).into());
        }
        Ok(Revision(
            self.run(dir, &remote, &["rev-parse", "HEAD"]).await?,
        ))
    }
}

/// 手元のディレクトリの bare repo（`<root>/<repo>.git`）を remote にする（開発・テスト用。Cloudflare なしで動かす）
pub struct LocalRemotes {
    root: std::path::PathBuf,
    /// テスト用: 認証のトークン（file:// では使われない）
    pub bearer: Option<String>,
}

impl LocalRemotes {
    pub fn new(root: impl Into<std::path::PathBuf>) -> Self {
        Self {
            root: root.into(),
            bearer: None,
        }
    }
}

#[async_trait]
impl GitRemotes for LocalRemotes {
    async fn create_repo(&self, repo: &str) -> anyhow::Result<()> {
        let path = self.root.join(format!("{repo}.git"));
        anyhow::ensure!(!path.exists(), "repo {repo} already exists");
        tokio::fs::create_dir_all(&self.root).await?;
        let out = Command::new("git")
            .args(["init", "--quiet", "--bare", "-b", BRANCH])
            .arg(&path)
            .output()
            .await?;
        anyhow::ensure!(
            out.status.success(),
            "git init --bare failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(())
    }

    async fn remote(&self, repo: &str, _write: bool) -> anyhow::Result<GitRemote> {
        Ok(GitRemote {
            url: format!("file://{}", self.root.join(format!("{repo}.git")).display()),
            bearer: self.bearer.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use world::FilePath;

    fn store(root: &Path) -> GitWorldStore<LocalRemotes> {
        GitWorldStore::new(LocalRemotes::new(root))
    }

    fn put(path: &str, body: &str) -> Change {
        Change::Put {
            path: FilePath::new(path).unwrap(),
            body: body.to_string(),
        }
    }

    #[tokio::test]
    async fn create_load_save_delete() {
        let tmp = tempfile::tempdir().unwrap();
        let s = store(tmp.path());
        s.create("w-1").await.unwrap();
        let empty = s.load("w-1").await.unwrap();
        assert!(empty.files.is_empty());

        let rev = s
            .save(
                "w-1",
                &empty.revision,
                vec![put("chapters/a.pug", "A"), put("text/t.md", "T")],
            )
            .await
            .unwrap();
        assert_ne!(rev, empty.revision);
        let loaded = s.load("w-1").await.unwrap();
        assert_eq!(loaded.revision, rev);
        assert_eq!(loaded.files.len(), 2);

        let rev2 = s
            .save(
                "w-1",
                &rev,
                vec![Change::Delete {
                    path: FilePath::new("text/t.md").unwrap(),
                }],
            )
            .await
            .unwrap();
        let loaded = s.load("w-1").await.unwrap();
        assert_eq!(loaded.revision, rev2);
        let paths: Vec<&str> = loaded.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["chapters/a.pug"]);

        // 何も変わらない保存は commit しない
        let same = s
            .save("w-1", &rev2, vec![put("chapters/a.pug", "A")])
            .await
            .unwrap();
        assert_eq!(same, rev2);
    }

    #[tokio::test]
    async fn stale_revision_is_a_conflict() {
        let tmp = tempfile::tempdir().unwrap();
        let s = store(tmp.path());
        s.create("w-1").await.unwrap();
        let base = s.load("w-1").await.unwrap().revision;
        let rev = s
            .save("w-1", &base, vec![put("chapters/a.pug", "A")])
            .await
            .unwrap();
        let err = s
            .save("w-1", &base, vec![put("chapters/b.pug", "B")])
            .await
            .unwrap_err();
        match err {
            SaveError::Conflict { current } => assert_eq!(current, rev),
            other => panic!("expected conflict, got {other:?}"),
        }
    }

    #[test]
    fn push_rejections_are_detected() {
        assert!(is_rejected(
            " ! [rejected]        HEAD -> main (fetch first)\nerror: failed to push some refs"
        ));
        assert!(is_rejected(" ! [rejected] HEAD -> main (non-fast-forward)"));
        assert!(!is_rejected("fatal: Authentication failed"));
    }

    /// 実物の git が先を越された push を断ったときの stderr を、断られたと読める
    #[tokio::test]
    async fn real_git_rejection_is_detected() {
        let tmp = tempfile::tempdir().unwrap();
        let s = store(tmp.path());
        s.create("w-1").await.unwrap();
        let remote = LocalRemotes::new(tmp.path())
            .remote("w-1", true)
            .await
            .unwrap();
        let a = tmp.path().join("a");
        let b = tmp.path().join("b");
        for dir in [&a, &b] {
            std::fs::create_dir(dir).unwrap();
            s.clone(dir, &remote).await.unwrap();
        }
        for (dir, name) in [(&a, "a.txt"), (&b, "b.txt")] {
            std::fs::write(dir.join(name), name).unwrap();
            s.run(dir, &remote, &["add", "-A"]).await.unwrap();
            s.run(dir, &remote, &["commit", "--quiet", "-m", name])
                .await
                .unwrap();
        }
        s.run(&a, &remote, &["push", "--quiet", &remote.url, "HEAD:main"])
            .await
            .unwrap();
        let out = s
            .cmd(&b, &remote)
            .args(["push", "--quiet", &remote.url, "HEAD:main"])
            .output()
            .await
            .unwrap();
        assert!(!out.status.success());
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(is_rejected(&stderr), "{stderr}");
    }

    /// トークンは argv に出さず、環境変数の http.extraHeader で渡す
    #[tokio::test]
    async fn token_goes_through_env_not_argv() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("log");
        let src = tmp.path().join("fake-git.sh");
        let fake = tmp.path().join("fake-git");
        std::fs::write(
            &src,
            format!(
                "#!/bin/sh\necho \"ARGS $*\" >> {log}\necho \"HDR $GIT_CONFIG_KEY_0=$GIT_CONFIG_VALUE_0\" >> {log}\nexit 1\n",
                log = log.display()
            ),
        )
        .unwrap();
        // 実行するファイルはこのプロセスで書き込み用に開かない。開いている間に並行するテストが fork すると、
        // 子が記述子を握ったままになり、exec が ETXTBSY（Text file busy）で失敗することがある
        let status = std::process::Command::new("install")
            .args(["-m", "755"])
            .arg(&src)
            .arg(&fake)
            .status()
            .unwrap();
        assert!(status.success());
        let mut remotes = LocalRemotes::new(tmp.path());
        remotes.bearer = Some("SECRET-TOKEN".to_string());
        let s = GitWorldStore::new(remotes).with_git(fake.display().to_string());
        let err = s.load("w-1").await.unwrap_err();
        assert!(!format!("{err:#}").contains("SECRET-TOKEN"));
        let log = std::fs::read_to_string(&log).unwrap();
        let args: Vec<&str> = log.lines().filter(|l| l.starts_with("ARGS")).collect();
        assert!(!args.is_empty());
        assert!(args.iter().all(|l| !l.contains("SECRET-TOKEN")), "{log}");
        assert!(log.contains("HDR http.extraHeader=Authorization: Bearer SECRET-TOKEN"));
    }
}
