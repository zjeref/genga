# differs: \.objects\.Cam\d\.world constraints are solved by genga-eval
import bpy
scene = bpy.context.scene
cams = []
for i, x in enumerate((-6, 0, 6)):
    cd = bpy.data.cameras.new(f"Cam{i}")
    cd.lens = 35 + 15 * i
    c = bpy.data.objects.new(f"Cam{i}", cd)
    scene.collection.objects.link(c)
    c.location = (x, -8, 3)
    con = c.constraints.new('TRACK_TO')
    con.target = bpy.data.objects['Cube']
    con.track_axis = 'TRACK_NEGATIVE_Z'
    con.up_axis = 'UP_Y'
    cams.append(c)
    mk = scene.timeline_markers.new(f"shot{i}", frame=1 + i * 48)
    mk.camera = c
scene.camera = cams[0]
scene.frame_end = 144
scene.render.fps = 24
scene.render.fps_base = 1.0
scene.frame_set(60)
print(scene.camera.name, [(m.name, m.frame, m.camera.name) for m in scene.timeline_markers])
