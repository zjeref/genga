import bpy

scene = bpy.context.scene
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

scene.frame_start = 1
scene.frame_end = 120
scene.render.fps = 24

bpy.ops.mesh.primitive_uv_sphere_add(radius=0.5, location=(0, 0, 5))
ball = bpy.context.object
ball.name = "Ball"
bpy.ops.object.shade_smooth()

heights = [5, 0.5, 3.5, 0.5, 2.2, 0.5, 1.2, 0.5]
frames = [1, 16, 30, 44, 56, 68, 78, 88]
for f, h in zip(frames, heights):
    ball.location.z = h
    ball.keyframe_insert(data_path="location", index=2, frame=f)

# squash and stretch
for f in frames[1::2]:
    ball.scale = (1, 1, 1)
    ball.keyframe_insert("scale", frame=f - 2)
    ball.scale = (1.25, 1.25, 0.7)
    ball.keyframe_insert("scale", frame=f)
    ball.scale = (1, 1, 1)
    ball.keyframe_insert("scale", frame=f + 2)

action = ball.animation_data.action
for fc in action.fcurves if hasattr(action, "fcurves") else action.layers[0].strips[0].channelbags[0].fcurves:
    if fc.data_path == "location":
        for i, kp in enumerate(fc.keyframe_points):
            kp.interpolation = 'BEZIER'
            if i % 2 == 0:
                kp.handle_left_type = kp.handle_right_type = 'AUTO_CLAMPED'
            else:
                kp.handle_left_type = kp.handle_right_type = 'VECTOR'
        fc.update()

bpy.ops.mesh.primitive_plane_add(size=20, location=(0, 0, 0))
scene.frame_set(30)
print("Ball height at 30:", round(ball.matrix_world.translation.z, 3))
