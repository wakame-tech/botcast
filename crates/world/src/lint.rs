//! `worldline lint --json` の結果と、2 つの結果の指摘の差

use async_trait::async_trait;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::Path;

/// `worldline lint` の終了コードの意味
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum LintExit {
    /// 0: 指摘なし
    Clean,
    /// 1: 違反がある
    Violations,
    /// 2: 未規定（か、頼られている穴）だけ
    Unspecified,
}

/// lint の結果（`json` は `worldline lint --json` の標準出力そのもの）
#[derive(Debug, Clone)]
pub struct LintReport {
    pub exit: LintExit,
    pub json: Value,
}

/// 重さごとの指摘の数
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LintCounts {
    pub error: usize,
    pub warn: usize,
    pub unknown: usize,
}

/// 2 つの結果の指摘の差
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LintDelta {
    /// 新しく出た指摘
    pub added: Vec<Value>,
    /// 消えた指摘
    pub resolved: Vec<Value>,
}

impl LintDelta {
    /// 違反（`unknown` 以外）を新しく足したか
    pub fn adds_violation(&self) -> bool {
        self.added.iter().any(|d| d["sev"] != "unknown")
    }
}

impl LintReport {
    pub fn counts(&self) -> LintCounts {
        let mut c = LintCounts::default();
        for d in diags(self) {
            match d["sev"].as_str() {
                Some("error") => c.error += 1,
                Some("warn") => c.warn += 1,
                Some("unknown") => c.unknown += 1,
                _ => {}
            }
        }
        c
    }
}

fn diags(report: &LintReport) -> impl Iterator<Item = &Value> {
    report.json["diags"].as_array().into_iter().flatten()
}

fn sorted(v: &Value) -> Value {
    let mut items: Vec<String> = v
        .as_array()
        .into_iter()
        .flatten()
        .map(|x| x.to_string())
        .collect();
    items.sort();
    Value::from(items)
}

/// 指摘を比べる鍵（worldline の skill の jq と同じ: `{rule, sev, msg, data, facts（並べ替え）, who（並べ替え）}`）。
/// 番号の事実 id は行を足すとずれるので、ずれた分は差に出る（skill と同じ扱い）。
/// `json!` のキーは BTreeMap で並ぶ（serde_json の `preserve_order` は使っていない）ので、同じ中身は同じ文字列になる
fn key(d: &Value) -> String {
    json!({
        "rule": d["rule"],
        "sev": d["sev"],
        "msg": d["msg"],
        "data": d["data"],
        "facts": sorted(&d["facts"]),
        "who": sorted(&d["who"]),
    })
    .to_string()
}

/// `base` から `head` で増えた・消えた指摘
pub fn delta(base: &LintReport, head: &LintReport) -> LintDelta {
    let b: BTreeSet<String> = diags(base).map(key).collect();
    let h: BTreeSet<String> = diags(head).map(key).collect();
    let pick = |report: &LintReport, others: &BTreeSet<String>| -> Vec<Value> {
        let mut seen = BTreeSet::new();
        diags(report)
            .filter(|d| {
                let k = key(d);
                !others.contains(&k) && seen.insert(k)
            })
            .cloned()
            .collect()
    };
    LintDelta {
        added: pick(head, &b),
        resolved: pick(base, &h),
    }
}

/// 書き出した世界のディレクトリを lint する（本番は `worldline-runner`）
#[async_trait]
pub trait Linter: Send + Sync {
    async fn lint(&self, dir: &Path) -> anyhow::Result<LintReport>;
}

/// 世界の記録と事実（`worldline snapshot --json`）を出す
#[async_trait::async_trait]
pub trait Snapshotter: Send + Sync {
    async fn snapshot(&self, dir: &std::path::Path) -> anyhow::Result<serde_json::Value>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(diags: Value) -> LintReport {
        LintReport {
            exit: LintExit::Clean,
            json: json!({ "diags": diags }),
        }
    }

    fn diag(rule: &str, sev: &str, facts: &[&str]) -> Value {
        json!({ "rule": rule, "sev": sev, "msg": "m", "data": {}, "facts": facts, "who": [], "branch": ["first"] })
    }

    #[test]
    fn counts_by_severity() {
        let r = report(json!([
            diag("names", "error", &["a"]),
            diag("order", "warn", &["b"]),
            diag("order", "unknown", &["c"]),
            diag("order", "unknown", &["d"]),
        ]));
        assert_eq!(
            r.counts(),
            LintCounts {
                error: 1,
                warn: 1,
                unknown: 2
            }
        );
    }

    #[test]
    fn delta_ignores_order_of_facts_and_extra_fields() {
        let base = report(json!([diag("names", "error", &["a", "b"])]));
        let mut same = diag("names", "error", &["b", "a"]);
        same["branch"] = json!(["other"]);
        let head = report(json!([same, diag("order", "unknown", &["c"])]));
        let d = delta(&base, &head);
        assert!(d.resolved.is_empty());
        assert_eq!(d.added.len(), 1);
        assert_eq!(d.added[0]["rule"], "order");
        assert!(!d.adds_violation());
    }

    #[test]
    fn delta_reports_new_violation_and_resolved() {
        let base = report(json!([diag("order", "warn", &["x"])]));
        let head = report(json!([diag("names", "error", &["y"])]));
        let d = delta(&base, &head);
        assert!(d.adds_violation());
        assert_eq!(d.resolved.len(), 1);
    }
}
