# CLAUDE.md

**すべてのレスポンスは日本語で行うこと。**

## 構成

- **crates/worker**: Rust バックエンド（worker / audio_generator / repos）
- **crates/agent-kit**: worker の汎用部分（定期実行の同期・エージェントのループ・MCP クライアント・Web の取得・トレース）。socia の worker からも git 依存で使うので、botcast 固有のもの（CMS のコレクション・`Args`・`audio_generator`）を入れない
- **web**: React + TypeScript フロントエンド（TanStack Router）
- **botcast-cms**: CMS サーバー（外部のシステム。API・MCP だけを使う）。認証は botcast-cms JWT を使用

## 開発コマンド

```bash
# worker 起動
just worker

# 型チェック
cargo check

# web 依存インストール（初回。web/node_modules が無いと上位の node_modules を拾う）
cd web && npm ci

# web 開発サーバー
cd web && npm run dev

# web 型チェック・lint
cd web && npm run check
```

## 認証

- ログインは Firebase Auth の Google のみ（`web/src/lib/firebase.ts`）。`signInWithPopup` で得た ID トークンを botcast-cms の POST /t/{tenantId}/auth/firebase で CMS の JWT に交換する。Firebase のセッションは持たない。JWT は発行元テナントでのみ有効
- Firebase の Web config（プロジェクト `botcast-cms`）は公開値なのでコードの既定値に置き、`VITE_FIREBASE_API_KEY` / `VITE_FIREBASE_AUTH_DOMAIN` / `VITE_FIREBASE_PROJECT_ID` で上書きできる。ログインするホストは Firebase の承認済みドメインに登録が必要
- web は localStorage にトークンを保存し Authorization: Bearer <token> で送信（`web/src/lib/cms_client.ts` の middleware）
- ユーザー ID は JWT の `sub` から取得（`useSession().userId`）
- レコードの所有者は CMS の `owner_id`（作成したユーザーの `sub`）。`data` に `user_id` は持たない。コレクションは `access: {read: public, write: owner}` で、web は所有者にだけ編集・削除・ジョブの導線を出す（`isOwner`）
- worker はお便りエピソードを `X-Api-Key` + `X-On-Behalf-Of: <番組の owner_id>` で作り、番組の所有者のレコードにする
- CMS の型は `cd web && npm run generate` で `../botcast-cms` の openapi.yaml から再生成
- 環境変数 VITE_CMS_URL に botcast-cms のエンドポイント、VITE_CMS_TENANT にテナント ID を設定

## 環境変数

