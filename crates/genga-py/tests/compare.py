"""Compares two dumps and lists the differences as text."""

import re

# where Genga is different on purpose or in the document's own defaults: (path, Blender, Genga)
KNOWN = [
    (r"\.inputs\.Subsurface Scale$", 0.005, 0.05),
    (r"^\.scene\.engine$", "BLENDER_EEVEE", "CYCLES"),
    (r"^\.scene\.samples$", 4096, 128),
    (r"\.view\[0\]$", None, None),
    # the cube of the start-up file has the whole picture on every side
    (r"\.uv\.UVMap\[0\]\[0\]$", 0.125, 0.0),
    (r"\.uv\.UVMap\[1\]\[0\]$", 0.875, 1.0),
]


def known(path, a, b):
    return any((x is None or x == a) and (y is None or y == b) and re.search(p, path) for p, x, y in KNOWN)


def expected(script):
    """What a script says about itself: `# differs: <where> <why>` lines, `# needs: <what>`."""
    d = re.findall(r"^# differs: (\S+)", script, re.M)
    n = re.findall(r"^# needs: (.+)", script, re.M)
    return d, n


def close(a, b, eps):
    return abs(a - b) <= eps * max(1.0, abs(a), abs(b))


def diff(a, b, path="", out=None, eps=2e-3):
    out = [] if out is None else out
    if len(out) > 400:
        return out
    if isinstance(a, dict) and isinstance(b, dict):
        for k in a:
            if k not in b:
                out.append(f"{path}.{k}: missing in Genga ({short(a[k])})")
            else:
                diff(a[k], b[k], f"{path}.{k}", out, eps)
        for k in b:
            if k not in a:
                out.append(f"{path}.{k}: only in Genga ({short(b[k])})")
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            out.append(f"{path}: {len(a)} items, Genga has {len(b)}: {short(a)} | {short(b)}")
        elif path.endswith(".co") and a and isinstance(a[0], list):
            points(a, b, path, out, eps)
        else:
            for i, (x, y) in enumerate(zip(a, b)):
                diff(x, y, f"{path}[{i}]", out, eps)
    elif isinstance(a, (int, float)) and isinstance(b, (int, float)) and not isinstance(a, bool) and not isinstance(b, bool):
        if not close(a, b, eps) and not known(path, a, b):
            out.append(f"{path}: {a} | {b}")
    elif a != b and not known(path, a, b):
        out.append(f"{path}: {short(a)} | {short(b)}")
    return out


def points(a, b, path, out, eps):
    """The same points; another order is reported as such."""
    if all(close(x, y, eps) for p, q in zip(a, b) for x, y in zip(p, q)):
        return
    left = list(b)
    for p in a:
        for i, q in enumerate(left):
            if all(close(x, y, eps) for x, y in zip(p, q)):
                del left[i]
                break
        else:
            out.append(f"{path}: Genga has no point at {p}, but {left[0] if left else 'nothing'}")
            return


def short(v):
    s = repr(v)
    return s if len(s) < 140 else s[:137] + "..."
