//! 配信の時刻 `T` にキャラクターが知っていること（台本生成の LLM に渡す文脈）を、
//! `worldline lint --json`（`states`）と `worldline snapshot --json`（`records` / `facts`）から組む。
//!
//! 入れるものを並べる（許可リスト）。配役の人物だけについて:
//! - 本人の記録の `name` / `short` / `role`
//! - `T` の本人の状態。`knows` は概念の名前か事実の本文に、`believes` は「対象の鍵は値」に、ほかの鍵は値の id を名前にする
//! - 本人が `who` にいる、`t` が `T` 以下の事実のうち最近のもの（本文・時刻・場所の名前）
//!
//! 入れないもの: ほかの人物の `role` と状態、事実の全体、`texts`、`diags`。
//! `secret` の概念は本人が知っていても外し、秘密の概念を効果・前提に持つ事実も外す（明かしてよいかの判定は段階 4）

use chrono::NaiveDateTime;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

/// 1 人の知っていること・信じていることの上限（多ければ新しい方を残す）
pub const MAX_KNOWS: usize = 50;
/// 出来事の上限
pub const MAX_EVENTS: usize = 20;
/// 文脈の JSON の文字数の上限（超えたら古い出来事から削る。それでも超えたら失敗）
pub const MAX_CONTEXT_CHARS: usize = 12_000;
/// 1 項目（役割・知っていること・出来事の本文）の文字数の上限
pub const MAX_ITEM_CHARS: usize = 300;

const TIME_FORMAT: &str = "%Y-%m-%dT%H:%M";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorldContext {
    /// 配信の時刻（世界の現地時刻）
    pub now: String,
    pub characters: Vec<CharacterContext>,
    /// キャラクターが居合わせた最近の出来事（古い順）
    pub recent_events: Vec<WorldEvent>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CharacterContext {
    /// 人物の id（= 配役の別名）
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub short: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// 知っていること（概念の名前・事実の本文）
    pub knows: Vec<String>,
    /// 信じていること（正しいとは限らない）
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub believes: Vec<String>,
    /// そのほかの状態（居場所・所属・関係など。値の id は名前にしてある）
    pub state: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WorldEvent {
    pub t: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    pub who: Vec<String>,
    pub body: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ContextError {
    #[error("配役の {0:?} は世界の人物ではありません（配役の別名は人物の id にしてください）")]
    NotAPerson(Vec<String>),
    #[error("{person} の {t} の状態が決まりません（時刻の無い状態の変化があります）")]
    AmbiguousState { person: String, t: String },
    #[error("worldline の出力を読めません: {0}")]
    Malformed(String),
    #[error("時計・世界線・跳躍のある世界（事実の {0}）にはまだ対応していません")]
    Unsupported(String),
    #[error("世界の文脈が {0} 文字を超えます（人物の説明や知っていることを短くしてください）")]
    TooLarge(usize),
}

fn time(s: &str) -> Option<NaiveDateTime> {
    // 秒が付いていても読む
    NaiveDateTime::parse_from_str(s.get(..16)?, TIME_FORMAT).ok()
}

/// 世界の記録の引き方（秘密の概念は名前を返さない）
struct Records<'a>(&'a Map<String, Value>);

impl Records<'_> {
    fn get(&self, id: &str) -> Option<&Value> {
        self.0.get(id)
    }

    fn is_secret(&self, id: &str) -> bool {
        self.get(id)
            .is_some_and(|r| r["kind"] == "notion" && r["secret"] == true)
    }

    /// 記録の名前。記録でなければ `None`、秘密の概念なら `Some(None)`
    fn name(&self, id: &str) -> Option<Option<String>> {
        let r = self.get(id)?;
        if self.is_secret(id) {
            return Some(None);
        }
        Some(Some(
            r["short"]
                .as_str()
                .or(r["name"].as_str())
                .unwrap_or(id)
                .to_string(),
        ))
    }

    /// 状態の値の id を名前にする。秘密の概念は消す（`None`）
    fn resolve(&self, v: &Value) -> Option<Value> {
        match v {
            Value::String(s) => match self.name(s) {
                Some(Some(name)) => Some(Value::String(name)),
                Some(None) => None,
                None => Some(v.clone()),
            },
            Value::Array(items) => Some(Value::Array(
                items.iter().filter_map(|i| self.resolve(i)).collect(),
            )),
            other => Some(other.clone()),
        }
    }
}

/// 人物の状態の列から、`t` の段を選ぶ
fn state_at<'a>(
    person: &str,
    entries: &'a [Value],
    t: NaiveDateTime,
) -> Result<&'a Value, ContextError> {
    let ambiguous = || ContextError::AmbiguousState {
        person: person.to_string(),
        t: t.format(TIME_FORMAT).to_string(),
    };
    // `at` が `t` より後の最初の段
    let end = entries
        .iter()
        .position(|e| e["at"].as_str().and_then(time).is_some_and(|at| at > t))
        .unwrap_or(entries.len());
    // `t` が最初の段（始まりの値。`at` は世界の最初の分）より前なら、始まりの値
    if end == 0 {
        return entries.first().map(|e| &e["state"]).ok_or_else(ambiguous);
    }
    let last_timed = entries[..end]
        .iter()
        .rposition(|e| e["at"].as_str().and_then(time).is_some())
        .ok_or_else(ambiguous)?;
    if entries[last_timed + 1..end]
        .iter()
        .any(|e| e.get("at").is_none())
    {
        return Err(ambiguous());
    }
    Ok(&entries[last_timed]["state"])
}

