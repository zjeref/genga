"""bl_math: small helpers that drivers use."""


def clamp(value, min=0, max=1):
    return min if value < min else max if value > max else value


def lerp(from_value, to_value, factor):
    return from_value * (1.0 - factor) + to_value * factor


def smoothstep(from_min, from_max, value):
    t = clamp((value - from_min) / (from_max - from_min))
    return t * t * (3.0 - 2.0 * t)
