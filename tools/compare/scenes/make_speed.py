"""Writes speed.json: the scenes that Genga and Cycles race on, and speed_hard.json: one thing at a time that is hard for a
path tracer. python3 tools/compare/scenes/make_speed.py"""
import json, math, os, random

here = os.path.dirname(os.path.abspath(__file__))
SIZE = [1920, 1080]


def p(color, rough=0.5, **more):
    return {"inputs": {"Base Color": [*color, 1], "Roughness": rough, **more}}


def tex(node, a, b, scale, rough=0.6, **props):
    names = {"ShaderNodeTexChecker": ("Color1", "Color2"), "ShaderNodeTexBrick": ("Color1", "Color2")}[node]
    return {"inputs": {"Roughness": rough}, "textures": {"Base Color": {"node": node, "inputs": {names[0]: [*a, 1], names[1]: [*b, 1], "Scale": scale}}}}


def noise(scale, rough=0.6):
    return {"inputs": {"Roughness": rough}, "textures": {"Base Color": {"node": "ShaderNodeTexNoise", "output": "Color", "inputs": {"Scale": scale, "Detail": 4.0}}}}


def ob(kind, at, size, material, rot=(0, 0, 0), **more):
    return {"type": kind, "location": list(at), "scale": [s / 2 for s in size], "rotation": list(rot), "material": material, **more}


def room():
    """Sunlight and sky only come through one window; the rest is bounced light."""
    white, wall = p((0.8, 0.78, 0.74), 0.7), p((0.75, 0.6, 0.5), 0.8)
    o = [
        ob("cube", (0, 0, -0.1), (6, 8, 0.2), tex("ShaderNodeTexChecker", (0.5, 0.3, 0.17), (0.36, 0.2, 0.1), 16, 0.3)),
        ob("cube", (0, 0, 3.1), (6, 8, 0.2), white),
        ob("cube", (0, 4.1, 1.5), (6.4, 0.2, 3.4), wall),
        ob("cube", (0, -4.1, 1.5), (6.4, 0.2, 3.4), white),
        ob("cube", (3.1, 0, 1.5), (0.2, 8, 3), white),
        # the wall with the window
        ob("cube", (-3.1, 0, 0.4), (0.2, 8, 0.8), white), ob("cube", (-3.1, 0, 2.75), (0.2, 8, 0.5), white),
        ob("cube", (-3.1, -2.4, 1.65), (0.2, 3.2, 1.7), white), ob("cube", (-3.1, 2.9, 1.65), (0.2, 2.2, 1.7), white),
        ob("cube", (-3.1, 0.5, 1.65), (0.1, 0.06, 1.7), p((0.9, 0.9, 0.9), 0.4)),
        # table, chairs, sofa, shelf
        ob("cube", (0.4, 0.6, 0.72), (1.8, 1.0, 0.06), noise(3, 0.25)),
        ob("cube", (0.2, 3.5, 0.35), (2.6, 0.9, 0.5), p((0.12, 0.25, 0.4), 0.9)), ob("cube", (0.2, 3.85, 0.8), (2.6, 0.3, 0.7), p((0.12, 0.25, 0.4), 0.9)),
        ob("cube", (2.75, 1.0, 1.1), (0.45, 1.8, 2.2), p((0.35, 0.2, 0.1), 0.4)),
        ob("cube", (0.4, 0.4, 0.005), (3.2, 2.4, 0.02), noise(9, 0.95)),
        ob("sphere", (0.1, 0.5, 0.95), (0.36, 0.36, 0.36), p((1, 1, 1), 0.0, **{"Transmission Weight": 1.0, "IOR": 1.45})),
        ob("sphere", (0.75, 0.75, 0.9), (0.28, 0.28, 0.28), p((1, 0.75, 0.35), 0.15, Metallic=1.0)),
        ob("torus", (0.45, 0.25, 0.8), (0.2, 0.2, 0.2), p((0.75, 0.1, 0.08), 0.2)),
        ob("cylinder", (-2.2, 3.4, 0.9), (0.06, 0.06, 1.8), p((0.8, 0.8, 0.8), 0.25, Metallic=1.0)),
        ob("sphere", (-2.2, 3.4, 1.9), (0.5, 0.5, 0.5), p((0.9, 0.85, 0.7), 0.6, **{"Subsurface Weight": 0.6, "Subsurface Scale": 0.05})),
    ]
    for x in (-0.4, 1.2):
        for y in (0.2, 1.0):
            o.append(ob("cylinder", (x, y, 0.35), (0.06, 0.06, 0.7), p((0.3, 0.18, 0.1), 0.4), segments=24))
    r = random.Random(3)
    for k in range(24):
        o.append(ob("cube", (2.5, 0.25 + 0.065 * k, 1.3 + 0.02 * (k % 3)), (0.16, 0.05, 0.3), p([r.uniform(0.05, 0.8) for _ in range(3)], 0.6)))
    return {"size": SIZE, "samples": 64, "bounces": 12, "cycles": {"diffuse_bounces": 6}, "world": [0.55, 0.7, 1.0], "world_strength": 1.5, "camera": {"location": [1.9, -3.7, 1.7], "target": [-0.3, 1.2, 0.95], "data": {"lens": 24}},
            "lights": [{"type": "SUN", "location": [0, 0, 0], "target": [1.0, -0.15, -0.75], "data": {"energy": 12, "angle": 0.01, "color": [1, 0.92, 0.8]}}], "objects": o}