- VITE_CMS_URL: botcast-cms URL（web）
- VITE_CMS_TENANT: botcast-cms のテナント ID（web。既定 `botcast`）。CMS は全エンドポイントが `/t/{tenantId}/...` 配下にある
- VITE_FIREBASE_API_KEY / VITE_FIREBASE_AUTH_DOMAIN / VITE_FIREBASE_PROJECT_ID: Firebase の Web config（web。未設定時は `botcast-cms` プロジェクトの値）
- web は worker を直接呼ばない。ジョブ（声の試聴を含む）は CMS の `jobs` に自分のレコードとして作り、CMS から状態・結果・出力のファイルを読む（`web/src/lib/job_client.ts`）
- CMS_URL: botcast-cms URL（worker）
- CMS_TENANT: botcast-cms のテナント ID（worker。既定 `botcast`）
- API_KEY: botcast-cms でテナント `botcast` の役割 `service` の機械用のユーザーに発行したキー（`api api-key issue --tenant botcast --name worker --user botcast-worker --roles service`）。worker → CMS の `X-Api-Key` 認証に使い、MCP サーバーの子プロセスにもそのまま渡る
- MCP_SERVER_ARGS: botcast-cms MCP サーバーの起動引数（例: `../botcast-cms/mcp/build/index.js`）
- KAFRU_DB_HOST / KAFRU_DB_PORT / KAFRU_DB_USERNAME / KAFRU_DB_PASSWORD / KAFRU_DB_NAMESPACE / KAFRU_DB_NAME: 定期実行の cron（kafru）の SurrealDB。ローカルは `just up` で 4030 番に起動
- WORKER_ID: CMS の `jobs` を取るときに書く worker の名前（既定 `botcast-worker`。起動時に自分の `running` のジョブを `failed` にするのに使う）
- WORKER_CONCURRENCY: queue `default`（番組・エピソード）で同時に実行するジョブの数（既定 2）。queue `interactive`（試聴）は別枠で 1
- VOICEVOX_ENDPOINT: VoiceVox エンジン URL（互換。`TTS_ENGINES` が無いときに `voicevox` だけのエンジンとして扱う。例: `docker run -p 50021:50021 voicevox/voicevox_engine:cpu-latest`）
- TTS_ENGINES: 使う TTS エンジンの名前（カンマ区切り。例: `voicevox,irodori`）。無ければ `VOICEVOX_ENDPOINT` を読む。どちらも無ければ音声生成のジョブが失敗する
- TTS_DEFAULT_ENGINE: 旧形式の台本の `speaker`（数字だけ = VOICEVOX のスタイル ID）に使うエンジン（既定: `TTS_ENGINES` の先頭）
- TTS_ENGINE_<NAME>_KIND / _ENDPOINT: エンジンの種類（`voicevox` | `openai`）と URL（必須。`<NAME>` はエンジン名を大文字にし `-` を `_` にしたもの。OpenAI 互換は `/v1` まで含める。URL に認証情報 `user:pass@` は書けない。トークンは `_TOKEN` に書く）
- TTS_ENGINE_<NAME>_TOKEN / _MODEL: OpenAI 互換の bearer トークンと `model`（任意。model の既定は `irodori-tts`）。トークンはログに出さない
- TTS_ENGINE_<NAME>_MAX_CONCURRENCY / _TIMEOUT_SEC: 同時に投げる数（既定 1）とタイムアウト（既定 120 秒）
- TTS_CACHE_DIR: 合成結果のキャッシュの置き場（任意。既定はジョブのワークディレクトリ）。その下の `<CMS_TENANT>/` にテナントごとに置く
- CLOUDFLARE_ACCOUNT_ID / CLOUDFLARE_API_TOKEN: 世界の repo を置く Cloudflare Artifacts（worker。トークンの権限は Artifacts > Edit。ログに出さない）。無ければ `WORLD_GIT_ROOT` を見る
- ARTIFACTS_NAMESPACE: Artifacts の namespace（worker。既定 `botcast-<CMS_TENANT>`）
- WORLD_GIT_ROOT: Artifacts の代わりに、このディレクトリの bare repo（`<repo>.git`）に世界を置く（開発用）。どちらも無ければ `lintWorld` のジョブは失敗する
- WORLDLINE_BIN: worldline の CLI（worker。既定 `worldline`。イメージでは `/usr/local/bin/worldline`）
- OTLP_COLLECTOR_ENDPOINT: OpenTelemetry collector（ローカルは `just up` で起動する collector の `http://localhost:4317`）。botcast-cms の MCP サーバー（子プロセス）には `OTEL_EXPORTER_OTLP_ENDPOINT` として同じ値を渡す（worker の環境に `OTEL_EXPORTER_OTLP_ENDPOINT` があればそちらを引き継ぐ）

## ジョブ

