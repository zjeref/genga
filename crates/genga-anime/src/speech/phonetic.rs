//! Languages that are written as they are said: Hindi in Devanagari and in Latin letters, Japanese kana, and
//! everything else in Latin letters, roughly.

/// Sounds of a word in Devanagari, with the silent short a's left out.
pub fn devanagari(word: &str) -> Vec<&'static str> {
    struct Letter { say: &'static str, vowel: Option<&'static str>, nasal: Option<&'static str> }
    let mut l: Vec<Letter> = vec![];
    let consonant = |c: char| Some(match c {
'क' | 'ख' | '\u{958}' | '\u{959}' => "K", 'ग' | 'घ' | '\u{95a}' => "G", 'ङ' => "NG", 'च' | 'छ' => "CH", 'ज' | 'झ' => "JH", 'ञ' | 'ण' | 'न' | '\u{929}' => "N",
        'ट' | 'ठ' | 'त' | 'थ' => "T", 'ड' | 'ढ' | 'द' | 'ध' => "D", 'प' => "P", 'फ' | '\u{95e}' => "F", 'ब' | 'भ' => "B", 'म' => "M", 'य' | '\u{95f}' => "Y",
        'र' | '\u{931}' | '\u{95c}' | '\u{95d}' => "R", 'ल' | 'ळ' => "L", 'व' => "V", 'श' | 'ष' => "SH", 'स' => "S", 'ह' => "HH", '\u{95b}' => "Z", _ => return None,
    });
    let vowel = |c: char| Some(match c {
        'अ' => "AH", 'आ' | 'ा' => "AA", 'इ' | 'ि' => "IH", 'ई' | 'ी' => "IY", 'उ' | 'ु' => "UH", 'ऊ' | 'ू' => "UW", 'ए' | 'े' | 'ऎ' | 'ॆ' => "EY", 'ऐ' | 'ै' => "EH",
        'ओ' | 'ो' | 'ऒ' | 'ॊ' => "OW", 'औ' | 'ौ' | 'ऑ' | 'ॉ' => "AO", 'ऍ' | 'ॅ' => "EH", 'ऋ' | 'ृ' => "IH", _ => return None,
    });
    for c in word.chars() {
        if let Some(say) = consonant(c) {
            l.push(Letter { say, vowel: Some("AH"), nasal: None });
        } else if c == '\u{93c}' {
            // the dot below: z, f, r
            if let Some(x) = l.last_mut() { x.say = match x.say { "JH" => "Z", "D" => "R", s => s } }
        } else if c == '\u{94d}' {
            if let Some(x) = l.last_mut() { x.vowel = None }
        } else if ['\u{901}', '\u{902}'].contains(&c) {
            if let Some(x) = l.last_mut() { x.nasal = Some("N") }
        } else if let Some(v) = vowel(c) {
            let own = ('ऄ'..='औ').contains(&c);
            match l.last_mut() {
                Some(x) if !own => x.vowel = Some(v),
                _ => l.push(Letter { say: if c == 'ऋ' { "R" } else { "" }, vowel: Some(v), nasal: None }),
            }
            if c == 'ृ' && l.last().is_some_and(|x| !x.say.is_empty()) {
                let x = l.last_mut().unwrap();
                x.vowel = None;
                l.push(Letter { say: "R", vowel: Some("IH"), nasal: None });
            }
        }
    }
    let n = l.len();
    // kamal, not kamala
    if n > 1 && l[n - 1].vowel == Some("AH") && l[n - 1].nasal.is_none() && !(l[n - 1].say == "Y" || l[n - 2].vowel.is_none() && l[n - 1].say == "R") { l[n - 1].vowel = None }
    // jaanvar: a short a between vowel-consonant and consonant-vowel is silent
    for i in (1..n.saturating_sub(1)).rev() {
        if l[i].vowel == Some("AH") && l[i].nasal.is_none() && !l[i].say.is_empty() && l[i - 1].vowel.is_some() && l[i + 1].vowel.is_some() && !l[i + 1].say.is_empty() { l[i].vowel = None }
    }
    let mut out = vec![];
    for i in 0..n {
        if !l[i].say.is_empty() { out.push(l[i].say) }
        out.extend(l[i].vowel);
        if l[i].nasal.is_some() { out.push(if l.get(i + 1).is_some_and(|x| ["P", "B", "M"].contains(&x.say)) { "M" } else { "N" }) }
    }
    out
}

