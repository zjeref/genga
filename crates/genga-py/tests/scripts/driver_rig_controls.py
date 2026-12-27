# differs: \.objects\.(Lid|Door|Light)\.(world|light) drivers are evaluated by genga-eval
import bpy
import math
scene = bpy.context.scene
ctrl = bpy.data.objects.new("CTRL", None)
ctrl.empty_display_type = 'CIRCLE'
scene.collection.objects.link(ctrl)
ctrl["open"] = 0.5
ctrl.id_properties_ui("open").update(min=0.0, max=1.0, description="How far the lid is open")
lid = bpy.data.objects["Cube"]
lid.name = "Lid"
fc = lid.driver_add("rotation_euler", 0)
d = fc.driver
d.type = 'SCRIPTED'
v = d.variables.new()
v.name = "open"
v.type = 'SINGLE_PROP'
v.targets[0].id = ctrl
v.targets[0].data_path = '["open"]'
d.expression = "open * radians(110)"
light = bpy.data.objects["Light"]
fc = light.data.driver_add("energy")
v = fc.driver.variables.new()
v.name = "x"
v.type = 'TRANSFORMS'
v.targets[0].id = ctrl
v.targets[0].transform_type = 'LOC_X'
v.targets[0].transform_space = 'WORLD_SPACE'
fc.driver.expression = "1000 * max(x, 0.1)"
door = bpy.data.objects.new("Door", bpy.data.meshes.new("Door"))
scene.collection.objects.link(door)
f = door.driver_add("location", 2)
f.driver.type = 'AVERAGE'
for n in ("CTRL", "Camera"):
    v = f.driver.variables.new()
    v.name = n.lower()
    v.targets[0].id = bpy.data.objects[n]
    v.targets[0].data_path = "location.z"
print(len(lid.animation_data.drivers), lid.animation_data.drivers[0].driver.variables[0].name, ctrl["open"], list(ctrl.keys()))
