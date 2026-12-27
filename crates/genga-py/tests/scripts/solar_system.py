import bpy
import math

bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete()

planets = [("Mercury", 0.1, 1.5, 88, (0.5, 0.5, 0.5)), ("Venus", 0.18, 2.2, 225, (0.9, 0.7, 0.3)), ("Earth", 0.2, 3.0, 365, (0.1, 0.3, 0.9)), ("Mars", 0.15, 4.0, 687, (0.8, 0.2, 0.1))]
sun_mat = bpy.data.materials.new("SunMat")
sun_mat.use_nodes = True
nodes = sun_mat.node_tree.nodes
nodes.clear()
emission = nodes.new(type='ShaderNodeEmission')
emission.inputs['Color'].default_value = (1, 0.8, 0.2, 1)
emission.inputs['Strength'].default_value = 5.0
output = nodes.new(type='ShaderNodeOutputMaterial')
sun_mat.node_tree.links.new(emission.outputs['Emission'], output.inputs['Surface'])
bpy.ops.mesh.primitive_uv_sphere_add(segments=32, ring_count=16, radius=1)
sun = bpy.context.object
sun.name = "Sun"
sun.data.materials.append(sun_mat)

for name, r, dist, period, color in planets:
    bpy.ops.object.empty_add(type='PLAIN_AXES', location=(0, 0, 0))
    pivot = bpy.context.object
    pivot.name = name + "_Pivot"
    bpy.ops.mesh.primitive_uv_sphere_add(segments=16, ring_count=8, radius=r, location=(dist, 0, 0))
    p = bpy.context.object
    p.name = name
    p.parent = pivot
    m = bpy.data.materials.new(name + "Mat")
    m.use_nodes = True
    m.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = color + (1,)
    p.data.materials.append(m)
    pivot.rotation_euler[2] = 0
    pivot.keyframe_insert(data_path="rotation_euler", index=2, frame=1)
    pivot.rotation_euler[2] = 2 * math.pi * 365 / period
    pivot.keyframe_insert(data_path="rotation_euler", index=2, frame=250)
    act = pivot.animation_data.action
    for fcurve in (act.fcurves if hasattr(act, 'fcurves') else act.layers[0].strips[0].channelbags[0].fcurves):
        for kp in fcurve.keyframe_points:
            kp.interpolation = 'LINEAR'
    bpy.ops.curve.primitive_bezier_circle_add(radius=dist)
    orbit = bpy.context.object
    orbit.name = name + "_Orbit"
    orbit.data.bevel_depth = 0.005
bpy.context.scene.frame_set(100)
