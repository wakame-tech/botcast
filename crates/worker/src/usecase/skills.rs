//! 台本生成のエージェントに読ませる skill（[`agent_kit::skills`]）。
//!
//! - 番組の `skills` は読み込み元のリスト（上から順に重ね、同じ名前は下が優先）。無ければ `[{ source: "builtin" }]`
//!   - `{ source: "builtin" }`: worker に埋め込んだ最小の skill（`crates/worker/skills/<name>/SKILL.md`）。
//!     `script-writing` は常に読む、`using-sources` は必要なときに読む
//!   - `{ source: "github", repo, ref?, path?, include?, always?, private? }`: GitHub repo の `<path>/<name>/SKILL.md`。
//!     `always` なら本文を最初からシステムプロンプトに入れる。`private` なら番組の持ち主が CMS の秘密情報
//!     `github_token`（読むだけの fine-grained token）に保存したトークンで読む。トークンは api.github.com にだけ送る
//!   - `{ source: "cms", skill_id, always? }`: 番組の持ち主が CMS の `skills`（持ち主だけが読める）に書いた skill。
//!     持ち主として読み、レコードの持ち主が番組の持ち主と同じことを確かめる
//!   - 空のリストなら skill を使わない。組み込みの行を消せば組み込みは使わない
//! - 持ち主が自己責任で足す。読めない読み込み元があればジョブを失敗させる（黙って飛ばさない）
//! - GitHub は API の tree で種類・大きさを確かめてから、commit の SHA で固定した raw を取る。
//!   symlink・submodule は読まない。どの commit を使ったかは span `skills.load` に残す

use anyhow::{bail, ensure, Context};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
use tracing::Instrument;

use super::llm_api_key::{ApiKey, SecretStore};
pub(crate) use agent_kit::skills::*;

/// 非公開 repo を読む GitHub のトークンの、CMS の秘密情報の名前（web のマイページの設定と同じ）
pub(crate) const GITHUB_TOKEN_SECRET: &str = "github_token";

/// 持ち主がトークンを設定していないときのエラー
const MISSING_GITHUB_TOKEN_MESSAGE: &str = "非公開の GitHub repo を読むトークンが設定されていません。番組の持ち主のマイページの「設定」で「GitHub のトークン」を登録してください";

/// 組み込みの skill の SKILL.md と、常に読むか
const BUILTIN_SKILL_MDS: &[(&str, bool)] = &[
    (include_str!("../../skills/script-writing/SKILL.md"), true),
    (include_str!("../../skills/using-sources/SKILL.md"), false),
];

/// `repo`（`owner/name`）の形。スキーマ（`collections.rs`）と worker の両方で確かめる
pub(crate) const GITHUB_REPO_PATTERN: &str =
    "^[A-Za-z0-9][A-Za-z0-9-]*/[A-Za-z0-9_][A-Za-z0-9._-]*$";
/// `ref`（ブランチ・タグ・commit）の形。`-` や `/` で始まらない
pub(crate) const GITHUB_REF_PATTERN: &str = "^[A-Za-z0-9_][A-Za-z0-9._/-]{0,199}$";
/// `path`（skill のディレクトリが並ぶ場所。repo の中の相対パス）の形
pub(crate) const SKILLS_PATH_PATTERN: &str = "^[A-Za-z0-9_][A-Za-z0-9._/-]{0,199}$";
/// 番組の `skills` の読み込み元の数の上限
pub(crate) const MAX_SKILL_SOURCES: usize = 8;
/// 1 組の skill のファイル（SKILL.md と参考資料）の数の上限（GitHub から取る回数を抑える）
const MAX_FILES: usize = 100;
/// GitHub の 1 回の取得のタイムアウト
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// GitHub から 1 組を読み終えるまでのタイムアウト
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);

/// 組み込みの skill の組
pub(crate) fn builtin_skills() -> SkillSet {
    let skills = BUILTIN_SKILL_MDS
        .iter()
        .map(|(md, always)| {
            Skill::parse(md)
                .expect("built-in SKILL.md is valid")
                .always(*always)
        })
        .collect();
    SkillSet::new(skills).expect("built-in skills are within the limits")
}

/// 番組の `skills` の 1 行（読み込み元）
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "source", rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum SkillSource {
    Builtin {},
    Github {
        repo: String,
        #[serde(rename = "ref")]
        git_ref: Option<String>,
        path: Option<String>,
        /// 使う skill の名前（無ければ全部）
        include: Option<Vec<String>>,
        /// 本文を最初からシステムプロンプトに入れる
        #[serde(default)]
        always: bool,
        /// 持ち主の GitHub のトークンで読む（非公開 repo）
        #[serde(default)]
        private: bool,
    },
    Cms {
        skill_id: String,
        #[serde(default)]
        always: bool,
    },
}

/// CMS の `skills`（持ち主の skill）
pub(crate) const SKILLS_COLLECTION: &str = "skills";

/// 持ち主の skill を CMS から読む窓口（テストで差し替える）
#[async_trait]
pub(crate) trait OwnerSkills: Send + Sync {
    /// `owner` として `skills` のレコードを読む（無い・読めなければ `None`）
    async fn skill_as(&self, skill_id: &str, owner: &str) -> anyhow::Result<Option<Value>>;
}

