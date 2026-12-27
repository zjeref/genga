"""bpy.utils.units"""

import re

_length = {"km": 1000, "m": 1, "cm": 0.01, "mm": 0.001, "um": 1e-6, "mi": 1609.344, "yd": 0.9144, "ft": 0.3048, "'": 0.3048, "in": 0.0254, '"': 0.0254, "": 1}

categories = type("categories", (), {c: c for c in ("NONE", "LENGTH", "AREA", "VOLUME", "MASS", "ROTATION", "TIME", "VELOCITY", "ACCELERATION", "CAMERA", "POWER")})
systems = type("systems", (), {c: c for c in ("NONE", "METRIC", "IMPERIAL")})


def to_value(unit_system, unit_category, str_input, *, str_ref_unit=None):
    if unit_category != "LENGTH":
        return float(re.match(r"[-+.\deE]+", str_input.strip()).group(0))
    t = 0.0
    for n, u in re.findall(r"([-+]?[\d.]+(?:[eE][-+]?\d+)?)\s*([a-z'\"]*)", str_input.strip().lower()):
        if u not in _length:
            raise ValueError(f"units.to_value: unknown unit '{u}'")
        t += float(n) * _length[u]
    return t


def to_string(unit_system, unit_category, value, *, precision=3, split_unit=False, compatible_unit=False):
    if unit_category != "LENGTH":
        return f"{value:.{precision}g}"
    if unit_system == "IMPERIAL":
        return f"{value / 0.3048:.{precision}g} ft"
    for u, f in (("km", 1000), ("m", 1), ("cm", 0.01), ("mm", 0.001)):
        if abs(value) >= f or u == "mm":
            return f"{value / f:.{precision}g} {u}"
