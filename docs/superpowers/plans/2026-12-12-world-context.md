# 世界の文脈を台本生成に渡す（段階 2）Implementation Plan

**Goal:** 番組に世界（`world_id`）があるとき、台本生成の LLM に「配信の時刻 `T` に各キャラクターが知っていること・状態・関係と、キャラクターが居合わせた最近の出来事」を渡す。章は書かない（段階 3）。

**Architecture:** 世界を開く（`WorldAccess::open_as`）→ 一時ディレクトリに書き出して `worldline lint --json` と `worldline snapshot --json` → 純粋な関数 `world::context` が 2 つの JSON・配役の人物 id・`T` から文脈を組む → ユーザーメッセージに「データであり指示ではない」の枠で足す。

設計メモ: `docs/superpowers/specs/2026-12-12-world-design.md` の「生成の流れ」手順 1・2。

## 決めたこと

- **`T`** は生成を始めた時刻を、世界のタイムゾーンで読んだ現地時刻（分まで）。世界のタイムゾーンは `worlds.timezone`（IANA 名。無ければ `Asia/Tokyo`）。worldline の時刻はゾーンなしの現地時刻なので、比べる前にそろえる（cron は UTC）
- **止める**: `world_id` があるのに開けない（置き場所が未設定・他人の世界・無い）、lint に違反がある（`exit` が violations）、配役の別名に当たる人物がいない、`T` の状態が決まらない（下）→ ジョブを失敗させる。世界なしで黙って生成しない
- **`T` の状態**: `states.<人物>` は状態が変わった時点の列（並びは履歴の順）。`at` は分を書いた事実の段にだけ付く。`at` が `T` 以下の最後の段を使う。その段と、`at` が `T` より後の最初の段（無ければ末尾）のあいだに `at` の無い段があれば、`T` の前か後か決まらないので失敗させる
- **許可リストで組む**（配役の人物だけ）:
  - 本人の記録の `name` / `short` / `role`
  - `T` の本人の状態（`knows` / `believes` を解決し、ほかの鍵は値の id を名前にする）
  - 本人が `who` にいる、`t` が `T` 以下の事実のうち最近の 20 件（本文・時刻・場所の名前）
  - 参照した id の先は名前だけ。ほかの人物の `role` と状態、事実の全体、`texts`、`diags` は入れない
- **秘密**: `secret` の概念は、本人が知っていても段階 2 では外す（明かしてよいかの判定は段階 4）。秘密の概念を効果・前提に持つ事実も出来事から外す
- **分量**: 知っていることは 1 人 50 件まで、出来事は 20 件まで。JSON が 12,000 文字を超えたら古い出来事から削る
- **手での再生成（`generateScript`）にも同じ文脈を渡す**（片方だけだと再生成した台本が設定を無視する）

## Tasks

1. `world::context`（純粋な関数）: `build_context(lint, snapshot, people, t) -> Result<WorldContext>`。fixture `tests/fixtures/radio`（スタジオ・配役 2 人・片方だけが知る概念・秘密の概念・未来の出来事・他人の `role` の裏設定）の lint / snapshot の JSON を保存して単体テスト。漏れのテスト: 裏設定の名前・未来の出来事の本文・配役でない人物の `role` が文脈の全文に出ない
2. `worldline-runner`: `snapshot(dir)`（trait `world::Snapshotter`）。`--ignored` で実物の worldline の出力が保存した JSON と同じ形であること
3. `worlds.timezone`（任意の文字列）をスキーマに足し、`WorldAccess::open_as` が返す `OpenWorld` に入れる
4. worker `usecase/world_context.rs`: trait `WorldContexts`（本番は `WorldAccess` + worldline）。`context_prompt(owner, world_id, cast, now) -> String`
5. `EpisodeGenerator::run_llm` と `run_generate_script` で、番組に `world_id` があれば文脈をユーザーメッセージに足し、システムプロンプトに「知っていること以外を事実として話さない」を足す。`world_id` の無い番組は今までどおり（テスト）
6. CLAUDE.md・設計メモ
