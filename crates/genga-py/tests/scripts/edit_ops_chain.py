import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete(use_global=False)
bpy.ops.mesh.primitive_plane_add(size=2, enter_editmode=True, location=(0, 0, 0))
bpy.ops.mesh.subdivide(number_cuts=2, smoothness=0)
bpy.ops.mesh.select_all(action='DESELECT')
bpy.ops.object.mode_set(mode='OBJECT')
o = bpy.context.object
for p in o.data.polygons:
    if p.center.x < -0.5 and abs(p.center.y) < 0.1:
        p.select = True
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_mode(type='FACE')
bpy.ops.mesh.extrude_region_move(MESH_OT_extrude_region={"use_normal_flip": False}, TRANSFORM_OT_translate={"value": (0, 0, 0.5), "orient_type": 'NORMAL'})
bpy.ops.transform.resize(value=(0.5, 0.5, 0.5))
bpy.ops.transform.rotate(value=0.5, orient_axis='Z')
bpy.ops.mesh.inset(thickness=0.05, depth=0)
bpy.ops.mesh.extrude_faces_move(TRANSFORM_OT_shrink_fatten={"value": 0.3})
bpy.ops.mesh.select_more()
bpy.ops.mesh.faces_shade_smooth()
bpy.ops.mesh.select_all(action='INVERT')
bpy.ops.mesh.quads_convert_to_tris(quad_method='BEAUTY', ngon_method='BEAUTY')
bpy.ops.mesh.select_all(action='SELECT')
bpy.ops.mesh.normals_make_consistent(inside=False)
bpy.ops.object.mode_set(mode='OBJECT')
me = o.data
print(len(me.vertices), len(me.edges), len(me.polygons))
