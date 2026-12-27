"""Record what nodes that look at the surface itself return in the real Blender.

    refblender surface.py <out folder>

Three objects (a smooth ball, a box, a sheet seen from behind), all turned and stretched, are rendered with
one sample per pixel. Everything a program can ask about the hit (`ShadeInput`) is computed here from the
mesh and the matrices; the results of the nodes are read from float AOV passes. Writes surface.json and
surface.f32; `cargo run -p genga-render --example compare_nodes -- <out folder>` compares.

Differences that stay: Ray Length (Blender leaves out the way to the near clip plane); Bump over Window or
Normal coordinates (Genga does not know how those change across the surface: no bump); the radial tangent
of a flat sheet around an axis in its plane (undefined).
"""
import bpy, json, math, os, sys
import numpy as np
import OpenImageIO as oiio
from mathutils import Euler, Matrix

args = sys.argv[sys.argv.index("--") + 1:]
out = args[0]
os.makedirs(out, exist_ok=True)
SIDE = 40
N = SIDE * SIDE
# rendered finer than looked at, because Bump looks one pixel to the side
FINE = 25
BATCH = 30

# ---------------------------------------------------------------- cases
cases = []


def case(kind, outputs, props=None, more=None, **inputs):
    """`more`: other nodes by name -> (type, props, inputs). An input "@Name.Socket" is a link."""
    nodes = {"N": (kind, props or {}, {k.replace("_", " "): v for k, v in inputs.items()}), **(more or {})}
    for o in outputs.split(","):
        cases.append({"out": o, "nodes": {k: {"type": t, "props": p, "inputs": i} for k, (t, p, i) in nodes.items()}})


COORDS = {"C": ("ShaderNodeTexCoord", {}, {})}


def noise(coord, scale=2.0):
    return {**COORDS, "H": ("ShaderNodeTexNoise", {}, {"Vector": "@C." + coord, "Scale": scale, "Detail": 0.0})}


TILT = {"T": ("ShaderNodeCombineXYZ", {}, {"X": 0.3, "Y": -0.5, "Z": 0.9})}

case("ShaderNodeNewGeometry", "Position,Normal,True Normal,Incoming,Tangent,Backfacing")
case("ShaderNodeTexCoord", "Generated,Normal,UV,Object,Camera,Window,Reflection")
case("ShaderNodeUVMap", "UV")
case("ShaderNodeCameraData", "View Vector,View Z Depth,View Distance")
case("ShaderNodeObjectInfo", "Location,Color,Alpha,Object Index,Material Index")
case("ShaderNodeLightPath", "Is Camera Ray,Is Shadow Ray,Is Diffuse Ray,Is Glossy Ray,Is Singular Ray,Is Reflection Ray,Is Transmission Ray,Ray Length,Ray Depth")
for ior in (1.0, 1.45, 2.5, 0.7):
    case("ShaderNodeFresnel", "Fac", IOR=ior)
case("ShaderNodeFresnel", "Fac", more=TILT, IOR=1.5, Normal="@T.Vector")
for b in (0.0, 0.2, 0.5, 0.8, 1.0):
    case("ShaderNodeLayerWeight", "Fresnel,Facing", Blend=b)
case("ShaderNodeLayerWeight", "Fresnel,Facing", more=TILT, Blend=0.3, Normal="@T.Vector")
for a in "XYZ":
    case("ShaderNodeTangent", "Tangent", {"direction_type": "RADIAL", "axis": a})
case("ShaderNodeTangent", "Tangent", {"direction_type": "UV_MAP"})
for s in (0.01, 0.05, 0.3):
    case("ShaderNodeWireframe", "Fac", {"use_pixel_size": False}, Size=s)
case("ShaderNodeWireframe", "Fac", {"use_pixel_size": True}, Size=1.5)
for v in ([0.5, 0.5, 1.0, 1], [0.8, 0.3, 0.9, 1], [0.1, 0.9, 0.6, 1], [0.6, 0.55, 0.2, 1]):
    for sp in "TANGENT OBJECT WORLD BLENDER_OBJECT BLENDER_WORLD".split():
        for st in (1.0, 0.4, 2.5):
            case("ShaderNodeNormalMap", "Normal", {"space": sp}, Strength=st, Color=v)
for t in "VECTOR POINT NORMAL".split():
    for a in "WORLD OBJECT CAMERA".split():
        for b in "WORLD OBJECT CAMERA".split():
            case("ShaderNodeVectorTransform", "Vector", {"vector_type": t, "convert_from": a, "convert_to": b}, Vector=[0.3, -0.7, 0.5])
