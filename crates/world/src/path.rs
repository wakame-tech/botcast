//! 世界の中のファイルの相対パス

use serde::{Deserialize, Serialize};
use std::fmt;

/// パスの長さの上限（バイト）
pub const MAX_PATH_LEN: usize = 200;

/// 世界の中のファイルの相対パス。`chapters/<名前>.pug`（章）か `text/<名前>.md`（本文）だけを許す。
/// 入れ子は不可（worldline は `chapters/` の入れ子を読まないので、store と lint の見るファイルを揃える）。
/// 絶対パス・`..`・`.`・空の要素・バックスラッシュも不可（書き出し先の外に書かせない）
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct FilePath(String);

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("invalid world file path {path:?}: {reason}")]
pub struct InvalidPath {
    pub path: String,
    pub reason: &'static str,
}

impl FilePath {
    pub fn new(path: impl Into<String>) -> Result<Self, InvalidPath> {
        let path = path.into();
        let err = |reason| InvalidPath {
            path: path.clone(),
            reason,
        };
        if path.is_empty() {
            return Err(err("empty"));
        }
        if path.len() > MAX_PATH_LEN {
            return Err(err("too long"));
        }
        if path.contains('\\') {
            return Err(err("backslash"));
        }
        let parts: Vec<&str> = path.split('/').collect();
        if parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == "..")
        {
            return Err(err("empty, '.' or '..' component"));
        }
        let ext = match parts[0] {
            "chapters" => ".pug",
            "text" => ".md",
            _ => return Err(err("must be under chapters/ or text/")),
        };
        if parts.len() != 2 {
            return Err(err("must be directly under chapters/ or text/"));
        }
        let file = parts[1];
        if !file.ends_with(ext) || file.len() == ext.len() {
            return Err(err("chapters/ needs .pug, text/ needs .md"));
        }
        Ok(Self(path))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 章（`chapters/` の下の `.pug`）か
    pub fn is_chapter(&self) -> bool {
        self.0.starts_with("chapters/")
    }
}

impl fmt::Display for FilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for FilePath {
    type Error = InvalidPath;
    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::new(s)
    }
}

impl From<FilePath> for String {
    fn from(p: FilePath) -> Self {
        p.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_chapters_and_text() {
        assert!(FilePath::new("chapters/00-setting.pug").is_ok());
        assert!(FilePath::new("text/ep1.md").is_ok());
        assert!(FilePath::new("chapters/00.pug").unwrap().is_chapter());
        assert!(!FilePath::new("text/ep1.md").unwrap().is_chapter());
    }

    #[test]
    fn rejects_paths_outside_the_world() {
        for bad in [
            "",
            "/chapters/a.pug",
            "chapters/../a.pug",
            "chapters/./a.pug",
            "chapters//a.pug",
            "chapters\\a.pug",
            "chapters/a.md",
            "text/a.pug",
            "settings.json",
            "chapters/.pug",
            "chapters/sub/01.pug",
            "text/sub/a.md",
        ] {
            assert!(FilePath::new(bad).is_err(), "{bad} should be rejected");
        }
        let long = format!("chapters/{}.pug", "a".repeat(MAX_PATH_LEN));
        assert!(FilePath::new(long).is_err());
    }

    #[test]
    fn deserializes_with_validation() {
        let ok: FilePath = serde_json::from_str("\"text/a.md\"").unwrap();
        assert_eq!(ok.as_str(), "text/a.md");
        assert!(serde_json::from_str::<FilePath>("\"../a.md\"").is_err());
    }
}
