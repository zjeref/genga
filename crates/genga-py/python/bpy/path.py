"""bpy.path"""

import os

import _genga as K

extensions_image = frozenset((".png", ".jpg", ".jpeg", ".bmp", ".tga", ".hdr", ".exr", ".tif", ".tiff", ".webp"))
extensions_movie = frozenset((".mp4", ".mov", ".mkv", ".webm", ".avi", ".m4v"))
extensions_audio = frozenset((".wav", ".mp3", ".ogg", ".flac", ".m4a", ".aac"))


def abspath(path, *, start=None, library=None):
    """`//` is the folder of the open file."""
    path = os.fspath(path)
    if path.startswith("//"):
        if start:
            return os.path.join(os.fspath(start), path[2:])
        f = K.file()
        return os.path.join(os.path.dirname(f), path[2:]) if f else path[2:]
    return path


def relpath(path, *, start=None):
    path = os.fspath(path)
    if path.startswith("//"):
        return path
    if start is None:
        f = K.file()
        if not f:
            return path
        start = os.path.dirname(f)
    return "//" + os.path.relpath(path, start)


def is_subdir(path, directory):
    p, d = os.path.normpath(abspath(path)), os.path.normpath(abspath(directory))
    return p != d and p.startswith(d.rstrip(os.sep) + os.sep)


def basename(path):
    path = path[2:] if path[:2] == "//" else path
    return os.path.basename(path)


def clean_name(name, *, replace="_"):
    return "".join(c if c.isalnum() or c in "-_" else replace for c in name)


def display_name(name, *, has_ext=True, title_case=True):
    if has_ext:
        name = os.path.splitext(basename(name))[0]
    name = name.replace("_colon_", ":").replace("_plus_", "+").replace("_slash_", "/").lstrip("_").replace("_", " ").strip()
    return name.title() if title_case and name.islower() else name


def display_name_to_filepath(name):
    return name.replace(":", "_colon_").replace("+", "_plus_").replace("/", "_slash_")


def display_name_from_filepath(name):
    return os.path.splitext(basename(name))[0]


def ensure_ext(filepath, ext, *, case_sensitive=False):
    a, b = (filepath, ext) if case_sensitive else (filepath.lower(), ext.lower())
    return filepath if a.endswith(b) else filepath + ext


def resolve_ncase(path):
    return path


def native_pathsep(path):
    return path.replace("\\", "/") if os.sep == "/" else path.replace("/", "\\")


def reduce_dirs(dirs):
    dirs = sorted({os.path.normpath(abspath(d)) for d in dirs}, key=len)
    return [d for i, d in enumerate(dirs) if not any(is_subdir(d, x) for x in dirs[:i])]


def module_names(path, *, recursive=False, package=""):
    out = []
    for n in sorted(os.listdir(path)):
        f = os.path.join(path, n)
        if n.endswith(".py") and n != "__init__.py":
            out.append((n[:-3], f))
        elif os.path.isfile(os.path.join(f, "__init__.py")):
            out.append((n, os.path.join(f, "__init__.py")))
    return out