#[async_trait]
impl OwnerSkills for super::cms_client::CmsClient {
    async fn skill_as(&self, skill_id: &str, owner: &str) -> anyhow::Result<Option<Value>> {
        self.get_record_as(SKILLS_COLLECTION, skill_id, owner).await
    }
}

/// CMS の `skills` のレコードを skill にする（持ち主が `owner` でなければ失敗）
fn skill_from_record(record: &Value, owner: &str) -> anyhow::Result<Skill> {
    ensure!(
        record["owner_id"].as_str() == Some(owner),
        "the skill is not owned by the podcast owner"
    );
    let data = &record["data"];
    let text = |k: &str| {
        data[k]
            .as_str()
            .map(str::to_string)
            .with_context(|| format!("the skill has no {k}"))
    };
    Ok(Skill {
        name: text("name")?,
        description: text("description")?,
        body: text("body")?,
        files: BTreeMap::new(),
        always: false,
    })
}

/// 読み込んだ skill と、どこから読んだか
pub(crate) struct LoadedSkills {
    pub set: Arc<SkillSet>,
    /// 読み込み元（上から順。`builtin` / `github:<owner>/<name>@<commit>`）
    pub sources: Vec<String>,
}

/// 番組の skill を読む窓口（テストで差し替える）
#[async_trait]
pub(crate) trait SkillLoader: Send + Sync {
    async fn load(&self, podcast: &Value) -> anyhow::Result<LoadedSkills>;
}

/// 公開 GitHub repo から skill のファイルを読む窓口（テストで差し替える）
#[async_trait]
pub(crate) trait GitHubFiles: Send + Sync {
    // `token` があれば非公開 repo も読む（トークンは API のホストにだけ送る）
    /// `git_ref`（無ければ既定のブランチ）の commit の SHA
    async fn resolve(
        &self,
        token: Option<&ApiKey>,
        repo: &str,
        git_ref: &str,
    ) -> anyhow::Result<String>;
    /// commit の全ファイル（再帰）
    async fn tree(
        &self,
        token: Option<&ApiKey>,
        repo: &str,
        sha: &str,
    ) -> anyhow::Result<Vec<TreeEntry>>;
    /// commit のファイルの中身
    async fn raw(
        &self,
        token: Option<&ApiKey>,
        repo: &str,
        sha: &str,
        path: &str,
    ) -> anyhow::Result<Vec<u8>>;
}

/// GitHub の tree の 1 項目
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct TreeEntry {
    pub path: String,
    /// `100644` / `100755`（ふつうのファイル）・`120000`（symlink）・`160000`（submodule）など
    pub mode: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub size: Option<u64>,
}

impl TreeEntry {
    fn is_regular_file(&self) -> bool {
        self.kind == "blob" && (self.mode == "100644" || self.mode == "100755")
    }
}

/// 本番の [`SkillLoader`]: 組み込み・GitHub repo・持ち主の CMS の skill
pub(crate) struct PodcastSkills {
    pub github: Arc<dyn GitHubFiles>,
    pub cms: Arc<dyn OwnerSkills>,
    /// 非公開 repo を読む持ち主のトークン
    pub secrets: Arc<dyn SecretStore>,
}

#[async_trait]
impl SkillLoader for PodcastSkills {
    async fn load(&self, podcast: &Value) -> anyhow::Result<LoadedSkills> {
        let span = tracing::info_span!(
            "skills.load",
            skills.sources = tracing::field::Empty,
            skills.count = tracing::field::Empty,
        );
        let loaded = self.load_inner(podcast).instrument(span.clone()).await?;
        span.record("skills.sources", loaded.sources.join(", ").as_str());
        span.record("skills.count", loaded.set.names().count());
        Ok(loaded)
    }
}

impl PodcastSkills {
    /// 番組の持ち主（人間のユーザー）の GitHub のトークン
    async fn github_token(&self, owner: Option<&str>) -> anyhow::Result<ApiKey> {
        let Some(owner) = owner.filter(|o| o.starts_with("user:")) else {
            bail!("{MISSING_GITHUB_TOKEN_MESSAGE}（番組の持ち主がユーザーではありません）");
        };
        self.secrets
            .user_secret(owner, GITHUB_TOKEN_SECRET)
            .await?
            .filter(|t| !t.expose().trim().is_empty())
            .ok_or_else(|| anyhow::anyhow!(MISSING_GITHUB_TOKEN_MESSAGE))
    }

    async fn load_inner(&self, podcast: &Value) -> anyhow::Result<LoadedSkills> {
        let sources: Vec<SkillSource> = match podcast["data"].get("skills") {
            None | Some(Value::Null) => vec![SkillSource::Builtin {}],
            Some(v) => serde_json::from_value(v.clone())
                .context("番組の skills の設定が正しくありません")?,
        };
        ensure!(
            sources.len() <= MAX_SKILL_SOURCES,
            "skills の読み込み元は {MAX_SKILL_SOURCES} 個までです"
        );
        // 上から順に重ね、同じ名前は下の読み込み元で置き換える
        let mut merged: BTreeMap<String, Skill> = BTreeMap::new();
        let mut labels = vec![];
        for (i, source) in sources.iter().enumerate() {
            let (skills, label) = self
                .load_source(source, podcast["owner_id"].as_str())
                .await
                .with_context(|| {
                    format!(
                        "skills[{i}] を読めませんでした（番組の skills の設定を確かめてください）"
                    )
                })?;
            for skill in skills.into_skills() {
                merged.insert(skill.name.clone(), skill);
            }
            labels.push(label);
        }
        Ok(LoadedSkills {
            set: Arc::new(SkillSet::new(merged.into_values().collect())?),
            sources: labels,
        })
    }

