# differs: \.world\[ constraints, drivers and NLA strips are evaluated by genga-eval
import bpy
obj = bpy.data.objects["Cube"]
obj.location = (0, 0, 0)
obj.keyframe_insert("location", frame=1)
obj.location = (3, 0, 0)
obj.keyframe_insert("location", frame=25)
walk = obj.animation_data.action
walk.name = "Walk"
track = obj.animation_data.nla_tracks.new()
track.name = "Base"
strip = track.strips.new("Walk", 1, walk)
strip.repeat = 2
obj.animation_data.action = None

obj.keyframe_insert("scale", frame=1)
obj.scale = (1, 1, 2)
obj.keyframe_insert("scale", frame=10)
grow = obj.animation_data.action
grow.name = "Grow"
t2 = obj.animation_data.nla_tracks.new(prev=track)
s2 = t2.strips.new(name="Grow", start=30, action=grow)
s2.blend_type = 'REPLACE'
s2.extrapolation = 'HOLD'
obj.animation_data.action = None
print([t.name for t in obj.animation_data.nla_tracks], strip.frame_end, s2.frame_end)
