# differs: \.objects\.Wagon\d\.world constraints are solved by genga-eval
import bpy
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.curve.primitive_bezier_circle_add(radius=5)
track = bpy.context.object
track.name = "Track"
track.data.use_path = True
track.data.path_duration = 200
track.data.bevel_depth = 0.05
for i in range(4):
    bpy.ops.mesh.primitive_cube_add(size=1, scale=(0.5, 1, 0.4))
    w = bpy.context.object
    w.name = f"Wagon{i}"
    c = w.constraints.new(type='FOLLOW_PATH')
    c.target = track
    c.use_curve_follow = True
    c.forward_axis = 'FORWARD_Y'
    c.use_fixed_location = True
    c.offset_factor = i * 0.05
    c.keyframe_insert("offset_factor", frame=1)
    c.offset_factor += 1
    c.keyframe_insert("offset_factor", frame=200)
for fc in bpy.data.objects["Wagon0"].animation_data.action.layers[0].strips[0].channelbags[0].fcurves:
    fc.extrapolation = 'LINEAR'
