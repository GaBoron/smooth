//! Salt Player (SPW Lyrics plugin) Local Lyrics API v1 state, SPL/TTML parsing, and timeline math.
use serde::Deserialize;

/// A single timed syllable or word within a lyric line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Syllable {
    pub start_ms: i64,
    pub end_ms: i64,
    /// Byte range inside `LyricLine::text` (`start..end`).
    pub range: (usize, usize),
    pub text: String,
}

/// One timed lyric line with optional word-by-word syllables and secondary translation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricLine {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
    pub words: Vec<Syllable>,
    pub translation: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParsedLyrics {
    pub lines: Vec<LyricLine>,
}

/// Live state synchronized from SPW Lyrics Local Lyrics API v1 (`GET /v1/events`).
#[derive(Clone, Debug, PartialEq)]
pub struct SpwLyricsState {
    pub session_id: String,
    pub revision: i64,
    pub track_revision: i64,
    pub track_key: String,
    pub playback_revision: i64,
    pub active: bool,
    pub title: String,
    pub artist: String,
    pub duration_ms: i64,
    pub playing: bool,
    pub playback_state: String,
    pub position_ms: i64,
    pub playback_rate: f64,
    pub sampled_at_ms: i64,
    pub offset_ms: i64,
    pub lyrics_available: bool,
    pub lyrics_status: String,
    pub lyrics: ParsedLyrics,
    /// Monotonic counter incremented on every accepted snapshot or playback sync.
    pub sync_gen: u64,
}

