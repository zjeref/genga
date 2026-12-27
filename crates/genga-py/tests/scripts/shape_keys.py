import bpy
import math

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=8)
head = bpy.context.object
head.name = "Head"

basis = head.shape_key_add(name="Basis")
smile = head.shape_key_add(name="Smile")
for i, v in enumerate(head.data.vertices):
    if v.co.y < -0.5 and v.co.z < 0:
        smile.data[i].co.z += 0.2 * abs(v.co.x)
blink = head.shape_key_add(name="Blink", from_mix=False)
for p in blink.data:
    p.co.z *= 0.5
blink.slider_min = 0
blink.slider_max = 1
kb = head.data.shape_keys.key_blocks
kb["Smile"].value = 0.0
kb["Smile"].keyframe_insert("value", frame=1)
kb["Smile"].value = 1.0
kb["Smile"].keyframe_insert("value", frame=20)
for f in (30, 33, 36):
    kb["Blink"].value = 1.0 if f == 33 else 0.0
    kb["Blink"].keyframe_insert(data_path="value", frame=f)
bpy.context.scene.frame_set(10)
print(len(kb), round(kb["Smile"].value, 3))
