"""Record what every shader node of the real Blender returns, as numbers.

    refblender nodes.py <out folder> [only these node types...]

Writes cases.json (points, and per case a node type, its settings and where its inputs come from) and
values.f32 (per case: N points x RGB). `cargo run -p genga-render --example compare_nodes -- <out folder>`
runs the same cases through Genga and prints the differences.

A plane of N small faces is rendered with one pixel per face. The inputs are face attributes, so every
sample inside a pixel sees exactly the same numbers; the outputs are read from float AOV passes.
"""
import bpy, json, os, random, sys
import numpy as np
import OpenImageIO as oiio

SIDE = 32
N = SIDE * SIDE
args = sys.argv[sys.argv.index("--") + 1:]
out, only = args[0], set(args[1:])
os.makedirs(out, exist_ok=True)

# ---------------------------------------------------------------- inputs
rng = np.random.default_rng(7)
chan = {
    "a": rng.uniform(-4, 4, (N, 3)),      # vectors
    "b": rng.uniform(-2, 2, (N, 3)),
    "c": rng.uniform(0, 1.2, (N, 3)),     # colours, a little above 1
    "u": rng.uniform(-4, 4, N),           # scalars
    "v": rng.uniform(-2, 2, N),
    "s": rng.uniform(0, 1, N),
}
chan["a"][:8] = [[0, 0, 0], [1, 0, 0], [0, 1, 0], [0, 0, 1], [1, 1, 1], [-1, -2, 3], [0.5, 0.5, 0.5], [-0.25, 0.75, 0]]
chan["u"][:6] = [0, 1, -1, 2, 0.5, -0.5]
chan["v"][:6] = [0, 1, 2, -1, 0.5, 0.25]
chan["s"][:4] = [0, 1, 0.5, 0.25]
chan["c"][:4] = [[0, 0, 0], [1, 1, 1], [1, 0, 0], [0.5, 0.5, 0.5]]
# just beside whole numbers, where cells begin
chan["l"] = rng.integers(-3, 4, (N, 3)) + rng.choice([0, 1e-7, 3e-7, 1e-6, 3e-6, 1e-5, 1e-4], (N, 3)) * rng.choice([-1, 1], (N, 3))
chan["e"] = np.linspace(-0.5, 1.5, N)
chan["g"] = np.stack([chan["e"]] * 3, 1)
chan = {k: v.astype(np.float32) for k, v in chan.items()}

# ---------------------------------------------------------------- cases
cases = []


def case(kind, outputs, props=None, **inputs):
    if only and kind not in only:
        return
    for o in outputs.split(","):
        cases.append({"type": kind, "output": o, "props": props or {}, "inputs": {k.replace("_", " "): v for k, v in inputs.items()}})


MATH = "ADD SUBTRACT MULTIPLY DIVIDE MULTIPLY_ADD POWER LOGARITHM SQRT INVERSE_SQRT ABSOLUTE EXPONENT MINIMUM MAXIMUM LESS_THAN GREATER_THAN SIGN COMPARE SMOOTH_MIN SMOOTH_MAX ROUND FLOOR CEIL TRUNC FRACT MODULO FLOORED_MODULO WRAP SNAP PINGPONG SINE COSINE TANGENT ARCSINE ARCCOSINE ARCTANGENT ARCTAN2 SINH COSH TANH RADIANS DEGREES"
for op in MATH.split():
    cases += [{"type": "ShaderNodeMath", "output": "Value", "props": {"operation": op}, "inputs": {"Value": "@u", "Value_001": "@v", "Value_002": "@s"}}] if not only or "ShaderNodeMath" in only else []
