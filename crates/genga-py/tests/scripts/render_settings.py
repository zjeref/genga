import bpy
s = bpy.context.scene
s.render.engine = 'CYCLES'
s.cycles.device = 'GPU'
s.cycles.samples = 256
s.cycles.preview_samples = 32
s.cycles.max_bounces = 8
s.cycles.use_adaptive_sampling = True
s.cycles.adaptive_threshold = 0.02
s.render.resolution_x = 1920
s.render.resolution_y = 1080
s.render.resolution_percentage = 100
s.render.fps = 30
s.render.image_settings.file_format = 'PNG'
s.render.image_settings.color_mode = 'RGBA'
s.render.film_transparent = True
s.view_settings.view_transform = 'Filmic'
s.view_settings.look = 'None'
s.view_settings.exposure = 0.5
s.view_settings.gamma = 1.0
s.render.use_motion_blur = True
s.render.motion_blur_shutter = 0.5
prefs = bpy.context.preferences
try:
    cp = prefs.addons['cycles'].preferences
    cp.compute_device_type = 'CUDA'
    cp.get_devices()
    for d in cp.devices:
        d.use = True
except Exception as e:
    print("no gpu", e)
s.world.node_tree.nodes['Background'].inputs['Color'].default_value = (0.1, 0.2, 0.4, 1)
bpy.data.objects['Light'].data.type = 'AREA'
bpy.data.objects['Light'].data.size = 3
bpy.data.objects['Light'].data.energy = 500
cam = s.camera
cam.data.lens = 85
cam.data.type = 'ORTHO'
cam.data.ortho_scale = 7