for co in "Object Generated UV Normal Window Reflection Camera".split():
    case("ShaderNodeBump", "Normal", more=noise(co), Strength=1.0, Distance=0.3, Height="@H.Fac")
for st, di, inv in ((0.5, 0.2, False), (2.0, 0.1, False), (1.0, 0.2, True), (1.0, 5.0, False), (0.0, 1.0, False)):
    case("ShaderNodeBump", "Normal", {"invert": inv}, noise("Object"), Strength=st, Distance=di, Height="@H.Fac")
case("ShaderNodeBump", "Normal", more={**noise("Object"), **TILT}, Distance=0.2, Height="@H.Fac", Normal="@T.Vector")
case("ShaderNodeBump", "Normal", more={**noise("Object"), "B": ("ShaderNodeBump", {}, {"Distance": 0.2, "Height": "@G.Fac"}), "G": ("ShaderNodeTexNoise", {}, {"Vector": "@C.Generated", "Scale": 3.0, "Detail": 0.0})}, Distance=0.2, Height="@H.Fac", Normal="@B.Normal")
case("ShaderNodeDisplacement", "Displacement", more=noise("Object"), Height="@H.Fac", Midlevel=0.3, Scale=0.7)
case("ShaderNodeDisplacement", "Displacement", {"space": "WORLD"}, noise("Object"), Height="@H.Fac", Midlevel=0.3, Scale=0.7)
case("ShaderNodeNormal", "Dot", more={"G": ("ShaderNodeNewGeometry", {}, {})}, Normal="@G.Normal")
BOX = {"I": None}
for blend in (0.0, 0.3, 1.0):
    for c in ("Generated", "Object"):
        case("ShaderNodeTexImage", "Color", {"image": {"file": "dots.exr", "colorspace": "Linear Rec.709"}, "projection": "BOX", "projection_blend": blend}, COORDS, Vector="@C." + c)
case("ShaderNodeTexImage", "Color", {"image": {"file": "dots.exr", "colorspace": "Linear Rec.709"}})
# coordinates that nobody plugs in
for kind, o in (("ShaderNodeTexNoise", "Fac"), ("ShaderNodeTexVoronoi", "Distance"), ("ShaderNodeTexWave", "Fac"), ("ShaderNodeTexMagic", "Color"), ("ShaderNodeTexChecker", "Fac"), ("ShaderNodeTexGradient", "Fac"), ("ShaderNodeTexBrick", "Fac"), ("ShaderNodeTexWhiteNoise", "Value")):
    case(kind, o)

rng = np.random.default_rng(3)
f = oiio.ImageOutput.create(os.path.join(out, "dots.exr"))
f.open(os.path.join(out, "dots.exr"), oiio.ImageSpec(8, 5, 3, "float"))
f.write_image(rng.uniform(0, 1, (5, 8, 3)).astype(np.float32))
f.close()

# ---------------------------------------------------------------- the scene
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
sc.cycles.device = "CPU"
sc.cycles.samples = 1
sc.cycles.use_denoising = False
sc.cycles.use_adaptive_sampling = False
sc.cycles.pixel_filter_type = "BOX"
sc.cycles.filter_width = 0.01
sc.render.resolution_x = sc.render.resolution_y = SIDE * FINE
sc.render.resolution_percentage = 100
im = sc.render.image_settings
if hasattr(im, "media_type"):
    im.media_type = "MULTI_LAYER_IMAGE"
im.file_format = "OPEN_EXR_MULTILAYER"
im.color_depth = "32"
cam = bpy.data.cameras.new("cam")
cam.angle = 0.6
co = bpy.data.objects.new("cam", cam)
sc.collection.objects.link(co)
sc.camera = co
mat = bpy.data.materials.new("m")
mat.use_nodes = True
mat.pass_index = 7


def look_at(ob, eye, target):
    from mathutils import Vector
    d = Vector(target) - Vector(eye)
    ob.matrix_world = Matrix.Translation(eye) @ d.to_track_quat("-Z", "Y").to_matrix().to_4x4() @ Matrix.Rotation(0.3, 4, "Z")


def ball():
    bpy.ops.mesh.primitive_uv_sphere_add(segments=24, ring_count=12, radius=1)
    bpy.ops.object.shade_smooth()


def box():
    bpy.ops.mesh.primitive_cube_add(size=1.6)


def sheet():
    bpy.ops.mesh.primitive_plane_add(size=2)
    for l in bpy.context.object.data.uv_layers.active.data:
        l.uv = (l.uv[0] * 0.7 + l.uv[1] * 0.2, l.uv[1] * 1.3)


