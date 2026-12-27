"""bpy.utils"""

import os

from .. import _rna
from . import previews, units

_registered = []


def register_class(cls):
    from ..ops import USER
    from ..props import install
    from ..types import REGISTERABLE, Menu, Operator, Panel

    if not isinstance(cls, type):
        raise ValueError(f"register_class(...): expected a class, not {cls!r}")
    if not issubclass(cls, REGISTERABLE):
        raise ValueError(f"register_class(...): expected a subclass of a registerable RNA type (bpy.types.Operator, Panel, PropertyGroup, ...), not '{cls.__name__}'")
    if cls in _registered:
        raise ValueError(f"register_class(...): already registered as a subclass '{cls.__name__}'")
    if issubclass(cls, Operator):
        i = cls.__dict__.get("bl_idname") or getattr(cls, "bl_idname", None)
        if i is None:
            raise AttributeError(f'expected Operator class "{cls.__name__}" to have an "bl_idname" attribute')
        if not isinstance(i, str) or i.count(".") != 1:
            raise RuntimeError(f"Error: Registering operator class: '{cls.__name__}', invalid bl_idname '{i}', must contain 1 '.' character (like \"object.my_operator\")")
        if i != i.lower() or not i.replace(".", "").replace("_", "").isalnum():
            raise RuntimeError(f"Error: Registering operator class: '{cls.__name__}', invalid bl_idname '{i}', use lower case letters, digits and _")
        if not hasattr(cls, "bl_label"):
            raise AttributeError(f'expected Operator class "{cls.__name__}" to have an "bl_label" attribute')
        for old in [c for c in _registered if getattr(c, "bl_idname", None) == i]:
            _registered.remove(old)
        USER[i] = cls
    elif issubclass(cls, Panel):
        for n in ("bl_space_type", "bl_region_type"):
            if not hasattr(cls, n):
                raise AttributeError(f'expected Panel class "{cls.__name__}" to have an "{n}" attribute')
        _rna.note("panels", "Genga's window has its own; operators work with bpy.ops")
    install(cls)
    _registered.append(cls)
    f = getattr(cls, "register", None)
    if callable(f) and "register" in cls.__dict__:
        f()


def unregister_class(cls):
    from ..ops import USER

    if cls not in _registered:
        raise RuntimeError(f"unregister_class(...):, missing bl_rna attribute from 'type' instance (may not be registered): {getattr(cls, '__name__', cls)}")
    if "unregister" in cls.__dict__:
        cls.unregister()
    _registered.remove(cls)
    if USER.get(getattr(cls, "bl_idname", None)) is cls:
        del USER[cls.bl_idname]


def register_classes_factory(classes):
    def register():
        for c in classes:
            register_class(c)

    def unregister():
        for c in reversed(classes):
            unregister_class(c)

    return register, unregister


def register_submodule_factory(name, submodule_names):
    return (lambda: None), (lambda: None)


def register_module(module, verbose=False):
    raise AttributeError("bpy.utils.register_module is gone since Blender 2.80: call bpy.utils.register_class(cls) for each class")


unregister_module = register_module


def register_tool(tool_cls, *, after=None, separator=False, group=False):
    pass


def unregister_tool(tool_cls):
    pass


def register_manual_map(f):
    pass


unregister_manual_map = register_manual_map


def register_preset_path(p):
    return True


unregister_preset_path = register_preset_path


def register_cli_command(id, execute):
    return None


def unregister_cli_command(cmd):
    pass


def escape_identifier(s):
    return s.replace("\\", "\\\\").replace('"', '\\"')


def unescape_identifier(s):
    return s.replace('\\"', '"').replace("\\\\", "\\")


def _home(kind):
    p = os.path.join(os.environ.get("XDG_CONFIG_HOME") or os.path.expanduser("~/.config"), "genga", kind.lower())
    return p


def user_resource(resource_type, *, path="", create=False):
    p = os.path.join(_home(resource_type), path) if path else _home(resource_type)
    if create:
        os.makedirs(p, exist_ok=True)
    return p


def resource_path(type, *, major=0, minor=0):
    return _home("resources")


def extension_path_user(package, *, path="", create=False):
    return user_resource("EXTENSIONS", path=path, create=create)


def script_path_user():
    return _home("scripts")


def script_paths(*, subdir=None, user_pref=True, check_all=False, use_user=True, use_system_environment=True):
    return []


def preset_paths(subdir):
    return []


def blend_paths(*, absolute=False, packed=False, local=False):
    from .._scene import data

    return [i.filepath for i in data.images if i.filepath]


def load_scripts(*, reload_scripts=False, refresh_scripts=False, extensions=True):
    pass


def modules_from_path(path, loaded_modules):
    return []


def execfile(filepath, *, mod=None):
    import runpy

    return runpy.run_path(filepath)


def keyconfig_init():
    pass


def keyconfig_set(filepath, *, report=None):
    return False


def flip_name(name, *, strip_digits=False):
    from .._op_rest import flip_name

    return flip_name(name)


def _fps(fps, base):
    from .._scene import context

    r = context.scene.render
    return (fps or r.fps) / (base or r.fps_base)


def time_from_frame(frame, *, fps=None, fps_base=None):
    from datetime import timedelta

    return timedelta(0, frame / _fps(fps, fps_base))


def time_to_frame(time, *, fps=None, fps_base=None):
    return (time.total_seconds() if hasattr(time, "total_seconds") else time) * _fps(fps, fps_base)


def smpte_from_seconds(time, *, fps=None, fps_base=None):
    return smpte_from_frame(time_to_frame(time, fps=fps, fps_base=fps_base), fps=fps, fps_base=fps_base)


def smpte_from_frame(frame, *, fps=None, fps_base=None):
    r = _fps(fps, fps_base)
    s = "-" if frame < 0 else ""
    frame = abs(frame)
    return f"{s}{int(frame / (3600 * r)):02d}:{int((frame / (60 * r)) % 60):02d}:{int((frame / r) % 60):02d}:{int(frame % r):02d}"