    async fn load_source(
        &self,
        source: &SkillSource,
        owner: Option<&str>,
    ) -> anyhow::Result<(SkillSet, String)> {
        match source {
            SkillSource::Builtin {} => Ok((builtin_skills(), "builtin".into())),
            SkillSource::Github {
                repo,
                git_ref,
                path,
                include,
                always,
                private,
            } => {
                let token = if *private {
                    Some(self.github_token(owner).await?)
                } else {
                    None
                };
                let (skills, sha) = tokio::time::timeout(
                    LOAD_TIMEOUT,
                    load_github(
                        self.github.as_ref(),
                        token.as_ref(),
                        repo,
                        git_ref.as_deref(),
                        path.as_deref(),
                        include.as_deref(),
                    ),
                )
                .await
                .context("GitHub から skill を読むのに時間がかかりすぎました")??;
                let skills = skills
                    .into_skills()
                    .into_iter()
                    .map(|s| s.always(*always))
                    .collect();
                Ok((SkillSet::new(skills)?, format!("github:{repo}@{sha}")))
            }
            SkillSource::Cms { skill_id, always } => {
                let owner = owner.context("番組の持ち主がいません")?;
                ensure!(
                    super::voice_preview::is_valid_record_id(skill_id),
                    "invalid skill_id {skill_id:?}"
                );
                let record =
                    self.cms.skill_as(skill_id, owner).await?.with_context(|| {
                        format!("skill {skill_id} が見つからないか、読めません")
                    })?;
                let skill = skill_from_record(&record, owner)?.always(*always);
                Ok((SkillSet::new(vec![skill])?, format!("cms:{skill_id}")))
            }
        }
    }
}

/// [`GITHUB_REPO_PATTERN`] と同じ確かめ
fn valid_repo(repo: &str) -> bool {
    let Some((owner, name)) = repo.split_once('/') else {
        return false;
    };
    let owner_ok = owner
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric())
        && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    let name_ok = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    owner_ok && name_ok
}

/// [`GITHUB_REF_PATTERN`]・[`SKILLS_PATH_PATTERN`] と同じ確かめに、`.`・`..`・空の要素の禁止を足す
fn valid_ref_or_path(s: &str) -> bool {
    s.len() <= 200
        && s.chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | '-'))
        && s.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

