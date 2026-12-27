import bpy
s = bpy.context.scene
for i, n in enumerate(("intro", "verse", "chorus")):
    s.timeline_markers.new(n, frame=1 + i * 40)
s.timeline_markers["verse"].frame = 50
m = s.timeline_markers.get("intro")
s.timeline_markers.remove(m)
if not s.sequence_editor:
    s.sequence_editor_create()
se = s.sequence_editor
strips = se.strips if hasattr(se, "strips") else se.sequences
t = strips.new_effect(name="Title", type='TEXT', channel=2, frame_start=1, **({"length": 60} if bpy.app.version >= (5, 0, 0) else {"frame_end": 61}))
t.text = "Hello"
t.font_size = 80
t.location = (0.5, 0.2)
c = strips.new_effect(name="Back", type='COLOR', channel=1, frame_start=1, **({"length": 100} if bpy.app.version >= (5, 0, 0) else {"frame_end": 101}))
c.color = (0.1, 0.1, 0.3)
print(len(strips), t.frame_final_start, t.frame_final_duration)
