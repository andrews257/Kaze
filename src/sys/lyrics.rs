use crate::sys::today::https_get_string;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub time_secs: f64,
    pub text: String,
}

#[derive(Debug, Clone, Default)]
pub struct TrackLyrics {
    pub track_key: String,
    #[allow(dead_code)]
    pub loading: bool,
    pub lines: Arc<Vec<LyricLine>>,
}

/// Fetches synced LRC lyrics for `(title, artist, duration_secs)` from LRCLIB.
/// Returns an empty `Vec` if no synced lyrics are available.
pub fn fetch_synced_lyrics(title: &str, artist: &str, duration_secs: f64) -> Vec<LyricLine> {
    let raw_title = title.trim();
    let raw_artist = clean_artist_text(artist.trim());
    if raw_title.is_empty() {
        return Vec::new();
    }

    // 1. Exact lookup via /api/get when both title & artist exist
    if !raw_artist.is_empty() {
        let mut url = format!(
            "https://lrclib.net/api/get?track_name={}&artist_name={}",
            url_encode(raw_title),
            url_encode(&raw_artist)
        );
        if duration_secs > 5.0 {
            url.push_str(&format!("&duration={}", duration_secs.round() as u64));
        }
        if let Some(body) = https_get_string(&url) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                if let Some(lrc) = v["syncedLyrics"].as_str() {
                    let parsed = parse_lrc(lrc);
                    if !parsed.is_empty() {
                        return parsed;
                    }
                }
            }
        }
    }

    // 2. Fallback search with cleaned title/artist (handles "(feat. ...)", "[Official Video]", "Artist — Album", etc.)
    let cleaned_title = clean_track_text(raw_title);
    let cleaned_artist = clean_track_text(&raw_artist);
    let query = if cleaned_artist.is_empty() {
        cleaned_title.clone()
    } else {
        format!("{} {}", cleaned_artist, cleaned_title)
    };
    if query.trim().is_empty() {
        return Vec::new();
    }

    let search_url = format!("https://lrclib.net/api/search?q={}", url_encode(query.trim()));
    if let Some(lines) = search_lrclib_url(&search_url, duration_secs) {
        return lines;
    }

    // 3. Last-chance title-only search if artist string was noisy (e.g. browser channel name)
    if !cleaned_artist.is_empty() && !cleaned_title.is_empty() {
        let title_url = format!(
            "https://lrclib.net/api/search?q={}",
            url_encode(cleaned_title.trim())
        );
        if let Some(lines) = search_lrclib_url(&title_url, duration_secs) {
            return lines;
        }
    }

    Vec::new()
}

