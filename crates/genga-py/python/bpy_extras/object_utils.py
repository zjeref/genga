"""bpy_extras.object_utils"""

import bpy
from mathutils import Matrix, Vector


class AddObjectHelper:
    align: bpy.props.EnumProperty(items=(("WORLD", "World", ""), ("VIEW", "View", ""), ("CURSOR", "3D Cursor", "")), default="WORLD")
    location: bpy.props.FloatVectorProperty(name="Location", subtype="TRANSLATION")
    rotation: bpy.props.FloatVectorProperty(name="Rotation", subtype="EULER")

    @classmethod
    def poll(cls, context):
        return True


def add_object_align_init(context, operator):
    m = Matrix()
    if operator is not None and hasattr(operator, "location"):
        m = Matrix.LocRotScale(operator.location, operator.rotation, None)
    else:
        m.translation = context.scene.cursor.location
    return m


def object_data_add(context, obdata, operator=None, name=None):
    ob = bpy.data.objects.new(name or (obdata.name if obdata is not None else "Empty"), obdata)
    context.collection.objects.link(ob)
    for o in context.selected_objects:
        o.select_set(False)
    ob.matrix_world = add_object_align_init(context, operator)
    ob.select_set(True)
    context.view_layer.objects.active = ob
    return ob


def object_add_grid_scale(context):
    return 1.0


object_add_grid_scale_apply_operator = lambda operator, context: operator.scale


def world_to_camera_view(scene, obj, coord):
    """x and y from 0 to 1 inside the picture, z is the distance"""
    co = obj.matrix_world.normalized().inverted() @ Vector(coord)
    z = -co.z
    frame = [-v for v in obj.data.view_frame(scene=scene)[:3]]
    if obj.data.type != "ORTHO":
        if z == 0.0:
            return Vector((0.5, 0.5, 0.0))
        frame = [(v / (v.z / z)) for v in frame]
    lo_x, hi_x = frame[2].x, frame[1].x
    lo_y, hi_y = frame[1].y, frame[0].y
    if obj.data.type == "ORTHO":
        frame = [-v for v in frame]
        lo_x, hi_x = min(v.x for v in frame), max(v.x for v in frame)
        lo_y, hi_y = min(v.y for v in frame), max(v.y for v in frame)
    return Vector(((co.x - lo_x) / (hi_x - lo_x), (co.y - lo_y) / (hi_y - lo_y), z))


def object_report_if_active_shape_key_is_locked(obj, operator):
    return False
