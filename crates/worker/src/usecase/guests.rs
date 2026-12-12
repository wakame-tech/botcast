//! ゲスト回: ゲストのセリフはゲスト本人が書き、ゲストの声で読む（設計メモ「ゲスト回」）。
//!
//! - 招待: 番組の `guests`（台本の別名 → ユーザー ID）。`cast` には入れない
//! - 同意: ゲストの持ち物の `appearances`（`{ podcast_id, voice, persona?, skills? }`）
//! - 控え: ゲストの持ち物の `guest_lines`（`{ episode_id, speaker, lines }`）。音声はここにある本文だけをゲストの声で読む
//!
//! どれも worker が service として読み、持ち主（`owner_id`）を確かめてから使う。

use super::cms_client::{CmsClient, ListQuery};
use anyhow::Context as _;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::BTreeMap;

pub(crate) const APPEARANCES: &str = "appearances";
pub(crate) const GUEST_LINES: &str = "guest_lines";
/// 1 つの番組に呼べるゲストの数
pub(crate) const MAX_GUESTS: usize = 4;

/// 台本の別名 → ゲストのユーザー ID
pub(crate) type Guests = BTreeMap<String, String>;

/// 番組・エピソードのレコード全体から `guests` を取り出す（無ければ空）
pub(crate) fn guests_of(record: &Value) -> anyhow::Result<Guests> {
    match &record["data"]["guests"] {
        Value::Null => Ok(Guests::new()),
        guests => serde_json::from_value(guests.clone()).context("invalid guests"),
    }
}

/// ゲストの出演の同意（`appearances` のレコード）
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Appearance {
    pub id: String,
    /// ゲスト本人（レコードの持ち主）
    pub user: String,
    /// ゲストの声の slug（ゲストの持ち物）
    pub voice: String,
    /// 演じる世界の人物（`act` の `persona` と同じ形）
    pub persona: Option<Value>,
    /// skill の読み込み元（番組の `skills` と同じ形）
    pub skills: Option<Value>,
}

impl Appearance {
    fn from_record(record: &Value) -> Option<Self> {
        let data = &record["data"];
        Some(Self {
            id: record["id"].as_str()?.to_string(),
            user: record["owner_id"].as_str()?.to_string(),
            voice: data["voice"].as_str()?.to_string(),
            persona: Some(data["persona"].clone()).filter(|v| !v.is_null()),
            skills: Some(data["skills"].clone()).filter(|v| !v.is_null()),
        })
    }
}

/// ゲスト回で使う CMS の読み取り（service として読み、持ち主で絞る。本番は CMS、テストはフェイク）
#[async_trait]
pub(crate) trait GuestStore: Send + Sync {
    /// `user` が作った、番組 `podcast_id` への出演の同意（無ければ `None`）
    async fn appearance(&self, podcast_id: &str, user: &str) -> anyhow::Result<Option<Appearance>>;
    /// `user` が作った、エピソード `episode_id` の `speaker` のセリフの控え（無ければ `None`）
    async fn guest_lines(
        &self,
        episode_id: &str,
        speaker: &str,
        user: &str,
    ) -> anyhow::Result<Option<Vec<String>>>;
}

async fn list_owned(
    cms: &CmsClient,
    collection: &str,
    filter: String,
    user: &str,
) -> anyhow::Result<Vec<Value>> {
    let records = cms
        .list_records(
            collection,
            &ListQuery {
                filter: Some(filter),
                sort: Some("created_at".to_string()),
                order_desc: true,
                limit: Some(100),
            },
        )
        .await?;
    // 他人が作ったレコードは使わない（同意と控えは本人のものだけ）
    Ok(records
        .into_iter()
        .filter(|r| r["owner_id"].as_str() == Some(user))
        .collect())
}

#[async_trait]
impl GuestStore for CmsClient {
    async fn appearance(&self, podcast_id: &str, user: &str) -> anyhow::Result<Option<Appearance>> {
        let records = list_owned(
            self,
            APPEARANCES,
            format!("podcast_id:eq:{podcast_id}"),
            user,
        )
        .await?;
        Ok(records
            .iter()
            .filter(|r| r["data"]["podcast_id"].as_str() == Some(podcast_id))
            .find_map(Appearance::from_record))
    }