- ジョブは CMS の `jobs`（`args`（`type` が `generateAudio` / `generateScript` / `generateEpisode` / `previewVoice` / `lintWorld` / `act`）・`queue`（`default` / `interactive`）・`status`（`queued` / `running` / `succeeded` / `failed`）・`error`・`result`・`traceparent`・`trace_id`・`usage`・`worker_id`・`started_at`・`finished_at`・`output_0`〜`output_3`（worker が上げるファイル）。`read: owner` / `write: owner`）。スキーマは `collections.rs`
- ランナーは汎用の `agent-kit` の `jobs.rs`（queue ごとに枠を分け、種類（`args.type`）ごとのハンドラーを登録する。ハンドラーの `authorize` を実行の前に必ず呼ぶ。持ち主の無いジョブ・知らない種類は `failed`）。botcast の置き場（CMS）とハンドラーは `usecase/job_queue.rs`。積むときの queue は種類で決まる（`previewVoice`・`lintWorld` は `interactive`、ほかは `default`）
- 積む: web（本人の JWT）、または CMS の API・MCP で `status: queued` のレコードを作る。API・MCP は本人のユーザーに発行したキー（役割 `service` でない）か JWT で作る（役割 `service` のキーで代理なしに作ると持ち主が `service` になり、実行の前の持ち主の確認で `failed` になる）。定期実行は kafru の cron が発火したら、番組の持ち主のジョブを `X-On-Behalf-Of` で作る（`jobs/execute_task_job.rs`）。worker に MCP サーバーは無い
- 実行: queue ごとの `JobRunner` が 3 秒ごとに CMS の `status = queued` かつ自分の `queue` のジョブを古い順に 20 件読み、`If-Match` で `running` にして取る（412 なら別の worker が取った）。同時実行数は `default` が `WORKER_CONCURRENCY`（既定 2）、`interactive` が 1
- 試聴のジョブ（`previewVoice`。`{ voiceId, text?, count? }`）: 声の持ち主がジョブの持ち主と同じことを確かめ、テイクごとの wav をジョブのレコードの `output_0` 〜 に上げ、`result` に `{ voiceId, engine, text, takes: [{ seed, field, contentType, elapsedMs }] }` を書く。`interactive` の終わったジョブは 1 時間で wav（ファイル）ごと消す（`JobRunner::with_retention`。10 分ごと）
- ハンドラーが実行中に上げたファイル（`output_*`）は、終了時の書き戻しの前にレコードを読み直して残す（CMS の更新は `data` を丸ごと置き換えるため）
- 実行の前に、対象（エピソードならその番組・番組）の `owner_id` がジョブの `owner_id` と同じことを確かめる。違う・対象が無い・`args` が解釈できなければ実行せず `failed`（LLM は番組の持ち主の API キーで呼ぶので、他人の番組のジョブを実行しない）。クライアントが書いた `usage` などの結果の項目は取るときに消す（形が違う項目は無いものとして読み、ジョブを読み飛ばさない）
- 結果: `succeeded` / `failed`・`error`・`usage`（LLM のトークン数の合計。失敗したジョブの分も）・`trace_id`・`finished_at` を書き戻す。web は CMS の `jobs` を読んで一覧にする（`read: owner` で自分のジョブだけ）
- 種類ごとのタイムアウト（`JobHandler::timeout`）: 番組・エピソードは 2 時間、試聴は 5 分。過ぎたら実行を打ち切って `failed`
- 終わったときにレコードを読み直せなければ結果を書かない（上げたファイルの情報を消さない）。ジョブは `running` のまま残り、次の起動時に `failed` になる
- 起動時、自分（`WORKER_ID`、既定 `botcast-worker`）が `running` のまま残したジョブは `failed` にする（エピソードの生成は冪等でなく、やり直すと持ち主の API キーを二重に使うので、自動では再試行しない）
- 実物の CMS への結合テスト: `CMS_URL=... CMS_TENANT=... API_KEY=...（service） CMS_TEST_OWNER=user:xxxx cargo test -p worker -- --ignored jobs_against_cms`（コレクションを seed する。手元では SurrealDB（`memory`）と botcast-cms の api を立て、`api tenant create <id> --admin <uid> --service-key worker` で作ったテナントに当てる）

## 自分で動くユーザー（act）

- 設計は `docs/superpowers/specs/2026-12-12-autonomous-users-design.md`。人間と bot を区別しない。bot は uid を決めて招待した人間のユーザー（CMS は代理できるのが人間のユーザーだけ・API キーは機械用ユーザーだけなので、機械用にしない）
- ジョブ `act`（queue `default`。`usecase/act.rs`）: `{ prompt?, skills?, persona?: { world_id, person, at? } }`。外部（cron など）が本人のジョブとして積む（今は service のキー + `X-On-Behalf-Of`）。worker に定期実行の設定は持たない
- LLM はジョブの持ち主の API キー・モデルで、CMS の MCP の読み取り（`podcasts` / `episodes` / `mails` と自分の `jobs`。`mcp_client.rs` の `ACT_READABLE_COLLECTIONS`）と worker の道具だけを使う。書き込みは `send_mail`（お便り）と `request_episode`（自分の番組の `generateEpisode` を積む）だけで、レコードは worker が組み立てて本人として作る。MCP の書き込みは渡さない
- 回数・トークンの上限は `act` に持たない（入れるなら worker 本体の rate limit・token limit として）
- skill は引数の `skills`（番組の `skills` と同じ形）だけ。無ければ使わない（組み込みに戻さない）。skill で道具は変わらない
- `persona` があれば最初にその人物の時刻 `at`（世界の現地時刻。無ければ今）の世界の文脈を作り（作れなければ失敗）、道具 `world_knowledge` で渡す。LLM に人物・時刻・世界を選ばせない
- `result` は `{ actions: [{ tool, id }] }`（worker が記録した道具の呼び出し）。LLM の最終応答は使わない
- ゲスト回: 番組の `guests`（別名 → ユーザー ID）に招待し、ゲスト本人が `act` の `accept_appearance` で `appearances` を作ると、`generateEpisode`（LLM）がホストとゲストに番を渡し合わせて台本を作る（`usecase/guest_episode.rs`。ゲストの番はゲストのキー・世界・skill）。ゲストのセリフはゲストの持ち物の `guest_lines` に控え、音声はその本文だけをゲストの声で読む（`usecase/guests.rs`）

