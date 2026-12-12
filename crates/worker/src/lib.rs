//! Worker クレート — ジョブキュー処理と MCP サーバー。
//!
//! # システム概要
//!
//! Botcast はポッドキャスト自動生成システム。
//!
//! | コンポーネント | 技術 | 役割 |
//! |---|---|---|
//! | web | React / TanStack Router / UnoCSS | UI。botcast-cms に JWT で直接アクセスする |
//! | worker | Rust / Axum / kafru / rmcp / VoiceVox | ジョブ実行。CMS の `jobs` を読みに行って取り、実行して結果を書き戻す（外への通信だけ）。HTTP は web 向けの `/jobs`・`/voices/{id}/previews` だけ |
//! | botcast-cms | Rust / Axum / SurrealDB | 認証 (JWT)・Podcast/Episode/Script データ・音声/字幕ファイル管理 |
//!
//! ## 機能
//!
//! - サインイン (web が Firebase の Google ログインで得た ID トークンを botcast-cms の `/auth/firebase` で JWT に交換)
//! - ポッドキャスト (`Podcast`) / エピソード (`Episode`) の管理 (botcast-cms)
//! - ジョブは CMS の `jobs` のレコード（web の `POST /jobs`、CMS の API・MCP で作る）。worker が queue（`default` / `interactive`）ごとに取って実行する（ランナーは `agent_kit::jobs`、botcast の置き場とハンドラーは `usecase::job_queue`。声の試聴 `previewVoice` もジョブにできる）
//! - LLM エージェント (Claude) が MCP 経由で台本を生成し CMS に保存
//! - 台本から VoiceVox TTS で音声を合成し botcast-cms に保存
//! - 番組のスクリプト、または LLM で新しいエピソードを定期生成 (`GenerateEpisode`・`ScheduleSync`)
//! - 許可したホストだけを worker が取得する Web の取得 (`fetch_url` ツール・`schedule.sources`。SSRF 対策つき)
//!
//! クレート依存関係とタスクフローの詳細は [`usecase`] モジュールを参照。

pub mod api;
pub mod error;
pub mod jobs;
pub(crate) mod trace_context;
pub mod usecase;
pub mod worker;
