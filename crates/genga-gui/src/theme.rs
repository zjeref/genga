//! Colours and fonts, after Blender's dark theme. Use these constants; do not invent new greys.

use egui::Color32;

/// between areas
pub const GAP: Color32 = Color32::from_gray(0x18);
pub const HEADER: Color32 = Color32::from_gray(0x30);
/// background of property editors
pub const PANEL: Color32 = Color32::from_gray(0x30);
/// a box inside a panel
pub const PANEL_HEAD: Color32 = Color32::from_gray(0x3d);
/// background of lists, graphs, node trees
pub const WELL: Color32 = Color32::from_gray(0x1d);
pub const VIEW: Color32 = Color32::from_gray(0x3d);
pub const WIDGET: Color32 = Color32::from_gray(0x54);
pub const WIDGET_HOVER: Color32 = Color32::from_gray(0x65);
pub const FIELD: Color32 = Color32::from_gray(0x1d);
pub const TEXT: Color32 = Color32::from_gray(0xe6);
pub const TEXT_DIM: Color32 = Color32::from_gray(0x98);
/// selected rows, pressed buttons, checked boxes
pub const ACCENT: Color32 = Color32::from_rgb(0x47, 0x72, 0xb3);
pub const SELECTED: Color32 = Color32::from_rgb(0xf1, 0x58, 0x00);
/// the active object
pub const ACTIVE: Color32 = Color32::from_rgb(0xff, 0xa0, 0x28);
pub const ERROR: Color32 = Color32::from_rgb(0xe0, 0x4b, 0x4b);
pub const WARNING: Color32 = Color32::from_rgb(0xe3, 0xb3, 0x41);
/// a value with a key on this frame / on other frames / driven
pub const KEYED: Color32 = Color32::from_rgb(0xb3, 0xae, 0x36);
pub const ANIMATED: Color32 = Color32::from_rgb(0x53, 0x99, 0x2e);
pub const DRIVEN: Color32 = Color32::from_rgb(0x90, 0x00, 0xbf);
pub const AXIS_X: Color32 = Color32::from_rgb(0xff, 0x33, 0x52);
pub const AXIS_Y: Color32 = Color32::from_rgb(0x8b, 0xdc, 0x00);
pub const AXIS_Z: Color32 = Color32::from_rgb(0x28, 0x90, 0xff);
pub const PLAYHEAD: Color32 = Color32::from_rgb(0x56, 0x80, 0xc2);

/// behind a model that is only shown: above and below
pub const STAGE: [Color32; 2] = [Color32::from_gray(0x2b), Color32::from_gray(0x42)];

/// a panel in a property editor: a little lighter than what is behind it
pub const CARD: Color32 = Color32::from_gray(0x3a);
/// menus, popups, tooltips
pub const MENU: Color32 = Color32::from_gray(0x1b);
pub const MENU_HOVER: Color32 = ACCENT;
/// thin lines between things
pub const LINE: Color32 = Color32::from_gray(0x48);
pub const FIELD_HOVER: Color32 = Color32::from_gray(0x2b);
/// A chosen line of a list or tree.
pub const SELECT_ROW: Color32 = Color32::from_rgb(0x33, 0x4d, 0x80);
pub const OK: Color32 = Color32::from_rgb(0x5f, 0xb3, 0x57);

/// corner radius of buttons and fields
pub const ROUND: u8 = 4;
/// height of a row in panels and menus
pub const ROW: f32 = 20.0;
pub const TEXT_SIZE: f32 = 12.0;

/// Normal text.
pub fn font() -> egui::FontId {
    egui::FontId::proportional(TEXT_SIZE)
}
/// Titles of panels and dialogs.
pub fn bold(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name("Bold".into()))
}
pub fn mono() -> egui::FontId {
    egui::FontId::monospace(TEXT_SIZE)
}
/// Show explanations under the mouse, or never.
pub fn tooltips(ctx: &egui::Context, on: bool) {
    ctx.all_styles_mut(|s| s.interaction.tooltip_delay = if on { 0.45 } else { f32::INFINITY });
}
/// Between two colours, `t` = 0..1.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    a.lerp_to_gamma(b, t.clamp(0.0, 1.0))
}
/// A scene-linear colour as it appears on the screen.
pub fn show_color(c: [f32; 3]) -> Color32 {
    let [r, g, b] = genga_core::color::linear_to_srgb8(c);
    Color32::from_rgb(r, g, b)
}

const MONO: &[&str] = &[
    "/usr/share/fonts/truetype/jetbrains-mono/JetBrainsMono-Regular.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    "/mnt/c/Windows/Fonts/consola.ttf",
];

pub fn apply(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let inter = |w: f32| {
        let mut f = egui::FontData::from_static(genga_fonts::INTER);
        f.tweak.coords = egui::epaint::text::VariationCoords::new([("wght", w)]);
        std::sync::Arc::new(f)
    };
    fonts.font_data.insert("Inter".into(), inter(420.0));
    fonts.font_data.insert("InterBold".into(), inter(620.0));
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "Inter".into());
    let mut bold = fonts.families[&egui::FontFamily::Proportional].clone();
    bold.insert(0, "InterBold".into());
    fonts.families.insert(egui::FontFamily::Name("Bold".into()), bold);
    // no monospaced font is bundled: take one of the system, else Inter
    let mut mono = vec!["Inter".to_string()];
    if let Some(f) = MONO.iter().find_map(|p| std::fs::read(p).ok()) {
        fonts.font_data.insert("Mono".into(), std::sync::Arc::new(egui::FontData::from_owned(f)));
        mono.insert(0, "Mono".into());
    }
    fonts.families.insert(egui::FontFamily::Monospace, mono);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        (v.panel_fill, v.window_fill, v.extreme_bg_color, v.faint_bg_color) = (PANEL, MENU, FIELD, PANEL_HEAD);
        v.window_stroke = egui::Stroke::new(1.0, Color32::from_gray(0x42));
        v.window_corner_radius = 6.into();
        v.menu_corner_radius = 6.into();
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(110) };
        v.window_shadow = egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(130) };
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = ACCENT;
        v.selection.stroke = egui::Stroke::new(1.0, Color32::WHITE);
        for (w, c) in [(&mut v.widgets.inactive, WIDGET), (&mut v.widgets.hovered, WIDGET_HOVER), (&mut v.widgets.active, ACCENT), (&mut v.widgets.open, WIDGET_HOVER)] {
            (w.bg_fill, w.weak_bg_fill, w.bg_stroke, w.corner_radius, w.expansion) = (c, c, egui::Stroke::NONE, ROUND.into(), 0.0);
        }
        v.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, LINE);
        for (_, f) in s.text_styles.iter_mut() {
            f.size = TEXT_SIZE;
        }
        s.spacing.item_spacing = egui::vec2(6.0, 4.0);
        s.spacing.button_padding = egui::vec2(6.0, 2.0);
        s.spacing.interact_size.y = ROW;
        s.spacing.menu_margin = egui::Margin::same(4);
        s.spacing.tooltip_width = 320.0;
        s.spacing.scroll = egui::style::ScrollStyle::thin();
        s.animation_time = 0.06;
        s.interaction.selectable_labels = false;
        s.interaction.tooltip_delay = 0.45;
    });
}
