//! One error type for the whole suite. Messages are read by people *and* by agents, so every
//! error says what was wrong and, when we can tell, what to do instead.

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// A datablock, node, bone, socket... that does not exist. Built by [`Error::not_found`].
    #[error("{kind} \"{name}\" not found{hint}")]
    NotFound { kind: String, name: String, hint: String },
    /// A parameter or value that makes no sense.
    #[error("{0}")]
    Invalid(String),
    /// The request is fine but Genga cannot do it (yet, or on this machine).
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("{path}: {message}")]
    Io { path: String, message: String },
    #[error("{0}")]
    Other(String),
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl Error {
    pub fn invalid(msg: impl Into<String>) -> Self {
        Error::Invalid(msg.into())
    }
    pub fn other(msg: impl Into<String>) -> Self {
        Error::Other(msg.into())
    }
    pub fn unsupported(msg: impl Into<String>) -> Self {
        Error::Unsupported(msg.into())
    }
    pub fn io(path: impl AsRef<std::path::Path>, e: impl std::fmt::Display) -> Self {
        Error::Io { path: path.as_ref().display().to_string(), message: e.to_string() }
    }
    /// "object "Cub" not found; did you mean "Cube"? Available: Cube, Lamp"
    pub fn not_found<'a>(kind: &str, name: &str, available: impl IntoIterator<Item = &'a str>) -> Self {
        let all: Vec<&str> = available.into_iter().collect();
        let mut hint = String::new();
        if let Some(best) = closest(name, all.iter().copied()) {
            hint.push_str(&format!("; did you mean \"{best}\"?"));
        }
        if all.is_empty() {
            hint.push_str(&format!("; there are no {kind}s"));
        } else {
            let shown = all.iter().take(20).copied().collect::<Vec<_>>().join(", ");
            let more = if all.len() > 20 { format!(" and {} more", all.len() - 20) } else { String::new() };
            hint.push_str(&format!("{} Available: {shown}{more}", if hint.is_empty() { "." } else { "" }));
        }
        Error::NotFound { kind: kind.into(), name: name.into(), hint }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Invalid(e.to_string())
    }
}

/// Closest candidate by edit distance, if it is close enough to be a likely typo.
pub fn closest<'a>(name: &str, candidates: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let n = name.to_lowercase();
    candidates
        .into_iter()
        .map(|c| {
            let l = c.to_lowercase();
            let d = if !n.is_empty() && (l.contains(&n) || n.contains(&l)) { 1 } else { edit_distance(&n, &l) };
            (d, c)
        })
        .min_by_key(|(d, _)| *d)
        .filter(|(d, c)| *d <= 1 + c.len().max(name.len()) / 3)
        .map(|(_, c)| c)
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let cost = if ca == *cb { prev } else { 1 + prev.min(row[j]).min(row[j + 1]) };
            prev = std::mem::replace(&mut row[j + 1], cost);
        }
    }
    row[b.len()]
}