SHAPES = {"ball": (ball, (0.3, 0.5, 0.7), (1.2, 0.8, 0.6), (3.5, -4, 2.2)), "box": (box, (0.2, -0.4, 0.5), (1.1, 0.7, 0.9), (4, -3, 2.6)), "sheet": (sheet, (2.8, 0.3, 0.4), (1.3, 0.9, 1), (0.8, -1.5, 5))}


def picture(v):
    p = bpy.data.images.get(v["file"]) or bpy.data.images.load(os.path.abspath(os.path.join(out, v["file"])))
    p.colorspace_settings.name = v["colorspace"]
    return p


def build(tree, c):
    made = {}
    for name, d in c["nodes"].items():
        made[name] = n = tree.nodes.new(d["type"])
        for k, v in d["props"].items():
            setattr(n, k, picture(v) if k == "image" else v)
    for name, d in c["nodes"].items():
        ins = {s.identifier: s for s in made[name].inputs}
        for k, v in d["inputs"].items():
            if isinstance(v, str):
                a, s = v[1:].split(".")
                tree.links.new(next(o for o in made[a].outputs if o.identifier == s), ins[k])
            else:
                ins[k].default_value = v
    return next(o for o in made["N"].outputs if o.identifier == c["out"])


vl = sc.view_layers[0]
for i in range(BATCH):
    a = vl.aovs.add()
    a.name = f"c{i}"
    a.type = "COLOR"


def render():
    path = os.path.join(out, "batch.exr")
    sc.render.filepath = path
    values = np.zeros((len(cases), SIDE, SIDE, 3), np.float32)
    t = mat.node_tree
    for start in range(0, len(cases), BATCH):
        t.nodes.clear()
        mo = t.nodes.new("ShaderNodeOutputMaterial")
        t.links.new(t.nodes.new("ShaderNodeEmission").outputs[0], mo.inputs["Surface"])
        for i, c in enumerate(cases[start:start + BATCH]):
            o = t.nodes.new("ShaderNodeOutputAOV")
            o.aov_name = f"c{i}"
            t.links.new(build(t, c), o.inputs["Color"])
        bpy.ops.render.render(write_still=True)
        f = oiio.ImageInput.open(path)
        sub = 0
        while f.seek_subimage(sub, 0):
            spec = f.spec()
            px = np.asarray(f.read_image(sub, 0, 0, spec.nchannels, "float")).reshape(spec.height, spec.width, spec.nchannels)
            px = px[::-1][FINE // 2::FINE, FINE // 2::FINE]
            for ch, name in enumerate(spec.channelnames):
                full = name if name.count(".") > 1 else f"{spec.getattribute('name')}.{name}"
                parts = full.split(".")
                aov = next((p for p in parts if p[:1] == "c" and p[1:].isdigit()), None)
                if aov and parts[-1] in "RGB" and start + int(aov[1:]) < len(cases):
                    values[start + int(aov[1:]), :, :, "RGB".find(parts[-1])] = px[:, :, ch]
            sub += 1
        f.close()
        os.remove(path)
    return values.reshape(len(cases), N, 3)


def unit(v):
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-30)


