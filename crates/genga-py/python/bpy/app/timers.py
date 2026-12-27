"""bpy.app.timers. A script is one piece of work, nothing runs after it: that is said once."""

from .._rna import note

_functions = []


def register(function, first_interval=0, persistent=False):
    if not callable(function):
        raise TypeError("timers.register(function): expected a function")
    note("timers", "nothing runs after a script has ended: call the function directly")
    _functions.append(function)


def unregister(function):
    if function not in _functions:
        raise ValueError("Error: function is not registered")
    _functions.remove(function)


def is_registered(function):
    return function in _functions
