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

struct MatchContext {
    raw_title: String,
    cleaned_title: String,
    artist_candidates: Vec<String>,
    album: String,
    duration_secs: f64,
    qualifiers: Vec<&'static str>,
}

/// Fetches synced LRC lyrics for `(title, artist, album, duration_secs)` from LRCLIB.
/// Returns an empty `Vec` if no validated synced lyrics match the recording.
pub fn fetch_synced_lyrics(
    title: &str,
    artist: &str,
    album: &str,
    duration_secs: f64,
) -> Vec<LyricLine> {
    let raw_title = title.trim();
    if raw_title.is_empty() {
        return Vec::new();
    }

    let (full_artist, primary_artist, extracted_album) = split_artist_and_album(artist, album);
    let mut cleaned_title = clean_track_text(raw_title);
    if !primary_artist.is_empty() {
        cleaned_title = strip_leading_artist_prefix(&cleaned_title, &primary_artist);
    }
    if cleaned_title.is_empty() {
        cleaned_title = raw_title.to_string();
    }

    let mut artist_candidates = Vec::new();
    for cand in [&primary_artist, &full_artist] {
        let norm = normalize_match_text(cand);
        if !norm.is_empty() && !artist_candidates.contains(&norm) {
            artist_candidates.push(norm);
        }
    }

    let mut qualifiers = extract_version_qualifiers(raw_title);
    for q in extract_version_qualifiers(&extracted_album) {
        if !qualifiers.contains(&q) {
            qualifiers.push(q);
        }
    }

    let ctx = MatchContext {
        raw_title: raw_title.to_string(),
        cleaned_title: cleaned_title.clone(),
        artist_candidates,
        album: extracted_album.clone(),
        duration_secs,
        qualifiers,
    };

    // 1. Exact lookup via /api/get when both title & primary artist exist
    if !primary_artist.is_empty() {
        if !extracted_album.is_empty() {
            if let Some(lines) =
                try_api_get(raw_title, &primary_artist, Some(&extracted_album), &ctx)
            {
                return lines;
            }
        }
        if let Some(lines) = try_api_get(raw_title, &primary_artist, None, &ctx) {
            return lines;
        }
        if cleaned_title != raw_title {
            if !extracted_album.is_empty() {
                if let Some(lines) =
                    try_api_get(&cleaned_title, &primary_artist, Some(&extracted_album), &ctx)
                {
                    return lines;
                }
            }
            if let Some(lines) = try_api_get(&cleaned_title, &primary_artist, None, &ctx) {
                return lines;
            }
        }
    }

    // 2. Structured /api/search with track_name + artist_name
    if !primary_artist.is_empty() {
        let structured_url = format!(
            "https://lrclib.net/api/search?track_name={}&artist_name={}",
            url_encode(&cleaned_title),
            url_encode(&primary_artist)
        );
        if let Some(lines) = search_lrclib_url(&structured_url, &ctx) {
            return lines;
        }
    }

    // 3. Free-text /api/search with cleaned artist + title (or title-only if artist is absent)
    let query = if primary_artist.is_empty() {
        cleaned_title.clone()
    } else {
        format!("{} {}", primary_artist, cleaned_title)
    };
    if !query.trim().is_empty() {
        let search_url = format!("https://lrclib.net/api/search?q={}", url_encode(query.trim()));
        if let Some(lines) = search_lrclib_url(&search_url, &ctx) {
            return lines;
        }
    }

    // 4. Title-only search when artist string was noisy (e.g. YouTube uploader/channel),
    // still requiring strict candidate validation (artist/title/duration).
    if !primary_artist.is_empty() {
        let title_url = format!(
            "https://lrclib.net/api/search?q={}",
            url_encode(cleaned_title.trim())
        );
        if let Some(lines) = search_lrclib_url(&title_url, &ctx) {
            return lines;
        }
    }

    Vec::new()
}

fn try_api_get(
    track_name: &str,
    artist_name: &str,
    album_name: Option<&str>,
    ctx: &MatchContext,
) -> Option<Vec<LyricLine>> {
    let mut url = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}",
        url_encode(track_name),
        url_encode(artist_name)
    );
    if let Some(alb) = album_name {
        if !alb.trim().is_empty() {
            url.push_str(&format!("&album_name={}", url_encode(alb.trim())));
        }
    }
    if ctx.duration_secs > 5.0 {
        url.push_str(&format!("&duration={}", ctx.duration_secs.round() as u64));
    }

    let body = https_get_string(&url)?;
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    score_lrclib_candidate(&v, ctx).map(|(_, lines)| lines)
}

