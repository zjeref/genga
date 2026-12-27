"""blf: text in Blender's window. There is none in a script: nothing is drawn."""

CLIPPING, MONOCHROME, ROTATION, SHADOW, WORD_WRAP = 2, 128, 1, 4, 32
_size = {}


def size(fontid, size, dpi=72):
    _size[fontid] = size


def dimensions(fontid, text):
    s = _size.get(fontid, 12)
    return 0.55 * s * max((len(l) for l in text.split("\n")), default=0), 0.7 * s


def load(filepath):
    return 0


def _nothing(*a, **k):
    pass


unload = draw = position = color = rotation = shadow = shadow_offset = enable = disable = clipping = aspect = word_wrap = _nothing