/// GitHub repo の `<path>/<name>/SKILL.md` と、同じディレクトリの下の参考資料を読む（`token` があれば非公開 repo も）
pub(crate) async fn load_github(
    github: &dyn GitHubFiles,
    token: Option<&ApiKey>,
    repo: &str,
    git_ref: Option<&str>,
    path: Option<&str>,
    include: Option<&[String]>,
) -> anyhow::Result<(SkillSet, String)> {
    ensure!(valid_repo(repo), "invalid repo {repo:?}");
    if let Some(r) = git_ref {
        ensure!(
            valid_ref_or_path(r) && !r.contains(".."),
            "invalid ref {r:?}"
        );
    }
    let prefix = match path.map(|p| p.trim_end_matches('/')) {
        None | Some("") => String::new(),
        Some(p) => {
            ensure!(valid_ref_or_path(p), "invalid path {p:?}");
            format!("{p}/")
        }
    };
    let sha = github
        .resolve(token, repo, git_ref.unwrap_or("HEAD"))
        .await?;
    ensure!(
        sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()),
        "GitHub returned an unexpected commit id"
    );
    let tree = github.tree(token, repo, &sha).await?;

    // `<prefix><name>/SKILL.md`（ふつうのファイル）がある名前が skill
    let mut names = vec![];
    for e in &tree {
        let Some(rest) = e.path.strip_prefix(&prefix) else {
            continue;
        };
        if let Some(name) = rest.strip_suffix("/SKILL.md") {
            if !name.contains('/') && e.is_regular_file() {
                names.push(name.to_string());
            }
        }
    }
    if let Some(include) = include {
        for want in include {
            ensure!(
                names.contains(want),
                "{repo}@{sha} has no {prefix}{want}/SKILL.md"
            );
        }
        names.retain(|n| include.contains(n));
    }
    if names.is_empty() {
        bail!("{repo}@{sha} has no {prefix}<name>/SKILL.md");
    }
    if names.len() > MAX_SKILLS {
        bail!("{repo} has {} skills (max {MAX_SKILLS})", names.len());
    }

    // 読むファイルを決め、大きさを tree で確かめてから取る（symlink・submodule・ディレクトリは読まない）。
    // SKILL.md は全部が上限に収まらなければ失敗。参考資料は上限・件数に収まる分だけ読み、残りとバイナリは飛ばす
    let mut files: Vec<(&str, &str, &TreeEntry)> = vec![];
    let mut total: u64 = 0;
    for name in &names {
        let path = format!("{prefix}{name}/SKILL.md");
        let e = tree.iter().find(|e| e.path == path).expect("listed above");
        let size = e.size.unwrap_or(u64::MAX);
        ensure!(
            size <= MAX_FILE_BYTES as u64,
            "{path} is larger than {MAX_FILE_BYTES} bytes"
        );
        total += size;
        ensure!(
            total <= MAX_TOTAL_BYTES as u64,
            "SKILL.md files are larger than {MAX_TOTAL_BYTES} bytes in total"
        );
        files.push((name, "SKILL.md", e));
    }
    let mut skipped = 0usize;
    for name in &names {
        let dir = format!("{prefix}{name}/");
        for e in tree.iter().filter(|e| e.path.starts_with(&dir)) {
            let rel = &e.path[dir.len()..];
            if rel == "SKILL.md" || !e.is_regular_file() {
                continue;
            }
            let size = e.size.unwrap_or(u64::MAX);
            if is_binary_name(rel)
                || size > MAX_FILE_BYTES as u64
                || total + size > MAX_TOTAL_BYTES as u64
                || files.len() >= MAX_FILES
            {
                skipped += 1;
                continue;
            }
            total += size;
            files.push((name, rel, e));
        }
    }
    if skipped > 0 {
        tracing::info!(
            skills.skipped_files = skipped,
            "skipped skill reference files"
        );
    }

    let mut skill_mds = BTreeMap::new();
    let mut extra: BTreeMap<&str, Vec<(String, String)>> = BTreeMap::new();
    for (name, rel, e) in files {
        let bytes = github.raw(token, repo, &sha, &e.path).await?;
        ensure!(
            bytes.len() <= MAX_FILE_BYTES,
            "{} is larger than {MAX_FILE_BYTES} bytes",
            e.path
        );
        if rel == "SKILL.md" {
            let text =
                String::from_utf8(bytes).with_context(|| format!("{} is not UTF-8", e.path))?;
            skill_mds.insert(name, text);
        } else if let Ok(text) = String::from_utf8(bytes) {
            // 画像などのテキストでない参考資料は読ませない
            extra.entry(name).or_default().push((rel.to_string(), text));
        }
    }
    let mut skills = vec![];
    for (dir_name, md) in skill_mds {
        let mut skill =
            Skill::parse(&md).with_context(|| format!("{prefix}{dir_name}/SKILL.md"))?;
        ensure!(
            skill.name == dir_name,
            "{prefix}{dir_name}/SKILL.md has name {:?}; it must match the directory",
            skill.name
        );
        for (rel, text) in extra.remove(dir_name).unwrap_or_default() {
            skill = skill.with_file(rel, text);
        }
        skills.push(skill);
    }
    Ok((SkillSet::new(skills)?, sha))
}

/// 読ませても意味の無い（テキストでない）参考資料
fn is_binary_name(path: &str) -> bool {
    const EXTS: &[&str] = &[
        "png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "svgz", "ttf", "otf", "woff", "woff2",
        "pdf", "zip", "gz", "tar", "mp3", "wav", "mp4", "mov", "docx", "xlsx", "pptx", "bin",
    ];
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| EXTS.contains(&ext.to_ascii_lowercase().as_str()))
}

/// 本番の [`GitHubFiles`]（認証なし。公開 repo だけ）
pub(crate) struct GitHubHttp {
    client: reqwest::Client,
    api_base: String,
    raw_base: String,
}

impl GitHubHttp {
    pub(crate) fn new() -> Self {
        Self::with_bases(
            "https://api.github.com",
            "https://raw.githubusercontent.com",
        )
    }

    pub(crate) fn with_bases(api_base: &str, raw_base: &str) -> Self {
        let client = reqwest::Client::builder()
            .user_agent("botcast-worker")
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("reqwest client");
        Self {
            client,
            api_base: api_base.trim_end_matches('/').to_string(),
            raw_base: raw_base.trim_end_matches('/').to_string(),
        }
    }

    async fn get(
        &self,
        url: String,
        accept: &str,
        token: Option<&ApiKey>,
    ) -> anyhow::Result<reqwest::Response> {
        let mut req = self
            .client
            .get(&url)
            .header(reqwest::header::ACCEPT, accept);
        if let Some(token) = token {
            // トークンは API のホストにだけ送る（raw のホストには送らない）
            ensure!(
                url.starts_with(&format!("{}/", self.api_base)),
                "refusing to send the GitHub token outside the API host"
            );
            let mut value =
                reqwest::header::HeaderValue::from_str(&format!("Bearer {}", token.expose()))
                    .context("the GitHub token has invalid characters")?;
            value.set_sensitive(true);
            req = req.header(reqwest::header::AUTHORIZATION, value);
        }
        let res = req.send().await.context("Failed to reach GitHub")?;
        let status = res.status();
        if !status.is_success() {
            if token.is_some() {
                bail!("GitHub returned {status} (the token must be able to read the repo and the ref must exist)");
            }
            bail!("GitHub returned {status} (the repo must be public and the ref must exist)");
        }
        Ok(res)
    }
}

impl Default for GitHubHttp {
    fn default() -> Self {
        Self::new()
    }
}

