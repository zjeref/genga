"""Noise functions with Blender's names. The patterns are Genga's own (gradient noise with a fixed
table), so a terrain has the same character as in Blender but not the same hills."""

import random as _random
import _genga

_rng = _random.Random(0)


def _p(position):
    v = position._v if hasattr(position, "_v") else tuple(position)
    return (float(v[0]), float(v[1]), float(v[2]) if len(v) > 2 else 0.0)


def seed_set(seed):
    """0 = a different seed in Blender; here always the same one, so that a scene stays repeatable."""
    _rng.seed(seed)


def random():
    return _rng.random()


def random_unit_vector(size=3):
    from . import Vector

    while True:
        v = Vector([_rng.uniform(-1.0, 1.0) for _ in range(size)])
        if 1e-4 < v.length <= 1.0:
            return v.normalized()


def random_vector(size=3):
    from . import Vector

    return Vector([_rng.uniform(-1.0, 1.0) for _ in range(size)])


def noise(position, noise_basis="PERLIN_ORIGINAL"):
    return _genga.noise(_p(position), noise_basis)


def noise_vector(position, noise_basis="PERLIN_ORIGINAL"):
    from . import Vector

    x, y, z = _p(position)
    return Vector((_genga.noise((x + 9.321, y - 1.531, z - 7.951), noise_basis), _genga.noise((x, y, z), noise_basis), _genga.noise((x + 6.327, y + 0.1671, z - 2.672), noise_basis)))


def turbulence(position, octaves, hard, noise_basis="PERLIN_ORIGINAL", amplitude_scale=0.5, frequency_scale=2.0):
    x, y, z = _p(position)
    amp, out = 1.0, 0.0
    for _ in range(max(1, octaves)):
        n = _genga.noise((x, y, z), noise_basis)
        out += amp * (abs(n) if hard else n)
        amp *= amplitude_scale
        x, y, z = x * frequency_scale, y * frequency_scale, z * frequency_scale
    return out


def turbulence_vector(position, octaves, hard, noise_basis="PERLIN_ORIGINAL", amplitude_scale=0.5, frequency_scale=2.0):
    from . import Vector

    x, y, z = _p(position)
    a = (noise_basis, amplitude_scale, frequency_scale)
    return Vector((turbulence((x + 9.321, y - 1.531, z - 7.951), octaves, hard, *a), turbulence((x, y, z), octaves, hard, *a), turbulence((x + 6.327, y + 0.1671, z - 2.672), octaves, hard, *a)))


def fractal(position, H, lacunarity, octaves, noise_basis="PERLIN_ORIGINAL"):
    return _genga.noise_fractal("fbm", _p(position), H, lacunarity, octaves, 0.0, 0.0, noise_basis)


def multi_fractal(position, H, lacunarity, octaves, noise_basis="PERLIN_ORIGINAL"):
    return _genga.noise_fractal("multi", _p(position), H, lacunarity, octaves, 0.0, 0.0, noise_basis)


def hetero_terrain(position, H, lacunarity, octaves, offset, noise_basis="PERLIN_ORIGINAL"):
    return _genga.noise_fractal("hetero", _p(position), H, lacunarity, octaves, offset, 0.0, noise_basis)


def hybrid_multi_fractal(position, H, lacunarity, octaves, offset, gain, noise_basis="PERLIN_ORIGINAL"):
    return _genga.noise_fractal("hybrid", _p(position), H, lacunarity, octaves, offset, gain, noise_basis)


def ridged_multi_fractal(position, H, lacunarity, octaves, offset, gain, noise_basis="PERLIN_ORIGINAL"):
    return _genga.noise_fractal("ridged", _p(position), H, lacunarity, octaves, offset, gain, noise_basis)


def variable_lacunarity(position, distortion, noise_type1="PERLIN_ORIGINAL", noise_type2="PERLIN_ORIGINAL"):
    x, y, z = _p(position)
    d = [distortion * _genga.noise((x + o, y + o, z + o), noise_type1) for o in (13.5, 0.0, -13.5)]
    return _genga.noise((x + d[0], y + d[1], z + d[2]), noise_type2)


def cell(position):
    return _genga.noise_cell(_p(position))


def cell_vector(position):
    from . import Vector

    x, y, z = _p(position)
    return Vector((_genga.noise_cell((x, y, z)), _genga.noise_cell((y, x, z)), _genga.noise_cell((y, z, x))))


def voronoi(position, distance_metric="DISTANCE", exponent=2.5):
    from . import Vector

    d, p = _genga.noise_voronoi(_p(position), distance_metric, exponent)
    return d, [Vector(q) for q in p]
