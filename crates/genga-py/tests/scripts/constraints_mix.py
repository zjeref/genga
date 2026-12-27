# differs: \.world\[ constraints, drivers and NLA strips are evaluated by genga-eval
import bpy
import math
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.object.empty_add(type='SPHERE', location=(0, 0, 3))
target = bpy.context.object
target.name = "Target"
def cube(x):
    bpy.ops.mesh.primitive_cube_add(size=0.5, location=(x, 0, 0))
    return bpy.context.object
a = cube(0)
c = a.constraints.new(type='COPY_LOCATION')
c.target = target
c.use_z = False
b = cube(2)
c = b.constraints.new(type='DAMPED_TRACK')
c.target = target
c.track_axis = 'TRACK_Z'
c.influence = 0.5
d = cube(4)
c = d.constraints.new('LIMIT_LOCATION')
c.use_min_z = True
c.min_z = 1.0
c.owner_space = 'WORLD'
e = cube(6)
bpy.context.view_layer.objects.active = e
bpy.ops.object.constraint_add(type='COPY_ROTATION')
bpy.context.object.constraints["Copy Rotation"].target = target
f = cube(8)
c = f.constraints.new('CHILD_OF')
c.target = target
c.inverse_matrix = target.matrix_world.inverted()
g = cube(10)
c = g.constraints.new('LIMIT_DISTANCE')
c.target = target
c.distance = 4
c.limit_mode = 'LIMITDIST_ONSURFACE'
target.rotation_euler.z = math.radians(40)
print([k.type for o in bpy.data.objects for k in o.constraints])