fn search_lrclib_url(search_url: &str, ctx: &MatchContext) -> Option<Vec<LyricLine>> {
    let body = https_get_string(search_url)?;
    let serde_json::Value::Array(items) = serde_json::from_str(&body).ok()? else {
        return None;
    };
    select_best_lrclib_match(&items, ctx)
}

fn select_best_lrclib_match(
    items: &[serde_json::Value],
    ctx: &MatchContext,
) -> Option<Vec<LyricLine>> {
    let mut best_score = i32::MIN;
    let mut best_diff = f64::MAX;
    let mut best_lines: Option<Vec<LyricLine>> = None;

    for item in items.iter().take(20) {
        let Some((score, lines)) = score_lrclib_candidate(item, ctx) else {
            continue;
        };
        let diff = if ctx.duration_secs > 5.0 {
            item["duration"]
                .as_f64()
                .map(|d| (d - ctx.duration_secs).abs())
                .unwrap_or(999.0)
        } else {
            0.0
        };
        if score > best_score || (score == best_score && diff < best_diff) {
            best_score = score;
            best_diff = diff;
            best_lines = Some(lines);
        }
    }

    best_lines
}

fn score_lrclib_candidate(
    item: &serde_json::Value,
    ctx: &MatchContext,
) -> Option<(i32, Vec<LyricLine>)> {
    if item["instrumental"].as_bool() == Some(true) {
        return None;
    }
    let lrc = item["syncedLyrics"].as_str()?;
    if lrc.trim().is_empty() {
        return None;
    }
    let parsed = parse_lrc(lrc);
    if parsed.is_empty() {
        return None;
    }

    let has_dur = ctx.duration_secs > 5.0;
    let dur_score = if has_dur {
        let cand_dur = item["duration"].as_f64()?;
        let diff = (cand_dur - ctx.duration_secs).abs();
        if diff > 5.0 {
            return None;
        }
        if diff <= 1.0 {
            45
        } else if diff <= 2.5 {
            30
        } else if diff <= 4.0 {
            10
        } else {
            -10
        }
    } else {
        0
    };

    let cand_title_raw = item["trackName"]
        .as_str()
        .or_else(|| item["name"].as_str())
        .unwrap_or("");
    let cand_artist_raw = item["artistName"].as_str().unwrap_or("");
    let cand_album_raw = item["albumName"].as_str().unwrap_or("");

    // Reject obvious version mismatches (e.g. Remix / Live / Slowed / Acoustic) when not in source
    let mut cand_qualifiers = extract_version_qualifiers(cand_title_raw);
    for q in extract_version_qualifiers(cand_album_raw) {
        if !cand_qualifiers.contains(&q) {
            cand_qualifiers.push(q);
        }
    }
    for q in &cand_qualifiers {
        if !ctx.qualifiers.contains(q) {
            return None;
        }
    }
    let mut qualifier_penalty = 0i32;
    for q in &ctx.qualifiers {
        if !cand_qualifiers.contains(q) {
            qualifier_penalty -= 35;
        }
    }

    // Title validation
    let norm_src_raw = normalize_match_text(&ctx.raw_title);
    let norm_src_clean = normalize_match_text(&ctx.cleaned_title);
    let norm_cand_raw = normalize_match_text(cand_title_raw);
    let norm_cand_clean = normalize_match_text(&clean_track_text(cand_title_raw));
    if norm_cand_raw.is_empty() && norm_cand_clean.is_empty() {
        return None;
    }

    let title_score = if norm_cand_raw == norm_src_raw || norm_cand_clean == norm_src_clean {
        60
    } else if !norm_src_clean.is_empty()
        && !norm_cand_clean.is_empty()
        && (norm_cand_clean == norm_src_raw || norm_cand_raw == norm_src_clean)
    {
        55
    } else if has_dur && token_contained_or_jaccard(&norm_src_clean, &norm_cand_clean) {
        28
    } else {
        return None;
    };

    // Artist validation
    let artist_score = if ctx.artist_candidates.is_empty() {
        20
    } else {
        let s = score_artist_match(&ctx.artist_candidates, cand_artist_raw);
        if s <= 0 {
            return None;
        }
        s
    };

    // Album bonus when available
    let album_score = if !ctx.album.is_empty() && !cand_album_raw.trim().is_empty() {
        let norm_src_alb = normalize_match_text(&ctx.album);
        let norm_cand_alb = normalize_match_text(cand_album_raw);
        if !norm_src_alb.is_empty() && norm_src_alb == norm_cand_alb {
            25
        } else if !norm_src_alb.is_empty()
            && !norm_cand_alb.is_empty()
            && (norm_cand_alb.contains(&norm_src_alb) || norm_src_alb.contains(&norm_cand_alb))
        {
            12
        } else {
            0
        }
    } else {
        0
    };

    let total = title_score + artist_score + dur_score + album_score + qualifier_penalty;
    let min_score = if has_dur { 65 } else { 80 };
    if total < min_score {
        return None;
    }

    Some((total, parsed))
}

