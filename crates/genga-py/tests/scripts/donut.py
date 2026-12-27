import bpy
import random
import math

# Clear the scene
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete(use_global=False)

random.seed(42)

# --- Donut base ---
bpy.ops.mesh.primitive_torus_add(major_radius=1, minor_radius=0.5, major_segments=48, minor_segments=24, location=(0, 0, 0.5))
donut = bpy.context.active_object
donut.name = "Donut"
bpy.ops.object.shade_smooth()

for v in donut.data.vertices:
    v.co.x += random.uniform(-0.02, 0.02)
    v.co.y += random.uniform(-0.02, 0.02)
    v.co.z += random.uniform(-0.02, 0.02)

subsurf = donut.modifiers.new(name="Subdivision", type='SUBSURF')
subsurf.levels = 2
subsurf.render_levels = 3

# --- Materials ---
def make_material(name, color, roughness=0.5):
    mat = bpy.data.materials.new(name=name)
    mat.use_nodes = True
    bsdf = mat.node_tree.nodes.get("Principled BSDF")
    bsdf.inputs["Base Color"].default_value = color
    bsdf.inputs["Roughness"].default_value = roughness
    return mat

dough = make_material("Dough", (0.6, 0.35, 0.15, 1), 0.8)
donut.data.materials.append(dough)

# --- Icing ---
bpy.ops.object.duplicate()
icing = bpy.context.active_object
icing.name = "Icing"
icing.data.materials.clear()
icing.data.materials.append(make_material("Icing", (0.9, 0.3, 0.5, 1), 0.25))
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.select_all(action='DESELECT')
bpy.ops.object.mode_set(mode='OBJECT')
for v in icing.data.vertices:
    v.select = v.co.z < 0.05
bpy.ops.object.mode_set(mode='EDIT')
bpy.ops.mesh.delete(type='VERT')
bpy.ops.object.mode_set(mode='OBJECT')
solid = icing.modifiers.new("Solidify", 'SOLIDIFY')
solid.thickness = 0.05
solid.offset = 1

# --- Sprinkles ---
colors = [(1, 0.1, 0.1, 1), (0.1, 0.5, 1, 1), (1, 0.9, 0.1, 1)]
mats = [make_material(f"Sprinkle_{i}", c) for i, c in enumerate(colors)]
for i in range(30):
    a = random.uniform(0, 2 * math.pi)
    d = random.uniform(-0.25, 0.25)
    x = (1 + d) * math.cos(a)
    y = (1 + d) * math.sin(a)
    z = 0.5 + math.sqrt(max(0.25 - d * d, 0)) + 0.05
    bpy.ops.mesh.primitive_cylinder_add(vertices=8, radius=0.02, depth=0.12, location=(x, y, z), rotation=(math.pi / 2, 0, random.uniform(0, math.pi)))
    s = bpy.context.object
    s.name = f"Sprinkle.{i:03d}"
    s.data.materials.append(random.choice(mats))
    s.parent = donut

# --- Camera and light ---
bpy.ops.object.camera_add(location=(4, -4, 3.5), rotation=(math.radians(60), 0, math.radians(45)))
bpy.context.scene.camera = bpy.context.object
bpy.ops.object.light_add(type='AREA', location=(2, -2, 5))
light = bpy.context.object
light.data.energy = 300
light.data.size = 2
