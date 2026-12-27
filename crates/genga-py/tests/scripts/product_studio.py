import bpy
from mathutils import Vector
C = bpy.context
D = bpy.data
for o in list(D.objects):
    D.objects.remove(o)
def look_at(o, t):
    o.rotation_euler = (Vector(t) - o.location).to_track_quat('-Z', 'Y').to_euler()
bpy.ops.mesh.primitive_cylinder_add(radius=.6, depth=1.6, location=(0, 0, .8))
can = C.active_object
bpy.ops.object.shade_smooth_by_angle(angle=0.7)
m = D.materials.new('Can'); m.use_nodes = True
n = m.node_tree.nodes; l = m.node_tree.links
b = n['Principled BSDF']
ramp = n.new('ShaderNodeValToRGB')
ramp.color_ramp.elements[0].color = (.8, .02, .02, 1)
ramp.color_ramp.elements[1].position = .6
e = ramp.color_ramp.elements.new(.55); e.color = (1, 1, 1, 1)
ramp.color_ramp.interpolation = 'CONSTANT'
w = n.new('ShaderNodeTexWave'); w.wave_type = 'BANDS'; w.bands_direction = 'Z'
w.inputs['Scale'].default_value = 1.5
l.new(w.outputs['Fac'], ramp.inputs['Fac'])
l.new(ramp.outputs['Color'], b.inputs['Base Color'])
b.inputs['Metallic'].default_value = 1; b.inputs['Roughness'].default_value = .25
can.data.materials.append(m)
for loc, p, s in (((3, -3, 4), 600, 2), ((-4, -2, 3), 250, 3), ((0, 4, 5), 400, 1)):
    ld = D.lights.new('Area', 'AREA'); ld.energy = p; ld.size = s; ld.shape = 'DISK'
    lo = D.objects.new('Area', ld); lo.location = loc; C.collection.objects.link(lo); look_at(lo, (0, 0, .8))
cd = D.cameras.new('Cam'); co = D.objects.new('Cam', cd); C.scene.collection.objects.link(co)
co.location = (0, -6, 2); look_at(co, (0, 0, .8)); C.scene.camera = co
C.scene.render.film_transparent = True
C.scene.view_settings.view_transform = 'AgX'
C.scene.render.image_settings.color_mode = 'RGBA'
print(len(can.data.polygons), sum(p.use_smooth for p in can.data.polygons), [round(x, 3) for x in co.matrix_world.to_translation()])
