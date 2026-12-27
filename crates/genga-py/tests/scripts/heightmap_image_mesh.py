import bpy
import math
w = h = 24
img = bpy.data.images.new("height", width=w, height=h, alpha=False, float_buffer=True)
px = [0.0] * (w * h * 4)
for y in range(h):
    for x in range(w):
        v = 0.5 + 0.5 * math.sin(x / 4) * math.cos(y / 5)
        i = (y * w + x) * 4
        px[i:i + 4] = [v, v, v, 1.0]
img.pixels = px
img.update()
data = list(img.pixels)
verts = [(x / w * 4 - 2, y / h * 4 - 2, data[(y * w + x) * 4]) for y in range(h) for x in range(w)]
faces = [(y * w + x, y * w + x + 1, (y + 1) * w + x + 1, (y + 1) * w + x) for y in range(h - 1) for x in range(w - 1)]
me = bpy.data.meshes.new("Terrain")
me.from_pydata(verts, [], faces)
uv = me.uv_layers.new(name="UVMap")
for l in me.loops:
    c = me.vertices[l.vertex_index].co
    uv.data[l.index].uv = ((c.x + 2) / 4, (c.y + 2) / 4)
col = me.color_attributes.new(name="Height", type='FLOAT_COLOR', domain='POINT')
for v in me.vertices:
    z = v.co.z
    col.data[v.index].color = (z, 1 - z, 0.2, 1)
me.update()
ob = bpy.data.objects.new("Terrain", me)
bpy.context.collection.objects.link(ob)
print(me.validate(), len(me.loops), [round(c, 3) for c in col.data[5].color], img.size[0], img.channels)
