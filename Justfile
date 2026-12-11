# botcast monorepo root Justfile

# Start all local services (SurrealDB + Dify sandbox + otel-collector + Jaeger)
up:
    docker compose -f compose-dev.yaml up -d

# Stop all local services
down:
    docker compose -f compose-dev.yaml down

# --- worker ---

# Run worker (default)
worker:
    cargo run -p worker

# Run API server
api:
    cargo run -p worker -- api

# Check worker
check-worker:
    cargo check -p worker

# --- fmt / lint / test (CI の rust.yml と同じ) ---

# 整形する。生成した cms-client は crates/cms-client/rustfmt.toml で外している
fmt:
    cargo fmt --all

# 整形・clippy を確かめる。clippy は生成した cms-client を外し、--no-deps で依存先 (cms-client) も見ない
lint:
    cargo fmt --all --check
    cargo clippy --workspace --exclude cms-client --no-deps --all-targets --all-features -- -D warnings

# テスト (外部のサービスが要るものは #[ignore])
test:
    cargo test --workspace --all-features

# --- botcast-cms ---

# botcast-cms の spec から生成したクライアント (cms/crates/client) を crates/cms-client に取り込み直す。
# botcast-cms は private なので git 依存にせず、生成物をコピーして持つ。取り込んだ commit は SOURCE_REV に残す
sync-cms-client cms="../botcast-cms":
    # rustfmt.toml (生成物を整形しない) は botcast の手管理なので、--delete で消さない
    rsync -a --delete --exclude rustfmt.toml {{cms}}/cms/crates/client/ crates/cms-client/
    git -C {{cms}} rev-parse HEAD > crates/cms-client/SOURCE_REV


# Test botcast-cms (Rust)
test-cms:
    cargo test --workspace --manifest-path botcast-cms/cms/Cargo.toml

# --- All ---

# Check both workspaces
check:
    just check-worker
    just check-cms
