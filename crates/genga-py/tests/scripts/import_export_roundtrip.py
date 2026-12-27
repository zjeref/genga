# needs: file export and import in genga-io
# differs: \.objects\.Cube\.001|\.materials|collections|scene\.active what an importer makes differs in small things
import bpy, os, tempfile
d = tempfile.mkdtemp()
p = os.path.join(d, "cube.obj")
bpy.ops.object.select_all(action='DESELECT')
bpy.data.objects["Cube"].select_set(True)
bpy.ops.wm.obj_export(filepath=p, export_selected_objects=True)
bpy.ops.wm.obj_import(filepath=p)
o = bpy.context.selected_objects[0]
print(o.name, len(o.data.vertices))
g = os.path.join(d, "scene.glb")
bpy.ops.export_scene.gltf(filepath=g, export_format='GLB', use_selection=False)
print(os.path.getsize(g) > 100)
bpy.ops.wm.stl_export(filepath=os.path.join(d, "a.stl"))
