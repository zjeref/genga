import bpy

bl_info = {"name": "Stack Cubes", "blender": (2, 80, 0), "category": "Object"}

class StackProps(bpy.types.PropertyGroup):
    count: bpy.props.IntProperty(name="Count", default=3, min=1, max=100)
    gap: bpy.props.FloatProperty(name="Gap", default=0.1)
    kind: bpy.props.EnumProperty(items=[('A', "A", ""), ('B', "B", "")], default='A')

class OBJECT_OT_stack_cubes(bpy.types.Operator):
    """Stack cubes"""
    bl_idname = "object.stack_cubes"
    bl_label = "Stack Cubes"
    bl_options = {'REGISTER', 'UNDO'}

    size: bpy.props.FloatProperty(name="Size", default=1.0, min=0.01)

    @classmethod
    def poll(cls, context):
        return context.mode == 'OBJECT'

    def execute(self, context):
        p = context.scene.stack_props
        for i in range(p.count):
            bpy.ops.mesh.primitive_cube_add(size=self.size, location=(0, 0, i * (self.size + p.gap)))
        self.report({'INFO'}, f"Stacked {p.count}")
        return {'FINISHED'}

class VIEW3D_PT_stack(bpy.types.Panel):
    bl_label = "Stack"
    bl_idname = "VIEW3D_PT_stack"
    bl_space_type = 'VIEW_3D'
    bl_region_type = 'UI'
    bl_category = "Tool"

    def draw(self, context):
        self.layout.prop(context.scene.stack_props, "count")
        self.layout.operator("object.stack_cubes")

classes = (StackProps, OBJECT_OT_stack_cubes, VIEW3D_PT_stack)

def register():
    for c in classes:
        bpy.utils.register_class(c)
    bpy.types.Scene.stack_props = bpy.props.PointerProperty(type=StackProps)

def unregister():
    for c in reversed(classes):
        bpy.utils.unregister_class(c)
    del bpy.types.Scene.stack_props

if __name__ == "__main__":
    register()
    bpy.context.scene.stack_props.count = 4
    r = bpy.ops.object.stack_cubes(size=0.5)
    print(r)
    unregister()
