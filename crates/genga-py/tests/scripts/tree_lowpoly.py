import bpy, random
from mathutils import Vector

random.seed(7)
bpy.ops.object.select_all(action='SELECT')
bpy.ops.object.delete(use_global=False)

trunk_mat = bpy.data.materials.new("Trunk")
trunk_mat.use_nodes = True
trunk_mat.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.2, 0.1, 0.05, 1)
leaf_mat = bpy.data.materials.new("Leaves")
leaf_mat.use_nodes = True
leaf_mat.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = (0.05, 0.4, 0.08, 1)

def make_tree(location, height=3.0, layers=3):
    bpy.ops.mesh.primitive_cone_add(vertices=7, radius1=0.25, radius2=0.12, depth=height * 0.5, location=(location[0], location[1], height * 0.25))
    trunk = bpy.context.object
    trunk.name = "Trunk"
    trunk.data.materials.append(trunk_mat)
    objs = [trunk]
    z = height * 0.45
    r = height * 0.35
    for i in range(layers):
        bpy.ops.mesh.primitive_cone_add(vertices=8, radius1=r, radius2=0, depth=height * 0.4, location=(location[0], location[1], z + height * 0.2))
        cone = bpy.context.object
        cone.rotation_euler[2] = random.random() * 3.14
        cone.data.materials.append(leaf_mat)
        objs.append(cone)
        z += height * 0.2
        r *= 0.75
    bpy.ops.object.select_all(action='DESELECT')
    for o in objs:
        o.select_set(True)
    bpy.context.view_layer.objects.active = trunk
    bpy.ops.object.join()
    tree = bpy.context.object
    tree.name = "Tree"
    # jitter
    for v in tree.data.vertices:
        v.co += Vector((random.uniform(-0.03, 0.03) for _ in range(3)))
    return tree

for i in range(5):
    make_tree((random.uniform(-6, 6), random.uniform(-6, 6), 0), random.uniform(2.5, 4.5))

bpy.ops.mesh.primitive_grid_add(x_subdivisions=20, y_subdivisions=20, size=16, location=(0, 0, 0))
ground = bpy.context.object
ground.name = "Ground"
for v in ground.data.vertices:
    v.co.z = random.uniform(-0.1, 0.1)
ground.data.update()