fn search_lrclib_url(search_url: &str, duration_secs: f64) -> Option<Vec<LyricLine>> {
    let body = https_get_string(search_url)?;
    let serde_json::Value::Array(items) = serde_json::from_str(&body).ok()? else {
        return None;
    };

    let mut best_lines: Option<Vec<LyricLine>> = None;
    let mut best_diff = f64::MAX;
    let mut fallback_lines: Option<Vec<LyricLine>> = None;

    for item in items.iter().take(12) {
        let Some(lrc) = item["syncedLyrics"].as_str() else {
            continue;
        };
        if lrc.trim().is_empty() {
            continue;
        }
        let parsed = parse_lrc(lrc);
        if parsed.is_empty() {
            continue;
        }
        if fallback_lines.is_none() {
            fallback_lines = Some(parsed.clone());
        }
        if duration_secs > 10.0 {
            if let Some(d) = item["duration"].as_f64() {
                let diff = (d - duration_secs).abs();
                if diff <= 15.0 && diff < best_diff {
                    best_diff = diff;
                    best_lines = Some(parsed);
                }
                continue;
            }
        }
        if best_lines.is_none() {
            best_lines = Some(parsed);
        }
    }

    best_lines.or(fallback_lines)
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();

    for raw_line in raw.lines() {
        let mut rest = raw_line.trim();
        if rest.is_empty() {
            continue;
        }
        let mut timestamps = Vec::new();

        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..end];
            if let Some(secs) = parse_lrc_timestamp(tag) {
                timestamps.push(secs);
                rest = rest[end + 1..].trim_start();
            } else {
                // Non-timestamp metadata tag like [ti:...] or [ar:...]
                timestamps.clear();
                break;
            }
        }

        let text = rest.trim();
        if timestamps.is_empty() {
            continue;
        }
        let clean = if is_instrumental_marker(text) {
            ""
        } else {
            text
        };
        for t in timestamps {
            lines.push(LyricLine {
                time_secs: t,
                text: clean.to_string(),
            });
        }
    }

    if !lines.iter().any(|l| !l.text.is_empty()) {
        return Vec::new();
    }

    lines.sort_by(|a, b| {
        a.time_secs
            .partial_cmp(&b.time_secs)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

fn is_instrumental_marker(s: &str) -> bool {
    matches!(s, "" | "~" | "♪" | "♫" | "..." | "•••")
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let (mm_str, ss_part) = tag.split_once(':')?;
    let mins: f64 = mm_str.trim().parse().ok()?;
    let secs: f64 = ss_part.trim().parse().ok()?;
    if mins < 0.0 || secs < 0.0 {
        return None;
    }
    Some(mins * 60.0 + secs)
}

/// Apple Music / Windows SMTC often packs `"Artist — Album"` or `"Artist • Album"` into Artist.
fn clean_artist_text(input: &str) -> String {
    let mut s = input.trim();
    for sep in [" — ", " – ", " • ", " - "] {
        if let Some((head, _)) = s.split_once(sep) {
            s = head.trim();
            break;
        }
    }
    if let Some((head, _)) = s.split_once(',') {
        // Use primary artist for cleaner lookup when multiple featured artists are comma-listed
        if !head.trim().is_empty() {
            s = head.trim();
        }
    }
    s.to_string()
}

fn clean_track_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut paren_depth = 0u32;
    let mut bracket_depth = 0u32;

    for ch in input.chars() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '[' => bracket_depth += 1,
            ']' => bracket_depth = bracket_depth.saturating_sub(1),
            _ if paren_depth == 0 && bracket_depth == 0 => out.push(ch),
            _ => {}
        }
    }

    // Strip common " - Remastered ..." or " - Single" suffixes
    let trimmed = out.trim();
    if let Some((head, tail)) = trimmed.split_once(" - ") {
        let lower = tail.to_ascii_lowercase();
        if lower.contains("remaster")
            || lower.contains("version")
            || lower.contains("edit")
            || lower.contains("mix")
            || lower.contains("slowed")
            || lower.contains("live")
        {
            return head.trim().to_string();
        }
    }
    trimmed.to_string()
}

pub(crate) fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.as_bytes() {
        match *b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            b' ' => out.push_str("%20"),
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_and_multi_timestamp_lrc() {
        let raw = "\
[ti:Test Song]
[ar:Artist]
[00:12.50]First line
[00:16.00][01:02.25]Chorus line
[00:20.125]Millisecond line
";
        let lines = parse_lrc(raw);
        assert_eq!(lines.len(), 4);
        assert!((lines[0].time_secs - 12.50).abs() < 0.001);
        assert_eq!(lines[0].text, "First line");
        assert!((lines[1].time_secs - 16.00).abs() < 0.001);
        assert_eq!(lines[1].text, "Chorus line");
        assert!((lines[2].time_secs - 20.125).abs() < 0.001);
        assert!((lines[3].time_secs - 62.25).abs() < 0.001);
        assert_eq!(lines[3].text, "Chorus line");
    }

    #[test]
    fn cleans_feat_and_remaster_suffixes() {
        assert_eq!(
            clean_track_text("Blinding Lights (feat. Someone) - Radio Edit"),
            "Blinding Lights"
        );
        assert_eq!(
            clean_track_text("Starboy [Official Audio]"),
            "Starboy"
        );
        assert_eq!(
            clean_artist_text("JENNIE — You & Me"),
            "JENNIE"
        );
        assert_eq!(
            clean_artist_text("BLACKPINK, Selena Gomez"),
            "BLACKPINK"
        );
    }

    #[test]
    fn preserves_explicit_break_markers() {
        let raw = "\
[01:12.40] Last vocal line
[01:16.80]
[01:34.10] Next verse line
";
        let lines = parse_lrc(raw);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0].text, "Last vocal line");
        assert_eq!(lines[1].text, "");
        assert!((lines[1].time_secs - 76.80).abs() < 0.001);
        assert_eq!(lines[2].text, "Next verse line");

        assert!(parse_lrc("[00:10.00]\n[00:20.00]").is_empty());
    }
}
