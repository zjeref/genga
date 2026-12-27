//! Icons, painted as vectors so that they are sharp at every size. One style: 16x16 grid, thin round
//! lines, a faint fill where it helps to read the shape.
//!
//! The drawings are short texts, points in grid units:
//! `M x y x y ...` line, `P x y x y ...` closed shape, `C x y x1 y1 x2 y2 x3 y3 ...` Bezier curve,
//! `O x y r` ring, `D x y r` dot, `R x y w h r` rounded box, `B x y w h r` filled box,
//! `A x y r from to` arc (degrees, clockwise from +x). `f` before a shape adds a faint fill, `s` fills it solid.

use egui::{Color32, CornerRadius, Pos2, Rect, Response, Shape, Stroke, StrokeKind, Vec2, epaint::PathShape, pos2, vec2};
use std::sync::OnceLock;

macro_rules! icons {
    ($($id:ident $d:literal)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Icon { $($id),* }
        impl Icon {
            pub const ALL: &'static [Icon] = &[$(Icon::$id),*];
            const DRAWINGS: &'static [&'static str] = &[$($d),*];
        }
    };
}
icons! {
    // editors
    View3D "R 2 2.5 12 11 1.5 M 8 5 8 8.6 11.2 10.4 M 8 8.6 4.8 10.4"
    Outliner "M 2.5 3.5 6 3.5 M 5 8 9 8 M 5 12.5 9 12.5 M 3 5.5 3 12.5 M 3 8 5 8 M 3 12.5 5 12.5 M 8.5 3.5 13.5 3.5 M 11 8 13.5 8 M 11 12.5 13.5 12.5"
    Properties "R 2 2.5 12 11 1.5 M 4.5 5.5 8 5.5 M 4.5 8 8 8 M 4.5 10.5 8 10.5 B 9.5 4.7 2.2 1.6 0.5 B 9.5 7.2 2.2 1.6 0.5 B 9.5 9.7 2.2 1.6 0.5"
    Timeline "R 1.5 4 13 8 1.5 M 5 4 5 6 M 8 4 8 6 M 11 4 11 6 s P 6.5 9.5 8 8 9.5 9.5 8 11"
    DopeSheet "M 1.5 4 14.5 4 M 1.5 8 14.5 8 M 1.5 12 14.5 12 s P 3.5 4 5 2.5 6.5 4 5 5.5 s P 8.5 8 10 6.5 11.5 8 10 9.5 s P 5 12 6.5 10.5 8 12 6.5 13.5"
    Graph "M 2 2 2 14 14 14 C 3.5 11.5 7 11.5 7 4.5 10 4.5 C 10 4.5 11.5 4.5 12.5 5.5 13.5 7"
    Nodes "f R 1.5 2.5 5 4 1 f R 9.5 9.5 5 4 1 C 6.5 4.5 9 4.5 7 11.5 9.5 11.5 R 9.5 2.5 5 4 1"
    Uv "R 2 2 12 12 1 M 2 8 14 8 M 8 2 8 14 s P 8 2 14 2 14 8 8 8 s P 2 8 8 8 8 14 2 14"
    Image "f R 2 3 12 10 1.2 M 2.5 11.5 6 8 8.5 10.5 10.5 9 13.5 11.5 O 10.5 6 1"
    Sequencer "f R 2 3 7 3 0.8 f R 6 6.8 8 3 0.8 R 2 10.6 5 3 0.8"
    Python "R 2 2.5 12 11 1.5 M 4.5 6 6.7 8 4.5 10 M 8.2 10.3 11.5 10.3"
    Log "R 2 2 12 12 1.5 M 4.5 5.2 11.5 5.2 M 4.5 8 11.5 8 M 4.5 10.8 8.5 10.8"
    // objects and data
    Mesh "O 3.5 4.5 1 O 12.5 4.5 1 O 8 13 1 M 4.5 4.5 11.5 4.5 M 4 5.4 7.5 12.1 M 12 5.4 8.5 12.1"
    Object "f P 8 2 13.5 5 13.5 11 8 14 2.5 11 2.5 5 M 2.5 5 8 8 13.5 5 M 8 8 8 14"
    Curve "C 2.5 12.5 4 2 12 14 13.5 3.5 O 2.5 12.5 1 O 13.5 3.5 1"
    Text "M 3 4.5 3 3 13 3 13 4.5 M 8 3 8 13 M 6 13 10 13"
    Light "f O 8 6.5 4 M 6.5 10.5 6.5 12.5 9.5 12.5 9.5 10.5 M 7 14.2 9 14.2"
    Sun "f O 8 8 2.8 M 8 1.8 8 3.4 M 8 12.6 8 14.2 M 1.8 8 3.4 8 M 12.6 8 14.2 8 M 3.6 3.6 4.7 4.7 M 11.3 11.3 12.4 12.4 M 12.4 3.6 11.3 4.7 M 4.7 11.3 3.6 12.4"
    Spot "f P 6.5 3 9.5 3 13 11.5 3 11.5 C 3 11.5 5 14 11 14 13 11.5 M 8 1.5 8 3"
    Area "f R 3 2.5 10 4.5 1 M 5 9 5 13 M 8 9 8 13.5 M 11 9 11 13"
    Camera "f R 1.8 5 8.5 7 1.2 f P 10.3 7.3 14.2 5 14.2 12 10.3 9.7"
    Armature "O 8 3.5 1.8 M 8 5.3 8 9.5 M 4 7 12 7 M 8 9.5 5 14 M 8 9.5 11 14"
    Bone "f P 8 1.8 10.5 5.5 8 14.2 5.5 5.5 M 5.5 5.5 10.5 5.5"
    Empty "M 8 2 8 14 M 2 8 14 8 M 4 12 12 4"
    Group "f R 2 2 5 5 1 R 9 2 5 5 1 R 2 9 5 5 1 f R 9 9 5 5 1"
    Collection "f R 2 6 12 7.5 1 M 3.5 4 12.5 4 M 5 2.2 11 2.2 M 6 8.5 10 8.5"
    Scene "f P 2 13.5 5.5 6 9 13.5 O 11 11 2.5 O 10.5 4.5 2"
    World "f O 8 8 6 C 8 2 4.5 5 4.5 11 8 14 C 8 2 11.5 5 11.5 11 8 14 M 2 8 14 8"
    Material "O 8 8 6 s A 8 8 6 -60 120 M 8 2 8 2"
    Sound "f P 2.5 6 5 6 8.5 3 8.5 13 5 10 2.5 10 A 8.5 8 3 -45 45 A 8.5 8 5.5 -45 45"
    Action "O 10.5 3.5 1.5 M 9.5 6 7 9.5 10 11.5 9 14.5 M 9 6.7 5.5 6 4 8.5 M 9.5 6.5 11.5 8.5 13.5 8 M 7 9.5 5.5 12.5 2.5 13"
    Font "M 3 13 7 3 9 3 13 13 M 4.7 9.5 11.3 9.5"
    VertexGroup "O 4 4 1.4 O 12 4 1.4 O 8 12 1.4 D 4 4 0.7 D 12 4 0.7 D 8 12 0.7 M 5.4 4 10.6 4 M 4.7 5.3 7.3 10.7"
    ShapeKey "f P 2.5 13 8 4 13.5 13 M 8 1.5 8 4 M 5 10.5 11 10.5"
    // property tabs
    RenderTab "f R 2 5 12 8.5 1.2 P 5.5 5 6.5 2.8 9.5 2.8 10.5 5 O 8 9.2 2.3"
    Output "f R 2 6 12 5.5 1 M 4.5 6 4.5 2.5 11.5 2.5 11.5 6 R 4.5 9.5 7 4.5 0.5"
    Modifier "C 13.5 4.5 14.5 8.5 10.5 10 8.8 8.8 M 8.8 8.8 4.5 13.3 C 4.5 13.3 3 14.5 1.5 13 2.7 11.5 M 2.7 11.5 7.2 7.2 C 7.2 7.2 6 5.5 7.5 1.5 11.5 2.5 M 11.5 2.5 9.2 4.8 11.2 6.8 13.5 4.5"
    Particles "D 4 4 1.3 D 10 3 0.9 D 12.5 7 1.5 D 7 8 1.1 D 3.5 11 1 D 9.5 12.5 1.4 D 13 12 0.7"
    Physics "f O 5.5 10.5 3 C 8 7 9.5 3.5 12 3.5 13.5 6.5 M 13.7 4.2 13.5 6.5 11.3 5.9"
    Constraint "O 5 11 2.8 O 11 5 2.8 M 7 9 9 7 M 5 11 7 9 M 9 7 11 5"
    Expression "f O 8 8 6 D 5.8 6.5 0.8 D 10.2 6.5 0.8 A 8 8.6 3 25 155"
    // transport
    Play "s P 4.5 3 12.5 8 4.5 13"
    PlayBack "s P 11.5 3 3.5 8 11.5 13"
    Pause "B 4.2 3 2.6 10 0.6 B 9.2 3 2.6 10 0.6"
    Stop "B 4 4 8 8 1"
    First "B 3 3.5 1.8 9 0.4 s P 12.5 3.5 6 8 12.5 12.5"
    Last "B 11.2 3.5 1.8 9 0.4 s P 3.5 3.5 10 8 3.5 12.5"
    PrevKey "s P 9.5 4 5 8 9.5 12 s P 10.5 8 12.3 6.2 14 8 12.3 9.8"
    NextKey "s P 6.5 4 11 8 6.5 12 s P 2 8 3.7 6.2 5.5 8 3.7 9.8"
    Record "D 8 8 3.8"
    Key "s P 8 3 13 8 8 13 3 8"
    KeyOff "P 8 3.5 12.5 8 8 12.5 3.5 8"
    KeyPlus "s P 6.5 5 11 9.5 6.5 14 2 9.5 M 12 1.5 12 6.5 M 9.5 4 14.5 4"
    Marker "f P 8 3 11.5 9 4.5 9 M 8 9 8 14"
    Driver "O 8 9 5 M 8 9 11 5.5 D 8 9 1 M 4 2.5 12 2.5"
    Clock "O 8 8 6 M 8 4.5 8 8 10.8 9.5"
    // switches
    Eye "C 1.5 8 4.5 2.8 11.5 2.8 14.5 8 C 14.5 8 11.5 13.2 4.5 13.2 1.5 8 D 8 8 2.2"
    EyeOff "C 1.5 7 4.5 11.8 11.5 11.8 14.5 7 M 3.4 9.4 2.3 11 M 8 10.7 8 12.7 M 12.6 9.4 13.7 11"
    RenderOn "f R 2 5 12 8 1.2 M 6 5 6.8 3.2 9.2 3.2 10 5 O 8 9 2"
    RenderOff "R 2 5 12 8 1.2 M 6 5 6.8 3.2 9.2 3.2 10 5 M 2.5 14.5 13.5 2"
    Pick "f P 4 2 12.5 9.5 8.6 9.8 10.6 13.6 8.8 14.4 6.9 10.6 4 13"
    PickOff "P 4 2 12.5 9.5 8.6 9.8 10.6 13.6 8.8 14.4 6.9 10.6 4 13 M 2 14 14 2"
    Lock "f R 3 7 10 7 1.2 C 5 7 5 1.5 11 1.5 11 7"
    Unlock "f R 3 7 10 7 1.2 C 5 7 5 1.5 11 1.5 11 4.5"
    Pin "f P 6 2 10 2 9.5 7 12 9.5 4 9.5 6.5 7 M 8 9.5 8 14.5"
    // signs
    Check "M 3 8.5 6.5 12 13 4.5"
    Close "M 4 4 12 12 M 12 4 4 12"
    Plus "M 8 3 8 13 M 3 8 13 8"
    Minus "M 3 8 13 8"
    Dots "D 3.5 8 1.1 D 8 8 1.1 D 12.5 8 1.1"
    Down "M 4 6 8 10 12 6"
    Up "M 4 10 8 6 12 10"
    Right "M 6 4 10 8 6 12"
    Left "M 10 4 6 8 10 12"
    Grip "D 6 4 0.9 D 10 4 0.9 D 6 8 0.9 D 10 8 0.9 D 6 12 0.9 D 10 12 0.9"
    Search "O 7 7 4.3 M 10.2 10.2 14 14"
    Filter "f P 2 3 14 3 9.5 8.5 9.5 13.5 6.5 12 6.5 8.5"
    Info "O 8 8 6 M 8 7.3 8 11.3 D 8 4.9 0.8"
    Warning "f P 8 2 14.5 13.5 1.5 13.5 M 8 6 8 9.8 D 8 11.8 0.75"
    Error "f O 8 8 6 M 8 4.5 8 8.7 D 8 11 0.8"
    Help "O 8 8 6 C 6 6.3 6.2 3.8 10 3.8 10 6.3 C 10 6.3 10 7.8 8 7.8 8 9.4 D 8 11.4 0.75"
    Gear "O 8 8 2.2 O 8 8 4.6 M 8 1.6 8 3.4 M 8 12.6 8 14.4 M 1.6 8 3.4 8 M 12.6 8 14.4 8 M 3.5 3.5 4.7 4.7 M 11.3 11.3 12.5 12.5 M 12.5 3.5 11.3 4.7 M 4.7 11.3 3.5 12.5"
    Star "f P 8 1.8 9.9 6 14.4 6.4 11 9.4 12 13.8 8 11.5 4 13.8 5 9.4 1.6 6.4 6.1 6"
    // files and editing
    File "f P 3.5 2 9.5 2 12.5 5 12.5 14 3.5 14 M 9.5 2 9.5 5 12.5 5"
    FileNew "P 3.5 2 9.5 2 12.5 5 12.5 14 3.5 14 M 8 6.5 8 11.5 M 5.5 9 10.5 9"
    Folder "f P 1.8 4 6 4 7.5 5.7 14.2 5.7 14.2 12.8 1.8 12.8"
    FolderPlus "P 1.8 4 6 4 7.5 5.7 14.2 5.7 14.2 12.8 1.8 12.8 M 8 7 8 11.2 M 5.9 9.1 10.1 9.1"
    Save "f P 2.5 2.5 11 2.5 13.5 5 13.5 13.5 2.5 13.5 M 5 2.5 5 6 10 6 10 2.5 R 4.7 9 6.6 4.5 0.4"
    Import "M 8 2 8 10 M 4.8 7 8 10.2 11.2 7 M 2.5 10.5 2.5 13.5 13.5 13.5 13.5 10.5"
    Export "M 8 10.5 8 2.3 M 4.8 5.5 8 2.3 11.2 5.5 M 2.5 10.5 2.5 13.5 13.5 13.5 13.5 10.5"
    Undo "M 5.5 2.8 2.5 5.8 5.5 8.8 C 2.5 5.8 11 4.8 14.8 7 12.8 13"
    Redo "M 10.5 2.8 13.5 5.8 10.5 8.8 C 13.5 5.8 5 4.8 1.2 7 3.2 13"
    Copy "f R 5.5 5.5 8 8.5 1 M 3.8 10.5 2.5 10.5 2.5 2 10.5 2 10.5 3.8"
    Paste "R 3 3.2 10 10.8 1 f R 5.8 1.8 4.4 2.8 0.6 M 5.5 8 10.5 8 M 5.5 10.7 9 10.7"
    Trash "M 2.5 4.2 13.5 4.2 M 6 4.2 6 2.3 10 2.3 10 4.2 f P 3.8 4.2 12.2 4.2 11.4 14 4.6 14 M 6.8 6.8 7 11.4 M 9.2 6.8 9 11.4"
    Rename "M 2.5 13.5 6 12.8 13.5 5.3 10.7 2.5 3.2 10 2.5 13.5 M 9 4.2 11.8 7"
    Refresh "A 8 8 5.3 -30 230 M 12.9 2.5 12.7 5.6 9.7 5.2"
    Link "C 6.5 9.5 4 7 8.5 2.5 11 5 C 11 5 13.5 7.5 11 8.5 10 9.5 C 9.5 6.5 12 9 7.5 13.5 5 11 C 5 11 2.5 8.5 5 7.5 6 6.5"
    Unlink "C 7 4.5 10 1 15 6 11.5 9 C 9 11.5 6 15 1 10 4.5 7 M 3 3 4.8 4.8 M 11.2 11.2 13 13"
    Home "f P 2.5 7.5 8 2.5 13.5 7.5 13.5 13.5 2.5 13.5 M 6.5 13.5 6.5 9.5 9.5 9.5 9.5 13.5"
    Drive "f R 2 4 12 8.5 1.2 M 2 9 14 9 D 11.5 10.8 0.7"
    Desktop "f R 1.8 2.8 12.4 8.2 1 M 5.5 13.5 10.5 13.5 M 8 11 8 13.5"
    Package "f P 8 1.8 13.8 4.8 13.8 11.2 8 14.2 2.2 11.2 2.2 4.8 M 2.2 4.8 8 7.8 13.8 4.8 M 8 7.8 8 14.2 M 5 3.3 11 6.3"
    // view and tools
    Wire "O 8 8 6 C 8 2 4.5 5 4.5 11 8 14 C 8 2 11.5 5 11.5 11 8 14 M 2.6 5.6 13.4 5.6 M 2.6 10.4 13.4 10.4"
    Solid "s O 8 8 5.8"
    Preview "O 8 8 6 s A 8 8 6 90 270"
    Rendered "O 8 8 6 D 6 6 1.6 A 8 8 3.8 0 90"
    Overlay "O 6 8 4.2 f O 10 8 4.2"
    XRay "R 2.5 5 8.5 8.5 1 M 5.5 5 5.5 2.5 13.5 2.5 13.5 10.5 11 10.5"
    Gizmo "M 3 13 3 4 M 3 13 12 13 M 1.5 5.5 3 3.5 4.5 5.5 M 10.5 11.5 12.5 13 10.5 14.5 A 3 13 6 -90 0"
    Grid "M 5.5 2 5.5 14 M 10.5 2 10.5 14 M 2 5.5 14 5.5 M 2 10.5 14 10.5"
    Snap "C 3.5 3 3.5 15 12.5 15 12.5 3 C 6.3 3 6.3 11 9.7 11 9.7 3 M 3.5 3 6.3 3 M 9.7 3 12.5 3 M 3.5 5.8 6.3 5.8 M 9.7 5.8 12.5 5.8"
    Proportional "O 8 8 6 D 8 8 1.6 O 8 8 3.6"
    Pivot "O 8 8 2.2 M 8 1.5 8 5.8 M 8 10.2 8 14.5 M 1.5 8 5.8 8 M 10.2 8 14.5 8"
    Orientation "M 7 9 7 2.5 M 7 9 13.5 9 M 7 9 2.5 13.5 M 5.5 4 7 2.2 8.5 4 M 12 7.5 13.8 9 12 10.5 M 2.4 11.4 2.4 13.6 4.6 13.6"
    Move "M 8 1.8 8 14.2 M 1.8 8 14.2 8 M 6.2 3.6 8 1.8 9.8 3.6 M 6.2 12.4 8 14.2 9.8 12.4 M 3.6 6.2 1.8 8 3.6 9.8 M 12.4 6.2 14.2 8 12.4 9.8"
    Rotate "A 8 8 5.5 -60 200 M 10.4 1.2 10.8 3.4 8.5 4"
    Scale "R 2.5 8 5.5 5.5 0.6 M 7 9 13.5 2.5 M 9.5 2.5 13.5 2.5 13.5 6.5"
    Transform "O 8 8 4 M 8 1.5 8 4 M 8 12 8 14.5 M 1.5 8 4 8 M 12 8 14.5 8"
    SelectBox "M 2.5 5 2.5 2.5 5 2.5 M 7 2.5 9 2.5 M 11 2.5 13.5 2.5 13.5 5 M 13.5 7 13.5 9 M 13.5 11 13.5 13.5 11 13.5 M 9 13.5 7 13.5 M 5 13.5 2.5 13.5 2.5 11 M 2.5 9 2.5 7"
    SelectCircle "A 8 8 5.8 0 50 A 8 8 5.8 72 122 A 8 8 5.8 144 194 A 8 8 5.8 216 266 A 8 8 5.8 288 338"
    SelectLasso "C 4.5 11 0 6 5 1.5 10 2.5 C 10 2.5 16 4 14.5 11.5 8 11 C 8 11 4 10.5 3 14.5 5.5 14.5"
    Cursor "O 8 8 4 M 8 1.5 8 5.5 M 8 10.5 8 14.5 M 1.5 8 5.5 8 M 10.5 8 14.5 8"
    Measure "f P 1.8 10.8 10.8 1.8 14.2 5.2 5.2 14.2 M 4.3 8.3 6 10 M 6.6 6 7.8 7.2 M 8.8 3.8 10.5 5.5"
    Annotate "M 2.5 13.5 3.4 10.2 11 2.6 13.4 5 5.8 12.6 2.5 13.5 M 9 14 14 14"
    Vertex "D 8 8 2.2 M 2.5 13.5 6.4 9.6 M 13.5 13.5 9.6 9.6 M 8 2 8 5.6"
    Edge "M 4 12 12 4 D 4 12 1.6 D 12 4 1.6"
    Face "s P 3 3 13 3 13 13 3 13"
    Extrude "R 3 8.5 10 5 0.6 M 8 8.5 8 2 M 5.7 4.2 8 1.9 10.3 4.2"
    Inset "R 2 2 12 12 0.6 f R 5 5 6 6 0.4 M 2.2 2.2 5 5 M 13.8 2.2 11 5 M 2.2 13.8 5 11 M 13.8 13.8 11 11"
    Bevel "M 2.5 13.5 2.5 7 7 2.5 13.5 2.5 M 2.5 7 13.5 7 M 7 2.5 7 13.5"
    LoopCut "R 2.5 2.5 11 11 0.6 M 8 2.5 8 13.5 D 8 2.5 1 D 8 13.5 1"
    Knife "f P 2 10.5 11 2 13.8 4.6 7.5 11 5 9.8 M 5.2 9.8 2 14"
    Brush "M 13.8 2.2 7.8 8.2 M 10 6 C 8.2 7.8 5 7.3 3.5 10 3.8 13 C 3.8 13 7 13 9.5 11.5 8.6 8.2"
    Paint "f P 3 7.5 8 2.5 13 7.5 8 12.5 M 3 7.5 13 7.5 C 13.8 10 12.3 12 13.8 13.6 14.6 12"
    // modifiers
    Subsurf "R 2.5 2.5 11 11 0.5 O 8 8 4.2"
    Mirror "M 8 2 8 14 f P 6 4 1.8 12 6 12 P 10 4 14.2 12 10 12"
    Array "f R 1.8 5.5 3.6 5 0.6 R 6.3 5.5 3.6 5 0.6 R 10.8 5.5 3.6 5 0.6"
    Solidify "f P 2 5.5 8 2.5 14 5.5 8 8.5 M 2 5.5 2 9.5 8 12.5 14 9.5 14 5.5 M 8 8.5 8 12.5"
    Boolean "f O 6 8 4.2 O 10.5 8 3.8"
    Screw "C 3 4 3 1 13 1 13 4 C 13 4 13 7 3 6 3 9 C 3 9 3 12 13 11 13 14"
    Wave "C 1.5 9 4 1.5 5.5 1.5 8 8 C 8 8 10.5 14.5 12 14.5 14.5 7"
    Displace "M 2 12 4 7 6 10 8 4 10 9 12 6 14 12 M 2 14 14 14"
    Cloth "f P 2 3 14 3 13 9 14 13.5 11 12 8 14 5 12 2 13.5 3 9"
    Scatter "D 4 11 1.2 D 8 9 1.2 D 12 11 1.2 M 4 9.5 4 6 M 8 7.5 8 3.5 M 12 9.5 12 6 M 1.5 14 14.5 14"
    // window
    Agent "s P 8 1.5 9.6 6.4 14.5 8 9.6 9.6 8 14.5 6.4 9.6 1.5 8 6.4 6.4"
    Film "R 2 3 12 10 1 M 4.5 3 4.5 13 M 11.5 3 11.5 13 M 2 6.3 4.5 6.3 M 2 9.7 4.5 9.7 M 11.5 6.3 14 6.3 M 11.5 9.7 14 9.7"
    Maximize "M 9.5 2.5 13.5 2.5 13.5 6.5 M 13.5 2.5 9 7 M 6.5 13.5 2.5 13.5 2.5 9.5 M 2.5 13.5 7 9"
    SplitH "R 2 2.5 12 11 1 M 2 8 14 8"
    SplitV "R 2 2.5 12 11 1 M 8 2.5 8 13.5"
    Join "R 2 2.5 12 11 1 M 5 8 11 8 M 9 6 11 8 9 10"
    Swap "M 3 5.5 13 5.5 M 10.5 3 13 5.5 10.5 8 M 13 10.5 3 10.5 M 5.5 8 3 10.5 5.5 13"
    Menu "M 3 4.5 13 4.5 M 3 8 13 8 M 3 11.5 13 11.5"
    Chart "M 2 14 14 14 B 3.2 8 2.3 5 0.4 B 6.9 4.5 2.3 8.5 0.4 B 10.6 6.5 2.3 6.5 0.4"
    Compare "R 2 3 12 10 1 M 8 1.5 8 14.5 s P 8 3 13 3 13 13 8 13"
    Palette "f O 8 8 6 D 5.3 6.2 1 D 8.6 4.8 1 D 11 7.4 1 D 6 10.3 1.3"
    Dropper "M 2.5 13.5 3.2 11 8.5 5.7 10.3 7.5 5 12.8 2.5 13.5 s P 9 3.8 10.5 2.3 13.7 5.5 12.2 7"
}

