//! Speech for the eyes: which sound is made when, and what the mouth does then. Text alone gets natural
//! durations; with a recording the sounds are found in it.

mod english;
mod listen;
mod phonetic;

pub use listen::*;

use genga_core::*;

/// What a sound looks like and how long it takes.
#[derive(Clone, Copy, Debug)]
pub struct Sound {
    pub name: &'static str,
    pub vowel: bool,
    /// the mouth: aa ih ou ee oh
    pub mouth: [f32; 5],
    /// for gliding vowels: where they end
    pub glide: Option<[f32; 5]>,
    /// how much of its own shape it insists on against the vowel after it
    pub own: f32,
    /// seconds
    pub length: f32,
    /// in a recording: loudness in dB under the vowels, hiss 0..1, how open, how far front (both around 0)
    pub heard: [f32; 4],
}
const SHUT: [f32; 5] = [0.0; 5];
macro_rules! sounds {
    ($($n:literal $v:literal [$($m:expr),*] $g:expr, $own:expr, $len:expr, [$($h:expr),*];)*) => {
        &[$(Sound { name: $n, vowel: $v == 1, mouth: [$($m),*], glide: $g, own: $own, length: $len, heard: [$($h),*] }),*]
    };
}
pub const SOUNDS: &[Sound] = sounds! {
    "SIL" 0 [0.0, 0.0, 0.0, 0.0, 0.0] None, 1.0, 0.1, [-45.0, 0.2, 0.0, 0.0];
    "AA" 1 [0.95, 0.0, 0.0, 0.0, 0.0] None, 1.0, 0.13, [1.0, 0.02, 1.2, -0.6];
    "AE" 1 [0.68, 0.0, 0.0, 0.42, 0.0] None, 1.0, 0.13, [0.0, 0.04, 1.0, 0.5];
    "AH" 1 [0.52, 0.0, 0.0, 0.1, 0.0] None, 1.0, 0.075, [-2.0, 0.03, 0.4, -0.1];
    "AO" 1 [0.25, 0.0, 0.0, 0.0, 0.72] None, 1.0, 0.13, [0.0, 0.01, 0.6, -1.0];
    "AW" 1 [0.92, 0.0, 0.0, 0.0, 0.0] Some([0.05, 0.0, 0.68, 0.0, 0.1]), 1.0, 0.16, [0.0, 0.02, 0.8, -0.7];
    "AY" 1 [0.92, 0.0, 0.0, 0.0, 0.0] Some([0.1, 0.5, 0.0, 0.1, 0.0]), 1.0, 0.16, [0.0, 0.03, 0.8, 0.2];
    "EH" 1 [0.12, 0.0, 0.0, 0.72, 0.0] None, 1.0, 0.1, [-1.0, 0.04, 0.4, 0.6];
    "ER" 1 [0.12, 0.0, 0.3, 0.2, 0.0] None, 1.0, 0.11, [-3.0, 0.03, -0.1, 0.1];
    "EY" 1 [0.0, 0.0, 0.0, 0.8, 0.0] Some([0.0, 0.55, 0.0, 0.2, 0.0]), 1.0, 0.13, [-1.0, 0.05, -0.3, 0.9];
    "IH" 1 [0.0, 0.55, 0.0, 0.1, 0.0] None, 1.0, 0.075, [-3.0, 0.05, -0.5, 0.8];
    "IY" 1 [0.0, 0.85, 0.0, 0.0, 0.0] None, 1.0, 0.11, [-3.0, 0.08, -1.1, 1.3];
    "OW" 1 [0.0, 0.0, 0.0, 0.0, 0.85] Some([0.0, 0.0, 0.6, 0.0, 0.2]), 1.0, 0.14, [-1.0, 0.01, 0.0, -1.0];
    "OY" 1 [0.0, 0.0, 0.0, 0.0, 0.85] Some([0.0, 0.5, 0.0, 0.1, 0.0]), 1.0, 0.17, [-1.0, 0.02, 0.0, -0.3];
    "UH" 1 [0.08, 0.0, 0.55, 0.0, 0.0] None, 1.0, 0.075, [-3.0, 0.01, -0.4, -0.6];
    "UW" 1 [0.0, 0.0, 0.88, 0.0, 0.0] None, 1.0, 0.12, [-4.0, 0.01, -1.0, -0.6];
    "P" 0 [0.0, 0.0, 0.0, 0.0, 0.0] None, 1.0, 0.085, [-28.0, 0.2, 0.0, 0.0];
    "B" 0 [0.0, 0.0, 0.0, 0.0, 0.0] None, 1.0, 0.075, [-20.0, 0.05, -1.0, -0.4];
    "M" 0 [0.0, 0.0, 0.0, 0.0, 0.0] None, 1.0, 0.08, [-8.0, 0.02, -1.3, -0.4];
    "F" 0 [0.0, 0.14, 0.0, 0.05, 0.0] None, 0.85, 0.09, [-20.0, 0.5, 0.0, 0.0];
    "V" 0 [0.0, 0.14, 0.0, 0.05, 0.0] None, 0.85, 0.06, [-12.0, 0.15, -0.8, 0.0];
    "TH" 0 [0.12, 0.2, 0.0, 0.0, 0.0] None, 0.5, 0.08, [-22.0, 0.45, 0.0, 0.0];
    "DH" 0 [0.12, 0.2, 0.0, 0.0, 0.0] None, 0.5, 0.045, [-10.0, 0.1, -0.8, 0.1];
    "T" 0 [0.05, 0.22, 0.0, 0.0, 0.0] None, 0.45, 0.07, [-24.0, 0.45, 0.0, 0.0];
    "D" 0 [0.05, 0.22, 0.0, 0.0, 0.0] None, 0.45, 0.055, [-18.0, 0.15, -0.8, 0.2];
    "N" 0 [0.05, 0.22, 0.0, 0.0, 0.0] None, 0.4, 0.065, [-7.0, 0.03, -1.2, 0.1];
    "S" 0 [0.0, 0.36, 0.0, 0.05, 0.0] None, 0.7, 0.1, [-14.0, 0.85, 0.0, 0.0];
    "Z" 0 [0.0, 0.36, 0.0, 0.05, 0.0] None, 0.7, 0.075, [-14.0, 0.6, -0.8, 0.2];
    "SH" 0 [0.0, 0.05, 0.4, 0.0, 0.0] None, 0.75, 0.1, [-12.0, 0.6, 0.0, 0.4];
    "ZH" 0 [0.0, 0.05, 0.4, 0.0, 0.0] None, 0.75, 0.07, [-12.0, 0.4, -0.8, 0.4];
    "CH" 0 [0.0, 0.05, 0.38, 0.0, 0.0] None, 0.7, 0.1, [-16.0, 0.6, 0.0, 0.4];
    "JH" 0 [0.0, 0.05, 0.36, 0.0, 0.0] None, 0.7, 0.075, [-16.0, 0.4, -0.8, 0.4];
    "K" 0 [0.18, 0.1, 0.0, 0.0, 0.0] None, 0.25, 0.08, [-24.0, 0.25, 0.0, 0.0];
    "G" 0 [0.18, 0.1, 0.0, 0.0, 0.0] None, 0.25, 0.06, [-18.0, 0.08, -0.8, 0.0];
    "NG" 0 [0.15, 0.15, 0.0, 0.0, 0.0] None, 0.3, 0.07, [-8.0, 0.02, -1.2, 0.0];
    "HH" 0 [0.3, 0.0, 0.0, 0.0, 0.0] None, 0.1, 0.05, [-18.0, 0.2, 0.2, 0.0];
    "L" 0 [0.15, 0.2, 0.0, 0.0, 0.0] None, 0.4, 0.06, [-6.0, 0.02, -0.5, -0.5];
    "R" 0 [0.0, 0.0, 0.32, 0.05, 0.0] None, 0.45, 0.06, [-6.0, 0.02, -0.5, -0.4];
    "W" 0 [0.0, 0.0, 0.85, 0.0, 0.0] None, 0.85, 0.06, [-8.0, 0.01, -0.8, -1.2];
    "Y" 0 [0.0, 0.5, 0.0, 0.0, 0.0] None, 0.6, 0.05, [-7.0, 0.05, -1.0, 1.1];
};
impl Sound {
    pub fn of(name: &str) -> &'static Sound {
        SOUNDS.iter().find(|s| s.name == name).unwrap_or(&SOUNDS[0])
    }
    /// The lips touch.
    pub fn shut(&self) -> bool {
        ["P", "B", "M"].contains(&self.name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language { English, Hindi, Japanese, Other }
impl Language {
    pub fn parse(s: &str) -> Result<Language> {
        Ok(match &*s.to_lowercase() {
            "en" | "english" => Language::English,
            "hi" | "hindi" | "hinglish" | "ur" | "urdu" => Language::Hindi,
            "ja" | "jp" | "japanese" => Language::Japanese,
            "other" | "es" | "it" | "de" | "fr" | "pt" | "id" | "latin" => Language::Other,
            _ => return Err(Error::not_found("language", s, ["en", "hi", "ja", "other"])),
        })
    }
    /// Hindi in Latin letters is told by its small words.
    pub fn guess(text: &str) -> Language {
        if text.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c)) { return Language::Hindi }
        if text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)) { return Language::Japanese }
        const SMALL: &[&str] = &["hai", "hain", "nahi", "nahin", "kya", "kyun", "kyu", "mein", "main", "tum", "aap", "hum", "mera", "meri", "tera", "teri", "tumhara", "ka", "ki", "ko", "ke", "se", "aur", "bhi", "toh", "yeh", "woh", "kaise", "kahan", "kab", "accha", "acha", "haan", "bahut", "kuch", "raha", "rahi", "rahe", "gaya", "karo", "chalo", "arre", "yaar", "mat", "abhi", "phir"];
        let words: Vec<String> = text.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).map(|w| w.to_lowercase()).collect();
        let n = words.iter().filter(|w| SMALL.contains(&&***w)).count();
        if n * 4 >= words.len().max(1) && n > 0 { Language::Hindi } else { Language::English }
    }
}

