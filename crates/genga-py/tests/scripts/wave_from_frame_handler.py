import bpy
import math
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete(use_global=False)
bpy.ops.mesh.primitive_grid_add(x_subdivisions=12, y_subdivisions=12, size=4)
g = bpy.context.object
g.shape_key_add(name="Basis")
for k in range(4):
    key = g.shape_key_add(name=f"Wave{k}", from_mix=False)
    for i, v in enumerate(g.data.vertices):
        key.data[i].co.z = 0.3 * math.sin(v.co.x * 2 + k * math.pi / 2)
    key.value = 0
    for f in range(1, 42, 10):
        key.value = 1.0 if (f // 10) % 4 == k else 0.0
        key.keyframe_insert("value", frame=f)
for fc in g.data.shape_keys.animation_data.action.layers[0].strips[0].channelbags[0].fcurves:
    for kp in fc.keyframe_points:
        kp.interpolation = 'LINEAR'
    m = fc.modifiers.new('CYCLES')
bpy.context.scene.frame_set(16)
print([round(k.value, 3) for k in g.data.shape_keys.key_blocks])
