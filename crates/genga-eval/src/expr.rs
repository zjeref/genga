//! The language of driver expressions: what Python allows in one line of arithmetic, and nothing else.

use genga_core::{Error, Result, error::closest, value_noise};

/// A parsed expression. Evaluate it with a value per name in `names`.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    root: Node,
    /// variables the expression mentions, in order of appearance (`frame` included when used)
    pub names: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Num(f64),
    Var(usize),
    Neg(Box<Node>),
    Not(Box<Node>),
    Bin(Op, Box<Node>, Box<Node>),
    /// a < b < c
    Chain(Box<Node>, Vec<(Op, Node)>),
    /// test, then, else
    If(Box<(Node, Node, Node)>),
    Call(Func, Vec<Node>),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op { Add, Sub, Mul, Div, FloorDiv, Mod, Pow, Lt, Le, Gt, Ge, Eq, Ne, And, Or }

macro_rules! funcs {
    ($($id:ident $name:literal $min:literal $max:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        enum Func { $($id,)* }
        /// (name, function, fewest and most arguments)
        const FUNCS: &[(&str, Func, usize, usize)] = &[$(($name, Func::$id, $min, $max),)*];
    };
}
funcs! {
    Sin "sin" 1 1, Cos "cos" 1 1, Tan "tan" 1 1, Asin "asin" 1 1, Acos "acos" 1 1, Atan "atan" 1 1, Atan2 "atan2" 2 2,
    Sqrt "sqrt" 1 1, Pow "pow" 2 2, Exp "exp" 1 1, Log "log" 1 2, Floor "floor" 1 1, Ceil "ceil" 1 1, Round "round" 1 2, Trunc "trunc" 1 1,
    Int "int" 1 1, Float "float" 1 1, Bool "bool" 1 1, Fmod "fmod" 2 2, Abs "abs" 1 1, Fabs "fabs" 1 1, Sign "sign" 1 1, Fract "fract" 1 1,
    Min "min" 1 64, Max "max" 1 64, Clamp "clamp" 1 3, Lerp "lerp" 3 3, Smoothstep "smoothstep" 3 3, Noise "noise" 1 2,
    Radians "radians" 1 1, Degrees "degrees" 1 1, Hypot "hypot" 2 3, Copysign "copysign" 2 2,
    Log10 "log10" 1 1, Log2 "log2" 1 1, Cbrt "cbrt" 1 1, Sinh "sinh" 1 1, Cosh "cosh" 1 1, Tanh "tanh" 1 1,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Name(String),
    Sym(&'static str),
}

struct Parser<'a> {
    text: &'a str,
    toks: Vec<Tok>,
    at: usize,
    depth: usize,
    vars: &'a [&'a str],
    names: Vec<String>,
}

impl Expr {
    /// Parse `text`. `vars` are the names it may use besides `frame` and the constants.
    pub fn parse(text: &str, vars: &[&str]) -> Result<Expr> {
        if text.len() > 4000 {
            return Err(Error::invalid("the expression is too long (over 4000 characters)"));
        }
        let mut p = Parser { text, toks: tokens(text)?, at: 0, depth: 0, vars, names: vec![] };
        let root = p.ternary()?;
        if let Some(t) = p.toks.get(p.at) {
            return Err(p.bad(&format!("did not expect {}", show(t))));
        }
        Ok(Expr { root, names: p.names })
    }
    /// `values` has one entry per name in `names`. The result can be infinite or NaN (1/0).
    pub fn eval(&self, values: &[f64]) -> f64 {
        run(&self.root, values)
    }
}

fn show(t: &Tok) -> String {
    match t {
        Tok::Num(n) => format!("`{n}`"),
        Tok::Name(n) => format!("`{n}`"),
        Tok::Sym(s) => format!("`{s}`"),
    }
}

fn tokens(text: &str) -> Result<Vec<Tok>> {
    const SYMS: &[&str] = &["**", "//", "<=", ">=", "==", "!=", "+", "-", "*", "/", "%", "<", ">", "(", ")", ","];
    let mut out = vec![];
    let mut rest = text.trim_start();
    while let Some(c) = rest.chars().next() {
        let len;
        if c.is_ascii_digit() || c == '.' {
            let b = rest.as_bytes();
            let mut i = 0;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == b'.' || matches!(b[i], b'e' | b'E') || matches!(b[i], b'+' | b'-') && matches!(b[i - 1], b'e' | b'E')) {
                i += 1;
            }
            out.push(Tok::Num(rest[..i].parse().map_err(|_| Error::invalid(format!("expression `{text}`: `{}` is not a number", &rest[..i])))?));
            len = i;
        } else if c.is_alphabetic() || c == '_' {
            len = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
            out.push(Tok::Name(rest[..len].into()));
        } else {
            let s = SYMS.iter().find(|s| rest.starts_with(**s)).ok_or_else(|| Error::invalid(format!("expression `{text}`: `{c}` is not allowed; use numbers, variables, + - * / // % **, comparisons, and/or/not, `a if test else b` and functions")))?;
            len = s.len();
            out.push(Tok::Sym(s));
        }
        rest = rest[len..].trim_start();
    }
    Ok(out)
}