/// One sound of a line at its time, seconds.
#[derive(Clone, Copy, Debug)]
pub struct Phone {
    pub sound: &'static Sound,
    pub start: f32,
    pub end: f32,
    /// index of the word
    pub word: usize,
    /// 0.6 (swallowed) .. 1 (stressed)
    pub weight: f32,
}
#[derive(Clone, Debug)]
pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
    /// how much it matters: 0 small words .. 1 the one the sentence is about
    pub stress: f32,
    /// what stands after it: ',' '.' '?' '!' or ' '
    pub after: char,
    /// where it stands in the text, bytes, with what follows it
    pub from: usize,
    pub to: usize,
    sounds: Vec<&'static Sound>,
}
#[derive(Clone, Debug, Default)]
pub struct Line {
    pub phones: Vec<Phone>,
    pub words: Vec<Word>,
    pub length: f32,
}

const LITTLE: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "of", "to", "in", "on", "at", "for", "from", "with", "is", "are", "was", "were", "be", "been", "am", "it", "its", "he", "she", "we", "you", "i", "they", "them", "his", "her", "my", "your", "our", "their", "this", "that", "as", "if", "so", "do", "does", "did", "have", "has", "had", "will", "would", "can", "could", "should", "there", "here", "me", "him", "us", "by", "just", "i'm", "it's", "don't",
    "hai", "hain", "ka", "ki", "ke", "ko", "se", "mein", "par", "bhi", "hi", "to", "toh", "aur", "ho", "tha", "thi", "the", "ne", "main", "tum", "aap", "yeh", "woh", "है", "हैं", "का", "की", "के", "को", "से", "में", "पर", "भी", "ही", "तो", "और", "हो", "था", "थी", "ने", "मैं", "तुम", "आप", "यह", "वह", "ये", "वो",
];

