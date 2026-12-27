"""Vectors, matrices, quaternions, Euler angles and colours: the public interface of Blender's
`mathutils`, written from scratch for Genga.

Every class keeps its numbers in one slot (`_v`, or `_m` for matrices). Values that belong to
something (`ob.location`) are instances of small subclasses where that slot is a property that reads
and writes the owner, so `ob.location.x += 1` works and nothing goes stale."""

from math import acos, asin, atan2, cos, hypot, inf, pi, sin, sqrt
from itertools import product

__all__ = ("Color", "Euler", "Matrix", "Quaternion", "Vector", "bvhtree", "geometry", "interpolate", "kdtree", "noise")


def _floats(seq, what, sizes=None):
    v = getattr(seq, "_v", None)
    if v is None:
        try:
            v = [float(x) for x in seq]
        except (TypeError, ValueError):
            try:
                bad = next((x for x in seq if not _num(x)), None)
            except TypeError:
                bad = None
            raise TypeError(f"{what}: expected a sequence of numbers, got {type(seq).__name__}" + (f" with {bad!r}" if bad is not None else "")) from None
    else:
        v = v[:]
    if sizes and len(v) not in sizes:
        raise ValueError(f"{what}: expected {' or '.join(map(str, sizes))} numbers, got {len(v)}")
    return v


def _float(x):
    if isinstance(x, str):
        raise TypeError(f"expected a number, not {x!r}")
    return float(x)


def _num(x):
    return isinstance(x, (int, float)) or hasattr(x, "__float__") and not hasattr(x, "__len__")


class _Numbers:
    """What vectors, quaternions, Euler angles and colours share."""

    __slots__ = ("__weakref__",)
    is_frozen = False
    is_wrapped = False
    is_valid = True
    owner = None

    def __len__(self):
        return len(self._v)

    def __iter__(self):
        return iter(self._v)

    def __getitem__(self, i):
        r = self._v[i]
        return tuple(r) if isinstance(i, slice) else r

    def __setitem__(self, i, x):
        v = self._v
        if isinstance(i, slice):
            x = [_float(a) for a in x]
            if len(x) != len(v[i]):
                raise ValueError(f"{type(self).__name__}: cannot put {len(x)} values into {len(v[i])}")
            v[i] = x
        else:
            v[i] = _float(x)
        self._v = v

    def __eq__(self, o):
        w = getattr(o, "_v", None)
        if w is None or not isinstance(o, _KIND[type(self)] if type(self) in _KIND else type(self)):
            return NotImplemented
        v = self._v
        return len(v) == len(w) and all(a == b or abs(a - b) <= 1e-6 * max(abs(a), abs(b)) for a, b in zip(v, w))

    def __ne__(self, o):
        r = self.__eq__(o)
        return r if r is NotImplemented else not r

    def __hash__(self):
        return hash(tuple(self._v))

    def __copy__(self):
        return self.copy()

    def __deepcopy__(self, memo):
        return self.copy()

    def __reduce__(self):
        return (type(self.copy()), (tuple(self._v),))

    def freeze(self):
        return self


def _component(i, doc=None):
    def get(self):
        try:
            return self._v[i]
        except IndexError:
            raise _short(self, "xyzw"[i]) from None

    def put(self, x):
        v = self._v
        if i >= len(v):
            raise _short(self, "xyzw"[i])
        v[i] = _float(x)
        self._v = v

    return property(get, put, doc=doc)


def _short(v, names):
    return AttributeError(f"{type(v).__name__}.{names}: this one has only {len(v._v)} components")


def _swizzle(idx):
    name = "".join("xyzw"[i] for i in idx)
    top = max(idx)

    def get(self):
        v = self._v
        if top >= len(v):
            raise _short(self, name)
        return Vector([v[i] for i in idx])

    def put(self, x):
        v = self._v
        if top >= len(v):
            raise _short(self, name)
        x = [float(x)] * len(idx) if _num(x) else _floats(x, name)
        if len(x) != len(idx):
            raise AttributeError(f"Vector.{name} = ...: expected {len(idx)} numbers, got {len(x)}")
        for i, a in zip(idx, x):
            v[i] = a
        self._v = v

    return property(get, put)


# ---------------------------------------------------------------- Vector


def _vec3(x, y, z):
    r = Vector.__new__(Vector)
    r._v = [x, y, z]
    return r


