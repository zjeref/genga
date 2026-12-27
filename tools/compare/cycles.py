"""Render scene descriptions with the real Cycles: refblender tools/compare/cycles.py OUT_DIR [--device OPTIX|CPU] SCENE.json...

A scene file is {"name": {scene}, ...}; see scenes/*.json. Every scene gives OUT_DIR/<name>.f32:
width, height as u32, then linear RGBA floats, row 0 = top. Genga reads the same files
(crates/genga-render/examples/compare.rs) and prints the differences.
"""
import bpy, json, math, sys, time
import numpy as np
from mathutils import Vector

args = sys.argv[sys.argv.index("--") + 1:]
noise = "--noise" in args  # for measuring: how much two pictures of half the size differ, like examples/tune.rs
if noise:
    args.remove("--noise")
repeat = 1
if "--repeat" in args:  # for measuring: the times of all runs are printed, without writing the picture
    i = args.index("--repeat")
    repeat = int(args[i + 1])
    del args[i:i + 2]
device = "OPTIX"
if "--device" in args:
    i = args.index("--device")
    device = args[i + 1]
    del args[i:i + 2]
out, files = args[0], args[1:]


def material(spec):
    m = bpy.data.materials.new("M")
    t = m.node_tree
    t.nodes.clear()
    o = t.nodes.new("ShaderNodeOutputMaterial")
    n = t.nodes.new(spec.get("node", "ShaderNodeBsdfPrincipled"))
    for k, v in spec.get("props", {}).items():
        setattr(n, k, v)
    for k, v in spec.get("inputs", {}).items():
        n.inputs[k].default_value = v
    for k, x in spec.get("textures", {}).items():
        a = t.nodes.new(x["node"])
        for p, v in x.get("props", {}).items():
            setattr(a, p, v)
        for p, v in x.get("inputs", {}).items():
            a.inputs[p].default_value = v
        t.links.new(a.outputs[x.get("output", "Color")], n.inputs[k])
    if spec.get("socket") == "Volume":
        t.links.new(n.outputs[0], o.inputs["Volume"])
    else:
        t.links.new(n.outputs[0], o.inputs["Surface"])
    return m


def aim(o, target):
    d = Vector(target) - o.location
    o.rotation_euler = d.to_track_quat("-Z", "Y").to_euler()


