"""Record Blender's Sky Texture: refblender sky.py <out folder> [settings.json]

sky.json lists the settings; sky.f32 holds, per setting, a 128 x 64 latitude-longitude picture (RGB, row 0
= straight up, no sun disc) followed by the disc: 3 floats radiance in its middle, 3 floats average
radiance over the disc.
"""
import bpy, json, math, os, sys
import numpy as np
import OpenImageIO as oiio

args = sys.argv[sys.argv.index("--") + 1:]
out = args[0]
os.makedirs(out, exist_ok=True)
W, H = 128, 64
base = {"sky_type": "MULTIPLE_SCATTERING", "sun_elevation": math.radians(30), "altitude": 0.0, "air_density": 1.0, "aerosol_density": 1.0, "ozone_density": 1.0, "sun_size": 0.009512, "sun_intensity": 1.0}
cases = []
for t in ("MULTIPLE_SCATTERING", "SINGLE_SCATTERING"):
    for e in (90, 60, 30, 15, 8, 4, 2, 1, 0, -2, -4, -6, -10, -20):
        cases.append({**base, "sky_type": t, "sun_elevation": math.radians(e)})
    for k, vs in (("altitude", (1000.0, 5000.0, 20000.0)), ("air_density", (0.0, 0.3, 3.0, 8.0)), ("aerosol_density", (0.0, 0.3, 3.0, 8.0)), ("ozone_density", (0.0, 3.0, 8.0))):
        for v in vs:
            for e in (30, 3):
                cases.append({**base, "sky_type": t, k: v, "sun_elevation": math.radians(e)})
if len(args) > 1:
    cases = [{**base, **c} for c in json.load(open(args[1]))]
bpy.ops.wm.read_factory_settings(use_empty=True)
sc = bpy.context.scene
sc.render.engine = "CYCLES"
sc.cycles.device = "CPU"
sc.cycles.use_denoising = False
sc.cycles.use_adaptive_sampling = False
sc.cycles.pixel_filter_type = "BOX"
sc.cycles.filter_width = 0.01
sc.render.resolution_percentage = 100
im = sc.render.image_settings
im.file_format = "OPEN_EXR"
im.color_depth = "32"
w = bpy.data.worlds.new("w")
sc.world = w
w.use_nodes = True
t = w.node_tree
t.nodes.clear()
sky = t.nodes.new("ShaderNodeTexSky")
bg = t.nodes.new("ShaderNodeBackground")
wo = t.nodes.new("ShaderNodeOutputWorld")
t.links.new(sky.outputs[0], bg.inputs[0])
t.links.new(bg.outputs[0], wo.inputs[0])
cam = bpy.data.cameras.new("c")
co = bpy.data.objects.new("c", cam)
sc.collection.objects.link(co)
sc.camera = co


def shot(w, h, samples=1):
    sc.render.resolution_x, sc.render.resolution_y = w, h
    sc.cycles.samples = samples
    p = os.path.join(out, "sky.exr")
    sc.render.filepath = p
    bpy.ops.render.render(write_still=True)
    f = oiio.ImageInput.open(p)
    s = f.spec()
    px = np.asarray(f.read_image(0, 0, 0, s.nchannels, "float")).reshape(s.height, s.width, s.nchannels)[..., :3]
    f.close()
    return px.astype(np.float32)


data = []
for c in cases:
    for k, v in c.items():
        setattr(sky, k, v)
    sky.sun_disc = False
    cam.type = "PANO"
    cam.panorama_type = "EQUIRECTANGULAR"
    # so that the picture is laid out like an environment image: its middle looks along +X
    co.rotation_euler = (math.radians(90), 0, math.radians(-90))
    data.append(shot(W, H).ravel())
    sky.sun_disc = True
    sky.sun_rotation = 0
    cam.type = "PERSP"
    size = sky.sun_size
    cam.angle = size
    e = c["sun_elevation"]
    # sun_rotation 0 = towards +Y
    co.rotation_euler = (math.radians(90) + e, 0, 0)
    px = shot(65, 65)
    yy, xx = np.mgrid[0:65, 0:65]
    r = np.hypot(xx - 32, yy - 32) / 32.5
    data.append(px[32, 32])
    data.append(px[r < 1].mean(0))
np.concatenate(data).astype(np.float32).tofile(os.path.join(out, "sky.f32"))
json.dump(cases, open(os.path.join(out, "sky.json"), "w"))
print(len(cases), "skies")
