//! Pure-Rust SRT subtitle parser, timeline audio aligner, and per-cue ZIP packer.

use std::io::{Cursor, Write};

use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SrtCue {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ZipCueEntry {
    pub index: usize,
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    pub filename: String,
    pub audio_ms: u64,
    pub engine: String,
    pub voice: String,
}

/// Parses an `.srt` (or simple `.vtt`) subtitle string into ordered [`SrtCue`] items.
/// Tolerates UTF-8 BOM, CRLF/LF line endings, missing cue numbers, dot or comma
/// millisecond separators, and basic HTML/ASS style tags.
pub fn parse_srt(input: &str) -> Result<Vec<SrtCue>, String> {
    let cleaned = input.strip_prefix('\u{feff}').unwrap_or(input);
    let normalized = cleaned.replace("\r\n", "\n").replace('\r', "\n");

    let mut cues = Vec::new();
    let mut seq = 1usize;

    for raw_block in normalized.split("\n\n") {
        let lines: Vec<&str> = raw_block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }
        if lines[0].eq_ignore_ascii_case("WEBVTT") || lines[0].starts_with("NOTE") {
            continue;
        }

        // Find the line containing `-->`
        let Some(arrow_idx) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };

        let (start_ms, end_ms) = parse_timestamp_range(lines[arrow_idx])?;
        let text_lines = &lines[arrow_idx + 1..];
        if text_lines.is_empty() {
            continue;
        }

        let joined = join_subtitle_lines(text_lines);
        let text = strip_subtitle_tags(&joined);
        if text.is_empty() {
            continue;
        }

        cues.push(SrtCue {
            index: seq,
            start_ms,
            end_ms: end_ms.max(start_ms),
            text,
        });
        seq += 1;
    }

    if cues.is_empty() {
        return Err("未解析到有效的 SRT 字幕条目（请检查是否包含 `HH:MM:SS,mmm --> HH:MM:SS,mmm` 时间轴）".to_string());
    }

    cues.sort_by_key(|c| (c.start_ms, c.index));
    for (i, cue) in cues.iter_mut().enumerate() {
        cue.index = i + 1;
    }
    Ok(cues)
}

fn parse_timestamp_range(line: &str) -> Result<(u64, u64), String> {
    let (left, right) = line
        .split_once("-->")
        .ok_or_else(|| format!("无效时间轴行: {line}"))?;
    let start_str = left.trim();
    // Ignore optional trailing WebVTT positioning settings after end timestamp.
    let end_str = right.trim().split_whitespace().next().unwrap_or("");
    let start_ms = parse_timestamp_ms(start_str)?;
    let end_ms = parse_timestamp_ms(end_str)?;
    Ok((start_ms, end_ms))
}

/// Parses `HH:MM:SS,mmm` (or `MM:SS.mmm`) into milliseconds.
pub fn parse_timestamp_ms(raw: &str) -> Result<u64, String> {
    let trimmed = raw.trim();
    let (hms_part, ms_part) = if let Some((a, b)) = trimmed.split_once(',') {
        (a, Some(b))
    } else if let Some((a, b)) = trimmed.split_once('.') {
        (a, Some(b))
    } else {
        (trimmed, None)
    };

    let parts: Vec<&str> = hms_part.split(':').collect();
    let (h, m, s): (u64, u64, u64) = match parts.as_slice() {
        [hh, mm, ss] => (
            hh.parse().map_err(|_| format!("无效小时数: {raw}"))?,
            mm.parse().map_err(|_| format!("无效分钟数: {raw}"))?,
            ss.parse().map_err(|_| format!("无效秒数: {raw}"))?,
        ),
        [mm, ss] => (
            0,
            mm.parse().map_err(|_| format!("无效分钟数: {raw}"))?,
            ss.parse().map_err(|_| format!("无效秒数: {raw}"))?,
        ),
        _ => return Err(format!("无效时间戳格式: {raw}")),
    };

    if m >= 60 || s >= 60 {
        return Err(format!("时间戳分/秒超出范围: {raw}"));
    }

    let ms: u64 = match ms_part {
        None => 0,
        Some(ms_str) => {
            let digits: String = ms_str.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                0
            } else {
                let val: u64 = digits
                    .parse()
                    .map_err(|_| format!("无效毫秒数: {raw}"))?;
                match digits.len() {
                    1 => val * 100,
                    2 => val * 10,
                    3 => val,
                    _ => digits[..3]
                        .parse()
                        .map_err(|_| format!("无效毫秒数: {raw}"))?,
                }
            }
        }
    };

    Ok(h * 3_600_000 + m * 60_000 + s * 1_000 + ms)
}

fn join_subtitle_lines(lines: &[&str]) -> String {
    let mut out = String::new();
    for line in lines {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(t);
    }
    out
}

/// Strips `<...>` HTML tags and `{...}` ASS override tags from subtitle text.
pub fn strip_subtitle_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_angle = false;
    let mut in_brace = false;

    for ch in input.chars() {
        match ch {
            '<' if !in_brace => in_angle = true,
            '>' if in_angle => in_angle = false,
            '{' if !in_angle => in_brace = true,
            '}' if in_brace => in_brace = false,
            _ if !in_angle && !in_brace => out.push(ch),
            _ => {}
        }
    }

    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Places synthesized cue audio clips onto a single mono timeline at each cue's `start_ms`.