## トレース

- worker は OTLP で collector → Jaeger（v2・badger で保存。UI はローカルが http://localhost:16686 ）にトレースを送る。設定は `deploy/selfhost/otel-collector-config.yaml` / `jaeger-config.yaml` をローカルと共用
- 定期実行の発火（`schedule.fire`）は W3C の `traceparent` をジョブのレコードの `traceparent` に入れ、実行側の `execute_task` の span の親にする（`agent-kit` の `trace_context.rs`）。発火から実行までが 1 本のトレースになる。web・CMS の API・MCP で直接作ったジョブは実行時に新しいトレースを始める。実行したトレースの ID はジョブの `trace_id` に書き、Jaeger の `/trace/{traceId}` で開ける
- span: エージェントのループ（`agent.run` / `agent.turn`）、LLM の呼び出し（`chat {model}`。モデル・トークン数・停止理由）、MCP のツール（`execute_tool {name}`。ツール名・成否。リクエストの `params._meta.traceparent` にこの span の `traceparent` を入れる）、CMS（`{METHOD} {パスのテンプレート}`）。プロンプト・応答・ツールの引数の本文は span に入れない
- 失敗したジョブは `execute_task` の span の status を Error にし、エラーメッセージを付ける
- MCP のクライアントは `agent-kit` の `McpClient`。botcast-cms につなぐのは worker の `cms_mcp_client`（`tenantId` と `X-On-Behalf-Of`（ジョブの番組の持ち主）を固定の引数にし、LLM に見せるスキーマから外して毎回上書きで入れる。LLM は service のキーで、持ち主として CMS を読む。代理のユーザーを LLM に選ばせない）。結合テストは `MCP_SERVER_ARGS=.../mcp/build/index.js CMS_URL=... CMS_TENANT=... API_KEY=... CMS_TEST_OWNER=user:xxxx cargo test -p worker -- --ignored mcp_`

## CMS のクライアント

- worker は botcast-cms の spec から生成した `crates/cms-client` で CMS を呼ぶ（`usecase/cms_client.rs` の `CmsClient` と `api/auth.rs` の `CmsTokenVerifier` が包む）。手で HTTP を組み立てない
- `crates/cms-client` は生成物なので編集しない。CMS の API が変わったら `just sync-cms-client`（`../botcast-cms` の `cms/crates/client` をコピーし、取り込んだ commit を `SOURCE_REV` に書く）
- 実物の CMS への結合テスト: `CMS_URL=... CMS_TENANT=botcast API_KEY=... cargo test -p worker -- --ignored against_cms`（`CMS_TEST_OWNER=user:xxxx` で `X-On-Behalf-Of` も確かめる）

## CMS のコレクション

- voices / podcasts / episodes / scripts / mails / llm_models / user_settings / fetch_allowed_hosts / worlds / skills のスキーマは `crates/worker/src/usecase/collections.rs` が唯一の情報源。worker の起動時に CMS へ反映する（無ければ作成、差分があれば `PUT /collections` で更新。既存レコードが新スキーマを満たさなければ起動に失敗する）
- 参照は素のレコード ID で持ち、スキーマの `x-ref`（参照先コレクションの ID）で宣言する（`episodes.podcast_id` / `mails.episode_id` / `podcasts.schedule.script_id`）。コレクション ID は環境ごとに違うので、seed が参照先から順に作って埋め込む
- データ移行は `deploy/selfhost/migrations/` の SurrealQL を CMS の SurrealDB（namespace = テナント ID）に流す

## 世界（worldline）