/// パスの各要素を URL 用に符号化する（`/` は残す）
fn encode_path(path: &str) -> String {
    path.split('/')
        .map(|s| url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>())
        .collect::<Vec<_>>()
        .join("/")
}

#[async_trait]
impl GitHubFiles for GitHubHttp {
    async fn resolve(
        &self,
        token: Option<&ApiKey>,
        repo: &str,
        git_ref: &str,
    ) -> anyhow::Result<String> {
        let url = format!(
            "{}/repos/{repo}/commits/{}",
            self.api_base,
            encode_path(git_ref)
        );
        let sha = self
            .get(url, "application/vnd.github.sha", token)
            .await?
            .text()
            .await?;
        Ok(sha.trim().to_string())
    }

    async fn tree(
        &self,
        token: Option<&ApiKey>,
        repo: &str,
        sha: &str,
    ) -> anyhow::Result<Vec<TreeEntry>> {
        #[derive(Deserialize)]
        struct Tree {
            tree: Vec<TreeEntry>,
            #[serde(default)]
            truncated: bool,
        }
        let url = format!("{}/repos/{repo}/git/trees/{sha}?recursive=1", self.api_base);
        let tree: Tree = self
            .get(url, "application/vnd.github+json", token)
            .await?
            .json()
            .await
            .context("Failed to read the GitHub tree")?;
        ensure!(!tree.truncated, "the repo is too large to list");
        Ok(tree.tree)
    }

