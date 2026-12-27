//! Small expressions for recipes: `"=leg_height * 0.5"`, `"=if(round, 'sphere', 'cube')"`.

use crate::*;
use genga_core::{IndexMap, Rng, color};

pub type Vars = IndexMap<String, Value>;

/// Work out an expression. Numbers, `true`/`false`, `'text'`, lists `[a, b]`, names of `vars`,
/// `+ - * / % ^`, comparisons, `and or not`, `list[i]`, and functions (see [`FUNCTIONS`]).
pub fn eval(text: &str, vars: &Vars) -> Result<Value> {
    let ctx = |e: Error| Error::invalid(format!("in \"{text}\": {e}"));
    let tokens = lex(text).map_err(ctx)?;
    let mut p = Parser { t: &tokens, i: 0, vars, depth: 0 };
    let v = p.or().map_err(ctx)?;
    if p.i < tokens.len() {
        return Err(ctx(Error::invalid(format!("did not expect {}", tokens[p.i].show()))));
    }
    Ok(v)
}
pub const FUNCTIONS: &str = "min max abs floor ceil round sqrt sin cos tan atan2 (degrees) clamp(x, low, high) lerp(a, b, t) mix(color, color, t) if(condition, a, b) pick(i, a, b, ...) rand(i) (0..1, the same for the same i and seed) len(list) str(x)";

/// Put values into everything that holds an expression: strings starting with `=` become their
/// value, `{expression}` inside other strings is filled in. In lists, an object with `"$repeat"`
/// (`{"i": 4}`) is repeated with `i` = 0, 1, 2, 3, and one with a false `"$if"` is left out;
/// `"$value"` stands for items that are no objects: `{"$repeat": {"i": 9}, "$value": ["=i", 0, 0]}`.
pub fn fill(v: &Value, vars: &Vars) -> Result<Value> {
    Ok(match v {
        Value::String(s) => match s.strip_prefix('=') {
            Some(e) => eval(e, vars)?,
            None if s.contains('{') => json!(template(s, vars)?),
            None => v.clone(),
        },
        Value::Array(a) => {
            let mut out = vec![];
            for x in a {
                each(x, vars, &mut |x, vars| {
                    out.push(fill(x.get("$value").unwrap_or(x), vars)?);
                    Ok(())
                })?;
            }
            Value::Array(out)
        }
        Value::Object(o) => Value::Object(o.iter().filter(|(k, _)| !k.starts_with('$')).map(|(k, x)| Ok((k.clone(), fill(x, vars)?))).collect::<Result<_>>()?),
        _ => v.clone(),
    })
}
/// Call `f` for each copy of a list item, honouring `$repeat`, `$let` and `$if`.
pub fn each(x: &Value, vars: &Vars, f: &mut dyn FnMut(&Value, &Vars) -> Result<()>) -> Result<()> {
    let Some(o) = x.as_object().filter(|o| o.keys().any(|k| k.starts_with('$'))) else { return f(x, vars) };
    if let Some(k) = o.keys().find(|k| k.starts_with('$') && !["$repeat", "$if", "$let", "$value"].contains(&&***k)) {
        return Err(Error::not_found("keyword", k, ["$repeat", "$if", "$let", "$value"]));
    }
    fn go(o: &serde_json::Map<String, Value>, x: &Value, loops: &[(&String, &Value)], vars: &Vars, f: &mut dyn FnMut(&Value, &Vars) -> Result<()>) -> Result<()> {
        if let Some(((name, n), rest)) = loops.split_first() {
            let n = number(&fill(n, vars)?)?.round();
            if !(0.0..=10_000.0).contains(&n) {
                return Err(Error::invalid(format!("$repeat of {n}: 0 to 10000 is possible")));
            }
            let mut inner = vars.clone();
            for i in 0..n as usize {
                inner.insert((*name).clone(), json!(i));
                go(o, x, rest, &inner, f)?;
            }
            return Ok(());
        }
        let mut inner = std::borrow::Cow::Borrowed(vars);
        if let Some(Value::Object(l)) = o.get("$let") {
            for (k, v) in l {
                let v = fill(v, &inner)?;
                inner.to_mut().insert(k.clone(), v);
            }
        }
        if let Some(c) = o.get("$if") {
            if !truth(&fill(c, &inner)?) {
                return Ok(());
            }
        }
        f(x, &inner)
    }
    let loops: Vec<(&String, &Value)> = o.get("$repeat").and_then(|r| r.as_object()).into_iter().flatten().collect();
    if o.contains_key("$repeat") && loops.is_empty() {
        return Err(Error::invalid("$repeat is {\"i\": count}"));
    }
    go(o, x, &loops, vars, f)
}
fn template(s: &str, vars: &Vars) -> Result<String> {
    let (mut out, mut rest) = (String::new(), s);
    while let Some(a) = rest.find('{') {
        let Some(b) = rest[a..].find('}') else { break };
        out.push_str(&rest[..a]);
        out.push_str(&text(&eval(&rest[a + 1..a + b], vars)?));
        rest = &rest[a + b + 1..];
    }
    out.push_str(rest);
    Ok(out)
}
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => genga_core::file::compact(v),
    }
}
pub fn number(v: &Value) -> Result<f64> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0)),
        Value::Bool(b) => Ok(*b as u8 as f64),
        v => Err(Error::invalid(format!("expected a number, got {v}"))),
    }
}
fn truth(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64() != Some(0.0),
        Value::String(s) => !s.is_empty() && s != "none" && s != "false",
        Value::Null => false,
        Value::Array(a) => !a.is_empty(),
        Value::Object(_) => true,
    }
}
fn num(x: f64) -> Result<Value> {
    if !x.is_finite() {
        return Err(Error::invalid("the result is not a number (division by zero?)"));
    }
    // whole results stay whole: counts, names
    Ok(if x.fract() == 0.0 && x.abs() < 1e15 { json!(x as i64) } else { json!((x * 1e6).round() / 1e6) })
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Text(String),
    Sign(&'static str),
}
impl Tok {
    fn show(&self) -> String {
        match self {
            Tok::Num(n) => format!("{n}"),
            Tok::Name(n) => format!("\"{n}\""),
            Tok::Text(n) => format!("'{n}'"),
            Tok::Sign(n) => format!("\"{n}\""),
        }
    }
}
fn lex(s: &str) -> Result<Vec<Tok>> {
    let c: Vec<char> = s.chars().collect();
    let (mut i, mut out) = (0, vec![]);
    while i < c.len() {
        let x = c[i];
        if x.is_whitespace() {
            i += 1;
        } else if x.is_ascii_digit() || x == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit()) {
            let a = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.' || (c[i] == 'e' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit() || *d == '-'))) {
                i += if c[i] == 'e' { 2 } else { 1 };
            }
            let t: String = c[a..i.min(c.len())].iter().collect();
            out.push(Tok::Num(t.parse().map_err(|_| Error::invalid(format!("\"{t}\" is not a number")))?));
        } else if x.is_alphabetic() || x == '_' {
            let a = i;
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
                i += 1;
            }
            out.push(Tok::Name(c[a..i].iter().collect()));
        } else if x == '\'' || x == '"' {
            let a = i + 1;
            i = a;
            while i < c.len() && c[i] != x {
                i += 1;
            }
            if i == c.len() {
                return Err(Error::invalid("a text is missing its closing quote"));
            }
            out.push(Tok::Text(c[a..i].iter().collect()));
            i += 1;
        } else {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            let sign = ["==", "!=", "<=", ">=", "&&", "||", "+", "-", "*", "/", "%", "^", "(", ")", "[", "]", ",", "<", ">", "!"].into_iter().find(|s| two.starts_with(s));
            let sign = sign.ok_or_else(|| Error::invalid(format!("cannot read \"{x}\"")))?;
            i += sign.len();
            out.push(Tok::Sign(sign));
        }
    }
    Ok(out)
}

