//! What a model is.

use super::*;
use genga_vision::{Words, at, beast, person, views::Body};

pub(super) struct Guess {
    pub kind: Kind,
    /// what it was taken for: "treasure chest"
    pub word: &'static str,
    pub sure: f32,
}
pub(super) fn find(s: &mut Session, objects: &[String]) -> Result<Guess> {
    let net = Words::load().map_err(|e| Error::invalid(format!("say what the model is in `kind` ({}): {e}", Kind::ALL.map(|k| k.name()).join(", "))))?;
    let e = s.eval();
    let words = net.around(&Body::of(&s.doc, &e, Some(objects)))?;
    // the kind with the most votes, not the single best word
    let votes = Kind::ALL.map(|k| words.iter().filter(|w| w.kind == k.name()).map(|w| w.sure).sum::<f32>());
    let (kind, sure) = Kind::ALL.into_iter().zip(votes).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let word = words.iter().find(|w| w.kind == kind.name()).map_or(kind.name(), |w| w.word);
    if sure < 0.5 {
        s.note(format!("it looks like a {word}, but that is not certain; if that is wrong pass `kind`"));
    }
    Ok(Guess { kind, word, sure })
}
/// People stand on two legs, animals on four; anything else has to be said.
pub(super) fn by_shape(s: &mut Session, objects: &[String]) -> Result<Kind> {
    let e = s.eval();
    let body = Body::of(&s.doc, &e, Some(objects));
    if person::shape(&body).is_ok_and(|j| at::HIP.iter().all(|i| j.at[*i].is_some_and(|s| s.sure > person::GUESSED))) {
        return Ok(Kind::Human);
    }
    if beast::shape(&body, &Whole::of(s, objects)?.mesh)?.sure > 0.6 {
        return Ok(Kind::Beast);
    }
    Err(Error::invalid(format!("say what the model is in `kind` ({}); or \"joints\": \"network\" lets a neural network name it", Kind::ALL.map(|k| k.name()).join(", "))))
}