case("ShaderNodeMath", "Value", {"operation": "ADD", "use_clamp": True}, Value="@u")
VMATH = "ADD SUBTRACT MULTIPLY DIVIDE MULTIPLY_ADD CROSS_PRODUCT PROJECT REFLECT REFRACT FACEFORWARD DOT_PRODUCT DISTANCE LENGTH SCALE NORMALIZE ABSOLUTE POWER SIGN MINIMUM MAXIMUM ROUND FLOOR CEIL FRACTION MODULO WRAP SNAP SINE COSINE TANGENT"
for op in VMATH.split():
    o = "Value" if op in ("DOT_PRODUCT", "DISTANCE", "LENGTH") else "Vector"
    if not only or "ShaderNodeVectorMath" in only:
        cases.append({"type": "ShaderNodeVectorMath", "output": o, "props": {"operation": op}, "inputs": {"Vector": "@a", "Vector_001": "@b", "Vector_002": "@c", "Scale": "@s"}})

BLEND = "MIX DARKEN MULTIPLY BURN LIGHTEN SCREEN DODGE ADD OVERLAY SOFT_LIGHT LINEAR_LIGHT DIFFERENCE EXCLUSION SUBTRACT DIVIDE HUE SATURATION COLOR VALUE"
for op in BLEND.split():
    case("ShaderNodeMix", "Result", {"data_type": "RGBA", "blend_type": op}, Factor="@s", A="@c", B="@b")
    case("ShaderNodeMix", "Result", {"data_type": "RGBA", "blend_type": op, "clamp_result": True}, Factor="@s", A="@c", B=[0.7, 0.2, 0.05, 1])
    case("ShaderNodeMixRGB", "Color", {"blend_type": op}, Fac="@s", Color1="@c", Color2=[0.1, 0.8, 0.6, 1])
case("ShaderNodeMix", "Result", {"data_type": "FLOAT"}, Factor="@u", A="@v", B=3.0)
case("ShaderNodeMix", "Result", {"data_type": "FLOAT", "clamp_factor": False}, Factor="@u", A="@v", B=3.0)
case("ShaderNodeMix", "Result", {"data_type": "VECTOR"}, Factor="@s", A="@a", B="@b")

for ip in "LINEAR STEPPED SMOOTHSTEP SMOOTHERSTEP".split():
    for cl in (True, False):
        for fm, to in ((-2.0, 3.0), (3.0, -1.0)):
            args_ = {"Value": "@u", "From Min": fm, "From Max": 1.5, "To Min": -1.0, "To Max": to, "Steps": 5.0}
            if not only or "ShaderNodeMapRange" in only:
                cases.append({"type": "ShaderNodeMapRange", "output": "Result", "props": {"interpolation_type": ip, "clamp": cl}, "inputs": args_})
case("ShaderNodeClamp", "Result", {}, Value="@u", Min=-1.0, Max=0.5)
case("ShaderNodeClamp", "Result", {"clamp_type": "RANGE"}, Value="@u", Min=1.0, Max="@v")

for m in "RGB HSV HSL".split():
    case("ShaderNodeSeparateColor", "Red,Green,Blue", {"mode": m}, Color="@c")
    case("ShaderNodeCombineColor", "Color", {"mode": m}, Red="@s", Green=0.6, Blue=0.4)
    case("ShaderNodeCombineColor", "Color", {"mode": m}, Red=0.3, Green="@s", Blue=0.7)
    case("ShaderNodeCombineColor", "Color", {"mode": m}, Red=0.3, Green=0.4, Blue="@v")
case("ShaderNodeSeparateXYZ", "X,Y,Z", {}, Vector="@a")
case("ShaderNodeCombineXYZ", "Vector", {}, X="@u", Y="@v", Z=2.0)
case("ShaderNodeRGBToBW", "Val", {}, Color="@c")
case("ShaderNodeHueSaturation", "Color", {}, Hue="@s", Saturation=1.3, Value=0.9, Fac=1.0, Color="@c")
case("ShaderNodeHueSaturation", "Color", {}, Hue=0.7, Saturation="@v", Value=1.4, Fac="@s", Color="@c")
case("ShaderNodeBrightContrast", "Color", {}, Color="@c", Bright="@v", Contrast=0.7)
case("ShaderNodeBrightContrast", "Color", {}, Color="@c", Bright=0.1, Contrast="@v")
case("ShaderNodeGamma", "Color", {}, Color="@c", Gamma=2.2)
case("ShaderNodeGamma", "Color", {}, Color="@b", Gamma=0.5)
case("ShaderNodeInvert", "Color", {}, Fac="@s", Color="@c")
case("ShaderNodeBlackbody", "Color", {}, Temperature="@t")
case("ShaderNodeWavelength", "Color", {}, Wavelength="@w")

