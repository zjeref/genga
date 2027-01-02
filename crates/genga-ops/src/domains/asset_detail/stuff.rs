//! What the surfaces of a model are made of, and the words for it. The picture model paints what it is told: with
//! "metal stays metal" green skin turns to gold, with "the grey helmet is iron" everything stays what it is.

use genga_core::glam::{Vec3, vec2};
use genga_gen::detail::Skin;

pub struct Stuff {
    pub name: &'static str,
    /// other words for it; the first ones of the list win
    also: &'static [&'static str],
    /// what is seen of it from near, after "is ..."
    tail: &'static str,
    /// roughness and metal
    finish: (f32, f32),
    grain: f32,
    relief: f32,
}
const fn stuff(name: &'static str, also: &'static [&'static str], tail: &'static str, finish: (f32, f32), grain: f32, relief: f32) -> Stuff {
    Stuff { name, also, tail, finish, grain, relief }
}
const STUFF: &[Stuff] = &[
    stuff("painted metal", &["car paint", "lacquered metal"], "with fine scratches and small chips at the edges", (0.42, 0.1), 1.2, 0.6),
    stuff("painted wood", &["lacquered wood"], "with fine wood grain and small chips at the edges", (0.6, 0.0), 1.0, 0.9),
    stuff("rusty iron", &["rust", "rusty metal", "rusted"], "with fine scratches and spots of rust", (0.7, 0.35), 1.5, 1.0),
    stuff("steel", &["chrome", "polished iron"], "with very fine scratches", (0.34, 0.65), 1.8, 0.6),
    stuff("iron", &["metal", "wrought iron", "lead"], "with fine scratches and small dents", (0.44, 0.6), 1.8, 0.75),
    stuff("gold", &["golden", "gilded"], "with fine scratches", (0.34, 0.75), 1.6, 0.7),
    stuff("brass", &["bronze", "copper"], "with fine scratches", (0.38, 0.7), 1.6, 0.7),
    stuff("silver", &[], "with fine scratches", (0.3, 0.7), 1.6, 0.6),
    stuff("leather", &["suede", "hide"], "with fine grain and stitched seams", (0.62, 0.0), 1.1, 1.0),
    stuff("skin", &["flesh"], "smooth with very fine pores", (0.55, 0.0), 0.8, 0.75),
    stuff("scales", &["scale", "scaly"], "covered with small fine scales", (0.55, 0.0), 1.0, 1.0),
    stuff("fur", &["furry", "fleece", "coat of hair"], "short and dense with fine single hairs", (0.92, 0.0), 0.5, 0.9),
    stuff("feathers", &["feather", "plumage", "feathered"], "small and dense with fine barbs", (0.8, 0.0), 0.6, 0.9),
    stuff("hair", &["beard", "mane"], "in fine single strands", (0.6, 0.0), 0.8, 0.9),
    stuff("wool", &["knitted", "knit"], "with fine knitted stitches", (0.95, 0.0), 0.4, 1.1),
    stuff("silk", &["satin", "velvet"], "with a very fine weave", (0.5, 0.0), 0.6, 0.6),
    stuff("cloth", &["fabric", "linen", "cotton", "canvas", "textile", "denim"], "with a fine weave and stitched seams", (0.9, 0.0), 0.5, 0.9),
    stuff("bark", &[], "with deep fine cracks", (0.95, 0.0), 0.4, 1.4),
    stuff("wood", &["wooden", "oak", "pine", "timber", "plank", "planks", "bamboo", "walnut"], "with fine grain, small knots and fine cracks", (0.74, 0.0), 0.9, 1.1),
    stuff("brick", &["bricks"], "with rough pores and thin mortar", (0.92, 0.0), 0.4, 1.2),
    stuff("marble", &[], "with fine veins", (0.3, 0.0), 0.8, 0.5),
    stuff("stone", &["rock", "granite", "concrete", "cobblestone", "slate", "sandstone"], "with small chips, fine cracks and a rough grain", (0.9, 0.0), 0.5, 1.3),
    stuff("plaster", &["stucco", "clay", "mud"], "with fine cracks and a rough grain", (0.93, 0.0), 0.4, 1.0),
    stuff("bone", &["horn", "ivory", "tooth", "teeth", "claw"], "with fine cracks and small pits", (0.5, 0.0), 0.8, 0.9),
    stuff("rubber", &["tyre", "tire", "tyres", "tires"], "with fine wear and dust", (0.85, 0.0), 0.5, 0.8),
    stuff("plastic", &[], "with very fine scratches", (0.4, 0.0), 0.9, 0.4),
    stuff("ceramic", &["porcelain", "tile", "tiles", "enamel"], "with very fine cracks in the glaze", (0.25, 0.0), 0.8, 0.4),
    stuff("paper", &["parchment", "cardboard"], "with fine fibres and small creases", (0.9, 0.0), 0.4, 0.7),
    stuff("rope", &["straw", "wicker", "hay", "thatch"], "with fine single fibres", (0.95, 0.0), 0.4, 1.3),
    stuff("leaves", &["leaf", "grass", "petals", "petal", "moss"], "with fine veins", (0.65, 0.0), 0.7, 0.8),
    stuff("crystal", &["gem", "gemstone", "glass"], "with fine facets and tiny flaws", (0.15, 0.0), 0.5, 0.4),
];
impl Stuff {
    pub fn skin(&self) -> Skin {
        Skin { finish: Some(self.finish), grain: self.grain, relief: self.relief, living: ["skin", "scales", "fur"].contains(&self.name) }
    }
}
/// For what nobody knows: the detail, but no other surface.
pub const UNKNOWN: Skin = Skin { finish: None, grain: 0.8, relief: 0.8, living: false };

pub fn words_of(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()).map(String::from).collect()
}
/// The material that a text names, and the words it was named with. Longer names count more: painted wood is no wood.
pub fn named(text: &str) -> Option<(&'static Stuff, &'static str)> {
    let words = words_of(text);
    let has = |name: &str| { let n: Vec<&str> = name.split(' ').collect(); words.windows(n.len()).any(|w| w.iter().zip(&n).all(|(a, b)| a == b)) };
    STUFF.iter().flat_map(|s| std::iter::once(&s.name).chain(s.also).map(move |n| (s, *n))).filter(|(_, n)| has(n)).max_by_key(|(_, n)| n.split(' ').count() * 100 + n.len())
}
pub fn get(name: &str) -> &'static Stuff {
    STUFF.iter().find(|s| s.name == name).unwrap_or(&STUFF[4])
}
pub fn names() -> impl Iterator<Item = &'static str> {
    STUFF.iter().map(|s| s.name)
}
/// "The grey helmet is iron with fine scratches and small dents." `of`: the words of the caller, when there are any.
pub fn sentence(color: &str, noun: &str, of: Option<&str>, stuff: &Stuff) -> String {
    let what = if noun.contains(color) || color.is_empty() { noun.to_string() } else { format!("{color} {noun}") };
    let is = if noun.ends_with('s') && !noun.ends_with("ss") || noun.contains(" and ") { "are" } else { "is" };
    match stuff.name {
        // they are what they are called
        "skin" | "fur" | "feathers" | "hair" | "scales" | "leaves" if of.is_none() => format!("The {what} {is} {}.", stuff.tail),
        // the brown wood has fine grain
        n if of.is_none() && noun.trim_end_matches('s') == n.trim_end_matches('s') => format!("The {what} {} {}.", if is == "are" { "have" } else { "has" }, stuff.tail.trim_start_matches("with ")),
        n => format!("The {what} {is} {} {}.", of.unwrap_or(n), stuff.tail),
    }
}

