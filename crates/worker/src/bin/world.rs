//! 世界をディレクトリ（git の作業ツリー）と botcast の世界（CMS の `worlds` + repo）のあいだで写す。
//!
//! ```bash
//! # 取り込み: ディレクトリの世界を user:xxxx の新しい世界にする
//! cargo run -p worker --bin world -- import ../worldline-fixtures/isekai --title 異世界 --owner user:xxxx
//! # 書き出し: 世界をディレクトリに写す（ディレクトリの chapters/ と text/ は世界と同じになる）
//! cargo run -p worker --bin world -- export <world_id> ./isekai-out --owner user:xxxx
//! # lint: 世界を一時ディレクトリに書き出して worldline lint（ジョブ lintWorld と同じ道）
//! cargo run -p worker --bin world -- lint <world_id> --owner user:xxxx
//! ```
//!
//! CMS は worker と同じ環境変数（`CMS_URL` / `CMS_TENANT` / `API_KEY`）。repo の置き場所は
//! `CLOUDFLARE_ACCOUNT_ID` + `CLOUDFLARE_API_TOKEN`（Artifacts）か `WORLD_GIT_ROOT`（手元の bare repo）

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use worker::usecase::worlds::cli;

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// ディレクトリの世界を新しい世界にする
    Import {
        dir: PathBuf,
        #[arg(long)]
        title: String,
        /// 持ち主（`user:<id>`）
        #[arg(long)]
        owner: String,
    },
    /// 世界をディレクトリに写す（ディレクトリは既にあること）
    Export {
        world_id: String,
        dir: PathBuf,
        #[arg(long)]
        owner: String,
    },
    /// 世界を lint する（指摘の数と、違反の一覧を出す）
    Lint {
        world_id: String,
        #[arg(long)]
        owner: String,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Import { dir, title, owner } => {
            let id = cli::import(&dir, &title, &owner).await?;
            println!("imported {} into world {id}", dir.display());
        }
        Command::Export {
            world_id,
            dir,
            owner,
        } => {
            let rev = cli::export(&world_id, &dir, &owner).await?;
            println!(
                "exported world {world_id} to {} (revision {rev})",
                dir.display()
            );
        }
        Command::Lint { world_id, owner } => {
            let (rev, report) = cli::lint(&world_id, &owner).await?;
            let c = report.counts();
            println!(
                "revision {rev}: {:?} ({} error, {} warn, {} unknown)",
                report.exit, c.error, c.warn, c.unknown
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
