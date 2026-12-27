"""bpy_extras.io_utils"""

import os

import bpy
from mathutils import Matrix


class ExportHelper:
    filepath: bpy.props.StringProperty(name="File Path", subtype="FILE_PATH", maxlen=1024)
    check_existing: bpy.props.BoolProperty(default=True, options={"HIDDEN"})

    def invoke(self, context, _event):
        return self.execute(context)

    def check(self, _context):
        return False


class ImportHelper:
    filepath: bpy.props.StringProperty(name="File Path", subtype="FILE_PATH", maxlen=1024)

    def invoke(self, context, _event):
        return self.execute(context)

    def check(self, _context):
        return False


def orientation_helper(axis_forward="Y", axis_up="Z"):
    def wrapper(cls):
        items = [(a, a, "") for a in ("X", "Y", "Z", "-X", "-Y", "-Z")]
        cls.__annotations__ = {**getattr(cls, "__annotations__", {}), "axis_forward": bpy.props.EnumProperty(items=items, default=axis_forward), "axis_up": bpy.props.EnumProperty(items=items, default=axis_up)}
        return cls

    return wrapper


_AXIS = {"X": (1, 0, 0), "Y": (0, 1, 0), "Z": (0, 0, 1), "-X": (-1, 0, 0), "-Y": (0, -1, 0), "-Z": (0, 0, -1)}


def axis_conversion(from_forward="Y", from_up="Z", to_forward="Y", to_up="Z"):
    """3x3 matrix that turns one pair of directions into the other"""
    from mathutils import Vector

    def frame(f, u):
        f, u = Vector(_AXIS[f]), Vector(_AXIS[u])
        if abs(f.dot(u)) > 0.5:
            raise Exception("Invalid axis arguments passed, can't use up/forward on the same axis")
        return Matrix((f.cross(u), f, u)).transposed()

    return frame(to_forward, to_up) @ frame(from_forward, from_up).inverted()


def axis_conversion_ensure(operator, forward_attr, up_attr):
    return False


def create_derived_objects(depsgraph, objects):
    return {o: [(o, o.matrix_world.copy())] for o in objects}


def unpack_list(l):
    return [y for x in l for y in x]


def unpack_face_list(l):
    out = []
    for f in l:
        out += list(f) if len(f) == 4 else [*f, 0]
    return out


path_reference_mode = bpy.props.EnumProperty(name="Path Mode", items=[(x, x.title(), "") for x in ("AUTO", "ABSOLUTE", "RELATIVE", "MATCH", "STRIP", "COPY")], default="AUTO")


def path_reference(filepath, base_src, base_dst, mode="AUTO", copy_subdir="", copy_set=None, library=None):
    p = bpy.path.abspath(filepath)
    if mode in ("RELATIVE", "MATCH", "AUTO") and p.startswith(base_dst):
        return os.path.relpath(p, base_dst)
    return os.path.basename(p) if mode == "STRIP" else p


def path_reference_copy(copy_set, report=print):
    import shutil

    for a, b in copy_set or ():
        shutil.copy(a, b)


def unique_name(key, name, name_dict, name_max=-1, clean_func=None, sep="."):
    if key not in name_dict:
        n = clean_func(name) if clean_func else name
        used = set(name_dict.values())
        x, i = n, 1
        while x in used:
            x = f"{n}{sep}{i:03d}"
            i += 1
        name_dict[key] = x
    return name_dict[key]


def poll_file_object_drop(context):
    return True