ramp = [(0.1, (0.1, 0.4, 0.9, 1)), (0.35, (0.9, 0.2, 0.1, 0.5)), (0.6, (0.2, 0.8, 0.3, 1)), (0.9, (1, 1, 0.8, 0.2))]
for ip in "LINEAR EASE CONSTANT CARDINAL B_SPLINE".split():
    r = {"interpolation": ip, "elements": [{"position": p, "color": c} for p, c in ramp]}
    case("ShaderNodeValToRGB", "Color,Alpha", {"color_ramp": r}, Fac="@s")
    r2 = {"interpolation": ip, "elements": r["elements"][:2]}
    case("ShaderNodeValToRGB", "Color", {"color_ramp": r2}, Fac="@v")
for mode in "HSV HSL".split():
    for hue in "NEAR FAR CW CCW".split():
        r = {"interpolation": "LINEAR", "color_mode": mode, "hue_interpolation": hue, "elements": [{"position": p, "color": c} for p, c in ramp]}
        case("ShaderNodeValToRGB", "Color", {"color_ramp": r}, Fac="@s")
lin = [[0, 0], [1, 1]]
for cv in ([[[0, 0], [0.3, 0.7], [1, 1]], lin, lin, lin], [lin, [[0, 0.2], [0.5, 0.4], [0.7, 0.9], [1, 0.5]], [[0.2, 0], [0.8, 1]], lin], [lin, lin, lin, [[0, 0], [0.25, 0.1], [0.75, 0.9], [1, 1]]], [[[0, 1], [1, 0]], [[0, 0], [0.5, 0.9], [1, 0]], lin, [[0, 0.1], [1, 0.8]]]):
    case("ShaderNodeRGBCurve", "Color", {"mapping": {"curves": cv}}, Fac=1.0, Color="@c")
    case("ShaderNodeRGBCurve", "Color", {"mapping": {"curves": cv}}, Fac="@s", Color="@b")

for t in "POINT TEXTURE VECTOR NORMAL".split():
    case("ShaderNodeMapping", "Vector", {"vector_type": t}, Vector="@a", Location=[0.3, -1.0, 2.0], Rotation=[0.4, -0.7, 1.9], Scale=[2.0, 0.5, -1.5])
    case("ShaderNodeMapping", "Vector", {"vector_type": t}, Vector="@a", Location="@b", Rotation="@b", Scale=[2.0, 0.5, 1.5])
for t in "AXIS_ANGLE X_AXIS Y_AXIS Z_AXIS EULER_XYZ".split():
    for inv in (False, True):
        case("ShaderNodeVectorRotate", "Vector", {"rotation_type": t, "invert": inv}, Vector="@a", Center=[0.1, 0.2, -0.3], Axis=[1.0, 2.0, -0.5], Angle="@u", Rotation="@b")

