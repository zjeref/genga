import bpy, math
cube = bpy.context.object
cube.keyframe_insert(data_path='location', index=0, frame=1)
cube.location.x = 2
cube.keyframe_insert(data_path='location', index=0, frame=20)
act = cube.animation_data.action
fcs = act.fcurves if hasattr(act, "fcurves") else act.layers[0].strips[0].channelbags[0].fcurves
fc = fcs.find('location', index=0)
cyc = fc.modifiers.new(type='CYCLES')
cyc.mode_before = 'REPEAT'
cyc.mode_after = 'MIRROR'
z = fcs.new('location', index=2)
z.keyframe_points.add(3)
for kp, (f, v) in zip(z.keyframe_points, ((1, 0), (10, 2), (20, 0))):
    kp.co = (f, v)
    kp.interpolation = 'BEZIER'
z.update()
noise = z.modifiers.new('NOISE')
noise.scale = 5
noise.strength = 0.0
r = fcs.new('rotation_euler', index=2)
for f in range(0, 41, 10):
    k = r.keyframe_points.insert(f, math.radians(9 * f))
    k.interpolation = 'LINEAR'
r.extrapolation = 'LINEAR'
print([(c.data_path, c.array_index, len(c.keyframe_points)) for c in fcs], round(fc.evaluate(30), 3))
print([round(x, 2) for x in fc.range()], act.frame_range[:])
