import bpy
a = bpy.context.object
a.location = (0, 0, 0)
a.keyframe_insert("location", frame=1)
a.location = (0, 0, 3)
a.keyframe_insert("location", frame=12)
a.location = (0, 0, 0)
a.keyframe_insert("location", frame=24)
act = a.animation_data.action
act.name = "Hop"
act.use_fake_user = True
print([round(x, 2) for x in act.frame_range], act.users >= 1)
for i in range(3):
    b = a.copy()
    b.data = a.data
    b.name = f"Hopper{i}"
    b.animation_data_clear()
    bpy.context.collection.objects.link(b)
    b.location.x = 3 * (i + 1)
    ad = b.animation_data_create()
    ad.action = act
    if hasattr(ad, "action_suitable_slots") and ad.action_suitable_slots:
        ad.action_slot = ad.action_suitable_slots[0]
c = bpy.data.actions.new("Spin")
if hasattr(c, "slots"):
    slot = c.slots.new(id_type='OBJECT', name="Spinner")
    strip = c.layers.new("Layer").strips.new(type='KEYFRAME')
    fc = strip.channelbag(slot, ensure=True).fcurves.new("rotation_euler", index=2)
else:
    fc = c.fcurves.new("rotation_euler", index=2)
fc.keyframe_points.insert(1, 0)
fc.keyframe_points.insert(48, 6.28319)
for k in fc.keyframe_points:
    k.interpolation = 'LINEAR'
e = bpy.data.objects.new("Spinner", None)
bpy.context.collection.objects.link(e)
e.animation_data_create().action = c
if hasattr(c, "slots"):
    e.animation_data.action_slot = c.slots[0]
bpy.context.scene.frame_set(12)
print([round(o.location.z, 2) for o in bpy.data.objects if o.name.startswith("Hop")], round(e.rotation_euler.z, 3))