class Vector(_Numbers):
    """Vector(seq=(0.0, 0.0, 0.0)): 2, 3, 4 or more numbers."""

    __slots__ = ("_v",)

    def __init__(self, seq=(0.0, 0.0, 0.0)):
        if type(seq) is list or type(seq) is tuple:
            try:
                self._v = v = [x + 0.0 for x in seq]
            except TypeError:
                self._v = v = _floats(seq, "Vector")
        else:
            self._v = v = _floats(seq, "Vector")
        if len(v) < 2:
            raise ValueError("Vector: needs at least 2 numbers")

    @classmethod
    def Fill(cls, size, fill=0.0):
        return cls([float(fill)] * size)

    @classmethod
    def Linspace(cls, start, stop, size):
        return cls([start + (stop - start) * i / (size - 1) for i in range(size)])

    @classmethod
    def Range(cls, start, stop=None, step=1):
        if stop is None:
            start, stop = 0, start
        return cls(list(range(int(start), int(stop), int(step))))

    @classmethod
    def Repeat(cls, vector, size):
        v = list(vector)
        return cls([v[i % len(v)] for i in range(size)])

    def __repr__(self):
        return f"Vector(({', '.join(map(repr, self._v))}))"

    def __str__(self):
        return f"<Vector ({', '.join('%.4f' % x for x in self._v)})>"

    # arithmetic
    def _same(self, o, op, error=AttributeError):
        if type(o) is Vector and len(o._v) == len(self._v):
            return o._v
        w = getattr(o, "_v", None)
        if w is None or not isinstance(o, Vector):
            raise error(f"Vector {op} {type(o).__name__}: both sides must be Vectors; write Vector((...)) around the other one")
        if len(w) != len(self._v):
            raise error(f"Vector {op}: the vectors have {len(self._v)} and {len(w)} components")
        return w

    # Three components are nearly all there is, so they skip the loops.
    def __add__(self, o):
        a = self._v
        b = self._same(o, "+")
        if len(a) == 3:
            return _vec3(a[0] + b[0], a[1] + b[1], a[2] + b[2])
        return Vector([a + b for a, b in zip(a, b)])

    def __sub__(self, o):
        a = self._v
        b = self._same(o, "-")
        if len(a) == 3:
            return _vec3(a[0] - b[0], a[1] - b[1], a[2] - b[2])
        return Vector([a - b for a, b in zip(a, b)])

    def __radd__(self, o):
        if o == 0:  # sum() starts with 0; Blender needs sum(vs, Vector())
            return self.copy()
        return NotImplemented

    def __iadd__(self, o):
        self._v = [a + b for a, b in zip(self._v, self._same(o, "+="))]
        return self

    def __isub__(self, o):
        self._v = [a - b for a, b in zip(self._v, self._same(o, "-="))]
        return self

    def __mul__(self, o):
        if type(o) is float or type(o) is int:
            a = self._v
            return _vec3(a[0] * o, a[1] * o, a[2] * o) if len(a) == 3 else Vector([x * o for x in a])
        if isinstance(o, Vector):
            return Vector([a * b for a, b in zip(self._v, self._same(o, "*", ValueError))])
        if isinstance(o, (Matrix, Quaternion)):
            raise TypeError("Vector * Matrix: use @ for matrix and quaternion products")
        try:
            o = float(o)
        except (TypeError, ValueError):
            return NotImplemented
        return Vector([a * o for a in self._v])

    __rmul__ = __mul__

    def __imul__(self, o):
        self._v = (self * o)._v
        return self

    def __truediv__(self, o):
        o = _float(o)
        if o == 0.0:
            raise ZeroDivisionError("Vector / 0")
        a = self._v
        if len(a) == 3:
            return _vec3(a[0] / o, a[1] / o, a[2] / o)
        return Vector([a / o for a in self._v])

    def __itruediv__(self, o):
        self._v = (self / o)._v
        return self

    def __neg__(self):
        return Vector([-a for a in self._v])

    def __pos__(self):
        return self.copy()

    def __matmul__(self, o):
        if isinstance(o, Vector):
            a, b = self._v, self._same(o, "@", ValueError)
            return a[0] * b[0] + a[1] * b[1] + a[2] * b[2] if len(a) == 3 else sum([x * y for x, y in zip(a, b)])
        if isinstance(o, Matrix):
            m, v = o._m, self._v
            if len(v) == 3 and len(m) == 4:
                v = v + [1.0]
            if len(v) != len(m):
                raise ValueError(f"Vector @ Matrix: {len(v)} components and {len(m)} rows")
            return Vector([sum(a * r[c] for a, r in zip(v, m)) for c in range(len(m[0]))][: len(self._v)])
        return NotImplemented

    def __lt__(self, o):
        return self.length < o.length

    def __le__(self, o):
        return self.length <= o.length

    def __gt__(self, o):
        return self.length > o.length

    def __ge__(self, o):
        return self.length >= o.length

    # measures
    @property
    def length(self):
        a = self._v
        return sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2]) if len(a) == 3 else sqrt(sum([x * x for x in a]))

    @length.setter
    def length(self, x):
        n = self.length
        if n:
            self._v = [a * x / n for a in self._v]

    magnitude = length

    @property
    def length_squared(self):
        return sum([a * a for a in self._v])

    def dot(self, o):
        a = self._v
        if type(o) is Vector and len(a) == 3 == len(o._v):
            b = o._v
            return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
        return sum([a * b for a, b in zip(self._v, _floats(o, "Vector.dot", (len(self._v),)))])

    def cross(self, o):
        a = self._v
        b = o._v if type(o) is Vector and len(o._v) == len(a) else _floats(o, "Vector.cross", (len(a),))
        if len(a) == 2:
            return a[0] * b[1] - a[1] * b[0]
        if len(a) != 3:
            raise ValueError("Vector.cross: only for 2D and 3D vectors")
        return _vec3(a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])

    def angle(self, o, fallback=None):
        o = o if type(o) is Vector else Vector(o)
        n = self.length * o.length
        if n == 0.0:
            if fallback is None:
                raise ValueError("Vector.angle(other): zero length vectors have no valid angle; pass a fallback")
            return fallback
        return acos(max(-1.0, min(1.0, self.dot(o) / n)))

    def angle_signed(self, o, fallback=None):
        a, b = self._v, _floats(o, "Vector.angle_signed", (2,))
        if not any(a) or not any(b):
            if fallback is None:
                raise ValueError("Vector.angle_signed(other): zero length vectors have no valid angle; pass a fallback")
            return fallback
        return atan2(a[1] * b[0] - a[0] * b[1], a[0] * b[0] + a[1] * b[1])

    # changed copies and in-place versions
    def copy(self):
        r = Vector.__new__(Vector)
        r._v = self._v[:]
        return r

    def normalized(self):
        n = self.length
        return self / n if n else Vector([0.0] * len(self._v))

    def normalize(self):
        self._v = self.normalized()._v

    def negate(self):
        self._v = [-a for a in self._v]

    def zero(self):
        self._v = [0.0] * len(self._v)

    def lerp(self, o, factor):
        return Vector([a + (b - a) * factor for a, b in zip(self._v, _floats(o, "Vector.lerp", (len(self._v),)))])

    def slerp(self, o, factor, fallback=None):
        a, b = self.normalized(), Vector(o).normalized()
        if not any(a) or not any(b):
            if fallback is None:
                raise ValueError("Vector.slerp(other): zero length vectors have no valid angle; pass a fallback")
            return Vector(fallback)
        t = acos(max(-1.0, min(1.0, a.dot(b))))
        s = sin(t)
        if s < 1e-6:
            if t < 1.0:
                return a.lerp(b, factor)
            if fallback is None:
                raise ValueError("Vector.slerp(other): opposite vectors have no unique rotation; pass a fallback")
            return Vector(fallback)
        return a * (sin((1 - factor) * t) / s) + b * (sin(factor * t) / s)

    def project(self, o):
        o = Vector(o)
        d = o.length_squared
        return o * (self.dot(o) / d) if d else Vector([0.0] * len(self._v))

    def reflect(self, mirror):
        n = Vector(mirror).normalized()
        return self - n * (2.0 * self.dot(n))

    def orthogonal(self):
        v = self._v
        if len(v) == 2:
            return Vector((-v[1], v[0]))
        x, y, z = v
        a = [abs(x), abs(y), abs(z)]
        big = a.index(max(a))
        if big == 0:
            return Vector((-y - z, x, x))
        if big == 1:
            return Vector((y, -x - z, y))
        return Vector((z, z, -x - y))

    def rotate(self, other):
        self._v = (_rotation(other, "Vector.rotate") @ self)._v

    def rotation_difference(self, o):
        a, b = self.normalized(), Vector(o).normalized()
        axis = a.cross(b)
        d = a.dot(b)
        if d < -0.999999:
            ax = a.orthogonal().normalized()
            return Quaternion((0.0, ax.x, ax.y, ax.z))
        q = Quaternion((1.0 + d, axis.x, axis.y, axis.z))
        q.normalize()
        return q

    def resize(self, size):
        self._v = (self._v + [0.0] * size)[:size]

    def resized(self, size):
        return Vector((self._v + [0.0] * size)[:size])

    def resize_2d(self):
        self.resize(2)

    def resize_3d(self):
        self.resize(3)

    def resize_4d(self):
        self._v = self.to_4d()._v

    def to_2d(self):
        return Vector(self._v[:2])

    def to_3d(self):
        return Vector((self._v + [0.0])[:3])

    def to_4d(self):
        v = self._v
        return Vector(v[:4] if len(v) >= 4 else (v + [0.0])[:3] + [1.0])

    def to_tuple(self, precision=None):
        return tuple(self._v) if precision is None else tuple([round(x, precision) for x in self._v])

    def to_track_quat(self, track="Z", up="Y"):
        t, u = _axis_vec(track, "track"), _axis_vec(up, "up", signs=False)
        if track == up:
            raise ValueError("Vector.to_track_quat(track, up): track and up must be different axes")
        if not any(self._v):
            return Quaternion()
        d = self.normalized()
        if track[-1] == up:
            return t.rotation_difference(d)
        if abs(d.x) + abs(d.y) < 1e-6:
            # straight up or down there is no natural "up" left: Blender's choices
            if (track, up) == ("-Z", "Y") and d.z < 0.0:
                return Quaternion()
            w, x, y, z = _VERTICAL[track[-1] + up]
            return Quaternion((w, x, y, z) if (d.z > 0.0) == (len(track) == 1) else (w, x, -y, -z) if track[-1] == "X" else (w, -x, y, -z) if track[-1] == "Y" else (0.0, 1.0, 1.0, 0.0) if up == "X" else (0.0, 0.0, 1.0, 0.0)).normalized()
        side = d.cross(Vector((0.0, 0.0, 1.0))).normalized()
        return _from_axes((t.cross(u), t, u), (side, d, side.cross(d))).to_quaternion()


