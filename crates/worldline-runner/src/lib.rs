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
}

#[async_trait]
impl Linter for WorldlineCli {
    async fn lint(&self, dir: &Path) -> anyhow::Result<LintReport> {
        // span の guard（`enter`）は await をまたげない（!Send）ので instrument で包む。
        // span にはディレクトリも本文も入れない（終了コードだけ）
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
}

#[async_trait]
impl world::Snapshotter for WorldlineCli {
    async fn snapshot(&self, dir: &Path) -> anyhow::Result<serde_json::Value> {
        let span = tracing::info_span!("worldline.snapshot", exit_code = tracing::field::Empty);
        let out = tokio::process::Command::new(&self.bin)
            .arg("snapshot")
            .arg(dir)
            .arg("--json")
            .output()
            .instrument(span.clone())
            .await
            .map_err(|e| anyhow::anyhow!("failed to run {:?}: {e}", self.bin))?;
        span.record("exit_code", out.status.code().unwrap_or(-1));
        anyhow::ensure!(
            out.status.success(),
            "worldline snapshot failed ({:?}): {}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout)
            .map_err(|e| anyhow::anyhow!("worldline snapshot --json is not JSON: {e}"))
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

    /// `world` の文脈のテストが使う JSON（`tests/fixtures/radio.*.json`）が、今の worldline の出力と同じこと。
    /// 違えば worldline の版が変わったので、JSON を出し直して文脈のテストを見直す
    #[tokio::test]
    #[ignore = "needs the worldline CLI"]
    async fn radio_fixture_outputs_match_saved_json() {
        use world::Snapshotter;
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../world/tests/fixtures");
        let cli = WorldlineCli::from_env();
        let read = |name: &str| -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(base.join(name)).unwrap()).unwrap()
        };
        let report = cli.lint(&base.join("radio")).await.unwrap();
        assert_eq!(report.exit, LintExit::Clean);
        assert_eq!(report.json, read("radio.lint.json"));
        let snapshot = cli.snapshot(&base.join("radio")).await.unwrap();
        assert_eq!(snapshot, read("radio.snapshot.json"));
    }

    #[tokio::test]
    async fn missing_binary_is_an_error() {
        let cli = WorldlineCli::new("/nonexistent/worldline");
        assert!(cli.lint(&fixture()).await.is_err());
    }
}
