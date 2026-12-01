//! A Stop is not always the end. When a user message or a background-task notice was already
//! queued, Claude Code starts a new turn right after the Stop. The session transcript shows that,
//! so a Stop waits a moment and reads it before anyone is told "Claude selesai".

use serde_json::Value;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

pub const TAIL_BYTES: usize = 1024 * 1024;

/// Milliseconds since the epoch for a transcript timestamp such as "2026-12-01T19:20:14.352Z".
pub fn parse_ts_ms(s: &str) -> Option<u64> {
    let b = s.as_bytes();
    let shape = b.len() >= 20
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b'T'
        && b[13] == b':'
        && b[16] == b':'
        && s.ends_with('Z');
    if !shape {
        return None;
    }
    let num = |r: std::ops::Range<usize>| s.get(r)?.parse::<u64>().ok();
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, se) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let ms = match &s[19..s.len() - 1] {
        "" => 0,
        frac => {
            let digits = frac.strip_prefix('.')?;
            if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
                return None;
            }
            let first3: String = digits.chars().chain("00".chars()).take(3).collect();
            first3.parse::<u64>().ok()?
        }
    };
    // Days since 1970-01-01 from the civil date (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y.checked_sub(1)? } else { y };
    let (era, yoe) = (y / 400, y % 400);
    let doy = (153 * ((mo + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = (era * 146_097 + doe).checked_sub(719_468)?;
    Some((days * 86_400 + h * 3_600 + mi * 60 + se) * 1_000 + ms)
}

fn field<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// Whether the session started a new turn after the Stop that happened at `stop_ms`.
/// `None` when the transcript tail does not show that Stop, for example in an unknown format.
pub fn resumed_after(tail: &str, stop_ms: u64) -> Option<bool> {
    let entries: Vec<Value> = tail
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let ours = entries.iter().rposition(|v| {
        field(v, "type") == Some("system")
            && field(v, "subtype") == Some("stop_hook_summary")
            && field(v, "timestamp")
                .and_then(parse_ts_ms)
                .is_some_and(|t| t <= stop_ms + 2_000)
    })?;
    Some(
        entries[ours + 1..]
            .iter()
            .any(|v| matches!(field(v, "type"), Some("user" | "assistant"))),
    )
}

/// The last `TAIL_BYTES` of the transcript. The first line may be cut, and is then skipped.
pub fn read_tail(path: &Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES as u64)))
        .ok()?;
    let mut buf = Vec::new();
    file.take(TAIL_BYTES as u64).read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOP_MS: u64 = 1_796_152_814_352; // 2026-12-01T19:20:14.352Z

    fn line(ts: &str, kind: &str, extra: &str) -> String {
        format!(r#"{{"timestamp":"{ts}","type":"{kind}"{extra}}}"#)
    }

    fn summary(ts: &str) -> String {
        line(ts, "system", r#","subtype":"stop_hook_summary""#)
    }

    #[test]
    fn parses_transcript_timestamps() {
        assert_eq!(parse_ts_ms("2026-12-01T19:20:14.352Z"), Some(STOP_MS));
        assert_eq!(parse_ts_ms("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(
            parse_ts_ms("2024-02-29T23:59:59.999Z"),
            Some(1_709_251_199_999)
        );
        assert_eq!(parse_ts_ms("2026-12-01T19:20:14Z"), Some(1_796_152_814_000));
        for bad in [
            "",
            "kemarin",
            "2026-13-01T00:00:00Z",
            "2026-12-01 19:20:14Z",
        ] {
            assert_eq!(parse_ts_ms(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_queued_message_that_starts_a_new_turn_counts_as_resumed() {
        // The real sequence from 1 Dec: a task notice was queued, the turn ended, the notice
        // started a new turn 25 ms after the stop summary.
        let tail = [
            line("2026-12-01T19:20:12.756Z", "queue-operation", ""),
            line("2026-12-01T19:20:14.314Z", "assistant", ""),
            summary("2026-12-01T19:20:14.352Z"),
            line("2026-12-01T19:20:14.370Z", "queue-operation", ""),
            line("2026-12-01T19:20:14.377Z", "user", ""),
            line("2026-12-01T19:20:14.483Z", "api-request", ""),
        ]
        .join("\n");
        assert_eq!(resumed_after(&tail, STOP_MS), Some(true));
    }

    #[test]
    fn a_quiet_session_after_the_stop_is_not_resumed() {
        let tail = [
            line("2026-12-01T19:20:14.314Z", "assistant", ""),
            summary("2026-12-01T19:20:14.352Z"),
            r#"{"type":"last-prompt"}"#.to_string(),
            r#"{"type":"ai-title"}"#.to_string(),
        ]
        .join("\n");
        assert_eq!(resumed_after(&tail, STOP_MS), Some(false));
    }

    #[test]
    fn the_summary_of_a_later_stop_is_not_mistaken_for_ours() {
        // Our stop, a resumed turn, then that turn's own stop 9 s later.
        let tail = [
            summary("2026-12-01T19:20:14.352Z"),
            line("2026-12-01T19:20:14.377Z", "user", ""),
            line("2026-12-01T19:20:23.718Z", "assistant", ""),
            summary("2026-12-01T19:20:23.734Z"),
        ]
        .join("\n");
        assert_eq!(resumed_after(&tail, STOP_MS), Some(true));
        // Seen from the later stop, nothing happened afterwards.
        assert_eq!(resumed_after(&tail, STOP_MS + 9_400), Some(false));
    }

    #[test]
    fn unknown_transcript_shapes_give_no_answer() {
        assert_eq!(resumed_after("", STOP_MS), None);
        assert_eq!(resumed_after("bukan json\n{potongan", STOP_MS), None);
        let only_later = summary("2026-12-01T19:30:00.000Z");
        assert_eq!(resumed_after(&only_later, STOP_MS), None);
    }

    #[test]
    fn reads_only_the_tail_of_a_long_file() {
        let dir = std::env::temp_dir().join(format!("kabar-settle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        let mut text = "x".repeat(2 * TAIL_BYTES);
        text.push('\n');
        text.push_str(&summary("2026-12-01T19:20:14.352Z"));
        text.push('\n');
        std::fs::write(&path, &text).unwrap();
        let tail = read_tail(&path).unwrap();
        assert!(tail.len() <= TAIL_BYTES);
        assert_eq!(resumed_after(&tail, STOP_MS), Some(false));
        assert!(read_tail(&dir.join("hilang.jsonl")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
