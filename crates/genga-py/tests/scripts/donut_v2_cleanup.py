"""Create a donut with proper structure."""
import bpy
import math
from mathutils import Vector, noise

def cleanup():
    if bpy.context.active_object and bpy.context.active_object.mode != 'OBJECT':
        bpy.ops.object.mode_set(mode='OBJECT')
    bpy.ops.object.select_all(action='SELECT')
    bpy.ops.object.delete(use_global=False)
    for collection in (bpy.data.meshes, bpy.data.materials, bpy.data.cameras, bpy.data.lights):
        for item in list(collection):
            collection.remove(item)

def principled(name, **inputs):
    mat = bpy.data.materials.new(name)
    mat.use_nodes = True
    node = next(n for n in mat.node_tree.nodes if n.type == 'BSDF_PRINCIPLED')
    for k, v in inputs.items():
        node.inputs[k.replace('_', ' ')].default_value = v
    return mat

cleanup()
bpy.ops.mesh.primitive_torus_add(align='WORLD', location=(0, 0, 0), rotation=(0, 0, 0), major_segments=32, minor_segments=16, major_radius=0.05, minor_radius=0.025)
donut = bpy.context.object
donut.name = "Donut"
donut.data.materials.append(principled("Dough", Base_Color=(0.7, 0.4, 0.15, 1), Roughness=0.7))
me = donut.data
icing_me = me.copy()
icing_me.name = "Icing"
icing = bpy.data.objects.new("Icing", icing_me)
bpy.context.collection.objects.link(icing)
import bmesh
bm = bmesh.new()
bm.from_mesh(icing_me)
bmesh.ops.delete(bm, geom=[f for f in bm.faces if f.calc_center_median().z < 0.002], context='FACES')
for v in bm.verts:
    v.co += v.normal * 0.002
bm.to_mesh(icing_me)
bm.free()
icing_me.materials.clear()
icing_me.materials.append(principled("Icing", Base_Color=(1, 0.5, 0.7, 1), Coat_Weight=0.4))
icing.parent = donut
s = icing.modifiers.new("Solidify", 'SOLIDIFY')
s.thickness = 0.003
for o in (donut, icing):
    o.data.shade_smooth() if hasattr(o.data, "shade_smooth") else None
    m = o.modifiers.new("Subdivision", 'SUBSURF')
    m.levels = m.render_levels = 2
bpy.context.view_layer.objects.active = donut
donut.select_set(True)
print(len(icing_me.vertices), len(icing_me.polygons), [m.name for m in bpy.data.materials])
