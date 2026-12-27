# differs: \.materials\.(Wall|Roof)\.nodes\..*Base\sColor Genga takes the viewport colour over when nothing else gives one
import bpy
import bmesh
bpy.ops.object.mode_set(mode='OBJECT')
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_cube_add()
obj = bpy.context.object
for n, c in (("Wall", (0.8, 0.8, 0.7, 1)), ("Roof", (0.5, 0.1, 0.1, 1))):
    m = bpy.data.materials.new(n)
    m.diffuse_color = c
    obj.data.materials.append(m)
bpy.ops.object.mode_set(mode='EDIT')
bm = bmesh.from_edit_mesh(obj.data)
bm.faces.ensure_lookup_table()
top = max(bm.faces, key=lambda f: f.calc_center_median().z)
bpy.ops.mesh.select_all(action='DESELECT')
top.select = True
bmesh.update_edit_mesh(obj.data)
bpy.ops.mesh.extrude_region_move(TRANSFORM_OT_translate={"value": (0, 0, 0.8)})
bpy.ops.transform.resize(value=(0.1, 1.2, 1))
obj.active_material_index = 1
bpy.ops.object.material_slot_assign()
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.normals_make_consistent(inside=False)
bpy.ops.object.mode_set(mode='OBJECT')
print([p.material_index for p in obj.data.polygons].count(1), len(obj.data.vertices))