/// Split a line into words with their sounds. `*word*` or CAPITALS are said with weight; `...` and `-` are pauses;
/// what stands in (brackets) is not said.
pub fn read(text: &str, language: Language) -> Vec<Word> {
    let mut said: Vec<(usize, char)> = vec![];
    let mut depth = 0;
    for (i, c) in text.char_indices() {
        match c { '(' | '[' => depth += 1, ')' | ']' => depth = (depth - 1).max(0), c if depth == 0 => said.push((i, match c { '’' | '‘' => '\'', '…' => '.', c => c })), _ => {} }
    }
    let mut words: Vec<Word> = vec![];
    let shouting = said.iter().filter(|c| c.1.is_alphabetic()).all(|c| !c.1.is_lowercase());
    let kana = |c: char| ('\u{3040}'..='\u{30ff}').contains(&c);
    let mut chunk = String::new();
    let mut star = false;
    let flush = |chunk: &mut String, star: bool, from: usize, to: usize, words: &mut Vec<Word>| {
        let w = std::mem::take(chunk);
        let w = w.trim_matches('\'');
        if w.is_empty() { return }
        let mut push = |text: &str, stress: Option<f32>| {
            let low = text.to_lowercase();
            let names: Vec<&'static str> = if text.chars().any(kana) { phonetic::kana(text) } else if text.chars().any(|c| ('\u{900}'..='\u{97f}').contains(&c)) { phonetic::devanagari(text) } else {
                match language { Language::English => english::sounds(&low), Language::Hindi => phonetic::hindi(text), _ => phonetic::latin(text) }
            };
            let sounds: Vec<&'static Sound> = names.into_iter().map(Sound::of).collect();
            if sounds.is_empty() { return }
            let stress = stress.unwrap_or(if LITTLE.contains(&&*low) { 0.0 } else { (0.35 + 0.05 * sounds.len() as f32).min(0.7) });
            words.push(Word { text: text.into(), start: 0.0, end: 0.0, stress, after: ' ', from, to, sounds });
        };
        if w.chars().all(|c| c.is_ascii_digit()) {
            english::number(w.parse().unwrap_or(0)).split(' ').for_each(|x| push(x, Some(0.6)));
        } else {
            let loud = star || (!shouting && w.chars().count() > 1 && w.chars().any(|c| c.is_alphabetic()) && w.chars().all(|c| !c.is_lowercase()) && w.is_ascii());
            push(w, loud.then_some(1.0));
        }
    };
    let digit = |c: char| match c { '०'..='९' => char::from(b'0' + (c as u32 - 0x966) as u8), c => c };
    let mut from = 0;
    for (i, c) in said.iter().map(|(i, c)| (*i, digit(*c))) {
        if chunk.is_empty() { from = i }
        if c.is_alphanumeric() || c == '\'' || ('\u{900}'..='\u{963}').contains(&c) || c == 'ー' {
            chunk.push(c);
            continue;
        }
        flush(&mut chunk, star, from, i, &mut words);
        if !c.is_whitespace() { if let Some(w) = words.last_mut() { w.to = w.to.max(i + text[i..].chars().next().map_or(1, char::len_utf8)) } }
        match c {
            '*' => star = !star,
            ',' | ';' | ':' | '—' | '–' | '、' => if let Some(w) = words.last_mut() { if w.after == ' ' { w.after = ',' } },
            '.' | '।' | '。' | '\n' => if let Some(w) = words.last_mut() { w.after = match w.after { '.' | '~' => '~', '?' | '!' => w.after, _ => '.' } },
            '?' | '？' => if let Some(w) = words.last_mut() { w.after = '?' },
            '!' | '！' => if let Some(w) = words.last_mut() { if w.after != '?' { w.after = '!' } },
            _ => {}
        }
    }
    flush(&mut chunk, star, from, text.len(), &mut words);
    // the last word that matters carries the sentence
    let mut last: Option<usize> = None;
    for i in 0..words.len() {
        if words[i].stress > 0.0 { last = Some(i) }
        if words[i].after != ' ' && words[i].after != ',' || i + 1 == words.len() {
            if let Some(l) = last.take() { words[l].stress = (words[l].stress + 0.3).min(1.0) }
        }
    }
    words
}
/// The pause after a word, seconds.
fn pause(after: char) -> f32 {
    match after { ',' => 0.2, '.' => 0.4, '?' | '!' => 0.42, '~' => 0.62, _ => 0.0 }
}
/// How long each sound of the words would take in natural speech.
fn lengths(words: &[Word]) -> Vec<Phone> {
    let mut v = vec![];
    for (i, w) in words.iter().enumerate() {
        // the first full vowel is the stressed one
        let main = w.sounds.iter().position(|s| s.vowel && s.name != "AH").or(w.sounds.iter().position(|s| s.vowel));
        let last = w.sounds.iter().rposition(|s| s.vowel);
        for (k, s) in w.sounds.iter().enumerate() {
            let mut t = s.length * if s.vowel { if Some(k) == main { 0.85 + 0.45 * w.stress } else { 0.75 } } else { 0.9 };
            // the end of a phrase is drawn out
            if w.after != ' ' && Some(k) >= last { t *= 1.35 }
            let weight = if s.vowel && Some(k) == main { 0.78 + 0.22 * w.stress } else { 0.7 };
            v.push(Phone { sound: s, start: 0.0, end: t, word: i, weight });
        }
        let p = pause(w.after);
        if p > 0.0 && i + 1 < words.len() { v.push(Phone { sound: &SOUNDS[0], start: 0.0, end: p, word: i, weight: 1.0 }) }
    }
    v
}
/// Say a text in natural time. `speed` 1 = calm film dialogue.
pub fn speak(words: Vec<Word>, speed: f32) -> Line {
    let mut phones = lengths(&words);
    let mut t = 0.0;
    for p in &mut phones {
        let l = p.end / speed;
        (p.start, p.end) = (t, t + l);
        t += l;
    }
    finish(phones, words, t)
}
fn finish(phones: Vec<Phone>, mut words: Vec<Word>, length: f32) -> Line {
    for (i, w) in words.iter_mut().enumerate() {
        let own = || phones.iter().filter(|p| p.word == i && p.sound.name != "SIL");
        w.start = own().map(|p| p.start).fold(f32::MAX, f32::min);
        w.end = own().map(|p| p.end).fold(0.0, f32::max);
    }
    Line { phones, words, length }
}