/// The word for a surface alone: in a picture of legs "trousers" get painted anew, and "a goblin" gets a head.
pub fn surface(noun: &str, of: Option<&str>, stuff: &Stuff) -> String {
    match noun {
        _ if of.is_some() => noun.into(),
        "metal parts" => "metal".into(),
        "body" | "stones" | "bones" => noun.into(),
        _ => stuff.name.into(),
    }
}
/// What a colour is called.
pub fn color(c: Vec3) -> &'static str {
    let (l, chroma, h) = (c.x, vec2(c.y, c.z).length(), c.z.atan2(c.y).to_degrees().rem_euclid(360.0));
    // a tinted grey by its tint, else the painter takes it for one of the other colours
    if (5.5..14.0).contains(&chroma) && l > 34.0 && l < 88.0 {
        match h {
            h if !(40.0..325.0).contains(&h) => return "pinkish grey",
            h if h < 82.0 && chroma < 11.0 => return "brownish grey",
            h if h > 200.0 && h < 300.0 && chroma > 7.0 => return "bluish grey",
            _ => {}
        }
    }
    if chroma < 9.0 {
        return match l { l if l > 88.0 => "white", l if l > 66.0 => "light grey", l if l > 32.0 => "grey", l if l > 13.0 => "dark grey", _ => "black" };
    }
    match h {
        h if !(22.0..345.0).contains(&h) => if l > 68.0 { "pink" } else if l < 25.0 { "dark red" } else { "red" },
        h if h < 48.0 => if l > 70.0 { "skin-coloured" } else if l < 24.0 { "dark brown" } else if chroma > 52.0 { "orange-red" } else { "red-brown" },
        h if h < 74.0 => if l < 26.0 { "dark brown" } else if chroma > 50.0 && l > 50.0 { "orange" } else if l > 66.0 { "beige" } else { "brown" },
        h if h < 98.0 => if l < 26.0 { "dark brown" } else if chroma > 40.0 { "yellow" } else if l > 72.0 { "cream-coloured" } else if l < 48.0 { "olive-brown" } else { "beige" },
        h if h < 165.0 => if l < 30.0 { "dark green" } else { "green" },
        h if h < 205.0 => "turquoise",
        h if h < 255.0 => if l > 60.0 { "light blue" } else { "blue" },
        h if h < 308.0 => if l < 24.0 { "dark blue" } else { "blue" },
        _ => if l > 70.0 { "pink" } else { "purple" },
    }
}
/// Does a word for a colour mean this one? "red" is also a red-brown.
pub fn is_color(word: &str, c: Vec3) -> bool {
    let name = color(c);
    let near: &[&str] = match word {
        "gray" | "silver" => &["grey", "light grey", "dark grey"],
        "golden" | "gold" | "yellow" => &["yellow", "orange"],
        "red" => &["red-brown", "orange-red", "dark red"],
        "brown" => &["red-brown", "dark brown", "olive-brown", "orange", "beige"],
        "black" => &["dark grey", "dark brown"],
        "white" => &["light grey", "cream-coloured"],
        "beige" | "cream" | "tan" => &["cream-coloured", "skin-coloured", "beige"],
        "orange" => &["orange-red"],
        "blue" => &["dark blue", "light blue", "turquoise"],
        _ => &[],
    };
    name == word || near.contains(&name) || name.split(['-', ' ']).any(|p| p == word)
}

