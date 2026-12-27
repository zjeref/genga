import bpy
import numpy as np

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
n = 40
x = np.linspace(-3, 3, n)
y = np.linspace(-3, 3, n)
X, Y = np.meshgrid(x, y)
Z = np.sin(X) * np.cos(Y) * 0.5
verts = np.stack([X.ravel(), Y.ravel(), Z.ravel()], axis=1)
faces = []
for i in range(n - 1):
    for j in range(n - 1):
        a = i * n + j
        faces.append((a, a + 1, a + n + 1, a + n))
me = bpy.data.meshes.new("Surface")
me.from_pydata(verts.tolist(), [], faces)
me.update()
ob = bpy.data.objects.new("Surface", me)
bpy.context.collection.objects.link(ob)
co = np.empty(len(me.vertices) * 3, dtype=np.float32)
me.vertices.foreach_get("co", co)
co = co.reshape((-1, 3))
co[:, 2] += 0.25 * np.exp(-(co[:, 0] ** 2 + co[:, 1] ** 2))
me.vertices.foreach_set("co", co.ravel())
me.update()
print(co.shape, round(float(co[:, 2].max()), 3))