NOISE = "FBM MULTIFRACTAL RIDGED_MULTIFRACTAL HYBRID_MULTIFRACTAL HETERO_TERRAIN".split()
for d in "1D 2D 3D 4D".split():
    for nt in NOISE:
        p = {"noise_dimensions": d, "noise_type": nt}
        case("ShaderNodeTexNoise", "Fac,Color", p, Vector="@a", W="@u", Scale=2.3, Detail=3.4, Roughness=0.6, Lacunarity=2.1, Offset=0.7, Gain=1.3, Distortion=0.0)
        case("ShaderNodeTexNoise", "Fac", p, Vector="@a", W="@u", Scale=1.7, Detail=2.0, Roughness=0.4, Lacunarity=1.9, Offset=0.2, Gain=0.8, Distortion=0.8)
    p = {"noise_dimensions": d, "normalize": False}
    case("ShaderNodeTexNoise", "Fac,Color", p, Vector="@a", W="@u", Scale=5.0, Detail=0.0)
    case("ShaderNodeTexNoise", "Fac", p, Vector="@a", W="@u", Scale=5.0, Detail=15.0, Roughness=1.0)
case("ShaderNodeTexNoise", "Fac", {}, Vector="@a", Scale=5.0, Detail="@u", Roughness="@v", Lacunarity="@v")
case("ShaderNodeTexNoise", "Fac", {}, Vector="@a", Scale="@u", Detail=1.0, Distortion="@v")

for d in "1D 2D 3D 4D".split():
    for f in "F1 F2 SMOOTH_F1".split():
        for m in ("EUCLIDEAN", "MANHATTAN", "CHEBYCHEV", "MINKOWSKI") if d != "1D" else ("EUCLIDEAN",):
            o = "Distance,Color" + ("" if d == "1D" else ",Position") + (",W" if d in ("1D", "4D") else "")
            case("ShaderNodeTexVoronoi", o, {"voronoi_dimensions": d, "feature": f, "distance": m}, Vector="@a", W="@u", Scale=1.7, Smoothness=0.4, Exponent=1.5, Randomness=0.9)
    case("ShaderNodeTexVoronoi", "Distance", {"voronoi_dimensions": d, "feature": "DISTANCE_TO_EDGE"}, Vector="@a", W="@u", Scale=1.7, Randomness=0.8)
    case("ShaderNodeTexVoronoi", "Distance", {"voronoi_dimensions": d, "feature": "DISTANCE_TO_EDGE", "normalize": True}, Vector="@a", W="@u", Scale=1.7, Detail=2.5, Roughness=0.7, Lacunarity=2.2)
    case("ShaderNodeTexVoronoi", "Radius", {"voronoi_dimensions": d, "feature": "N_SPHERE_RADIUS"}, Vector="@a", W="@u", Scale=1.7, Randomness=0.8)
    for f in "F1 F2 SMOOTH_F1".split():
        for nz in (False, True):
            case("ShaderNodeTexVoronoi", "Distance,Color", {"voronoi_dimensions": d, "feature": f, "normalize": nz}, Vector="@a", W="@u", Scale=1.3, Detail=2.6, Roughness=0.6, Lacunarity=2.3)
case("ShaderNodeTexVoronoi", "Distance,Position", {}, Vector="@a", Scale=3.0, Detail=0.0, Randomness="@v")
case("ShaderNodeTexVoronoi", "Distance", {"feature": "SMOOTH_F1"}, Vector="@a", Scale=3.0, Smoothness="@s")
case("ShaderNodeTexVoronoi", "Distance", {"feature": "SMOOTH_F1"}, Vector="@a", Scale=3.0, Smoothness=0.0)
case("ShaderNodeTexVoronoi", "Distance", {"distance": "MINKOWSKI"}, Vector="@a", Scale=3.0, Exponent="@s")

for d in "1D 2D 3D 4D".split():
    case("ShaderNodeTexWhiteNoise", "Value,Color", {"noise_dimensions": d}, Vector="@a", W="@u")
for pr in "SIN SAW TRI".split():
    for x in "X Y Z DIAGONAL".split():
        case("ShaderNodeTexWave", "Color,Fac", {"wave_type": "BANDS", "bands_direction": x, "wave_profile": pr}, Vector="@a", Scale=1.3)
    for x in "X Y Z SPHERICAL".split():
        case("ShaderNodeTexWave", "Fac", {"wave_type": "RINGS", "rings_direction": x, "wave_profile": pr}, Vector="@a", Scale=1.3, Distortion=2.5, Detail=2.5, Detail_Scale=1.5, Detail_Roughness=0.6, Phase_Offset=0.7)
