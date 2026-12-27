//! Subtitle files: SubRip (.srt) and WebVTT (.vtt).

use genga_core::{Error, Result};

/// One line of dialogue. Times in seconds from the start of the film.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    /// may hold `<i>`, `<b>` and line breaks
    pub text: String,
    /// WebVTT `<v Name>`, or "NAME:" is left in the text
    pub speaker: String,
    /// shown at the top of the picture
    pub top: bool,
}

/// Reads both formats, with the usual damage: BOM, any line ends, missing numbers, stray blank lines.
/// UTF-8, UTF-16 and Windows-1252 files.
pub fn read(bytes: &[u8]) -> Result<Vec<Cue>> {
    let text = decode(bytes);
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end()).collect();
    let is_time: Vec<usize> = (0..lines.len()).filter(|i| times(lines[*i]).is_some()).collect();
    let mut out = vec![];
    for (k, &i) in is_time.iter().enumerate() {
        let (start, end, settings) = times(lines[i]).unwrap();
        let stop = is_time.get(k + 1).copied().unwrap_or(lines.len());
        let mut body = &lines[i + 1..stop];
        // the next cue's number or name stands right above its time, after a blank line
        if k + 1 < is_time.len() {
            if let [rest @ .., blank, _] = body {
                if blank.trim().is_empty() && !body.last().unwrap().trim().is_empty() {
                    body = rest;
                }
            } else if body.len() == 1 && body[0].trim().bytes().all(|b| b.is_ascii_digit()) {
                body = &[];
            }
        }
        // WebVTT blocks that are not dialogue
        let len = (0..body.len()).find(|j| body[*j].trim().is_empty() && body.get(j + 1).is_some_and(|l| ["NOTE", "STYLE", "REGION"].iter().any(|k| l.starts_with(k)))).unwrap_or(body.len());
        let raw = body[..len].join("\n");
        let raw = raw.trim();
        let mut c = Cue { start, end: end.max(start), ..Default::default() };
        c.text = clean(raw, &mut c.speaker);
        c.top = [7, 8, 9].iter().any(|n| raw.contains(&format!("{{\\an{n}}}"))) || settings.split_whitespace().any(|s| s.strip_prefix("line:").is_some_and(|v| v.trim_end_matches('%').split(',').next().and_then(|v| v.trim_end_matches('%').parse::<f32>().ok()).is_some_and(|n| (0.0..40.0).contains(&n) && (v.contains('%') || n < 6.0))));
        if !c.text.is_empty() {
            out.push(c);
        }
    }
    if out.is_empty() {
        return Err(Error::invalid("no subtitles found; expected .srt or .vtt with lines like \"00:00:01,000 --> 00:00:03,500\""));
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok(out)
}
fn decode(b: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    match b {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => {
            let b = b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b);
            match std::str::from_utf8(b) {
                Ok(s) => s.replace("\r\n", "\n").replace('\r', "\n"),
                Err(_) => {
                    // Windows-1252 differs from Latin-1 only here
                    const HIGH: [char; 32] = ['€', ' ', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', ' ', 'Ž', ' ', ' ', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', ' ', 'ž', 'Ÿ'];
                    b.iter().map(|c| if (0x80..0xa0).contains(c) { HIGH[*c as usize - 0x80] } else { *c as char }).collect()
                }
            }
        }
    }
}
/// "00:01:02,500 --> 00:01:04.000 line:10%"
fn times(l: &str) -> Option<(f64, f64, &str)> {
    let (a, b) = l.split_once("-->")?;
    let b = b.trim();
    let (b, rest) = b.split_once(char::is_whitespace).unwrap_or((b, ""));
    Some((time(a)?, time(b)?, rest))
}
fn time(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    parts.iter().try_fold(0.0, |t, p| Some(t * 60.0 + p.trim().parse::<f64>().ok().filter(|v| *v >= 0.0)?))
}
fn clean(raw: &str, speaker: &mut String) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let end = match c {
            '<' => rest.find('>'),
            '{' if rest.starts_with("{\\") => rest.find('}'),
            _ => None,
        };
        let Some(end) = end else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        };
        let tag = &rest[..end + 1];
        let name = tag.trim_start_matches(['<', '/']).trim_end_matches('>').to_lowercase();
        if matches!(&*name, "i" | "b") {
            out.push_str(&tag.to_lowercase());
        } else if let Some(v) = tag.strip_prefix("<v").filter(|v| v.starts_with(['.', ' '])) {
            if let Some((_, n)) = v.trim_end_matches('>').split_once(' ') {
                if speaker.is_empty() {
                    *speaker = n.trim().into();
                }
            }
        }
        rest = &rest[end + 1..];
    }
    for (a, b) in [("&lt;", "<"), ("&gt;", ">"), ("&nbsp;", "\u{a0}"), ("&lrm;", "\u{200e}"), ("&rlm;", "\u{200f}"), ("&amp;", "&")] {
        out = out.replace(a, b);
    }
    out.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