struct Parser<'a> {
    t: &'a [Tok],
    i: usize,
    vars: &'a Vars,
    depth: u32,
}
impl Parser<'_> {
    fn is(&mut self, s: &str) -> bool {
        let hit = match self.t.get(self.i) {
            Some(Tok::Sign(x)) => *x == s,
            Some(Tok::Name(x)) => x == s,
            _ => false,
        };
        self.i += hit as usize;
        hit
    }
    fn need(&mut self, s: &str) -> Result<()> {
        if self.is(s) { Ok(()) } else { Err(Error::invalid(match self.t.get(self.i) { Some(t) => format!("expected \"{s}\" before {}", t.show()), None => format!("\"{s}\" is missing at the end") })) }
    }
    fn or(&mut self) -> Result<Value> {
        self.depth += 1;
        if self.depth > 60 {
            return Err(Error::invalid("too many brackets inside each other"));
        }
        let mut a = self.and()?;
        while self.is("or") || self.is("||") {
            let b = self.and()?;
            a = json!(truth(&a) || truth(&b));
        }
        self.depth -= 1;
        Ok(a)
    }
    fn and(&mut self) -> Result<Value> {
        let mut a = self.compare()?;
        while self.is("and") || self.is("&&") {
            let b = self.compare()?;
            a = json!(truth(&a) && truth(&b));
        }
        Ok(a)
    }
    fn compare(&mut self) -> Result<Value> {
        let a = self.sum()?;
        for op in ["==", "!=", "<=", ">=", "<", ">"] {
            if self.is(op) {
                let b = self.sum()?;
                if op == "==" || op == "!=" {
                    let same = match (number(&a), number(&b)) {
                        (Ok(x), Ok(y)) => (x - y).abs() < 1e-9,
                        _ => a == b,
                    };
                    return Ok(json!(same == (op == "==")));
                }
                let (x, y) = (number(&a)?, number(&b)?);
                return Ok(json!(match op { "<=" => x <= y, ">=" => x >= y, "<" => x < y, _ => x > y }));
            }
        }
        Ok(a)
    }
    fn sum(&mut self) -> Result<Value> {
        let mut a = self.product()?;
        loop {
            if self.is("+") {
                let b = self.product()?;
                a = match (&a, &b) {
                    (Value::String(_), _) | (_, Value::String(_)) => json!(text(&a) + &text(&b)),
                    (Value::Array(x), Value::Array(y)) => json!([&x[..], &y[..]].concat()),
                    _ => num(number(&a)? + number(&b)?)?,
                };
            } else if self.is("-") {
                let b = self.product()?;
                a = num(number(&a)? - number(&b)?)?;
            } else {
                return Ok(a);
            }
        }
    }
    fn product(&mut self) -> Result<Value> {
        let mut a = self.sign()?;
        loop {
            let op = if self.is("*") { '*' } else if self.is("/") { '/' } else if self.is("%") { '%' } else { return Ok(a) };
            let (x, y) = (number(&a)?, number(&self.sign()?)?);
            a = num(match op { '*' => x * y, '/' => x / y, _ => x.rem_euclid(y) })?;
        }
    }
    fn sign(&mut self) -> Result<Value> {
        self.depth += 1;
        if self.depth > 60 {
            return Err(Error::invalid("too complicated"));
        }
        let v = if self.is("-") {
            num(-number(&self.sign()?)?)
        } else if self.is("not") || self.is("!") {
            Ok(json!(!truth(&self.sign()?)))
        } else {
            let a = self.item()?;
            if self.is("^") { num(number(&a)?.powf(number(&self.sign()?)?)) } else { Ok(a) }
        };
        self.depth -= 1;
        v
    }
    fn item(&mut self) -> Result<Value> {
        let mut v = self.atom()?;
        while self.is("[") {
            let i = number(&self.or()?)?;
            self.need("]")?;
            let Value::Array(a) = &v else { return Err(Error::invalid("[...] picks from a list, and this is not one")) };
            if a.is_empty() {
                return Err(Error::invalid("the list is empty"));
            }
            v = a[(i.floor() as i64).rem_euclid(a.len() as i64) as usize].clone();
        }
        Ok(v)
    }
    fn atom(&mut self) -> Result<Value> {
        if self.is("(") {
            let v = self.or()?;
            self.need(")")?;
            return Ok(v);
        }
        if self.is("[") {
            return Ok(Value::Array(self.list("]")?));
        }
        let t = self.t.get(self.i).cloned().ok_or_else(|| Error::invalid("something is missing at the end"))?;
        self.i += 1;
        match t {
            Tok::Num(n) => num(n),
            Tok::Text(s) => Ok(json!(s)),
            Tok::Name(n) => {
                if self.is("(") {
                    return self.call(&n);
                }
                match &*n {
                    "true" => Ok(json!(true)),
                    "false" => Ok(json!(false)),
                    "pi" if !self.vars.contains_key("pi") => num(std::f64::consts::PI),
                    _ => self.vars.get(&n).cloned().ok_or_else(|| Error::not_found("name", &n, self.vars.keys().map(|s| &**s))),
                }
            }
            t => Err(Error::invalid(format!("did not expect {}", t.show()))),
        }
    }
    fn list(&mut self, end: &str) -> Result<Vec<Value>> {
        let mut out = vec![];
        if self.is(end) {
            return Ok(out);
        }
        loop {
            out.push(self.or()?);
            if self.is(end) {
                return Ok(out);
            }
            self.need(",")?;
        }
    }
    fn call(&mut self, f: &str) -> Result<Value> {
        let a = self.list(")")?;
        let want = |n: usize| if a.len() == n { Ok(()) } else { Err(Error::invalid(format!("{f}() takes {n} value{}, got {}", if n == 1 { "" } else { "s" }, a.len()))) };
        let x = |i: usize| number(&a[i]);
        let one = |g: fn(f64) -> f64| want(1).and_then(|_| num(g(x(0)?)));
        match f {
            "min" | "max" if !a.is_empty() => {
                let mut v = x(0)?;
                for i in 1..a.len() {
                    v = if f == "min" { v.min(x(i)?) } else { v.max(x(i)?) };
                }
                num(v)
            }
            "abs" => one(f64::abs),
            "floor" => one(f64::floor),
            "ceil" => one(f64::ceil),
            "sqrt" => one(|v| v.max(0.0).sqrt()),
            "sin" => one(|v| v.to_radians().sin()),
            "cos" => one(|v| v.to_radians().cos()),
            "tan" => one(|v| v.to_radians().tan()),
            "round" if a.len() == 2 => {
                let k = 10f64.powi(x(1)? as i32);
                num((x(0)? * k).round() / k)
            }
            "round" => one(f64::round),
            "atan2" => want(2).and_then(|_| num(x(0)?.atan2(x(1)?).to_degrees())),
            "clamp" => want(3).and_then(|_| num(x(0)?.max(x(1)?).min(x(2)?))),
            "lerp" => want(3).and_then(|_| num(x(0)? + (x(1)? - x(0)?) * x(2)?)),
            "mix" => {
                want(3)?;
                let (p, q, t) = (color::parse_color(&a[0])?, color::parse_color(&a[1])?, x(2)? as f32);
                let c: [f32; 3] = std::array::from_fn(|i| p[i] + (q[i] - p[i]) * t);
                Ok(json!(crate::domains::hex(c)))
            }
            "if" => want(3).map(|_| if truth(&a[0]) { a[1].clone() } else { a[2].clone() }),
            "pick" if a.len() > 1 => Ok(a[1 + (x(0)?.floor() as i64).rem_euclid(a.len() as i64 - 1) as usize].clone()),
            "rand" => {
                want(1)?;
                let seed = self.vars.get("seed").and_then(|s| s.as_f64()).unwrap_or(0.0);
                let bits = (x(0)? * 1000.0).round() as i64 as u64;
                num(Rng::new(bits.wrapping_mul(0x9e37_79b9).wrapping_add((seed as u64).wrapping_mul(0xff51_afd7))).f32() as f64)
            }
            "len" => want(1).and_then(|_| match &a[0] { Value::Array(v) => Ok(json!(v.len())), Value::String(s) => Ok(json!(s.chars().count())), v => Err(Error::invalid(format!("len() of {v}"))) }),
            "str" => want(1).map(|_| json!(text(&a[0]))),
            _ => Err(Error::invalid(format!("there is no function {f}() with {} values. There are: {FUNCTIONS}", a.len()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn vars() -> Vars {
        [("w", json!(2)), ("h", json!(0.75)), ("style", json!("oak")), ("seed", json!(1))].into_iter().map(|(k, v)| (k.to_string(), v)).collect()
    }
    #[test]
    fn sums_and_functions() {
        for (e, want) in [
            ("w * h + 1", json!(2.5)), ("-(w - 5) ^ 2", json!(-9)), ("2 ^ 3 ^ 2", json!(512)), ("7 % 4 == 3 and not false", json!(true)), ("if(style == 'oak', 'brown', 'white')", json!("brown")),
            ("max(1, w, h)", json!(2)), ("round(h * 10) / 2", json!(4)), ("sin(30)", json!(0.5)), ("'Leg ' + (w + 1)", json!("Leg 3")), ("[1, 2, w * 5][2]", json!(10)), ("pick(4, 'a', 'b', 'c')", json!("b")),
            ("clamp(9, 0, 3)", json!(3)), ("lerp(1, 3, .5)", json!(2)), ("mix('black', 'white', 1)", json!("#ffffff")), ("w<3 or 1/0>2", json!("error")),
        ] {
            match eval(e, &vars()) {
                Ok(v) => assert_eq!(v, want, "{e}"),
                Err(x) => assert_eq!(want, "error", "{e}: {x}"),
            }
        }
        assert_eq!(eval("rand(3)", &vars()).unwrap(), eval("rand(3)", &vars()).unwrap());
        assert_ne!(eval("rand(3)", &vars()).unwrap(), eval("rand(4)", &vars()).unwrap());
        for (e, says) in [("w *", "missing at the end"), ("widht + 1", "\"widht\" not found"), ("sin(1, 2)", "takes 1 value"), ("foo(1)", "no function foo"), ("(1", "\")\" is missing"), ("'a", "closing quote"), ("1 $ 2", "cannot read")] {
            let m = eval(e, &vars()).unwrap_err().to_string();
            assert!(m.contains(says), "{e}: {m}");
        }
        assert!(eval(&"(".repeat(5000), &vars()).is_err());
    }
    #[test]
    fn filling_lists() {
        let v = json!({ "size": ["=w", "=h", 1], "items": [{ "$repeat": { "i": "=w", "j": 2 }, "$if": "=i + j < 2", "name": "Leg {i + 1}-{j}" }, "end"], "text": "{style} table" });
        assert_eq!(fill(&v, &vars()).unwrap(), json!({ "size": [2, 0.75, 1], "items": [{ "name": "Leg 1-0" }, { "name": "Leg 1-1" }, { "name": "Leg 2-0" }, "end"], "text": "oak table" }));
        assert!(fill(&json!([{ "$repat": 1 }]), &vars()).unwrap_err().to_string().contains("$repeat"));
    }
}