impl Parser<'_> {
    fn bad(&self, why: &str) -> Error {
        Error::invalid(format!("expression `{}`: {why}", self.text))
    }
    fn sym(&mut self, s: &str) -> bool {
        let hit = matches!(self.toks.get(self.at), Some(Tok::Sym(t)) if *t == s);
        self.at += hit as usize;
        hit
    }
    fn word(&mut self, s: &str) -> bool {
        let hit = matches!(self.toks.get(self.at), Some(Tok::Name(t)) if t == s);
        self.at += hit as usize;
        hit
    }
    fn deeper(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > 100 { Err(self.bad("too many nested brackets")) } else { Ok(()) }
    }
    fn ternary(&mut self) -> Result<Node> {
        self.deeper()?;
        let a = self.or()?;
        let r = if self.word("if") {
            let test = self.or()?;
            if !self.word("else") {
                return Err(self.bad("`if` needs an `else`: `a if test else b`"));
            }
            Node::If(Box::new((test, a, self.ternary()?)))
        } else {
            a
        };
        self.depth -= 1;
        Ok(r)
    }
    fn or(&mut self) -> Result<Node> {
        let mut a = self.and()?;
        while self.word("or") {
            a = Node::Bin(Op::Or, a.into(), self.and()?.into());
        }
        Ok(a)
    }
    fn and(&mut self) -> Result<Node> {
        let mut a = self.not()?;
        while self.word("and") {
            a = Node::Bin(Op::And, a.into(), self.not()?.into());
        }
        Ok(a)
    }
    fn not(&mut self) -> Result<Node> {
        if self.word("not") {
            self.deeper()?;
            let r = Node::Not(self.not()?.into());
            self.depth -= 1;
            return Ok(r);
        }
        let a = self.sum()?;
        let mut rest = vec![];
        'more: loop {
            for (s, op) in [("<=", Op::Le), (">=", Op::Ge), ("==", Op::Eq), ("!=", Op::Ne), ("<", Op::Lt), (">", Op::Gt)] {
                if self.sym(s) {
                    rest.push((op, self.sum()?));
                    continue 'more;
                }
            }
            break;
        }
        Ok(if rest.is_empty() { a } else { Node::Chain(a.into(), rest) })
    }
    fn sum(&mut self) -> Result<Node> {
        let mut a = self.product()?;
        loop {
            let op = if self.sym("+") { Op::Add } else if self.sym("-") { Op::Sub } else { return Ok(a) };
            a = Node::Bin(op, a.into(), self.product()?.into());
        }
    }
    fn product(&mut self) -> Result<Node> {
        let mut a = self.unary()?;
        loop {
            let op = if self.sym("*") { Op::Mul } else if self.sym("//") { Op::FloorDiv } else if self.sym("/") { Op::Div } else if self.sym("%") { Op::Mod } else { return Ok(a) };
            a = Node::Bin(op, a.into(), self.unary()?.into());
        }
    }
    fn unary(&mut self) -> Result<Node> {
        let neg = self.sym("-");
        if neg || self.sym("+") {
            self.deeper()?;
            let a = self.unary()?;
            self.depth -= 1;
            return Ok(if neg { Node::Neg(a.into()) } else { a });
        }
        let a = self.atom()?;
        // -2 ** 2 is -4, and 2 ** -1 works
        if self.sym("**") { Ok(Node::Bin(Op::Pow, a.into(), self.unary()?.into())) } else { Ok(a) }
    }
    fn atom(&mut self) -> Result<Node> {
        let Some(t) = self.toks.get(self.at).cloned() else { return Err(self.bad("ends too early")) };
        self.at += 1;
        match t {
            Tok::Num(n) => Ok(Node::Num(n)),
            Tok::Sym("(") => {
                let a = self.ternary()?;
                if self.sym(")") { Ok(a) } else { Err(self.bad("missing `)`")) }
            }
            Tok::Name(n) if self.sym("(") => {
                let Some(&(name, f, min, max)) = FUNCS.iter().find(|f| f.0 == n) else {
                    return Err(Error::invalid(format!("expression `{}`: {}", self.text, Error::not_found("function", &n, FUNCS.iter().map(|f| f.0)))));
                };
                let mut args = vec![];
                if !self.sym(")") {
                    loop {
                        args.push(self.ternary()?);
                        if self.sym(")") {
                            break;
                        }
                        if !self.sym(",") {
                            return Err(self.bad(&format!("missing `)` after the arguments of {name}")));
                        }
                    }
                }
                if args.len() < min || args.len() > max {
                    let want = if min == max { min.to_string() } else { format!("{min} to {max}") };
                    return Err(self.bad(&format!("{name} takes {want} argument(s), got {}", args.len())));
                }
                Ok(Node::Call(f, args))
            }
            Tok::Name(n) => match &*n {
                _ if self.vars.contains(&&*n) || n == "frame" => {
                    let i = self.names.iter().position(|x| *x == n).unwrap_or_else(|| {
                        self.names.push(n);
                        self.names.len() - 1
                    });
                    Ok(Node::Var(i))
                }
                "pi" => Ok(Node::Num(std::f64::consts::PI)),
                "tau" => Ok(Node::Num(std::f64::consts::TAU)),
                "e" => Ok(Node::Num(std::f64::consts::E)),
                "True" | "true" => Ok(Node::Num(1.0)),
                "False" | "false" => Ok(Node::Num(0.0)),
                _ => {
                    let known: Vec<&str> = self.vars.iter().copied().chain(["frame", "pi"]).collect();
                    let hint = closest(&n, known.iter().copied()).map(|c| format!(" (did you mean `{c}`?)")).unwrap_or_default();
                    Err(self.bad(&format!("unknown name `{n}`{hint}; the variables are {}", known.join(", "))))
                }
            },
            t => Err(self.bad(&format!("did not expect {}", show(&t)))),
        }
    }
}