for d in range(0, 11):
    case("ShaderNodeTexMagic", "Color,Fac", {"turbulence_depth": d}, Vector="@a", Scale=1.3, Distortion=1.4)
case("ShaderNodeTexChecker", "Color,Fac", {}, Vector="@a", Scale=1.7, Color1="@c", Color2=[0.1, 0.2, 0.3, 1])
for g in "LINEAR QUADRATIC EASING DIAGONAL SPHERICAL QUADRATIC_SPHERE RADIAL".split():
    case("ShaderNodeTexGradient", "Color,Fac", {"gradient_type": g}, Vector="@b")
case("ShaderNodeTexBrick", "Color,Fac", {}, Vector="@a", Scale=1.7, Color1="@c", Color2=[0.1, 0.2, 0.3, 1], Mortar=[0.9, 0.9, 0.8, 1])
case("ShaderNodeTexBrick", "Color,Fac", {"offset": 0.3, "offset_frequency": 3, "squash": 1.6, "squash_frequency": 2}, Vector="@a", Scale=1.7, Mortar_Size=0.05, Mortar_Smooth=0.8, Bias=-0.3, Brick_Width=0.7, Row_Height=0.4)
case("ShaderNodeTexBrick", "Color,Fac", {"offset": 0.5, "offset_frequency": 1}, Vector="@a", Scale=3.0, Mortar_Size=0.05, Mortar_Smooth=0.0, Bias=0.4)

# far away, where floats get coarse
for d in "1D 2D 3D 4D".split():
    for big in (3e4, 3e5, 3e6, 3e7):
        case("ShaderNodeTexNoise", "Fac", {"noise_dimensions": d, "normalize": False}, Vector="@a", W="@u", Scale=big, Detail=0.0)
for d in "1D 2D 3D".split():
    for detail in (0.0, 0.5, 1.0, 1.5, 3.0):
        for nz in (False, True):
            case("ShaderNodeTexVoronoi", "Distance", {"voronoi_dimensions": d, "feature": "DISTANCE_TO_EDGE", "normalize": nz}, Vector="@a", W="@u", Scale=1.7, Detail=detail, Roughness=0.7, Lacunarity=2.2, Randomness=0.8)
for bend in (0.0, -0.7):
    for d in (0, 3):
        case("ShaderNodeTexMagic", "Color", {"turbulence_depth": d}, Vector="@a", Scale=1.3, Distortion=bend)
for scale in (1.0, 2.0, 5.0):
    case("ShaderNodeTexChecker", "Fac", {}, Vector="@l", Scale=scale)
case("ShaderNodeTexBrick", "Fac", {}, Vector="@l", Scale=1.0, Mortar_Size=0.0)
case("ShaderNodeTexBrick", "Color", {}, Vector="@l", Scale=1.0, Mortar_Size=0.0)
case("ShaderNodeTexVoronoi", "Color", {}, Vector="@l", Scale=1.0)
case("ShaderNodeTexGradient", "Fac", {"gradient_type": "RADIAL"}, Vector="@l")
case("ShaderNodeTexGradient", "Fac", {"gradient_type": "SPHERICAL"}, Vector="@l")
for ip in "LINEAR EASE CONSTANT CARDINAL B_SPLINE".split():
    for n in (1, 2, 4):
        case("ShaderNodeValToRGB", "Color", {"color_ramp": {"interpolation": ip, "elements": [{"position": p, "color": c} for p, c in ramp[:n]]}}, Fac="@e")