enum Prim {
    Line { points: Vec<Pos2>, closed: bool, fill: Fill },
    Box { r: Rect, round: f32, fill: Fill, outline: bool },
    Ring { c: Pos2, r: f32, fill: Fill },
    Dot { c: Pos2, r: f32 },
}
#[derive(Clone, Copy, PartialEq)]
enum Fill {
    No,
    Faint,
    Solid,
}

fn parse(d: &str) -> Vec<Prim> {
    let mut out = vec![];
    let mut fill = Fill::No;
    let mut it = d.split_whitespace().peekable();
    while let Some(op) = it.next() {
        match op {
            "f" => fill = Fill::Faint,
            "s" => fill = Fill::Solid,
            _ => {
                let mut n = vec![];
                while let Some(v) = it.peek().and_then(|t| t.parse::<f32>().ok()) {
                    n.push(v);
                    it.next();
                }
                let pts = || n.chunks_exact(2).map(|c| pos2(c[0], c[1])).collect::<Vec<_>>();
                let f = std::mem::replace(&mut fill, Fill::No);
                out.push(match op {
                    "M" if n.len() < 4 => continue,
                    "M" => Prim::Line { points: pts(), closed: false, fill: f },
                    "P" => Prim::Line { points: pts(), closed: true, fill: f },
                    "C" => Prim::Line { points: curve(&pts()), closed: false, fill: f },
                    "O" => Prim::Ring { c: pos2(n[0], n[1]), r: n[2], fill: f },
                    "D" => Prim::Dot { c: pos2(n[0], n[1]), r: n[2] },
                    "R" | "B" => Prim::Box { r: Rect::from_min_size(pos2(n[0], n[1]), vec2(n[2], n[3])), round: n[4], fill: if op == "B" { Fill::Solid } else { f }, outline: op == "R" },
                    "A" => {
                        let steps = ((n[4] - n[3]).abs() / 12.0).ceil().max(2.0);
                        let points = (0..=steps as usize).map(|i| pos2(n[0], n[1]) + Vec2::angled((n[3] + (n[4] - n[3]) * i as f32 / steps).to_radians()) * n[2]).collect();
                        Prim::Line { points, closed: f == Fill::Solid, fill: f }
                    }
                    o => unreachable!("icon drawing: {o}"),
                });
            }
        }
    }
    out
}
fn curve(p: &[Pos2]) -> Vec<Pos2> {
    let mut out = vec![p[0]];
    for c in 0..(p.len() - 1) / 3 {
        let q = &p[c * 3..];
        for i in 1..=10 {
            let t = i as f32 / 10.0;
            let u = 1.0 - t;
            let at = |f: fn(&Pos2) -> f32| u * u * u * f(&q[0]) + 3.0 * u * u * t * f(&q[1]) + 3.0 * u * t * t * f(&q[2]) + t * t * t * f(&q[3]);
            out.push(pos2(at(|p| p.x), at(|p| p.y)));
        }
    }
    out
}
fn drawing(i: Icon) -> &'static [Prim] {
    static ALL: OnceLock<Vec<Vec<Prim>>> = OnceLock::new();
    &ALL.get_or_init(|| Icon::DRAWINGS.iter().map(|d| parse(d)).collect())[i as usize]
}