/// A line in pieces short enough to read: (text, start, end), seconds.
pub fn pieces(text: &str, line: &Line, longest: usize) -> Vec<(String, f32, f32)> {
    let clean = |s: &str| s.replace('*', "").split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = vec![];
    let mut first = 0;
    for i in 0..line.words.len() {
        let long = |to: usize| text[line.words[first].from..to].chars().count();
        let w = &line.words[i];
        let next = line.words.get(i + 1);
        let sentence = w.after != ' ' && w.after != ',' && long(w.to) * 5 > longest * 2;
        let full = next.is_some_and(|n| long(n.to) > longest) || (w.after == ',' && long(w.to) * 3 > longest * 2);
        if next.is_none() || sentence || full {
            let a = if first == 0 { 0 } else { line.words[first].from };
            let z = next.map_or(text.len(), |n| n.from.min(w.to.max(w.from)).max(w.to));
            out.push((clean(&text[a..z]), line.words[first].start, next.map_or(line.length, |n| n.start)));
            first = i + 1;
        }
    }
    // a word alone at the end goes with the piece before
    if out.len() > 1 && out.last().is_some_and(|p| p.0.chars().count() < 8) {
        let l = out.pop().unwrap();
        let b = out.last_mut().unwrap();
        b.0 = format!("{} {}", b.0, l.0);
        b.2 = l.2;
    }
    out
}

