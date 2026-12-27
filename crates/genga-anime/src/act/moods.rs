//! Feelings: which face shape shows them, how strongly, and what the body does.

type Shapes = &'static [(&'static str, f32)];

/// A feeling with all words for it.
pub struct Mood {
    pub words: &'static [&'static str],
    /// face shapes that show it, best first: characters have different ones
    pub shapes: Shapes,
    /// while the mouth is needed for speaking; empty = the same
    pub talking: Shapes,
    /// spine, head, shoulders
    pub posture: &'static str,
}
const fn m(words: &'static [&'static str], shapes: Shapes, talking: Shapes, posture: &'static str) -> Mood {
    Mood { words, shapes, talking, posture }
}
/// The first word of each is the name.
pub const MOODS: &[Mood] = &[
    m(&["neutral", "none", "normal"], &[], &[], "sp:0,0,0"),
    m(&["happy", "joy", "joyful", "glad", "cheerful", "pleased", "playful", "joking"], &[("happy", 1.0), ("relaxed", 1.0)], &[("smile", 1.0), ("happy", 0.45), ("relaxed", 0.7)], "sp:-3,0,0 hd:-3,3,0 as:2,0"),
    m(&["smile", "content", "hopeful", "calm", "grateful", "friendly", "nostalgic"], &[("smile", 0.8), ("happy", 0.4), ("relaxed", 0.6)], &[], "sp:-1,0,0 hd:-1,4,0 as:-1,0"),
    m(&["gentle", "warm", "tender", "kind", "loving", "softly", "touched", "fond"], &[("gentle", 1.0), ("smile", 0.8), ("happy", 0.4), ("relaxed", 0.6)], &[], "sp:-1,0,0 hd:1,5,0 as:-1,0"),
    m(&["relieved", "relief"], &[("relieved", 1.0), ("smile", 0.8), ("happy", 0.4), ("relaxed", 0.6)], &[], "sp:3,0,0 hd:3,3,0 as:-4,2"),
    m(&["overjoyed", "ecstatic", "euphoric"], &[("overjoyed", 1.0), ("laugh", 1.0), ("happy", 1.0)], &[("smile", 1.0), ("happy", 0.6)], "sp:-6,0,0 hd:-7,3,0 as:8,2"),
    m(&["braveSmile", "brave smile", "smiling through tears", "bittersweet"], &[("braveSmile", 1.0), ("smile", 0.8), ("happy", 0.4)], &[], "sp:2,0,0 hd:4,4,0 as:2,4"),
    m(&["excited", "thrilled", "eager", "delighted"], &[("starry", 1.0), ("happy", 1.0), ("surprised", 0.4)], &[("smile", 1.0), ("happy", 0.5)], "sp:-5,0,0 hd:-5,3,0 as:6,2"),
    m(&["laugh", "laughing", "amused"], &[("laugh", 1.0), ("happy", 1.0), ("relaxed", 1.0)], &[("smile", 1.0), ("happy", 0.5)], "sp:-4,0,0 hd:-7,3,0 as:5,2"),
    m(&["sad", "sorrow", "hurt", "sorry", "disappointed", "lonely", "heartbroken", "regretful", "melancholic", "bitter"], &[("sad", 1.0), ("angry", 0.2)], &[("sad", 0.85)], "sp:7,0,0 hd:11,2,0 as:-4,5"),
    m(&["tearful", "teary", "close to tears"], &[("tearful", 1.0), ("sad", 1.0)], &[], "sp:6,0,0 hd:9,2,0 as:1,6"),
    m(&["sobbing"], &[("sobbing", 1.0), ("cry", 1.0), ("sad", 1.0)], &[("tearful", 1.0), ("sad", 1.0)], "sp:14,0,0 hd:16,2,0 as:6,8"),
    m(&["cry", "crying"], &[("cry", 1.0), ("sad", 1.0)], &[("sad", 1.0)], "sp:10,0,0 hd:14,2,0 as:3,7"),
    m(&["worried", "anxious", "nervous", "concerned", "uneasy", "pleading", "urgent", "impatient", "hurried"], &[("worried", 1.0), ("sad", 0.6), ("surprised", 0.3)], &[], "sp:3,0,0 hd:2,4,0 as:4,5"),
    m(&["callOut", "calling", "calling out", "call out", "crying out", "desperate", "panicked"], &[("callOut", 1.0), ("shout", 1.0), ("surprised", 0.6)], &[("worried", 1.0), ("sad", 0.8)], "sp:7,0,0 hd:-5,0,0 as:8,5"),
    m(&["terrified", "horrified"], &[("terrified", 1.0), ("dizzy", 0.6), ("surprised", 0.8), ("sad", 0.8)], &[("worried", 1.0), ("sad", 0.9)], "sp:-4,0,0 hd:-4,3,0 as:14,7"),
    m(&["scared", "afraid", "frightened", "fear"], &[("dizzy", 0.6), ("surprised", 0.7), ("sad", 0.7)], &[("sad", 0.8), ("surprised", 0.4)], "sp:4,0,0 hd:-3,3,0 as:12,6"),
    m(&["furious", "enraged", "raging"], &[("furious", 1.0), ("angry", 1.0)], &[("angry", 1.0)], "sp:7,0,0 hd:5,0,0 as:9,5"),
    m(&["angry", "anger", "mad"], &[("angry", 1.0), ("sad", 0.2)], &[("angry", 0.85)], "sp:4,0,0 hd:6,0,0 as:6,3"),
    m(&["annoyed", "irritated", "grumpy", "stern", "cold"], &[("angry", 0.45), ("sad", 0.2)], &[], "sp:0,0,0 hd:3,-4,3 as:2,0"),
    m(&["serious", "determined", "firm", "brave", "resolute", "focused"], &[("angry", 0.3)], &[], "sp:-2,0,0 hd:3,0,0 as:1,-2"),
    m(&["shout", "shouting", "yell"], &[("shout", 1.0), ("angry", 0.8), ("surprised", 0.5)], &[("angry", 0.6)], "sp:6,0,0 hd:-4,0,0 as:7,4"),
    m(&["surprised", "surprise", "shock", "shocked", "amazed", "startled", "astonished"], &[("surprised", 1.0), ("happy", 0.4)], &[("surprised", 0.5)], "sp:-6,0,0 hd:-4,0,0 as:7,2"),
    m(&["stunned", "speechless", "dumbfounded", "frozen"], &[("stunned", 1.0), ("surprised", 0.8)], &[], "sp:-3,0,0 hd:-2,0,0 as:4,1"),
    m(&["shy", "embarrassed", "bashful", "flustered", "blushing"], &[("shy", 1.0), ("relaxed", 0.4), ("happy", 0.3)], &[], "sp:4,0,0 hd:9,-6,8 as:5,5"),
    m(&["relaxed", "peaceful"], &[("relaxed", 1.0), ("happy", 0.5)], &[("smile", 0.6), ("relaxed", 0.5)], "sp:1,0,0 hd:1,3,0 as:-2,0"),
    m(&["tired", "sleepy", "exhausted", "bored", "weary"], &[("sleepy", 1.0), ("relaxed", 0.5)], &[("sleepy", 0.6), ("relaxed", 0.3)], "sp:8,0,0 hd:9,5,0 as:-5,3"),
    m(&["thinking", "thoughtful", "doubtful", "confused", "curious", "wondering", "dreamy", "puzzled", "unsure", "hesitant"], &[("thinking", 1.0), ("sad", 0.3)], &[("thinking", 0.6), ("sad", 0.3)], "sp:1,0,0 hd:2,8,-6 as:1,0"),
    m(&["proud", "smug", "teasing", "cocky", "confident", "mischievous"], &[("smirk", 1.0), ("grin", 0.6), ("happy", 0.4)], &[("smirk", 0.7), ("smile", 0.7), ("happy", 0.3)], "sp:-6,0,0 hd:-5,-4,0 as:2,-3"),
    m(&["disgust", "disgusted"], &[("disgust", 1.0), ("angry", 0.5)], &[], "sp:-4,0,0 hd:-3,-5,9 as:4,2"),
];
/// A feeling by any of its words; endings like "-ly" do not matter.
pub fn mood(word: &str) -> Option<&'static Mood> {
    let w = word.trim().to_lowercase();
    let find = |w: &str| MOODS.iter().find(|m| m.words.iter().any(|x| x.eq_ignore_ascii_case(w)));
    let ing = |w: &str| -> Option<String> { Some(w.strip_suffix("ing")?.to_string()) };
    find(&w).or_else(|| find(w.strip_suffix("ly")?)).or_else(|| find(&format!("{}y", w.strip_suffix("ily")?)))
        // smiling, blushing, crying
        .or_else(|| find(&format!("{}e", ing(&w)?))).or_else(|| find(&ing(&w)?))
        .or_else(|| find(w.strip_prefix("very ").or(w.strip_prefix("a bit ")).or(w.strip_prefix("a little "))?))
}