one = [[[0, 0], [0.3, 0.7], [1, 1]], [[0, 0.2], [0.5, 0.4], [0.7, 0.9], [1, 0.5]], [[0.2, 0], [0.8, 1]], [[0, 0], [0.25, 0.1], [0.75, 0.9], [1, 1]], [[0, 0], [0.5, 0.9], [1, 0]], [[0, 0], [0.1, 0.8], [0.9, 0.7], [1, 0]], [[0, 0.3], [0.05, 0.3], [0.5, 0.3], [0.6, 1.0]]]
for cv in one:
    case("ShaderNodeRGBCurve", "Color", {"mapping": {"curves": [cv, lin, lin, lin]}}, Fac=1.0, Color="@g")
    case("ShaderNodeRGBCurve", "Color", {"mapping": {"extend": "HORIZONTAL", "curves": [cv, lin, lin, lin]}}, Fac=1.0, Color="@g")
case("ShaderNodeRGBCurve", "Color", {"mapping": {"curves": [one[0], one[2], lin, one[3]]}}, Fac=1.0, Color="@g")

# pictures: 13 x 9 pixels of 8 bits with alpha, and floats. Blender multiplies bytes by alpha when it loads
# them and rounds; Genga keeps them as they are. These numbers survive the rounding
rough = (rng.integers(0, 18, (9, 13, 4)) * 15).astype(np.uint8)
rough[:, :, 3] = rng.choice([255, 255, 255, 51, 85, 102, 153, 170, 0], (9, 13))


def save(name, px):
    path = os.path.join(out, name)
    f = oiio.ImageOutput.create(path)
    spec = oiio.ImageSpec(px.shape[1], px.shape[0], px.shape[2], "uint8" if px.dtype == np.uint8 else "float")
    spec.attribute("oiio:UnassociatedAlpha", 1)
    f.open(path, spec)
    f.write_image(px)
    f.close()


save("rough.png", rough)
save("light.exr", np.where(rng.uniform(0, 1, (8, 16, 3)) < 0.1, 40, 1).astype(np.float32) * rng.uniform(0, 1, (8, 16, 3)).astype(np.float32))
save("solid.png", rough[:, :, :3])
soft = rng.uniform(0, 3, (7, 6, 4)).astype(np.float32)
soft[:, :, 3] = np.clip(soft[:, :, 3] - 1, 0, 1)
save("soft.exr", soft)
SOLID, SOFT = {"file": "solid.png", "colorspace": "sRGB"}, {"file": "soft.exr", "colorspace": "Linear Rec.709"}
for ip in "Linear Closest".split():
    case("ShaderNodeTexImage", "Color,Alpha", {"image": SOLID, "interpolation": ip, "extension": "CLIP"}, Vector="@b")
    case("ShaderNodeTexImage", "Color,Alpha", {"image": SOFT, "interpolation": ip}, Vector="@b")
    case("ShaderNodeTexImage", "Color", {"image": {**SOFT, "colorspace": "Non-Color"}, "interpolation": ip}, Vector="@b")
    # without anybody asking for alpha
    case("ShaderNodeTexImage", "Color", {"image": SOFT, "interpolation": ip, "extension": "EXTEND"}, Vector="@b")
PIC, DATA, HDR = [{"file": f, "colorspace": c} for f, c in (("rough.png", "sRGB"), ("rough.png", "Non-Color"), ("light.exr", "Linear Rec.709"))]
for ip in "Linear Closest Cubic Smart".split():
    case("ShaderNodeTexImage", "Color,Alpha", {"image": PIC, "interpolation": ip}, Vector="@b")
    case("ShaderNodeTexImage", "Color", {"image": DATA, "interpolation": ip}, Vector="@b")
    case("ShaderNodeTexImage", "Color", {"image": HDR, "interpolation": ip}, Vector="@b")
    case("ShaderNodeTexEnvironment", "Color", {"image": HDR, "interpolation": ip}, Vector="@a")
for ext in "REPEAT EXTEND CLIP MIRROR".split():
    for ip in "Linear Closest Cubic".split():
        case("ShaderNodeTexImage", "Color,Alpha", {"image": PIC, "interpolation": ip, "extension": ext}, Vector="@b")
