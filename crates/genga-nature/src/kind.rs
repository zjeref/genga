//! What makes an oak an oak. Lengths are fractions of the height, unless it says otherwise.

use genga_core::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    /// tufts of leaves around a round crown
    #[default]
    Crown,
    /// one straight trunk with branches all around it, shorter towards the top
    Whorls,
    /// a bare trunk with long leaves at its top
    Palm,
}
/// How fine the wood is: sides and pieces of the trunk, of a limb, of thinner branches, of twigs. 0 = leave them out.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fine {
    pub sides: [usize; 4],
    pub pieces: [usize; 4],
}
fn near() -> Fine { Fine { sides: [11, 7, 5, 3], pieces: [8, 5, 3, 2] } }
fn middle() -> Fine { Fine { sides: [7, 5, 4, 0], pieces: [5, 3, 2, 0] } }
fn one() -> f32 { 1.0 }
fn roots() -> [usize; 2] { [4, 6] }

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kind {
    #[serde(default)]
    pub form: Form,
    /// metres, when nobody asks for another
    pub height: f32,
    /// radius of the trunk above its foot
    pub trunk: f32,
    /// radius of the thinnest twig
    pub tip: f32,
    /// limbs are this much thicker than what they carry asks for
    #[serde(default = "one")]
    pub stout: f32,
    /// how much wider the foot is, 0 = not at all
    pub flare: f32,
    /// how far the top stands beside the foot
    pub lean: f32,
    /// free trunk below the lowest limb
    pub clear: f32,
    /// where the crown begins and ends
    pub crown: [f32; 2],
    /// radius of the crown
    pub wide: f32,
    /// how lopsided it may be
    #[serde(default)]
    pub uneven: f32,
    /// tufts of leaves that make the outline; with whorls: branches in each of them; of a palm: its leaves
    pub clumps: usize,
    /// radius of one tuft
    #[serde(default)]
    pub clump: f32,
    /// its height for its width
    #[serde(default = "one")]
    pub flat: f32,
    /// how far down the crown they go: -1 = right to its bottom, 1 = only the top
    #[serde(default)]
    pub low: f32,
    /// the tufts stand together in masses with gaps between them: fewest and most; [0, 0] = spread evenly
    #[serde(default)]
    pub masses: [usize; 2],
    /// radius of one mass
    #[serde(default)]
    pub mass: f32,
    /// the trunk splits into its limbs within this much of the height above `clear`; 0 = they leave where they like
    #[serde(default)]
    pub fork: f32,
    /// ridges that run out into the ground
    #[serde(default = "roots")]
    pub roots: [usize; 2],
    /// how far its crown may stand beside its trunk
    #[serde(default)]
    pub aside: f32,
    /// tufts inside, so that nobody looks through
    #[serde(default)]
    pub inner: usize,
    /// limbs that leave the trunk; with whorls: how many whorls
    pub limbs: usize,
    /// degrees they rise
    pub rise: f32,
    /// how long a branch goes on along its parent before it turns away
    #[serde(default)]
    pub hug: f32,
    /// how much the ends turn up (below 0: they hang)
    pub lift: f32,
    /// crooked by this much of their length
    pub gnarl: f32,
    /// twigs in each tuft
    #[serde(default)]
    pub twigs: usize,
    /// pictures of leaves in each tuft, or along each branch
    pub cards: usize,
    /// more of them along each branch, between the tufts
    #[serde(default)]
    pub between: usize,
    /// width of one
    pub card: f32,
    /// how far its middle stands out, for its width
    #[serde(default)]
    pub cup: f32,
    /// 0 = lies on the tuft, 1 = stands out of it
    #[serde(default)]
    pub outward: f32,
    #[serde(default)]
    pub droop: f32,
    /// long hanging twigs in each tuft, and how long they are
    #[serde(default)]
    pub strands: (usize, f32),
    /// part of the cards that the middle step keeps
    pub middle: f32,
    /// keeps its leaves in winter
    #[serde(default)]
    pub evergreen: bool,
    /// it has none
    #[serde(default)]
    pub bare: bool,
    /// one walks through it
    #[serde(default)]
    pub soft: bool,
    #[serde(default = "near")]
    pub near_wood: Fine,
    #[serde(default = "middle")]
    pub middle_wood: Fine,
    pub leaf: Leaf,
    pub bark: Bark,
}
/// Leaves on their twig, as they are drawn into the picture. Lengths are fractions of the picture.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leaf {
    /// how they sit: tufts, pairs, needles, spray, frond, strand
    #[serde(default)]
    pub sit: Sit,
    /// lobed, oval, lance
    pub shape: String,
    pub length: f32,
    /// for its length
    pub width: f32,
    /// on each side
    #[serde(default)]
    pub lobes: u32,
    /// leaves at the end of each side twig
    #[serde(default)]
    pub tuft: u32,
    /// side twigs
    pub branches: u32,
    pub top: String,
    pub bottom: String,
    pub vein: String,
    pub twig: String,
    /// how much the leaves differ in colour
    pub vary: f32,
    /// colours before the leaves fall
    #[serde(default)]
    pub autumn: Vec<String>,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sit {
    /// many at the end of every twig (oak)
    #[default]
    Tufts,
    /// one after the other along the twigs (birch)
    Pairs,
    /// brushes of long needles (pine)
    Needles,
    /// flat branches full of short needles (spruce)
    Spray,
    /// one long leaf of many narrow ones (palm, fern)
    Frond,
    /// a long thin twig that hangs (willow)
    Strand,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Skin {
    #[default]
    Ridges,
    /// white and smooth with dark marks across
    Birch,
    /// the scars of old leaves, ring on ring
    Rings,
}
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bark {
    #[serde(default)]
    pub skin: Skin,
    /// metres that the picture covers
    pub size: f32,
    /// ridges across and along the picture
    pub ridges: [u32; 2],
    /// width of the furrows, 0 to 1
    pub gap: f32,
    pub deep: f32,
    pub crest: String,
    pub furrow: String,
    pub moss: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Season { Spring, #[default] Summer, Autumn, Winter }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Crown { #[default] Normal, Wide, Narrow, Sparse }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Style { #[default] Natural, LowPoly }

/// One tree that somebody wants. The same wish always gives the same tree.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Wish {
    pub kind: String,
    pub seed: u64,
    /// metres; its kind and its age decide otherwise
    pub height: Option<f32>,
    /// 0 young, 0.5 grown up, 1 very old
    pub age: f32,
    pub season: Season,
    pub crown: Crown,
    /// 0 upright, 1 bent by the wind of many years
    pub bend: f32,
    pub style: Style,
    /// snow on what looks to the sky
    pub snow: bool,
    /// a bush stops who runs into it
    pub collision: bool,
    /// "#rrggbb" of its leaves, its flower or its cap; none = as it is in nature
    pub color: Option<String>,
    /// size of one cell of the leaf picture; the bark gets twice that
    pub pixels: usize,
}
impl Default for Wish {
    fn default() -> Wish {
        Wish { kind: "oak".into(), seed: 1, height: None, age: 0.5, season: Season::Summer, crown: Crown::Normal, bend: 0.0, style: Style::Natural, snow: false, collision: false, color: None, pixels: 512 }
    }
}

const KINDS: &[(&str, &str)] = &[
    ("oak", include_str!("../kinds/oak.json")),
    ("birch", include_str!("../kinds/birch.json")),
    ("pine", include_str!("../kinds/pine.json")),
    ("spruce", include_str!("../kinds/spruce.json")),
    ("willow", include_str!("../kinds/willow.json")),
    ("palm", include_str!("../kinds/palm.json")),
    ("dead", include_str!("../kinds/dead.json")),
    ("sapling", include_str!("../kinds/sapling.json")),
    ("bush", include_str!("../kinds/bush.json")),
];

pub fn kinds() -> Vec<&'static str> {
    KINDS.iter().map(|k| k.0).collect()
}
fn mix(a: &str, b: &str, t: f32) -> String {
    let c = crate::paint::hex(a).lerp(crate::paint::hex(b), t) * 255.0;
    format!("#{:02x}{:02x}{:02x}", c.x as u8, c.y as u8, c.z as u8)
}
impl Kind {
    pub fn named(name: &str) -> Result<Kind> {
        let own = std::env::var("GENGA_NATURE").ok().and_then(|d| std::fs::read_to_string(std::path::Path::new(&d).join(format!("{name}.json"))).ok());
        let text = own.as_deref().or_else(|| KINDS.iter().find(|k| k.0 == name).map(|k| k.1)).ok_or_else(|| Error::not_found("kind of tree", name, kinds()))?;
        serde_json::from_str(text).map_err(|e| Error::invalid(format!("the kind \"{name}\": {e}")))
    }
    /// The kind as this wish wants it: its age, its season, its crown. Also gives the height in metres.
    pub fn for_wish(w: &Wish) -> Result<(Kind, f32)> {
        let mut k = Kind::named(&w.kind)?;
        for (what, v) in [("age", w.age), ("bend", w.bend)] {
            if !(0.0..=1.0).contains(&v) { return Err(Error::invalid(format!("`{what}` goes from 0 to 1, not {v}"))) }
        }
        if w.height.is_some_and(|h| !(0.3..=60.0).contains(&h)) { return Err(Error::invalid(format!("`height` is in metres, 0.3 to 60, not {}", w.height.unwrap()))) }
        // a number of a grown tree, as it is when young and when very old
        let age = |young: f32, old: f32| if w.age < 0.5 { lerp(young, 1.0, w.age * 2.0) } else { lerp(1.0, old, w.age * 2.0 - 1.0) };
        k.trunk *= age(0.62, 1.4);
        k.flare *= age(0.3, 1.35);
        k.gnarl *= age(0.7, 1.3);
        k.clear *= age(0.75, 0.95);
        let (moss, deep, size) = if w.age < 0.25 { (0.0, 0.45, 0.5) } else if w.age > 0.75 { (2.2, 1.2, 1.15) } else { (1.0, 1.0, 1.0) };
        k.bark.moss = (k.bark.moss * moss).min(0.6);
        k.bark.deep *= deep;
        k.bark.size *= size;
        k.leaf.length *= age(1.15, 1.0);
        k.card *= age(1.35, 0.97);
        if k.form == Form::Crown {
            // a young crown has fewer and larger tufts
            let n = (k.clumps as f32 * age(0.4, if k.soft { 1.0 } else { 1.08 })).round().max(4.0);
            if w.age > 0.5 { k.cards = (k.cards as f32 * k.clumps as f32 / n) as usize }
            k.clumps = n as usize;
            k.clump *= age(1.35, 0.96);
            k.limbs = ((k.limbs as f32 * age(0.7, if k.soft { 1.0 } else { 1.1 })).round() as usize).max(2);
            k.wide *= age(0.8, 1.08);
        } else if k.form == Form::Whorls {
            k.limbs = ((k.limbs as f32 * age(0.55, 1.1)).round() as usize).max(4);
            k.wide *= age(1.2, 0.95);
        }
        match w.crown {
            Crown::Normal => {}
            Crown::Wide => { k.wide *= 1.25; k.height *= 0.93; k.rise *= 0.75 }
            Crown::Narrow => { k.wide *= 0.68; k.clump *= 0.92; k.rise = (k.rise * 1.3).min(65.0) }
            Crown::Sparse => { k.clumps = (k.clumps * 2 / 3).max(3); k.inner = 0; k.cards = k.cards * 4 / 5; }
        }
        if let Some(c) = &w.color { k.leaf.bottom = mix(c, "#0c1a10", 0.38); k.leaf.vein = mix(c, "#f0f0c0", 0.3); k.leaf.top = c.clone() }
        let falls = !k.evergreen && !k.bare;
        match w.season {
            Season::Summer => {}
            Season::Spring => {
                let t = if k.evergreen { 0.18 } else { 0.42 };
                k.leaf.top = mix(&k.leaf.top, "#9cc04a", t);
                k.leaf.bottom = mix(&k.leaf.bottom, "#6f9a38", t);
                if falls { k.leaf.length *= 0.88 }
            }
            Season::Autumn => if falls && k.leaf.autumn.is_empty() { k.leaf.autumn = ["#c98a2b", "#b5611f", "#8f7a2c"].map(String::from).to_vec() },
            // twigs without leaves: fewer pictures, or they look like brown leaves
            Season::Winter => if falls {
                (k.bare, k.inner, k.between, k.twigs) = (true, 0, 0, 3);
                k.cards = (k.cards * 2 / 5).max(3);
                k.leaf.branches = k.leaf.branches.min(6);
                k.leaf.twig = mix(&k.leaf.twig, "#4a3b32", 0.75);
            },
        }
        if w.season != Season::Autumn || !falls { k.leaf.autumn.clear() }
        let h = w.height.unwrap_or(k.height * age(0.45, 1.15));
        Ok((k, h))
    }
}