impl Default for SpwLyricsState {
    fn default() -> Self {
        Self {
            session_id: String::new(),
            revision: -1,
            track_revision: -1,
            track_key: String::new(),
            playback_revision: -1,
            active: false,
            title: String::new(),
            artist: String::new(),
            duration_ms: 0,
            playing: false,
            playback_state: "stopped".into(),
            position_ms: 0,
            playback_rate: 1.0,
            sampled_at_ms: 0,
            offset_ms: 0,
            lyrics_available: false,
            lyrics_status: "disconnected".into(),
            lyrics: ParsedLyrics::default(),
            sync_gen: 0,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SnapshotDto {
    #[serde(default)]
    session_id: String,
    #[serde(default = "neg_one")]
    revision: i64,
    #[serde(default)]
    track_revision: i64,
    #[serde(default)]
    active: bool,
    #[serde(default)]
    identity: Option<IdentityDto>,
    #[serde(default)]
    track: Option<TrackDto>,
    #[serde(default)]
    playback: Option<PlaybackDto>,
    #[serde(default)]
    lyrics: Option<LyricsDto>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdentityDto {
    #[serde(default)]
    track_key: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrackDto {
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: String,
    #[serde(default)]
    duration_ms: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaybackDto {
    #[serde(default)]
    state: String,
    #[serde(default)]
    playing: bool,
    #[serde(default)]
    position_ms: i64,
    #[serde(default = "one_f64")]
    playback_rate: f64,
    #[serde(default)]
    sampled_at_ms: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LyricsDto {
    #[serde(default)]
    available: bool,
    #[serde(default)]
    status: String,
    #[serde(default)]
    ttml: String,
    #[serde(default)]
    spl: String,
    #[serde(default)]
    offset_ms: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlaybackEventDto {
    #[serde(default)]
    session_id: String,
    #[serde(default = "neg_one")]
    revision: i64,
    #[serde(default = "neg_one")]
    track_revision: i64,
    #[serde(default = "neg_one")]
    playback_revision: i64,
    #[serde(default)]
    state: String,
    #[serde(default)]
    playing: bool,
    #[serde(default)]
    position_ms: i64,
    #[serde(default = "one_f64")]
    playback_rate: f64,
    #[serde(default)]
    duration_ms: i64,
    #[serde(default)]
    sampled_at_ms: i64,
}

fn neg_one() -> i64 {
    -1
}
fn one_f64() -> f64 {
    1.0
}

impl SpwLyricsState {
    pub fn clear(&mut self) -> bool {
        let was = self.active || self.lyrics_available || !self.session_id.is_empty();
        let next_gen = self.sync_gen.wrapping_add(1);
        *self = Self::default();
        self.sync_gen = next_gen;
        was
    }

    /// Apply a `snapshot` SSE event JSON. Returns `true` if accepted.
    pub fn apply_snapshot(&mut self, json: &str, reset_baseline: bool) -> bool {
        let Ok(dto) = serde_json::from_str::<SnapshotDto>(json) else { return false };
        if !reset_baseline && dto.session_id == self.session_id && dto.revision < self.revision {
            return false;
        }
        if reset_baseline || dto.session_id != self.session_id {
            self.playback_revision = -1;
        }
        self.session_id = dto.session_id;
        self.revision = dto.revision;
        self.track_revision = dto.track_revision;
        self.track_key = dto.identity.map_or_else(String::new, |i| i.track_key);
        let track = dto.track;
        self.active = dto.active && track.is_some();
        if let Some(t) = track {
            self.title = t.title;
            self.artist = t.artist;
            self.duration_ms = t.duration_ms.max(0);
        } else {
            self.title.clear();
            self.artist.clear();
            self.duration_ms = 0;
        }
        if let Some(p) = dto.playback {
            self.playback_state = if p.state.is_empty() { "stopped".into() } else { p.state };
            self.playing = p.playing;
            self.position_ms = p.position_ms.max(0);
            self.playback_rate = if p.playback_rate.is_finite() && p.playback_rate > 0.0 { p.playback_rate } else { 1.0 };
            self.sampled_at_ms = p.sampled_at_ms;
        } else {
            self.playback_state = "stopped".into();
            self.playing = false;
            self.position_ms = 0;
            self.playback_rate = 1.0;
            self.sampled_at_ms = 0;
        }
        if let Some(l) = dto.lyrics {
            self.offset_ms = l.offset_ms.clamp(-600_000, 600_000);
            self.lyrics_status = if l.status.is_empty() { "unavailable".into() } else { l.status };
            self.lyrics_available = self.active && l.available && self.lyrics_status == "ready";
            if self.lyrics_available {
                let parsed = if !l.spl.trim().is_empty() {
                    parse_spl(&l.spl)
                } else if !l.ttml.trim().is_empty() {
                    parse_ttml(&l.ttml)
                } else {
                    ParsedLyrics::default()
                };
                self.lyrics = parsed;
                if self.lyrics.lines.is_empty() {
                    self.lyrics_available = false;
                }
            } else {
                self.lyrics.lines.clear();
            }
        } else {
            self.offset_ms = 0;
            self.lyrics_available = false;
            self.lyrics_status = "unavailable".into();
            self.lyrics.lines.clear();
        }
        self.sync_gen = self.sync_gen.wrapping_add(1);
        true
    }

    /// Apply a lightweight `playback` SSE event JSON. Returns `true` if accepted.
    pub fn apply_playback(&mut self, json: &str) -> bool {
        let Ok(dto) = serde_json::from_str::<PlaybackEventDto>(json) else { return false };
        if dto.session_id != self.session_id || dto.revision != self.revision || dto.track_revision != self.track_revision {
            return false;
        }
        if dto.playback_revision < self.playback_revision {
            return false;
        }
        self.playback_revision = dto.playback_revision;
        if !dto.state.is_empty() {
            self.playback_state = dto.state;
        }
        self.playing = dto.playing;
        self.position_ms = dto.position_ms.max(0);
        self.playback_rate = if dto.playback_rate.is_finite() && dto.playback_rate > 0.0 { dto.playback_rate } else { 1.0 };
        if dto.duration_ms > 0 {
            self.duration_ms = dto.duration_ms;
        }
        self.sampled_at_ms = dto.sampled_at_ms;
        self.sync_gen = self.sync_gen.wrapping_add(1);
        true
    }

    pub fn is_advancing(&self) -> bool {
        self.active && self.playing && self.playback_state == "playing"
    }

    /// Estimated playback position in ms at `now_epoch_ms` (without offset).
    pub fn estimate_position_ms(&self, now_epoch_ms: i64) -> i64 {
        let pos = if self.is_advancing() {
            let elapsed = (now_epoch_ms - self.sampled_at_ms).max(0) as f64;
            (self.position_ms as f64 + elapsed * self.playback_rate).round() as i64
        } else {
            self.position_ms
        };
        if self.duration_ms > 0 {
            pos.clamp(0, self.duration_ms)
        } else {
            pos.max(0)
        }
    }

    /// Effective lyric timeline position in ms (offset applied once).
    pub fn effective_time_ms(&self, now_epoch_ms: i64) -> i64 {
        self.estimate_position_ms(now_epoch_ms) - self.offset_ms
    }

    /// Current active lyric line, if any. Returns `None` during intro, long interludes, or outro.
    pub fn active_line(&self, now_epoch_ms: i64) -> Option<(usize, &LyricLine, i64)> {
        if !self.active || !self.lyrics_available || self.lyrics.lines.is_empty() {
            return None;
        }
        let t = self.effective_time_ms(now_epoch_ms);
        let idx = self.lyrics.lines.partition_point(|l| l.start_ms <= t).checked_sub(1)?;
        let line = &self.lyrics.lines[idx];
        let next_start = self.lyrics.lines.get(idx + 1).map(|l| l.start_ms);
        if let Some(next) = next_start {
            // Hide during long instrumental interludes so the pill shows track info.
            if t > line.end_ms + 1500 && next - line.end_ms > 2500 {
                return None;
            }
        } else if t > line.end_ms + 2500 {
            return None;
        }
        Some((idx, line, t))
    }

    /// Wall-clock milliseconds until the next lyric line boundary (for scheduling a single timer).
    pub fn next_change_in_ms(&self, now_epoch_ms: i64) -> Option<u64> {
        if !self.is_advancing() || !self.lyrics_available || self.lyrics.lines.is_empty() {
            return None;
        }
        let t = self.effective_time_ms(now_epoch_ms);
        let pos = self.lyrics.lines.partition_point(|l| l.start_ms <= t);
        let mut target: Option<i64> = self.lyrics.lines.get(pos).map(|l| l.start_ms);
        if let Some(cur_idx) = pos.checked_sub(1) {
            let cur = &self.lyrics.lines[cur_idx];
            let hide_at = if let Some(next) = self.lyrics.lines.get(pos) {
                (next.start_ms - cur.end_ms > 2500).then_some(cur.end_ms + 1500)
            } else {
                Some(cur.end_ms + 2500)
            };
            if let Some(h) = hide_at.filter(|&h| h > t) {
                target = Some(target.map_or(h, |n| n.min(h)));
            }
        }
        let delta_lyric = target.map(|x| (x - t).max(1))?;
        let rate = self.playback_rate.max(0.1);
        let wall_ms = ((delta_lyric as f64 / rate).ceil() as u64).saturating_add(16);
        Some(wall_ms.max(16))
    }
}

/// Parse an `[mm:ss.mmm]` or `<mm:ss.mmm>` timestamp token (without surrounding brackets).
fn parse_timestamp_ms(s: &str) -> Option<i64> {
    let (m_str, rest) = s.trim().split_once(':')?;
    let mins: i64 = m_str.parse().ok()?;
    if mins < 0 {
        return None;
    }
    let (sec_str, frac_str) = match rest.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (rest, None),
    };
    let secs: i64 = sec_str.parse().ok()?;
    if !(0..=59).contains(&secs) {
        return None;
    }
    let ms: i64 = match frac_str {
        None | Some("") => 0,
        Some(f) => {
            let digits: String = f.chars().take(3).collect();
            let v: i64 = digits.parse().ok()?;
            match digits.len() {
                1 => v * 100,
                2 => v * 10,
                _ => v,
            }
        }
    };
    Some(mins * 60_000 + secs * 1_000 + ms)
}

/// Parse bracketed timestamp at start of `s`, returning `(ms, remainder)`.
fn take_bracket_ts(s: &str, open: char, close: char) -> Option<(i64, &str)> {
    let rest = s.strip_prefix(open)?;
    let end = rest.find(close)?;
    let ms = parse_timestamp_ms(&rest[..end])?;
    Some((ms, &rest[end + close.len_utf8()..]))
}

/// Strip an optional trailing `[mm:ss.mmm]` timestamp from `s`.
fn strip_trailing_bracket_ts(s: &str) -> (&str, Option<i64>) {
    let trimmed = s.trim_end();
    if let Some(without_close) = trimmed.strip_suffix(']') {
        if let Some(open_idx) = without_close.rfind('[') {
            if let Some(ms) = parse_timestamp_ms(&without_close[open_idx + 1..]) {
                return (&trimmed[..open_idx], Some(ms));
            }
        }
    }
    (s, None)
}

/// Parse SPW SPL / Enhanced LRC / standard LRC into structured lines with word-by-word timing.
pub fn parse_spl(input: &str) -> ParsedLyrics {
    let mut lines: Vec<LyricLine> = Vec::new();
    for raw_line in input.lines() {
        let raw = raw_line.trim_end_matches('\r');
        if raw.trim().is_empty() {
            continue;
        }
        // Collect one or more leading `[mm:ss.mmm]` timestamps (standard LRC allows multi-tag lines).
        let mut starts = Vec::new();
        let mut rest = raw.trim_start();
        while let Some((ms, next)) = take_bracket_ts(rest, '[', ']') {
            starts.push(ms);
            rest = next;
        }
        if starts.is_empty() {
            continue;
        }
        let (body, explicit_end) = strip_trailing_bracket_ts(rest);
        let has_inline = body.contains('<') && body.contains('>');
        for &start_ms in &starts {
            if !has_inline {
                let text = body.trim().to_string();
                if text.is_empty() {
                    continue;
                }
                // Secondary line (translation / romanization) shares the exact start timestamp.
                if let Some(prev) = lines.last_mut().filter(|l| l.start_ms == start_ms) {
                    if prev.translation.is_none() && prev.text != text {
                        prev.translation = Some(text);
                    }
                    continue;
                }
                lines.push(LyricLine {
                    start_ms,
                    end_ms: explicit_end.unwrap_or(0),
                    text,
                    words: Vec::new(),
                    translation: None,
                });
                continue;
            }
            // Parse inline `<mm:ss.mmm>` syllables.
            let mut full_text = String::new();
            let mut words: Vec<Syllable> = Vec::new();
            let mut cur_start = start_ms;
            let mut p = body;
            while !p.is_empty() {
                if let Some((ts, next)) = take_bracket_ts(p, '<', '>') {
                    // Consecutive `<t_end><t_next>` closes the previous word before a gap.
                    if let Some(prev) = words.last_mut() {
                        if prev.end_ms == 0 && ts > prev.start_ms {
                            prev.end_ms = ts;
                        }
                    }
                    cur_start = ts;
                    p = next;
                    continue;
                }
                // Find next valid `<timestamp>` or take the rest of the string.
                let next_tag = find_next_inline_ts(p);
                let seg = match next_tag {
                    Some(idx) => {
                        let s = &p[..idx];
                        p = &p[idx..];
                        s
                    }
                    None => {
                        let s = p;
                        p = "";
                        s
                    }
                };
                if !seg.is_empty() {
                    let byte_start = full_text.len();
                    full_text.push_str(seg);
                    let byte_end = full_text.len();
                    words.push(Syllable {
                        start_ms: cur_start,
                        end_ms: 0,
                        range: (byte_start, byte_end),
                        text: seg.to_string(),
                    });
                }
            }
            if full_text.trim().is_empty() {
                continue;
            }
            // Fill missing word end times from the next word's start or explicit line end.
            for i in 0..words.len() {
                if words[i].end_ms <= words[i].start_ms {
                    let next_s = words.get(i + 1).map(|w| w.start_ms).or(explicit_end);
                    words[i].end_ms = next_s.filter(|&e| e > words[i].start_ms).unwrap_or(words[i].start_ms + 300);
                }
            }
            let end_ms = explicit_end
                .filter(|&e| e > start_ms)
                .or_else(|| words.last().map(|w| w.end_ms))
                .unwrap_or(0);
            lines.push(LyricLine {
                start_ms,
                end_ms,
                text: full_text,
                words,
                translation: None,
            });
        }
    }
    lines.sort_by_key(|l| l.start_ms);
    finalize_end_times(&mut lines);
    ParsedLyrics { lines }
}

fn find_next_inline_ts(s: &str) -> Option<usize> {
    let mut offset = 0;
    while let Some(rel) = s[offset..].find('<') {
        let idx = offset + rel;
        if take_bracket_ts(&s[idx..], '<', '>').is_some() {
            return Some(idx);
        }
        offset = idx + 1;
    }
    None
}

fn finalize_end_times(lines: &mut [LyricLine]) {
    for i in 0..lines.len() {
        let next_start = lines.get(i + 1).map(|l| l.start_ms);
        let line = &mut lines[i];
        if line.end_ms <= line.start_ms {
            line.end_ms = line
                .words
                .last()
                .map(|w| w.end_ms)
                .filter(|&e| e > line.start_ms)
                .or_else(|| next_start.filter(|&n| n > line.start_ms))
                .unwrap_or(line.start_ms + 5000);
        }
    }
}

/// Lightweight fallback parser for TTML `<p begin="..." end="..."><span>...</span></p>`.
pub fn parse_ttml(xml: &str) -> ParsedLyrics {
    let mut lines = Vec::new();
    let mut rest = xml;
    while let Some(p_idx) = rest.find("<p") {
        let after_p = &rest[p_idx + 2..];
        let Some(tag_end) = after_p.find('>') else { break };
        // Ensure it's `<p ` or `<p>` and not `<param`.
        if !after_p.starts_with('>') && !after_p.starts_with(char::is_whitespace) {
            rest = &after_p[1..];
            continue;
        }
        let attrs = &after_p[..tag_end];
        let body_start = &after_p[tag_end + 1..];
        let Some(close_idx) = body_start.find("</p>") else { break };
        let body = &body_start[..close_idx];
        rest = &body_start[close_idx + 4..];

        let Some(start_ms) = xml_attr(attrs, "begin").and_then(parse_ttml_time_ms) else { continue };
        let end_ms = xml_attr(attrs, "end").and_then(parse_ttml_time_ms).unwrap_or(0);
        let mut full_text = String::new();
        let mut words = Vec::new();
        let mut translation = None;

        let mut cur = body;
        while let Some(s_idx) = cur.find("<span") {
            let after_s = &cur[s_idx + 5..];
            let Some(s_end) = after_s.find('>') else { break };
            let s_attrs = &after_s[..s_end];
            let s_body = &after_s[s_end + 1..];
            let Some(s_close) = s_body.find("</span>") else { break };
            let inner = decode_xml_entities(&s_body[..s_close]);
            cur = &s_body[s_close + 7..];

            if let Some(role) = xml_attr(s_attrs, "ttm:role") {
                if role == "x-translation" && !inner.trim().is_empty() && translation.is_none() {
                    translation = Some(inner.trim().to_string());
                }
                continue;
            }
            if let Some(w_start) = xml_attr(s_attrs, "begin").and_then(parse_ttml_time_ms) {
                let w_end = xml_attr(s_attrs, "end").and_then(parse_ttml_time_ms).unwrap_or(w_start + 300);
                if !inner.is_empty() {
                    let b0 = full_text.len();
                    full_text.push_str(&inner);
                    let b1 = full_text.len();
                    words.push(Syllable { start_ms: w_start, end_ms: w_end.max(w_start), range: (b0, b1), text: inner });
                }
            }
        }
        if full_text.is_empty() {
            let stripped = strip_xml_tags(body);
            let decoded = decode_xml_entities(&stripped).trim().to_string();
            if !decoded.is_empty() {
                full_text = decoded;
            }
        }
        if !full_text.trim().is_empty() {
            lines.push(LyricLine { start_ms, end_ms, text: full_text, words, translation });
        }
    }
    lines.sort_by_key(|l| l.start_ms);
    finalize_end_times(&mut lines);
    ParsedLyrics { lines }
}

fn xml_attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let needle = format!("{name}=");
    let idx = attrs.find(&needle)?;
    let rest = &attrs[idx + needle.len()..];
    let quote = rest.chars().next().filter(|&c| c == '"' || c == '\'')?;
    let val = &rest[1..];
    let end = val.find(quote)?;
    Some(&val[..end])
}

fn parse_ttml_time_ms(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Some(sec_s) = s.strip_suffix('s') {
        let secs: f64 = sec_s.parse().ok()?;
        return Some((secs * 1000.0).round() as i64);
    }
    let parts: Vec<&str> = s.split(':').collect();
    match parts.len() {
        2 => parse_timestamp_ms(s),
        3 => {
            let h: i64 = parts[0].parse().ok()?;
            let rest = parse_timestamp_ms(&format!("{}:{}", parts[1], parts[2]))?;
            Some(h * 3_600_000 + rest)
        }
        _ => None,
    }
}

fn strip_xml_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for ch in s.chars() {
        match ch {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(ch),
            _ => {}
        }
    }
    out
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_word_by_word_spl_with_gaps_and_translation() {
        let spl = "[00:01.000]<00:01.000>第<00:01.400><00:01.500>一<00:02.000>句[00:03.000]\n[00:01.000]First line\n[00:04.000]Plain timed line";
        let parsed = parse_spl(spl);
        assert_eq!(parsed.lines.len(), 2);
        let l0 = &parsed.lines[0];
        assert_eq!(l0.start_ms, 1000);
        assert_eq!(l0.end_ms, 3000);
        assert_eq!(l0.text, "第一句");
        assert_eq!(l0.translation.as_deref(), Some("First line"));
        assert_eq!(l0.words.len(), 3);
        assert_eq!((l0.words[0].start_ms, l0.words[0].end_ms, l0.words[0].text.as_str()), (1000, 1400, "第"));
        assert_eq!((l0.words[1].start_ms, l0.words[1].end_ms, l0.words[1].text.as_str()), (1500, 2000, "一"));
        assert_eq!((l0.words[2].start_ms, l0.words[2].end_ms, l0.words[2].text.as_str()), (2000, 3000, "句"));
        assert_eq!(&l0.text[l0.words[1].range.0..l0.words[1].range.1], "一");

        let l1 = &parsed.lines[1];
        assert_eq!(l1.start_ms, 4000);
        assert_eq!(l1.text, "Plain timed line");
        assert!(l1.words.is_empty());
    }

    #[test]
    fn snapshot_and_playback_follow_local_api_v1_semantics() {
        let mut st = SpwLyricsState::default();
        let snap = r#"{
            "protocolVersion": 1,
            "sessionId": "s1",
            "revision": 2,
            "trackRevision": 1,
            "active": true,
            "identity": { "trackKey": "k1" },
            "track": { "title": "Song", "artist": "Singer", "durationMs": 120000 },
            "playback": { "state": "playing", "playing": true, "positionMs": 1000, "playbackRate": 1.0, "sampledAtMs": 10000 },
            "lyrics": {
                "available": true,
                "status": "ready",
                "spl": "[00:01.000]<00:01.000>He<00:01.500>llo[00:02.000]\n[00:05.000]Next",
                "offsetMs": 200
            }
        }"#;
        assert!(st.apply_snapshot(snap, true));
        // At epoch 10400 -> pos 1400 -> effective 1200ms (offset +200 delays lyrics).
        assert_eq!(st.effective_time_ms(10_400), 1200);
        let (idx, line, t) = st.active_line(10_400).unwrap();
        assert_eq!((idx, line.text.as_str(), t), (0, "Hello", 1200));

        // Older snapshot in same session is ignored.
        let stale = snap.replace("\"revision\": 2", "\"revision\": 1");
        assert!(!st.apply_snapshot(&stale, false));

        // Playback update with matching revision advances position.
        let pb = r#"{
            "sessionId": "s1",
            "revision": 2,
            "trackRevision": 1,
            "playbackRevision": 3,
            "state": "paused",
            "playing": false,
            "positionMs": 5500,
            "playbackRate": 1.0,
            "durationMs": 120000,
            "sampledAtMs": 20000
        }"#;
        assert!(st.apply_playback(pb));
        assert!(!st.playing);
        assert_eq!(st.effective_time_ms(99_999), 5300);
        assert_eq!(st.active_line(99_999).unwrap().0, 1);

        // Stale playbackRevision is ignored.
        let old_pb = pb.replace("\"playbackRevision\": 3", "\"playbackRevision\": 2");
        assert!(!st.apply_playback(&old_pb));
    }

    #[test]
    fn parses_ttml_fallback() {
        let xml = r#"<tt><body><div><p begin="00:01.000" end="00:03.000"><span begin="00:01.000" end="00:01.500">Ni</span><span begin="00:01.500" end="00:02.500">Hao</span><span ttm:role="x-translation">Hello</span></p></div></body></tt>"#;
        let parsed = parse_ttml(xml);
        assert_eq!(parsed.lines.len(), 1);
        assert_eq!(parsed.lines[0].text, "NiHao");
        assert_eq!(parsed.lines[0].words.len(), 2);
        assert_eq!(parsed.lines[0].translation.as_deref(), Some("Hello"));
    }
}