# rotations for a direction along +Z: track axis + up axis
_VERTICAL = {"XY": (1, 1, -1, 1), "XZ": (1, 0, -1, 0), "YX": (1, 1, -1, -1), "YZ": (1, 1, 0, 0), "ZX": (0, 0, 0, 1), "ZY": (0, 0, 0, 1)}

for _names in ("xyzw",):
    for _i, _n in enumerate(_names):
        setattr(Vector, _n, _component(_i))
    for _k in (2, 3, 4):
        for _idx in product(range(4), repeat=_k):
            setattr(Vector, "".join(_names[i] for i in _idx), _swizzle(_idx))


def _axis_vec(name, what, signs=True):
    n = str(name).upper()
    s = -1.0 if n.startswith("-") else 1.0
    n = n.lstrip("-")
    if n not in ("X", "Y", "Z") or (s < 0 and not signs):
        raise ValueError(f"Vector.to_track_quat(): {what} must be one of 'X', 'Y', 'Z'" + (", '-X', '-Y', '-Z'" if signs else ""))
    return Vector([s if a == n else 0.0 for a in "XYZ"])


def _from_axes(a, b):
    """The rotation matrix that takes the axes `a` (orthonormal) to `b`."""
    return Matrix([[sum(b[k][r] * a[k][c] for k in range(3)) for c in range(3)] for r in range(3)])


def _rotation(o, what):
    if isinstance(o, Matrix):
        return o.to_3x3()
    if isinstance(o, (Quaternion, Euler)):
        return o.to_matrix()
    raise TypeError(f"{what}(other): expected an Euler, a Quaternion or a Matrix, got {type(o).__name__}")


# ---------------------------------------------------------------- Matrix


class _Row(Vector):
    """A row of a matrix; changing it changes the matrix."""

    __slots__ = ("_o", "_i")
    is_wrapped = True

    def __init__(self, o, i):
        self._o = o
        self._i = i

    @property
    def _v(self):
        return self._o._m[self._i]

    @_v.setter
    def _v(self, v):
        m = self._o._m
        m[self._i] = list(v)
        self._o._m = m


class _Col(_Row):
    __slots__ = ("_n",)

    def __init__(self, o, i, n):
        self._o = o
        self._i = i
        self._n = n

    @property
    def _v(self):
        i = self._i
        return [r[i] for r in self._o._m[: self._n]]

    @_v.setter
    def _v(self, v):
        m = self._o._m
        for r, x in zip(m, v):
            r[self._i] = x
        self._o._m = m


for _c in (_Row, _Col):
    _c.__name__ = _c.__qualname__ = "Vector"


