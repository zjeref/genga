"""bpy.utils.previews: icons for the interface; there is none in a script."""


class _Preview:
    icon_id = 0
    image_size = (0, 0)


class ImagePreviewCollection(dict):
    def load(self, name, path, path_type, force_reload=False):
        self[name] = p = _Preview()
        return p

    def new(self, name):
        self[name] = p = _Preview()
        return p

    def close(self):
        self.clear()


def new():
    return ImagePreviewCollection()


def remove(pcoll):
    pcoll.clear()