/// What is known about one of the main colours of a model.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    pub color: Vec3,
    /// parts of what the close-ups show: all of it, on metal, on helmets and plates
    pub share: f32,
    pub metal: f32,
    pub armour: f32,
    pub skin: bool,
    /// on top of a head without a hat
    pub hair: bool,
    /// what is worn where most of it is: "trousers", "boots", "shirt", or nothing
    pub place: &'static str,
}
/// What it most likely is, and what to call it. Nothing where it could as well be something else: a wrong word is worse
/// than none.
pub fn guess(kind: &str, what: &str, g: &Look) -> Option<(&'static str, &'static str)> {
    let is = |list: &str| words_of(what).iter().any(|w| list.split(' ').any(|l| l == w || Some(l) == w.strip_suffix('s')));
    let (l, chroma, h) = (g.color.x, vec2(g.color.y, g.color.z).length(), g.color.z.atan2(g.color.y).to_degrees().rem_euclid(360.0));
    let grey = chroma < 11.0 && l > 22.0 && l < 92.0;
    let brown = (18.0..85.0).contains(&h) && chroma >= 6.0 && l < 58.0 && chroma < 62.0;
    let golden = (62.0..100.0).contains(&h) && chroma > 34.0 && l > 42.0;
    match kind {
        "human" => {
            let furry = is("cat fox dog wolf bear rabbit bunny lion tiger mouse rat raccoon monkey gorilla panda animal teddy");
            let scaly = is("lizard dragon crocodile snake fish");
            if is("robot android mech") {
                return if grey || golden || g.metal > 0.5 { Some(("iron", "metal parts")) } else { Some(("painted metal", "parts")) };
            }
            if is("skeleton") && l > 55.0 && chroma < 35.0 {
                return Some(("bone", "bones"));
            }
            if g.hair {
                return Some(if furry { ("fur", "fur") } else { ("hair", "hair") });
            }
            if g.skin {
                return Some(if furry { ("fur", "fur") } else if scaly { ("scales", "scales") } else { ("skin", "skin") });
            }
            let fights = is(FIGHTERS);
            // on a plate also its dark places
            if grey && g.metal > 0.5 && fights || g.armour > 0.3 && chroma < 14.0 && l > 9.0 || is("knight") && chroma < 15.0 && l > 30.0 {
                return Some(("iron", "metal parts"));
            }
            if golden && g.share < 0.12 {
                return Some(("brass", "metal parts"));
            }
            // little brown things are belts and straps wherever they hang, little black ones are gaps
            let small = g.share < 0.08;
            if small && l < 16.0 && chroma < 9.0 {
                return None;
            }
            let noun = match g.place { _ if small && brown && g.place != "boots" => "belt and straps", "" => "clothes", p => p };
            if g.armour < 0.3 && l < 36.0 && !small && !g.place.is_empty() && (brown || chroma < 12.0) {
                return Some((if fights || g.place == "boots" { "leather" } else { "cloth" }, noun));
            }
            if brown && (fights || small || g.place == "boots") {
                return Some(("leather", noun));
            }
            (g.armour < 0.3 && (chroma > 14.0 || !(20.0..92.0).contains(&l))).then_some(("cloth", noun))
        }
        "beast" => {
            let bare = is("elephant hippo rhino rhinoceros pig boar hairless");
            let scaly = is("lizard crocodile turtle dinosaur dragon frog triceratops");
            if g.share < 0.03 {
                return None;
            }
            Some(if bare { ("skin", "skin") } else if scaly { ("scales", "scales") } else { ("fur", "fur") })
        }
        "bird" => (g.share > 0.05 && !(golden && g.share < 0.12)).then_some(("feathers", "feathers")),
        "plant" => if (90.0..170.0).contains(&h) && chroma > 8.0 { Some(("leaves", "leaves")) } else { (brown && is("tree palm bonsai pine")).then_some(("bark", "bark")) },
        "other" => (is("snake fish shark lizard") && g.share > 0.05).then_some(if is("shark") { ("skin", "skin") } else { ("scales", "scales") }),
        _ => {
            let wooden = is("chest crate box barrel door gate cupboard wardrobe cabinet coffin drawers table desk chair stool bench bed house cottage hut cart wagon wheelbarrow shield bow bridge windmill ladder well ship boat sign guitar hammer axe mace spear staff bucket fence tower torch sofa shelf sword dagger pickaxe shovel weapon club");
            let hard = is("chest barrel sword dagger axe hammer mace spear shield helmet lamp lantern gun rifle key cart wagon safe anvil armour torch bucket door gate pickaxe shovel weapon");
            // nearly all of it is metal, also what is black or white
            let steel = is("sword dagger axe lamp lantern gun rifle key anvil helmet safe");
            let stony = is("rock stone statue tombstone castle tower well bridge house cottage wall fountain ruin grave");
            if steel && chroma < 11.0 {
                return Some(("iron", "metal parts"));
            }
            if grey && (hard || g.metal > 0.6) && !(stony && g.metal < 0.6) {
                return Some(("iron", "metal parts"));
            }
            if golden && g.metal > 0.5 || golden && g.share < 0.12 && hard {
                return Some(("brass", "metal parts"));
            }
            if grey && stony {
                return Some(("stone", "stones"));
            }
            if (brown || (45.0..85.0).contains(&h) && chroma > 12.0 && chroma < 50.0) && wooden && g.metal < 0.6 {
                return Some(("wood", "wood"));
            }
            if kind == "vehicle" && chroma > 20.0 && is("car taxi jeep van truck lorry bus tractor motorcycle locomotive train") {
                return Some(("painted metal", "body"));
            }
            None
        }
    }
}
/// Who wears iron and leather.
pub const FIGHTERS: &str = "knight goblin orc warrior soldier samurai dwarf viking barbarian guard gladiator paladin ranger archer hunter pirate king troll ogre rogue bandit thief adventurer";
/// What is worn on a head.
pub const HATS: &[&str] = &["helmet", "helm", "hat", "cap", "crown", "hood", "beret", "turban", "tiara", "bonnet", "beanie"];
/// Where on a figure something is worn, from the ground (0) to the top (1).
pub fn worn(noun: &str) -> Option<(f32, f32)> {
    let is = |list: &str| words_of(noun).iter().any(|w| list.split(' ').any(|l| l == w || Some(l) == w.strip_suffix('s')));
    if is("boot shoe sandal sneaker slipper") {
        Some((0.0, 0.2))
    } else if is("trouser pant jean leggings kilt skirt short loincloth") {
        Some((0.15, 0.55))
    } else if is("shirt tunic jacket vest coat robe dress blouse sweater hoodie jerkin gown kimono") {
        Some((0.35, 0.85))
    } else {
        None
    }
}
/// What a stiff part of asset.create is called in a picture.
pub fn part(name: &str) -> &'static str {
    match name.split('_').next().unwrap_or_default() {
        h if HATS.contains(&h) => HATS.iter().find(|x| **x == h).unwrap(),
        "shoulder" => "shoulder plates",
        "forearm" => "forearm guards",
        "shin" => "shin guards",
        "chest" => "breast plate",
        "belt" => "belt",
        "lid" => "lid",
        "door" => "door",
        _ => "",
    }
}

