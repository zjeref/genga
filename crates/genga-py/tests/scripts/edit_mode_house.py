import bpy
import bmesh

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

bpy.ops.mesh.primitive_cube_add(size=2, location=(0, 0, 1))
house = bpy.context.object
house.name = "House"
bpy.ops.object.mode_set(mode='EDIT')
bm = bmesh.from_edit_mesh(house.data)
bm.faces.ensure_lookup_table()
for f in bm.faces:
    f.select = f.normal.z > 0.9
bmesh.update_edit_mesh(house.data)
bpy.ops.mesh.inset(thickness=0.0, depth=0)
bpy.ops.mesh.extrude_region_move(TRANSFORM_OT_translate={"value": (0, 0, 1.0)})
bpy.ops.transform.resize(value=(0.05, 1.0, 1.0))
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.remove_doubles(threshold=0.0001)
bpy.ops.mesh.normals_make_consistent(inside=False)

# door
bpy.ops.mesh.select_mode(type='FACE')
bpy.ops.mesh.select_all(action='DESELECT')
bm = bmesh.from_edit_mesh(house.data)
bm.faces.ensure_lookup_table()
front = min((f for f in bm.faces), key=lambda f: f.calc_center_median().y)
front.select = True
bmesh.update_edit_mesh(house.data)
bpy.ops.mesh.inset(thickness=0.4, depth=0)
bpy.ops.mesh.extrude_region_move(TRANSFORM_OT_translate={"value": (0, 0.2, 0)})
bpy.ops.object.mode_set(mode='OBJECT')
print(len(house.data.polygons))
