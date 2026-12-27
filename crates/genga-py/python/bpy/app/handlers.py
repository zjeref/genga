"""bpy.app.handlers: functions that run when something happens, while a script runs."""

NAMES = (
    "animation_playback_post animation_playback_pre annotation_post annotation_pre blend_import_post blend_import_pre composite_cancel composite_post composite_pre depsgraph_update_post depsgraph_update_pre "
    "exit_pre frame_change_post frame_change_pre load_factory_preferences_post load_factory_startup_post load_post load_post_fail load_pre object_bake_cancel object_bake_complete object_bake_pre redo_post redo_pre "
    "render_cancel render_complete render_init render_post render_pre render_stats render_write save_post save_post_fail save_pre translation_update_post undo_post undo_pre version_update xr_session_start_pre"
).split()
for _n in NAMES:
    globals()[_n] = []


def persistent(f):
    f._bpy_persistent = None
    return f


_busy = set()


def _run(name, scene):
    l = globals()[name]
    if not l or name in _busy:
        return
    from .._scene import Depsgraph

    _busy.add(name)
    try:
        for f in list(l):
            n = f.__code__.co_argcount if hasattr(f, "__code__") else 2
            more = bool(getattr(getattr(f, "__code__", None), "co_flags", 0) & 4)
            if hasattr(f, "__self__"):
                n -= 1
            a = (scene, Depsgraph())
            f(*(a if more else a[:n]))
    finally:
        _busy.discard(name)


def _clear():
    for n in NAMES:
        globals()[n].clear()