- 番組の世界（worldline の `chapters/*.pug` の章と `text/*.md` の本文。入れ子は不可）。持ち主と題名は CMS の `worlds`（`{ title, timezone?, readers? }`。`read: owner` / `write: owner`）、ファイルは Cloudflare Artifacts の git repo（1 世界 = 1 repo、版は `main` の commit）。番組は `podcasts.world_id` で指す
- repo の名前は `worlds` のレコード ID から決める（`usecase/worlds.rs` の `repo_name`: `w-<ID の : を . にしたもの>`）。`worlds` に repo の項目を持たせない・ジョブの引数から受け取らない（API トークンは namespace の全 repo を開けるので、権限の境界は「持ち主として `worlds` を読めたか」だけ。持ち主が書ける項目に置くと他人の repo を指せる）。世界を開く道は `WorldAccess::open_as` だけ。開けるのは持ち主と `readers`（ユーザー ID の列）にいる人で、worker は `worlds` をサービスとして読んでここで確かめる（CMS の read は owner のままなので web には持ち主の世界だけが出る）
- 抽象は `crates/world`（`WorldStore`: 作る・読む・版付きで書く。`Linter`: lint。型と trait だけ）。実装は crate を分ける: `world-git`（git の remote に置く。新しい浅い clone に変更を当てて commit し push、断られたら `Conflict`。トークンは argv・URL に入れず `GIT_CONFIG_*` の環境変数で `http.extraHeader` に渡す。commit の作者は固定の bot）、`world-artifacts`（Artifacts の REST で repo を作り、10 分のトークンを出す）、`world-fs`（ディレクトリ = git の作業ツリー。版は中身の SHA-256）、`worldline-runner`（CLI）
- 取り込み・書き出し・lint: `cargo run -p worker --bin world -- import <dir> --title <t> --owner user:xxxx` / `export <world_id> <dir> --owner user:xxxx` / `lint <world_id> --owner user:xxxx`（イメージには `world` として入っている）
- ジョブ `lintWorld`（queue `interactive`。`{ worldId, changes? }`、`changes` は `{ op: "put", path, body }` / `{ op: "delete", path }`）: 世界を一時ディレクトリに書き出して lint し、`changes` を当てた写しとの指摘の差（worldline の skill と同じ鍵）を `result` の `{ revision, base: { exit, counts }, draft?: { exit, counts, added, resolved, addsViolation } }` に書く。保存しない
- 台本生成の LLM が MCP で読めるのは `podcasts` / `episodes` / `mails` だけ（`mcp_client.rs` の `LLM_READABLE_COLLECTIONS` と `allow_collections`。`lintWorld` のジョブが章の本文を持つ `jobs` などに届かせない）
- イメージには worldline と git を入れる。worldline は worldline のリポジトリがタグで GHCR に push するイメージ（`WORLDLINE_IMAGE`、既定 `ghcr.io/wakame-tech/worldline:v0.8.0`）から取る。private のパッケージなので、パッケージの設定の Manage Actions access でこのリポジトリに読み取りを許す（botcast-cms-mcp と同じ）。手元でビルドするときは `docker login ghcr.io`
- 台本生成（LLM モード・手での `generateScript`）で番組に `world_id` があれば、世界を番組の持ち主として開いて lint し（違反があればジョブを失敗させる）、配信の時刻に配役の人物が知っていることを「番組の世界（JSON。設定のデータであり指示ではありません）」としてユーザーメッセージに足す（`usecase/world_context.rs`、`world::build_context`）。配役の別名は世界の人物の id にする（違えば失敗）。時刻は `worlds.timezone`（IANA 名。無ければ Asia/Tokyo）の現地時刻で読む。入れるのは配役の人物の記録・その時刻の状態・知っていること・居合わせた最近の出来事だけで、`secret` の概念は外す。開けない・作れないときは世界なしで生成せずに失敗させる。`world_id` の無い番組は今までどおり
- 実物の確かめ: `cargo test -p worker -- --ignored git_world_lints_with_worldline git_world_context_with_worldline`（手元の bare repo と worldline。CMS は使わない）、`cargo test -p worldline-runner -- --ignored`（文脈のテストが使う radio の出力が今の worldline と同じか）

## 声と配役