class _Access:
    __slots__ = ("_o", "_c")

    def __init__(self, o, c):
        self._o = o
        self._c = c

    def __len__(self):
        m = self._o._m
        return len(m[0]) if self._c else len(m)

    def __getitem__(self, i):
        n = len(self)
        if isinstance(i, slice):
            return tuple(self[k] for k in range(*i.indices(n)))
        if not -n <= i < n:
            raise IndexError("Matrix: column index out of range" if self._c else "Matrix: row index out of range")
        i %= n
        return _Col(self._o, i, len(self._o._m)) if self._c else _Row(self._o, i)

    def __setitem__(self, i, v):
        if isinstance(i, slice):
            for k, x in zip(range(*i.indices(len(self))), v):
                self[k] = x
        else:
            t = self[i]
            t._v = _floats(v, "Matrix", (len(t),))

    def __iter__(self):
        return (self[i] for i in range(len(self)))


def _mul(a, b):
    cols = list(zip(*b))
    return [[sum([x * y for x, y in zip(r, c)]) for c in cols] for r in a]


class Matrix:
    """Matrix(rows): 2x2 to 4x4, rows first; Matrix() is the 4x4 identity."""

    __slots__ = ("_m", "__weakref__")
    is_frozen = False
    is_wrapped = False
    is_valid = True
    owner = None

    def __init__(self, rows=None):
        if rows is None:
            self._m = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]]
            return
        m = getattr(rows, "_m", None)
        if m is None:
            try:
                m = [_floats(r, "Matrix") for r in rows]
            except TypeError:
                raise TypeError(f"Matrix(): expected a sequence of rows like ((1, 0, 0), (0, 1, 0), (0, 0, 1)), got {rows!r}") from None
            if not 2 <= len(m) <= 4 or any(len(r) != len(m[0]) for r in m) or not 2 <= len(m[0]) <= 4:
                raise ValueError("Matrix(): needs 2 to 4 rows of the same length (2 to 4 numbers)")
            self._m = m
        else:
            self._m = [r[:] for r in m]

    # constructors
    @classmethod
    def Identity(cls, size=4):
        return cls([[1.0 if r == c else 0.0 for c in range(size)] for r in range(size)])

    @classmethod
    def Diagonal(cls, vector):
        v = list(vector)
        return cls([[v[r] if r == c else 0.0 for c in range(len(v))] for r in range(len(v))])

    @classmethod
    def Translation(cls, vector):
        x, y, z = list(vector)[:3]
        return cls(((1, 0, 0, x), (0, 1, 0, y), (0, 0, 1, z), (0, 0, 0, 1)))

    @classmethod
    def Rotation(cls, angle, size, axis=None):
        c, s = cos(angle), sin(angle)
        if size == 2:
            return cls(((c, -s), (s, c)))
        if size not in (3, 4):
            raise ValueError("Matrix.Rotation(angle, size, axis): size must be 2, 3 or 4")
        if axis is None:
            raise ValueError("Matrix.Rotation(angle, size, axis): 3x3 and 4x4 rotations need an axis: 'X', 'Y', 'Z' or a Vector")
        if isinstance(axis, str):
            if axis not in ("X", "Y", "Z"):
                raise ValueError(f"Matrix.Rotation(angle, size, axis): axis must be 'X', 'Y', 'Z' or a Vector, not {axis!r}")
            axis = _axis_vec(axis, "axis")
        m = Quaternion(axis, angle).to_matrix()
        return m.to_4x4() if size == 4 else m

    @classmethod
    def Scale(cls, factor, size, axis=None):
        if axis is None:
            m = cls.Identity(size)
            for i in range(min(size, 3)):
                m._m[i][i] = float(factor)
            return m
        n = Vector(axis).normalized()
        k = min(size, 3)
        m = cls.Identity(size)
        for r in range(k):
            for c in range(k):
                m._m[r][c] += (factor - 1.0) * n[r] * n[c]
        return m

    @classmethod
    def Shear(cls, plane, size, factor):
        m = cls.Identity(size)
        if size == 2:
            if plane == "X":
                m._m[0][1] = float(factor)
            else:
                m._m[1][0] = float(factor)
            return m
        f = [float(x) for x in factor]
        if plane == "XY":
            m._m[0][2], m._m[1][2] = f
        elif plane == "XZ":
            m._m[0][1], m._m[2][1] = f
        elif plane == "YZ":
            m._m[1][0], m._m[2][0] = f
        else:
            raise ValueError("Matrix.Shear(plane, size, factor): plane must be 'XY', 'XZ' or 'YZ'")
        return m

    @classmethod
    def OrthoProjection(cls, axis, size):
        m = cls.Identity(size)
        if isinstance(axis, str):
            for i, a in enumerate("XYZ"[:min(size, 3)]):
                if a not in axis:
                    m._m[i][i] = 0.0
            return m
        n = Vector(axis).normalized()
        for r in range(len(n)):
            for c in range(len(n)):
                m._m[r][c] -= n[r] * n[c]
        return m

    @classmethod
    def LocRotScale(cls, location, rotation, scale):
        r = cls.Identity(3) if rotation is None else rotation.to_3x3() if isinstance(rotation, Matrix) else rotation.to_matrix()
        s = (1.0, 1.0, 1.0) if scale is None else scale
        t = (0.0, 0.0, 0.0) if location is None else location
        return cls([[r._m[i][0] * s[0], r._m[i][1] * s[1], r._m[i][2] * s[2], t[i]] for i in range(3)] + [[0.0, 0.0, 0.0, 1.0]])

    # access
    row = property(lambda self: _Access(self, False))
    col = property(lambda self: _Access(self, True))

    def __len__(self):
        return len(self._m)

    def __getitem__(self, i):
        return _Access(self, False)[i]

    def __setitem__(self, i, v):
        _Access(self, False)[i] = v

    def __iter__(self):
        return iter(_Access(self, False))

    def __repr__(self):
        rows = ",\n        ".join(f"({', '.join(map(repr, r))})" for r in self._m)
        return f"Matrix(({rows}))"

    def __str__(self):
        w = [max(len("%.4f" % x) for x in c) for c in zip(*self._m)]
        rows = "\n            ".join("(" + ", ".join(("%.4f" % x).rjust(k) for x, k in zip(r, w)) + ")" for r in self._m)
        return f"<Matrix {len(self._m)}x{len(self._m[0])} {rows}>"

    def __eq__(self, o):
        if not isinstance(o, Matrix):
            return NotImplemented
        a, b = self._m, o._m
        return len(a) == len(b) and len(a[0]) == len(b[0]) and all(abs(x - y) <= 1e-6 * max(1.0, abs(x), abs(y)) for r, s in zip(a, b) for x, y in zip(r, s))

    def __hash__(self):
        return hash(tuple(map(tuple, self._m)))

    def __copy__(self):
        return self.copy()

    def __deepcopy__(self, memo):
        return self.copy()

    def __reduce__(self):
        return (Matrix, (tuple(map(tuple, self._m)),))

    @property
    def translation(self):
        if len(self._m) < 3 or len(self._m[0]) < 4:
            raise AttributeError("Matrix.translation: only 4x4 matrices have one")
        return _Col(self, 3, 3)

    @translation.setter
    def translation(self, v):
        _Col(self, 3, 3)._v = _floats(v, "Matrix.translation", (3,))

    # arithmetic
    def __matmul__(self, o):
        m = self._m
        if isinstance(o, Matrix):
            if len(m[0]) != len(o._m):
                raise ValueError(f"Matrix @ Matrix: {len(m)}x{len(m[0])} and {len(o._m)}x{len(o._m[0])} do not fit; use .to_3x3() or .to_4x4()")
            return _matrix(_mul(m, o._m))
        if isinstance(o, Vector):
            v = o._v
            n = len(v)
            if n == 3:
                x, y, z = v
                if len(m[0]) == 4:
                    a, b, c = m[0], m[1], m[2]
                    return _vec3(a[0] * x + a[1] * y + a[2] * z + a[3], b[0] * x + b[1] * y + b[2] * z + b[3], c[0] * x + c[1] * y + c[2] * z + c[3])
                if len(m[0]) == 3 == len(m):
                    a, b, c = m
                    return _vec3(a[0] * x + a[1] * y + a[2] * z, b[0] * x + b[1] * y + b[2] * z, c[0] * x + c[1] * y + c[2] * z)
            if n != len(m[0]):
                raise ValueError(f"Matrix @ Vector: a {len(m)}x{len(m[0])} matrix and {n} components do not fit")
            return Vector([sum([a * b for a, b in zip(r, v)]) for r in m])
        return NotImplemented

    def __imatmul__(self, o):
        self._m = (self @ o)._m
        return self

    def __mul__(self, o):
        if isinstance(o, Matrix):
            return _matrix([[a * b for a, b in zip(r, s)] for r, s in zip(self._m, o._m)])
        if isinstance(o, Vector):
            raise TypeError("Matrix * Vector: use @ (since Blender 2.80)")
        if not _num(o):
            return NotImplemented
        return _matrix([[a * o for a in r] for r in self._m])

    __rmul__ = __mul__

    def __add__(self, o):
        if not isinstance(o, Matrix):
            return NotImplemented
        return _matrix([[a + b for a, b in zip(r, s)] for r, s in zip(self._m, o._m)])

    def __sub__(self, o):
        if not isinstance(o, Matrix):
            return NotImplemented
        return _matrix([[a - b for a, b in zip(r, s)] for r, s in zip(self._m, o._m)])

    def __neg__(self):
        return self * -1.0

    # properties of the whole
    def determinant(self):
        m = self._m
        if len(m) != len(m[0]):
            raise ValueError("Matrix.determinant: only for square matrices")
        return _det(m)

    @property
    def is_negative(self):
        return _det([r[:3] for r in self._m[:3]]) < 0.0

    @property
    def is_identity(self):
        return self == Matrix.Identity(len(self._m))

    @property
    def is_orthogonal_axis_vectors(self):
        c = [Vector(x) for x in zip(*[r[:3] for r in self._m[:3]])]
        return all(abs(c[i].dot(c[j])) < 1e-4 for i in range(len(c)) for j in range(i))

    @property
    def is_orthogonal(self):
        return self.is_orthogonal_axis_vectors and all(abs(sum(x * x for x in c) - 1.0) < 1e-4 for c in zip(*[r[:3] for r in self._m[:3]]))

    @property
    def median_scale(self):
        return sqrt(sum(x * x for r in self._m[:3] for x in r[:3]) / 3.0)

    # copies
    def copy(self):
        return Matrix(self)

    def identity(self):
        self._m = Matrix.Identity(len(self._m))._m

    def zero(self):
        self._m = [[0.0] * len(r) for r in self._m]

    def transposed(self):
        return _matrix([list(c) for c in zip(*self._m)])

    def transpose(self):
        self._m = self.transposed()._m

    def adjugated(self):
        m = self._m
        n = len(m)
        return _matrix([[(-1.0 if (r + c) & 1 else 1.0) * _det([[m[i][j] for j in range(n) if j != r] for i in range(n) if i != c]) for c in range(n)] for r in range(n)])

    def adjugate(self):
        self._m = self.adjugated()._m

    def inverted(self, *fallback):
        m = self._m
        if len(m) != len(m[0]):
            raise ValueError("Matrix.inverted(ed): only square matrices can be inverted")
        r = _invert(m)
        if r is None:
            if fallback:
                return fallback[0]
            raise ValueError("Matrix.invert(ed): matrix does not have an inverse (a scale of 0?); use inverted_safe()")
        return _matrix(r)

    def invert(self, *fallback):
        r = self.inverted(*fallback)
        if r is not None:
            self._m = r._m

    def inverted_safe(self):
        r = _invert(self._m)
        if r is None:
            n = len(self._m)
            r = _invert([[x + (1e-8 if i == j else 0.0) for j, x in enumerate(row)] for i, row in enumerate(self._m)]) or Matrix.Identity(n)._m
        return _matrix(r)

    def invert_safe(self):
        self._m = self.inverted_safe()._m

    def normalized(self):
        m = [r[:] for r in self._m]
        for c in range(min(3, len(m[0]))):
            n = sqrt(sum(m[r][c] ** 2 for r in range(min(3, len(m))))) or 1.0
            for r in range(min(3, len(m))):
                m[r][c] /= n
        return _matrix(m)

    def normalize(self):
        self._m = self.normalized()._m

    def to_2x2(self):
        return _matrix([r[:2] for r in self._m[:2]])

    def to_3x3(self):
        m = [(r + [0.0])[:3] for r in self._m[:3]]
        return _matrix(m if len(m) == 3 else m + [[0.0, 0.0, 1.0]])

    def to_4x4(self):
        n = len(self._m)
        m = [(r + [0.0] * 4)[:4] for r in self._m[:4]]
        return _matrix(m + [[1.0 if i == j else 0.0 for j in range(4)] for i in range(n, 4)])

    def resize_4x4(self):
        self._m = self.to_4x4()._m

    # parts
    def to_translation(self):
        return Vector([r[3] for r in self._m[:3]])

    def to_scale(self):
        s = [sqrt(sum(x * x for x in c)) for c in zip(*[r[:3] for r in self._m[:3]])]
        return Vector([-x for x in s] if self.is_negative else s)

    def _pure(self, unmirror=True):
        """3x3 rotation without scale (and mirroring)."""
        m = self.to_3x3()
        k = -1.0 if unmirror and _det(m._m) < 0.0 else 1.0
        for c in range(3):
            n = k * sqrt(sum(m._m[r][c] ** 2 for r in range(3)))
            for r in range(3):
                m._m[r][c] = m._m[r][c] / n if n else (1.0 if r == c else 0.0)
        return m

    def to_quaternion(self):
        m = self._pure()._m
        t = m[0][0] + m[1][1] + m[2][2]
        if t > 0.0:
            s = sqrt(t + 1.0) * 2.0
            q = (0.25 * s, (m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s)
        else:
            i = max(range(3), key=lambda k: m[k][k])
            j, k = (i + 1) % 3, (i + 2) % 3
            s = sqrt(max(1.0 + m[i][i] - m[j][j] - m[k][k], 1e-20)) * 2.0
            q = [(m[k][j] - m[j][k]) / s, 0.0, 0.0, 0.0]
            q[1 + i], q[1 + j], q[1 + k] = 0.25 * s, (m[j][i] + m[i][j]) / s, (m[k][i] + m[i][k]) / s
            if q[0] < 0.0:
                q = [-x for x in q]
        r = Quaternion(q)
        r.normalize()
        return r

    def to_euler(self, order="XYZ", euler_compat=None):
        return _to_euler(self._pure(False)._m, order, euler_compat)

    def decompose(self):
        return self.to_translation(), self.to_quaternion(), self.to_scale()

    def rotate(self, other):
        r = _rotation(other, "Matrix.rotate")
        if len(self._m) == 4:
            r = r.to_4x4()
            t = self.to_translation()
            m = r @ self
            m.translation = t
            self._m = m._m
        else:
            self._m = (r @ self)._m

    def lerp(self, other, factor):
        if len(self._m) == 4:
            (l0, r0, s0), (l1, r1, s1) = self.decompose(), other.decompose()
            return Matrix.LocRotScale(l0.lerp(l1, factor), r0.slerp(r1, factor), s0.lerp(s1, factor))
        r = self.to_quaternion().slerp(other.to_quaternion(), factor)
        return Matrix.LocRotScale(None, r, self.to_scale().lerp(other.to_scale(), factor)).to_3x3()

    def freeze(self):
        return self


def _matrix(m):
    r = Matrix.__new__(Matrix)
    r._m = m
    return r


def _det(m):
    if len(m) == 1:
        return m[0][0]
    if len(m) == 2:
        return m[0][0] * m[1][1] - m[0][1] * m[1][0]
    if len(m) == 3:
        a, b, c = m
        return a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
    return sum((-1.0 if c & 1 else 1.0) * m[0][c] * _det([r[:c] + r[c + 1 :] for r in m[1:]]) for c in range(4))


def _invert(m):
    n = len(m)
    a = [r[:] + [1.0 if i == j else 0.0 for j in range(n)] for i, r in enumerate(m)]
    for c in range(n):
        p = max(range(c, n), key=lambda r: abs(a[r][c]))
        if abs(a[p][c]) < 1e-14:
            return None
        a[c], a[p] = a[p], a[c]
        d = a[c][c]
        a[c] = pr = [x / d for x in a[c]]
        for r in range(n):
            f = a[r][c]
            if r != c and f:
                a[r] = [x - f * y for x, y in zip(a[r], pr)]
    return [r[n:] for r in a]


# ---------------------------------------------------------------- Quaternion


class Quaternion(_Numbers):
    """Quaternion((w, x, y, z)) or Quaternion(axis, angle)."""

    __slots__ = ("_v",)

    def __init__(self, seq=(1.0, 0.0, 0.0, 0.0), angle=None):
        if angle is None:
            v = _floats(seq, "Quaternion", (3, 4))
            if len(v) == 3:  # exponential map
                a = sqrt(sum(x * x for x in v))
                self._v = Quaternion(v, a)._v if a > 1e-12 else [1.0, 0.0, 0.0, 0.0]
            else:
                self._v = v
            return
        if _num(seq):
            seq, angle = angle, seq
        ax = Vector(_floats(seq, "Quaternion axis", (3,))).normalized()._v
        s = sin(angle * 0.5)
        self._v = [cos(angle * 0.5), ax[0] * s, ax[1] * s, ax[2] * s] if any(ax) else [1.0, 0.0, 0.0, 0.0]

    def __repr__(self):
        return f"Quaternion(({', '.join(map(repr, self._v))}))"

    def __str__(self):
        return "<Quaternion (w=%.4f, x=%.4f, y=%.4f, z=%.4f)>" % tuple(self._v)

    def __matmul__(self, o):
        if isinstance(o, Quaternion):
            a, b, c, d = self._v
            e, f, g, h = o._v
            return _quat([a * e - b * f - c * g - d * h, a * f + b * e + c * h - d * g, a * g - b * h + c * e + d * f, a * h + b * g - c * f + d * e])
        if isinstance(o, Vector):
            return self.to_matrix() @ o
        return NotImplemented

    cross = __matmul__

    def __imatmul__(self, o):
        self._v = (self @ o)._v
        return self

    def __mul__(self, o):
        if isinstance(o, Quaternion):
            return _quat([a * b for a, b in zip(self._v, o._v)])
        if isinstance(o, Vector):
            raise TypeError("Quaternion * Vector: use @ (since Blender 2.80)")
        if not _num(o):
            return NotImplemented
        return _quat([a * o for a in self._v])

    __rmul__ = __mul__

    def __add__(self, o):
        return _quat([a + b for a, b in zip(self._v, _floats(o, "Quaternion +", (4,)))])

    def __sub__(self, o):
        return _quat([a - b for a, b in zip(self._v, _floats(o, "Quaternion -", (4,)))])

    def __neg__(self):
        return _quat([-a for a in self._v])

    @property
    def magnitude(self):
        return sqrt(sum(a * a for a in self._v))

    @property
    def angle(self):
        w, x, y, z = self._v
        return 2.0 * atan2(sqrt(x * x + y * y + z * z), w)

    @angle.setter
    def angle(self, a):
        self._v = Quaternion(self.axis, a)._v

    @property
    def axis(self):
        v = Vector(self._v[1:])
        return v.normalized() if any(v) else Vector((1.0, 0.0, 0.0))

    @axis.setter
    def axis(self, a):
        self._v = Quaternion(a, self.angle)._v

    def copy(self):
        return _quat(self._v[:])

    def identity(self):
        self._v = [1.0, 0.0, 0.0, 0.0]

    def negate(self):
        self._v = [-a for a in self._v]

    def conjugated(self):
        w, x, y, z = self._v
        return _quat([w, -x, -y, -z])

    def conjugate(self):
        self._v = self.conjugated()._v

    def inverted(self):
        n = sum(a * a for a in self._v) or 1.0
        w, x, y, z = self._v
        return _quat([w / n, -x / n, -y / n, -z / n])

    def invert(self):
        self._v = self.inverted()._v

    def normalized(self):
        n = self.magnitude
        return _quat([a / n for a in self._v] if n else [1.0, 0.0, 0.0, 0.0])

    def normalize(self):
        self._v = self.normalized()._v

    def dot(self, o):
        return sum(a * b for a, b in zip(self._v, _floats(o, "Quaternion.dot", (4,))))

    def rotation_difference(self, o):
        return self.inverted() @ Quaternion(o)

    def slerp(self, o, factor):
        a, b = self._v, _floats(o, "Quaternion.slerp", (4,))
        d = sum(x * y for x, y in zip(a, b))
        if d < 0.0:
            a, d = [-x for x in a], -d
        if d > 1.0 - 1e-6:
            p, q = 1.0 - factor, factor
        else:
            t = acos(d)
            p, q = sin((1.0 - factor) * t) / sin(t), sin(factor * t) / sin(t)
        return _quat([x * p + y * q for x, y in zip(a, b)])

    def rotate(self, other):
        self._v = (_rotation(other, "Quaternion.rotate").to_quaternion() @ self)._v

    def make_compatible(self, other):
        if self.dot(other) < 0.0:
            self.negate()

    def to_matrix(self):
        w, x, y, z = self.normalized()._v
        return _matrix([
            [1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - w * z), 2.0 * (x * z + w * y)],
            [2.0 * (x * y + w * z), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - w * x)],
            [2.0 * (x * z - w * y), 2.0 * (y * z + w * x), 1.0 - 2.0 * (x * x + y * y)],
        ])

    def to_euler(self, order="XYZ", euler_compat=None):
        return _to_euler(self.to_matrix()._m, order, euler_compat)

    def to_axis_angle(self):
        q = self.normalized()
        return q.axis, q.angle

    def to_exponential_map(self):
        a, t = self.to_axis_angle()
        return a * (t - 2.0 * pi if t > pi else t)

    def to_swing_twist(self, axis):
        i = "XYZ".index(axis)
        q = self.normalized()
        t = [q._v[0], 0.0, 0.0, 0.0]
        t[1 + i] = q._v[1 + i]
        twist = _quat(t).normalized()
        return q @ twist.conjugated(), 2.0 * atan2(t[1 + i], t[0])


