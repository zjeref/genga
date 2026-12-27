"""bpy_extras.node_shader_utils"""

from mathutils import Color


class ShaderWrapper:
    pass


def rgb_to_rgba(rgb):
    return list(rgb) + [1.0]


def rgba_to_rgb(rgba):
    return Color(rgba[:3])


def _number(name):
    return property(lambda s: s._get(name), lambda s, v: s._set(name, v))


class PrincipledBSDFWrapper(ShaderWrapper):
    """Short names for the main settings of a material"""

    def __init__(self, material, is_readonly=True, use_nodes=True):
        self.material = material
        if use_nodes and not is_readonly:
            material.use_nodes = True
        self.node_principled_bsdf = next((n for n in material.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None) if material.node_tree else None
        self.node_out = next((n for n in material.node_tree.nodes if n.type == "OUTPUT_MATERIAL"), None) if material.node_tree else None

    def _get(self, n):
        return self.node_principled_bsdf.inputs[n].default_value

    def _set(self, n, v):
        self.node_principled_bsdf.inputs[n].default_value = v

    @property
    def base_color(self):
        return rgba_to_rgb(self._get("Base Color"))

    @base_color.setter
    def base_color(self, c):
        self._set("Base Color", (*c[:3], 1.0))

    roughness = _number("Roughness")
    metallic = _number("Metallic")
    ior = _number("IOR")
    transmission = _number("Transmission Weight")
    alpha = _number("Alpha")
    specular = _number("Specular IOR Level")
    emission_strength = _number("Emission Strength")

    @property
    def emission_color(self):
        return rgba_to_rgb(self._get("Emission Color"))

    @emission_color.setter
    def emission_color(self, c):
        self._set("Emission Color", (*c[:3], 1.0))