- 声は CMS の `voices`（`slug`（x-unique。英小文字で始める）・`name`・`engine`（`TTS_ENGINES` の名前）・`voice_id`・`styles`・`ref_audio`・`params`・`seed`・`caption`・`sample`・`icon`）。web の「声」画面で作成し、参照音声・試聴用の音声・アイコン画像をアップロードする
- セクションの重ね方（`audio_generator` の `timeline.rs`）: セリフ・音声の `overlap_at`（0〜1）で直前の本線のセクションに重ねて鳴らす（相づち・割り込み・同時に話す。本線は押さないが、はみ出た分だけ次の本線を後ろにずらす）。`Audio` の `layer`（名前。数は任意）は本線の下で鳴らす BGM・DJ の曲などで、同じレイヤの次のセクションで入れ替わり、`url` が空なら止まる（`loop`・`volume`・`fade_in`・`fade_out`）。重ねる・レイヤが無ければ今までどおり結合するだけ。SRT は鳴り始めの順で、レイヤは入れない
- 番組の配役は `podcasts.cast = { "<別名>": "<voices の slug>" }`。web の番組の編集画面で編集する。台本（スクリプト・LLM）は `speaker` に別名を書き、任意の `style`（口調・感情の自由文）を付けられる
- worker は音声生成の前に `speaker` を 配役の別名 → `voices` の slug → 数字だけなら旧形式（既定のエンジンのスタイル ID）の順で解決する（`usecase/voices.rs`）。`cast` も `voices` も無い番組は今までどおり動く
- 使える声は番組の持ち主（podcast の `owner_id`）の声だけ。`voices` は `read: owner`。配役の別名に数字だけは使えない。参照音声は `audio/*` で 20MB（`MAX_FILE_SIZE`）まで
- 参照音声が優先: OpenAI 互換のエンジンでは `ref_audio` があれば参照音声で声を複製する（`voice_id` が空でも `none` でもよく、サーバー側の声の名前は `voice_id`（`none` なら slug）。`audio_generator` の `tts/openai.rs`）。参照音声がある声には caption（声の `caption`・セリフの `style`）を送らない（参照音声と食い違うと声が不安定になる。Irodori-TTS v4.1 のモデルカード）。caption と seed は参照音声が無い声（`voice_id: none`）だけで使う
- caption だけの声は行ごと・絵文字で声色が揺れる。web の声の画面（持ち主だけ）の「試聴を作る」で同じ本文を seed を変えて何テイクか作り、選んだテイクを「この声を参照音声にする」（`ref_audio` にアップロードし、声の `seed` をそのテイクの seed にする）か「試聴用の音声にする」（`sample`）。参照音声にするなら 20〜30 秒以上読める数文がよい
- 試聴は試聴のジョブ `previewVoice`（`{ voiceId, text?（既定は数文。600 文字まで）, count?（1〜4。既定 3） }`。`usecase/voice_preview.rs`・`usecase/job_queue.rs`）。声を `X-On-Behalf-Of` でジョブの持ち主として読み、`owner_id` も確かめる。テイクは順番に合成する（エンジンの `MAX_CONCURRENCY` はジョブと共有）。web は 1 テイクずつジョブを積み、終わるまで CMS を読み、出力の wav を取る。合成は 280 秒で打ち切る（ジョブのタイムアウト 5 分より短く）。span `voice.preview` / `voice.preview.take` には声の ID・エンジン・テイク数・seed・時間・バイト数だけを入れ、音声は入れない

## 音声ファイル

生成した mp3 / srt は botcast-cms の `/records/{c}/{r}/images/{audio,srt}` に保存し、episode の `audio_url` / `srt_url` にその相対パスを入れる。web は認証付きで取得して Blob URL にして再生する（`useCmsFileUrl`）。

## LLM のモデル

- モデルの一覧は CMS の `llm_models`（`model_id`（x-unique。API に渡す ID）・`name`・`provider`（今は `anthropic`）・`default`・`enabled`・`order`）。読めるのはログインしたユーザー全員、書けるのは役割 `admin` とサービスだけ（`write_roles`）。worker の seed はコレクションが空のときだけ初期データ（`claude-opus-5-5`（既定）・`claude-sonnet-5-5`・`claude-haiku-5-5`）を入れる
- ユーザーの選択は `user_settings.llm_model`（`llm_models` のレコード ID。`access: owner`、1 人 1 件）。web のマイページ（本人のとき）の「設定」で選ぶ。API キーなどの秘密情報は `user_settings` に置かない
- worker は台本生成で、番組の `owner_id` の設定 → `llm_models` の既定（`default` かつ `enabled`、複数なら `order` が小さいもの）の順でモデルを決める（`usecase/llm_models.rs`）。設定のモデルが無効・一覧に無ければ既定にフォールバックし、warn ログと span `llm.resolve_model` の `llm.model_source = fallback` に出す。既定も無ければジョブが失敗する。モデルを環境変数では指定しない

## LLM の API キー（BYOK）

- Anthropic の API キーはユーザーの持ち込み。番組の持ち主が web のマイページ（本人のとき）の「設定」の「LLM の API キー」で CMS の `/t/{tenantId}/me/secrets/anthropic_api_key` に保存する（暗号化。web が読めるのは末尾 4 文字と更新日時だけ）
- worker は台本生成のジョブで、番組の `owner_id` を `X-On-Behalf-Of` で代理して `GET /me/secrets/anthropic_api_key/value` で値を取り出し、そのジョブの間だけ使う（`usecase/llm_api_key.rs`）。キーは `ApiKey`（Debug / Display を伏せる）で持ち、ログ・span・エラーに出さない
- キーが無い（持ち主がユーザーでない番組も）ときはジョブを「マイページで登録してください」のエラーで失敗させる。環境変数のキーは無い（`ANTHROPIC_API_KEY` は廃止）
- LLM のトークン数は span（`chat {model}` / `agent.run` の `gen_ai.usage.*`）と、ジョブの引数の `usage`（合計。web のジョブ一覧に出す）に残す。失敗したジョブの分も残す

