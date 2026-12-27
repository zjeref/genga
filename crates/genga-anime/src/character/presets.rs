//! Finished outfits and a cast of characters.

use genga_core::*;

type Set = IndexMap<&'static str, Value>;

pub fn outfits() -> Set {
    [
        ("casual", json!({ "top": { "type": "t_shirt", "color": "#f6f4ee", "color2": "#e0473f" }, "bottom": { "type": "jeans", "color": "#3d5a8c" }, "shoes": { "type": "sneakers", "color": "#f4f4f6" }, "socks": "ankle" })),
        ("hoodie", json!({ "top": { "type": "hoodie", "color": "#e8b23c" }, "bottom": { "type": "jeans", "color": "#2f3b57" }, "shoes": { "type": "sneakers", "color": "#e9e9ee" }, "socks": "ankle" })),
        ("school_blazer", json!({ "top": { "type": "shirt", "color": "#fbfbfd" }, "over": { "type": "blazer", "color": "#2d3a63" }, "bottom": { "type": "pleated_skirt", "color": "#5a6a94", "color2": "#c9d2ea", "print": "tartan" }, "socks": { "type": "knee", "color": "#262a3c" }, "shoes": { "type": "loafers", "color": "#4a2c20" }, "accessories": ["ribbon"] })),
        ("school_boy", json!({ "top": { "type": "shirt", "color": "#fbfbfd" }, "over": { "type": "blazer", "color": "#2d3a63" }, "bottom": { "type": "trousers", "color": "#4c5263" }, "socks": "crew", "shoes": { "type": "loafers", "color": "#2f211c" }, "accessories": ["neck_tie"] })),
        ("school_sailor", json!({ "top": { "type": "sailor", "color": "#fbfbfd", "color2": "#2b4a86" }, "bottom": { "type": "pleated_skirt", "color": "#2b4a86" }, "socks": { "type": "knee", "color": "#fbfbfd" }, "shoes": { "type": "loafers", "color": "#4a2c20" }, "accessories": ["ribbon"] })),
        ("street", json!({ "top": { "type": "t_shirt", "color": "#efe9dc" }, "over": { "type": "bomber", "color": "#5a7a4a", "color2": "#2a2c36" }, "bottom": { "type": "trousers", "color": "#3b4256" }, "shoes": { "type": "boots", "color": "#33261f" }, "socks": "crew" })),
        ("sport", json!({ "top": { "type": "jersey", "color": "#d8413a", "color2": "#ffffff", "print": "number" }, "bottom": { "type": "shorts", "color": "#ffffff" }, "shoes": { "type": "sneakers", "color": "#d8413a" }, "socks": { "type": "crew", "color": "#ffffff" } })),
        ("summer_dress", json!({ "top": { "type": "blouse", "color": "#fff6ea", "sleeves": 0.3 }, "bottom": { "type": "skirt", "color": "#7fb6d9", "length": 1.25 }, "shoes": { "type": "pumps", "color": "#e8e0d2" }, "socks": "none" })),
        ("suit", json!({ "top": { "type": "shirt", "color": "#fbfbfd" }, "over": { "type": "blazer", "color": "#33363f" }, "bottom": { "type": "trousers", "color": "#33363f" }, "socks": { "type": "crew", "color": "#22242c" }, "shoes": { "type": "loafers", "color": "#1f1815" }, "accessories": ["neck_tie"] })),
        ("office", json!({ "top": { "type": "blouse", "color": "#fbfaf6" }, "over": { "type": "cardigan", "color": "#b9a487" }, "bottom": { "type": "trousers", "color": "#3a3f4e" }, "socks": "ankle", "shoes": { "type": "loafers", "color": "#3a2a24" } })),
        ("knit", json!({ "top": { "type": "sweater", "color": "#a8687a" }, "bottom": { "type": "long_skirt", "color": "#5a5468" }, "socks": { "type": "crew", "color": "#cfc8bd" }, "shoes": { "type": "loafers", "color": "#3a2a24" } })),
    ]
    .into_iter()
    .collect()
}

/// Characters that are ready to use; anything given next to the name replaces a part.
pub fn cast() -> Set {
    [
        ("girl", json!({ "gender": "female", "age": 16 })),
        ("boy", json!({ "gender": "male", "age": 17 })),
        ("sailor_girl", json!({ "gender": "female", "age": 16, "face": { "shape": "oval" }, "hair": { "style": "long_straight", "fringe": "blunt", "color": "#23222c" }, "eyes": { "shape": "almond", "color": "#7a4a2b" }, "outfit": { "preset": "school_sailor" } })),
        ("blond_boy", json!({ "gender": "male", "age": 18, "face": { "shape": "sharp" }, "hair": { "style": "messy", "fringe": "side", "color": "#d9a441" }, "eyes": { "shape": "sharp", "color": "#3fa06a" }, "outfit": { "preset": "street" } })),
        ("athlete", json!({ "gender": "female", "age": 19, "skin": "brown", "hair": { "style": "pony_tail", "color": "#2b1d1a" }, "eyes": { "color": "#c98a2c" }, "outfit": { "preset": "sport" } })),
        ("office_man", json!({ "gender": "male", "age": 38, "skin": "light", "hair": { "style": "undercut", "color": "#30363f" }, "eyes": { "color": "#4a5a78" }, "outfit": { "preset": "suit" } })),
        ("teacher", json!({ "gender": "female", "age": 32, "hair": { "style": "bun", "color": "#6d4326" }, "eyes": { "color": "#3fa06a" }, "outfit": { "preset": "office" } })),
        ("child", json!({ "gender": "male", "age": 7, "hair": { "style": "short", "color": "#4a2d20" }, "outfit": { "preset": "casual" } })),
        ("grandmother", json!({ "gender": "female", "age": 74, "height": 1.52, "hair": { "style": "bun", "color": "#dcdde2" }, "outfit": { "preset": "knit" } })),
        ("chibi_girl", json!({ "style": "chibi", "gender": "female", "age": 16, "hair": { "style": "bob", "color": "#e88fb0" }, "outfit": { "preset": "school_sailor" } })),
    ]
    .into_iter()
    .collect()
}