def _quat(v):
    r = Quaternion.__new__(Quaternion)
    r._v = v
    return r


for _i, _n in enumerate("wxyz"):
    setattr(Quaternion, _n, _component(_i))


# ---------------------------------------------------------------- Euler

_ORDERS = {"XYZ": (0, 1, 2), "XZY": (0, 2, 1), "YXZ": (1, 0, 2), "YZX": (1, 2, 0), "ZXY": (2, 0, 1), "ZYX": (2, 1, 0)}


def _order(o):
    if o not in _ORDERS:
        raise ValueError(f"Euler order must be one of {', '.join(map(repr, _ORDERS))}, not {o!r}")
    return o


def _to_euler(m, order, compat):
    i, j, k = _ORDERS[_order(order)]
    cy = hypot(m[i][i], m[j][i])
    if cy > 1e-6:
        a = (atan2(m[k][j], m[k][k]), atan2(-m[k][i], cy), atan2(m[j][i], m[i][i]))
        b = (atan2(-m[k][j], -m[k][k]), atan2(-m[k][i], -cy), atan2(-m[j][i], -m[i][i]))
    else:
        a = b = (atan2(-m[j][k], m[j][j]), atan2(-m[k][i], cy), 0.0)
    out = []
    for s in (a, b):
        e = [0.0] * 3
        for axis, x in zip((i, j, k), s):
            e[axis] = x if (j - i) % 3 == 1 else -x
        if compat is not None:
            e = [x + round((c - x) / (2.0 * pi)) * 2.0 * pi for x, c in zip(e, compat)]
        out.append(e)
    near = compat if compat is not None else (0.0, 0.0, 0.0)
    d = [sum(abs(x - c) for x, c in zip(e, near)) for e in out]
    r = Euler.__new__(Euler)
    r._v = out[1] if d[1] < d[0] - 1e-6 else out[0]
    r.order = order
    return r


