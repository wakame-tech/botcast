//! ffmpeg による正規化・切り出し・結合と、正規化後の wav の長さ。

use anyhow::{bail, Context, Result};
use std::{
    fs::File,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::process::Command;
use tracing::instrument;
use wavers::Wav;

/// 各文・各音声をそろえる形式（44.1kHz・s16・2ch の wav）
pub const SAMPLE_RATE: u32 = 44100;
pub const CHANNELS: u16 = 2;

/// ffmpeg 1 回の実行のタイムアウト（超えたらプロセスを止めて失敗にする）
pub const FFMPEG_TIMEOUT: Duration = Duration::from_secs(120);

/// 正規化の出力の引数
fn normalized_wav_args(output: &Path) -> Vec<String> {
    [
        "-vn",
        "-map_metadata",
        "-1",
        "-fflags",
        "+bitexact",
        "-ar",
        &SAMPLE_RATE.to_string(),
        "-ac",
        &CHANNELS.to_string(),
        "-c:a",
        "pcm_s16le",
        "-f",
        "wav",
    ]
    .into_iter()
    .map(String::from)
    .chain([output.display().to_string()])
    .collect()
}

async fn run_ffmpeg(args: Vec<String>, what: &str) -> Result<()> {
    // タイムアウトやジョブの失敗で future が捨てられたら、ffmpeg のプロセスも止める
    let output = Command::new("ffmpeg")
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args(&args)
        .kill_on_drop(true)
        .output();
    let res = tokio::time::timeout(FFMPEG_TIMEOUT, output)
        .await
        .map_err(|_| anyhow::anyhow!("ffmpeg timed out after {FFMPEG_TIMEOUT:?} ({what})"))?
        .with_context(|| format!("failed to run ffmpeg ({what})"))?;
    if !res.status.success() {
        bail!(
            "ffmpeg failed ({what}): {}",
            String::from_utf8_lossy(&res.stderr)
        );
    }
    Ok(())
}

/// 任意の形式の音声を 44.1kHz・s16・2ch の wav にする。
pub async fn normalize(input: &Path, output: &Path) -> Result<()> {
    let mut args = vec!["-i".to_string(), input.display().to_string()];
    args.extend(normalized_wav_args(output));
    run_ffmpeg(args, "normalize").await
}

/// 音声を `from_sec` から `to_sec` まで（どちらも元の音声の位置。無ければ先頭・末尾）切り出し、
/// 正規化した wav にする。
pub async fn slice_and_normalize(
    input: &Path,
    output: &Path,
    from_sec: Option<f64>,
    to_sec: Option<f64>,
) -> Result<()> {
    let mut args = vec!["-i".to_string(), input.display().to_string()];
    // 出力のオプションの -ss / -to はどちらも入力の位置を指す
    if let Some(from_sec) = from_sec {
        args.extend(["-ss".to_string(), from_sec.to_string()]);
    }
    if let Some(to_sec) = to_sec {
        args.extend(["-to".to_string(), to_sec.to_string()]);
    }
    args.extend(normalized_wav_args(output));
    run_ffmpeg(args, "slice").await
}

/// 正規化後（s16）の wav の長さ。
pub fn wav_duration(path: &Path) -> Result<Duration> {
    let file = Box::new(File::open(path).with_context(|| format!("open {}", path.display()))?);
    let wav = Wav::<i16>::new(file).with_context(|| format!("read wav {}", path.display()))?;
    let data_size = wav.header().data().size as f64;
    let sample_rate = wav.sample_rate() as f64;
    let n_channels = wav.n_channels() as f64;
    let bytes_per_sample = (wav.header().fmt_chunk.bits_per_sample / 8) as f64;
    Ok(Duration::from_secs_f64(
        data_size / (sample_rate * n_channels * bytes_per_sample),
    ))
}

/// concat demuxer の一覧の 1 行（パスの `'` をエスケープする）
fn concat_line(path: &Path) -> String {
    format!(
        "file '{}'",
        path.display().to_string().replace('\'', r"'\''")
    )
}

/// 長さ `secs` の無音の wav（正規化済みの形）を作る。
pub async fn silence(output: &Path, secs: f64) -> Result<()> {
    let mut args: Vec<String> = [
        "-f",
        "lavfi",
        "-i",
        &format!("anullsrc=r={SAMPLE_RATE}:cl=stereo"),
        "-t",
        &format!("{secs:.3}"),
    ]
    .into_iter()
    .map(String::from)
    .collect();
    args.extend(normalized_wav_args(output));
    run_ffmpeg(args, "silence").await
}

/// 正規化済みの wav を順に結合し、`out_dir/episode.mp3` を作る。
#[instrument(skip(paths))]
pub async fn concat_audios(out_dir: &Path, paths: &[PathBuf]) -> Result<PathBuf> {
    let out = out_dir.join("episode.mp3");
    concat_to(out_dir, paths, &out, true).await?;
    Ok(out)
}

/// 正規化済みの wav を順に結合し、`output` に書く（`mp3` なら mp3、でなければ正規化済みの wav）。
pub async fn concat_to(out_dir: &Path, paths: &[PathBuf], output: &Path, mp3: bool) -> Result<()> {
    let inputs_path = out_dir.join("inputs.txt");
    let mut lines = vec![];
    for path in paths {
        lines.push(concat_line(&std::path::absolute(path)?));
    }
    tokio::fs::write(&inputs_path, lines.join("\n")).await?;

    let mut args: Vec<String> = ["-f", "concat", "-safe", "0", "-i"]
        .into_iter()
        .map(String::from)
        .chain([inputs_path.display().to_string()])
        .collect();
    if mp3 {
        args.extend(mp3_args(output));
    } else {
        args.extend(normalized_wav_args(output));
    }
    run_ffmpeg(args, "concat").await
}

fn mp3_args(output: &Path) -> Vec<String> {
    [
        "-vn",
        "-ar",
        &SAMPLE_RATE.to_string(),
        "-ac",
        &CHANNELS.to_string(),
        "-b:a",
        "192k",
    ]
    .into_iter()
    .map(String::from)
    .chain([output.display().to_string()])
    .collect()
}

/// 本線に重ねる音声
pub struct OverlayInput {
    pub path: PathBuf,
    /// 始まり（秒）
    pub start: f64,
}

/// 本線の下で鳴らすレイヤの 1 片
pub struct LayerInput {
    pub path: PathBuf,
    pub start: f64,
    pub end: f64,
    pub volume: f64,
    /// 繰り返す（入力を `-stream_loop -1` で読む）
    pub looped: bool,
    pub fade_in: f64,
    pub fade_out: f64,
}

/// `mix` の filter_complex（入力 0 が本線、続いて重ねる音声、BGM の順）
fn mix_filter(overlays: &[OverlayInput], layers: &[LayerInput]) -> String {
    let ms = |s: f64| (s * 1000.0).round().max(0.0) as u64;
    let mut parts = vec![];
    let mut labels = vec!["[0:a]".to_string()];
    for (k, o) in overlays.iter().enumerate() {
        let i = k + 1;
        parts.push(format!("[{i}:a]adelay=delays={}:all=1[o{k}]", ms(o.start)));
        labels.push(format!("[o{k}]"));
    }
    for (k, l) in layers.iter().enumerate() {
        let i = overlays.len() + k + 1;
        let dur = l.end - l.start;
        let mut chain = format!(
            "[{i}:a]atrim=0:{dur:.3},asetpts=PTS-STARTPTS,volume={:.3}",
            l.volume.clamp(0.0, 1.0)
        );
        // フェードは片の長さに収める
        let fade_in = l.fade_in.clamp(0.0, dur / 2.0);
        let fade_out = l.fade_out.clamp(0.0, dur / 2.0);
        if fade_in > 0.0 {
            chain.push_str(&format!(",afade=t=in:st=0:d={fade_in:.3}"));
        }
        if fade_out > 0.0 {
            chain.push_str(&format!(
                ",afade=t=out:st={:.3}:d={fade_out:.3}",
                dur - fade_out
            ));
        }
        chain.push_str(&format!(",adelay=delays={}:all=1[l{k}]", ms(l.start)));
        parts.push(chain);
        labels.push(format!("[l{k}]"));
    }
    // 本線の長さに合わせ、足し合わせて大きくなりすぎたところだけ抑える
    parts.push(format!(
        "{}amix=inputs={}:duration=first:dropout_transition=0:normalize=0,alimiter=limit=0.95[out]",
        labels.join(""),
        labels.len()
    ));
    parts.join(";")
}

/// 本線の wav に、重ねる音声とレイヤを混ぜて `out_dir/episode.mp3` を作る。
#[instrument(skip(overlays, layers))]
pub async fn mix(
    out_dir: &Path,
    main: &Path,
    overlays: &[OverlayInput],
    layers: &[LayerInput],
) -> Result<PathBuf> {
    let out = out_dir.join("episode.mp3");
    let mut args = vec!["-i".to_string(), main.display().to_string()];
    for o in overlays {
        args.extend(["-i".to_string(), o.path.display().to_string()]);
    }
    for l in layers {
        if l.looped {
            args.extend(["-stream_loop".to_string(), "-1".to_string()]);
        }
        args.extend(["-i".to_string(), l.path.display().to_string()]);
    }
    // 入力が多いとコマンドラインが長くなるので、filter はファイルで渡す
    let script = out_dir.join("mix_filter.txt");
    tokio::fs::write(&script, mix_filter(overlays, layers)).await?;
    args.extend([
        "-filter_complex_script".to_string(),
        script.display().to_string(),
        "-map".to_string(),
        "[out]".to_string(),
    ]);
    args.extend(mp3_args(&out));
    run_ffmpeg(args, "mix").await?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_filter_delays_overlays_and_layers() {
        let layer = |start: f64, end: f64, fade_in: f64, fade_out: f64| LayerInput {
            path: "b.wav".into(),
            start,
            end,
            volume: 0.2,
            looped: true,
            fade_in,
            fade_out,
        };
        let f = mix_filter(
            &[OverlayInput {
                path: "a.wav".into(),
                start: 2.5,
            }],
            &[layer(1.0, 11.0, 0.0, 1.5), layer(3.0, 5.0, 2.0, 0.0)],
        );
        assert!(f.contains("[1:a]adelay=delays=2500:all=1[o0]"), "{f}");
        assert!(f.contains("[2:a]atrim=0:10.000,asetpts=PTS-STARTPTS,volume=0.200,afade=t=out:st=8.500:d=1.500,adelay=delays=1000:all=1[l0]"), "{f}");
        // 2 秒の片の 2 秒のフェードインは 1 秒に縮める
        assert!(f.contains("[3:a]atrim=0:2.000,asetpts=PTS-STARTPTS,volume=0.200,afade=t=in:st=0:d=1.000,adelay=delays=3000:all=1[l1]"), "{f}");
        assert!(f.ends_with("[0:a][o0][l0][l1]amix=inputs=4:duration=first:dropout_transition=0:normalize=0,alimiter=limit=0.95[out]"), "{f}");
    }

    #[test]
    fn concat_line_escapes_quote() {
        assert_eq!(
            concat_line(Path::new("/tmp/it's.wav")),
            r"file '/tmp/it'\''s.wav'"
        );
    }
}
