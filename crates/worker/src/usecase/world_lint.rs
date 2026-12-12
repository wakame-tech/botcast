//! 世界の lint（ジョブ `lintWorld`。queue `interactive`）。
//! 世界を一時ディレクトリに書き出して lint し、`changes` があれば当てた写しも lint して指摘の差を返す。
//! 何も保存しない（保存の前に確かめるのに使う）

use super::worlds::{lint_files, WorldAccess};
use agent_kit::jobs::{JobHandler, JobOutput, JobRecord};
use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use world::{apply_changes, delta, Change, LintReport, Linter};

pub(crate) const LINT_WORLD: &str = "lintWorld";

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum LintArgs {
    #[serde(rename_all = "camelCase")]
    LintWorld {
        world_id: String,
        #[serde(default)]
        changes: Vec<Change>,
    },
}

fn parse(job: &JobRecord) -> Result<(String, Vec<Change>), String> {
    let LintArgs::LintWorld { world_id, changes } =
        serde_json::from_value(job.data.args.clone())
            .map_err(|e| format!("ジョブの引数が正しくありません: {e}"))?;
    Ok((world_id, changes))
}

pub(crate) struct LintWorldHandler {
    /// 世界の置き場所が無い（環境変数が無い）ときは `None`。ジョブは失敗にする
    pub worlds: Option<Arc<WorldAccess>>,
    pub linter: Arc<dyn Linter>,
}

fn summary(r: &LintReport) -> Value {
    json!({ "exit": r.exit, "counts": r.counts() })
}

impl LintWorldHandler {
    fn worlds(&self) -> Result<&WorldAccess, String> {
        self.worlds
            .as_deref()
            .ok_or_else(|| "世界の置き場所が設定されていません".to_string())
    }
}

#[async_trait]
impl JobHandler for LintWorldHandler {
    async fn authorize(&self, job: &JobRecord) -> Result<(), String> {
        let (world_id, _) = parse(job)?;
        let owner = job.owner_id.as_deref().ok_or("ジョブの持ち主がいません")?;
        self.worlds()?
            .open_as(owner, &world_id)
            .await
            .map_err(|e| format!("{e:#}"))?;
        Ok(())
    }

    async fn run(&self, job: &JobRecord, out: &mut JobOutput) -> Result<(), String> {
        let (world_id, changes) = parse(job)?;
        let owner = job.owner_id.as_deref().ok_or("ジョブの持ち主がいません")?;
        let worlds = self.worlds()?;
        let world = worlds
            .open_as(owner, &world_id)
            .await
            .map_err(|e| format!("{e:#}"))?;
        let snapshot = worlds.load(&world).await.map_err(|e| format!("{e:#}"))?;
        let base = lint_files(self.linter.as_ref(), &snapshot.files)
            .await
            .map_err(|e| format!("{e:#}"))?;
        let mut result = json!({ "revision": snapshot.revision, "base": summary(&base) });
        if !changes.is_empty() {
            let files = apply_changes(&snapshot, &changes);
            let draft = lint_files(self.linter.as_ref(), &files)
                .await
                .map_err(|e| format!("{e:#}"))?;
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

    fn timeout(&self) -> std::time::Duration {
        std::time::Duration::from_secs(120)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usecase::worlds::test_support::FakeRecords;
    use agent_kit::jobs::JobData;
    use world::memory::MemoryWorldStore;
    use world::{FilePath, LintExit};

    /// `chapters/bad.pug` があれば違反 1 件、無ければ指摘なしを返すフェイク
    struct FakeLinter;
    #[async_trait]
    impl Linter for FakeLinter {
        async fn lint(&self, dir: &std::path::Path) -> anyhow::Result<LintReport> {
            let bad = dir.join("chapters/bad.pug").exists();
            Ok(LintReport {
                exit: if bad {
                    LintExit::Violations
                } else {
                    LintExit::Clean
                },
                json: if bad {
                    json!({ "diags": [{ "rule": "names", "sev": "error", "msg": "m", "data": {}, "facts": ["x"], "who": [] }] })
                } else {
                    json!({ "diags": [] })
                },
            })
        }
    }

    async fn fixture() -> (LintWorldHandler, String, Arc<WorldAccess>) {
        let access = Arc::new(WorldAccess {
            records: Arc::new(FakeRecords::default()),
            store: Arc::new(MemoryWorldStore::default()),
        });
        let id = access.create("user:a", "t").await.unwrap();
        let world = access.open_as("user:a", &id).await.unwrap();
        let rev = access.load(&world).await.unwrap().revision;
        access
            .store
            .save(
                &world.repo,
                &rev,
                vec![Change::Put {
                    path: FilePath::new("chapters/a.pug").unwrap(),
                    body: "A".into(),
                }],
            )
            .await
            .unwrap();
        let handler = LintWorldHandler {
            worlds: Some(access.clone()),
            linter: Arc::new(FakeLinter),
        };
        (handler, id, access)
    }

    fn job(owner: &str, args: Value) -> JobRecord {
        JobRecord {
            id: "j1".to_string(),
            owner_id: Some(owner.to_string()),
            version: 1,
            created_at: None,
            data: JobData::from_value(
                &json!({ "args": args, "status": "running", "queue": "interactive" }),
            )
            .unwrap(),
        }
    }

    #[tokio::test]
    async fn only_the_world_owner_can_lint() {
        let (h, id, _) = fixture().await;
        let args = json!({ "type": "lintWorld", "worldId": id });
        assert!(h.authorize(&job("user:a", args.clone())).await.is_ok());
        assert!(h.authorize(&job("user:b", args)).await.is_err());
        assert!(h
            .authorize(&job(
                "user:a",
                json!({ "type": "lintWorld", "worldId": "missing" })
            ))
            .await
            .is_err());
        // repo の名前は引数から受け取らない
        assert!(h
            .authorize(&job(
                "user:a",
                json!({ "type": "lintWorld", "worldId": id, "repo": "w-x" })
            ))
            .await
            .is_err());
    }

    #[tokio::test]
    async fn reports_base_and_draft_delta_without_saving() {
        let (h, id, access) = fixture().await;
        let args = json!({ "type": "lintWorld", "worldId": id, "changes": [{ "op": "put", "path": "chapters/bad.pug", "body": "x" }] });
        let mut out = JobOutput::default();
        h.run(&job("user:a", args), &mut out).await.unwrap();
        let result = out.result.unwrap();
        assert_eq!(result["base"]["exit"], "clean");
        assert_eq!(result["draft"]["exit"], "violations");
        assert_eq!(result["draft"]["addsViolation"], true);
        assert_eq!(result["draft"]["added"].as_array().unwrap().len(), 1);
        // 保存していない
        let world = access.open_as("user:a", &id).await.unwrap();
        assert_eq!(access.load(&world).await.unwrap().files.len(), 1);
    }

    #[tokio::test]
    async fn fails_without_a_world_store() {
        let h = LintWorldHandler {
            worlds: None,
            linter: Arc::new(FakeLinter),
        };
        let err = h
            .authorize(&job(
                "user:a",
                json!({ "type": "lintWorld", "worldId": "w1" }),
            ))
            .await
            .unwrap_err();
        assert!(err.contains("設定されていません"));
    }
}
