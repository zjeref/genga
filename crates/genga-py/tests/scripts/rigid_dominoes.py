import bpy
import math
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.mesh.primitive_plane_add(size=20)
floor = bpy.context.object
bpy.ops.rigidbody.object_add()
floor.rigid_body.type = 'PASSIVE'
floor.rigid_body.friction = 0.8
for i in range(10):
    bpy.ops.mesh.primitive_cube_add(size=1, location=(i * 0.6, 0, 0.75))
    d = bpy.context.object
    d.name = f"Domino_{i}"
    d.scale = (0.1, 0.5, 1.5)
    bpy.ops.object.transform_apply(scale=True)
    bpy.ops.rigidbody.object_add(type='ACTIVE')
    d.rigid_body.mass = 0.5
    d.rigid_body.collision_shape = 'BOX'
    d.rigid_body.restitution = 0.1
bpy.ops.mesh.primitive_uv_sphere_add(radius=0.3, location=(-1.5, 0, 1.6))
ball = bpy.context.object
bpy.ops.rigidbody.object_add()
ball.rigid_body.mass = 3
ball.rigid_body.collision_shape = 'SPHERE'
ball.rigid_body.kinematic = True
ball.keyframe_insert('location', frame=1)
ball.location.x = -0.4
ball.keyframe_insert('location', frame=12)
ball.keyframe_insert('rigid_body.kinematic', frame=12)
ball.rigid_body.kinematic = False
ball.keyframe_insert('rigid_body.kinematic', frame=13)
bpy.context.scene.rigidbody_world.point_cache.frame_end = 150
bpy.context.scene.frame_end = 150
bpy.context.scene.frame_set(1)
