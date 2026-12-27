import bpy
o = bpy.context.object
o["speed"] = 2.5
o["tags"] = "a,b"
o["vec"] = (1.0, 2.0, 3.0)
o["n"] = 3
o.keyframe_insert('["speed"]', frame=1)
o["speed"] = 5.0
o.keyframe_insert(data_path='["speed"]', frame=11)
print(o["speed"], o.get("missing", 7), "n" in o, sorted(o.keys()), list(o["vec"]))
del o["n"]
bpy.context.scene["info"] = {"a": 1, "b": [1, 2]}
print(bpy.context.scene["info"]["b"][1], o.data.get("x"))
bpy.types.Object.level = bpy.props.IntProperty(name="Level", default=1, min=0, max=10)
o.level = 40
print(o.level, bpy.data.objects["Camera"].level)