class Euler(_Numbers):
    """Euler((x, y, z), order='XYZ'), radians."""

    __slots__ = ("_v", "_order_")

    def __init__(self, angles=(0.0, 0.0, 0.0), order="XYZ"):
        self._v = _floats(angles, "Euler", (3,))
        self._order_ = _order(order)

    @property
    def order(self):
        return self._order_

    @order.setter
    def order(self, o):
        self._order_ = _order(o)

    def __repr__(self):
        return f"Euler(({', '.join(map(repr, self._v))}), {self.order!r})"

    def __str__(self):
        return "<Euler (x=%.4f, y=%.4f, z=%.4f), order=%r>" % (*self._v, self.order)

    def __reduce__(self):
        return (Euler, (tuple(self._v), self.order))

    def copy(self):
        return Euler(self._v, self.order)

    def zero(self):
        self._v = [0.0, 0.0, 0.0]

    def to_matrix(self):
        x, y, z = self._v
        cx, sx, cy, sy, cz, sz = cos(x), sin(x), cos(y), sin(y), cos(z), sin(z)
        if self.order == "XYZ":
            return _matrix([[cy * cz, sx * sy * cz - cx * sz, cx * sy * cz + sx * sz], [cy * sz, sx * sy * sz + cx * cz, cx * sy * sz - sx * cz], [-sy, sx * cy, cx * cy]])
        r = ([[1.0, 0.0, 0.0], [0.0, cx, -sx], [0.0, sx, cx]], [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]], [[cz, -sz, 0.0], [sz, cz, 0.0], [0.0, 0.0, 1.0]])
        i, j, k = _ORDERS[self.order]
        return _matrix(_mul(r[k], _mul(r[j], r[i])))

    def to_quaternion(self):
        q = None
        for i in _ORDERS[self.order]:
            h = self._v[i] * 0.5
            t = [cos(h), 0.0, 0.0, 0.0]
            t[1 + i] = sin(h)
            q = _quat(t) if q is None else _quat(t) @ q
        return q

    def rotate(self, other):
        self._v = (_rotation(other, "Euler.rotate") @ self.to_matrix()).to_euler(self.order, self)._v

    def rotate_axis(self, axis, angle):
        r = Matrix.Rotation(angle, 3, axis)
        self._v = (self.to_matrix() @ r).to_euler(self.order, self)._v

    def make_compatible(self, other):
        self._v = self.to_matrix().to_euler(self.order, other)._v