def fog():
    """Street lamps in even fog."""
    o = [ob("plane", (0, 0, 0), (60, 60, 2), noise(30, 0.35))]
    r = random.Random(5)
    lights = []
    for k in range(6):
        y = -4 + 5 * k
        for x in (-3, 3):
            o.append(ob("cylinder", (x, y, 1.9), (0.12, 0.12, 3.8), p((0.05, 0.05, 0.06), 0.4), segments=24))
            lights.append({"type": "SPOT", "location": [x * 0.9, y, 3.9], "target": [x * 0.6, y, 0], "data": {"energy": 700, "spot_size": 1.7, "spot_blend": 0.4, "shadow_soft_size": 0.08, "color": [1, 0.72, 0.42]}})
    for k in range(18):
        s = r.uniform(0.3, 1.1)
        o.append(ob(r.choice(["cube", "sphere", "torus"]), (r.uniform(-2.2, 2.2), r.uniform(-3, 18), s * 0.5), (s, s, s), p([r.uniform(0.1, 0.8) for _ in range(3)], r.uniform(0.1, 0.7), Metallic=float(r.random() < 0.3)), (0, 0, r.uniform(0, 90))))
    return {"size": SIZE, "samples": 64, "bounces": 12, "cycles": {"diffuse_bounces": 4, "glossy_bounces": 4, "volume_bounces": 0}, "world": [0.02, 0.03, 0.06], "camera": {"location": [0.4, -9, 1.7], "target": [0, 6, 1.3], "data": {"lens": 32, "clip_end": 200.0}}, "lights": lights,
            "world_volume": {"node": "ShaderNodeVolumeScatter", "inputs": {"Color": [0.85, 0.88, 0.95, 1], "Density": 0.05, "Anisotropy": 0.4}}, "objects": o}


