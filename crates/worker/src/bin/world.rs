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
    let parent = dir
        .parent()
        .ok_or_else(|| anyhow::anyhow!("bad dir {dir:?}"))?;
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
            let id = cms.create_world(&title).await?;
            let rev = copy_world(&fs, &name, &cms, &id).await?;
            let n = cms.load(&id).await?.files.len();
            println!("imported {n} files into world {id} (revision {})", rev.0);
        }
        Command::Export {
            world_id,
            dir,
            owner,
        } => {
            let (fs, name) = split(&dir)?;
            let cms = CmsWorldStore::new(conn, Some(owner));
            let rev = copy_world(&cms, &world_id, &fs, &name).await?;
            println!(
                "exported world {world_id} to {} (revision {})",
                dir.display(),
                rev.0
            );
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
