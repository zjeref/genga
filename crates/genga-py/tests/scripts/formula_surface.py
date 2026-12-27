import bpy
import math

for o in bpy.data.objects:
    o.select_set(True)
bpy.ops.object.delete()

# Moebius strip and a torus knot from formulas
def surface(name, fn, nu, nv, wrap_u=False, wrap_v=False):
    verts = []
    for i in range(nu):
        for j in range(nv):
            u = i / (nu if wrap_u else nu - 1)
            v = j / (nv if wrap_v else nv - 1)
            verts.append(fn(u, v))
    faces = []
    for i in range(nu if wrap_u else nu - 1):
        for j in range(nv if wrap_v else nv - 1):
            a = i * nv + j
            b = i * nv + (j + 1) % nv
            c = ((i + 1) % nu) * nv + (j + 1) % nv
            d = ((i + 1) % nu) * nv + j
            faces.append((a, b, c, d))
    me = bpy.data.meshes.new(name)
    me.from_pydata(verts, [], faces)
    me.validate()
    me.update()
    ob = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(ob)
    return ob

def moebius(u, v):
    a = u * 2 * math.pi
    w = (v - 0.5) * 0.8
    r = 2 + w * math.cos(a / 2)
    return (r * math.cos(a), r * math.sin(a), w * math.sin(a / 2))

def klein(u, v):
    a, b = u * 2 * math.pi, v * 2 * math.pi
    r = 1.5 + 0.5 * math.cos(b)
    return (r * math.cos(a), r * math.sin(a), 0.5 * math.sin(b) + 3)

m = surface("Moebius", moebius, 60, 6)
t = surface("Ring", klein, 32, 16, True, True)
for p in t.data.polygons:
    p.use_smooth = True
t.location = (0, 0, -1)
t.rotation_euler.x = 0.4
vals = [0.0] * (len(m.data.vertices) * 3)
m.data.vertices.foreach_get("co", vals)
vals = [v * 1.1 for v in vals]
m.data.vertices.foreach_set("co", vals)
m.data.update()