for _i, _n in enumerate("xyz"):
    setattr(Euler, _n, _component(_i))


# ---------------------------------------------------------------- Color


def _to_srgb(c):
    return c * 12.92 if c <= 0.0031308 else 1.055 * c ** (1 / 2.4) - 0.055


def _to_linear(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


class Color(_Numbers):
    """Color((r, g, b)), linear unless you say otherwise."""

    __slots__ = ("_v",)

    def __init__(self, rgb=(0.0, 0.0, 0.0)):
        self._v = _floats(rgb, "Color", (3,))

    def __repr__(self):
        return f"Color(({', '.join(map(repr, self._v))}))"

    def __str__(self):
        return "<Color (r=%.4f, g=%.4f, b=%.4f)>" % tuple(self._v)

    def copy(self):
        return Color(self._v)

    def __add__(self, o):
        return Color([a + b for a, b in zip(self._v, _floats(o, "Color +", (3,)))])

    def __sub__(self, o):
        return Color([a - b for a, b in zip(self._v, _floats(o, "Color -", (3,)))])

    def __mul__(self, o):
        return Color([a * o for a in self._v]) if _num(o) else NotImplemented

    __rmul__ = __mul__

    def __truediv__(self, o):
        return Color([a / o for a in self._v])

    def __neg__(self):
        return Color([-a for a in self._v])

    @property
    def hsv(self):
        r, g, b = self._v
        hi, lo = max(r, g, b), min(r, g, b)
        d = hi - lo
        if d == 0.0:
            return (0.0, 0.0, hi)
        h = (g - b) / d if hi == r else 2.0 + (b - r) / d if hi == g else 4.0 + (r - g) / d
        return ((h / 6.0) % 1.0, d / hi if hi else 0.0, hi)

    @hsv.setter
    def hsv(self, c):
        h, s, v = c
        f = [abs((h * 6.0 + k) % 6.0 - 3.0) - 1.0 for k in (0.0, 4.0, 2.0)]
        self._v = [v * (1.0 + s * (min(1.0, max(0.0, x)) - 1.0)) for x in f]

    def _hsv(i):
        def put(self, x):
            c = list(self.hsv)
            c[i] = min(1.0, max(0.0, x))
            self.hsv = c

        return property(lambda self: self.hsv[i], put)

    h, s, v = _hsv(0), _hsv(1), _hsv(2)
    del _hsv

    def from_scene_linear_to_srgb(self):
        return Color([_to_srgb(c) for c in self._v])

    def from_srgb_to_scene_linear(self):
        return Color([_to_linear(c) for c in self._v])

    from_scene_linear_to_rec709_linear = from_rec709_linear_to_scene_linear = copy


for _i, _n in enumerate("rgb"):
    setattr(Color, _n, _component(_i))

# what live subclasses compare equal to
_KIND = {}


def _live(base, get, put, name=None):
    """A subclass of `base` whose numbers live elsewhere: `get(owner)` and `put(owner, numbers)`."""

    class Live(base):
        __slots__ = ("_o",)
        is_wrapped = True
        owner = property(lambda self: self._o)

        def __init__(self, o):
            self._o = o

    setattr(Live, "_m" if base is Matrix else "_v", property(lambda self: get(self._o), lambda self, v: put(self._o, v)))
    Live.__name__ = Live.__qualname__ = name or base.__name__
    _KIND[Live] = base
    return Live


_KIND[_Row] = _KIND[_Col] = Vector

from . import bvhtree, geometry, interpolate, kdtree, noise  # noqa: E402