impl Icon {
    /// Draw into the middle of `r`, as large as fits.
    pub fn paint(self, p: &egui::Painter, r: Rect, color: Color32) {
        if !p.clip_rect().intersects(r) {
            return;
        }
        let s = r.width().min(r.height()) / 16.0;
        let o = r.center() - vec2(8.0, 8.0) * s;
        let at = |q: Pos2| o + q.to_vec2() * s;
        let stroke = Stroke::new((1.15 * s).max(1.0), color);
        let faint = color.gamma_multiply(0.22);
        let fill = |f: Fill| match f {
            Fill::No => Color32::TRANSPARENT,
            Fill::Faint => faint,
            Fill::Solid => color,
        };
        for d in drawing(self) {
            match d {
                Prim::Line { points, closed, fill: f } => {
                    let pts: Vec<Pos2> = points.iter().map(|q| at(*q)).collect();
                    let line = if *f == Fill::Solid { Stroke::new(0.5 * s, color) } else { stroke };
                    p.add(Shape::Path(PathShape { points: pts, closed: *closed, fill: fill(*f), stroke: line.into() }));
                }
                Prim::Box { r: b, round, fill: f, outline } => {
                    let b = Rect::from_min_max(at(b.min), at(b.max));
                    let c = CornerRadius::same((round * s).round() as u8);
                    p.rect(b, c, fill(*f), if *outline { stroke } else { Stroke::NONE }, StrokeKind::Middle);
                }
                Prim::Ring { c, r, fill: f } => {
                    p.circle(at(*c), r * s, fill(*f), stroke);
                }
                Prim::Dot { c, r } => {
                    p.circle_filled(at(*c), r * s, color);
                }
            }
        }
    }
    /// An icon in the flow of a layout, without interaction.
    pub fn show(self, ui: &mut egui::Ui, size: f32, color: Color32) -> Response {
        let (r, resp) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
        self.paint(ui.painter(), r, color);
        resp
    }
    /// For an object type string ("MESH", "LIGHT"...) or a property of it.
    pub fn of_object(d: &genga_core::Doc, o: &genga_core::Object) -> Icon {
        use genga_core::{LightKind, ObjectData::*};
        match &o.data {
            Mesh(_) => Icon::Mesh,
            Curve(_) => Icon::Curve,
            Font(_) => Icon::Text,
            Camera(_) => Icon::Camera,
            Armature(_) => Icon::Armature,
            Light(n) => match d.lights.get(n).map(|l| l.kind) {
                Some(LightKind::Sun) => Icon::Sun,
                Some(LightKind::Spot) => Icon::Spot,
                Some(LightKind::Area) => Icon::Area,
                _ => Icon::Light,
            },
            Empty if o.instance_collection.is_some() => Icon::Group,
            Empty if o.force_field.is_some() => Icon::Physics,
            Empty => Icon::Empty,
        }
    }
    pub fn of_kind(k: genga_core::Kind) -> Icon {
        use genga_core::Kind::*;
        match k {
            Scene => Icon::Scene,
            Object => Icon::Object,
            Mesh => Icon::Mesh,
            Curve => Icon::Curve,
            Text => Icon::Text,
            Light => Icon::Light,
            Camera => Icon::Camera,
            Armature => Icon::Armature,
            Material => Icon::Material,
            NodeGroup => Icon::Nodes,
            World => Icon::World,
            Image => Icon::Image,
            Sound => Icon::Sound,
            Action => Icon::Action,
            Collection => Icon::Collection,
        }
    }
    pub fn of_modifier(ty: &str) -> Icon {
        match ty {
            "SUBSURF" | "REMESH" | "SMOOTH" | "CAST" => Icon::Subsurf,
            "MIRROR" => Icon::Mirror,
            "ARRAY" => Icon::Array,
            "SOLIDIFY" => Icon::Solidify,
            "BEVEL" | "EDGE_SPLIT" => Icon::Bevel,
            "BOOLEAN" => Icon::Boolean,
            "SCREW" => Icon::Screw,
            "WAVE" | "OCEAN" | "SIMPLE_DEFORM" => Icon::Wave,
            "DISPLACE" => Icon::Displace,
            "CLOTH" => Icon::Cloth,
            "COLLISION" => Icon::Physics,
            "SCATTER" => Icon::Scatter,
            "ARMATURE" | "SKIN" => Icon::Armature,
            "CURVE" => Icon::Curve,
            "WIREFRAME" => Icon::Wire,
            "TRIANGULATE" | "DECIMATE" | "WELD" => Icon::Mesh,
            _ => Icon::Modifier,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_drawings_parse_and_stay_on_the_grid() {
        for (i, d) in Icon::ALL.iter().zip(Icon::DRAWINGS) {
            let prims = parse(d);
            assert!(!prims.is_empty(), "{i:?}");
            for p in prims {
                let b = match p {
                    Prim::Line { points, .. } => Rect::from_points(&points),
                    Prim::Box { r, .. } => r,
                    Prim::Ring { c, r, .. } | Prim::Dot { c, r } => Rect::from_center_size(c, vec2(r, r) * 2.0),
                };
                assert!(Rect::from_min_max(pos2(0.0, 0.0), pos2(16.0, 16.0)).contains_rect(b), "{i:?} leaves the grid: {b:?}");
            }
        }
    }
}
