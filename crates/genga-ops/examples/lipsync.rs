//! Compares lip-sync with a recording whose sounds are known: `lipsync voice.wav truth.json "text"`.
//! truth.json: [{"p": SAPI phone number, "t": start, "d": length}, ...]
use genga_anime::speech::*;
use serde_json::Value;

const SAPI: [&str; 40] = ["AA", "AE", "AH", "AO", "AW", "AH", "AY", "B", "CH", "D", "DH", "EH", "ER", "EY", "F", "G", "HH", "IH", "IY", "JH", "K", "L", "M", "N", "NG", "OW", "OY", "P", "R", "S", "SH", "T", "TH", "UH", "UW", "V", "W", "Y", "Z", "ZH"];
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let audio = genga_video::Audio::load(&a[0]).unwrap().resampled(16000);
    let mono: Vec<f32> = audio.left.iter().zip(audio.right.iter()).map(|(a, b)| (a + b) / 2.0).collect();
    let truth: Vec<Value> = serde_json::from_str(std::fs::read_to_string(&a[1]).unwrap().trim_start_matches('\u{feff}')).unwrap();
    let truth: Vec<(f32, f32, &str)> = truth.iter().map(|v| {
        let p = v["p"].as_u64().unwrap() as usize;
        let t = v["t"].as_f64().unwrap() as f32;
        (t, t + v["d"].as_f64().unwrap() as f32, if p >= 10 { SAPI[p - 10] } else { "SIL" })
    }).collect();
    let t0 = std::time::Instant::now();
    let h = hear(&mono, 16000);
    let line = align(read(&a[2], Language::English), &h);
    let took = t0.elapsed();
    let free = guess(&h);
    let group = |n: &str| { let s = Sound::of(n); if n == "SIL" { "silent" } else if s.shut() { "shut" } else { let m = s.mouth; if m[0].max(m[3]) > 0.4 { "open" } else if m[2] + m[4] > 0.3 { "round" } else { "narrow" } } };
    let at = |l: &Line, t: f32| l.phones.iter().find(|p| p.start <= t && t < p.end).map_or("SIL", |p| p.sound.name);
    let real = |t: f32| truth.iter().rev().find(|p| p.0 <= t).map_or("SIL", |p| p.2);
    let n = (h.length * 100.0) as usize;
    let score = |l: &Line, near: f32| (0..n).filter(|i| { let t = *i as f32 / 100.0; [-near, 0.0, near].iter().any(|d| group(at(l, t + d)) == group(real(t))) }).count() as f32 / n as f32;
    // sounds against sounds, when both lists say the same
    let mine: Vec<&Phone> = line.phones.iter().filter(|p| p.sound.name != "SIL").collect();
    let theirs: Vec<_> = truth.iter().filter(|p| p.2 != "SIL").collect();
    let mut off: Vec<f32> = theirs.iter().filter_map(|t| mine.iter().filter(|m| m.sound.name == t.2).map(|m| m.start - t.0).min_by(|a, b| a.abs().total_cmp(&b.abs()))).collect();
    off.sort_by(|a, b| a.abs().total_cmp(&b.abs()));
    let lips: Vec<f32> = theirs.iter().filter(|t| Sound::of(t.2).shut()).map(|t| mine.iter().filter(|m| m.sound.shut()).map(|m| (m.start - t.0).abs()).fold(9.0, f32::min)).collect();
    println!("{} {:.1}s: with text {:.0}% of the time the right mouth ({:.0}% within 40 ms), sounds off by {:.0} ms (half of them), {:.0} ms (nine of ten); lip closures off by {:.0} ms at most; without text {:.0}% ({:.0}%); {:.0} ms to work out; {} of {} sounds",
        a[0].rsplit('/').next().unwrap(), h.length, 100.0 * score(&line, 0.0), 100.0 * score(&line, 0.04), 1e3 * off[off.len() / 2].abs(), 1e3 * off[off.len() * 9 / 10].abs(), 1e3 * lips.iter().fold(0.0f32, |a, b| a.max(*b)), 100.0 * score(&free, 0.0), 100.0 * score(&free, 0.04), took.as_secs_f32() * 1e3, mine.len(), theirs.len());
    if a.len() > 3 {
        println!("mine  {}", mine.iter().map(|p| format!("{}@{:.2}", p.sound.name, p.start)).collect::<Vec<_>>().join(" "));
        println!("truth {}", theirs.iter().map(|p| format!("{}@{:.2}", p.2, p.0)).collect::<Vec<_>>().join(" "));
    }
}
