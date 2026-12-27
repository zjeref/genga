import bpy
import math

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

def create_spring(turns=6, radius=1.0, height=3.0, wire=0.08, steps=24):
    curve = bpy.data.curves.new('Spring', type='CURVE')
    curve.dimensions = '3D'
    curve.resolution_u = 2
    curve.bevel_depth = wire
    curve.bevel_resolution = 4
    spline = curve.splines.new('POLY')
    n = turns * steps
    spline.points.add(n)
    for i in range(n + 1):
        t = i / steps * 2 * math.pi
        spline.points[i].co = (radius * math.cos(t), radius * math.sin(t), height * i / n, 1)
    obj = bpy.data.objects.new('Spring', curve)
    bpy.context.collection.objects.link(obj)
    return obj

spring = create_spring()
metal = bpy.data.materials.new('Metal')
metal.use_nodes = True
b = metal.node_tree.nodes['Principled BSDF']
b.inputs['Metallic'].default_value = 1.0
b.inputs['Roughness'].default_value = 0.2
spring.data.materials.append(metal)

bezier = bpy.data.curves.new('Hook', 'CURVE')
bezier.dimensions = '3D'
s = bezier.splines.new('BEZIER')
s.bezier_points.add(2)
pts = [(0, 0, 3), (0.5, 0, 3.5), (0, 0, 4)]
for bp, p in zip(s.bezier_points, pts):
    bp.co = p
    bp.handle_left_type = 'AUTO'
    bp.handle_right_type = 'AUTO'
s.use_cyclic_u = False
hook = bpy.data.objects.new('Hook', bezier)
bpy.context.scene.collection.objects.link(hook)
# animate
spring.scale = (1, 1, 1)
spring.keyframe_insert(data_path="scale", frame=1)
spring.scale.z = 0.5
spring.keyframe_insert(data_path="scale", frame=20)
spring.scale = (1, 1, 1)
spring.keyframe_insert(data_path="scale", frame=40)
bpy.context.scene.frame_end = 40