/// 信念（`{"target","path","is","t"?}` の JSON の文字列）を「対象の鍵は値」にする。秘密の概念にかかわるものは `None`
fn belief(records: &Records, raw: &Value) -> Option<String> {
    let prop: Value = match raw {
        Value::String(s) => serde_json::from_str(s).ok()?,
        other => other.clone(),
    };
    let target = prop["target"].as_str()?;
    if records.is_secret(target) {
        return None;
    }
    let target = records
        .name(target)
        .flatten()
        .unwrap_or_else(|| target.to_string());
    let value = records.resolve(&prop["is"])?;
    let value = match value {
        Value::String(s) => s,
        other => other.to_string(),
    };
    let path = prop["path"].as_str().unwrap_or_default();
    Some(match prop["t"].as_str() {
        Some(t) => format!("{target} の {path} は {value}（{t} の時点）"),
        None => format!("{target} の {path} は {value}"),
    })
}

/// 事実が秘密の概念にかかわるか（効果・前提の値か対象に秘密の概念がある）
fn touches_secret(records: &Records, fact: &Value) -> bool {
    // 鍵の名前に頼らず、効果・前提の中の文字列をみな秘密の id と比べる
    fn mentions(records: &Records, v: &Value) -> bool {
        match v {
            Value::String(s) => records.is_secret(s),
            Value::Array(items) => items.iter().any(|i| mentions(records, i)),
            Value::Object(map) => map.values().any(|i| mentions(records, i)),
            _ => false,
        }
    }
    ["effects", "requires", "end_effects"]
        .iter()
        .any(|k| mentions(records, &fact[*k]))
}

/// 時計・世界線・跳躍のある世界は、事実の時刻 `t` を配信の時刻と比べてよいか決めていないので、まだ扱わない
const UNSUPPORTED_FACT_KEYS: [&str; 4] = ["clock", "worldline", "branch", "jump"];

/// 後ろの `n` 件だけを残す
fn keep_last<T>(items: &mut Vec<T>, n: usize) {
    let skip = items.len().saturating_sub(n);
    items.drain(..skip);
}

/// 文の長さを切る（1 項目が文脈を占めないように）
fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max).collect();
    out.push('…');
    out
}