pub fn to_srt(cues: &[Cue]) -> String {
    let mut s = String::new();
    for (i, c) in cues.iter().enumerate() {
        let who = if c.speaker.is_empty() { String::new() } else { format!("{}: ", c.speaker) };
        s += &format!("{}\n{} --> {}\n{}{who}{}\n\n", i + 1, stamp(c.start, ','), stamp(c.end, ','), if c.top { "{\\an8}" } else { "" }, body(&c.text));
    }
    s
}
pub fn to_vtt(cues: &[Cue]) -> String {
    let mut s = String::from("WEBVTT\n\n");
    for c in cues {
        let text = body(&c.text).replace('&', "&amp;");
        // everything that is not one of our two styles
        let text = text.replace('<', "&lt;").replace('>', "&gt;");
        let text = ["i", "b"].iter().fold(text, |t, k| t.replace(&format!("&lt;{k}&gt;"), &format!("<{k}>")).replace(&format!("&lt;/{k}&gt;"), &format!("</{k}>")));
        let who = if c.speaker.is_empty() { String::new() } else { format!("<v {}>", c.speaker.replace(['<', '>', '&'], "")) };
        s += &format!("{} --> {}{}\n{who}{text}\n\n", stamp(c.start, '.'), stamp(c.end, '.'), if c.top { " line:5%" } else { "" });
    }
    s
}
/// A blank line would end the cue.
fn body(t: &str) -> String {
    t.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}
fn stamp(t: f64, point: char) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{point}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cue(start: f64, end: f64, text: &str) -> Cue {
        Cue { start, end, text: text.into(), ..Default::default() }
    }
    #[test]
    fn srt_as_found_in_the_wild() {
        let s = "\u{feff}1\r\n00:00:01,500 --> 00:00:03,000\r\nHello <font color=\"red\">there</font>,\r\n<I>you</I>\r\n\r\n2\r\n00:01:00,000 --> 00:01:02,250\r\n{\\an8}7 lucky\r\n\r\n\r\n3\r\n01:00:00.000 --> 01:00:01.000 X1:10\r\n2024\r\n";
        let c = read(s.as_bytes()).unwrap();
        assert_eq!(c, [cue(1.5, 3.0, "Hello there,\n<i>you</i>"), Cue { top: true, ..cue(60.0, 62.25, "7 lucky") }, cue(3600.0, 3601.0, "2024")]);
        assert!(read(b"nothing here").is_err());
        // Windows-1252
        assert_eq!(read(b"1\n00:00:01,000 --> 00:00:02,000\ncaf\xe9 \x93x\x94\n").unwrap()[0].text, "café “x”");
    }
    #[test]
    fn vtt_and_back() {
        let s = "WEBVTT - title\n\nSTYLE\n::cue { color: red }\n\nNOTE a comment\n\nintro\n00:01.000 --> 00:02.000 line:5% align:center\n<v Mira>I &amp; you &lt;3\n\nNOTE more\nof it\n\n00:03.000 --> 00:04.000\n<c.yellow>plain</c>\n";
        let c = read(s.as_bytes()).unwrap();
        assert_eq!(c, [Cue { speaker: "Mira".into(), top: true, ..cue(1.0, 2.0, "I & you <3") }, cue(3.0, 4.0, "plain")]);
        assert_eq!(read(to_vtt(&c).as_bytes()).unwrap(), c);
        let d = [cue(0.0, 1.2345, "a\n\nb"), Cue { top: true, ..cue(5025.678, 5026.0, "<b>c</b>") }];
        let back = read(to_srt(&d).as_bytes()).unwrap();
        assert_eq!(back, [cue(0.0, 1.235, "a\nb"), d[1].clone()]);
    }
}