    async fn raw(
        &self,
        token: Option<&ApiKey>,
        repo: &str,
        sha: &str,
        path: &str,
    ) -> anyhow::Result<Vec<u8>> {
        let mut res = match token {
            // 非公開 repo は API の contents（raw）で取る。トークンを API のホストの外に出さない
            Some(_) => {
                let url = format!(
                    "{}/repos/{repo}/contents/{}?ref={sha}",
                    self.api_base,
                    encode_path(path)
                );
                self.get(url, "application/vnd.github.raw", token).await?
            }
            None => {
                let url = format!("{}/{repo}/{sha}/{}", self.raw_base, encode_path(path));
                self.get(url, "*/*", None).await?
            }
        };
        let mut body = vec![];
        while let Some(chunk) = res.chunk().await? {
            body.extend_from_slice(&chunk);
            ensure!(
                body.len() <= MAX_FILE_BYTES,
                "{path} is larger than {MAX_FILE_BYTES} bytes"
            );
        }
        Ok(body)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Mutex;

    /// 組み込みの skill だけを返す [`SkillLoader`]（GitHub に繋がない）
    pub(crate) fn builtin_loader() -> PodcastSkills {
        PodcastSkills {
            secrets: Arc::new(FakeSecrets::default()),
            github: Arc::new(FakeGitHub::default()),
            cms: Arc::new(FakeOwnerSkills::default()),
        }
    }

    /// `skill_id` → レコード
    #[derive(Default)]
    pub(crate) struct FakeOwnerSkills(pub BTreeMap<String, Value>);

    #[async_trait]
    impl OwnerSkills for FakeOwnerSkills {
        async fn skill_as(&self, skill_id: &str, owner: &str) -> anyhow::Result<Option<Value>> {
            // CMS の read: owner と同じく、持ち主でなければ読めない
            Ok(self
                .0
                .get(skill_id)
                .filter(|r| r["owner_id"].as_str() == Some(owner))
                .cloned())
        }
    }

    fn owner_skill(owner: &str, name: &str) -> Value {
        json!({ "id": name, "owner_id": owner, "data": {
            "name": name, "description": format!("{name} の手引き"), "body": format!("{name} の本文")
        } })
    }

    #[tokio::test]
    async fn cms_skills_are_read_as_the_podcast_owner() {
        let loader = PodcastSkills {
            secrets: Arc::new(FakeSecrets::default()),
            github: Arc::new(FakeGitHub::default()),
            cms: Arc::new(FakeOwnerSkills(BTreeMap::from([
                ("mine".to_string(), owner_skill("user:a", "my-tone")),
                ("theirs".to_string(), owner_skill("user:b", "their-tone")),
            ]))),
        };
        let mut p = podcast(json!([
            { "source": "builtin" },
            { "source": "cms", "skill_id": "mine", "always": true }
        ]));
        p["owner_id"] = json!("user:a");
        let loaded = loader.load(&p).await.unwrap();
        assert_eq!(loaded.sources, vec!["builtin", "cms:mine"]);
        assert!(loaded.set.get_skill("my-tone").unwrap().always);

        // 他人の skill・無い skill・不正な ID・持ち主のいない番組は失敗
        for (owner, id) in [
            (Some("user:a"), "theirs"),
            (Some("user:a"), "nope"),
            (Some("user:a"), "../x"),
            (None, "mine"),
        ] {
            let mut p = podcast(json!([{ "source": "cms", "skill_id": id }]));
            if let Some(owner) = owner {
                p["owner_id"] = json!(owner);
            }
            assert!(loader.load(&p).await.is_err(), "{owner:?} {id}");
        }
        // レコードの持ち主が違えば読めても使わない（CMS の権限に頼り切らない）
        let leaky = PodcastSkills {
            secrets: Arc::new(FakeSecrets::default()),
            github: Arc::new(FakeGitHub::default()),
            cms: Arc::new(LeakySkills),
        };
        let mut p = podcast(json!([{ "source": "cms", "skill_id": "x" }]));
        p["owner_id"] = json!("user:a");
        assert!(leaky.load(&p).await.is_err());
    }

    struct LeakySkills;

    #[async_trait]
    impl OwnerSkills for LeakySkills {
        async fn skill_as(&self, _: &str, _: &str) -> anyhow::Result<Option<Value>> {
            Ok(Some(owner_skill("user:b", "x")))
        }
    }

    #[derive(Default)]
    pub(crate) struct FakeGitHub {
        pub files: BTreeMap<String, (String, Vec<u8>)>,
        pub raws: Mutex<Vec<String>>,
    }

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
    const GH_TOKEN: &str = "github_pat_test_0123456789";

    /// 持ち主 → GitHub のトークン
    #[derive(Default)]
    pub(crate) struct FakeSecrets(pub BTreeMap<String, String>);

    #[async_trait]
    impl SecretStore for FakeSecrets {
        async fn user_secret(&self, owner: &str, name: &str) -> anyhow::Result<Option<ApiKey>> {
            assert_eq!(name, GITHUB_TOKEN_SECRET);
            Ok(self.0.get(owner).map(|t| ApiKey::new(t.clone())))
        }
    }

    #[tokio::test]
    async fn private_repos_are_read_with_the_owners_token() {
        let loader = |secrets: &[(&str, &str)]| PodcastSkills {
            github: Arc::new(FakeGitHub::with(&[(
                "tone/SKILL.md",
                "100644",
                &md("tone"),
            )])),
            cms: Arc::new(FakeOwnerSkills::default()),
            secrets: Arc::new(FakeSecrets(
                secrets
                    .iter()
                    .map(|(o, t)| (o.to_string(), t.to_string()))
                    .collect(),
            )),
        };
        let private = |owner: Option<&str>| {
            let mut p =
                podcast(json!([{ "source": "github", "repo": "o/private", "private": true }]));
            if let Some(owner) = owner {
                p["owner_id"] = json!(owner);
            }
            p
        };
        let ok = loader(&[("user:a", GH_TOKEN)]);
        let loaded = ok.load(&private(Some("user:a"))).await.unwrap();
        assert_eq!(loaded.sources, vec![format!("github:o/private@{SHA}")]);
        assert!(loaded.set.get_skill("tone").is_some());

        // トークンが無い・空・他人のもの・持ち主がユーザーでないなら失敗し、トークンをエラーに出さない
        for (secrets, owner) in [
            (vec![], Some("user:a")),
            (vec![("user:a", "  ")], Some("user:a")),
            (vec![("user:b", GH_TOKEN)], Some("user:a")),
            (vec![("user:a", GH_TOKEN)], None),
            (vec![("user:a", GH_TOKEN)], Some("service:x")),
        ] {
            let Err(err) = loader(&secrets).load(&private(owner)).await else {
                panic!("loaded without a usable token: {owner:?}");
            };
            let msg = format!("{err:#}");
            assert!(!msg.contains(GH_TOKEN), "{msg}");
            assert!(msg.contains("トークン") || msg.contains("404"), "{msg}");
        }
        // private を付けなければトークンを使わない（非公開 repo は見えない）
        let mut p = podcast(json!([{ "source": "github", "repo": "o/private" }]));
        p["owner_id"] = json!("user:a");
        assert!(ok.load(&p).await.is_err());
    }

    #[tokio::test]
    async fn the_token_goes_only_to_the_api_host() {
        use std::io::{Read, Write};
        // 来たリクエストの最初の行と Authorization を記録して 404 を返すサーバー
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen2 = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = req.lines().next().unwrap_or_default().to_string();
                let auth = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                    .map(|l| l.to_string());
                seen2.lock().unwrap().push(format!("{line} | {auth:?}"));
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
            }
        });
        let gh = GitHubHttp::with_bases(&format!("{base}/api"), &format!("{base}/raw"));
        let token = ApiKey::new(GH_TOKEN.to_string());
        let err = gh
            .raw(Some(&token), "o/r", SHA, "a/b.md")
            .await
            .unwrap_err();
        assert!(!format!("{err:#}").contains(GH_TOKEN));
        let _ = gh.raw(None, "o/r", SHA, "a/b.md").await;
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.len(), 2, "{seen:?}");
        assert!(
            seen[0].starts_with(&format!("GET /api/repos/o/r/contents/a/b.md?ref={SHA}")),
            "{seen:?}"
        );
        assert!(seen[0].contains(&format!("Bearer {GH_TOKEN}")), "{seen:?}");
        assert!(
            seen[1].starts_with(&format!("GET /raw/o/r/{SHA}/a/b.md")),
            "{seen:?}"
        );
        assert!(seen[1].ends_with("| None"), "{seen:?}");
    }

    impl FakeGitHub {
        fn with(files: &[(&str, &str, &[u8])]) -> Self {
            Self {
                files: files
                    .iter()
                    .map(|(p, mode, body)| (p.to_string(), (mode.to_string(), body.to_vec())))
                    .collect(),
                raws: Mutex::default(),
            }
        }
    }

    #[async_trait]
    impl GitHubFiles for FakeGitHub {
        async fn resolve(
            &self,
            token: Option<&ApiKey>,
            repo: &str,
            git_ref: &str,
        ) -> anyhow::Result<String> {
            // 非公開の repo はトークンが無ければ見えない
            if repo == "o/private" {
                ensure!(token.map(ApiKey::expose) == Some(GH_TOKEN), "404");
            } else {
                ensure!(repo == "o/skills", "404");
            }
            ensure!(!self.files.is_empty(), "404");
            ensure!(git_ref == "HEAD" || git_ref == "v1", "404");
            Ok(SHA.into())
        }
        async fn tree(
            &self,
            _: Option<&ApiKey>,
            _: &str,
            _: &str,
        ) -> anyhow::Result<Vec<TreeEntry>> {
            Ok(self
                .files
                .iter()
                .map(|(path, (mode, body))| TreeEntry {
                    path: path.clone(),
                    mode: mode.clone(),
                    kind: if mode == "160000" { "commit" } else { "blob" }.into(),
                    size: Some(body.len() as u64),
                })
                .collect())
        }
        async fn raw(
            &self,
            _: Option<&ApiKey>,
            _: &str,
            sha: &str,
            path: &str,
        ) -> anyhow::Result<Vec<u8>> {
            assert_eq!(sha, SHA);
            self.raws.lock().unwrap().push(path.to_string());
            Ok(self.files[path].1.clone())
        }
    }

    fn md(name: &str) -> Vec<u8> {
        format!("---\nname: {name}\ndescription: {name} の手引き\n---\n{name} の本文\n")
            .into_bytes()
    }

    fn podcast(skills: Value) -> Value {
        json!({ "id": "p", "data": { "title": "t", "skills": skills } })
    }

    #[test]
    fn builtin_skills_parse() {
        let set = builtin_skills();
        assert_eq!(
            set.names().collect::<Vec<_>>(),
            vec!["script-writing", "using-sources"]
        );
        let prompt = set.system_prompt();
        assert!(prompt.contains("- script-writing（常に読む）: "));
        assert!(prompt.contains("<skill name=\"script-writing\">"));
        assert!(prompt.contains("- using-sources: "));
        assert!(!prompt.contains("# 資料の扱い方"));
    }

    #[tokio::test]
    async fn no_setting_uses_builtin_skills() {
        let loaded = builtin_loader()
            .load(&json!({ "id": "p", "data": { "title": "t" } }))
            .await
            .unwrap();
        assert_eq!(loaded.sources, vec!["builtin"]);
        assert!(loaded.set.get_skill("script-writing").unwrap().always);
        assert!(!loaded.set.get_skill("using-sources").unwrap().always);
        // 空のリストなら skill を使わない
        let none = builtin_loader().load(&podcast(json!([]))).await.unwrap();
        assert!(none.set.is_empty());
    }

    #[tokio::test]
    async fn sources_stack_and_later_ones_win_by_name() {
        let mine = "---\nname: script-writing\ndescription: 自分の書き方\n---\n自分版\n".as_bytes();
        let loader = PodcastSkills {
            secrets: Arc::new(FakeSecrets::default()),
            cms: Arc::new(FakeOwnerSkills::default()),
            github: Arc::new(FakeGitHub::with(&[
                ("script-writing/SKILL.md", "100644", mine),
                ("tone/SKILL.md", "100644", &md("tone")),
            ])),
        };
        let loaded = loader
            .load(&podcast(json!([
                { "source": "builtin" },
                { "source": "github", "repo": "o/skills", "ref": "v1", "always": true }
            ])))
            .await
            .unwrap();
        assert_eq!(
            loaded.sources,
            vec!["builtin".to_string(), format!("github:o/skills@{SHA}")]
        );
        assert_eq!(
            loaded.set.names().collect::<Vec<_>>(),
            vec!["script-writing", "tone", "using-sources"]
        );
        // 組み込みの script-writing は下の GitHub のもので置き換わる
        let sw = loaded.set.get_skill("script-writing").unwrap();
        assert_eq!(sw.body, "自分版\n");
        assert!(loaded.set.get_skill("tone").unwrap().always);
        assert!(!loaded.set.get_skill("using-sources").unwrap().always);

        // 組み込みの行が無ければ組み込みは使わない
        let only = loader
            .load(&podcast(
                json!([{ "source": "github", "repo": "o/skills" }]),
            ))
            .await
            .unwrap();
        assert_eq!(
            only.set.names().collect::<Vec<_>>(),
            vec!["script-writing", "tone"]
        );
        assert!(!only.set.get_skill("tone").unwrap().always);
    }

    #[tokio::test]
    async fn broken_sources_fail_instead_of_being_skipped() {
        for skills in [
            json!([{ "source": "builtin" }, { "source": "github", "repo": "o/missing" }]),
            json!([{ "source": "inline", "items": ["x"] }]),
            json!([{ "source": "builtin", "repo": "o/skills" }]),
            json!({ "source": "builtin" }),
            json!(vec![json!({ "source": "builtin" }); MAX_SKILL_SOURCES + 1]),
        ] {
            assert!(
                builtin_loader()
                    .load(&podcast(skills.clone()))
                    .await
                    .is_err(),
                "{skills}"
            );
        }
    }

    #[tokio::test]
    async fn github_reads_skills_pinned_to_the_commit() {
        let gh = FakeGitHub::with(&[
            ("skills/talk/SKILL.md", "100644", &md("talk")),
            ("skills/talk/ref/tone.md", "100644", "口調".as_bytes()),
            ("skills/talk/logo.png", "100644", &[0xff, 0xfe, 0x00]),
            ("skills/talk/data.dat", "100644", &[0xff, 0xfe, 0x00]),
            ("skills/talk/secret", "120000", b"/proc/self/environ"),
            ("skills/talk/vendor", "160000", b""),
            ("skills/qa/SKILL.md", "100755", &md("qa")),
            ("README.md", "100644", b"# readme"),
            ("other/x/SKILL.md", "100644", &md("x")),
        ]);
        let (set, sha) = load_github(&gh, None, "o/skills", Some("v1"), Some("skills/"), None)
            .await
            .unwrap();
        assert_eq!(sha, SHA);
        assert_eq!(set.names().collect::<Vec<_>>(), vec!["qa", "talk"]);
        let tools = Arc::new(set).tools();
        let tone = tools[1]
            .call(&json!({ "name": "talk", "path": "ref/tone.md" }))
            .await
            .unwrap();
        assert_eq!(tone, "口調");
        // symlink・submodule・バイナリの拡張子は取りにいかない。UTF-8 でないファイルは読ませない
        let raws = gh.raws.lock().unwrap().clone();
        assert!(!raws
            .iter()
            .any(|p| p.ends_with("secret") || p.ends_with("vendor")));
        assert!(tools[1]
            .call(&json!({ "name": "talk", "path": "logo.png" }))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn github_rejects_bad_inputs_and_mismatched_names() {
        let gh = FakeGitHub::with(&[("talk/SKILL.md", "100644", &md("talk"))]);
        assert!(load_github(&gh, None, "o/skills", None, None, None)
            .await
            .is_ok());
        for (repo, r, path) in [
            ("-o/skills", None, None),
            ("o/skills/x", None, None),
            ("o/skills", Some("-uhelp"), None),
            ("o/skills", Some("a/../b"), None),
            ("o/skills", None, Some("../x")),
            ("o/skills", None, Some("/abs")),
        ] {
            assert!(
                load_github(&gh, None, repo, r, path, None).await.is_err(),
                "{repo} {r:?} {path:?}"
            );
        }
        let two = FakeGitHub::with(&[
            ("talk/SKILL.md", "100644", &md("talk")),
            ("qa/SKILL.md", "100644", &md("qa")),
        ]);
        let only = ["qa".to_string()];
        let (set, _) = load_github(&two, None, "o/skills", None, None, Some(&only))
            .await
            .unwrap();
        assert_eq!(set.names().collect::<Vec<_>>(), vec!["qa"]);
        assert!(two
            .raws
            .lock()
            .unwrap()
            .iter()
            .all(|p| !p.starts_with("talk/")));
        let missing = ["nope".to_string()];
        assert!(
            load_github(&two, None, "o/skills", None, None, Some(&missing))
                .await
                .is_err()
        );
        let wrong = FakeGitHub::with(&[("talk/SKILL.md", "100644", &md("other"))]);
        assert!(load_github(&wrong, None, "o/skills", None, None, None)
            .await
            .is_err());
        let symlinked = FakeGitHub::with(&[("talk/SKILL.md", "120000", &md("talk"))]);
        assert!(load_github(&symlinked, None, "o/skills", None, None, None)
            .await
            .is_err());
        // 大きすぎる参考資料は飛ばし、大きすぎる SKILL.md は失敗させる
        let big = vec![b'x'; MAX_FILE_BYTES + 1];
        let large_ref = FakeGitHub::with(&[
            ("talk/SKILL.md", "100644", &md("talk")),
            ("talk/big.md", "100644", &big),
        ]);
        let (set, _) = load_github(&large_ref, None, "o/skills", None, None, None)
            .await
            .unwrap();
        let tools = Arc::new(set).tools();
        assert!(tools[1]
            .call(&json!({ "name": "talk", "path": "big.md" }))
            .await
            .is_err());
        assert!(large_ref
            .raws
            .lock()
            .unwrap()
            .iter()
            .all(|p| p != "talk/big.md"));
        let mut huge_md = md("talk");
        huge_md.extend(vec![b'x'; MAX_FILE_BYTES]);
        let large_md = FakeGitHub::with(&[("talk/SKILL.md", "100644", &huge_md)]);
        assert!(load_github(&large_md, None, "o/skills", None, None, None)
            .await
            .is_err());
    }

    /// 本物の公開 repo（anthropics/skills）を読む
    #[tokio::test]
    #[ignore]
    async fn github_against_real_repo() {
        let (set, sha) = load_github(
            &GitHubHttp::new(),
            None,
            "anthropics/skills",
            None,
            Some("skills"),
            Some(&["skill-creator".to_string()]),
        )
        .await
        .unwrap();
        assert_eq!(sha.len(), 40);
        assert_eq!(set.names().collect::<Vec<_>>(), vec!["skill-creator"]);
    }
}