    async fn guest_lines(
        &self,
        episode_id: &str,
        speaker: &str,
        user: &str,
    ) -> anyhow::Result<Option<Vec<String>>> {
        let records = list_owned(
            self,
            GUEST_LINES,
            format!("episode_id:eq:{episode_id}"),
            user,
        )
        .await?;
        Ok(records
            .iter()
            .find(|r| {
                r["data"]["episode_id"].as_str() == Some(episode_id)
                    && r["data"]["speaker"].as_str() == Some(speaker)
            })
            .map(|r| {
                r["data"]["lines"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|l| l.as_str().map(str::to_string))
                    .collect()
            }))
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use std::sync::Mutex;

    /// (collection, record) を持つフェイク
    #[derive(Default)]
    pub(crate) struct FakeGuests {
        pub records: Mutex<Vec<(String, Value)>>,
    }

    impl FakeGuests {
        pub(crate) fn add(&self, collection: &str, owner: &str, data: Value) {
            let mut records = self.records.lock().unwrap();
            let id = format!("{collection}{}", records.len());
            records.push((
                collection.to_string(),
                serde_json::json!({ "id": id, "owner_id": owner, "data": data }),
            ));
        }

        fn owned(&self, collection: &str, user: &str) -> Vec<Value> {
            self.records
                .lock()
                .unwrap()
                .iter()
                .filter(|(c, r)| c == collection && r["owner_id"] == user)
                .map(|(_, r)| r.clone())
                .collect()
        }
    }

    #[async_trait]
    impl GuestStore for FakeGuests {
        async fn appearance(
            &self,
            podcast_id: &str,
            user: &str,
        ) -> anyhow::Result<Option<Appearance>> {
            Ok(self
                .owned(APPEARANCES, user)
                .iter()
                .filter(|r| r["data"]["podcast_id"] == podcast_id)
                .find_map(Appearance::from_record))
        }

        async fn guest_lines(
            &self,
            episode_id: &str,
            speaker: &str,
            user: &str,
        ) -> anyhow::Result<Option<Vec<String>>> {
            Ok(self
                .owned(GUEST_LINES, user)
                .iter()
                .find(|r| r["data"]["episode_id"] == episode_id && r["data"]["speaker"] == speaker)
                .map(|r| serde_json::from_value(r["data"]["lines"].clone()).unwrap()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::FakeGuests;
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn uses_only_records_the_guest_made() {
        let store = FakeGuests::default();
        // ホストが勝手に作った同意・控えは使わない
        store.add(
            APPEARANCES,
            "user:host",
            json!({ "podcast_id": "p", "voice": "v" }),
        );
        store.add(
            GUEST_LINES,
            "user:host",
            json!({ "episode_id": "e", "speaker": "rin", "lines": ["x"] }),
        );
        assert!(store.appearance("p", "user:rin").await.unwrap().is_none());
        assert!(store
            .guest_lines("e", "rin", "user:rin")
            .await
            .unwrap()
            .is_none());

        store.add(
            APPEARANCES,
            "user:rin",
            json!({ "podcast_id": "p", "voice": "bot-rf-rin", "persona": { "world_id": "w", "person": "rin" } }),
        );
        let a = store.appearance("p", "user:rin").await.unwrap().unwrap();
        assert_eq!(a.user, "user:rin");
        assert_eq!(a.voice, "bot-rf-rin");
        assert_eq!(a.persona.unwrap()["person"], "rin");
        assert!(a.skills.is_none());
    }

    #[test]
    fn reads_guests_map() {
        let g = guests_of(&json!({ "data": { "guests": { "rin": "user:rin" } } })).unwrap();
        assert_eq!(g.get("rin").map(String::as_str), Some("user:rin"));
        assert!(guests_of(&json!({ "data": {} })).unwrap().is_empty());
    }
}
