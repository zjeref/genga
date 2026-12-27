//! What a thing is: by its name, or by what a picture shows; how large such things are, and how they
//! are drawn so that a good model comes out.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// two legs, two arms: people, goblins, robots
    Human,
    /// four legs
    Beast,
    /// two legs, two wings
    Bird,
    /// has wheels
    Vehicle,
    /// a lid or a door turns
    Openable,
    /// something in it turns by itself: propeller, windmill
    Machine,
    /// sways in the wind
    Plant,
    /// lives and moves in another way: snake, spider, fish
    Other,
    /// stands still
    Object,
}
/// A thing with a name.
pub struct Known {
    pub word: &'static str,
    pub kind: Kind,
    /// metres
    pub height: f32,
}
macro_rules! known {
    ($($kind:ident: $($word:literal $height:literal),*;)*) => { &[$($(Known { word: $word, kind: Kind::$kind, height: $height }),*),*] };
}
fn words(text: &str) -> Vec<String> {
    text.to_lowercase().split(|c: char| !c.is_alphabetic()).map(String::from).collect()
}
/// Whether the text speaks of something on the head; without it, hair would be taken for a hat.
pub fn has_hat(text: &str) -> bool {
    const HATS: [&str; 13] = ["hat", "helmet", "helm", "cap", "crown", "tiara", "beret", "turban", "wizard", "witch", "cowboy", "cowgirl", "pirate"];
    words(text).iter().any(|w| HATS.iter().any(|h| w == h || w.strip_suffix('s') == Some(h)))
}
/// The usual height of things. What makes somebody a person comes first: a samurai cat walks on two legs.
const KNOWN: &[Known] = known! {
    Human: "samurai" 1.7, "knight" 1.8, "warrior" 1.8, "wizard" 1.75, "witch" 1.7, "soldier" 1.8, "ninja" 1.7, "pirate" 1.8, "princess" 1.65, "king" 1.8, "queen" 1.7, "goblin" 1.2, "orc" 2.0, "elf" 1.75, "dwarf" 1.3, "gnome" 0.6, "troll" 2.6, "ogre" 2.6, "giant" 4.0, "zombie" 1.75, "skeleton" 1.75, "vampire" 1.8, "robot" 1.8, "android" 1.8, "astronaut" 1.9, "farmer" 1.75, "policeman" 1.8, "child" 1.2, "baby" 0.75, "boy" 1.4, "girl" 1.4, "woman" 1.68, "lady" 1.68, "man" 1.8, "person" 1.75, "human" 1.75, "monkey" 0.8, "gorilla" 1.7;
    Beast: "fox" 0.45, "wolf" 0.85, "dog" 0.6, "puppy" 0.3, "cat" 0.3, "kitten" 0.18, "lion" 1.2, "tiger" 1.1, "leopard" 0.8, "panda" 0.9, "bear" 1.3, "horse" 1.7, "pony" 1.2, "unicorn" 1.8, "donkey" 1.3, "zebra" 1.5, "cow" 1.5, "bull" 1.6, "pig" 0.8, "boar" 0.9, "sheep" 0.9, "lamb" 0.5, "goat" 0.8, "deer" 1.4, "moose" 2.0, "camel" 2.1, "giraffe" 5.0, "elephant" 3.2, "rhino" 1.7, "hippo" 1.5, "rabbit" 0.35, "bunny" 0.35, "squirrel" 0.2, "mouse" 0.06, "rat" 0.1, "hedgehog" 0.15, "turtle" 0.2, "frog" 0.08, "crocodile" 0.5, "lizard" 0.1, "dinosaur" 3.0, "dragon" 3.0;
    Bird: "bird" 0.2, "chicken" 0.4, "rooster" 0.5, "duck" 0.4, "goose" 0.7, "swan" 1.0, "eagle" 0.8, "hawk" 0.5, "owl" 0.4, "crow" 0.35, "raven" 0.4, "parrot" 0.35, "pigeon" 0.3, "penguin" 0.9, "ostrich" 2.3, "flamingo" 1.3;
    Vehicle: "car" 1.45, "taxi" 1.5, "jeep" 1.8, "van" 2.1, "truck" 3.0, "lorry" 3.5, "bus" 3.1, "tank" 2.4, "tractor" 2.7, "motorcycle" 1.1, "motorbike" 1.1, "scooter" 1.1, "bicycle" 1.05, "bike" 1.05, "locomotive" 4.0, "train" 3.8, "wagon" 1.8, "cart" 1.1, "skateboard" 0.12;
    Machine: "windmill" 12.0, "turbine" 40.0, "propeller" 1.0, "helicopter" 3.5, "fan" 0.4, "crane" 20.0, "waterwheel" 4.0;
    Openable: "chest" 0.6, "crate" 0.6, "box" 0.4, "door" 2.1, "gate" 2.4, "cupboard" 1.9, "wardrobe" 2.0, "cabinet" 1.2, "fridge" 1.8, "safe" 0.8, "suitcase" 0.5, "coffin" 0.6, "mailbox" 1.2;
    Plant: "tree" 6.0, "palm" 8.0, "bush" 1.0, "shrub" 1.0, "flower" 0.4, "rose" 0.5, "tulip" 0.4, "sunflower" 1.8, "cactus" 0.6, "fern" 0.6, "grass" 0.3, "plant" 0.6, "bonsai" 0.4;
    Other: "snake" 0.15, "spider" 0.1, "fish" 0.2, "shark" 1.2, "whale" 4.0, "octopus" 0.6, "crab" 0.1, "scorpion" 0.1, "snail" 0.05, "worm" 0.03, "bee" 0.02, "butterfly" 0.05, "ghost" 1.6, "slime" 0.5;
    Object: "sword" 1.1, "dagger" 0.35, "axe" 0.8, "hammer" 0.9, "mace" 0.8, "spear" 2.0, "bow" 1.4, "shield" 0.9, "staff" 1.7, "helmet" 0.3, "gun" 0.2, "rifle" 0.3, "sneaker" 0.12, "shoe" 0.12, "boot" 0.3, "hat" 0.15, "sofa" 0.85, "couch" 0.85, "chair" 0.9, "stool" 0.5, "table" 0.75, "desk" 0.75, "bed" 0.6, "lamp" 0.5, "candle" 0.2, "cup" 0.1, "mug" 0.1, "bottle" 0.3, "vase" 0.35, "bowl" 0.1, "plate" 0.03, "burger" 0.1, "hamburger" 0.1, "pizza" 0.04, "cake" 0.15, "apple" 0.08, "book" 0.25, "clock" 0.3, "barrel" 0.9, "bucket" 0.35, "rock" 0.6, "stone" 0.4, "mushroom" 0.15, "pumpkin" 0.3, "potion" 0.15, "coin" 0.03, "gem" 0.05, "key" 0.1, "house" 6.0, "cottage" 5.0, "castle" 25.0, "tower" 15.0, "tent" 2.0, "well" 2.2, "bridge" 3.0, "fence" 1.1, "sign" 1.8, "statue" 2.2, "ship" 18.0, "boat" 1.5, "sailboat" 9.0, "aeroplane" 4.0, "airplane" 4.0, "plane" 4.0, "rocket" 30.0, "guitar" 1.0, "piano" 1.2;
};
/// The first thing of the list that is named, alone or in the plural.
pub fn known(text: &str) -> Option<&'static Known> {
    let words = words(text);
    KNOWN.iter().find(|k| words.iter().any(|w| w == k.word || w.strip_suffix('s') == Some(k.word)))
}
/// What the text speaks of, as asset.create understands it: the word, the kind and the usual height in metres.
pub fn guess(text: &str) -> Option<(&'static str, String, f32)> {
    known(text).map(|k| (k.word, json!(k.kind).as_str().unwrap_or_default().to_string(), k.height))
}
/// The usual height in metres of a kind: "human" 1.75.
pub fn usual_height(kind: &str) -> Option<f32> {
    serde_json::from_value::<Kind>(json!(kind)).ok().map(Kind::height)
}