/// The five mouth shapes of VRM, in the order used here.
pub const MOUTHS: [&str; 5] = ["aa", "ih", "ou", "ee", "oh"];

/// Keys of the mouth: (frame from the start of the line, weights). The mouth is a little ahead of the sound, closes
/// for every m, b and p, and does not try to show every consonant.
pub fn mouth(line: &Line, fps: f32, strength: f32) -> Vec<(f32, [f32; 5])> {
    struct Goal { t: f32, v: [f32; 5], rank: u8 }
    let mut goals: Vec<Goal> = vec![Goal { t: -0.06, v: SHUT, rank: 3 }];
    let mix = |a: [f32; 5], b: [f32; 5], t: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
    for (i, p) in line.phones.iter().enumerate() {
        let s = p.sound;
        let (a, l) = (p.start, p.end - p.start);
        if s.name == "SIL" {
            if l > 0.13 { goals.extend([Goal { t: a + 0.07, v: SHUT, rank: 3 }, Goal { t: p.end - 0.05, v: SHUT, rank: 3 }]) }
            continue;
        }
        if s.shut() {
            goals.push(Goal { t: a + 0.3 * l, v: SHUT, rank: 3 });
            goals.push(Goal { t: a + 0.75 * l, v: SHUT, rank: 3 });
            continue;
        }
        let k = p.weight;
        if s.vowel {
            let v = s.mouth.map(|x| x * k);
            match s.glide {
                Some(g) => goals.extend([Goal { t: a + 0.3 * l, v, rank: 2 }, Goal { t: a + 0.85 * l, v: g.map(|x| x * k), rank: 1 }]),
                None => goals.push(Goal { t: a + 0.45 * l, v, rank: 2 }),
            }
            if l > 0.16 && s.glide.is_none() { goals.push(Goal { t: a + 0.8 * l, v: v.map(|x| x * 0.85), rank: 1 }) }
        } else {
            // a consonant looks half like the vowel that comes
            let next = line.phones[i + 1..].iter().take(3).find(|n| n.sound.vowel || n.sound.name == "SIL").map_or(SHUT, |n| n.sound.mouth.map(|x| x * 0.45));
            goals.push(Goal { t: a + 0.5 * l, v: mix(next, s.mouth, s.own), rank: 0 });
        }
    }
    goals.push(Goal { t: line.length + 0.06, v: SHUT, rank: 3 });
    // one goal per frame, the important ones first; a mouth needs two frames for a new shape
    let mut out: Vec<(f32, [f32; 5], u8)> = vec![];
    let lead = 0.045;
    for g in goals {
        let f = ((g.t - lead) * fps).round();
        let near = 1.5 * (fps / 24.0).max(0.7);
        match out.last_mut() {
            Some(l) if f <= l.0 => { if g.rank > l.2 { *l = (l.0, g.v, g.rank) } }
            Some(l) if f - l.0 < near && g.rank < l.2 && g.rank < 2 => {}
            Some(l) if f - l.0 < near && g.rank > l.2 && l.2 < 2 => { *l = (f, g.v, g.rank) }
            _ => out.push((f, g.v, g.rank)),
        }
    }
    out.into_iter().map(|(f, v, _)| (f, v.map(|x| (x * strength).clamp(0.0, 1.0)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_line_in_natural_time() {
        let w = read("Wait! I never said that, *Priya*... Did I?", Language::English);
        assert_eq!(w.iter().map(|w| &*w.text).collect::<Vec<_>>(), ["Wait", "I", "never", "said", "that", "Priya", "Did", "I"]);
        assert_eq!(w.iter().map(|w| w.after).collect::<String>(), "!   ,~ ?");
        assert_eq!(w[5].stress, 1.0);
        let l = speak(w, 1.0);
        assert!((2.4..5.0).contains(&l.length), "{}", l.length);
        assert!(l.phones.windows(2).all(|p| (p[0].end - p[1].start).abs() < 1e-4));
        // about 150 words a minute
        let l = speak(read("The train to the mountains leaves in ten minutes, and nobody told me that the station is closed today.", Language::English), 1.0);
        let rate = l.words.len() as f32 / l.length;
        assert!((2.2..3.8).contains(&rate), "{rate} words a second");
    }
    #[test]
    fn lips_close_and_vowels_open() {
        let l = speak(read("Mama, papa, baby.", Language::English), 1.0);
        let m = mouth(&l, 24.0, 1.0);
        assert!(m.windows(2).all(|w| w[0].0 < w[1].0));
        for p in l.phones.iter().filter(|p| p.sound.shut()) {
            let (a, b) = ((p.start * 24.0) - 2.0, p.end * 24.0 + 0.5);
            assert!(m.iter().any(|k| k.0 >= a && k.0 <= b && k.1 == SHUT), "no closed mouth at {}", p.start);
        }
        assert!(m.iter().filter(|k| k.1[0] > 0.5).count() >= 2);
    }
    #[test]
    fn subtitles_in_pieces() {
        let t = "Wait. The *train* to the mountains leaves in ten minutes, and nobody told me that the station is closed today (sighs). मैं जा रहा हूँ।";
        let l = speak(read(t, Language::English), 1.0);
        let p = pieces(t, &l, 60);
        assert!(p.len() >= 3 && p.iter().all(|p| p.0.chars().count() <= 75 && p.2 > p.1), "{p:?}");
        assert!(p[0].0.starts_with("Wait. The train to") && p.last().unwrap().0.ends_with("हूँ।"), "{p:?}");
        assert_eq!(p.iter().map(|p| &*p.0).collect::<Vec<_>>().join(" "), t.replace('*', ""));
    }
    #[test]
    fn languages_are_told_apart() {
        assert_eq!(Language::guess("Tum kahan ja rahe ho?"), Language::Hindi);
        assert_eq!(Language::guess("मैं घर जा रहा हूँ"), Language::Hindi);
        assert_eq!(Language::guess("Where are you going to?"), Language::English);
        assert_eq!(Language::guess("ありがとう"), Language::Japanese);
        for t in ["", "...", "?!", "(laughs)", "🎉", "x", "A1 B2 3000000000000", "मैं 25 साल का हूँ।"] {
            let l = speak(read(t, Language::guess(t)), 1.0);
            mouth(&l, 24.0, 1.0);
        }
    }
}