/// If a cue overflows into the next cue's start time, the next cue is placed immediately
/// after a tiny 40 ms gap so speech never overlaps or clips.
pub fn build_aligned_timeline(cues: &[(u64, Vec<f32>)], sample_rate: u32) -> Vec<f32> {
    let gap_samples = (sample_rate as usize) * 40 / 1000;
    let mut timeline = Vec::new();

    for (start_ms, samples) in cues {
        let target_offset = ((*start_ms as u128) * (sample_rate as u128) / 1000) as usize;
        if target_offset > timeline.len() {
            timeline.resize(target_offset, 0.0);
        } else if !timeline.is_empty() {
            timeline.resize(timeline.len() + gap_samples, 0.0);
        }
        timeline.extend_from_slice(samples);
    }

    timeline
}

/// Packs per-cue audio files and a `manifest.json` summary into an in-memory ZIP archive.
pub fn pack_cues_zip(
    files: &[(String, Vec<u8>)],
    manifest: &[ZipCueEntry],
    already_compressed: bool,
) -> Result<Vec<u8>, String> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let audio_opts = zip::write::SimpleFileOptions::default().compression_method(
            if already_compressed {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Deflated
            },
        );
        for (name, bytes) in files {
            writer
                .start_file(name, audio_opts)
                .map_err(|e| format!("ZIP 写入失败 ({name}): {e}"))?;
            writer
                .write_all(bytes)
                .map_err(|e| format!("ZIP 写入数据失败 ({name}): {e}"))?;
        }

        let manifest_json = serde_json::to_vec_pretty(manifest)
            .map_err(|e| format!("序列化 manifest.json 失败: {e}"))?;
        let text_opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer
            .start_file("manifest.json", text_opts)
            .map_err(|e| format!("ZIP 写入 manifest.json 失败: {e}"))?;
        writer
            .write_all(&manifest_json)
            .map_err(|e| format!("ZIP 写入 manifest.json 数据失败: {e}"))?;

        writer
            .finish()
            .map_err(|e| format!("完成 ZIP 归档失败: {e}"))?;
    }
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_srt_with_bom_crlf_and_tags() {
        let srt = "\u{feff}1\r\n00:00:01,250 --> 00:00:03,500\r\n<i>你好，世界！</i>\r\n第二行字幕\r\n\r\n2\r\n00:00:05.5 --> 00:00:07.000 align:center\r\n{\\an8}Hello <b>Koe</b>\r\n";
        let cues = parse_srt(srt).expect("parse valid srt");
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].index, 1);
        assert_eq!(cues[0].start_ms, 1250);
        assert_eq!(cues[0].end_ms, 3500);
        assert_eq!(cues[0].text, "你好，世界！ 第二行字幕");

        assert_eq!(cues[1].index, 2);
        assert_eq!(cues[1].start_ms, 5500);
        assert_eq!(cues[1].end_ms, 7000);
        assert_eq!(cues[1].text, "Hello Koe");
    }

    #[test]
    fn rejects_empty_or_invalid_srt() {
        assert!(parse_srt("").is_err());
        assert!(parse_srt("hello without timestamps").is_err());
        assert!(parse_timestamp_ms("99:99:99,000").is_err());
    }

    #[test]
    fn aligned_timeline_places_cues_at_exact_sample_offsets() {
        let sr = 24_000u32;
        let cue1 = vec![0.5f32; 12_000]; // 500 ms
        let cue2 = vec![-0.25f32; 6_000]; // 250 ms
        let merged = build_aligned_timeline(&[(1_000, cue1), (2_000, cue2)], sr);

        // Cue 1 starts at 1.0 s (24_000), ends at 1.5 s (36_000).
        // Silence from 36_000 to 48_000 (2.0 s).
        // Cue 2 starts at 48_000, ends at 54_000.
        assert_eq!(merged.len(), 54_000);
        assert_eq!(merged[0], 0.0);
        assert_eq!(merged[23_999], 0.0);
        assert_eq!(merged[24_000], 0.5);
        assert_eq!(merged[36_000], 0.0);
        assert_eq!(merged[48_000], -0.25);
    }

    #[test]
    fn pack_cues_zip_round_trips_files_and_manifest() {
        let files = vec![
            ("0001.mp3".to_string(), b"fake-mp3-1".to_vec()),
            ("0002.mp3".to_string(), b"fake-mp3-2".to_vec()),
        ];
        let manifest = vec![
            ZipCueEntry {
                index: 1,
                start_ms: 0,
                end_ms: 1000,
                text: "First".into(),
                filename: "0001.mp3".into(),
                audio_ms: 800,
                engine: "mili".into(),
                voice: "suqing".into(),
            },
            ZipCueEntry {
                index: 2,
                start_ms: 1500,
                end_ms: 2500,
                text: "Second".into(),
                filename: "0002.mp3".into(),
                audio_ms: 700,
                engine: "mili".into(),
                voice: "suqing".into(),
            },
        ];
        let archive = pack_cues_zip(&files, &manifest, true).expect("pack zip");
        let mut reader = zip::ZipArchive::new(Cursor::new(archive)).expect("open zip");
        assert_eq!(reader.len(), 3);
        assert!(reader.by_name("0001.mp3").is_ok());
        assert!(reader.by_name("0002.mp3").is_ok());
        assert!(reader.by_name("manifest.json").is_ok());
    }
}