/// A neutral view that is drawn: its file, the side for `gen.model` ("" = leave it to the generator), and what
/// the painter is told.
pub struct Look {
    pub file: &'static str,
    pub side: &'static str,
    pub words: &'static str,
}
/// Seen from the front, the model gets the best face.
const HUMAN: &[Look] = &[
    Look { file: "front.png", side: "front", words: "The same character without anything in its hands, standing upright in a neutral A-pose, arms straight and held 40 degrees away from the body, both hands empty, palms facing down, fingers straight and a little apart, legs straight and slightly apart, seen exactly from the front" },
    Look { file: "side.png", side: "left", words: "The same character in exactly the same pose, turned by 90 degrees, seen exactly from its left side in profile" },
    Look { file: "back.png", side: "back", words: "The same character in exactly the same pose, seen exactly from behind, same A-pose, arms held away from the body. It wears exactly what it wears in picture 1, nothing more and nothing less, and all of it goes round to the back" },
];
const BEAST_QUARTER: &str = "The same animal in the same standing pose on four straight legs, level back, seen from the front at an angle, a three-quarter view. The neck is not turned: the muzzle points along the body to the left edge of the picture, so the far cheek is hidden behind the nose. It looks past the viewer";
/// When the head in the first one was turned another way than from the side.
const BEAST_AGAIN: Look = Look { file: "quarter_2.png", side: "", words: BEAST_QUARTER };
/// Legs show best from the side, so that comes first.
const BEAST: &[Look] = &[
    Look { file: "side.png", side: "left", words: "Turn this animal into a standing one: it stands on all four legs like a horse, seen exactly from its left side in profile. The back is level, the hips are as high as the shoulders, the hind legs are long and straight like the front legs, all four paws flat on the ground and apart from each other, the head looks straight ahead. The tail stretches out straight and level behind the body, one simple shape that ends in the colour that its tip has in the picture" },
    Look { file: "quarter.png", side: "", words: BEAST_QUARTER },
    Look { file: "back.png", side: "back", words: "The same animal in the same standing pose, turned, now seen exactly from behind: the back of the head, the back, one tail towards the viewer, four straight legs" },
];
const BIRD: &[Look] = &[
    Look { file: "front.png", side: "front", words: "The same bird standing upright on both legs, wings half spread to the sides, looking straight ahead, seen exactly from the front" },
    Look { file: "side.png", side: "left", words: "The same bird in exactly the same pose, turned by 90 degrees, seen exactly from its left side in profile" },
    Look { file: "back.png", side: "back", words: "The same bird in exactly the same pose, seen exactly from behind" },
];
/// From an angle a picture shows more of the depth: for the shape, when the first view did not do.
const QUARTER: Look = Look { file: "quarter.png", side: "front_left", words: "The same character in exactly the same pose, the whole figure, seen in three-quarter view from the front left and slightly from above: body and face turned 35 degrees to the left edge of the picture" };