fn run(n: &Node, v: &[f64]) -> f64 {
    let b = |x: bool| x as u8 as f64;
    match n {
        Node::Num(x) => *x,
        Node::Var(i) => v.get(*i).copied().unwrap_or(0.0),
        Node::Neg(a) => -run(a, v),
        Node::Not(a) => b(run(a, v) == 0.0),
        Node::Bin(Op::And, x, y) => { let a = run(x, v); if a == 0.0 { a } else { run(y, v) } }
        Node::Bin(Op::Or, x, y) => { let a = run(x, v); if a != 0.0 { a } else { run(y, v) } }
        Node::Bin(op, x, y) => binary(*op, run(x, v), run(y, v)),
        Node::Chain(a, rest) => {
            let mut left = run(a, v);
            for (op, x) in rest {
                let right = run(x, v);
                if binary(*op, left, right) == 0.0 {
                    return 0.0;
                }
                left = right;
            }
            1.0
        }
        Node::If(t) => if run(&t.0, v) != 0.0 { run(&t.1, v) } else { run(&t.2, v) },
        Node::Call(f, a) => {
            let x = |i: usize| run(&a[i], v);
            match f {
                Func::Sin => x(0).sin(), Func::Cos => x(0).cos(), Func::Tan => x(0).tan(),
                Func::Asin => x(0).clamp(-1.0, 1.0).asin(), Func::Acos => x(0).clamp(-1.0, 1.0).acos(), Func::Atan => x(0).atan(), Func::Atan2 => x(0).atan2(x(1)),
                Func::Sqrt => x(0).max(0.0).sqrt(), Func::Pow => x(0).powf(x(1)), Func::Exp => x(0).exp(),
                Func::Log => if a.len() == 2 { x(0).log(x(1)) } else { x(0).ln() },
                Func::Floor => x(0).floor(), Func::Ceil => x(0).ceil(), Func::Trunc | Func::Int => x(0).trunc(),
                Func::Round => { let s = if a.len() == 2 { 10f64.powi(x(1).clamp(-12.0, 12.0) as i32) } else { 1.0 }; (x(0) * s).round_ties_even() / s }
                Func::Float => x(0), Func::Bool => b(x(0) != 0.0),
                Func::Fmod => x(0) % x(1), Func::Abs | Func::Fabs => x(0).abs(), Func::Sign => { let y = x(0); if y == 0.0 { 0.0 } else { y.signum() } }
                Func::Fract => { let y = x(0); y - y.floor() }
                Func::Min => (0..a.len()).map(x).fold(f64::INFINITY, f64::min),
                Func::Max => (0..a.len()).map(x).fold(f64::NEG_INFINITY, f64::max),
                Func::Clamp => { let (lo, hi) = (if a.len() > 1 { x(1) } else { 0.0 }, if a.len() > 2 { x(2) } else { 1.0 }); x(0).max(lo.min(hi)).min(lo.max(hi)) }
                Func::Lerp => { let (p, q, t) = (x(0), x(1), x(2)); p + (q - p) * t }
                Func::Smoothstep => { let (p, q, y) = (x(0), x(1), x(2)); let t = if p == q { b(y >= p) } else { ((y - p) / (q - p)).clamp(0.0, 1.0) }; t * t * (3.0 - 2.0 * t) }
                Func::Noise => value_noise((x(0) + if a.len() > 1 { x(1) * 1013.7 } else { 0.0 }) as f32) as f64,
                Func::Radians => x(0).to_radians(), Func::Degrees => x(0).to_degrees(),
                Func::Hypot => a.iter().map(|n| run(n, v).powi(2)).sum::<f64>().sqrt(),
                Func::Copysign => x(0).copysign(x(1)), Func::Log10 => x(0).log10(), Func::Log2 => x(0).log2(), Func::Cbrt => x(0).cbrt(),
                Func::Sinh => x(0).sinh(), Func::Cosh => x(0).cosh(), Func::Tanh => x(0).tanh(),
            }
        }
    }
}
fn binary(op: Op, a: f64, b: f64) -> f64 {
    let t = |x: bool| x as u8 as f64;
    match op {
        Op::Add => a + b,
        Op::Sub => a - b,
        Op::Mul => a * b,
        Op::Div => a / b,
        Op::FloorDiv => (a / b).floor(),
        // Python's sign rule: the result follows the divisor
        Op::Mod => a - b * (a / b).floor(),
        Op::Pow => a.powf(b),
        Op::Lt => t(a < b),
        Op::Le => t(a <= b),
        Op::Gt => t(a > b),
        Op::Ge => t(a >= b),
        Op::Eq => t(a == b),
        Op::Ne => t(a != b),
        Op::And | Op::Or => unreachable!("short-circuited in run"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ev(s: &str) -> f64 {
        let e = Expr::parse(s, &["x", "var"]).unwrap_or_else(|e| panic!("{e}"));
        let v: Vec<f64> = e.names.iter().map(|n| match &**n { "x" => 2.0, "var" => -0.5, _ => 12.0 }).collect();
        e.eval(&v)
    }
    #[test]
    fn like_python() {
        for (s, want) in [
            ("1 + 2 * 3", 7.0), ("-2 ** 2", -4.0), ("2 ** 3 ** 2", 512.0), ("2 ** -1", 0.5), ("7 // 2 + 7 % 3", 4.0), ("-7 % 3", 2.0), ("(1 + 2) * 3", 9.0),
            ("x if x > 1 else 5", 2.0), ("1 if x < 1 else 2 if x == 2 else 3", 2.0), ("1 < x < 3", 1.0), ("1 < x < 2", 0.0), ("not x == 2 or var < 0 and 4", 4.0),
            ("frame / 24", 0.5), ("max(1, x, 3) - min(1, var)", 3.5), ("clamp(var)", 0.0), ("clamp(x, -1, 1)", 1.0), ("lerp(0, 10, 0.25)", 2.5), ("smoothstep(0, 1, 0.5)", 0.5),
            ("sin(pi / 2) + cos(0)", 2.0), ("1e-1 + .5", 0.6), ("round(2.5)", 2.0), ("round(1.234, 2)", 1.23), ("fmod(-7, 3)", -1.0), ("degrees(pi)", 180.0), ("+x - -x", 4.0), ("int(-2.7)", -2.0),
        ] {
            assert!((ev(s) - want).abs() < 1e-9, "{s} = {} wanted {want}", ev(s));
        }
        assert!((0.0..=1.0).contains(&ev("noise(frame * 0.1)")));
    }
    #[test]
    fn errors_say_what_to_do() {
        for (s, want) in [
            ("vra * 2", "did you mean `var`"), ("sinn(1)", "did you mean \"sin\""), ("1 +", "too early"), ("(1", "missing `)`"), ("1 if x", "`else`"), ("sin()", "takes 1 argument"),
            ("x = 3", "not allowed"), ("__import__('os')", "not allowed"), ("1 2", "did not expect `2`"), ("", "too early"), ("a.b", "not a number"),
        ] {
            let e = Expr::parse(s, &["x", "var"]).unwrap_err().to_string();
            assert!(e.contains(want), "{s}: {e}");
        }
        assert!(Expr::parse(&"(".repeat(100_000), &[]).is_err());
        assert!(Expr::parse(&"-".repeat(100_000), &[]).is_err());
        assert!(Expr::parse(&format!("{}1", "not ".repeat(100_000)), &[]).is_err());
    }
}