def build(s):
    bpy.ops.wm.read_factory_settings(use_empty=True)
    sc = bpy.context.scene
    sc.render.engine = "CYCLES"
    c = sc.cycles
    c.device = "CPU" if device == "CPU" else "GPU"
    if device != "CPU":
        prefs = bpy.context.preferences.addons["cycles"].preferences
        prefs.compute_device_type = device
        prefs.get_devices()
        for d in prefs.devices:
            d.use = d.type == device
    c.samples = s.get("samples", 256)
    c.use_adaptive_sampling = False
    c.use_denoising = False
    c.sample_clamp_direct = 0
    c.sample_clamp_indirect = 0
    c.blur_glossy = 0
    c.max_bounces = c.diffuse_bounces = c.glossy_bounces = c.transmission_bounces = c.volume_bounces = s.get("bounces", 12)
    c.transparent_max_bounces = 32
    c.pixel_filter_type = "BLACKMAN_HARRIS"
    for k, v in s.get("cycles", {}).items():
        setattr(c, k, v)
    r = sc.render
    r.resolution_x, r.resolution_y = s.get("size", [128, 128])
    r.film_transparent = s.get("transparent", False)
    sc.view_settings.view_transform = "Raw"
    w = bpy.data.worlds.new("W")
    sc.world = w
    bg = next((n for n in w.node_tree.nodes if n.type == "BACKGROUND"), None)
    if bg is None:
        bg = w.node_tree.nodes.new("ShaderNodeBackground")
        ow = next((n for n in w.node_tree.nodes if n.type == "OUTPUT_WORLD"), None) or w.node_tree.nodes.new("ShaderNodeOutputWorld")
        w.node_tree.links.new(bg.outputs[0], ow.inputs[0])
    bg.inputs[0].default_value = [*s.get("world", [0, 0, 0]), 1]
    bg.inputs[1].default_value = s.get("world_strength", 1.0)
    if "world_volume" in s:
        v = w.node_tree.nodes.new(s["world_volume"]["node"])
        for k, x in s["world_volume"].get("inputs", {}).items():
            v.inputs[k].default_value = x
        w.node_tree.links.new(v.outputs[0], next(n for n in w.node_tree.nodes if n.type == "OUTPUT_WORLD").inputs["Volume"])
    cs = s["camera"]
    cam = bpy.data.cameras.new("C")
    for k, v in cs.get("data", {}).items():
        setattr(cam, k, v)
    for k, v in cs.get("dof", {}).items():
        setattr(cam.dof, k, v)
    co = bpy.data.objects.new("C", cam)
    sc.collection.objects.link(co)
    co.location = cs["location"]
    aim(co, cs["target"])
    sc.camera = co
    for l in s.get("lights", []):
        ld = bpy.data.lights.new("L", l["type"])
        for k, v in l.get("data", {}).items():
            setattr(ld, k, v)
        lo = bpy.data.objects.new("L", ld)
        sc.collection.objects.link(lo)
        lo.location = l.get("location", [0, 0, 0])
        lo.scale = l.get("scale", [1, 1, 1])
        if "target" in l:
            aim(lo, l["target"])
        elif "rotation" in l:
            lo.rotation_euler = [math.radians(a) for a in l["rotation"]]
    for ob in s.get("objects", []):
        k = ob["type"]
        if k == "plane":
            bpy.ops.mesh.primitive_plane_add(size=2)
        elif k == "cube":
            bpy.ops.mesh.primitive_cube_add(size=2)
        elif k == "torus":
            bpy.ops.mesh.primitive_torus_add(major_segments=ob.get("segments", 128), minor_segments=ob.get("rings", 48), major_radius=1, minor_radius=ob.get("minor", 0.35))
            bpy.ops.object.shade_smooth()
        elif k == "cylinder":
            bpy.ops.mesh.primitive_cylinder_add(vertices=ob.get("segments", 128), radius=1, depth=2)
        elif k == "sphere":
            bpy.ops.mesh.primitive_uv_sphere_add(segments=ob.get("segments", 128), ring_count=ob.get("rings", 64), radius=1)
            bpy.ops.object.shade_smooth()
        o = bpy.context.active_object
        o.location = ob.get("location", [0, 0, 0])
        o.scale = ob.get("scale", [1, 1, 1])
        o.rotation_euler = [math.radians(a) for a in ob.get("rotation", [0, 0, 0])]
        o.data.materials.append(material(ob.get("material", {})))
        for k, v in ob.get("set", {}).items():
            setattr(o, k, v)
    return sc


def pixels(path):
    im = bpy.data.images.load(path)
    im.colorspace_settings.name = "Non-Color"
    w, h = im.size
    px = np.empty(w * h * 4, np.float32)
    im.pixels.foreach_get(px)
    bpy.data.images.remove(im)
    return px.reshape(h, w, 4)[::-1]


for f in files:
    for name, s in json.load(open(f)).items():
        sc = build(s)
        path = f"{out}/{name}.exr"
        r = sc.render
        r.image_settings.file_format = "OPEN_EXR"
        r.image_settings.color_depth = "32"
        r.image_settings.color_mode = "RGBA"
        r.filepath = path
        times = []
        for k in range(repeat):
            t = time.time()
            bpy.ops.render.render(write_still=repeat == 1)
            times.append(time.time() - t)
        t = times[0]
        if repeat > 1:
            print(f"{name}: times", " ".join(f"{x:.2f}" for x in times))
        if noise:
            r.resolution_percentage = 50
            two = []
            for sc.cycles.seed in (11, 12):
                bpy.ops.render.render(write_still=True)
                two.append(pixels(path)[..., :3].astype(np.float64))
            a, b = two
            e = np.sort(((a - b) ** 2 * 0.5 / ((0.5 * (a + b)) ** 2 + 0.01)).mean(-1).ravel())
            e = e[: len(e) - len(e) // 1000]  # the few fireflies are another matter
            print(f"{name}: noise {e.mean() ** 0.5:.4f} brightness {(a.mean() + b.mean()) / 2:.4f}")
        if noise or repeat > 1:
            continue
        px = pixels(path)
        h, w = px.shape[:2]
        with open(f"{out}/{name}.f32", "wb") as fh:
            np.array([w, h], np.uint32).tofile(fh)
            px.astype(np.float32).tofile(fh)
        print(f"{name}: {t:.2f}s mean {px[..., :3].mean((0, 1))} mid {px[h // 2, w // 2, :3]}")
