//! セクションを時刻に割り付ける: 順に話す本線、重ねるセクション（相づち・同時に話す）、名前付きのレイヤ（BGM・DJ の曲など。数は任意）。
//!
//! - 本線: 前のセクションの後に続ける
//! - 重ねる（`overlap_at`）: 直近の本線のセクションの `overlap_at` の位置（0〜1）から鳴らす。本線を押さないが、
//!   本線より後ろまで続けば、次の本線はその後から始める（間は無音）
//! - レイヤ: その位置（本線の今の時刻）から、同じレイヤの次のセクション・止める指定・終わりのどれか早いところまで、
//!   本線の下で鳴らす。繰り返さないなら音声の長さで終わる。本線は進めない

/// レイヤの鳴らし方
#[derive(Clone, Debug, PartialEq)]
pub struct LayerSpec {
    pub name: String,
    pub volume: f64,
    pub looped: bool,
    pub fade_in: f64,
    pub fade_out: f64,
}

/// セクションの並べ方
#[derive(Clone, Debug, PartialEq)]
pub enum Placement {
    Main,
    Overlay { at: f64 },
    Layer(LayerSpec),
    LayerStop { name: String },
}

/// 本線の 1 片
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MainPiece {
    /// (セクション, セクションの中の何番目の音声)
    Clip(usize, usize),
    /// 無音（秒）
    Silence(f64),
}

/// レイヤに鳴らす 1 片（時刻は秒）
#[derive(Clone, Debug, PartialEq)]
pub struct LayerClip {
    pub section: usize,
    pub start: f64,
    pub end: f64,
    pub spec: LayerSpec,
}

/// 割り付けの結果（時刻は秒）
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timeline {
    pub main: Vec<MainPiece>,
    /// (セクション, 何番目, 始まり)
    pub overlays: Vec<(usize, usize, f64)>,
    pub layers: Vec<LayerClip>,
    /// (セクション, 何番目, 始まり)。本線と重ねるセクション（レイヤは入らない）
    pub starts: Vec<(usize, usize, f64)>,
    pub total: f64,
}