/// Hindi as people type it: "kya tum theek ho".
const HINDI: &[(&str, &str)] = &[
    ("chh", "CH"), ("ksh", "K SH"), ("aai", "AA IY"), ("aa", "AA"), ("ai", "EH"), ("ay", "EY"), ("au", "AO"), ("ee", "IY"), ("ii", "IY"), ("oo", "UW"), ("uu", "UW"), ("ei", "EY"), ("ou", "OW"),
    ("ch", "CH"), ("sh", "SH"), ("kh", "K"), ("gh", "G"), ("jh", "JH"), ("th", "T"), ("dh", "D"), ("ph", "F"), ("bh", "B"), ("gy", "G Y"), ("ck", "K"),
    ("a", "AH"), ("e", "EY"), ("i", "IH"), ("o", "OW"), ("u", "UH"), ("b", "B"), ("c", "K"), ("d", "D"), ("f", "F"), ("g", "G"), ("h", "HH"), ("j", "JH"), ("k", "K"), ("l", "L"), ("m", "M"), ("n", "N"),
    ("p", "P"), ("q", "K"), ("r", "R"), ("s", "S"), ("t", "T"), ("v", "V"), ("w", "V"), ("x", "K S"), ("y", "Y"), ("z", "Z"),
];
/// Italian vowels, for romaji, Spanish and the rest.
const LATIN: &[(&str, &str)] = &[
    ("sch", "SH"), ("tch", "CH"), ("tsu", "T S UW"), ("aa", "AA"), ("ai", "AY"), ("au", "AW"), ("ei", "EY"), ("ou", "OW"), ("oo", "OW"), ("ee", "IY"), ("ii", "IY"), ("uu", "UW"), ("ch", "CH"), ("sh", "SH"), ("th", "T"), ("ph", "F"), ("qu", "K"), ("ll", "L"),
    ("a", "AA"), ("e", "EH"), ("i", "IY"), ("o", "OW"), ("u", "UW"), ("b", "B"), ("c", "K"), ("d", "D"), ("f", "F"), ("g", "G"), ("h", "HH"), ("j", "JH"), ("k", "K"), ("l", "L"), ("m", "M"), ("n", "N"),
    ("p", "P"), ("q", "K"), ("r", "R"), ("s", "S"), ("t", "T"), ("v", "V"), ("w", "W"), ("x", "K S"), ("y", "Y"), ("z", "Z"),
];
/// Letters with accents without them, others left out.
fn plain(word: &str) -> String {
    word.chars().flat_map(|c| c.to_lowercase()).map(|c| match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' | 'ā' => 'a', 'é' | 'è' | 'ê' | 'ë' | 'ē' => 'e', 'í' | 'ì' | 'î' | 'ï' | 'ī' => 'i', 'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ō' => 'o', 'ú' | 'ù' | 'û' | 'ü' | 'ū' => 'u', 'ñ' => 'n', 'ç' | 'ß' => 's', c => c,
    }).filter(|c| c.is_ascii_lowercase()).collect()
}
fn table(word: &str, t: &'static [(&'static str, &'static str)]) -> Vec<&'static str> {
    let mut rest = word;
    let mut out: Vec<&'static str> = vec![];
    while !rest.is_empty() {
        match t.iter().find(|r| rest.starts_with(r.0)) {
            Some(r) => { for s in r.1.split(' ') { if out.last() != Some(&s) || super::Sound::of(s).vowel { out.push(s) } } rest = &rest[r.0.len()..] }
            None => rest = &rest[1..],
        }
    }
    out
}
pub fn hindi(word: &str) -> Vec<&'static str> {
    let w = plain(word);
    let known = match &*w {
        "hai" => "HH EH", "hain" => "HH EH N", "main" => "M EH N", "mein" => "M EY N", "nahi" | "nahin" | "nhi" => "N AH HH IY", "kya" => "K Y AA", "kyun" | "kyu" | "kyon" => "K Y UW N", "yeh" | "ye" => "Y EY", "woh" | "wo" | "vo" => "V OW", "aur" => "AO R", "haan" | "han" => "HH AA N", "bahut" => "B AH HH UH T", "ho" => "HH OW", _ => "",
    };
    if !known.is_empty() { return known.split(' ').collect() }
    let mut s = table(&w, HINDI);
    // a last a is long, a last i and u too
    if s.len() > 1 { let n = s.len() - 1; s[n] = match s[n] { "AH" => "AA", "IH" => "IY", "UH" => "UW", x => x } }
    s
}
pub fn latin(word: &str) -> Vec<&'static str> {
    table(&plain(word), LATIN)
}
/// Japanese in kana.
pub fn kana(word: &str) -> Vec<&'static str> {
    const ROWS: &[(&str, &str)] = &[
        ("あいうえお", ""), ("ぁぃぅぇぉ", ""), ("かきくけこ", "K"), ("がぎぐげご", "G"), ("さしすせそ", "S"), ("ざじずぜぞ", "Z"), ("たちつてと", "T"), ("だぢづでど", "D"), ("なにぬねの", "N"), ("はひふへほ", "HH"), ("ばびぶべぼ", "B"), ("ぱぴぷぺぽ", "P"), ("まみむめも", "M"), ("や ゆ よ", "Y"), ("ゃ ゅ ょ", "+"), ("らりるれろ", "R"), ("わ   を", "W"),
    ];
    const V: [&str; 5] = ["AA", "IY", "UW", "EH", "OW"];
    let mut out: Vec<&'static str> = vec![];
    for c in word.chars() {
        let c = if ('ァ'..='ヶ').contains(&c) { char::from_u32(c as u32 - 0x60).unwrap_or(c) } else { c };
        match c {
            'ん' => out.push("N"),
            'ー' => { if let Some(v) = out.last().copied().filter(|v| V.contains(v)) { out.push(v) } }
            _ => if let Some((row, i)) = ROWS.iter().find_map(|r| r.0.chars().position(|x| x == c && c != ' ').map(|i| (r, i))) {
                if row.1 == "+" { out.pop(); } else if !row.1.is_empty() { out.push(match c { 'し' => "SH", 'ち' => "CH", 'じ' | 'ぢ' => "JH", 'ふ' => "F", _ => row.1 }) }
                out.push(V[i]);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hindi_and_kana() {
        for (w, s) in [("नमस्ते", "N AH M AH S T EY"), ("कमल", "K AH M AH L"), ("जानवर", "JH AA N V AH R"), ("क्या", "K Y AA"), ("तुम्हारा", "T UH M HH AA R AA"), ("ज़मीन", "Z AH M IY N"), ("लड़की", "L AH R K IY"), ("मैं", "M EH N"), ("आप", "AA P")] {
            assert_eq!(devanagari(w).join(" "), s, "{w}");
        }
        assert_eq!(hindi("theek").join(" "), "T IY K");
        assert_eq!(hindi("tumhara").join(" "), "T UH M HH AH R AA");
        assert_eq!(kana("ありがとう").join(" "), "AA R IY G AA T OW UW");
        assert_eq!(kana("キョウ").join(" "), "K OW UW");
    }
}