fn score_artist_match(src_candidates: &[String], cand_artist_raw: &str) -> i32 {
    let norm_cand = normalize_match_text(cand_artist_raw);
    if norm_cand.is_empty() {
        return 0;
    }

    let cand_parts = split_artist_parts(cand_artist_raw);
    for src in src_candidates {
        if *src == norm_cand {
            return 45;
        }
        if cand_parts.iter().any(|p| p == src) {
            return 36;
        }
    }

    for src in src_candidates {
        let src_parts = split_artist_parts(src);
        for sp in &src_parts {
            if sp.len() >= 2
                && (cand_parts.iter().any(|cp| cp == sp)
                    || token_subset_match(sp, &norm_cand)
                    || token_subset_match(&norm_cand, sp))
            {
                return 24;
            }
        }
    }

    0
}

fn split_artist_parts(raw: &str) -> Vec<String> {
    let lowered = raw.to_ascii_lowercase();
    let replaced = lowered
        .replace(" feat. ", ",")
        .replace(" feat ", ",")
        .replace(" ft. ", ",")
        .replace(" ft ", ",")
        .replace(" & ", ",")
        .replace(" x ", ",")
        .replace(" × ", ",")
        .replace('/', ",")
        .replace(';', ",");
    replaced
        .split(',')
        .map(normalize_match_text)
        .filter(|s| !s.is_empty())
        .collect()
}

fn token_subset_match(needle: &str, haystack: &str) -> bool {
    let n_tokens: Vec<&str> = needle.split_whitespace().collect();
    let h_tokens: Vec<&str> = haystack.split_whitespace().collect();
    if n_tokens.is_empty() || h_tokens.is_empty() {
        return false;
    }
    n_tokens.iter().all(|nt| h_tokens.contains(nt))
}

fn token_contained_or_jaccard(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let a_tokens: Vec<&str> = a.split_whitespace().collect();
    let b_tokens: Vec<&str> = b.split_whitespace().collect();
    if a_tokens.is_empty() || b_tokens.is_empty() {
        return false;
    }
    if a_tokens.len() >= 2 && b_tokens.iter().all(|t| a_tokens.contains(t)) {
        return true;
    }
    if b_tokens.len() >= 2 && a_tokens.iter().all(|t| b_tokens.contains(t)) {
        return true;
    }
    let intersection = a_tokens.iter().filter(|t| b_tokens.contains(t)).count();
    let union = a_tokens.len() + b_tokens.len() - intersection;
    union > 0 && (intersection as f64 / union as f64) >= 0.75
}

const VERSION_QUALIFIERS: [&str; 12] = [
    "live",
    "remix",
    "acoustic",
    "slowed",
    "sped up",
    "instrumental",
    "karaoke",
    "cover",
    "demo",
    "unplugged",
    "nightcore",
    "a cappella",
];

fn extract_version_qualifiers(input: &str) -> Vec<&'static str> {
    let norm = format!(" {} ", normalize_match_text(input));
    let mut out = Vec::new();
    for q in VERSION_QUALIFIERS {
        let needle = format!(" {} ", q);
        if norm.contains(&needle) {
            out.push(q);
        }
    }
    out
}

fn normalize_match_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_space = true;
    for ch in input.chars() {
        if ch == '\'' || ch == '\u{2019}' || ch == '\u{2018}' {
            continue;
        }
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            prev_space = false;
        } else if !prev_space {
            out.push(' ');
            prev_space = true;
        }
    }
    out.trim().to_string()
}