shapes, all_values = [], []
for name, (make, rot, scale, eye) in SHAPES.items():
    make()
    ob = bpy.context.object
    ob.rotation_euler = Euler(rot)
    ob.scale = scale
    ob.location = (0.3, -0.2, 0.1)
    ob.color = (0.2, 0.5, 0.9, 0.6)
    ob.pass_index = 3
    ob.data.materials.append(mat)
    look_at(co, eye, ob.location)
    bpy.context.view_layer.update()
    # ------------------------------------------------ the same hits, computed here
    me = ob.data
    me.calc_loop_triangles()
    me.calc_tangents()
    M = np.array(ob.matrix_world)
    Mi = np.linalg.inv(M)
    P = np.array([v.co for v in me.vertices])
    tri = np.array([t.vertices for t in me.loop_triangles])
    loops = np.array([t.loops for t in me.loop_triangles])
    uv = np.array([l.uv for l in me.uv_layers.active.data])[loops]
    smooth = np.array([me.polygons[t.polygon_index].use_smooth for t in me.loop_triangles])
    corner = np.array([l.normal for l in me.loops])[loops]
    tang = np.array([l.tangent for l in me.loops])[loops]
    sign = np.array([l.bitangent_sign for l in me.loops])[loops]
    W = P @ M[:3, :3].T + M[:3, 3]
    A, B, C = W[tri[:, 0]], W[tri[:, 1]], W[tri[:, 2]]
    cw = np.array(co.matrix_world)
    half = math.tan(cam.angle / 2)
    xy = ((np.arange(SIDE) + 0.5) / SIDE * 2 - 1) * half
    X, Y = np.meshgrid(xy, xy)
    d = unit(np.stack([X.ravel(), Y.ravel(), -np.ones(N)], 1)) @ cw[:3, :3].T
    o = cw[:3, 3]
    e1, e2 = B - A, C - A
    pv = np.cross(d[:, None], e2[None])
    det = (pv * e1).sum(-1)
    with np.errstate(all="ignore"):
        tv = o - A
        u = (pv * tv).sum(-1) / det
        q = np.cross(tv, e1)
        v = (d[:, None] * q[None]).sum(-1) / det
        dist = (e2 * q).sum(-1)[None] / det
    ok = (u >= 0) & (v >= 0) & (u + v <= 1) & (dist > 1e-6)
    dist = np.where(ok, dist, np.inf)
    k = dist.argmin(1)
    r = np.arange(N)
    hit = np.isfinite(dist[r, k])
    k, r = k[hit], r[hit]
    d, u, v, dist = d[r], u[r, k], v[r, k], dist[r, k]
    b = np.stack([1 - u - v, u, v], 1)
    at = lambda x: (x[k] * b.reshape(b.shape + (1,) * (x.ndim - 2))).sum(1)
    pos = o + d * dist[:, None]
    face = unit(np.cross(e1, e2)[k]) * np.sign(np.linalg.det(M[:3, :3]))
    nob = np.where(smooth[k][:, None], unit(at(corner)), unit(np.cross(P[tri[:, 1]] - P[tri[:, 0]], P[tri[:, 2]] - P[tri[:, 0]]))[k])
    # Blender blends the corner normals after bringing them to the world
    nor = unit(np.where(smooth[k][:, None], at(unit(corner @ Mi[:3, :3])), nob @ Mi[:3, :3]))
    back = (face * d).sum(1) > 0
    nob = unit(nor @ M[:3, :3])
    s = np.where(back, -1.0, 1.0)[:, None]
    # how UV grows over the triangle
    Gu = np.linalg.pinv(np.stack([e1, e2], 1))[k]
    duv = np.stack([uv[:, 1] - uv[:, 0], uv[:, 2] - uv[:, 0]], 1)[k]
    grad = np.einsum("nij,njk->nik", Gu, duv)
    edges = [(A, B), (B, C), (C, A)]
    lines = np.min([np.linalg.norm(np.cross(pos - a[k], unit(b_ - a)[k]), axis=1) for a, b_ in edges], 0)
    lo, hi = P.min(0), P.max(0)
    size = np.where(hi > lo, hi - lo, 1)
    obp = pos @ Mi[:3, :3].T + Mi[:3, 3]
    right, up_, fwd = cw[:3, 0], cw[:3, 1], -cw[:3, 2]
    rel = pos - o
    campos = np.stack([rel @ right, rel @ up_, rel @ fwd], 1)
    fields = {
        "position": pos, "normal": nor * s, "geo_normal": face * s, "incoming": -d, "tangent": unit(at(tang) @ M[:3, :3].T), "tangent_sign": sign[k, 0] * s[:, 0], "uv": at(uv), "object_position": obp, "object_normal": nob * s,
        "generated": (obp - lo) / size + np.where(hi > lo, 0, 0.5), "footprint": campos[:, 2] * 2 * half / SIDE / FINE, "barycentric": np.stack([u, v], 1), "grad_u": grad[:, :, 0], "grad_v": grad[:, :, 1], "edge_distance": lines,
        "backfacing": back * 1.0, "ray_length": dist, "camera_position": campos, "window": np.stack([(r % SIDE + 0.5) / SIDE, (r // SIDE + 0.5) / SIDE], 1),
    }
    # away from the outline, where single and double precision may see different faces
    inner = np.abs((face * d).sum(1)) > 0.02
    shapes.append({"name": name, "count": int(inner.sum()), "object_to_world": M[:3].ravel().tolist(), "world_to_object": Mi[:3].ravel().tolist(), "camera_right": right.tolist(), "camera_up": up_.tolist(), "generated_scale": (1 / size).tolist(),
                   "fields": {n: np.asarray(x, np.float32)[inner].ravel().tolist() for n, x in fields.items()}})
    all_values.append(render()[:, r[inner]])
    ob.hide_render = True
    print(name, int(inner.sum()), "points")
json.dump({"cases": cases, "shapes": shapes}, open(os.path.join(out, "surface.json"), "w"))
np.concatenate([v.ravel() for v in all_values]).astype(np.float32).tofile(os.path.join(out, "surface.f32"))
print(len(cases), "cases")
