//! What people type into number fields: `2*3.5`, `10cm`, `45deg + 5`, `sqrt(2)`.

/// What a plain number means, and what suffixes convert to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    None,
    /// metres
    Length,
    /// stored in radians, typed and shown in degrees
    Angle,
    /// stored 0..1, shown 0..100
    Percent,
    Pixels,
    Frames,
    Seconds,
    Watts,
    Kelvin,
    Millimetres,
    /// already in degrees, or some other fixed suffix
    Degrees,
    /// already in percent
    Hundred,
    Mass,
    Speed,
}
impl Unit {
    pub fn suffix(self) -> &'static str {
        match self {
            Unit::None => "",
            Unit::Length => " m",
            Unit::Angle | Unit::Degrees => "°",
            Unit::Percent | Unit::Hundred => " %",
            Unit::Pixels => " px",
            Unit::Frames => " fr",
            Unit::Seconds => " s",
            Unit::Watts => " W",
            Unit::Kelvin => " K",
            Unit::Millimetres => " mm",
            Unit::Mass => " kg",
            Unit::Speed => " m/s",
        }
    }
    /// shown number = stored number * this
    pub fn scale(self) -> f64 {
        match self {
            Unit::Angle => 180.0 / std::f64::consts::PI,
            Unit::Percent => 100.0,
            _ => 1.0,
        }
    }
}

/// Evaluate what was typed; the result is in the unit that is *shown* (degrees, percent, metres).
pub fn eval(text: &str, unit: Unit) -> Option<f64> {
    let t = text.trim();
    // "10 cm" in a field of metres is no "10 c" with an m
    let short = t.strip_suffix(unit.suffix().trim()).filter(|s| !s.ends_with(|c: char| c.is_ascii_alphabetic())).unwrap_or(t);
    let t = short.replace(',', ".");
    let mut p = Parser { s: t.as_bytes(), i: 0, unit };
    let v = p.sum()?;
    p.space();
    (p.i == p.s.len() && v.is_finite()).then_some(v)
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    unit: Unit,
}
impl Parser<'_> {
    fn space(&mut self) {
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) {
            self.i += 1;
        }
    }
    fn eat(&mut self, t: &str) -> bool {
        self.space();
        let ok = self.s[self.i..].starts_with(t.as_bytes());
        if ok {
            self.i += t.len();
        }
        ok
    }
    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        loop {
            if self.eat("+") {
                v += self.product()?;
            } else if self.eat("-") {
                v -= self.product()?;
            } else {
                return Some(v);
            }
        }
    }
    fn product(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        loop {
            if self.eat("*") {
                v *= self.power()?;
            } else if self.eat("/") {
                v /= self.power()?;
            } else {
                return Some(v);
            }
        }
    }
    fn power(&mut self) -> Option<f64> {
        if self.eat("-") {
            return Some(-self.power()?);
        }
        if self.eat("+") {
            return self.power();
        }
        let v = self.atom()?;
        if self.eat("**") || self.eat("^") { Some(v.powf(self.power()?)) } else { Some(v) }
    }
    fn word(&mut self) -> &str {
        self.space();
        let a = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'%' || *c >= 128) {
            self.i += 1;
        }
        std::str::from_utf8(&self.s[a..self.i]).unwrap_or("?")
    }
    fn atom(&mut self) -> Option<f64> {
        if self.eat("(") {
            let v = self.sum()?;
            return self.eat(")").then_some(v);
        }
        self.space();
        if self.s.get(self.i).is_some_and(|c| c.is_ascii_alphabetic()) {
            let w = self.word().to_lowercase();
            return match &*w {
                "pi" => Some(std::f64::consts::PI),
                "tau" => Some(std::f64::consts::TAU),
                "e" => Some(std::f64::consts::E),
                _ => {
                    if !self.eat("(") {
                        return None;
                    }
                    let v = self.sum()?;
                    let v = match &*w {
                        "sqrt" => v.sqrt(),
                        "sin" => v.to_radians().sin(),
                        "cos" => v.to_radians().cos(),
                        "tan" => v.to_radians().tan(),
                        "abs" => v.abs(),
                        "floor" => v.floor(),
                        "ceil" => v.ceil(),
                        "round" => v.round(),
                        "deg" => v.to_degrees(),
                        "rad" => v.to_radians(),
                        "log" => v.ln(),
                        "exp" => v.exp(),
                        _ => return None,
                    };
                    self.eat(")").then_some(v)
                }
            };
        }
        let a = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            self.i += 1;
        }
        // 1e-3, but not 2em
        if self.s.get(self.i).is_some_and(|c| *c == b'e' || *c == b'E') {
            let sign = matches!(self.s.get(self.i + 1), Some(b'-' | b'+')) as usize;
            if self.s.get(self.i + 1 + sign).is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1 + sign;
                while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit()) {
                    self.i += 1;
                }
            }
        }
        let v: f64 = std::str::from_utf8(&self.s[a..self.i]).ok()?.parse().ok()?;
        let unit = self.unit;
        let back = self.i;
        let f = match (self.word(), unit) {
            ("", _) => 1.0,
            ("mm", Unit::Length) => 1e-3,
            ("cm", Unit::Length) => 1e-2,
            ("dm", Unit::Length) => 0.1,
            ("m", Unit::Length) => 1.0,
            ("km", Unit::Length) => 1e3,
            ("in", Unit::Length) => 0.0254,
            ("ft", Unit::Length) => 0.3048,
            ("cm", Unit::Millimetres) => 10.0,
            ("rad", Unit::Angle | Unit::Degrees) => 180.0 / std::f64::consts::PI,
            ("deg" | "d" | "°", Unit::Angle | Unit::Degrees) => 1.0,
            ("g", Unit::Mass) => 1e-3,
            ("kW" | "kw", Unit::Watts) => 1e3,
            (w, u) if w == u.suffix().trim() => 1.0,
            _ => {
                self.i = back;
                return None;
            }
        };
        Some(v * f)
    }
}

