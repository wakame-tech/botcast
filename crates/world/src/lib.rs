//! worldline の世界（`chapters/*.pug` の章と `text/*.md` の本文）を、ファイルの集まりとして読み書きする抽象。
//! 置き場所の実装は別の crate（`world-fs`: git の作業ツリー、`world-cms`: botcast-cms）、
//! lint の実行は `worldline-runner`

#[cfg(any(test, feature = "testing"))]
pub mod memory;
pub mod path;
pub mod store;

pub use path::{FilePath, InvalidPath, MAX_PATH_LEN};
pub use store::{
    apply_changes, copy_world, Change, Revision, SaveError, WorldFile, WorldSnapshot, WorldStore,
};
