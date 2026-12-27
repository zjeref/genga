//! What a character is: the description that people and agents write, and the numbers made from it.

use genga_core::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

macro_rules! choices {
    ($(#[$m:meta])* $name:ident { $($(#[$vm:meta])* $v:ident),* $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(rename_all = "snake_case")]
        #[schemars(inline)]
        pub enum $name { $($(#[$vm])* $v),* }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$v),*];
            pub fn word(self) -> String {
                serde_json::to_value(self).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
            }
        }
    };
}

choices!(Style {
    /// 6 to 7.5 heads, large eyes
    Anime,
    /// 2.5 to 3 heads
    Chibi,
    /// flat shapes, thick lines, dot pupils, noodle limbs
    Cartoon,
    /// smaller eyes, a modelled nose and mouth
    SemiReal,
});
choices!(Gender { Female, Male, Neutral });
choices!(FaceShape {
    Oval, Round, Heart, Long, Square, Sharp,
    /// hollow cheeks
    Gaunt,
    /// heavy jaw
    Broad,
});
choices!(Nose { Straight, Small, Pointed, Round, Broad, Hooked });
choices!(EyeShape {
    Round, Almond, Cat, Droopy, Narrow, Sharp, Sleepy,
    /// always shut in a smile; they open wide in surprise
    Closed,
    Dot,
});
choices!(Pupil { Round, Slit, Star, Heart, Ring, None });
choices!(HairStyle {
    Bald, Buzz, Short, Messy, Spiky,
    /// a mane of spikes down the back
    LongSpiky,
    Swept,
    /// everything combed back from the forehead
    SweptBack,
    /// short, neat, with a parting
    SidePart,
    /// long on top and combed back, sides shaved
    Undercut,
    /// long on top and falling to one side, sides shaved
    ShavedSides,
    Mohawk, Bob, Hime, LongStraight, Wavy, Curly, Afro, TwinTails, HighTwinTails,
    /// two thick corkscrew curls
    Ringlets,
    PonyTail, SidePony, Braid, TwinBraids,
    /// on top of the head
    Bun,
    /// at the nape
    LowBun,
    TwinBuns, HalfUp,
});
choices!(Beard {
    None,
    /// painted shadow of a beard
    Stubble,
    Moustache,
    /// chin and moustache
    Goatee,
    Short, Full, Long,
});
choices!(Fringe {
    /// strands between the eyes and beside them
    Natural,
    /// an even row of pointed locks above the eyes, with gaps
    Blunt,
    /// combed to one side
    Side,
    /// parted in the middle, framing the face
    Middle,
    /// brushed back
    Open,
    /// long, over one eye
    OverEye,
    /// short choppy pieces
    Choppy,
});
choices!(Top {
    None, TShirt, LongSleeve, Tank, Shirt, Blouse, PoloShirt, Sweater, Turtleneck, Hoodie, Sailor, Jersey,
    /// school jacket with a stand-up collar and golden buttons
    Gakuran,
    /// comes with its own skirt; `length` 1 = to the knee
    Dress,
    /// crossed collar, wide sleeves, broad belt (`color2`); comes with its own long skirt
    Kimono,
    /// long shirt to the knee with a small collar
    Kurta,
    /// blouse (`color2`), long skirt and the cloth over the shoulder
    Sari,
});
choices!(Bottom { None, Trousers, Jeans, Shorts, WideTrousers, Skirt, PleatedSkirt, LongSkirt, StraightSkirt, Leggings, SweatPants, Hakama, Churidar });
choices!(Over {
    None, Jacket, Blazer, Coat,
    /// almost to the ground
    LongCoat, Cardigan, Vest, Bomber, LabCoat,
    /// open Japanese jacket with wide sleeves
    Haori,
    Apron,
    /// breastplate, shoulder plates, arm guards
    Armour,
});
choices!(Shoes { None, Sneakers, Loafers, Boots, HighBoots, Sandals, Geta, Pumps, Juttis, Slippers });
choices!(Socks { None, Ankle, Crew, Knee, Over, Tights });
choices!(Print { Plain, Stripes, WideStripes, Checks, Tartan, Dots, Flowers, Star, Heart, Number, Border, Gradient, Camouflage });
choices!(Accessory {
    NeckTie,
    /// a small bow at the collar
    BowTie,
    /// a large bow with two ends at the collar
    Ribbon,
    // ---- face
    Glasses, RoundGlasses, SquareGlasses, Sunglasses,
    /// over mouth and nose
    Mask,
    /// over the character's right eye
    EyePatch,
    /// on the cheek
    Plaster,
    Earrings, HoopEarrings,
    // ---- head
    Cap, Beanie,
    /// felt hat
    Hat,
    StrawHat, WitchHat, Crown,
    /// around the forehead, with loose ends
    Headband,
    /// over the top from ear to ear
    Hairband,
    /// a large bow on top of the head
    HairRibbon,
    HairClip, HairFlower, Headphones, CatEars, Horns, Halo,
    // ---- neck and back
    Scarf, Choker, Cape, Backpack,
    /// at the hip on a strap across the chest
    SchoolBag, Satchel, Belt, PouchBelt, SwordHip, SwordBack, Gloves,
});

/// Face: everything optional.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
#[schemars(inline)]
pub struct FaceSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<FaceShape>,
    /// 0 thin .. 1 full
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cheeks: Option<f32>,
    /// 0 pointed .. 1 broad
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jaw: Option<f32>,
    /// size, 0 .. 2, 1 = usual
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nose: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nose_shape: Option<Nose>,
    /// 0.5 .. 2, 1 = usual
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mouth: Option<f32>,
    /// colour of the lips; left out = natural
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lips: Option<String>,
    /// 0 .. 1
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blush: Option<f32>,
    /// 0 .. 1
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freckles: Option<f32>,
    /// 0.5 .. 2; `pointed_ears` for elves
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ears: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pointed_ears: Option<bool>,
    /// lines of age, 0 .. 1; follows from `age`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrinkles: Option<f32>,
    /// a scar, as on a hero's cheek or over the eye: "cheek", "eye", "nose"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scar: Option<String>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
#[schemars(inline)]
pub struct EyeSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shape: Option<EyeShape>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// lower part of the iris; left out = a lighter tone of `color`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color2: Option<String>,
    /// colour of the character's right eye when it differs
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right_color: Option<String>,
    /// 0.6 .. 1.5, 1 = usual for the style
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f32>,
    /// degrees, + = outer corners up
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tilt: Option<f32>,
    /// 0.8 .. 1.2
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spacing: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pupil: Option<Pupil>,
    /// 0 .. 2: length of the lashes
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lashes: Option<f32>,
    /// 0.4 .. 2.5: thickness of the brows
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brows: Option<f32>,
    /// degrees, + = stern
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brow_angle: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brow_color: Option<String>,
    /// brows and upper lashes are drawn over the fringe, as in anime; true unless said otherwise
    #[serde(skip_serializing_if = "Option::is_none")]
    pub through_hair: Option<bool>,
    /// 0 .. 2: ink lines around the upper lashes, the iris, the brows and along the mouth, so that a large face is not empty where only lines count (line guides, pencil look)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<f32>,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
#[schemars(inline)]
pub struct HairSpec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<HairStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fringe: Option<Fringe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// second colour: tips, or single strands, see `mix`
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color2: Option<String>,
    /// how `color2` is used: "tips" (default), "inner", "streaks", "fringe", "half"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mix: Option<String>,
    /// 0.4 .. 2.5, 1 = usual for the style
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
    /// 0.6 .. 1.6
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
    /// the single strand that stands up
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ahoge: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub beard: Option<Beard>,
}
/// One piece of clothing: `"hoodie"` or `{"type": "hoodie", "color": "#..."}`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(inline)]
pub struct PieceSpec<T> {
    #[serde(rename = "type")]
    pub kind: T,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// trim, print, collar
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color2: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub print: Option<Print>,
    /// 0.5 .. 1.6, 1 = usual for the piece
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
    /// 0 tight .. 2 baggy, 1 = usual
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<f32>,
    /// sleeves: 0 none, 0.4 short, 1 to the wrist
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sleeves: Option<f32>,
}
impl<T> PieceSpec<T> {
    pub fn of(kind: T, color: &str) -> Self {
        PieceSpec { kind, color: Some(color.into()), color2: None, print: None, length: None, fit: None, sleeves: None }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
#[schemars(inline)]
pub enum Piece<T> {
    Word(T),
    Full(PieceSpec<T>),
}
impl<T: Clone> Piece<T> {
    pub fn full(&self) -> PieceSpec<T> {
        match self {
            Piece::Word(k) => PieceSpec { kind: k.clone(), color: None, color2: None, print: None, length: None, fit: None, sleeves: None },
            Piece::Full(p) => p.clone(),
        }
    }
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
#[schemars(inline)]
pub struct OutfitSpec {
    /// a finished set: see character.presets. Pieces given next to it replace those of the set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub top: Option<Piece<Top>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom: Option<Piece<Bottom>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub over: Option<Piece<Over>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shoes: Option<Piece<Shoes>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub socks: Option<Piece<Socks>>,
}

/// The whole description. Everything is optional; `seed` fills in what is left out.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields, default)]
pub struct Spec {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<Style>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gender: Option<Gender>,
    /// years: 5 .. 90
    #[serde(skip_serializing_if = "Option::is_none")]
    pub age: Option<f32>,
    /// metres
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<f32>,
    /// height measured in heads
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heads: Option<f32>,
    /// -1 slim .. 0 .. 1 heavy
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<f32>,
    /// 0 .. 1
    #[serde(skip_serializing_if = "Option::is_none")]
    pub muscle: Option<f32>,
    /// "porcelain", "fair", "light", "tan", "olive", "brown", "dark", "deep" or a colour
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skin: Option<String>,
    pub face: FaceSpec,
    pub eyes: EyeSpec,
    pub hair: HairSpec,
    pub outfit: OutfitSpec,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accessories: Option<Vec<Piece<Accessory>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// a light figure for games with at most this many triangles; 0 = the full one
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<u32>,
}

pub type Rgb = [f32; 3];

pub const SKINS: &[(&str, &str)] = &[
    ("porcelain", "#fff1e6"), ("fair", "#ffe8d8"), ("light", "#fbd9c0"), ("tan", "#edbd96"), ("olive", "#dcab7f"), ("brown", "#b67c55"), ("dark", "#8a5a3e"), ("deep", "#63402e"),
];

/// Numbers ready for building; nothing is optional any more.
#[derive(Clone, Debug)]
pub struct Person {
    pub style: Style,
    /// 0 female .. 1 male
    pub male: f32,
    pub age: f32,
    /// 1 = small child, 0 = grown up
    pub child: f32,
    pub height: f32,
    pub heads: f32,
    pub build: f32,
    pub muscle: f32,
    pub skin: Rgb,
    pub face: Face,
    pub eyes: Eyes,
    pub hair: Hair,
    pub top: PieceSpec<Top>,
    pub bottom: PieceSpec<Bottom>,
    pub over: PieceSpec<Over>,
    pub shoes: PieceSpec<Shoes>,
    pub socks: PieceSpec<Socks>,
    pub accessories: Vec<PieceSpec<Accessory>>,
    pub seed: u64,
    /// triangles a light figure may have
    pub faces: Option<u32>,
}
#[derive(Clone, Debug)]
pub struct Face {
    pub shape: FaceShape,
    pub cheeks: f32,
    pub jaw: f32,
    pub nose: f32,
    pub nose_shape: Nose,
    pub mouth: f32,
    pub lips: Option<Rgb>,
    pub blush: f32,
    pub freckles: f32,
    pub ears: f32,
    pub pointed: bool,
    pub wrinkles: f32,
    pub scar: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Eyes {
    pub shape: EyeShape,
    pub color: [Rgb; 2],
    pub color2: [Rgb; 2],
    pub size: f32,
    pub tilt: f32,
    pub spacing: f32,
    pub pupil: Pupil,
    pub lashes: f32,
    pub brows: f32,
    pub brow_angle: f32,
    pub brow_color: Option<Rgb>,
    pub through_hair: bool,
    pub lines: f32,
}
#[derive(Clone, Debug)]
pub struct Hair {
    pub style: HairStyle,
    pub fringe: Fringe,
    pub color: Rgb,
    pub color2: Option<Rgb>,
    pub mix: String,
    pub length: f32,
    pub volume: f32,
    pub ahoge: bool,
    pub beard: Beard,
}

/// `change` on top of `base`, objects key by key; `null` takes a key away.
pub fn merge(base: &mut Value, change: &Value) {
    match (base, change) {
        (Value::Object(b), Value::Object(c)) => {
            for (k, v) in c {
                if v.is_null() {
                    b.remove(k);
                } else if v.is_object() && b.get(k).is_some_and(|x| x.is_object()) {
                    merge(&mut b[k], v);
                } else if let (Some(Value::String(word)), true) = (b.get(k).cloned(), v.is_object() && v.get("type").is_none()) {
                    // "hoodie" + {"color": ..}
                    let mut piece = json!({ "type": word });
                    merge(&mut piece, v);
                    b.insert(k.clone(), piece);
                } else {
                    b.insert(k.clone(), v.clone());
                }
            }
        }
        (b, c) => *b = c.clone(),
    }
}

pub fn parse(name: &str, c: &str) -> Result<Rgb> {
    color::parse_color_str(c).map(|c| [c[0], c[1], c[2]]).map_err(|e| Error::invalid(format!("{name}: {e}")))
}
/// Colour as text, for code that knows it is right.
pub fn hex(c: &str) -> Rgb {
    color::parse_color_str(c).map(|c| [c[0], c[1], c[2]]).unwrap_or([0.8; 3])
}
/// What a piece usually looks like if nobody says a colour: colour and second colour, several to choose from.
pub fn usual_colors(word: &str) -> &'static [[&'static str; 2]] {
    match word {
        "dress" => &[["#7fb6d9", ""], ["#d98fa6", ""], ["#8fae7a", ""], ["#e3b64a", ""], ["#6d5a9c", ""]],
        "kimono" => &[["#4a5f9c", "#d8a24a"], ["#8c3b4a", "#e5d3a6"], ["#4f7a62", "#d9b45a"], ["#6b4f8a", "#e0c070"], ["#3a3f4d", "#a8453f"]],
        "sari" => &[["#c8413a", "#e3b64a"], ["#2f8a72", "#e9c85c"], ["#7a3f93", "#e3a84a"], ["#d9822b", "#8c2f3a"], ["#2f5fa8", "#e6e0d0"]],
        "kurta" => &[["#f0e6d0", ""], ["#8fb3c9", ""], ["#c9705a", ""], ["#6f8f6a", ""]],
        "gakuran" => &[["#23242e", ""]],
        "sailor" => &[["#fbfbfd", "#2b4a86"], ["#fbfbfd", "#26365f"], ["#2b3350", "#fbfbfd"]],
        "shirt" | "blouse" => &[["#fbfbfd", ""], ["#dfe8f2", ""], ["#f3ead8", ""]],
        "polo_shirt" => &[["#5f86b8", ""], ["#f4f4f6", "#2b4a86"], ["#7a9a72", ""]],
        "t_shirt" | "tank" | "long_sleeve" => &[["#f4f4f6", ""], ["#8fa7c4", ""], ["#d9705a", ""], ["#4a5568", ""], ["#e0c064", ""]],
        "jersey" => &[["#d8413a", "#ffffff"], ["#2b5fa8", "#ffffff"], ["#f2c33c", "#23242e"]],
        "hoodie" => &[["#8a93a6", ""], ["#d8543a", ""], ["#3f5f8a", ""], ["#e0b13c", ""], ["#4d5a4a", ""]],
        "sweater" | "turtleneck" => &[["#c9b08a", ""], ["#8c4a4f", ""], ["#55708c", ""], ["#3b3e4a", ""], ["#7d8f6d", ""]],
        "jeans" => &[["#3d5c92", ""], ["#2c3e63", ""], ["#7f9cc2", ""]],
        "trousers" | "wide_trousers" => &[["#3b4256", ""], ["#5b5148", ""], ["#7c7a70", ""], ["#2a2c36", ""]],
        "shorts" => &[["#8a7a5c", ""], ["#3b4256", ""], ["#5f7a92", ""]],
        "sweat_pants" => &[["#6b7180", ""], ["#2f3548", "#ffffff"]],
        "leggings" => &[["#2a2c36", ""]],
        "churidar" => &[["#f0e6d0", ""], ["#e8e4da", ""]],
        "hakama" => &[["#2f3a5c", ""], ["#3a3f4d", ""], ["#7a3540", ""]],
        "skirt" | "straight_skirt" | "long_skirt" => &[["#5a4a6d", ""], ["#7a5a48", ""], ["#3f5a72", ""], ["#a8574f", ""]],
        "pleated_skirt" => &[["#2b4a86", ""], ["#3b3e4a", ""], ["#7a3540", ""]],
        "blazer" => &[["#2b3a63", ""], ["#4a4038", ""], ["#33363f", ""]],
        "coat" => &[["#b08a5e", ""], ["#5b6478", ""], ["#7a3f3f", ""]],
        "long_coat" => &[["#33363f", ""], ["#6d5a45", ""], ["#3f4d46", ""]],
        "cardigan" => &[["#b9a487", ""], ["#7d8fae", ""], ["#a86d74", ""]],
        "vest" => &[["#6b6f7d", ""], ["#7a5c42", ""]],
        "bomber" => &[["#5a7a4a", "#2a2c36"], ["#8c3f3a", "#2a2c36"], ["#2f3a5c", "#d9d4c6"]],
        "jacket" => &[["#4a6a9c", ""], ["#7a5a40", ""], ["#3b3e4a", ""]],
        "lab_coat" => &[["#fbfbfd", ""]],
        "haori" => &[["#2f3a5c", ""], ["#7a3540", ""], ["#3f5f52", ""]],
        "apron" => &[["#f4efe4", ""], ["#c9705a", ""], ["#6f8f8a", ""]],
        "armour" => &[["#aab3c2", "#8a6a3c"], ["#5d6474", "#b8892f"]],
        _ => &[["#f4f4f6", ""]],
    }
}
pub fn usual_color(t: Top) -> &'static str {
    usual_colors(&t.word())[0][0]
}
fn within(name: &str, v: Option<f32>, a: f32, b: f32) -> Result<Option<f32>> {
    match v {
        Some(v) if !(v.is_finite() && v >= a && v <= b) => Err(Error::invalid(format!("{name} must be between {a} and {b}, not {v}"))),
        v => Ok(v),
    }
}

impl Spec {
    /// Fill in what is missing: from style, age and gender where they say something, else by seed.
    pub fn person(&self) -> Result<Person> {
        let seed = self.seed.unwrap_or(0);
        let mut rng = Rng::new(seed.wrapping_mul(0x9e37_79b9).wrapping_add(17));
        let mut roll: Vec<f32> = (0..64).map(|_| rng.f32()).collect();
        // the same place in the list means the same feature, whatever else is given
        let mut r = |i: usize| std::mem::replace(&mut roll[i], 0.5);
        let free = self.seed.is_some();
        let style = self.style.unwrap_or(Style::Anime);
        let gender = self.gender.unwrap_or(if free && r(0) < 0.5 { Gender::Male } else { Gender::Female });
        let male = match gender { Gender::Female => 0.0, Gender::Male => 1.0, Gender::Neutral => 0.45 };
        let age = within("age", self.age, 3.0, 110.0)?.unwrap_or(if free { 16.0 + (r(1) * 16.0).floor() } else { 18.0 });
        let child = 1.0 - smoothstep(4.0, 17.0, age);
        let grown = lerp(1.60, 1.75, male) + if free { (r(2) - 0.5) * 0.16 } else { 0.0 };
        let usual = match style {
            Style::Chibi => 1.0,
            Style::Cartoon => lerp(1.5, 1.1, child),
            _ => grown * lerp(1.0, 0.62, child.powf(1.15)),
        };
        let height = within("height", self.height, 0.2, 5.0)?.unwrap_or(usual);
        let heads = within("heads", self.heads, 1.8, 9.0)?.unwrap_or(match style {
            Style::Chibi => 2.75,
            Style::Cartoon => lerp(3.6, 3.0, child),
            Style::SemiReal => lerp(7.3, 5.2, child),
            Style::Anime => lerp(lerp(6.2, 6.7, male), 4.5, child),
        });
        let build = within("build", self.build, -1.0, 1.5)?.unwrap_or(if free { (r(3) - 0.5) * 0.7 } else { 0.0 });
        let muscle = within("muscle", self.muscle, 0.0, 1.0)?.unwrap_or(if free { r(4) * 0.4 * male } else { 0.15 * male });
        let skin = match &self.skin {
            None if free => hex(SKINS[(r(5).powi(2) * SKINS.len() as f32) as usize % SKINS.len()].1),
            None => hex("#ffe8d8"),
            Some(n) => match SKINS.iter().find(|s| s.0 == n.to_lowercase()) {
                Some(s) => hex(s.1),
                None => parse("skin", n).map_err(|_| Error::not_found("skin (or a colour)", n, SKINS.iter().map(|s| s.0)))?,
            },
        };
        let pick = |r: f32, n: usize| ((r * n as f32) as usize).min(n - 1);
        let f = &self.face;
        let shape = f.shape.unwrap_or(if free { FaceShape::ALL[pick(r(6), FaceShape::ALL.len())] } else if male > 0.6 { FaceShape::Sharp } else { FaceShape::Oval });
        let wiggle = |r: f32, by: f32| if free { (r - 0.5) * 2.0 * by } else { 0.0 };
        let face = Face {
            shape,
            cheeks: within("face.cheeks", f.cheeks, 0.0, 1.0)?.unwrap_or((lerp(0.45, 0.25, male) + 0.4 * child + wiggle(r(7), 0.2)).clamp(0.0, 1.0)),
            jaw: within("face.jaw", f.jaw, 0.0, 1.0)?.unwrap_or((lerp(0.3, 0.5, male) + 0.1 * child + wiggle(r(8), 0.18)).clamp(0.0, 1.0)),
            nose: within("face.nose", f.nose, 0.0, 2.5)?.unwrap_or(lerp(0.9, 1.15, male) * (1.0 - 0.35 * child) + wiggle(r(9), 0.2)),
            nose_shape: f.nose_shape.unwrap_or(if free { [Nose::Straight, Nose::Small, Nose::Pointed, Nose::Straight, Nose::Round, Nose::Broad][pick(r(25), 6)] } else { Nose::Straight }),
            mouth: within("face.mouth", f.mouth, 0.4, 2.5)?.unwrap_or(lerp(1.0, 1.12, male) * (1.0 - 0.1 * child) + wiggle(r(10), 0.12)),
            lips: f.lips.as_deref().map(|c| parse("face.lips", c)).transpose()?,
            blush: within("face.blush", f.blush, 0.0, 1.0)?.unwrap_or(lerp(0.4, 0.15, male) + 0.25 * child),
            freckles: within("face.freckles", f.freckles, 0.0, 1.0)?.unwrap_or(if free && r(11) > 0.93 { 0.8 } else { 0.0 }),
            ears: within("face.ears", f.ears, 0.4, 3.0)?.unwrap_or(1.0),
            pointed: f.pointed_ears.unwrap_or(false),
            wrinkles: within("face.wrinkles", f.wrinkles, 0.0, 1.0)?.unwrap_or(smoothstep(48.0, 80.0, age)),
            scar: match f.scar.as_deref() {
                Some(s) if !["cheek", "eye", "nose"].contains(&s) => return Err(Error::not_found("scar", s, ["cheek", "eye", "nose"])),
                s => s.map(String::from),
            },
        };
        let e = &self.eyes;
        const IRIS: [&str; 9] = ["#3f7fd6", "#7a4a2b", "#3fa06a", "#8a56c9", "#c98a2c", "#b8394a", "#4a5a78", "#2fa6a8", "#5b3a2a"];
        let one = match &e.color {
            Some(c) => parse("eyes.color", c)?,
            None => hex(if free { IRIS[pick(r(12), IRIS.len())] } else { "#3f7fd6" }),
        };
        let right = e.right_color.as_deref().map(|c| parse("eyes.right_color", c)).transpose()?.unwrap_or(one);
        let glow = |c: Rgb| { let [h, s, v] = color::rgb_to_hsv(c); color::hsv_to_rgb([h, s * 0.62, (v * 2.6 + 0.12).min(1.0)]) };
        let low = e.color2.as_deref().map(|c| parse("eyes.color2", c)).transpose()?;
        let eshape = e.shape.unwrap_or(if style == Style::Cartoon { EyeShape::Dot } else if free {
            [EyeShape::Round, EyeShape::Almond, EyeShape::Almond, EyeShape::Cat, EyeShape::Droopy, EyeShape::Sharp, EyeShape::Narrow][pick(r(13), 7)]
        } else if male > 0.6 && child < 0.4 { EyeShape::Sharp } else { EyeShape::Almond });
        let eyes = Eyes {
            shape: eshape,
            color: [one, right],
            color2: [low.unwrap_or(glow(one)), low.unwrap_or(glow(right))],
            size: within("eyes.size", e.size, 0.4, 2.0)?.unwrap_or(1.0 + wiggle(r(14), 0.08)) * lerp(1.0, 0.9, male) * lerp(1.0, 1.12, child) * lerp(1.0, 0.86, smoothstep(26.0, 60.0, age)),
            tilt: within("eyes.tilt", e.tilt, -30.0, 30.0)?.unwrap_or(match eshape { EyeShape::Cat => 9.0, EyeShape::Sharp => 7.0, EyeShape::Narrow => 5.0, EyeShape::Droopy => -7.0, EyeShape::Sleepy => -2.0, _ => 3.0 } + wiggle(r(15), 2.0)),
            spacing: within("eyes.spacing", e.spacing, 0.7, 1.4)?.unwrap_or(1.0 + wiggle(r(16), 0.04)),
            pupil: e.pupil.unwrap_or(Pupil::Round),
            lashes: within("eyes.lashes", e.lashes, 0.0, 2.5)?.unwrap_or(lerp(1.0, 0.25, male) * (1.0 - 0.3 * child)),
            brows: within("eyes.brows", e.brows, 0.2, 3.0)?.unwrap_or(lerp(0.8, 1.5, male) + wiggle(r(17), 0.2)),
            brow_angle: within("eyes.brow_angle", e.brow_angle, -40.0, 40.0)?.unwrap_or(lerp(-1.0, 6.0, male) + wiggle(r(18), 5.0)),
            brow_color: e.brow_color.as_deref().map(|c| parse("eyes.brow_color", c)).transpose()?,
            through_hair: e.through_hair.unwrap_or(true),
            lines: within("eyes.lines", e.lines, 0.0, 2.0)?.unwrap_or(1.0),
        };
        let h = &self.hair;
        const HAIRS: [&str; 14] = ["#1d1a22", "#2b1d1a", "#4a2d20", "#6d4326", "#9a6434", "#d9a441", "#f0d58c", "#b8442e", "#e0e4ec", "#e88fb0", "#3a4f9c", "#5d3c8c", "#2c7a78", "#30363f"];
        use HairStyle::*;
        let girls = [Bob, LongStraight, Wavy, TwinTails, PonyTail, Hime, Braid, Bun, HalfUp, SidePony, Curly, TwinBuns, TwinBraids, Messy, HighTwinTails, LowBun];
        let boys = [Short, Messy, Spiky, Swept, Undercut, Buzz, Curly, SidePart, Messy, SweptBack, Afro, PonyTail, LongSpiky, ShavedSides];
        let hstyle = h.style.unwrap_or(match (free, male > 0.6) {
            (false, false) => Bob,
            (false, true) => Messy,
            (true, true) => boys[pick(r(19), boys.len())],
            (true, false) => girls[pick(r(19), girls.len())],
        });
        let fringe = h.fringe.unwrap_or(match hstyle {
            Hime => Fringe::Blunt,
            Swept | SidePart => Fringe::Side,
            Buzz | Afro | Bald | Undercut | SweptBack | Mohawk | ShavedSides => Fringe::Open,
            Spiky | LongSpiky => Fringe::Choppy,
            _ if free => [Fringe::Natural, Fringe::Natural, Fringe::Side, Fringe::Middle, Fringe::Blunt, Fringe::Choppy][pick(r(20), 6)],
            _ => Fringe::Natural,
        });
        let color = match &h.color {
            Some(c) => parse("hair.color", c)?,
            None if age > 68.0 => hex("#dcdde2"),
            None if free && age > 52.0 => hex(["#77787f", "#a3a4ab", "#4a4340"][pick(r(21), 3)]),
            // only the young have pink and blue hair
            None => hex(if free { let n = if age > 38.0 { 5 } else { HAIRS.len() }; HAIRS[pick(r(21), n)] } else { "#4a2d20" }),
        };
        let mix = h.mix.clone().unwrap_or("tips".into());
        if !["tips", "inner", "streaks", "fringe", "half"].contains(&&*mix) {
            return Err(Error::not_found("hair.mix", &mix, ["tips", "inner", "streaks", "fringe", "half"]));
        }
        let hair = Hair {
            style: hstyle,
            fringe,
            color,
            color2: h.color2.as_deref().map(|c| parse("hair.color2", c)).transpose()?,
            mix,
            length: within("hair.length", h.length, 0.2, 3.0)?.unwrap_or(1.0 + wiggle(r(22), 0.15)),
            volume: within("hair.volume", h.volume, 0.4, 2.0)?.unwrap_or(1.0),
            ahoge: h.ahoge.unwrap_or(free && age < 26.0 && r(23) > 0.90),
            beard: h.beard.unwrap_or(Beard::None),
        };
        // clothes: the set, then single pieces
        let sets = super::presets::outfits();
        let usual = match (free, male > 0.6) {
            _ if style == Style::Cartoon => "casual",
            (false, false) => "school_blazer",
            (false, true) => "school_boy",
            // what people of that age wear
            (true, m) => {
                let own: &[&str] = match age {
                    a if a < 12.0 => if m { &["casual", "hoodie", "sport", "street"] } else { &["casual", "summer_dress", "hoodie", "knit"] },
                    a if a < 20.0 => if m { &["casual", "school_boy", "hoodie", "street", "sport"] } else { &["school_sailor", "school_blazer", "casual", "summer_dress", "hoodie", "street"] },
                    a if a < 60.0 => if m { &["suit", "casual", "street", "hoodie", "suit"] } else { &["office", "casual", "summer_dress", "knit", "street"] },
                    _ => if m { &["suit", "casual"] } else { &["knit", "office"] },
                };
                own[pick(r(24), own.len())]
            }
        };
        let set = self.outfit.preset.as_deref().unwrap_or(usual);
        let base = sets.get(set).ok_or_else(|| Error::not_found("outfit preset", set, sets.keys().map(|k| &**k)))?;
        fn take<T: Clone + for<'a> Deserialize<'a> + Serialize>(name: &str, own: &Option<Piece<T>>, set: &Value, none: T, luck: u8) -> Result<PieceSpec<T>> {
            let mut v = match &set[name] {
                Value::Null => json!({ "type": serde_json::to_value(&none)? }),
                Value::String(s) => json!({ "type": s }),
                v => v.clone(),
            };
            if let Some(p) = own {
                let mut c = serde_json::to_value(p.full())?;
                // another kind of piece does not inherit the length and print of the old one
                if c["type"] != v["type"] {
                    v = json!({});
                    if c.get("color").is_none() {
                        let all = usual_colors(c["type"].as_str().unwrap_or(""));
                        let [one, two] = all[(luck as usize).min(255) * all.len() / 256];
                        if all != usual_colors("") {
                            c["color"] = json!(one);
                            if !two.is_empty() && c.get("color2").is_none() {
                                c["color2"] = json!(two);
                            }
                        }
                    }
                }
                merge(&mut v, &c);
            }
            let p: PieceSpec<T> = serde_json::from_value(v)?;
            for (n, c) in [("color", &p.color), ("color2", &p.color2)] {
                if let Some(c) = c {
                    parse(&format!("outfit.{name}.{n}"), c)?;
                }
            }
            for (n, v, a, b) in [("length", p.length, 0.2, 2.5), ("fit", p.fit, 0.0, 3.0), ("sleeves", p.sleeves, 0.0, 1.2)] {
                within(&format!("outfit.{name}.{n}"), v, a, b)?;
            }
            Ok(p)
        }
        let o = &self.outfit;
        let mut luck = |i: usize| if free { (r(i) * 256.0) as u8 } else { 0 };
        // who says what somebody wears gets no jacket from a set nobody asked for
        let alone = o.preset.is_none() && (o.top.is_some() || o.bottom.is_some());
        let (mut top, mut bottom) = (take("top", &o.top, base, Top::TShirt, luck(30))?, take("bottom", &o.bottom, base, Bottom::Trousers, luck(31))?);
        // some tops bring the lower half with them
        let own = match top.kind { Top::Dress => Some(Bottom::Skirt), Top::Kimono => Some(Bottom::StraightSkirt), Top::Sari => Some(Bottom::LongSkirt), _ => None };
        if let (Some(kind), None) = (own, &o.bottom) {
            // a set may already have one that belongs to it
            if base["bottom"].is_null() || o.top.is_some() {
                let long = if top.kind == Top::Dress { top.length.unwrap_or(1.0) * 1.12 } else { 1.0 };
                let print = if top.kind == Top::Sari { Some(top.print.unwrap_or(Print::Border)) } else { top.print };
                bottom = PieceSpec { color2: top.color2.clone(), print, length: Some(long), fit: Some(if top.kind == Top::Dress { 1.7 } else { 1.0 }), ..PieceSpec::of(kind, top.color.as_deref().unwrap_or(usual_color(top.kind))) };
            }
        }
        // nobody goes without clothes
        if top.kind == Top::None {
            top = PieceSpec::of(Top::TShirt, "#f4f4f6");
        }
        if bottom.kind == Bottom::None {
            bottom = PieceSpec::of(Bottom::Shorts, "#3b4256");
        }
        let accessories = self.accessories.clone().unwrap_or_else(|| if alone { &Value::Null } else { base }["accessories"].as_array().map(|a| a.iter().filter_map(|a| serde_json::from_value(a.clone()).ok()).collect()).unwrap_or_default());
        let accessories: Vec<PieceSpec<Accessory>> = accessories.iter().map(Piece::full).collect();
        for a in &accessories {
            for c in [&a.color, &a.color2].into_iter().flatten() {
                parse(&format!("the colour of {}", a.kind.word()), c)?;
            }
            within(&format!("the length of {}", a.kind.word()), a.length, 0.2, 2.5)?;
        }
        Ok(Person {
            style, male, age, child, height, heads, build, muscle, skin, face, eyes, hair, top, bottom,
            over: take("over", &o.over, if alone { &Value::Null } else { base }, Over::None, luck(32))?,
            shoes: take("shoes", &o.shoes, base, Shoes::Sneakers, 0)?,
            socks: take("socks", &o.socks, base, Socks::None, 0)?,
            accessories, seed,
            faces: match self.faces.filter(|n| *n > 0) { Some(n) if !(3000..=100_000).contains(&n) => return Err(Error::invalid(format!("faces must be between 3000 and 100000 triangles, not {n}; 12000 to 15000 is usual for a game figure, without it the figure is made in full for pictures"))), n => n },
        })
    }
}