/// Short text for a stored value: "1.5 m", "45°", "0.500".
pub fn show(v: f64, unit: Unit, decimals: usize) -> String {
    let x = v * unit.scale();
    if !x.is_finite() {
        return x.to_string();
    }
    let x = if x.abs() < 0.5 * 10f64.powi(-(decimals as i32)) && x != 0.0 && decimals > 0 {
        // tiny values must not look like zero
        return format!("{x:.1e}{}", unit.suffix());
    } else {
        x
    };
    let mut s = format!("{x:.decimals$}");
    if unit != Unit::None && s.contains('.') {
        s.truncate(s.trim_end_matches('0').trim_end_matches('.').len());
    }
    if s == "-0" || s.trim_start_matches(['-', '0', '.']).is_empty() && s.starts_with('-') {
        s.remove(0);
    }
    s + unit.suffix()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arithmetic_and_units() {
        for (t, u, want) in [
            ("2*3.5", Unit::None, 7.0), ("1+2*3", Unit::None, 7.0), ("(1+2)*3", Unit::None, 9.0), ("-2**2", Unit::None, -4.0), ("2^-1", Unit::None, 0.5),
            ("10cm", Unit::Length, 0.1), ("1.5 m + 20 cm", Unit::Length, 1.7), ("1ft", Unit::Length, 0.3048), ("3 m", Unit::Length, 3.0), ("45°", Unit::Angle, 45.0),
            ("90/2", Unit::Angle, 45.0), ("50 %", Unit::Percent, 50.0), ("sqrt(16)", Unit::None, 4.0), ("sin(90)", Unit::None, 1.0), ("1e-3", Unit::None, 1e-3), ("1,5", Unit::None, 1.5),
            ("pi", Unit::None, std::f64::consts::PI), ("2kW", Unit::Watts, 2000.0),
        ] {
            let v = eval(t, u);
            assert!(v.is_some_and(|v| (v - want).abs() < 1e-9), "{t}: {v:?}");
        }
        for t in ["", "abc", "1+", "2 3", "1/0", "(1", "5cm"] {
            assert_eq!(eval(t, Unit::None), None, "{t}");
        }
    }
    #[test]
    fn shown_text() {
        let f = |v, u, d| show(v, u, d);
        assert_eq!((&*f(1.5, Unit::Length, 4), &*f(0.5, Unit::None, 3), &*f(-0.0, Unit::Length, 3)), ("1.5 m", "0.500", "0 m"));
        assert_eq!((&*f(std::f64::consts::FRAC_PI_4, Unit::Angle, 3), &*f(0.25, Unit::Percent, 1), &*f(3.0, Unit::None, 0)), ("45°", "25 %", "3"));
        assert_eq!(f(1e-6, Unit::Length, 3), "1.0e-6 m");
    }
}
