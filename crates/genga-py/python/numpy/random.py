"""numpy.random: `seed`, `rand`, `uniform`, `randint` and `randn` give the same numbers as NumPy;
`default_rng` gives other (but repeatable) ones."""

import math
import random as _random


def _np():
    import numpy

    return numpy


class RandomState:
    def __init__(self, seed=None):
        self._r = _random.Random()
        self._gauss = None
        self.seed(0 if seed is None else seed)

    def seed(self, seed=0):
        self._gauss = None
        s = int(seed or 0) & 0xFFFFFFFF
        mt = [s]
        for i in range(1, 624):
            s = (1812433253 * (s ^ (s >> 30)) + i) & 0xFFFFFFFF
            mt.append(s)
        self._r.setstate((3, (*mt, 624), None))

    def _many(self, f, size):
        if size is None:
            return f()
        np = _np()
        s = (size,) if isinstance(size, int) else tuple(size)
        return np.array([f() for _ in range(math.prod(s))]).reshape(s)

    def random(self, size=None):
        return self._many(self._r.random, size)

    random_sample = sample = ranf = random

    def rand(self, *shape):
        return self.random(shape or None)

    def _pairs(self, a, b, size, f):
        """f(a, b) for numbers or arrays of parameters"""
        if isinstance(a, (int, float)) and isinstance(b, (int, float)):
            return self._many(lambda: f(a, b), size)
        np = _np()
        s = np.broadcast_shapes(np.shape(a), np.shape(b)) if size is None else (size,) if isinstance(size, int) else tuple(size)
        return np.array([f(x, y) for x, y in zip(np.broadcast_to(a, s).ravel(), np.broadcast_to(b, s).ravel())]).reshape(s)

    def uniform(self, low=0.0, high=1.0, size=None):
        return self._pairs(low, high, size, lambda a, b: a + (b - a) * self._r.random())

    def _normal(self):
        if self._gauss is not None:
            g, self._gauss = self._gauss, None
            return g
        while True:
            x, y = 2.0 * self._r.random() - 1.0, 2.0 * self._r.random() - 1.0
            r = x * x + y * y
            if 0.0 < r < 1.0:
                f = math.sqrt(-2.0 * math.log(r) / r)
                self._gauss = f * x
                return f * y

    def normal(self, loc=0.0, scale=1.0, size=None):
        return self._pairs(loc, scale, size, lambda a, b: a + b * self._normal())

    def standard_normal(self, size=None):
        return self._many(self._normal, size)

    def randn(self, *shape):
        return self.standard_normal(shape or None)

    def _below(self, n):
        mask = (1 << (n - 1).bit_length()) - 1
        if not mask:
            return 0
        while True:
            v = self._r.getrandbits(32) & mask if mask <= 0xFFFFFFFF else (self._r.getrandbits(32) << 32 | self._r.getrandbits(32)) & mask
            if v < n:
                return v

    def randint(self, low, high=None, size=None, dtype=None):
        if high is None:
            low, high = 0, low
        if high <= low:
            raise ValueError("low >= high")
        return self._many(lambda: int(low) + self._below(int(high) - int(low)), size)

    def integers(self, low, high=None, size=None, dtype=None, endpoint=False):
        if high is None:
            low, high = 0, low
        return self.randint(low, high + 1 if endpoint else high, size)

    def permutation(self, x):
        np = _np()
        a = np.arange(x) if isinstance(x, int) else np.array(x)
        self.shuffle(a)
        return a

    def shuffle(self, x):
        n = len(x)
        for i in reversed(range(1, n)):
            j = self._below(i + 1)
            if i != j:
                a = x[i].copy() if hasattr(x[i], "copy") else x[i]
                x[i] = x[j]
                x[j] = a

    def choice(self, a, size=None, replace=True, p=None):
        np = _np()
        a = np.arange(a) if isinstance(a, int) else np.asarray(a)
        n = len(a)
        if p is not None:
            total = 0.0
            cdf = []
            for x in p:
                total += x
                cdf.append(total)
            import bisect

            if replace:
                return self._pick(a, self._many(lambda: min(bisect.bisect_right(cdf, self._r.random() * total), n - 1), size))
            w = list(p)
            got = []
            for _ in range(size if isinstance(size, int) else math.prod(size or (1,))):
                i = self._r.choices(range(n), w)[0]
                w[i] = 0.0
                got.append(i)
            return self._pick(a, np.array(got))
        if replace:
            return self._pick(a, self._many(lambda: self._below(n), size))
        k = 1 if size is None else size if isinstance(size, int) else math.prod(size)
        if k > n:
            raise ValueError("Cannot take a larger sample than population when 'replace=False'")
        i = self.permutation(n)[:k]
        return a[int(i[0])] if size is None else a[i].reshape(size)

    def _pick(self, a, i):
        return a[i]

    def exponential(self, scale=1.0, size=None):
        return self._many(lambda: -scale * math.log(1.0 - self._r.random()), size)

    def triangular(self, left, mode, right, size=None):
        return self._many(lambda: self._r.triangular(left, right, mode), size)

    def beta(self, a, b, size=None):
        return self._many(lambda: self._r.betavariate(a, b), size)

    def poisson(self, lam=1.0, size=None):
        def f():
            l, k, p = math.exp(-lam), 0, 1.0
            while True:
                p *= self._r.random()
                if p <= l:
                    return k
                k += 1

        return self._many(f, size)


Generator = RandomState


def default_rng(seed=None):
    return RandomState(12345 if seed is None else seed)


_state = RandomState(0)
for _n in dir(RandomState):
    if not _n.startswith("_"):
        globals()[_n] = getattr(_state, _n)
del _n