def street():
    """About 1500 objects under a sun: houses with windows, trees of many balls, cars, lamps."""
    r = random.Random(11)
    o = [ob("plane", (0, 60, 0), (300, 300, 2), noise(60, 0.9)), ob("plane", (0, 50, 0.02), (9, 200, 2), p((0.06, 0.06, 0.065), 0.55))]
    o += [ob("cube", (s * 5.6, 50, 0.08), (2.2, 200, 0.16), p((0.45, 0.44, 0.42), 0.8)) for s in (-1, 1)]
    glass = p((0.05, 0.08, 0.12), 0.05)
    walls = [tex("ShaderNodeTexBrick", (0.45, 0.16, 0.1), (0.35, 0.1, 0.07), 6, 0.85), p((0.75, 0.7, 0.6), 0.8), p((0.5, 0.6, 0.62), 0.7), p((0.8, 0.55, 0.35), 0.8), noise(4, 0.8)]
    for side in (-1, 1):
        y = -4.0
        for _ in range(12):
            w, h, d = r.uniform(7, 10), r.choice([6.5, 9.5, 12.5]), 8
            x = side * (6.9 + d / 2)
            o.append(ob("cube", (x, y + w / 2, h / 2), (d, w - 0.3, h), r.choice(walls)))
            o.append(ob("cube", (x, y + w / 2, h + 0.15), (d + 0.5, w + 0.1, 0.3), p((0.2, 0.18, 0.17), 0.7)))
            for f in range(int(h // 3)):
                for c in range(3):
                    at = (side * 6.9, y + w * (c + 0.5) / 3, 1.7 + 3 * f)
                    o.append(ob("cube", at, (0.1, 1.3, 1.6), p((0.85, 0.85, 0.82), 0.5)))
                    o.append(ob("cube", (at[0] - side * 0.03, at[1], at[2]), (0.1, 1.1, 1.4), glass))
            y += w
    for side in (-1, 1):
        for k in range(12):
            y = 1 + 8 * k
            o.append(ob("cylinder", (side * 5.3, y, 1.3), (0.24, 0.24, 2.6), p((0.16, 0.1, 0.06), 0.9), segments=16))
            for _ in range(26):
                a, b, c = r.gauss(0, 0.65), r.gauss(0, 0.65), r.gauss(0, 0.5)
                s = r.uniform(0.5, 1.0)
                o.append(ob("sphere", (side * 5.3 + a, y + b, 3.5 + c), (s, s, s), p((r.uniform(0.05, 0.16), r.uniform(0.2, 0.36), 0.05), 0.6), segments=16, rings=8))
            o.append(ob("cylinder", (side * 4.7, y + 4, 2.4), (0.1, 0.1, 4.8), p((0.3, 0.32, 0.34), 0.3, Metallic=1.0), segments=16))
    for k in range(14):
        side = r.choice([-1, 1])
        y, paint = 2 + 6.5 * k, p([r.uniform(0.02, 0.7) for _ in range(3)], 0.35, Metallic=0.4, **{"Coat Weight": 1.0, "Coat Roughness": 0.03})
        o.append(ob("cube", (side * 3.3, y, 0.65), (1.8, 4.2, 0.6), paint))
        o.append(ob("cube", (side * 3.3, y + 0.2, 1.2), (1.5, 2.1, 0.6), glass))
        for wx in (-0.85, 0.85):
            for wy in (-1.3, 1.3):
                o.append(ob("cylinder", (side * 3.3 + wx, y + wy, 0.33), (0.66, 0.66, 0.22), p((0.02, 0.02, 0.02), 0.8), (0, 90, 0), segments=24))
    return {"size": SIZE, "samples": 64, "bounces": 12, "cycles": {"diffuse_bounces": 4, "glossy_bounces": 4}, "world": [0.4, 0.6, 1.0], "world_strength": 0.8, "camera": {"location": [1.2, -8, 1.75], "target": [-0.2, 20, 2.9], "data": {"lens": 30, "clip_end": 500.0}},
            "lights": [{"type": "SUN", "location": [0, 0, 0], "target": [0.45, 0.5, -0.8], "data": {"energy": 4, "angle": 0.02, "color": [1, 0.94, 0.85]}}], "objects": o}


def hard(objects, lights=(), world=(0.5, 0.6, 0.8), **cycles):
    floor = ob("plane", (0, 0, 0), (40, 40, 2), tex("ShaderNodeTexChecker", (0.6, 0.55, 0.5), (0.25, 0.27, 0.3), 40, 0.5))
    key = {"type": "AREA", "location": [-4, -4, 6], "target": [0, 0, 0.5], "data": {"energy": 500, "shape": "SQUARE", "size": 1.5}}
    return {"size": SIZE, "samples": 64, "bounces": 12, "cycles": cycles, "world": list(world), "world_strength": 0.6, "camera": {"location": [0, -7.5, 3.0], "target": [0, 0, 0.7], "data": {"lens": 40}}, "lights": list(lights) or [key], "objects": [floor, *objects]}


def rows(make, n=6, gap=1.25):
    """Balls and rings on a grid."""
    r = random.Random(7)
    return [ob("torus" if (x + y) % 3 == 0 else "sphere", ((x - (n - 1) / 2) * gap, (y - 1) * gap, 0.5), (1, 1, 1), make(r), (60, 0, 40 * x) if (x + y) % 3 == 0 else (0, 0, 0)) for y in range(4) for x in range(n)]


def glass():
    return hard(rows(lambda r: p([r.uniform(0.6, 1) for _ in range(3)], r.choice([0.0, 0.0, 0.2]), **{"Transmission Weight": 1.0, "IOR": 1.45})))


def skin():
    return hard(rows(lambda r: p((0.8, r.uniform(0.35, 0.6), r.uniform(0.25, 0.45)), 0.45, **{"Subsurface Weight": 1.0, "Subsurface Radius": [1.0, 0.35, 0.2], "Subsurface Scale": 0.1})))


def patterns():
    """Every surface runs a node program with fine noise."""
    def make(r):
        fine = {"node": "ShaderNodeTexNoise", "output": "Color", "inputs": {"Scale": r.uniform(3, 9), "Detail": 8.0}}
        return {"inputs": {}, "textures": {"Base Color": fine, "Roughness": {**fine, "output": r.choice(["Fac", "Color"])}}}
    s = hard(rows(make))
    s["objects"][0]["material"] = make(random.Random(1))
    return s


def smoke():
    cloud = {"node": "ShaderNodeVolumePrincipled", "socket": "Volume", "inputs": {"Color": [0.8, 0.8, 0.85, 1]}, "textures": {"Density": {"node": "ShaderNodeTexNoise", "output": "Fac", "inputs": {"Scale": 6.0, "Detail": 3.0}}}}
    return hard([*rows(lambda r: p([r.uniform(0.1, 0.8) for _ in range(3)], 0.4)), ob("cube", (0, 0.5, 1.3), (8, 5, 2.4), cloud)], volume_bounces=2)


def leaves():
    """Rays pass through the holes of 600 cut-out cards."""
    r = random.Random(9)
    def card():
        return {"inputs": {"Base Color": [r.uniform(0.05, 0.2), r.uniform(0.25, 0.5), 0.06, 1], "Roughness": 0.6}, "textures": {"Alpha": {"node": "ShaderNodeTexChecker", "output": "Fac", "inputs": {"Scale": 8.0}}}}
    looks = [card() for _ in range(6)]
    return hard([ob("plane", (r.gauss(0, 1.8), r.gauss(0.5, 1.2), r.uniform(0.2, 3.2)), (0.7, 0.7, 2), r.choice(looks), [r.uniform(0, 180) for _ in range(3)]) for _ in range(600)])


def lamps():
    """300 small lamps."""
    r = random.Random(4)
    l = [{"type": "POINT", "location": [r.uniform(-5, 5), r.uniform(-3, 6), r.uniform(0.3, 2.5)], "data": {"energy": r.uniform(2, 14), "shadow_soft_size": 0.03, "color": [r.uniform(0.4, 1) for _ in range(3)]}} for _ in range(300)]
    return hard(rows(lambda r: p([r.uniform(0.2, 0.8) for _ in range(3)], r.uniform(0.15, 0.7))), l, (0.01, 0.01, 0.02))


still = json.load(open(f"{here}/still.json"))["still"]
s = {"still": still, "room": room(), "fog": fog(), "street": street()}
json.dump(s, open(f"{here}/speed.json", "w"))
print({k: len(v["objects"]) for k, v in s.items()})
json.dump({f.__name__: f() for f in (glass, skin, patterns, smoke, leaves, lamps)}, open(f"{here}/speed_hard.json", "w"))