pub fn parse_lrc(raw: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    let mut offset_ms = 0.0f64;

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
                if let Some(ms) = parse_lrc_offset_tag(tag) {
                    offset_ms = ms;
                }
                // Non-timestamp metadata tag like [ti:...], [ar:...], [offset:...]
                timestamps.clear();
                break;
            }
        }

        let text = strip_inline_lrc_tags(rest).trim().to_string();
        if timestamps.is_empty() {
            continue;
        }
        let clean = if is_instrumental_marker(&text) {
            ""
        } else {
            text.as_str()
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

    if offset_ms.abs() > f64::EPSILON {
        let shift = offset_ms / 1000.0;
        for line in &mut lines {
            // Standard LRC [offset:+ms] makes lyrics appear earlier (subtracts from line time).
            line.time_secs = (line.time_secs - shift).max(0.0);
        }
    }

    lines.sort_by(|a, b| {
        a.time_secs
            .partial_cmp(&b.time_secs)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

fn parse_lrc_offset_tag(tag: &str) -> Option<f64> {
    let (key, val) = tag.split_once(':')?;
    if !key.trim().eq_ignore_ascii_case("offset") {
        return None;
    }
    let parsed: f64 = val.trim().parse().ok()?;
    if parsed.is_finite() {
        Some(parsed)
    } else {
        None
    }
}

fn strip_inline_lrc_tags(input: &str) -> String {
    if !input.contains('<') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close) = after_open.find('>') {
            let inner = &after_open[..close];
            if parse_lrc_timestamp(inner).is_some() {
                rest = &after_open[close + 1..];
                continue;
            }
        }
        out.push('<');
        rest = after_open;
    }
    out.push_str(rest);
    out
}

fn is_instrumental_marker(s: &str) -> bool {
    matches!(s, "" | "~" | "♪" | "♫" | "..." | "•••")
}

fn parse_lrc_timestamp(tag: &str) -> Option<f64> {
    let trimmed = tag.trim();
    let (first, rest) = trimmed.split_once(':')?;
    if let Some((mid, last)) = rest.split_once(':') {
        if last.contains('.') {
            // [hh:mm:ss.xx]
            let hrs: f64 = first.trim().parse().ok()?;
            let mins: f64 = mid.trim().parse().ok()?;
            let secs: f64 = last.trim().parse().ok()?;
            if hrs < 0.0 || mins < 0.0 || secs < 0.0 {
                return None;
            }
            return Some(hrs * 3600.0 + mins * 60.0 + secs);
        } else {
            // [mm:ss:xx] colon centiseconds/milliseconds
            let mins: f64 = first.trim().parse().ok()?;
            let secs: f64 = mid.trim().parse().ok()?;
            let frac_str = last.trim();
            if frac_str.is_empty() || !frac_str.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let frac_val: f64 = frac_str.parse().ok()?;
            let denom = 10f64.powi(frac_str.len() as i32);
            if mins < 0.0 || secs < 0.0 {
                return None;
            }
            return Some(mins * 60.0 + secs + frac_val / denom);
        }
    }
    let mins: f64 = first.trim().parse().ok()?;
    let secs: f64 = rest.trim().parse().ok()?;
    if mins < 0.0 || secs < 0.0 {
        return None;
    }
    Some(mins * 60.0 + secs)
}

fn is_noise_channel_suffix(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower == "topic" || lower == "vevo" || lower == "official" || lower.ends_with(" - topic")
}

/// Extracts `(full_artist, primary_artist, album)` from raw SMTC `Artist` and `AlbumTitle`.
/// Apple Music / Windows SMTC often packs `"Artist — Album"` or `"Artist • Album"` into `Artist`,
/// while YouTube Music often appends `" - Topic"` to `Artist`.
pub(crate) fn split_artist_and_album(raw_artist: &str, raw_album: &str) -> (String, String, String) {
    let mut s = raw_artist.trim();
    let mut album = raw_album.trim().to_string();

    for sep in [" — ", " – ", " • ", " - "] {
        if let Some((head, tail)) = s.split_once(sep) {
            s = head.trim();
            let tail_trim = tail.trim();
            if album.is_empty() && !tail_trim.is_empty() && !is_noise_channel_suffix(tail_trim) {
                album = tail_trim.to_string();
            }
            break;
        }
    }

    let full_artist = s.trim_end_matches("VEVO").trim().to_string();
    let mut primary = full_artist.as_str();
    if let Some((head, _)) = primary.split_once(',') {
        if !head.trim().is_empty() {
            primary = head.trim();
        }
    }
    (full_artist.clone(), primary.to_string(), album)
}

#[allow(dead_code)]
fn clean_artist_text(input: &str) -> String {
    split_artist_and_album(input, "").1
}

fn strip_leading_artist_prefix(title: &str, artist: &str) -> String {
    let Some((head, tail)) = title.split_once(" - ") else {
        return title.to_string();
    };
    let nh = normalize_match_text(head);
    let na = normalize_match_text(artist);
    if !nh.is_empty() && !na.is_empty() && (nh == na || nh.contains(&na) || na.contains(&nh)) {
        let t = tail.trim();
        if !t.is_empty() {
            return t.to_string();
        }
    }
    title.to_string()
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
            || lower.contains("single")
            || lower.contains("official")
            || lower.contains("audio")
            || lower.contains("video")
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
    fn parses_lrc_offset_colon_centiseconds_and_inline_tags() {
        let raw = "\
[offset:+500]
[00:05:25]<00:05.25>Hello <00:05.80>world
[00:00.20]Intro
";
        let lines = parse_lrc(raw);
        assert_eq!(lines.len(), 2);
        // [00:00.20] - 0.5s clamped to 0.0
        assert!((lines[0].time_secs - 0.0).abs() < 0.001);
        assert_eq!(lines[0].text, "Intro");
        // [00:05.25] - 0.5s = 4.75s
        assert!((lines[1].time_secs - 4.75).abs() < 0.001);
        assert_eq!(lines[1].text, "Hello world");
    }

    #[test]
    fn cleans_feat_and_remaster_suffixes_and_extracts_album() {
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
        assert_eq!(
            split_artist_and_album("JENNIE — You & Me", ""),
            ("JENNIE".into(), "JENNIE".into(), "You & Me".into())
        );
        assert_eq!(
            split_artist_and_album("Drake - Topic", ""),
            ("Drake".into(), "Drake".into(), "".into())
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

    #[test]
    fn rejects_mismatched_duration_wrong_artist_and_unrequested_remix() {
        let ctx = MatchContext {
            raw_title: "Blinding Lights".into(),
            cleaned_title: "Blinding Lights".into(),
            artist_candidates: vec!["the weeknd".into()],
            album: "After Hours".into(),
            duration_secs: 200.0,
            qualifiers: vec![],
        };

        let items = vec![
            // Too far off in duration (+9s) -> must be rejected (no blind fallback!)
            serde_json::json!({
                "trackName": "Blinding Lights",
                "artistName": "The Weeknd",
                "albumName": "After Hours",
                "duration": 209.0,
                "instrumental": false,
                "syncedLyrics": "[00:10.00]Wrong intro"
            }),
            // Unrequested remix -> rejected
            serde_json::json!({
                "trackName": "Blinding Lights (Remix)",
                "artistName": "The Weeknd",
                "albumName": "After Hours",
                "duration": 200.0,
                "instrumental": false,
                "syncedLyrics": "[00:10.00]Remix line"
            }),
            // Wrong artist -> rejected
            serde_json::json!({
                "trackName": "Blinding Lights",
                "artistName": "Random Cover Band",
                "albumName": "Covers",
                "duration": 200.0,
                "instrumental": false,
                "syncedLyrics": "[00:10.00]Cover line"
            }),
        ];
        assert!(select_best_lrclib_match(&items, &ctx).is_none());

        // Valid match within tolerance wins, preferring exact album & closer duration
        let valid_items = vec![
            serde_json::json!({
                "trackName": "Blinding Lights",
                "artistName": "The Weeknd",
                "albumName": "Highlights",
                "duration": 202.0,
                "instrumental": false,
                "syncedLyrics": "[00:12.00]Compilation version"
            }),
            serde_json::json!({
                "trackName": "Blinding Lights",
                "artistName": "The Weeknd",
                "albumName": "After Hours",
                "duration": 200.2,
                "instrumental": false,
                "syncedLyrics": "[00:13.40]Album version"
            }),
        ];
        let matched = select_best_lrclib_match(&valid_items, &ctx).expect("should match album");
        assert_eq!(matched[0].text, "Album version");
    }
}
