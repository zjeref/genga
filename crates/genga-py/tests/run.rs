//! How a run behaves: undo, failure, stopping, output, files.
use genga_ops::Session;
use genga_py::Python;
use std::time::{Duration, Instant};

fn run(py: &mut Python, s: &mut Session, code: &str) -> String {
    let o = py.run(s, code, None, &[]);
    assert_eq!(o.error, None);
    o.stdout
}

#[test]
fn a_run_is_one_undo_step() {
    let (mut s, mut py) = (Session::new(), Python::new());
    let start = s.doc.objects.len();
    run(&mut py, &mut s, "import bpy\nfor i in range(5): bpy.ops.mesh.primitive_cube_add(location=(i, 0, 0))\nbpy.context.object.name = 'Last'");
    assert_eq!(s.doc.objects.len(), start + 5);
    assert!(s.undo().is_some());
    assert_eq!(s.doc.objects.len(), start);
    // Python sees the document as it is now
    assert_eq!(run(&mut py, &mut s, "import bpy; print('Last' in bpy.data.objects, len(bpy.data.objects))"), format!("False {start}\n"));
    assert!(s.undo().is_none(), "a script that only reads leaves nothing to undo");
}

#[test]
fn a_failed_script_changes_nothing() {
    let (mut s, mut py) = (Session::new(), Python::new());
    let before = s.doc.clone();
    let o = py.run(&mut s, "import bpy\nbpy.ops.mesh.primitive_cube_add()\nbpy.data.materials.new('M')\nprint('made')\n1 / 0", Some("x.py"), &[]);
    let e = o.error.unwrap();
    assert_eq!(o.stdout, "made\n", "{e}");
    assert!(e.contains("x.py\", line 5") && e.contains("ZeroDivisionError"), "{e}");
    assert!(s.doc.objects.len() == before.objects.len() && s.doc.materials.len() == before.materials.len());
    assert!(s.undo().is_none());
    // and the interpreter goes on with what is really there
    assert_eq!(run(&mut py, &mut s, "import bpy; print(len(bpy.data.objects), 'M' in bpy.data.materials)"), "3 False\n");
}

#[test]
fn a_runaway_script_can_be_stopped() {
    let mut s = Session::new();
    let mut py = Python::new();
    py.time_limit = Some(Duration::from_millis(700));
    for code in ["while True: pass", "import bpy\nwhile True:\n    try:\n        bpy.context.object.location.x += 1\n    except Exception: pass"] {
        let t = Instant::now();
        let o = py.run(&mut s, code, None, &[]);
        let e = o.error.unwrap_or_default();
        assert!(e.contains("stopped"), "{code}: {e}");
        assert!(t.elapsed() < Duration::from_secs(5), "{code}");
    }
    assert_eq!(s.doc.objects["Cube"].location[0], 0.0);
}

#[test]
fn the_user_can_stop_it() {
    let (mut s, mut py) = (Session::new(), Python::new());
    s.on_progress = Some(Box::new(|_, _| false));
    let o = py.run(&mut s, "while True: pass", None, &[]);
    assert!(o.error.unwrap().contains("stopped"));
}

#[test]
fn values_output_and_arguments() {
    let (mut s, mut py) = (Session::new(), Python::new());
    let o = py.run(&mut s, "a = 6\nprint('hello')\na * 7", None, &[]);
    assert_eq!((o.stdout.as_str(), o.value.as_deref()), ("hello\n", Some("42")));
    // a console keeps its variables; a file starts fresh
    assert_eq!(py.run(&mut s, "a", None, &[]).value.as_deref(), Some("6"));
    assert!(py.run(&mut s, "a", Some("f.py"), &[]).error.unwrap().contains("NameError"));
    // ... and knows these without an import
    assert_eq!(py.run(&mut s, "len(bpy.data.objects) == len(genga.ops.scene.info()['objects'])", None, &[]).value.as_deref(), Some("True"));
    let o = py.run(&mut s, "import sys\nprint(sys.argv[-2:], __file__, __name__)", Some("f.py"), &["--n".into(), "5".into()]);
    assert_eq!(o.stdout, "['--n', '5'] f.py __main__\n");
    assert_eq!(py.run(&mut s, "import sys; sys.exit(0)", Some("f.py"), &[]).error, None);
}

#[test]
fn deep_recursion_is_an_error_not_a_crash() {
    let (mut s, mut py) = (Session::new(), Python::new());
    let o = py.run(&mut s, "def f(n): return f(n + 1)\nf(0)", None, &[]);
    assert!(o.error.unwrap().contains("RecursionError"));
}

/// A typing error in the shim's tables would go unnoticed: what is not an operator of Blender 5.3
/// must be one that older versions had.
#[test]
fn operators_have_blenders_names() {
    let (mut s, mut py) = (Session::new(), Python::new());
    let old = "object.group_instance_add object.load_background_image object.load_reference_image object.link_data object.gpencil_modifier_add rigidbody.world_export mesh.loop_multi_select \
        mesh.noise mesh.vertex_color_add armature.bone_layers armature.merge pose.bone_layers pose.group_add pose.group_assign graph.sample import_image.to_plane import_scene.vrm import_scene.obj \
        import_mesh.stl import_mesh.ply wm.collada_import import_scene.x3d export_scene.obj export_mesh.stl export_mesh.ply object.copy wm.addon_enable view3d.background_image_add wm.console_toggle \
        node.nw_add_texture";
    let out = run(&mut py, &mut s, "from bpy.ops import HANDLERS, OPS\nfor n in HANDLERS:\n    if n not in OPS: print(n)");
    let wrong: Vec<&str> = out.lines().filter(|n| !old.split_whitespace().any(|o| o == *n)).collect();
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn old_names_say_what_to_use() {
    let (mut s, mut py) = (Session::new(), Python::new());
    for (code, hint) in [
        ("bpy.context.scene.update()", "view_layer.update"),
        ("bpy.context.scene.objects.link(None)", "collection.objects.link"),
        ("bpy.data.lamps.new('x', 'POINT')", "bpy.data.lights"),
        ("bpy.data.groups.new('x')", "bpy.data.collections"),
        ("bpy.context.scene.cursor_location = (0, 0, 0)", "cursor.location"),
        ("bpy.ops.object.lamp_add()", "light_add"),
        ("bpy.context.object.data.uv_textures.new()", "uv_layers"),
        ("bpy.ops.wm.collada_export(filepath='x')", "gltf"),
        ("import bl_ui", "own window"),
        ("bpy.context.object.modifiers.new('G', 'NODES')", "modifiers"),
        ("bpy.data.metaballs.new('m')", "REMESH"),
        ("bpy.data.grease_pencils.new('m')", "curve"),
    ] {
        let e = py.run(&mut s, &format!("import bpy\n{code}"), None, &[]).error.unwrap_or_default();
        assert!(e.contains(hint), "{code} should mention {hint}: {e}");
    }
}

/// A file without a world is black; asking for it must not make the picture brighter.
#[test]
fn reading_the_world_changes_no_picture() {
    let (mut s, mut py) = (Session::with(genga_core::Doc::empty()), Python::new());
    let code = "import bpy\nfor w in list(bpy.data.worlds): bpy.data.worlds.remove(w)\nw = bpy.context.scene.world\nprint(w.name, tuple(w.color))";
    assert_eq!(run(&mut py, &mut s, code), "World (0.0, 0.0, 0.0)\n");
}
