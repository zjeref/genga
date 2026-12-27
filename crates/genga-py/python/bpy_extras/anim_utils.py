"""bpy_extras.anim_utils"""

from dataclasses import dataclass


@dataclass
class BakeOptions:
    only_selected: bool = False
    do_pose: bool = True
    do_object: bool = True
    do_visual_keying: bool = True
    do_constraint_clear: bool = False
    do_parents_clear: bool = False
    do_clean: bool = False
    do_location: bool = True
    do_rotation: bool = True
    do_scale: bool = True
    do_bbone: bool = True
    do_custom_props: bool = True


def bake_action(obj, *, action=None, frames=(), bake_options=None):
    from bpy._op_object import bake

    o = bake_options or BakeOptions()
    f = sorted(frames)
    if f:
        t = ({"POSE"} if o.do_pose and obj.type == "ARMATURE" else set()) | ({"OBJECT"} if o.do_object else set())
        bake([obj], f[0], f[-1], f[1] - f[0] if len(f) > 1 else 1, t, True, o.do_constraint_clear, o.do_parents_clear)
    return obj.animation_data.action if obj.animation_data else None


def bake_action_objects(object_action_pairs, *, frames, bake_options):
    return [bake_action(o, action=a, frames=frames, bake_options=bake_options) for o, a in object_action_pairs]


def action_get_channelbag_for_slot(action, slot):
    for l in action.layers:
        for s in l.strips:
            return s.channelbag(slot)


def action_ensure_channelbag_for_slot(action, slot):
    l = action.layers[0] if len(action.layers) else action.layers.new("Layer")
    s = l.strips[0] if len(l.strips) else l.strips.new(type="KEYFRAME")
    return s.channelbag(slot, ensure=True)
