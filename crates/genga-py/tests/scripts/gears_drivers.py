# differs: \.world\[ constraints, drivers and NLA strips are evaluated by genga-eval
import bpy
import bmesh
import math

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

def gear(name, teeth, radius, width=0.3, tooth=0.2):
    bm = bmesh.new()
    n = teeth * 4
    ring = []
    for i in range(n):
        a = 2 * math.pi * i / n
        r = radius + (tooth if i % 4 in (1, 2) else 0)
        ring.append(bm.verts.new((r * math.cos(a), r * math.sin(a), 0)))
    face = bm.faces.new(ring)
    ret = bmesh.ops.extrude_face_region(bm, geom=[face])
    verts = [e for e in ret["geom"] if isinstance(e, bmesh.types.BMVert)]
    bmesh.ops.translate(bm, vec=(0, 0, width), verts=verts)
    bmesh.ops.recalc_face_normals(bm, faces=bm.faces)
    me = bpy.data.meshes.new(name)
    bm.to_mesh(me)
    bm.free()
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    return ob

g1 = gear("Gear1", 12, 1.0)
g2 = gear("Gear2", 24, 2.1)
g2.location.x = 3.3

g1.rotation_euler = (0, 0, 0)
g1.keyframe_insert("rotation_euler", index=2, frame=1)
g1.rotation_euler.z = math.radians(360)
g1.keyframe_insert("rotation_euler", index=2, frame=101)
act = g1.animation_data.action
fcs = act.fcurves if hasattr(act, "fcurves") else act.layers[0].strips[0].channelbags[0].fcurves
for fc in fcs:
    fc.extrapolation = 'LINEAR'
    for kp in fc.keyframe_points:
        kp.interpolation = 'LINEAR'

fcu = g2.driver_add("rotation_euler", 2)
drv = fcu.driver
drv.type = 'SCRIPTED'
var = drv.variables.new()
var.name = "rot"
var.type = 'TRANSFORMS'
var.targets[0].id = g1
var.targets[0].transform_type = 'ROT_Z'
drv.expression = "-rot * 0.5"
bpy.context.scene.frame_set(26)
bpy.context.view_layer.update()
print(round(g2.evaluated_get(bpy.context.evaluated_depsgraph_get()).matrix_world.to_euler().z, 4))
