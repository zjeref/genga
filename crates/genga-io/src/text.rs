//! Fast scanning of text formats: numbers and words from bytes, without copies.

/// Next word of a line; the line shrinks to what follows.
pub fn word<'a>(s: &mut &'a [u8]) -> &'a [u8] {
    let a = s.iter().position(|c| !c.is_ascii_whitespace()).unwrap_or(s.len());
    let rest = &s[a..];
    let b = rest.iter().position(|c| c.is_ascii_whitespace()).unwrap_or(rest.len());
    *s = &rest[b..];
    &rest[..b]
}
pub fn next_f32(s: &mut &[u8]) -> Option<f32> {
    let w = word(s);
    if w.is_empty() { None } else { f32_of(w) }
}

pub fn f32_of(w: &[u8]) -> Option<f32> {
    let (neg, d) = match w {
        [b'-', r @ ..] => (true, r),
        [b'+', r @ ..] => (false, r),
        r => (false, r),
    };
    let (mut mantissa, mut exp, mut digits, mut i) = (0u64, 0i32, 0u32, 0);
    let mut dot = false;
    while let Some(c) = d.get(i) {
        match c {
            b'0'..=b'9' if digits < 18 => {
                mantissa = mantissa * 10 + (c - b'0') as u64;
                digits += (mantissa > 0) as u32;
                exp -= dot as i32;
            }
            b'0'..=b'9' => exp += !dot as i32,
            b'.' if !dot => dot = true,
            _ => break,
        }
        i += 1;
    }
    if i == dot as usize {
        return slow(w);
    }
    if let Some(b'e' | b'E') = d.get(i) {
        let (neg, mut e) = match &d[i + 1..] {
            [b'-', r @ ..] => (true, r),
            [b'+', r @ ..] => (false, r),
            r => (false, r),
        };
        if e.is_empty() || e.len() > 5 {
            return slow(w);
        }
        let mut x = 0i32;
        while let [c @ b'0'..=b'9', r @ ..] = e {
            x = x * 10 + (c - b'0') as i32;
            e = r;
        }
        if !e.is_empty() {
            return slow(w);
        }
        exp += if neg { -x } else { x };
    } else if i != d.len() {
        return slow(w);
    }
    const P: [f64; 23] = [1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18, 1e19, 1e20, 1e21, 1e22];
    if exp.abs() > 22 {
        return slow(w);
    }
    let v = mantissa as f64;
    let v = if exp < 0 { v / P[-exp as usize] } else { v * P[exp as usize] };
    Some(if neg { -v } else { v } as f32)
}
/// "nan", "1.#INF", "1,5" and other rare spellings
fn slow(w: &[u8]) -> Option<f32> {
    let s = std::str::from_utf8(w).ok()?;
    s.parse().ok().or_else(|| s.replace(',', ".").parse().ok()).or_else(|| s.contains('#').then_some(f32::NAN))
}

pub fn i64_of(w: &[u8]) -> Option<i64> {
    let (neg, d) = match w {
        [b'-', r @ ..] => (true, r),
        [b'+', r @ ..] => (false, r),
        r => (false, r),
    };
    if d.is_empty() || d.len() > 18 {
        return None;
    }
    let mut v = 0i64;
    for c in d {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as i64;
    }
    Some(if neg { -v } else { v })
}

/// Cut at line ends into about `parts` pieces.
pub fn chunks(text: &[u8], parts: usize) -> Vec<&[u8]> {
    let (mut out, mut rest) = (vec![], text);
    let size = (text.len() / parts.max(1)).max(1 << 16);
    while rest.len() > size {
        let Some(n) = rest[size..].iter().position(|c| *c == b'\n') else { break };
        let (a, b) = rest.split_at(size + n + 1);
        out.push(a);
        rest = b;
    }
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}
pub fn lines(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    // old Mac files end lines with \r only
    text.split(|c| *c == b'\n' || *c == b'\r').filter(|l| !l.is_empty())
}
/// Rest of a line as text: a name with spaces.
pub fn name(s: &[u8]) -> String {
    match std::str::from_utf8(s) {
        Ok(t) => t.trim().to_string(),
        // old exporters write names in Latin-1
        Err(_) => s.iter().map(|c| *c as char).collect::<String>().trim().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        for s in ["0", "-0.5", "1", "3.14159265", "1e-3", "-2.5E+4", ".25", "7.", "123456789.123456789", "0.000000000000000000000000001", "1e30", "340282350000000000000000000000000000000", "00012.50"] {
            assert_eq!(f32_of(s.as_bytes()), s.parse().ok(), "{s}");
        }
        let mut r = genga_core::Rng::new(3);
        for _ in 0..20000 {
            let v = f32::from_bits(r.next_u32());
            if v.is_finite() {
                for s in [format!("{v}"), format!("{v:e}")] {
                    let got = f32_of(s.as_bytes()).unwrap();
                    assert!(got == v || (got - v).abs() <= v.abs() * 1.2e-7, "{s} {got}");
                }
            }
        }
        for s in ["", "-", "abc", "1.2.3", "1e", "--1"] {
            assert_eq!(f32_of(s.as_bytes()), None, "{s}");
        }
        assert!(f32_of(b"-1.#IND").unwrap().is_nan());
        assert_eq!((i64_of(b"-12"), i64_of(b"5"), i64_of(b"5x"), i64_of(b"")), (Some(-12), Some(5), None, None));
    }
    #[test]
    fn cutting_loses_nothing() {
        let t: Vec<u8> = (0..100_000).flat_map(|i| format!("line {i}\n").into_bytes()).collect();
        let c = chunks(&t, 7);
        assert!(c.len() > 3);
        assert_eq!(c.concat(), t);
        assert!(c.iter().all(|c| c.ends_with(b"\n")));
    }
}
