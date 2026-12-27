# Python

`genga_python` runs a script on the open document as one undo step. If it fails nothing has changed and you get the traceback. Variables stay for the next call. `print()` comes back, and so does the value of the last line.

## When
Loops with changing sizes, random scatter, shapes from formulas, existing Blender scripts. For a handful of objects `genga_run` is shorter.

## genga: operators, degrees
```python
import random
random.seed(4)
for i in range(12):
    h = random.uniform(2, 7)
    genga.ops.object.add(type="cube", name=f"House {i}", size=[1.6, 1.6, h], location=[i % 4 * 2.2, i // 4 * 2.2, h / 2], color="#b9a58c")
print(len(genga.ops.scene.info()["objects"]))
```
Every operator is there with the same names and parameters as in `genga_run`; errors are Python exceptions.

## bpy: like Blender, radians
```python
import bpy, math
verts = [(math.cos(a / 10) * (1 + a / 60), math.sin(a / 10) * (1 + a / 60), a / 50) for a in range(200)]
mesh = bpy.data.meshes.new("Spiral")
mesh.from_pydata(verts, [(i, i + 1) for i in range(199)], [])
ob = bpy.data.objects.new("Spiral", mesh)
bpy.context.collection.objects.link(ob)
ob.rotation_euler.z = math.radians(30)
```

## Files
`{"file": "build.py", "args": ["--floors", "5"]}` runs a file; `args` are `sys.argv[1:]`. The same from a terminal: `genga run build.py --floors 5`.
