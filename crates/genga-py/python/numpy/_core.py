"""The array and its functions. Names like `sum` are Python's own in here; the package renames the
ones of NumPy (`_sum`...)."""

import math as _m
import operator as _op

pi = _m.pi
e = _m.e
inf = Inf = _m.inf
nan = NaN = _m.nan
newaxis = None
__version__ = "2.0.0"


class _Type:
    def __init__(self, name, make, kind):
        self.name = name
        self.__name__ = name
        self._make = make
        self.kind = kind

    def __call__(self, v=0):
        return array(v, dtype=self) if isinstance(v, (list, tuple, ndarray)) else self._make(v)

    def __repr__(self):
        return f"dtype('{self.name}')"

    def __eq__(self, o):
        o = _dtype(o) if o is not None else None
        return isinstance(o, _Type) and o.name == self.name

    def __hash__(self):
        return hash(self.name)

    __str__ = lambda s: s.name
    itemsize = property(lambda s: {"float32": 4, "int32": 4, "uint8": 1, "bool": 1, "uint32": 4, "float16": 2, "int16": 2, "uint16": 2, "int8": 1}.get(s.name, 8))


def _wrap(bits, signed):
    def f(v):
        v = int(v) & ((1 << bits) - 1)
        return v - (1 << bits) if signed and v >> (bits - 1) else v

    return f


float64 = double = float_ = _Type("float64", float, "f")
float32 = single = _Type("float32", float, "f")
float16 = _Type("float16", float, "f")
int64 = int_ = intp = _Type("int64", int, "i")
int32 = intc = _Type("int32", _wrap(32, True), "i")
int16 = _Type("int16", _wrap(16, True), "i")
int8 = _Type("int8", _wrap(8, True), "i")
uint8 = _Type("uint8", _wrap(8, False), "u")
uint16 = _Type("uint16", _wrap(16, False), "u")
uint32 = _Type("uint32", _wrap(32, False), "u")
uint64 = _Type("uint64", _wrap(64, False), "u")
bool_ = bool8 = _Type("bool", bool, "b")
object_ = _Type("object", lambda v: v, "O")
str_ = _Type("str", str, "U")
floating = number = float64
integer = int64
_NAMES = {"float": float64, "f": float32, "f4": float32, "d": float64, "f8": float64, "int": int64, "i": int32, "i4": int32, "i8": int64, "u1": uint8, "u4": uint32, "?": bool_, "object": object_, "O": object_}
_NAMES.update({t.name: t for t in (float64, float32, float16, int64, int32, int16, int8, uint8, uint16, uint32, uint64, bool_, str_)})


def dtype(t):
    return _dtype(t)


def _dtype(t):
    if isinstance(t, _Type):
        return t
    if t is float or t is None:
        return float64
    if t is int:
        return int64
    if t is bool:
        return bool_
    if t is object:
        return object_
    if t is str:
        return str_
    r = _NAMES.get(t) if isinstance(t, str) else None
    if r is None:
        raise TypeError(f"data type {t!r} not understood")
    return r


def _kind_of(v):
    if isinstance(v, bool):
        return bool_
    if isinstance(v, int):
        return int64
    if isinstance(v, float):
        return float64
    return str_ if isinstance(v, str) else object_


_RANK = {"b": 0, "u": 1, "i": 2, "f": 3, "U": 4, "O": 5}


def _common(a, b):
    if a.name == b.name:
        return a
    x, y = _RANK[a.kind], _RANK[b.kind]
    if x == y:
        return a if a.itemsize >= b.itemsize else b
    return a if x > y else b


def _strides(shape):
    s = []
    n = 1
    for d in reversed(shape):
        s.append(n)
        n *= d
    return tuple(reversed(s))


def _size(shape):
    n = 1
    for d in shape:
        n *= d
    return n


def _offsets(o, shape, strides):
    """Buffer positions of all items in reading order."""
    out = [o]
    for d, s in zip(shape, strides):
        if d == 1:
            continue
        r = range(0, d * s, s) if s else [0] * d
        out = [a + b for a in out for b in r]
    return out if _size(shape) else []