/// Only what covers skin is taken from this picture.
pub const SHORTS: &str = "The same picture with one change: under its clothes the character now wears plain dark brown shorts that reach almost to the knees, so that no skin is seen on hips and thighs. Everything else, clothes, armour, face and pose, stays exactly as it is";
/// The head alone, large enough for eyes, mouth and hair.
pub const HEAD: &str = "Picture 1, but only its head and its bare neck: everything below the neck is gone and the neck ends cleanly, no clothes, no shoulders. The head itself stays exactly as it is in picture 1, with the same outline, the same width and length of the face, the same nose, the same mouth, the same ears and the same hair or hat. Large in the picture with a margin around it. Seen exactly from the front, eyes open and looking straight ahead";

impl Kind {
    /// The view for a second try at the shape, where the first is seen straight from the front.
    pub fn second_look(self) -> Option<&'static Look> {
        match self {
            Kind::Human | Kind::Bird => Some(&QUARTER),
            Kind::Beast => Some(&BEAST_AGAIN),
            _ => None,
        }
    }
    pub fn has_face(self) -> bool {
        matches!(self, Kind::Human | Kind::Bird | Kind::Beast)
    }
    /// "a figure on two legs"
    pub fn words(self) -> &'static str {
        match self {
            Kind::Human => "a figure on two legs",
            Kind::Beast => "an animal on four legs",
            Kind::Bird => "a bird",
            Kind::Vehicle => "a vehicle",
            Kind::Openable => "a thing that opens",
            Kind::Machine => "a machine",
            Kind::Plant => "a plant",
            Kind::Other => "a creature",
            Kind::Object => "a thing",
        }
    }
    /// metres, when nothing else is known
    pub fn height(self) -> f32 {
        match self {
            Kind::Human => 1.75,
            Kind::Beast => 0.8,
            Kind::Bird => 0.4,
            Kind::Vehicle => 1.5,
            Kind::Openable => 0.8,
            Kind::Machine => 2.0,
            Kind::Plant => 1.0,
            Kind::Other => 0.5,
            Kind::Object => 0.5,
        }
    }
    /// The neutral views in the order in which they are drawn. None: the picture is taken as it is.
    pub fn looks(self) -> &'static [Look] {
        match self {
            Kind::Human => HUMAN,
            Kind::Beast => BEAST,
            Kind::Bird => BIRD,
            _ => &[],
        }
    }
    /// The view that the model is made from.
    pub fn main(self) -> usize {
        (self == Kind::Beast) as usize
    }
}