/// "the helmet and the plates are iron, the belt is brown leather" as pairs: helmet = iron ...
pub fn told(text: &str) -> Vec<(String, String)> {
    let text = text.replace(" and the ", ", the ");
    let mut out: Vec<(String, String)> = vec![];
    let mut wait: Vec<String> = vec![];
    for part in text.split([',', ';', '.', '\n']).map(str::trim).filter(|p| !p.is_empty()) {
        let cut = [" is made of ", " are made of ", " is ", " are ", " made of ", ": "].iter().find_map(|w| part.split_once(w));
        let clean = |t: &str| t.trim().trim_start_matches("the ").trim_start_matches("The ").trim_start_matches("a ").trim().to_string();
        match cut {
            Some((what, of)) => {
                // "the helmet, the plates are iron"
                out.extend(wait.drain(..).filter(|w| named(w).is_none()).map(|w| (w, clean(of))));
                out.push((clean(what), clean(of)));
            }
            None => wait.push(clean(part)),
        }
    }
    // "iron helmet", "leather belt": the thing comes behind the material
    for w in wait {
        out.extend(inside(&w));
    }
    out
}
/// Pairs of a material and the thing behind it, wherever they stand in a text.
pub fn inside(text: &str) -> Vec<(String, String)> {
    let w = words_of(text);
    let stop = ["and", "with", "in", "on", "of", "the", "a", "an", "style", "cartoon", "realistic"];
    (0..w.len().saturating_sub(1)).filter(|i| named(&w[*i]).is_some() && !stop.contains(&&*w[i + 1]) && named(&w[i + 1]).is_none()).map(|i| (w[i + 1].clone(), w[i].clone())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_become_materials() {
        let l = |a: &str, b: &str| (a.to_string(), b.to_string());
        assert_eq!(told("The helmet and the plates are iron, the belt is brown leather."), [l("helmet", "iron"), l("plates", "iron"), l("belt", "brown leather")]);
        assert_eq!(inside("a small goblin warrior with an iron helmet and a leather belt, cartoon style"), [l("helmet", "iron"), l("belt", "leather")]);
        assert_eq!(named("old painted wood").unwrap().0.name, "painted wood");
        assert!(named("something else").is_none());
        assert_eq!(sentence("grey", "helmet", None, get("iron")), "The grey helmet is iron with fine scratches and small dents.");
        assert_eq!(sentence("green", "skin", None, get("skin")), "The green skin is smooth with very fine pores.");
        assert_eq!(sentence("brown", "wood", None, get("wood")), "The brown wood has fine grain, small knots and fine cracks.");
        assert_eq!(sentence("brown", "straps", Some("old brown leather"), get("leather")), "The brown straps are old brown leather with fine grain and stitched seams.");
    }
    #[test]
    fn colors_have_names() {
        let c = |r: u8, g: u8, b: u8| genga_gen::likeness::lab(genga_core::color::srgb8_to_linear([r, g, b]).into());
        for (rgb, name) in [([107, 124, 53], "green"), ([121, 118, 119], "grey"), ([111, 64, 48], "red-brown"), ([250, 250, 250], "white"), ([20, 20, 20], "black"), ([40, 70, 200], "blue"), ([200, 30, 30], "red")] {
            assert!(color(c(rgb[0], rgb[1], rgb[2])) == name || is_color(name, c(rgb[0], rgb[1], rgb[2])), "{rgb:?} is {}", color(c(rgb[0], rgb[1], rgb[2])));
        }
    }
}