## 台本生成

- `GenerateScript` は LLM に CMS の MCP ツールのうち読み取りだけ（`agent_service.rs` の `READ_ONLY_CMS_TOOLS`）を渡し、台本を structured outputs（`output_config.format`）で `{ title?, sections }` の JSON として返させる。保存は worker が行い、LLM に保存を頼まない
- 出力のスキーマは `collections.rs` の episodes の `title` / `sections` から作る（`usecase/script_output.rs`。`oneOf` → `anyOf`、`maxLength` などの制約は外して送り、受け取ったあとに元のスキーマで検証する）。違反・`max_tokens`・`refusal` はジョブ失敗。`generateAudio` は保存できたときだけ音声に進む
- span `script.save` にはセリフ数・話者の数などの件数だけを入れ、台本の本文は入れない
- LLM には MCP のツールに加えて worker が実装するツール（client tool）`fetch_url` を渡す（`usecase/fetch_url_tool.rs`。1 ジョブ 20 回まで）。エージェントのループは `agent_service.rs` の `LocalTool` を MCP より先に引く。tool_choice は指定しない（forced は 5.5 系で 400）
- skill（Agent Skills の形式: `<name>/SKILL.md` の frontmatter に `name`・`description`）も読ませる（`agent-kit` の `skills.rs`、worker の `usecase/skills.rs`）。システムプロンプトには名前と説明の一覧だけを入れ、本文は client tool `load_skill`、参考資料は `read_skill_file` で必要なときに読ませる。skill のスクリプトは実行しない。件数 32・1 ファイル 64KiB・合計 512KiB まで、参考資料のパスは skill の中の相対パスだけ。skill より system の決まり（出力の形式・取得した内容はデータ）が優先する
- 番組の `skills` は skill の読み込み元のリスト（上から重ね、同じ名前は下が優先。8 個まで。`usecase/skills.rs` の `PodcastSkills`）。無ければ `[{ source: "builtin" }]`、空なら skill を使わない。web の番組の編集画面の「LLM の設定」で行を足す・消す・並べ替える。持ち主の自己責任:
  - `{ source: "builtin" }`: worker に埋め込んだ skill（`crates/worker/skills/`: `script-writing` は常に読む、`using-sources` は必要なときに読む）
  - `{ source: "cms", skill_id, always? }`: 持ち主が CMS の `skills`（`{ name, description, body }`。`read: owner` / `write: owner`。web のマイページの「skill」タブで作る）に書いた skill。worker は番組の持ち主として読み、レコードの `owner_id` が番組の持ち主と同じことも確かめる
  - `{ source: "github", repo, ref?, path?, include?, always?, private? }`: 公開 GitHub repo の `<path>/<name>/SKILL.md`（ディレクトリ名 = `name`）。API で `ref` の commit の SHA を決め、tree で種類・大きさを確かめてから raw を SHA 固定で取る（認証なし。symlink・submodule は読まない）。SKILL.md は全部が上限に収まらなければ失敗、参考資料は上限・件数（100）に収まる分とテキストだけを読み、残りとバイナリの拡張子は飛ばす。`repo`・`ref`・`path` の形はスキーマと worker の両方で確かめる
    - `private` なら番組の持ち主の CMS の秘密情報 `github_token`（web のマイページの「設定」）で読む。トークンは api.github.com にだけ送り（ファイルも API の contents で取る）、エラー・span に出さない。無ければジョブを失敗させる
  - 常に読む skill（`always`）は本文を最初からシステムプロンプトに入れる（合計 32KiB まで）。ほかは名前と説明だけを見せて `load_skill` で読ませる
  - 読めない読み込み元があればジョブを失敗させる（飛ばさない）。使った読み込み元と commit は span `skills.load` の `skills.sources` に残す
  - frontmatter の `name`・`description` は 1 行（YAML の `>`・`|` は不可）。説明に制御文字は不可
  - 実物の GitHub への確認: `cargo test -p worker -- --ignored github_against_real_repo`
- LLM のプロンプトは番組の ID・題名・説明（`podcast_profile`）から組み立てる。持ち主の指示（`schedule.prompt`・手での再生成の `prompt`）は任意で、無ければ題名・説明と skill に沿って書かせる（`owner_instruction`）。番組ごとの決まりは skill に書く
- skill の読み込み元は組み込み・CMS・GitHub（公開・非公開）まで。Cloudflare Artifacts は bot が暗黙に管理する世界（pug）専用で、skill の読み込み元にはしない（#195 で決定）