class ndarray:
    __slots__ = ("_b", "_o", "_shape", "_s", "dtype")
    __array_priority__ = 1

    def __init__(self, shape, dtype=float64, buffer=None, offset=0, strides=None):
        shape = (shape,) if isinstance(shape, int) else tuple(shape)
        self._shape = shape
        self.dtype = _dtype(dtype)
        self._b = [self.dtype._make(0)] * _size(shape) if buffer is None else buffer
        self._o = offset
        self._s = _strides(shape) if strides is None else strides

    # ---------------------------------------------------------------- shape
    @property
    def shape(self):
        return self._shape

    @shape.setter
    def shape(self, s):
        r = self.reshape(s)
        self._b, self._o, self._shape, self._s = r._b, r._o, r._shape, r._s

    ndim = property(lambda s: len(s._shape))
    size = property(lambda s: _size(s._shape))
    nbytes = property(lambda s: s.size * s.dtype.itemsize)
    itemsize = property(lambda s: s.dtype.itemsize)
    T = property(lambda s: s.transpose())
    base = None

    def _whole(self):
        return self._o == 0 and self._s == _strides(self._shape) and len(self._b) == _size(self._shape)

    @property
    def _v(self):
        """All items as a flat list."""
        if self._whole():
            return self._b
        b = self._b
        return [b[i] for i in _offsets(self._o, self._shape, self._s)]

    def __len__(self):
        if not self._shape:
            raise TypeError("len() of unsized object")
        return self._shape[0]

    def __iter__(self):
        if not self._shape:
            raise TypeError("iteration over a 0-d array")
        if len(self._shape) == 1:
            return iter(self._v)
        return (self[i] for i in range(self._shape[0]))

    def tolist(self):
        v = self._v
        if not self._shape:
            return v[0]
        for d in reversed(self._shape[1:]):
            v = [v[i : i + d] for i in range(0, len(v), d)] if d else []
        return list(v)

    def item(self, *i):
        return self[i if len(i) > 1 else i[0]] if i else self._v[0]

    def copy(self, order="C"):
        return _new(list(self._v), self._shape, self.dtype)

    def astype(self, t, copy=True):
        t = _dtype(t)
        return _new([t._make(x) for x in self._v], self._shape, t)

    def view(self, *a):
        return self

    def reshape(self, *shape, order="C"):
        if len(shape) == 1 and not isinstance(shape[0], int):
            shape = tuple(shape[0])
        n = self.size
        if -1 in shape:
            rest = -_size(shape)
            if rest <= 0 or n % rest:
                raise ValueError(f"cannot reshape array of size {n} into shape {shape}")
            shape = tuple(n // rest if d == -1 else d for d in shape)
        if _size(shape) != n:
            raise ValueError(f"cannot reshape array of size {n} into shape {shape}")
        if self._s == _strides(self._shape):
            return ndarray(shape, self.dtype, self._b, self._o)
        return _new(list(self._v), shape, self.dtype)

    def ravel(self, order="C"):
        return self.reshape(-1)

    def flatten(self, order="C"):
        return _new(list(self._v), (self.size,), self.dtype)

    flat = property(lambda s: s.reshape(-1))

    def squeeze(self, axis=None):
        k = [(d, s) for d, s in zip(self._shape, self._s) if d != 1]
        return ndarray(tuple(d for d, _ in k), self.dtype, self._b, self._o, tuple(s for _, s in k))

    def transpose(self, *axes):
        if len(axes) == 1 and not isinstance(axes[0], int):
            axes = tuple(axes[0])
        axes = axes or tuple(reversed(range(self.ndim)))
        return ndarray(tuple(self._shape[a] for a in axes), self.dtype, self._b, self._o, tuple(self._s[a] for a in axes))

    def swapaxes(self, a, b):
        x = list(range(self.ndim))
        x[a], x[b] = x[b], x[a]
        return self.transpose(*x)

    # ---------------------------------------------------------------- items
    def _pick(self, key):
        """(view, None) for plain indexing, (None, (positions, shape)) for lists and masks."""
        key = key if isinstance(key, tuple) else (key,)
        if len(key) == 1 and isinstance(key[0], ndarray) and key[0].dtype.kind == "b":
            m = key[0]
            if m._shape != self._shape[: m.ndim]:
                raise IndexError(f"boolean index did not match indexed array: shapes {m._shape} and {self._shape}")
            rest = self._shape[m.ndim :]
            heads = [o for o, on in zip(_offsets(self._o, self._shape[: m.ndim], self._s[: m.ndim]), m._v) if on]
            tail = _offsets(0, rest, self._s[m.ndim :])
            return None, ([h + t for h in heads for t in tail], (len(heads), *rest))
        if Ellipsis in [k for k in key if not isinstance(k, ndarray)]:
            i = next(i for i, k in enumerate(key) if k is Ellipsis)
            n = self.ndim - sum(k is not None for k in key) + 1
            key = key[:i] + (slice(None),) * n + key[i + 1 :]
        if sum(k is not None for k in key) > self.ndim:
            raise IndexError(f"too many indices for array: array is {self.ndim}-dimensional, but {len(key)} were indexed")
        o = self._o
        shape, strides, lists = [], [], []
        ax = 0
        for k in key:
            if k is None:
                shape.append(1)
                strides.append(0)
                continue
            d, s = self._shape[ax], self._s[ax]
            ax += 1
            if isinstance(k, slice):
                a, b, c = k.indices(d)
                shape.append(max(0, (b - a + (c - (1 if c > 0 else -1))) // c))
                strides.append(s * c)
                o += a * s if shape[-1] else 0
            elif isinstance(k, (list, tuple, ndarray, range)):
                k = asarray(list(k) if isinstance(k, range) else k)
                l = [i for i, on in enumerate(k._v) if on] if k.dtype.kind == "b" else [_index(i, d, ax - 1) for i in k._v]
                lists.append((len(shape), [i * s for i in l], (len(l),) if k.dtype.kind == "b" else k._shape))
                shape.append(None)
                strides.append(None)
            else:
                o += _index(k, d, ax - 1) * s
        shape += self._shape[ax:]
        strides += self._s[ax:]
        if not lists:
            return ndarray(tuple(shape), self.dtype, self._b, o, tuple(strides)), None
        # lists of the same length go together
        n = max(len(l) for _, l, _ in lists)
        if any(len(l) not in (1, n) for _, l, _ in lists):
            raise IndexError("shape mismatch: indexing arrays could not be broadcast together")
        steps = [sum(l[i] if len(l) > 1 else l[0] for _, l, _ in lists) for i in range(n)]
        first = lists[0][0]
        gone = {i for i, _, _ in lists}
        a = [(d, s) for i, (d, s) in enumerate(zip(shape, strides)) if i < first]
        b = [(d, s) for i, (d, s) in enumerate(zip(shape, strides)) if i > first and i not in gone]
        ha = _offsets(o, [d for d, _ in a], [s for _, s in a])
        tb = _offsets(0, [d for d, _ in b], [s for _, s in b])
        ls = max((s for _, _, s in lists), key=len)
        return None, ([x + y + z for x in ha for y in steps for z in tb], (*(d for d, _ in a), *(ls if _size(ls) == n else (n,)), *(d for d, _ in b)))

    def __getitem__(self, key):
        if isinstance(key, int) and len(self._shape) == 1:
            return self._b[self._o + _index(key, self._shape[0], 0) * self._s[0]]
        v, l = self._pick(key)
        if v is None:
            b = self._b
            return _new([b[i] for i in l[0]], l[1], self.dtype)
        return v if v._shape or (isinstance(key, tuple) and Ellipsis in [k for k in key if not isinstance(k, ndarray)]) else v._b[v._o]

    def __setitem__(self, key, value):
        make = self.dtype._make
        if isinstance(key, int) and len(self._shape) == 1:
            self._b[self._o + _index(key, self._shape[0], 0) * self._s[0]] = make(value)
            return
        v, l = self._pick(key)
        at, shape = l if v is None else (_offsets(v._o, v._shape, v._s), v._shape)
        b = self._b
        if isinstance(value, (int, float, bool)):
            x = make(value)
            for i in at:
                b[i] = x
            return
        a = asarray(value)
        vals = a._v if a._shape == tuple(shape) else _spread(a, tuple(shape))
        for i, x in zip(at, list(vals)):
            b[i] = make(x)

    def __contains__(self, x):
        return x in self._v

    def fill(self, v):
        self[...] = v

    # ---------------------------------------------------------------- text
    def __repr__(self):
        t = "" if self.dtype.name in ("float64", "int64", "bool") else f", dtype={self.dtype.name}"
        return f"array({_text(self, ', ', 7)}{t})"

    def __str__(self):
        return _text(self, " ", 1)

    __format__ = lambda s, f: format(s.item(), f) if s.size == 1 and f else str(s)

    def __bool__(self):
        if self.size != 1:
            raise ValueError("The truth value of an array with more than one element is ambiguous. Use a.any() or a.all()")
        return bool(self._v[0])

    __float__ = lambda s: float(s.item())
    __int__ = lambda s: int(s.item())
    __index__ = lambda s: _op.index(s.item())
    __hash__ = None

    # ---------------------------------------------------------------- reductions
    def sum(self, axis=None, dtype=None, keepdims=False):
        return _reduce(self, sum, axis, keepdims)

    def prod(self, axis=None, keepdims=False):
        return _reduce(self, _m.prod, axis, keepdims)

    def min(self, axis=None, keepdims=False):
        return _reduce(self, min_, axis, keepdims)

    def max(self, axis=None, keepdims=False):
        return _reduce(self, max_, axis, keepdims)

    def mean(self, axis=None, keepdims=False):
        return _reduce(self, _mean, axis, keepdims, float64)

    def var(self, axis=None, ddof=0, keepdims=False):
        return _reduce(self, lambda v: _var(v, ddof), axis, keepdims, float64)

    def std(self, axis=None, ddof=0, keepdims=False):
        return _reduce(self, lambda v: _m.sqrt(_var(v, ddof)), axis, keepdims, float64)

    def any(self, axis=None, keepdims=False):
        return _reduce(self, _any, axis, keepdims, bool_)

    def all(self, axis=None, keepdims=False):
        return _reduce(self, _all, axis, keepdims, bool_)

    def argmin(self, axis=None):
        return _reduce(self, lambda v: v.index(min_(v)), axis, False, int64)

    def argmax(self, axis=None):
        return _reduce(self, lambda v: v.index(max_(v)), axis, False, int64)

    def ptp(self, axis=None):
        return self.max(axis) - self.min(axis)

    def cumsum(self, axis=None):
        return cumsum(self, axis)

    def argsort(self, axis=-1, kind=None):
        return argsort(self, axis)

    def sort(self, axis=-1, kind=None):
        self[...] = sort(self, axis)

    def round(self, decimals=0):
        return round_(self, decimals)

    def clip(self, a_min=None, a_max=None):
        return clip(self, a_min, a_max)

    def dot(self, o):
        return dot(self, o)

    def nonzero(self):
        return nonzero(self)

    def repeat(self, n, axis=None):
        return repeat(self, n, axis)

    def take(self, i, axis=None):
        return self.ravel()[i] if axis is None else self[(slice(None),) * axis + (i,)]

    def tobytes(self):
        import struct

        c = {"float32": "f", "float64": "d", "int32": "i", "int64": "q", "uint8": "B", "uint32": "I", "bool": "?", "uint16": "H", "int16": "h"}[self.dtype.name]
        return struct.pack(f"<{self.size}{c}", *self._v)

    # ---------------------------------------------------------------- arithmetic
    def __neg__(self):
        return _new([-x for x in self._v], self._shape, self.dtype)

    def __pos__(self):
        return self.copy()

    def __abs__(self):
        return _new([abs(x) for x in self._v], self._shape, self.dtype)

    def __invert__(self):
        return _new([not x for x in self._v] if self.dtype.kind == "b" else [~x for x in self._v], self._shape, self.dtype)

    def __matmul__(self, o):
        return matmul(self, o)

    def __rmatmul__(self, o):
        return matmul(o, self)


def _index(i, d, axis):
    i = _op.index(i)
    if not -d <= i < d:
        raise IndexError(f"index {i} is out of bounds for axis {axis} with size {d}")
    return i + d if i < 0 else i


def _new(items, shape, t):
    return ndarray(shape, t, items)


def min_(v):
    if not v:
        raise ValueError("zero-size array to reduction operation minimum which has no identity")
    return min(v)


def max_(v):
    if not v:
        raise ValueError("zero-size array to reduction operation maximum which has no identity")
    return max(v)


def _any(v):
    return any(True for x in v if x)


def _all(v):
    return not any(True for x in v if not x)


def _mean(v):
    return sum(v) / len(v) if v else nan


def _var(v, ddof=0):
    m = _mean(v)
    return sum([(x - m) ** 2 for x in v]) / (len(v) - ddof)


from builtins import abs as abs_, all, any, max, min, round, sum  # noqa: E402, F401


def _text(a, sep, indent):
    if not a._shape:
        return str(a._v[0])
    v = a._v
    if a.dtype.kind == "f":
        w = [f"{x:.8g}" for x in v[:2000]]
        w = [x if "." in x or "e" in x or "n" in x else x + "." for x in w]
    else:
        w = [str(x) for x in v[:2000]]
    n = max([len(x) for x in w] or [0])
    w = [x.rjust(n) for x in w]

    def go(shape, at, pad):
        if len(shape) == 1:
            m = shape[0]
            r = w[at : at + m] if m <= 1000 else w[at : at + 3] + ["..."]
            return "[" + sep.join(r) + "]"
        step = _size(shape[1:])
        l = [go(shape[1:], at + i * step, pad + 1) for i in range(shape[0]) if shape[0] <= 20 or i < 3 or i >= shape[0] - 3]
        if shape[0] > 20:
            l.insert(3, "...")
        return "[" + (sep.rstrip() + "\n" + " " * pad).join(l) + "]"

    if len(v) > 2000:
        return f"<{' x '.join(map(str, a._shape))} numbers from {min(v):.6g} to {max(v):.6g}>"
    return go(a._shape, 0, indent)


# ---------------------------------------------------------------- broadcasting


def broadcast_shapes(*shapes):
    n = max(len(s) for s in shapes)
    out = []
    for i in range(n):
        d = {s[i - n + len(s)] for s in shapes if i - n + len(s) >= 0} - {1}
        if len(d) > 1:
            raise ValueError("operands could not be broadcast together with shapes " + " ".join(str(s).replace(", ", ",") for s in shapes))
        out.append(d.pop() if d else 1)
    return tuple(out)


def _spread(a, shape):
    """Items of `a` repeated to fill `shape`."""
    if a._shape == shape:
        return a._v
    if broadcast_shapes(a._shape, shape) != shape:
        raise ValueError(f"could not broadcast input array from shape {a._shape} into shape {shape}")
    k = len(shape) - a.ndim
    s = [0] * k + [0 if d == 1 else s for d, s in zip(a._shape, a._s)]
    b = a._b
    return [b[i] for i in _offsets(a._o, shape, s)]


def broadcast_to(a, shape):
    a = asarray(a)
    shape = (shape,) if isinstance(shape, int) else tuple(shape)
    return _new(list(_spread(a, shape)), shape, a.dtype)


def _scalar(x):
    return isinstance(x, (int, float, bool))


def _binary(f, a, b, t=None):
    if _scalar(a) and _scalar(b):
        return f(a, b)
    a, b = asarray(a), asarray(b)
    if t is None:
        t = _common(a.dtype, b.dtype)
        # numbers in Python code do not widen float32
        if not b._shape and _RANK[b.dtype.kind] <= _RANK[a.dtype.kind]:
            t = a.dtype
        elif not a._shape and _RANK[a.dtype.kind] <= _RANK[b.dtype.kind]:
            t = b.dtype
    if a._shape == b._shape:
        r = [f(x, y) for x, y in zip(a._v, b._v)]
        s = a._shape
    elif not b._shape:
        y = b._v[0]
        r = [f(x, y) for x in a._v]
        s = a._shape
    elif not a._shape:
        x = a._v[0]
        r = [f(x, y) for y in b._v]
        s = b._shape
    else:
        s = broadcast_shapes(a._shape, b._shape)
        r = [f(x, y) for x, y in zip(_spread(a, s), _spread(b, s))]
    if t.kind == "b" and r and not isinstance(r[0], bool):
        t = int64
    return _new(r, s, t) if s else r[0]


def _div(a, b):
    try:
        return a / b
    except ZeroDivisionError:
        return nan if a == 0 or a != a else inf if (a > 0) == (_m.copysign(1, b) > 0) else -inf


def _pow(a, b):
    try:
        r = a**b
        return nan if isinstance(r, complex) else r
    except ZeroDivisionError:
        return inf
    except OverflowError:
        return inf


def _floordiv(a, b):
    return a // b if b else 0 if isinstance(a, int) and isinstance(b, int) else nan


def _mod(a, b):
    return a % b if b else 0 if isinstance(a, int) and isinstance(b, int) else nan


def _install():
    ops = {
        "add": (_op.add, None), "sub": (_op.sub, None), "mul": (_op.mul, None), "truediv": (_div, "f"), "floordiv": (_floordiv, None), "mod": (_mod, None), "pow": (_pow, None),
        "and": (_op.and_, None), "or": (_op.or_, None), "xor": (_op.xor, None), "lshift": (_op.lshift, None), "rshift": (_op.rshift, None),
    }

    def make(f, t):
        def kind(a, b):
            if t != "f":
                return None
            x = [x.dtype for x in (a, b) if isinstance(x, ndarray) and x.dtype.kind == "f"]
            return x[0] if len(x) == 1 or len(x) == 2 and x[0].name == x[1].name else float64

        def left(self, o):
            return _binary(f, self, o, kind(self, o)) if _ok(o) else NotImplemented

        def right(self, o):
            return _binary(f, o, self, kind(self, o)) if _ok(o) else NotImplemented

        def inplace(self, o):
            r = left(self, o)
            if self.dtype.kind in "iu" and r.dtype.kind == "f":
                raise TypeError(f"Cannot cast ufunc output from dtype('float64') to dtype('{self.dtype.name}') with casting rule 'same_kind'")
            self[...] = r
            return self

        return left, right, inplace

    for n, (f, t) in ops.items():
        l, r, i = make(f, t)
        setattr(ndarray, f"__{n}__", l)
        setattr(ndarray, f"__r{n}__", r)
        setattr(ndarray, f"__i{n}__", i)
    for n, f in (("lt", _op.lt), ("le", _op.le), ("gt", _op.gt), ("ge", _op.ge), ("eq", _op.eq), ("ne", _op.ne)):
        setattr(ndarray, f"__{n}__", (lambda f: lambda self, o: _binary(f, self, o, bool_) if _ok(o) else NotImplemented)(f))


def _ok(o):
    return isinstance(o, (int, float, bool, ndarray, list, tuple)) or hasattr(o, "__len__")


_install()


# ---------------------------------------------------------------- making arrays


def array(v, dtype=None, copy=True, ndmin=0, order=None):
    if isinstance(v, ndarray):
        r = v.copy() if dtype is None else v.astype(dtype)
    else:
        items = []
        shape = _collect(v, items)
        if dtype is None:
            t = None
            for x in {type(x) for x in items}:
                k = _kind_of(x()) if x in (int, float, bool, str) else object_
                t = k if t is None else _common(t, k)
            t = t or float64
            if t.kind == "O" and items and all(hasattr(x, "__float__") for x in items):
                t = float64
        else:
            t = _dtype(dtype)
        r = _new([t._make(x) for x in items], shape, t)
    while r.ndim < ndmin:
        r = r[None]
    return r


def _collect(v, out):
    if isinstance(v, ndarray):
        out += v._v
        return v._shape
    if isinstance(v, (str, int, float)) or not hasattr(v, "__len__") and not hasattr(v, "__iter__"):
        out.append(v)
        return ()
    v = list(v)
    if v and all(type(x) in (int, float) for x in v):
        out += v
        return (len(v),)
    shapes = {_collect(x, out) for x in v}
    if len(shapes) > 1:
        raise ValueError(f"setting an array element with a sequence. The requested array has an inhomogeneous shape: rows of {sorted(map(str, shapes))}")
    return (len(v), *(shapes.pop() if shapes else ()))


def asarray(v, dtype=None):
    if isinstance(v, ndarray) and (dtype is None or v.dtype == dtype):
        return v
    return array(v, dtype)


asanyarray = ascontiguousarray = asarray


def _shape(s):
    return (s,) if isinstance(s, int) else tuple(int(x) for x in s)


def full(shape, v, dtype=None):
    s = _shape(shape)
    if isinstance(v, (list, tuple, ndarray)):
        return broadcast_to(array(v, dtype), s)
    t = _dtype(dtype) if dtype is not None else _kind_of(v)
    return _new([t._make(v)] * _size(s), s, t)


def zeros(shape, dtype=float64, order="C"):
    return full(shape, 0, dtype)


def ones(shape, dtype=float64, order="C"):
    return full(shape, 1, dtype)


def empty(shape, dtype=float64, order="C"):
    return full(shape, 0, dtype)


def zeros_like(a, dtype=None):
    a = asarray(a)
    return zeros(a.shape, dtype or a.dtype)


def ones_like(a, dtype=None):
    a = asarray(a)
    return ones(a.shape, dtype or a.dtype)


def full_like(a, v, dtype=None):
    a = asarray(a)
    return full(a.shape, v, dtype or a.dtype)


empty_like = zeros_like


def arange(start, stop=None, step=1, dtype=None):
    if stop is None:
        start, stop = 0, start
    n = max(0, _m.ceil((stop - start) / step - 1e-12))
    return array([start + i * step for i in range(n)], dtype or (int64 if n == 0 and isinstance(step, int) else None))


def linspace(start, stop, num=50, endpoint=True, retstep=False, dtype=None):
    d = (stop - start) / max(num - 1 if endpoint else num, 1)
    v = [start + d * i for i in range(num)]
    if endpoint and num > 1:
        v[-1] = stop
    r = array(v, dtype or float64)
    return (r, d) if retstep else r


def logspace(start, stop, num=50, base=10.0):
    return array([base**x for x in linspace(start, stop, num)])


def eye(n, m=None, k=0, dtype=float64):
    m = m or n
    return array([[1 if j - i == k else 0 for j in range(m)] for i in range(n)], dtype)


def identity(n, dtype=float64):
    return eye(n, dtype=dtype)


def diag(v, k=0):
    v = asarray(v)
    if v.ndim == 1:
        n = len(v)
        return array([[v[i] if i == j else 0 for j in range(n)] for i in range(n)])
    return array([v[i, i] for i in range(min(v.shape))])


def meshgrid(*axes, indexing="xy", sparse=False):
    a = [asarray(x).ravel() for x in axes]
    n = len(a)
    shape = [len(x) for x in a]
    order = list(range(n))
    if indexing == "xy" and n > 1:
        shape[0], shape[1] = shape[1], shape[0]
        order[0], order[1] = 1, 0
    out = []
    for i, x in enumerate(a):
        s = [1] * n
        s[order[i]] = len(x)
        out.append(broadcast_to(x.reshape(s), tuple(shape)))
    return out


class _Grid:
    def __getitem__(self, k):
        k = k if isinstance(k, tuple) else (k,)
        a = []
        for s in k:
            if isinstance(s.step, complex):
                a.append(linspace(s.start or 0, s.stop, int(abs_(s.step))))
            else:
                a.append(arange(s.start or 0, s.stop, s.step or 1))
        g = meshgrid(*a, indexing="ij")
        return g[0] if len(g) == 1 else stack(g)


mgrid = _Grid()


def fromiter(it, dtype=float64, count=-1):
    return array(list(it), dtype)


def fromfunction(f, shape, dtype=float64):
    return f(*meshgrid(*[arange(n) for n in shape], indexing="ij"))


def frombuffer(b, dtype=float64):
    import struct

    t = _dtype(dtype)
    c = {"float32": "f", "float64": "d", "int32": "i", "int64": "q", "uint8": "B", "uint32": "I", "uint16": "H", "int16": "h"}[t.name]
    n = len(b) // t.itemsize
    return array(struct.unpack(f"<{n}{c}", bytes(b)), t)


def indices(shape):
    return stack(meshgrid(*[arange(n) for n in shape], indexing="ij"))


# ---------------------------------------------------------------- joining, moving


def concatenate(arrays, axis=0):
    a = [asarray(x) for x in arrays]
    if axis is None:
        a = [x.ravel() for x in a]
        axis = 0
    if not a:
        raise ValueError("need at least one array to concatenate")
    n = a[0].ndim
    axis += n if axis < 0 else 0
    if n == 0:
        raise ValueError("zero-dimensional arrays cannot be concatenated")
    for x in a:
        if x.ndim != n or x.shape[:axis] + x.shape[axis + 1 :] != a[0].shape[:axis] + a[0].shape[axis + 1 :]:
            raise ValueError(f"all the input array dimensions except for the concatenation axis must match exactly, but got shapes {[x.shape for x in a]}")
    t = a[0].dtype
    for x in a[1:]:
        t = _common(t, x.dtype)
    shape = a[0].shape[:axis] + (sum(x.shape[axis] for x in a),) + a[0].shape[axis + 1 :]
    out = []
    flat = [(x._v, _size(x.shape[axis:])) for x in a]
    for i in range(_size(shape[:axis])):
        for v, k in flat:
            out += v[i * k : (i + 1) * k]
    return _new([t._make(x) for x in out] if any(x.dtype.name != t.name for x in a) else out, shape, t)


def stack(arrays, axis=0):
    a = [asarray(x) for x in arrays]
    if len({x.shape for x in a}) > 1:
        raise ValueError("all input arrays must have the same shape")
    n = a[0].ndim + 1
    axis += n if axis < 0 else 0
    return concatenate([x.reshape(x.shape[:axis] + (1,) + x.shape[axis:]) for x in a], axis)


def atleast_1d(a):
    a = asarray(a)
    return a if a.ndim else a.reshape(1)


def atleast_2d(a):
    a = asarray(a)
    return a if a.ndim > 1 else a.reshape(1, -1)


def vstack(arrays):
    return concatenate([atleast_2d(x) for x in arrays], 0)


row_stack = vstack


def hstack(arrays):
    a = [atleast_1d(x) for x in arrays]
    return concatenate(a, 0 if a[0].ndim == 1 else 1)


def column_stack(arrays):
    a = [asarray(x) for x in arrays]
    return concatenate([x.reshape(-1, 1) if x.ndim < 2 else x for x in a], 1)


def dstack(arrays):
    return concatenate([asarray(x).reshape(*asarray(x).shape, 1) if asarray(x).ndim == 2 else atleast_2d(x).reshape(1, -1, 1) if asarray(x).ndim < 2 else asarray(x) for x in arrays], 2)


class _C:
    def __getitem__(self, k):
        return column_stack(k if isinstance(k, tuple) else (k,))


class _R:
    def __getitem__(self, k):
        k = k if isinstance(k, tuple) else (k,)
        return concatenate([mgrid[x] if isinstance(x, slice) else atleast_1d(x) for x in k])


c_ = _C()
r_ = _R()


def append(a, v, axis=None):
    return concatenate([asarray(a), asarray(v)] if axis is not None else [asarray(a).ravel(), atleast_1d(v).ravel()], axis or 0)


def insert(a, i, v, axis=0):
    a = asarray(a)
    return concatenate([a[:i], asarray(v).reshape((-1,) + a.shape[1:]), a[i:]], 0)


def delete(a, i, axis=0):
    a = asarray(a)
    d = {k % a.shape[axis] for k in ([i] if isinstance(i, int) else i)}
    return a[(slice(None),) * axis + ([k for k in range(a.shape[axis]) if k not in d],)]


def split(a, n, axis=0):
    a = asarray(a)
    d = a.shape[axis]
    at = [d // n * i for i in range(1, n)] if isinstance(n, int) else list(n)
    at = [0, *at, d]
    return [a[(slice(None),) * axis + (slice(x, y),)] for x, y in zip(at, at[1:])]


array_split = split


def tile(a, reps):
    a = asarray(a)
    reps = (reps,) if isinstance(reps, int) else tuple(reps)
    n = max(a.ndim, len(reps))
    a = a.reshape((1,) * (n - a.ndim) + a.shape)
    for i, r in enumerate((1,) * (n - len(reps)) + reps):
        if r != 1:
            a = concatenate([a] * r, i)
    return a


def repeat(a, n, axis=None):
    a = asarray(a)
    if axis is None:
        a = a.ravel()
        axis = 0
    k = [i for i in range(a.shape[axis]) for _ in range(n if isinstance(n, int) else n[i])]
    return a[(slice(None),) * axis + (k,)]


def roll(a, shift, axis=None):
    a = asarray(a)
    if axis is None:
        v = a._v
        k = shift % len(v) if v else 0
        return _new(v[-k:] + v[:-k] if k else list(v), a.shape, a.dtype)
    n = a.shape[axis]
    return a[(slice(None),) * axis + ([(i - shift) % n for i in range(n)],)]


def flip(a, axis=None):
    a = asarray(a)
    ax = range(a.ndim) if axis is None else (axis,) if isinstance(axis, int) else axis
    return a[tuple(slice(None, None, -1) if i in ax else slice(None) for i in range(a.ndim))].copy()


def flipud(a):
    return flip(a, 0)


def fliplr(a):
    return flip(a, 1)


def rot90(a, k=1):
    a = asarray(a)
    for _ in range(k % 4):
        a = flip(a.T, 0)
    return a


def expand_dims(a, axis):
    a = asarray(a)
    axis += a.ndim + 1 if axis < 0 else 0
    return a.reshape(a.shape[:axis] + (1,) + a.shape[axis:])


def reshape(a, shape, order="C"):
    return asarray(a).reshape(shape)


def ravel(a):
    return asarray(a).ravel()


def squeeze(a, axis=None):
    return asarray(a).squeeze()


def transpose(a, axes=None):
    return asarray(a).transpose(*(axes or ()))


def copy(a):
    return asarray(a).copy()


def shape(a):
    return asarray(a).shape


def ndim(a):
    return asarray(a).ndim


def size(a, axis=None):
    return asarray(a).size if axis is None else asarray(a).shape[axis]


# ---------------------------------------------------------------- functions of every item


def _nan(f):
    def g(x):
        try:
            return f(x)
        except ValueError:
            return nan
        except OverflowError:
            return inf

    return g


def _unary(name, f, kind="f"):
    f = _nan(f)

    def u(a, out=None, dtype=None):
        if _scalar(a):
            return f(a)
        a = asarray(a)
        t = bool_ if kind == "b" else a.dtype if kind == "same" or a.dtype.kind == "f" else float64
        r = [f(x) for x in a._v]
        r = _new(r, a._shape, t) if a._shape else r[0]
        if out is not None:
            out[...] = r
            return out
        return r

    u.__name__ = name
    globals()[name] = u


for _n, _f, _k in (
    ("sin", _m.sin, "f"), ("cos", _m.cos, "f"), ("tan", _m.tan, "f"), ("arcsin", _m.asin, "f"), ("arccos", _m.acos, "f"), ("arctan", _m.atan, "f"), ("sinh", _m.sinh, "f"), ("cosh", _m.cosh, "f"),
    ("tanh", _m.tanh, "f"), ("sqrt", _m.sqrt, "f"), ("exp", _m.exp, "f"), ("exp2", lambda x: 2.0**x, "f"), ("expm1", _m.expm1, "f"), ("log", lambda x: _m.log(x) if x else -inf, "f"),
    ("log2", lambda x: _m.log2(x) if x else -inf, "f"), ("log10", lambda x: _m.log10(x) if x else -inf, "f"), ("log1p", _m.log1p, "f"), ("radians", _m.radians, "f"), ("deg2rad", _m.radians, "f"),
    ("degrees", _m.degrees, "f"), ("rad2deg", _m.degrees, "f"), ("floor", lambda x: float(_m.floor(x)), "f"), ("ceil", lambda x: float(_m.ceil(x)), "f"), ("trunc", lambda x: float(_m.trunc(x)), "f"),
    ("rint", lambda x: float(round(x)), "f"), ("abs", abs_, "same"), ("absolute", abs_, "same"), ("fabs", _m.fabs, "f"), ("sign", lambda x: (x > 0) - (x < 0), "same"), ("square", lambda x: x * x, "same"),
    ("cbrt", lambda x: _m.copysign(abs_(x) ** (1 / 3), x), "f"), ("reciprocal", lambda x: _div(1, x), "f"), ("negative", _op.neg, "same"), ("isnan", _m.isnan, "b"), ("isinf", _m.isinf, "b"),
    ("isfinite", _m.isfinite, "b"), ("logical_not", _op.not_, "b"), ("invert", _op.invert, "same"), ("sinc", lambda x: _m.sin(pi * x) / (pi * x) if x else 1.0, "f"),
):
    _unary(_n, _f, _k)
del _n, _f, _k


def _two(name, f, t=None):
    def u(a, b, out=None):
        r = _binary(f, a, b, t)
        if out is not None:
            out[...] = r
            return out
        return r

    u.__name__ = name
    u.outer = lambda a, b: _binary(f, asarray(a).reshape(-1, 1), asarray(b).reshape(1, -1), t)
    globals()[name] = u


for _n, _f, _k in (
    ("arctan2", _m.atan2, float64), ("hypot", _m.hypot, float64), ("fmod", _m.fmod, None), ("mod", _mod, None), ("remainder", _mod, None), ("power", _pow, None), ("float_power", _pow, float64),
    ("add", _op.add, None), ("subtract", _op.sub, None), ("multiply", _op.mul, None), ("divide", _div, float64), ("true_divide", _div, float64), ("floor_divide", _floordiv, None),
    ("minimum", lambda x, y: x if x < y else y, None), ("maximum", lambda x, y: x if x > y else y, None), ("fmin", min, None), ("fmax", max, None), ("copysign", _m.copysign, float64),
    ("logical_and", lambda x, y: bool(x and y), bool_), ("logical_or", lambda x, y: bool(x or y), bool_), ("logical_xor", lambda x, y: bool(x) != bool(y), bool_), ("greater", _op.gt, bool_), ("less", _op.lt, bool_),
    ("greater_equal", _op.ge, bool_), ("less_equal", _op.le, bool_), ("equal", _op.eq, bool_), ("not_equal", _op.ne, bool_), ("bitwise_and", _op.and_, None), ("bitwise_or", _op.or_, None),
):
    _two(_n, _f, _k)
del _n, _f, _k


def round_(a, decimals=0):
    if _scalar(a):
        return round(a, decimals) if decimals else float(round(a))
    a = asarray(a)
    return _new([type(x)(round(x, decimals)) for x in a._v], a._shape, a.dtype)


around = round_


def clip(a, a_min=None, a_max=None, out=None):
    r = a if a_min is None else maximum(a, a_min)  # noqa: F821
    r = r if a_max is None else minimum(r, a_max)  # noqa: F821
    if out is not None:
        out[...] = r
    return r


def where(c, a=None, b=None):
    if a is None:
        return nonzero(c)
    c, a, b = asarray(c), asarray(a), asarray(b)
    s = broadcast_shapes(c._shape, a._shape, b._shape)
    t = _common(a.dtype, b.dtype)
    r = [x if k else y for k, x, y in zip(_spread(c, s), _spread(a, s), _spread(b, s))]
    return _new([t._make(x) for x in r], s, t) if s else r[0]


def select(conds, choices, default=0):
    r = asarray(default)
    for c, v in reversed(list(zip(conds, choices))):
        r = where(c, v, r)
    return r


def nonzero(a):
    a = asarray(a)
    out = [[] for _ in a._shape]
    st = _strides(a._shape)
    for i, x in enumerate(a._v):
        if x:
            for k, (d, s) in enumerate(zip(a._shape, st)):
                out[k].append(i // s % d)
    return tuple(array(x, int64) for x in out)


def argwhere(a):
    return column_stack(nonzero(a))


def flatnonzero(a):
    return nonzero(asarray(a).ravel())[0]


def vectorize(f, otypes=None):
    def g(*a):
        a = [asarray(x) for x in a]
        s = broadcast_shapes(*[x._shape for x in a])
        return array([f(*x) for x in zip(*[_spread(x, s) for x in a])]).reshape(s) if s else f(*[x.item() for x in a])

    return g


def apply_along_axis(f, axis, a):
    a = asarray(a)
    m = a if a.ndim == 1 else a.swapaxes(axis, a.ndim - 1)
    return f(m) if m.ndim == 1 else array([f(r) for r in m.reshape(-1, m.shape[-1])])


# ---------------------------------------------------------------- reductions


def _reduce(a, f, axis, keepdims=False, t=None):
    if axis is None:
        r = f(list(a._v) if not a._whole() else a._b)
        r = r if t is None else t._make(r)
        return full((1,) * a.ndim, r) if keepdims else r
    if not isinstance(axis, int):
        for x in sorted((x % a.ndim for x in axis), reverse=True):
            a = _reduce(a, f, x, keepdims, t)
        return a
    axis += a.ndim if axis < 0 else 0
    if not 0 <= axis < a.ndim:
        raise IndexError(f"axis {axis} is out of bounds for array of dimension {a.ndim}")
    v = a._v
    d = a._shape[axis]
    step = _size(a._shape[axis + 1 :])
    r = [f(v[k + i : k + i + d * step : step]) for k in range(0, len(v), d * step or 1) for i in range(step)]
    shape = a._shape[:axis] + ((1,) if keepdims else ()) + a._shape[axis + 1 :]
    k = t or (a.dtype if a.dtype.kind != "b" else int64)
    return _new(r, shape, k) if shape else r[0]


def _method(name):
    def f(a, axis=None, **k):
        return getattr(asarray(a), name)(axis=axis, **k)

    f.__name__ = name
    return f


mean, std, var, prod, ptp, argmin, argmax = [_method(n) for n in ("mean", "std", "var", "prod", "ptp", "argmin", "argmax")]
_sum, _min, _max, _any_, _all_ = [_method(n) for n in ("sum", "min", "max", "any", "all")]


def average(a, axis=None, weights=None):
    if weights is None:
        return mean(a, axis)
    w = asarray(weights)
    a = asarray(a)
    if axis is not None and a.ndim > 1:
        w = w.reshape(*[-1 if i == axis else 1 for i in range(a.ndim)])
    return (a * w).sum(axis) / w.sum()


def median(a, axis=None):
    def f(v):
        v = sorted(v)
        n = len(v)
        return (v[n // 2] + v[(n - 1) // 2]) / 2

    return _reduce(asarray(a), f, axis, False, float64)


def percentile(a, q, axis=None):
    def f(v):
        v = sorted(v)
        x = (len(v) - 1) * q / 100
        i = int(x)
        return v[i] + (v[min(i + 1, len(v) - 1)] - v[i]) * (x - i)

    return _reduce(asarray(a), f, axis, False, float64)


def quantile(a, q, axis=None):
    return percentile(a, q * 100, axis)


def nanmin(a, axis=None):
    return _reduce(asarray(a), lambda v: min(x for x in v if x == x), axis)


def nanmax(a, axis=None):
    return _reduce(asarray(a), lambda v: max(x for x in v if x == x), axis)


def _rows(a, f, axis, t=None):
    """Apply a function that turns a list into a list along one axis."""
    a = asarray(a)
    if axis is None:
        return array(f(list(a._v)), t or a.dtype)
    axis += a.ndim if axis < 0 else 0
    m = a if axis == a.ndim - 1 else a.swapaxes(axis, a.ndim - 1)
    d = m.shape[-1]
    v = m._v
    r = [f(v[i : i + d]) for i in range(0, len(v), d or 1)]
    n = len(r[0]) if r else 0
    out = _new([x for y in r for x in y], m.shape[:-1] + (n,), t or a.dtype)
    return out if axis == a.ndim - 1 else out.swapaxes(axis, a.ndim - 1).copy()


def cumsum(a, axis=None):
    from itertools import accumulate

    return _rows(a, lambda v: list(accumulate(v)), axis)


def cumprod(a, axis=None):
    from itertools import accumulate

    return _rows(a, lambda v: list(accumulate(v, _op.mul)), axis)


def diff(a, n=1, axis=-1):
    for _ in range(n):
        a = _rows(a, lambda v: [y - x for x, y in zip(v, v[1:])], axis)
    return a


def gradient(a, *spacing, axis=None):
    a = asarray(a)
    h = spacing[0] if spacing else 1.0

    def f(v):
        n = len(v)
        return [(v[min(i + 1, n - 1)] - v[max(i - 1, 0)]) / (h * (min(i + 1, n - 1) - max(i - 1, 0))) for i in range(n)]

    if axis is not None or a.ndim == 1:
        return _rows(a, f, -1 if axis is None else axis, float64)
    return [_rows(a, f, i, float64) for i in range(a.ndim)]


def sort(a, axis=-1):
    return _rows(a, sorted, axis)


def argsort(a, axis=-1, kind=None):
    return _rows(a, lambda v: sorted(range(len(v)), key=v.__getitem__), axis, int64)


def lexsort(keys):
    k = [asarray(x)._v for x in keys]
    return array(sorted(range(len(k[0])), key=lambda i: tuple(x[i] for x in reversed(k))), int64)


def searchsorted(a, v, side="left"):
    import bisect

    f = bisect.bisect_left if side == "left" else bisect.bisect_right
    l = asarray(a)._v
    return f(l, v) if _scalar(v) else array([f(l, x) for x in asarray(v)._v], int64)


def unique(a, return_index=False, return_inverse=False, return_counts=False, axis=None):
    a = asarray(a)
    v = [tuple(r._v) for r in a] if axis == 0 and a.ndim > 1 else a._v
    u = sorted(set(v))
    r = [array(u, a.dtype)]
    at = {x: i for i, x in enumerate(u)}
    if return_index:
        r.append(array([v.index(x) for x in u], int64))
    if return_inverse:
        r.append(array([at[x] for x in v], int64))
    if return_counts:
        n = [0] * len(u)
        for x in v:
            n[at[x]] += 1
        r.append(array(n, int64))
    return r[0] if len(r) == 1 else tuple(r)


def count_nonzero(a):
    return len([x for x in asarray(a)._v if x])


def bincount(a, minlength=0):
    v = asarray(a)._v
    n = [0] * max(minlength, max(v, default=-1) + 1)
    for x in v:
        n[x] += 1
    return array(n, int64)


def histogram(a, bins=10, range=None):
    v = asarray(a)._v
    lo, hi = range or (min(v), max(v))
    ed = linspace(lo, hi, bins + 1) if isinstance(bins, int) else asarray(bins)
    n = [0] * (len(ed) - 1)
    for x in v:
        i = int(searchsorted(ed, x, "right")) - 1
        i = len(n) - 1 if x == ed[-1] else i
        if 0 <= i < len(n):
            n[i] += 1
    return array(n, int64), ed


def isin(a, b):
    s = set(asarray(b)._v)
    a = asarray(a)
    return _new([x in s for x in a._v], a._shape, bool_)


in1d = isin


def interp(x, xp, fp, left=None, right=None):
    xp, fp = list(asarray(xp)._v), list(asarray(fp)._v)
    import bisect

    def f(v):
        if v <= xp[0]:
            return float(fp[0] if left is None or v == xp[0] else left)
        if v >= xp[-1]:
            return float(fp[-1] if right is None or v == xp[-1] else right)
        i = bisect.bisect_right(xp, v) - 1
        return fp[i] + (fp[i + 1] - fp[i]) * (v - xp[i]) / (xp[i + 1] - xp[i])

    return f(x) if _scalar(x) else _new([f(v) for v in asarray(x)._v], asarray(x)._shape, float64)


def isclose(a, b, rtol=1e-05, atol=1e-08):
    return _binary(lambda x, y: x == y or abs_(x - y) <= atol + rtol * abs_(y), a, b, bool_)


def allclose(a, b, rtol=1e-05, atol=1e-08):
    r = isclose(a, b, rtol, atol)
    return r if isinstance(r, bool) else r.all()


def array_equal(a, b):
    a, b = asarray(a), asarray(b)
    return a._shape == b._shape and list(a._v) == list(b._v)


def convolve(a, b, mode="full"):
    a, b = list(asarray(a)._v), list(asarray(b)._v)
    n = len(a) + len(b) - 1
    r = [0.0] * n
    for i, x in enumerate(a):
        for j, y in enumerate(b):
            r[i + j] += x * y
    if mode == "same":
        k = (n - max(len(a), len(b))) // 2
        r = r[k : k + max(len(a), len(b))]
    elif mode == "valid":
        k = min(len(a), len(b)) - 1
        r = r[k : n - k]
    return array(r)


def polyval(p, x):
    r = 0.0
    for c in p:
        r = r * x + c
    return r


def polyfit(x, y, deg):
    x, y = asarray(x, float64), asarray(y, float64)
    a = stack([x**k for k in range(deg, -1, -1)], 1)
    return linalg.solve(a.T @ a, a.T @ y)


# ---------------------------------------------------------------- vectors and matrices


def dot(a, b):
    if _scalar(a) or _scalar(b):
        return a * b
    a, b = asarray(a), asarray(b)
    if a.ndim == 1 and b.ndim == 1:
        if len(a) != len(b):
            raise ValueError(f"shapes {a.shape} and {b.shape} not aligned: {len(a)} (dim 0) != {len(b)} (dim 0)")
        return sum([x * y for x, y in zip(a._v, b._v)])
    return matmul(a, b)


vdot = inner = dot


def matmul(a, b):
    a, b = asarray(a), asarray(b)
    if a.ndim > 2 or b.ndim > 2:
        s = broadcast_shapes(a.shape[:-2], b.shape[:-2])
        x = broadcast_to(a, s + a.shape[-2:]).reshape(-1, *a.shape[-2:])
        y = broadcast_to(b, s + b.shape[-2:]).reshape(-1, *b.shape[-2:])
        r = stack([matmul(p, q) for p, q in zip(x, y)])
        return r.reshape(s + r.shape[1:])
    m = a if a.ndim == 2 else a.reshape(1, -1)
    n = b if b.ndim == 2 else b.reshape(-1, 1)
    if m.shape[1] != n.shape[0]:
        raise ValueError(f"matmul: shapes {a.shape} and {b.shape} do not fit: {m.shape[1]} columns, {n.shape[0]} rows")
    k, w = m.shape[1], n.shape[1]
    mv, nv = m._v, n._v
    cols = [nv[j::w] for j in range(w)]
    r = [sum([x * y for x, y in zip(mv[i : i + k], c)]) for i in range(0, len(mv), k or 1) for c in cols]
    shape = ((m.shape[0],) if a.ndim == 2 else ()) + ((w,) if b.ndim == 2 else ())
    return _new(r, shape, _common(a.dtype, b.dtype)) if shape else r[0]


def cross(a, b, axis=-1):
    a, b = asarray(a), asarray(b)
    s = broadcast_shapes(a.shape, b.shape)
    if a.shape[-1] == 2:
        x, y = _spread(a, s), _spread(b, s)
        r = [x[i] * y[i + 1] - x[i + 1] * y[i] for i in range(0, len(x), 2)]
        return _new(r, s[:-1], float64) if len(s) > 1 else r[0]
    x, y = _spread(a, s), _spread(b, s)
    r = []
    for i in range(0, len(x), 3):
        a0, a1, a2 = x[i : i + 3]
        b0, b1, b2 = y[i : i + 3]
        r += (a1 * b2 - a2 * b1, a2 * b0 - a0 * b2, a0 * b1 - a1 * b0)
    return _new(r, s, _common(a.dtype, b.dtype))


def outer(a, b):
    return asarray(a).reshape(-1, 1) * asarray(b).reshape(1, -1)


def trace(a):
    return sum(diag(a)._v)


def einsum(spec, *arrays):
    a = [asarray(x) for x in arrays]
    left, _, out = spec.replace(" ", "").partition("->")
    names = left.split(",")
    if not _ and out == "":
        flat = "".join(names)
        out = "".join(sorted(c for c in set(flat) if flat.count(c) == 1))
    dims = {}
    for n, x in zip(names, a):
        for c, d in zip(n, x.shape):
            dims[c] = d
    rest = [c for c in dims if c not in out]
    order = list(out) + rest
    st = [[sum(s for c2, s in zip(n, x._s) if c2 == c) for c in order] for n, x in zip(names, a)]
    shape = [dims[c] for c in order]
    at = [_offsets(x._o, shape, s) for x, s in zip(a, st)]
    v = []
    for ix in zip(*at):
        p = 1
        for x, i in zip(a, ix):
            p *= x._b[i]
        v.append(p)
    k = _size([dims[c] for c in rest])
    r = [sum(v[i : i + k]) for i in range(0, len(v), k)]
    return _new(r, tuple(dims[c] for c in out), a[0].dtype) if out else r[0]


class linalg:
    class LinAlgError(ValueError):
        pass

    @staticmethod
    def norm(a, ord=None, axis=None, keepdims=False):
        a = asarray(a)
        f = {None: lambda v: _m.sqrt(sum([x * x for x in v])), 2: lambda v: _m.sqrt(sum([x * x for x in v])), 1: lambda v: sum([abs_(x) for x in v]), inf: lambda v: max([abs_(x) for x in v])}[ord]
        return _reduce(a, f, axis, keepdims, float64)

    @staticmethod
    def solve(a, b):
        a, b = asarray(a, float64), asarray(b, float64)
        n = len(a)
        one = b.ndim == 1
        m = [list(r) + (list(x) if not one else [x]) for r, x in zip(a.tolist(), b.tolist())]
        for i in range(n):
            p = max(range(i, n), key=lambda r: abs_(m[r][i]))
            if abs_(m[p][i]) < 1e-14:
                raise linalg.LinAlgError("Singular matrix")
            m[i], m[p] = m[p], m[i]
            d = m[i][i]
            m[i] = [x / d for x in m[i]]
            for r in range(n):
                if r != i and m[r][i]:
                    k = m[r][i]
                    m[r] = [x - k * y for x, y in zip(m[r], m[i])]
        r = array([row[n:] for row in m])
        return r.ravel() if one else r

    @staticmethod
    def inv(a):
        return linalg.solve(a, eye(len(asarray(a))))

    @staticmethod
    def det(a):
        m = asarray(a, float64).tolist()
        n = len(m)
        d = 1.0
        for i in range(n):
            p = max(range(i, n), key=lambda r: abs_(m[r][i]))
            if m[p][i] == 0:
                return 0.0
            if p != i:
                m[i], m[p] = m[p], m[i]
                d = -d
            d *= m[i][i]
            for r in range(i + 1, n):
                k = m[r][i] / m[i][i]
                m[r] = [x - k * y for x, y in zip(m[r], m[i])]
        return d


def seterr(**k):
    return {}


class errstate:
    def __init__(self, **k):
        pass

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


def set_printoptions(**k):
    pass


def ndenumerate(a):
    a = asarray(a)
    st = _strides(a._shape)
    return ((tuple(i // s % d for d, s in zip(a._shape, st)), x) for i, x in enumerate(a._v))


def ndindex(*shape):
    shape = _shape(shape[0] if len(shape) == 1 else shape)
    st = _strides(shape)
    return (tuple(i // s % d for d, s in zip(shape, st)) for i in range(_size(shape)))


class finfo:
    def __init__(self, t=float64):
        self.eps = 1.1920929e-07 if _dtype(t).name == "float32" else 2.220446049250313e-16
        self.max = 3.4028235e38 if _dtype(t).name == "float32" else 1.7976931348623157e308
        self.min = -self.max