for ext in "REPEAT CLIP".split():
    case("ShaderNodeTexImage", "Color", {"image": PIC, "interpolation": "Linear", "extension": ext}, Vector="@a")
for pr in "SPHERE TUBE".split():
    case("ShaderNodeTexImage", "Color,Alpha", {"image": PIC, "projection": pr}, Vector="@b")
    case("ShaderNodeTexImage", "Color", {"image": PIC, "projection": pr, "extension": "CLIP"}, Vector="@a")
case("ShaderNodeTexEnvironment", "Color", {"image": HDR, "projection": "MIRROR_BALL"}, Vector="@a")

chan["t"] = np.concatenate([np.linspace(0, 14000, N - 4), [800, 1000, 6500, 12000]]).astype(np.float32)
chan["w"] = np.concatenate([np.linspace(370, 790, N - 4), [380, 450, 550, 650]]).astype(np.float32)

# ---------------------------------------------------------------- the scene
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
sc.cycles.device = "CPU"
sc.cycles.samples = 1
sc.cycles.use_denoising = False
sc.cycles.use_adaptive_sampling = False
sc.render.resolution_x = sc.render.resolution_y = SIDE
sc.render.resolution_percentage = 100
sc.cycles.pixel_filter_type = "BOX"
sc.cycles.filter_width = 0.01
verts, faces = [], []
for y in range(SIDE):
    for x in range(SIDE):
        i = len(verts)
        verts += [(x, y, 0), (x + 1, y, 0), (x + 1, y + 1, 0), (x, y + 1, 0)]
        faces.append((i, i + 1, i + 2, i + 3))
me = bpy.data.meshes.new("grid")
me.from_pydata(verts, [], faces)
# scalars travel as the X of a vector: Blender averages three equal numbers when it reads a float
# attribute, and that changes the last bit
for k, v in chan.items():
    at = me.attributes.new(k, "FLOAT_VECTOR", "FACE")
    at.data.foreach_set("vector", (v if v.ndim == 2 else np.stack([v, v, v], 1)).ravel())
ob = bpy.data.objects.new("grid", me)
sc.collection.objects.link(ob)
cam = bpy.data.cameras.new("cam")
cam.type, cam.ortho_scale = "ORTHO", SIDE
co = bpy.data.objects.new("cam", cam)
co.location = (SIDE / 2, SIDE / 2, 10)
sc.collection.objects.link(co)
sc.camera = co
vl = sc.view_layers[0]
im = sc.render.image_settings
if hasattr(im, "media_type"):
    im.media_type = "MULTI_LAYER_IMAGE"
im.file_format = "OPEN_EXR_MULTILAYER"
im.color_depth = "32"
im.exr_codec = "NONE" if "NONE" in [e.identifier for e in im.bl_rna.properties["exr_codec"].enum_items] else "ZIP"

SOCKETS = {"FLOAT": "Float", "RGBA": "Color", "VECTOR": "Vector"}


def ident(c, name, is_out):
    if c["type"] == "ShaderNodeMix":
        t = SOCKETS[c["props"]["data_type"]]
        return "Factor_Float" if name == "Factor" else f"{name}_{t}"
    return name


def set_ramp(r, v):
    r.color_mode = v.get("color_mode", "RGB")
    if r.color_mode != "RGB":
        r.hue_interpolation = v.get("hue_interpolation", "NEAR")
    r.interpolation = v["interpolation"]
    while len(r.elements) > 1:
        r.elements.remove(r.elements[0])
    r.elements[0].position = v["elements"][0]["position"]
    r.elements[0].color = v["elements"][0]["color"]
    for e in v["elements"][1:]:
        r.elements.new(e["position"]).color = e["color"]


def set_curves(m, v):
    m.extend = v.get("extend", "EXTRAPOLATED")
    for c, pts in zip(m.curves, v["curves"]):
        while len(c.points) < len(pts):
            c.points.new(0.5, 0.5)
        for p, q in zip(c.points, pts):
            p.location = q
            p.handle_type = "AUTO"
    m.update()


