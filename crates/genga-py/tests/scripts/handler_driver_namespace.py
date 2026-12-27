# differs: \.world\[ constraints, drivers and NLA strips are evaluated by genga-eval
import bpy
import math

def wobble(frame):
    return math.sin(frame * 0.1)

bpy.app.driver_namespace["wobble"] = wobble
o = bpy.context.object
d = o.driver_add("location", 2).driver
d.type = 'SCRIPTED'
d.expression = "frame * 0.1"
d2 = o.driver_add("scale", 0)
d2.driver.expression = "1 + var"
v = d2.driver.variables.new()
v.name = "var"
v.type = 'SINGLE_PROP'
v.targets[0].id_type = 'OBJECT'
v.targets[0].id = bpy.data.objects["Light"]
v.targets[0].data_path = "location.x"
seen = []
def on_frame(scene):
    seen.append(scene.frame_current)
bpy.app.handlers.frame_change_post.append(on_frame)
for f in (1, 5, 10):
    bpy.context.scene.frame_set(f)
bpy.app.handlers.frame_change_post.remove(on_frame)
print(seen, len(o.animation_data.drivers))
o.driver_remove("location", 2)
print(len(o.animation_data.drivers))