/// 配役の人物 `people`（配役の別名 = 人物の id）について、時刻 `t`（世界の現地時刻）の文脈を組む
pub fn build_context(
    lint: &Value,
    snapshot: &Value,
    people: &[String],
    t: NaiveDateTime,
) -> Result<WorldContext, ContextError> {
    let records = snapshot["records"]
        .as_object()
        .ok_or_else(|| ContextError::Malformed("snapshot has no records".into()))?;
    let records = Records(records);
    let missing: Vec<String> = people
        .iter()
        .filter(|p| records.get(p).map(|r| &r["kind"]) != Some(&Value::from("person")))
        .cloned()
        .collect();
    if !missing.is_empty() {
        return Err(ContextError::NotAPerson(missing));
    }
    let facts = snapshot["facts"].as_array().cloned().unwrap_or_default();
    if let Some(key) = facts.iter().find_map(|f| {
        UNSUPPORTED_FACT_KEYS
            .into_iter()
            .find(|k| f.get(*k).is_some_and(|v| !v.is_null()))
    }) {
        return Err(ContextError::Unsupported(key.to_string()));
    }
    let fact_body = |id: &str| -> Option<String> {
        facts
            .iter()
            .find(|f| f["id"] == id)
            .filter(|f| !touches_secret(&records, f))
            .and_then(|f| f["body"].as_str().map(str::to_string))
    };

    let mut characters = vec![];
    for person in people {
        let record = records.get(person).expect("checked above");
        let entries = lint["states"][person.as_str()]
            .as_array()
            .cloned()
            .unwrap_or_default();
        let state = if entries.is_empty() {
            Value::Object(Map::new())
        } else {
            state_at(person, &entries, t)?.clone()
        };
        let mut knows = vec![];
        for id in state["knows"].as_array().into_iter().flatten() {
            let Some(id) = id.as_str() else { continue };
            let text = match records.name(id) {
                Some(Some(name)) => Some(name),
                Some(None) => None,
                None => fact_body(id),
            };
            if let Some(text) = text {
                knows.push(clip(&text, MAX_ITEM_CHARS));
            }
        }
        // 知った順に並んでいるので、多ければ新しい方を残す（古い方を残すと物語の序盤しか覚えていない人物になる）
        keep_last(&mut knows, MAX_KNOWS);
        let mut believes: Vec<String> = state["believes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|b| belief(&records, b).map(|b| clip(&b, MAX_ITEM_CHARS)))
            .collect();
        keep_last(&mut believes, MAX_KNOWS);
        let mut rest = Map::new();
        for (key, value) in state.as_object().into_iter().flatten() {
            if key == "knows" || key == "believes" || value.is_null() {
                continue;
            }
            if value.as_array().is_some_and(|a| a.is_empty()) {
                continue;
            }
            if let Some(v) = records.resolve(value) {
                rest.insert(key.clone(), v);
            }
        }
        characters.push(CharacterContext {
            id: person.clone(),
            name: record["name"].as_str().unwrap_or(person).to_string(),
            short: record["short"].as_str().map(str::to_string),
            role: record["role"].as_str().map(|r| clip(r, MAX_ITEM_CHARS)),
            knows,
            believes,
            state: rest,
        });
    }

    let cast: BTreeSet<&str> = people.iter().map(String::as_str).collect();
    let mut events: Vec<(NaiveDateTime, WorldEvent)> = facts
        .iter()
        .filter(|f| !touches_secret(&records, f))
        .filter_map(|f| {
            let at = f["t"].as_str().and_then(time)?;
            if at > t {
                return None;
            }
            let who: Vec<&str> = f["who"]
                .as_array()?
                .iter()
                .filter_map(|w| w.as_str())
                .collect();
            if !who.iter().any(|w| cast.contains(w)) {
                return None;
            }
            Some((
                at,
                WorldEvent {
                    t: at.format(TIME_FORMAT).to_string(),
                    place: f["place"].as_str().and_then(|p| records.name(p).flatten()),
                    who: who
                        .iter()
                        .filter_map(|w| records.name(w).flatten())
                        .collect(),
                    body: clip(f["body"].as_str().unwrap_or_default(), MAX_ITEM_CHARS),
                },
            ))
        })
        .collect();
    events.sort_by_key(|(at, _)| *at);
    let skip = events.len().saturating_sub(MAX_EVENTS);
    let mut context = WorldContext {
        now: t.format(TIME_FORMAT).to_string(),
        characters,
        recent_events: events.into_iter().skip(skip).map(|(_, e)| e).collect(),
    };
    while !context.recent_events.is_empty()
        && serde_json::to_string(&context)
            .map(|s| s.chars().count())
            .unwrap_or(0)
            > MAX_CONTEXT_CHARS
    {
        context.recent_events.remove(0);
    }
    if serde_json::to_string(&context)
        .map(|s| s.chars().count())
        .unwrap_or(0)
        > MAX_CONTEXT_CHARS
    {
        return Err(ContextError::TooLarge(MAX_CONTEXT_CHARS));
    }
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Value, Value) {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        let lint = std::fs::read_to_string(format!("{dir}/radio.lint.json")).unwrap();
        let snapshot = std::fs::read_to_string(format!("{dir}/radio.snapshot.json")).unwrap();
        (
            serde_json::from_str(&lint).unwrap(),
            serde_json::from_str(&snapshot).unwrap(),
        )
    }

    fn at(s: &str) -> NaiveDateTime {
        time(s).unwrap()
    }

    fn cast() -> Vec<String> {
        vec!["mio".to_string(), "ren".to_string()]
    }

    #[test]
    fn knows_what_was_learned_before_now() {
        let (lint, snap) = fixture();
        let c = build_context(&lint, &snap, &cast(), at("2026-12-12T21:00")).unwrap();
        assert_eq!(c.now, "2026-12-12T21:00");
        let mio = &c.characters[0];
        assert_eq!(mio.name, "早瀬 澪");
        assert_eq!(mio.short.as_deref(), Some("澪"));
        assert_eq!(
            mio.knows,
            vec!["澪は冬キャンプに行きたい", "来週のプレゼント企画の中身"]
        );
        // 第1回の 2 つの出来事。第2回（未来）は入らない
        assert_eq!(c.recent_events.len(), 2);
        assert_eq!(
            c.recent_events[1].body,
            "蓮が澪にプレゼント企画の中身を伝える"
        );
        assert_eq!(c.recent_events[1].place.as_deref(), Some("スタジオ"));

        // 第1回の前には、プレゼント企画を知らない
        let before = build_context(&lint, &snap, &cast(), at("2026-12-05T21:10")).unwrap();
        assert_eq!(before.characters[0].knows, vec!["澪は冬キャンプに行きたい"]);
        assert_eq!(before.recent_events.len(), 1);
    }

    #[test]
    fn leaves_out_secrets_the_future_and_other_people() {
        let (lint, snap) = fixture();
        let c = build_context(&lint, &snap, &cast(), at("2026-12-12T21:00")).unwrap();
        let text = serde_json::to_string(&c).unwrap();
        // 蓮は知っているが秘密の概念
        assert!(!text.contains("来春で終わる"), "{text}");
        // 未来の出来事
        assert!(!text.contains("新コーナーの名前を教える"), "{text}");
        // 配役でない人物の裏設定
        assert!(!text.contains("蓮の姉"), "{text}");
        assert!(!text.contains("ゲストの作家"), "{text}");
        // 蓮が知っている、秘密でない概念は入る
        assert!(c.characters[1]
            .knows
            .contains(&"再来週に決まる新コーナーの名前".to_string()));
    }

    #[test]
    fn cast_must_be_people_of_the_world() {
        let (lint, snap) = fixture();
        let err = build_context(
            &lint,
            &snap,
            &[
                "mio".to_string(),
                "ホスト".to_string(),
                "studio".to_string(),
            ],
            at("2026-12-12T21:00"),
        )
        .unwrap_err();
        assert_eq!(
            err,
            ContextError::NotAPerson(vec!["ホスト".to_string(), "studio".to_string()])
        );
    }

    #[test]
    fn untimed_changes_around_now_are_ambiguous() {
        let entries: Vec<Value> = serde_json::from_value(serde_json::json!([
            { "at": "2026-01-01T00:00", "state": { "knows": [] } },
            { "state": { "knows": ["a"] } },
            { "at": "2026-02-01T00:00", "state": { "knows": ["a", "b"] } }
        ]))
        .unwrap();
        // 時刻の無い段が 1 月と 2 月のあいだにある: 1 月 15 日には決まらない
        assert!(state_at("p", &entries, at("2026-01-15T00:00")).is_err());
        // 2 月より後なら 2 月の段
        assert_eq!(
            state_at("p", &entries, at("2026-03-01T00:00")).unwrap()["knows"],
            serde_json::json!(["a", "b"])
        );
    }

    #[test]
    fn before_the_first_change_is_the_starting_value() {
        let entries: Vec<Value> = serde_json::from_value(serde_json::json!([
            { "at": "2026-12-05T00:00", "state": { "knows": ["a"] } },
            { "at": "2026-12-06T00:00", "state": { "knows": ["a", "b"] } }
        ]))
        .unwrap();
        assert_eq!(
            state_at("p", &entries, at("2026-01-01T00:00")).unwrap()["knows"],
            serde_json::json!(["a"])
        );
    }

    #[test]
    fn many_known_items_keep_the_newest() {
        let (mut lint, mut snap) = fixture();
        let ids: Vec<String> = (0..MAX_KNOWS + 10).map(|i| format!("n-{i:03}")).collect();
        for id in &ids {
            snap["records"][id] = serde_json::json!({ "kind": "notion", "name": id });
        }
        lint["states"]["ren"][0]["state"]["knows"] = serde_json::json!(ids);
        let c = build_context(&lint, &snap, &cast(), at("2026-12-12T21:00")).unwrap();
        let knows = &c.characters[1].knows;
        assert_eq!(knows.len(), MAX_KNOWS);
        assert_eq!(knows.first().unwrap(), "n-010");
        assert_eq!(knows.last().unwrap(), &format!("n-{:03}", MAX_KNOWS + 9));
    }

    #[test]
    fn worlds_with_clocks_are_not_supported_yet() {
        let (lint, mut snap) = fixture();
        snap["facts"][0]["clock"] = Value::from("ardia");
        assert_eq!(
            build_context(&lint, &snap, &cast(), at("2026-12-12T21:00")).unwrap_err(),
            ContextError::Unsupported("clock".into())
        );
    }

    #[test]
    fn long_items_are_clipped_and_oversized_context_fails() {
        let (lint, mut snap) = fixture();
        snap["records"]["mio"]["role"] = Value::from("あ".repeat(1000));
        let c = build_context(&lint, &snap, &cast(), at("2026-12-12T21:00")).unwrap();
        assert_eq!(
            c.characters[0].role.as_ref().unwrap().chars().count(),
            MAX_ITEM_CHARS + 1
        );

        // 知っていることが多すぎて、出来事を削っても上限を超える
        let mut lint = lint;
        let ids: Vec<String> = (0..60).map(|i| format!("n-{i}")).collect();
        for id in &ids {
            snap["records"][id] = serde_json::json!({ "kind": "notion", "name": "い".repeat(400) });
        }
        lint["states"]["mio"][0]["state"]["knows"] = serde_json::json!(ids);
        lint["states"]["ren"][0]["state"]["knows"] = serde_json::json!(ids);
        lint["states"]["mio"] = serde_json::json!([lint["states"]["mio"][0]]);
        assert_eq!(
            build_context(&lint, &snap, &cast(), at("2026-12-12T21:00")).unwrap_err(),
            ContextError::TooLarge(MAX_CONTEXT_CHARS)
        );
    }

    #[test]
    fn facts_mentioning_a_secret_anywhere_in_effects_are_left_out() {
        let (lint, mut snap) = fixture();
        snap["facts"][0]["effects"] = serde_json::json!([{ "target": "mio", "path": "x", "value": { "nested": ["n-ending"] } }]);
        let c = build_context(&lint, &snap, &cast(), at("2026-12-12T21:00")).unwrap();
        assert!(c
            .recent_events
            .iter()
            .all(|e| e.body != "澪と蓮が第1回を配信する"));
    }

    #[test]
    fn beliefs_are_phrased_and_secret_ones_dropped() {
        let snap = serde_json::json!({ "records": {
            "bell": { "kind": "thing", "name": "鐘" },
            "s": { "kind": "notion", "name": "秘密", "secret": true }
        }});
        let r = Records(snap["records"].as_object().unwrap());
        let raw =
            Value::from(r#"{"is":false,"path":"cracked","t":"2026-04-19T16:00","target":"bell"}"#);
        assert_eq!(
            belief(&r, &raw).as_deref(),
            Some("鐘 の cracked は false（2026-04-19T16:00 の時点）")
        );
        assert!(belief(&r, &Value::from(r#"{"is":1,"path":"x","target":"s"}"#)).is_none());
    }
}