def picture(v):
    name = v["file"] + v["colorspace"]
    im = bpy.data.images.get(name)
    if im is None:
        im = bpy.data.images.load(os.path.abspath(os.path.join(out, v["file"])))
        im.name = name
        im.colorspace_settings.name = v["colorspace"]
    return im


def build(tree, c):
    n = tree.nodes.new(c["type"])
    for k, v in c["props"].items():
        if k == "image":
            v = picture(v)
        if k == "color_ramp":
            set_ramp(n.color_ramp, v)
        elif k == "mapping":
            set_curves(n.mapping, v)
        else:
            setattr(n, k, v)
    ins = {s.identifier: s for s in n.inputs}
    for k, v in c["inputs"].items():
        s = ins[ident(c, k, False)]
        if isinstance(v, str):
            a = tree.nodes.new("ShaderNodeAttribute")
            a.attribute_name = v[1:]
            if chan[v[1:]].ndim == 1:
                x = tree.nodes.new("ShaderNodeSeparateXYZ")
                tree.links.new(a.outputs["Vector"], x.inputs[0])
                a = x
            tree.links.new(a.outputs["Vector" if chan[v[1:]].ndim == 2 else "X"], s)
        else:
            s.default_value = v
    return next(s for s in n.outputs if s.identifier == ident(c, c["output"], True))


BATCH = 48
values = np.zeros((len(cases), N, 3), np.float32)
mat = bpy.data.materials.new("m")
mat.use_nodes = True
me.materials.append(mat)
for i in range(min(BATCH, len(cases))):
    a = vl.aovs.add()
    a.name = f"c{i}"
    a.type = "COLOR"
end = 0
while end < len(cases):
    start, end = end, min(end + BATCH, len(cases))
    # Color and Alpha of one picture belong into the same material
    if end < len(cases) and cases[end]["output"] == "Alpha":
        end -= 1
    t = mat.node_tree
    t.nodes.clear()
    em = t.nodes.new("ShaderNodeEmission")
    mo = t.nodes.new("ShaderNodeOutputMaterial")
    t.links.new(em.outputs[0], mo.inputs["Surface"])
    for i, c in enumerate(cases[start:end]):
        o = t.nodes.new("ShaderNodeOutputAOV")
        o.aov_name = f"c{i}"
        t.links.new(build(t, c), o.inputs["Color"])
    path = os.path.join(out, "batch.exr")
    sc.render.filepath = path
    bpy.ops.render.render(write_still=True)
    f = oiio.ImageInput.open(path)
    sub = 0
    got = 0
    while f.seek_subimage(sub, 0):
        spec = f.spec()
        px = np.asarray(f.read_image(sub, 0, 0, spec.nchannels, "float")).reshape(spec.height, spec.width, spec.nchannels)
        for ch, name in enumerate(spec.channelnames):
            full = name if "." in name and name.count(".") > 1 else f"{spec.getattribute('name')}.{name}"
            parts = full.split(".")
            aov = next((p for p in parts if p[:1] == "c" and p[1:].isdigit()), None)
            if aov and parts[-1] in "RGBXYZ":
                k = start + int(aov[1:])
                if k < end:
                    values[k, :, "RGB".find(parts[-1]) if parts[-1] in "RGB" else "XYZ".find(parts[-1])] = px[::-1, :, ch].ravel()
                    got += 1
        sub += 1
    f.close()
    os.remove(path)
    print(f"{end}/{len(cases)} cases, {got} channels")

json.dump({"points": {k: v.ravel().tolist() for k, v in chan.items()}, "cases": cases}, open(os.path.join(out, "cases.json"), "w"))
values.tofile(os.path.join(out, "values.f32"))
print("values", np.nanmin(values), np.nanmax(values), "nan", int(np.isnan(values).sum()))
