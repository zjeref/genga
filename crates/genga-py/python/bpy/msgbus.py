"""bpy.msgbus: subscriptions are accepted. Genga does not send them: a script has ended by the time
something changes in the window; bpy.app.handlers.depsgraph_update_post runs within a script."""

_subs = []


def subscribe_rna(key, owner, args, notify, options=set()):
    if not callable(notify):
        raise TypeError(f"subscribe_rna: notify must be a function, not {type(notify).__name__}")
    _subs.append((key, owner, tuple(args), notify))


def publish_rna(key):
    for k, _, args, notify in list(_subs):
        if k == key:
            notify(*args)


def clear_by_owner(owner):
    _subs[:] = [s for s in _subs if s[1] is not owner]
