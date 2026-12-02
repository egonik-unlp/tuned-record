//! Time-coded lyrics, timed from song t=0: LRC (`[mm:ss.xx] text`) or SRT subtitles.

pub struct Line {
    pub ms: i64,
    pub text: String,
    /// Word timings from enhanced LRC (`<mm:ss.xx>word`): start and text with its spacing.
    pub words: Vec<(i64, String)>,
}

/// Splits enhanced-LRC text into timed words; text before the first tag starts at `line_ms`.
fn split_words(text: &str, line_ms: i64) -> Vec<(i64, String)> {
    let mut words = Vec::new();
    let mut at = line_ms;
    let mut rest = text;
    loop {
        let (before, after) = match rest.find('<') {
            Some(i) => (&rest[..i], Some(&rest[i + 1..])),
            None => (rest, None),
        };
        if !before.trim().is_empty() {
            words.push((at, before.to_string()));
        }
        let Some(after) = after else { break };
        let Some(end) = after.find('>') else { break };
        if let Some(t) = parse_time(&after[..end]) {
            at = t;
        }
        rest = &after[end + 1..];
    }
    words
}

#[derive(Default)]
pub struct Lyrics {
    /// Sorted by time. Empty lines are kept: they mark instrumental gaps.
    pub lines: Vec<Line>,
}

/// `mm:ss`, `mm:ss.xx`, `mm:ss.xxx` or `mm:ss:xx` → milliseconds.
fn parse_time(tag: &str) -> Option<i64> {
    let (min, rest) = tag.split_once(':')?;
    let min: i64 = min.trim().parse().ok()?;
    let (sec, frac) = match rest.split_once(['.', ':']) {
        Some((s, f)) => (s, f),
        None => (rest, ""),
    };
    let sec: i64 = sec.trim().parse().ok()?;
    let frac_ms = if frac.is_empty() {
        0
    } else {
        let digits: String = frac.chars().take(3).collect();
        let v: i64 = digits.parse().ok()?;
        v * 10_i64.pow(3 - digits.len() as u32)
    };
    Some(min * 60_000 + sec * 1000 + frac_ms)
}

/// Parses LRC text. Lines may carry several timestamps; `[offset:±ms]` is honoured (positive
/// shows the lyrics earlier); other tags (`[ar:…]`, `[ti:…]`) are ignored.
pub fn parse_lrc(text: &str) -> Lyrics {
    let mut lines = Vec::new();
    let mut offset = 0i64;
    for raw in text.lines() {
        let mut rest = raw.trim().trim_start_matches('\u{feff}');
        let mut times = Vec::new();
        while let Some(tail) = rest.strip_prefix('[') {
            let Some(end) = tail.find(']') else { break };
            let tag = &tail[..end];
            if let Some(t) = parse_time(tag) {
                times.push(t);
            } else if let Some(o) = tag.strip_prefix("offset:") {
                offset = o.trim().parse().unwrap_or(0);
            }
            rest = &tail[end + 1..];
        }
        let timed = rest.contains('<');
        for t in times {
            let words = if timed {
                split_words(rest, t)
            } else {
                Vec::new()
            };
            let text = if timed {
                words.iter().map(|(_, w)| w.as_str()).collect::<String>()
            } else {
                rest.to_string()
            };
            lines.push(Line {
                ms: t,
                text: text.trim().to_string(),
                words,
            });
        }
    }
    for l in &mut lines {
        l.ms = (l.ms - offset).max(0);
        for (w, _) in &mut l.words {
            *w = (*w - offset).max(0);
        }
    }
    lines.sort_by_key(|l| l.ms);
    Lyrics { lines }
}

/// SRT time, `hh:mm:ss,mmm` (also `.` and no hours) → milliseconds.
fn parse_srt_time(t: &str) -> Option<i64> {
    let t = t.trim().replace(',', ".");
    let parts: Vec<&str> = t.split(':').collect();
    let (h, m, s) = match parts[..] {
        [h, m, s] => (h.parse::<i64>().ok()?, m, s),
        [m, s] => (0, m, s),
        _ => return None,
    };
    Some(h * 3_600_000 + parse_time(&format!("{m}:{s}"))?)
}

/// Strips `<i>`-style and `{\an8}`-style markup.
fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '<' | '{' => depth += 1,
            '>' | '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.trim().to_string()
}

/// Parses SRT text: each cue's lines are joined into one lyric line, and its end leaves a gap.
pub fn parse_srt(text: &str) -> Lyrics {
    let mut lines = Vec::new();
    let mut it = text.lines().peekable();
    while let Some(raw) = it.next() {
        let Some((a, b)) = raw.split_once("-->") else {
            continue;
        };
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(start), Some(end)) = (parse_srt_time(a), parse_srt_time(b)) else {
            continue;
        };
        let mut words = Vec::new();
        while let Some(l) = it.next_if(|l| !l.trim().is_empty()) {
            words.push(strip_tags(l));
        }
        lines.push(Line {
            ms: start,
            text: words.join(" "),
            words: Vec::new(),
        });
        lines.push(Line {
            ms: end,
            text: String::new(),
            words: Vec::new(),
        });
    }
    // Stable: a cue starting where the previous one ends wins over its end marker.
    lines.sort_by_key(|l| l.ms);
    Lyrics { lines }
}

/// LRC or SRT, told apart by the content.
pub fn parse(text: &str) -> Lyrics {
    if text.contains("-->") {
        parse_srt(text)
    } else {
        parse_lrc(text)
    }
}

impl Lyrics {
    /// The line being sung at `ms`: the last one that has started.
    pub fn index_at(&self, ms: i64) -> Option<usize> {
        self.lines.partition_point(|l| l.ms <= ms).checked_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc() {
        let l = parse_lrc(
            "[ti:Song]\n[offset:500]\n[00:12.00]Hello\n[00:10.5][01:00.25]Chorus line\n[00:14.000]\n",
        );
        let v: Vec<(i64, &str)> = l.lines.iter().map(|l| (l.ms, l.text.as_str())).collect();
        assert_eq!(
            v,
            [
                (10_000, "Chorus line"),
                (11_500, "Hello"),
                (13_500, ""),
                (59_750, "Chorus line")
            ]
        );
        assert_eq!(l.index_at(0), None);
        assert_eq!(l.index_at(11_600), Some(1));
        assert_eq!(l.index_at(99_000), Some(3));
    }

    #[test]
    fn parses_word_timings() {
        let l = parse("[00:21.68]<00:21.68>Yo <00:22.20>no <00:22.78>sé, <00:27.74>\n");
        assert_eq!(l.lines[0].text, "Yo no sé,");
        let w: Vec<(i64, &str)> = l.lines[0]
            .words
            .iter()
            .map(|(t, w)| (*t, w.as_str()))
            .collect();
        assert_eq!(w, [(21_680, "Yo "), (22_200, "no "), (22_780, "sé, ")]);
    }

    #[test]
    fn parses_srt() {
        let l = parse(
            "1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>Hello</i>\r\nthere\r\n\r\n2\r\n00:00:02,500 --> 00:01:03.000\r\nWorld\r\n",
        );
        let v: Vec<(i64, &str)> = l.lines.iter().map(|l| (l.ms, l.text.as_str())).collect();
        assert_eq!(
            v,
            [
                (1000, "Hello there"),
                (2500, ""),
                (2500, "World"),
                (63_000, "")
            ]
        );
        assert_eq!(l.lines[l.index_at(2500).unwrap()].text, "World");
    }
}