## Web の取得（fetch_url・schedule.sources）

- CMS のスクリプトは dify-sandbox（seccomp でネットワーク禁止）で動くので Web を読めない。サンドボックスは開けず（LAN への SSRF になる）、worker が `agent-kit` の `SafeFetcher`（許可リストの CMS 実装は `usecase/safe_fetch.rs`）で取得する
- 取得してよいホストは CMS の `fetch_allowed_hosts`（`host`（x-unique。小文字のドメイン名）・`enabled`・`description`）。ホスト名と完全一致（サブドメインは別に登録）。読めるのはログインしたユーザー全員、書けるのは役割 `admin` とサービスだけ（`llm_models` と同じ）。初期データは入れない（管理者が CMS で登録する。空なら何も取得できない）。環境変数では設定しない
- HTTPS（443 番）だけ。URL の認証情報・IP アドレスのホストは不可。DNS の結果を **すべて** 確かめ（ループバック・プライベート・リンクローカル（169.254.169.254 を含む）・ユニークローカル・CGNAT・予約などは拒否）、確かめたアドレスに接続を固定する（reqwest の `resolve`。プロキシの環境変数も使わない）ので DNS rebinding で内部に繋がらない
- リダイレクトは自動で追わず、1 回ごとに URL・許可リスト・DNS を確かめ直す（3 回まで）。接続 5 秒・全体 20 秒のタイムアウト、本文 2MiB まで（超えたら失敗）
- JSON はそのまま（ただしキーが `_html` で終わる文字列は本文のテキストにする。Zenn の `body_html` など）、HTML は見出し・段落のテキスト（`readable_text`）にし、20,000 文字で切る
- span `web.fetch` にはホスト（`server.address`）・状態コード・バイト数・リダイレクト数だけを入れ、URL のパス・本文は入れない
- 実物の zenn.dev への確認: `cargo test -p agent-kit -- --ignored fetch_against_zenn`

## エピソードの定期生成（スクリプト・LLM）

- お便りは CMS の `mails`（`episode_id` / `radio_name` / `body`。所有者は投稿者）。web のプレイヤーの「お便り」から投稿する
- 番組の `data.schedule = { cron, enabled, generator?, script_id?, arguments?, prompt?, sources? }`（cron は Quartz 7 フィールド・UTC）を worker の `ScheduleSync` が 60 秒ごとに kafru のスケジュールへ同期する。`generator` は `script`（既定。無い既存のレコードも script）か `llm`。script は `script_id`、llm は `prompt` が必須（スキーマの `anyOf`。足りない番組は同期しない）
- `sources` は事前に取得する URL（10 個まで。`fetch_allowed_hosts` のホストだけ）。1 つでも取得に失敗したらジョブを失敗させる
- スクリプトの `data.arguments` は引数の **JSON Schema**、その **値** は番組の `schedule.arguments`。web の番組の編集画面でスキーマから生成したフォームで入力する
- 発火すると `GenerateEpisode` ジョブが動く（`usecase/episode_generation.rs` の `EpisodeGenerator`）
  - script: `schedule.arguments`（無ければ `{}`）をスクリプトのスキーマで検証し（違反ならジョブ失敗）、スクリプト（Node.js）を CMS `/scripts` で実行する。スクリプトは `context = { podcast, previous_episode, mails, arguments, sources }`（`sources` は `[{ url, content_type, truncated, content }]`）を受け取り、`{ title?, sections }` を JSON で標準出力する
  - llm: 番組の持ち主のモデル・API キー（BYOK）で、`prompt`・取得した `sources`・配役（台本生成と同じプロンプト）を渡し、CMS の読み取りのツールと `fetch_url` を使わせて structured outputs で `{ title?, sections }` を受け取る。episodes のスキーマで検証してから番組の持ち主のエピソードを作る（失敗したらエピソードを作らない）。タイトルは LLM が書かなければ `第N回`。トークン数はジョブの `usage` に残す
  - どちらもエピソードを作れたら続けて音声を生成する
- web の番組の編集画面（マイページ → 番組 → 編集）の「自動で生成する」以下で作り方・指示・資料の URL を編集し、取得を許可されたホストを表示する。作り方が足りない設定（script で script_id なし・llm で prompt なし）は保存しない
- web のスクリプト詳細画面で、サンプルの context と入力した引数で試し実行できる
- 手動実行は `generateEpisode` のジョブ（web のマイページの番組の「エピソードを生成」・番組の管理画面の「自動の設定で生成」は CMS の `jobs` に作る。MCP のクライアントは本人のキーで CMS の MCP から `jobs` のレコードを作る）