/// `sections` は (並べ方, セクションの中の音声の長さ)。レイヤのセクションは音声 1 つ
pub fn layout(sections: &[(Placement, Vec<f64>)]) -> Timeline {
    let mut t = Timeline::default();
    let mut cursor = 0.0_f64;
    let mut last_main: Option<(f64, f64)> = None;
    // 鳴っているレイヤ: (名前, セクション, 始まり, 音声の長さ, 鳴らし方)。出てきた順
    let mut open: Vec<(usize, f64, f64, LayerSpec)> = vec![];

    fn close(t: &mut Timeline, layer: (usize, f64, f64, LayerSpec), at: f64) {
        let (section, start, len, spec) = layer;
        let end = if spec.looped { at } else { at.min(start + len) };
        if end > start {
            t.layers.push(LayerClip {
                section,
                start,
                end,
                spec,
            });
        }
    }

    for (s, (placement, durations)) in sections.iter().enumerate() {
        match placement {
            Placement::Main => {
                let start = cursor;
                for (i, d) in durations.iter().enumerate() {
                    t.main.push(MainPiece::Clip(s, i));
                    t.starts.push((s, i, cursor));
                    cursor += d;
                }
                last_main = Some((start, cursor));
            }
            Placement::Overlay { at } => {
                let (from, to) = last_main.unwrap_or((cursor, cursor));
                let mut at_time = from + at.clamp(0.0, 1.0) * (to - from);
                for (i, d) in durations.iter().enumerate() {
                    t.overlays.push((s, i, at_time));
                    t.starts.push((s, i, at_time));
                    at_time += d;
                }
                if at_time > cursor {
                    t.main.push(MainPiece::Silence(at_time - cursor));
                    cursor = at_time;
                }
            }
            Placement::Layer(spec) => {
                if let Some(k) = open.iter().position(|l| l.3.name == spec.name) {
                    let layer = open.remove(k);
                    close(&mut t, layer, cursor);
                }
                let len = durations.first().copied().unwrap_or(0.0);
                open.push((s, cursor, len, spec.clone()));
            }
            Placement::LayerStop { name } => {
                if let Some(k) = open.iter().position(|l| &l.3.name == name) {
                    let layer = open.remove(k);
                    close(&mut t, layer, cursor);
                }
            }
        }
    }
    for layer in open {
        close(&mut t, layer, cursor);
    }
    t.layers.sort_by(|a, b| a.start.total_cmp(&b.start));
    t.total = cursor;
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use Placement::*;

    fn layer(name: &str, looped: bool) -> Placement {
        Layer(LayerSpec {
            name: name.into(),
            volume: 1.0,
            looped,
            fade_in: 0.0,
            fade_out: 0.0,
        })
    }

    fn spans(t: &Timeline) -> Vec<(usize, f64, f64)> {
        t.layers
            .iter()
            .map(|l| (l.section, l.start, l.end))
            .collect()
    }

    #[test]
    fn plain_sections_are_sequential() {
        let t = layout(&[(Main, vec![1.0, 2.0]), (Main, vec![3.0])]);
        assert_eq!(
            t.main,
            [
                MainPiece::Clip(0, 0),
                MainPiece::Clip(0, 1),
                MainPiece::Clip(1, 0)
            ]
        );
        assert_eq!(t.starts, [(0, 0, 0.0), (0, 1, 1.0), (1, 0, 3.0)]);
        assert_eq!(t.total, 6.0);
        assert!(t.overlays.is_empty() && t.layers.is_empty());
    }

    #[test]
    fn overlays_sit_on_the_last_main_section() {
        // 4 秒の本線の半ばに 1 秒の相づち、同時に 5 秒の発話（本線より長いので後ろを押す）
        let t = layout(&[
            (Main, vec![4.0]),
            (Overlay { at: 0.5 }, vec![1.0]),
            (Overlay { at: 0.0 }, vec![5.0]),
            (Main, vec![1.0]),
        ]);
        assert_eq!(t.overlays, [(1, 0, 2.0), (2, 0, 0.0)]);
        assert_eq!(
            t.main,
            [
                MainPiece::Clip(0, 0),
                MainPiece::Silence(1.0),
                MainPiece::Clip(3, 0)
            ]
        );
        assert_eq!(t.starts.last(), Some(&(3, 0, 5.0)));
        assert_eq!(t.total, 6.0);
    }

    #[test]
    fn layers_are_independent_and_any_number() {
        let t = layout(&[
            (layer("bgm", true), vec![2.0]),
            (layer("deck-a", false), vec![10.0]),
            (Main, vec![3.0]),
            // deck-b を足す（deck-a はまだ鳴っている）
            (layer("deck-b", false), vec![1.0]),
            (Main, vec![2.0]),
            // bgm を入れ替え、deck-a を止める
            (layer("bgm", true), vec![2.0]),
            (
                LayerStop {
                    name: "deck-a".into(),
                },
                vec![],
            ),
            (Main, vec![1.0]),
        ]);
        assert_eq!(
            spans(&t),
            [
                // 繰り返す bgm は入れ替えまで
                (0, 0.0, 5.0),
                // deck-a は止める指定まで（10 秒より前）
                (1, 0.0, 5.0),
                // deck-b は繰り返さないので 1 秒で終わる
                (3, 3.0, 4.0),
                // 2 本目の bgm は終わりまで
                (5, 5.0, 6.0),
            ]
        );
        assert_eq!(t.total, 6.0);
        // レイヤは本線を進めない
        assert_eq!(t.main.len(), 3);
    }

    #[test]
    fn empty_layers_are_dropped() {
        let t = layout(&[(Main, vec![1.0]), (layer("bgm", true), vec![2.0])]);
        assert!(t.layers.is_empty());
    }
}
