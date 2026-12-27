import bpy
import math
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()
bpy.ops.curve.primitive_bezier_curve_add(radius=1, location=(0, 0, 0))
c = bpy.context.object
c.data.bevel_depth = 0.05
c.data.resolution_u = 24
p = c.data.splines[0].bezier_points
p[0].co = (-2, 0, 0)
p[0].handle_right = (-1, 0, -1)
p[1].co = (2, 0, 0)
p[1].handle_left = (1, 0, -1)
bpy.ops.curve.primitive_nurbs_path_add(location=(0, 3, 0))
path = bpy.context.object
path.data.splines[0].points[2].co = (0, 1, 1, 1)
path.data.extrude = 0.1
bpy.ops.curve.primitive_nurbs_circle_add(radius=0.1, location=(0, 5, 0))
prof = bpy.context.object
path.data.bevel_mode = 'OBJECT'
path.data.bevel_object = prof
curve = bpy.data.curves.new("Wave", 'CURVE')
curve.dimensions = '2D'
curve.fill_mode = 'BOTH'
s = curve.splines.new('NURBS')
s.points.add(9)
for i, q in enumerate(s.points):
    a = 2 * math.pi * i / 10
    q.co = (math.cos(a) * (1 + 0.3 * (i % 2)), math.sin(a) * (1 + 0.3 * (i % 2)), 0, 1)
    q.radius = 1.0
s.use_cyclic_u = True
s.order_u = 3
o = bpy.data.objects.new("Wave", curve)
bpy.context.scene.collection.objects.link(o)
o.location.y = -3
