"""The scene, its render settings, view layers, the context and `bpy.data`."""

import os

import _genga as K
from mathutils import Color, Euler, Matrix, Vector, _live

from . import _anim, _datas, _meshes, _nodes, _objects, _rna, app
from ._objects import Object, Objects, loose, master, visible_names
from ._rna import (
    ID, Arr, Array, Const, Enum, Flag, Ghost, IDs, Num, Prop, Ref, Sub, Text, Vec, _ghost, _key, bpy_prop_collection, bpy_struct, by_name, call, enum_error, ghosts, gone, hint, note, quote,
    register, remove_ids, unlinked, unsupported,
)


class Nil:
    """Stands for a part of Blender's window: takes everything, does nothing."""

    def __init__(self, what="this"):
        self.__dict__["_what"] = what

    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        v = self.__dict__[n] = Nil(f"{self._what}.{n}")
        return v

    def __setattr__(self, n, v):
        self.__dict__[n] = v

    def __call__(self, *a, **k):
        return Nil(self._what + "()")

    def __getitem__(self, k):
        return Nil(f"{self._what}[{k!r}]")

    def __setitem__(self, k, v):
        pass

    def __iter__(self):
        return iter(())

    def __len__(self):
        return 0

    def __bool__(self):
        return False

    def __contains__(self, k):
        return False

    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False

    def __repr__(self):
        return f"<{self._what}: part of Blender's window, without effect in Genga>"


# ---------------------------------------------------------------- render settings

ENGINES = {"CYCLES": "PATH", "BLENDER_EEVEE": "FAST", "BLENDER_EEVEE_NEXT": "FAST", "BLENDER_WORKBENCH": "SOLID", "TOON": "TOON", "PATH": "PATH", "FAST": "FAST", "SOLID": "SOLID"}
ENGINE_BACK = {"PATH": "CYCLES", "FAST": "BLENDER_EEVEE", "SOLID": "BLENDER_WORKBENCH", "TOON": "TOON"}


def engine():
    return K.get("scene", "Scene", "render.engine")


def memory():
    return _ghost.setdefault(("scene", "Scene", "samples"), {})


class _Samples:
    """Cycles and EEVEE have their own number of samples; Genga keeps the one of the engine in use."""

    def __init__(self, own, default):
        self.own = own
        self.default = default

    def __get__(self, o, t=None):
        if o is None:
            return self
        if engine() == self.own:
            return o._get("samples")
        return memory().get(self.own, self.default)

    def __set__(self, o, v):
        if not isinstance(v, (int, float)):
            raise TypeError(f"bpy_struct: item.attr = val: samples expected an int type, not {type(v).__name__}")
        memory()[self.own] = int(v)
        if engine() == self.own:
            o._set("samples", int(v))


class ImageFormatSettings(bpy_struct):
    __slots__ = ()
    FORMATS = {
        "PNG": ".png", "JPEG": ".jpg", "BMP": ".bmp", "TARGA": ".tga", "TARGA_RAW": ".tga", "OPEN_EXR": ".exr", "OPEN_EXR_MULTILAYER": ".exr", "HDR": ".hdr", "TIFF": ".tif", "WEBP": ".webp",
        "FFMPEG": ".mp4", "JPEG2000": ".jp2", "CINEON": ".cin", "DPX": ".dpx", "IRIS": ".rgb", "AVIF": ".avif", "AVI_JPEG": ".avi", "AVI_RAW": ".avi",
    }

    @property
    def file_format(self):
        return _ghost.get(_key(self), {}).get("file_format", "PNG")

    @file_format.setter
    def file_format(self, v):
        if v not in self.FORMATS:
            raise enum_error("ImageFormatSettings", "file_format", v, self.FORMATS)
        _ghost.setdefault(_key(self), {})["file_format"] = v

    @property
    def media_type(self):
        return "VIDEO" if self.file_format == "FFMPEG" else "IMAGE"

    @media_type.setter
    def media_type(self, v):
        if v == "VIDEO":
            self.file_format = "FFMPEG"
        elif v == "IMAGE" and self.file_format == "FFMPEG":
            self.file_format = "PNG"


ghosts(ImageFormatSettings, "ImageFormatSettings")


class FFmpegSettings(bpy_struct):
    __slots__ = ()


ghosts(FFmpegSettings, "FFmpegSettings")


class RenderSettings(bpy_struct):
    """`scene.render`"""

    __slots__ = ()
    resolution_x = Num()
    resolution_y = Num()
    resolution_percentage = Num()
    film_transparent = Flag()
    use_motion_blur = Flag()
    motion_blur_shutter = Num()
    filter_size = Num("filter_width")
    filepath = Text()
    image_settings = property(lambda s: ImageFormatSettings(s._id, "image_settings."))
    ffmpeg = property(lambda s: FFmpegSettings(s._id, "ffmpeg."))
    bake = property(lambda s: Nil("scene.render.bake"))
    views = Const(())

    @property
    def engine(self):
        return ENGINE_BACK[self._get("engine")]

    @engine.setter
    def engine(self, v):
        if v not in ENGINES:
            raise enum_error("RenderSettings", "engine", v, ("BLENDER_EEVEE", "BLENDER_WORKBENCH", "CYCLES", "TOON"))
        new = ENGINES[v]
        old = self._get("engine")
        if new != old:
            m = memory()
            m.setdefault(old, self._get("samples"))
            self._set("engine", new)
            if new in m or new == "FAST":
                self._set("samples", m.get(new, 64))

    @property
    def fps(self):
        return round(K.get("scene", "Scene", "fps") * self.fps_base)

    @fps.setter
    def fps(self, v):
        if not isinstance(v, (int, float)):
            raise TypeError(f"bpy_struct: item.attr = val: RenderSettings.fps expected an int type, not {type(v).__name__}")
        K.set("scene", "Scene", "fps", v / self.fps_base)

    @property
    def fps_base(self):
        return _ghost.get(_key(self), {}).get("fps_base", 1.0)

    @fps_base.setter
    def fps_base(self, v):
        f = self.fps
        _ghost.setdefault(_key(self), {})["fps_base"] = v
        K.set("scene", "Scene", "fps", f / v)

    @property
    def is_movie_format(self):
        return self.image_settings.file_format in ("FFMPEG", "AVI_JPEG", "AVI_RAW")

    @property
    def file_extension(self):
        return ImageFormatSettings.FORMATS[self.image_settings.file_format]

    def frame_path(self, frame=None, preview=False, view=""):
        from .ops import frame_file

        return frame_file(self, int(frame if frame is not None else by_name("scene", "Scene").frame_current))

    def use_file_extension_get(self):
        return True

    # settings of older versions
    tile_x = Ghost("tile_x", 256)
    tile_y = Ghost("tile_y", 256)
    use_antialiasing = Ghost("use_antialiasing", True)
    alpha_mode = Ghost("alpha_mode", "SKY")


ghosts(RenderSettings, "RenderSettings")


class _Caustics:
    """Two switches in Blender, one in Genga."""

    def __init__(self, name):
        self.name = name

    def __get__(self, o, t=None):
        if o is None:
            return self
        return _ghost.get(_key(o), {}).get(self.name, o._get("use_caustics"))

    def __set__(self, o, v):
        _ghost.setdefault(_key(o), {})[self.name] = bool(v)
        o._set("use_caustics", bool(o.caustics_reflective or o.caustics_refractive))


class CyclesRenderSettings(bpy_struct):
    """`scene.cycles`"""

    __slots__ = ()
    samples = _Samples("PATH", 4096)
    preview_samples = Num()
    use_adaptive_sampling = Flag()
    adaptive_threshold = Num()
    use_denoising = Flag()
    max_bounces = Num()
    diffuse_bounces = Num()
    glossy_bounces = Num()
    transmission_bounces = Num()
    transparent_max_bounces = Num()
    volume_bounces = Num()
    sample_clamp_direct = Num()
    sample_clamp_indirect = Num()
    blur_glossy = Num()
    seed = Num()
    use_animated_seed = Flag()
    filter_width = Num()
    film_transparent = Flag()
    caustics_reflective = _Caustics("caustics_reflective")
    caustics_refractive = _Caustics("caustics_refractive")

    @property
    def device(self):
        return _ghost.get(_key(self), {}).get("device", "CPU" if self._get("device") == "CPU" else "GPU")

    @device.setter
    def device(self, v):
        if v not in ("CPU", "GPU"):
            raise enum_error("CyclesRenderSettings", "device", v, ("CPU", "GPU"))
        _ghost.setdefault(_key(self), {})["device"] = v
        self._set("device", "CPU" if v == "CPU" else "AUTO")

    @property
    def denoiser(self):
        return _ghost.get(_key(self), {}).get("denoiser", "OPENIMAGEDENOISE")

    @denoiser.setter
    def denoiser(self, v):
        if v not in ("OPTIX", "OPENIMAGEDENOISE", "NLM"):
            raise enum_error("CyclesRenderSettings", "denoiser", v, ("OPTIX", "OPENIMAGEDENOISE"))
        _ghost.setdefault(_key(self), {})["denoiser"] = v


for _n, _v in dict(
    feature_set="SUPPORTED", shading_system=False, progressive="PATH", preview_pause=False, use_preview_denoising=False, preview_denoiser="AUTO", denoising_input_passes="RGB_ALBEDO_NORMAL",
    denoising_prefilter="ACCURATE", denoising_quality="HIGH", denoising_use_gpu=True, preview_denoising_start_sample=1, adaptive_min_samples=0, time_limit=0.0, use_preview_adaptive_sampling=True,
    preview_adaptive_threshold=0.1, preview_adaptive_min_samples=0, sampling_pattern="TABULATED_SOBOL", scrambling_distance=1.0, auto_scrambling_distance=False, use_light_tree=True,
    light_sampling_threshold=0.01, min_light_bounces=0, min_transparent_bounces=0, volume_step_rate=1.0, volume_preview_step_rate=1.0, volume_max_steps=1024, volume_biased=False, dicing_rate=1.0,
    preview_dicing_rate=8.0, max_subdivisions=12, dicing_camera=None, offscreen_dicing_scale=4.0, film_exposure=1.0, film_transparent_glass=False, film_transparent_roughness=0.1,
    pixel_filter_type="BLACKMAN_HARRIS", rolling_shutter_type="NONE", rolling_shutter_duration=0.1, use_auto_tile=True, tile_size=2048, use_fast_gi=False, fast_gi_method="REPLACE",
    ao_bounces=1, ao_bounces_render=1, debug_use_spatial_splits=False, debug_use_hair_bvh=True, debug_bvh_type="DYNAMIC_BVH", debug_bvh_time_steps=0, direct_light_sampling_type="MULTIPLE_IMPORTANCE_SAMPLING",
    sample_offset=0, use_sample_subset=False, use_guiding=False, guiding_training_samples=128, use_surface_guiding=True, use_volume_guiding=True, bake_type="COMBINED", use_camera_cull=False,
    camera_cull_margin=0.1, use_distance_cull=False, distance_cull_margin=50.0, texture_limit="OFF", texture_limit_render="OFF", aa_samples=128, preview_aa_samples=32, use_square_samples=False,
    caustics=True, no_caustics=False, use_progressive_refine=False, use_layer_samples="USE",
).items():
    type.__setattr__(CyclesRenderSettings, _n, Ghost(_n, _v))


class RaytraceEEVEE(bpy_struct):
    __slots__ = ()


ghosts(RaytraceEEVEE, "RaytraceEEVEE")


class SceneEEVEE(bpy_struct):
    """`scene.eevee`"""

    __slots__ = ()
    taa_render_samples = _Samples("FAST", 64)
    ray_tracing_options = property(lambda s: RaytraceEEVEE(s._id, "eevee_rt."))

    # glow was here until Blender 4.1
    @property
    def use_bloom(self):
        return K.get("scene", "Scene", "post.bloom") > 0

    @use_bloom.setter
    def use_bloom(self, v):
        K.set("scene", "Scene", "post.bloom", self.bloom_intensity if v else 0.0)

    @property
    def bloom_intensity(self):
        return _ghost.get(_key(self), {}).get("bloom", 0.05)

    @bloom_intensity.setter
    def bloom_intensity(self, v):
        _ghost.setdefault(_key(self), {})["bloom"] = v
        if self.use_bloom:
            K.set("scene", "Scene", "post.bloom", v)

    @property
    def bloom_threshold(self):
        return K.get("scene", "Scene", "post.bloom_threshold")

    @bloom_threshold.setter
    def bloom_threshold(self, v):
        K.set("scene", "Scene", "post.bloom_threshold", v)

    @property
    def bloom_color(self):
        return tuple(K.get("scene", "Scene", "post.bloom_color"))

    @bloom_color.setter
    def bloom_color(self, v):
        K.set("scene", "Scene", "post.bloom_color", list(v)[:3])


for _n, _v in dict(
    bloom_radius=6.5, bloom_knee=0.5, bloom_clamp=0.0, use_gtao=False, gtao_distance=0.2, gtao_factor=1.0, gtao_quality=0.25, use_gtao_bent_normals=True, use_gtao_bounce=True, use_ssr=False,
    use_ssr_refraction=False, use_ssr_halfres=True, ssr_quality=0.25, ssr_max_roughness=0.5, ssr_thickness=0.2, ssr_border_fade=0.075, ssr_firefly_fac=10.0, shadow_cubemap_size="512",
    shadow_cascade_size="1024", use_shadow_high_bitdepth=False, use_soft_shadows=True, use_motion_blur=False, use_volumetric_lights=True, use_volumetric_shadows=False, gi_auto_bake=False, sss_samples=7,
    use_sss_jitter=False, use_dof=False, use_shadows=True,
).items():
    type.__setattr__(SceneEEVEE, _n, Ghost(_n, _v))
ghosts(SceneEEVEE, "SceneEEVEE")


class ColorManagedViewSettings(bpy_struct):
    """`scene.view_settings`"""

    __slots__ = ()
    exposure = Num()
    gamma = Num()
    VIEWS = {
        "Filmic Log": "Filmic", "Khronos PBR Neutral": "Standard", "False Color": "Standard", "ACES 1.3": "AgX", "ACES 2.0": "AgX", "Default": "Standard",
    }

    @property
    def view_transform(self):
        return self._get("view_transform")

    @view_transform.setter
    def view_transform(self, v):
        names = ("Standard", "Khronos PBR Neutral", "AgX", "Filmic", "Filmic Log", "False Color", "Raw")
        if v in self.VIEWS:
            note(f"the view transform '{v}'", f"'{self.VIEWS[v]}' is used")
            v = self.VIEWS[v]
        if v not in names:
            raise enum_error("ColorManagedViewSettings", "view_transform", v, names)
        self._set("view_transform", v)

    @property
    def look(self):
        l = self._get("look")
        return l if l == "None" or self.view_transform != "AgX" else "AgX - " + l.strip()

    @look.setter
    def look(self, v):
        if not isinstance(v, str):
            raise TypeError(f"bpy_struct: item.attr = val: ColorManagedViewSettings.look expected a string enum, not {type(v).__name__}")
        w = v.partition(" - ")[2] or v
        w = {"Base Contrast": "None", "Medium Contrast": "None", "NONE": "None", "Very Low Contrast": "Low Contrast"}.get(w, w)
        names = ("None", "Very High Contrast", "High Contrast", "Medium High Contrast", "Medium Low Contrast", "Low Contrast", "Punchy", "Greyscale")
        if w not in names:
            raise enum_error("ColorManagedViewSettings", "look", v, names)
        self._set("look", w)

    use_curve_mapping = Ghost("use_curve_mapping", False, False)
    curve_mapping = property(lambda s: Nil("scene.view_settings.curve_mapping"))


ghosts(ColorManagedViewSettings, "ColorManagedViewSettings")


class ColorManagedDisplaySettings(bpy_struct):
    __slots__ = ()
    display_device = Ghost("display_device", "sRGB")


ghosts(ColorManagedDisplaySettings, "ColorManagedDisplaySettings")


class UnitSettings(bpy_struct):
    __slots__ = ()


ghosts(UnitSettings, "UnitSettings")


class _Shading(bpy_struct):
    __slots__ = ()


ghosts(_Shading, "View3DShading", "SceneDisplay")


class SceneDisplay(bpy_struct):
    __slots__ = ()
    shading = property(lambda s: _Shading(s._id, "display_shading."))


ghosts(SceneDisplay, "SceneDisplay")


class ToolSettings(bpy_struct):
    """`scene.tool_settings`"""

    __slots__ = ()
    mesh_select_mode = Array(size=3, kind=bool)
    use_snap = Flag()
    use_proportional_edit = Flag()
    proportional_size = Num()
    transform_pivot_point = Enum()
    use_keyframe_insert_auto = Flag()

    @property
    def proportional_edit_falloff(self):
        return self._get("proportional_falloff")

    @proportional_edit_falloff.setter
    def proportional_edit_falloff(self, v):
        self._set("proportional_falloff", v)

    image_paint = property(lambda s: Nil("tool_settings.image_paint"))
    sculpt = property(lambda s: Nil("tool_settings.sculpt"))
    weight_paint = property(lambda s: Nil("tool_settings.weight_paint"))
    vertex_paint = property(lambda s: Nil("tool_settings.vertex_paint"))


ghosts(ToolSettings, "ToolSettings")


class RigidBodyWorld(bpy_struct):
    """`scene.rigidbody_world`: Genga simulates whatever has a rigid body, with the scene's gravity"""

    __slots__ = ()
    point_cache = property(_objects.cache)
    enabled = Ghost("enabled", True)
    substeps_per_frame = Ghost("substeps_per_frame", 10)
    steps_per_second = Ghost("steps_per_second", 60)
    solver_iterations = Ghost("solver_iterations", 10)
    time_scale = Ghost("time_scale", 1.0, False)
    use_split_impulse = Ghost("use_split_impulse", False)
    effector_weights = property(lambda s: _objects.EffectorWeights(s))

    @property
    def collection(self):
        return _RigidCollection()

    @collection.setter
    def collection(self, c):
        pass


class _RigidCollection:
    """The collection of rigid bodies; linking an object makes it one."""

    name = "RigidBodyWorld"

    @property
    def objects(self):
        return _RigidObjects()


class _RigidObjects(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return [n for n in K.names("objects") if K.get("objects", n, "rigid_body") is not None]

    def _make(self, name, i):
        return by_name("objects", name)

    def link(self, ob):
        from .ops import add_rigid_body

        if K.get("objects", ob.name, "rigid_body") is None:
            add_rigid_body(ob, "ACTIVE")

    def unlink(self, ob):
        K.set("objects", ob.name, "rigid_body", None)


# ---------------------------------------------------------------- markers


class TimelineMarker(bpy_struct):
    __slots__ = ()
    name = Text()
    frame = Num()
    camera = Ref("camera", "objects")

    @property
    def frame(self):
        return round(self._get("frame"))

    @frame.setter
    def frame(self, v):
        self._set("frame", v)

    select = Ghost("select", False)


class TimelineMarkers(bpy_prop_collection):
    __slots__ = ()
    _at = ("scene", "Scene", "markers")

    def _names(self):
        return [m["name"] for m in K.get(*self._at)]

    def _make(self, name, i):
        return TimelineMarker(self._o, f"markers[{i}].")

    def new(self, name, frame=1):
        K.list_insert(*self._at, None, dict(name=name, frame=float(frame)))
        return self._make(name, len(self) - 1)

    def remove(self, m):
        K.list_remove(*self._at, int(m._p[8:-2]))

    def clear(self):
        K.set(*self._at, [])


# ---------------------------------------------------------------- video sequencer


class StripTransform:
    def __init__(self, s):
        self._s = s

    def _size(self):
        r = by_name("scene", "Scene").render
        return r.resolution_x, r.resolution_y

    def _loc(self, i):
        l = self._s._get("location") if self._s._field("location") else None
        return ((l[i] - 0.5) * self._size()[i]) if l else 0.0

    def _put(self, i, v):
        if self._s._field("location"):
            l = self._s._get("location") or [0.5, 0.5]
            l[i] = 0.5 + v / self._size()[i]
            self._s._set("location", l)

    offset_x = property(lambda s: s._loc(0), lambda s, v: s._put(0, v))
    offset_y = property(lambda s: s._loc(1), lambda s, v: s._put(1, v))

    @property
    def scale_x(self):
        return self._s._get("scale") if self._s._field("scale") else 1.0

    @scale_x.setter
    def scale_x(self, v):
        if self._s._field("scale"):
            self._s._set("scale", v)

    scale_y = scale_x
    rotation = 0.0


class Strip(bpy_struct):
    """A strip of the sequencer"""

    __slots__ = ()
    name = Text()
    channel = Num()
    mute = Flag()

    def _json(self):
        return K.get("scene", "Scene", self._p.rstrip("."))

    def _field(self, n):
        return n in self._json()

    TYPES = {"SOUND": "SOUND", "TEXT": "TEXT", "IMAGE": "IMAGE", "MOVIE": "MOVIE", "COLOR": "COLOR", "SCENE": "SCENE", "EFFECT": "ADJUSTMENT"}

    @property
    def type(self):
        return self.TYPES[self._get("type")]

    @property
    def frame_start(self):
        return self._get("frame_start")

    @frame_start.setter
    def frame_start(self, v):
        d = v - self._get("frame_start")
        self._set("frame_start", v)
        self._set("frame_end", self._get("frame_end") + d)

    @property
    def frame_final_start(self):
        return round(self._get("frame_start"))

    @frame_final_start.setter
    def frame_final_start(self, v):
        if self._get("type") == "SOUND":  # the sound stays where it is, its start is cut
            self._set("offset", max(self._get("offset") + (v - self._get("frame_start")) / K.get("scene", "Scene", "fps"), 0.0))
        self._set("frame_start", v)

    @property
    def frame_final_end(self):
        return round(self._get("frame_end"))

    @frame_final_end.setter
    def frame_final_end(self, v):
        self._set("frame_end", v)

    frame_end = right_handle = frame_final_end
    left_handle = frame_final_start

    @property
    def frame_final_duration(self):
        return self.frame_final_end - self.frame_final_start

    @frame_final_duration.setter
    def frame_final_duration(self, v):
        self._set("frame_end", self._get("frame_start") + v)

    frame_duration = duration = frame_final_duration

    @property
    def blend_alpha(self):
        return self._get("opacity") if self._field("opacity") else self._json().get("color", [1, 1, 1, 1])[3]

    @blend_alpha.setter
    def blend_alpha(self, v):
        if self._field("opacity"):
            self._set("opacity", v)

    blend_type = Ghost("blend_type", "ALPHA_OVER")
    transform = property(StripTransform)
    crop = property(lambda s: Nil("strip.crop"))
    volume = Num()
    pan = Num()
    pitch = Num()
    text = Text()

    @property
    def sound(self):
        return by_name("sounds", self._get("sound"))

    @property
    def filepath(self):
        return self._get("filepath")

    @property
    def font_size(self):
        return self._get("size") * by_name("scene", "Scene").render.resolution_y

    @font_size.setter
    def font_size(self, v):
        self._set("size", v / by_name("scene", "Scene").render.resolution_y)

    @property
    def location(self):
        return Vector(self._get("location") or (0.5, 0.0))

    @location.setter
    def location(self, v):
        self._set("location", list(v)[:2])

    @property
    def color(self):
        c = self._get("color")
        return Arr(lambda: self._get("color"), lambda v: self._set("color", v)) if self._get("type") == "TEXT" else tuple(c[:3])

    @color.setter
    def color(self, v):
        v = [float(x) for x in v]
        self._set("color", v + [1.0] * (4 - len(v)))

    def keyframe_insert(self, data_path, index=-1, frame=None, group="", **k):
        n = {"blend_alpha": "opacity", "volume": "volume"}.get(data_path)
        if n is None:
            raise TypeError(f'bpy_struct.keyframe_insert() property "{data_path}" of strips cannot be animated in Genga (volume and blend_alpha can)')
        return self._id.keyframe_insert(f"{self._p}{n}", index, frame)


for _n in ("use_shadow", "shadow_color", "use_box", "box_color", "wrap_width", "alignment_x", "alignment_y", "anchor_x", "anchor_y", "use_bold", "use_italic", "use_translation", "select", "lock",
           "use_flip_x", "use_flip_y", "speed_factor", "show_waveform", "color_multiply", "color_saturation", "strobe", "use_float", "use_reverse_frames", "use_linear", "shadow_angle", "outline_width"):
    if _n not in Strip.__dict__:
        type.__setattr__(Strip, _n, Ghost(_n, None))


def sound_frames(path, fps):
    """Length of a sound file in frames."""
    try:
        import wave

        with wave.open(path) as w:
            return max(round(w.getnframes() / w.getframerate() * fps), 1)
    except Exception:
        return None


class Strips(bpy_prop_collection):
    __slots__ = ()
    _at = ("scene", "Scene", "strips")

    def _names(self):
        return [s["name"] for s in K.get(*self._at)]

    def _make(self, name, i):
        return Strip(self._o._id, f"strips[{i}].")

    def _add(self, name, channel, start, end, **v):
        from ._objects import unique

        K.list_insert(*self._at, None, dict(name=unique(name, self._names()), channel=int(channel), frame_start=float(start), frame_end=float(end), **v))
        return self._make(name, len(self) - 1)

    def new_sound(self, name, filepath, channel, frame_start):
        s = _datas.Sounds("sounds").load(filepath)
        fps = K.get("scene", "Scene", "fps")
        n = sound_frames(K.path(filepath), fps)
        if n is None:
            try:
                n = max(round(K.call("sound.info", dict(sound=s.name))["result"]["duration"] * fps), 1)
            except (RuntimeError, KeyError, TypeError):
                n = max(K.get("scene", "Scene", "frame_end") - frame_start + 1, 1)
        return self._add(name, channel, frame_start, frame_start + n, type="SOUND", sound=s.name)

    def new_image(self, name, filepath, channel, frame_start, fit_method="ORIGINAL"):
        i = _datas.Images("images").load(filepath, check_existing=True)
        return self._add(name, channel, frame_start, frame_start + 25, type="IMAGE", image=i.name)

    def new_movie(self, name, filepath, channel, frame_start, fit_method="ORIGINAL"):
        if not os.path.exists(K.path(filepath)):
            raise RuntimeError(f"Error: Cannot read '{filepath}': No such file or directory")
        return self._add(name, channel, frame_start, K.get("scene", "Scene", "frame_end") + 1, type="MOVIE", filepath=filepath)

    def new_effect(self, name, type, channel, frame_start, frame_end=0, length=0, input1=None, input2=None, seq1=None, seq2=None):
        end = frame_start + length if length else frame_end or frame_start + 25
        if type == "TEXT":
            return self._add(name, channel, frame_start, end, type="TEXT", text="Text")
        if type == "COLOR":
            return self._add(name, channel, frame_start, end, type="COLOR", color=[0.0, 0.0, 0.0, 1.0])
        if type in ("CROSS", "GAMMA_CROSS") and (input1 or seq1) and (input2 or seq2):
            a, b = input1 or seq1, input2 or seq2
            n = max(a.frame_final_end - b.frame_final_start, 1)
            b._set("fade_in", n)
            return b
        raise unsupported(f"sequencer effect {type}", "TEXT, COLOR and CROSS work; for more use strips with fade_in and fade_out: genga.ops.strip.add(...).")

    def new_scene(self, *a, **k):
        raise unsupported("scene strips from bpy", "Save each shot as its own .genga file and use genga.ops.strip.add(type='SCENE', filepath=...).")

    new_clip = new_mask = new_meta = new_scene

    def remove(self, s):
        K.list_remove(*self._at, int(s._p[7:-2]))


class SequenceEditor(bpy_struct):
    __slots__ = ()
    strips = property(Strips)
    strips_all = sequences = sequences_all = strips
    channels = Const(())
    active_strip = property(lambda s: None, lambda s, v: None)


ghosts(SequenceEditor, "SequenceEditor")


# ---------------------------------------------------------------- compositor stand-in


class FakeSocket:
    def __init__(self, node, name):
        self.node = node
        self.name = self.identifier = name
        self.default_value = 0.0
        self.is_linked = False
        self.links = ()

    def keyframe_insert(self, *a, **k):
        return True


class FakeSockets:
    def __init__(self, node):
        self._node = node
        self._d = {}

    def __getitem__(self, k):
        return self._d.setdefault(k, FakeSocket(self._node, str(k)))

    def get(self, k, default=None):
        return self[k]

    def __iter__(self):
        return iter(self._d.values())

    def __contains__(self, k):
        return True

    def __len__(self):
        return len(self._d)

    def new(self, type, name):
        return self[name]


class FakeNode:
    """A compositor node: keeps what is set, has no effect."""

    def __init__(self, kind):
        self.bl_idname = self.type = kind
        self.name = self.label = kind.replace("CompositorNode", "")
        self.location = Vector((0, 0))
        self.inputs = FakeSockets(self)
        self.outputs = FakeSockets(self)

    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        v = self.__dict__[n] = Nil(f"{self.bl_idname}.{n}")
        return v


class FakeNodes(list):
    def new(self, type):
        if not type.startswith(("CompositorNode", "Node", "ShaderNode")):
            raise RuntimeError(f"Error: Node type {type} undefined")
        n = FakeNode(type)
        self.append(n)
        return n

    def get(self, k, default=None):
        return next((n for n in self if n.name == k), default)

    def __getitem__(self, k):
        if isinstance(k, str):
            n = self.get(k)
            if n is None:
                raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found')
            return n
        return list.__getitem__(self, k)

    def remove(self, n):
        list.remove(self, n)

    active = None


class FakeLinks(list):
    def new(self, a, b, *x, **k):
        l = (a, b)
        self.append(l)
        return l

    def remove(self, l):
        list.remove(self, l)


class FakeTree:
    bl_idname = "CompositorNodeTree"
    type = "COMPOSITING"

    def __init__(self, name="Compositing Nodetree"):
        self.name = name
        self.nodes = FakeNodes()
        self.links = FakeLinks()
        self.interface = Nil("node_tree.interface")
        self.use_opencl = False

    def update(self):
        pass


_compositor = {}


def compositor():
    if "tree" not in _compositor:
        t = _compositor["tree"] = FakeTree()
        a, b = t.nodes.new("CompositorNodeRLayers"), t.nodes.new("CompositorNodeComposite")
        a.name, b.name = "Render Layers", "Composite"
    return _compositor["tree"]


# ---------------------------------------------------------------- the scene


def _world():
    """The scene's world; Blender's start-up scene always has one. A file without any gets a black one, which
    looks the same: reading `scene.world` must not make the picture brighter."""
    n = K.get("scene", "Scene", "world")
    if n is None and not K.count("worlds"):
        n = K.new("worlds", "World", None)
        by_name("worlds", n).color = (0.0, 0.0, 0.0)
        K.set("scene", "Scene", "world", n)
    return n


class _Cursor(bpy_struct):
    __slots__ = ()
    location = Vec("cursor_location")
    rotation_euler = Vec("cursor_rotation", base=Euler)
    rotation_mode = Ghost("rotation_mode", "XYZ")

    @property
    def matrix(self):
        return Matrix.LocRotScale(self.location, self.rotation_euler, None)

    @matrix.setter
    def matrix(self, m):
        m = Matrix(m)
        self.location = m.translation
        self.rotation_euler = m.to_euler()


class SceneObjects(bpy_prop_collection):
    """`scene.objects`"""

    __slots__ = ()

    def _names(self):
        return visible_names()

    def _make(self, name, i):
        return by_name("objects", name)

    def __getitem__(self, k):
        if isinstance(k, str) and K.has("objects", k) and k not in unlinked:
            return by_name("objects", k)
        return bpy_prop_collection.__getitem__(self, k)

    def link(self, ob):
        raise AttributeError("'bpy_prop_collection' object has no attribute 'link' (since Blender 2.80: bpy.context.collection.objects.link(ob))")

    def unlink(self, ob):
        raise AttributeError("'bpy_prop_collection' object has no attribute 'unlink' (since Blender 2.80: collection.objects.unlink(ob), or bpy.data.objects.remove(ob))")

    @property
    def active(self):
        raise AttributeError("'bpy_prop_collection' object has no attribute 'active' (since Blender 2.80: bpy.context.view_layer.objects.active)")

    @active.setter
    def active(self, ob):
        raise AttributeError("'bpy_prop_collection' object has no attribute 'active' (since Blender 2.80: bpy.context.view_layer.objects.active = ob, and ob.select_set(True))")


class Scene(ID):
    """bpy.types.Scene"""

    __slots__ = ()
    camera = Ref("camera", "objects")
    gravity = Vec()
    frame_start = Num()
    frame_end = Num()
    render = property(lambda s: RenderSettings(s, "render."))
    cycles = property(lambda s: CyclesRenderSettings(s, "render."))
    eevee = property(lambda s: SceneEEVEE(s, "render."))
    view_settings = property(lambda s: ColorManagedViewSettings(s, "view."))
    display_settings = property(lambda s: ColorManagedDisplaySettings(s, "display_settings."))
    sequencer_colorspace_settings = property(lambda s: _datas.ColorSettings(s, "sequencer_colorspace."))
    unit_settings = property(lambda s: UnitSettings(s, "unit_settings."))
    tool_settings = property(lambda s: ToolSettings(s, "tool."))
    display = property(lambda s: SceneDisplay(s, "display."))
    cursor = property(lambda s: _Cursor(s, ""))
    objects = property(SceneObjects)
    timeline_markers = property(TimelineMarkers)
    safe_areas = property(lambda s: Nil("scene.safe_areas"))
    grease_pencil_settings = property(lambda s: Nil("scene.grease_pencil_settings"))
    hydra = property(lambda s: Nil("scene.hydra"))
    keying_sets = property(lambda s: Nil("scene.keying_sets"))
    transform_orientation_slots = property(lambda s: [Nil("orientation")])

    def _props(self):
        return _objects.DocProps(self)

    @property
    def name(self):
        return K.get("scene", "Scene", "name")

    @name.setter
    def name(self, v):
        K.set("scene", "Scene", "name", v)

    def __repr__(self):
        return f"bpy.data.scenes[{self.name!r}]"

    __str__ = __repr__

    @property
    def world(self):
        n = _world()
        return by_name("worlds", n) if n else None

    @world.setter
    def world(self, w):
        if w is not None and getattr(w, "_k", None) != "worlds":
            raise TypeError(f"bpy_struct: item.attr = val: Scene.world expected a World type, not {type(w).__name__}")
        K.set("scene", "Scene", "world", w.name if w is not None else None)

    @property
    def collection(self):
        return master("Scene Collection")

    @property
    def view_layers(self):
        return ViewLayers()

    @property
    def rigidbody_world(self):
        if _ghost.get(("scene", "Scene", ""), {}).get("rbw") or any(K.get("objects", n, "rigid_body") is not None for n in K.names("objects")):
            return RigidBodyWorld(self, "rigidbody_world.")
        return None

    # time
    @property
    def frame_current(self):
        import math

        return math.floor(K.get("scene", "Scene", "frame_current"))

    @frame_current.setter
    def frame_current(self, v):
        if not isinstance(v, (int, float)):
            raise TypeError(f"bpy_struct: item.attr = val: Scene.frame_current expected an int type, not {type(v).__name__}")
        self.frame_set(int(v))

    @property
    def frame_float(self):
        return K.get("scene", "Scene", "frame_current")

    frame_current_final = frame_float

    @property
    def frame_subframe(self):
        return self.frame_float - self.frame_current

    def frame_set(self, frame, subframe=0.0):
        """Go to a frame; animated values change, and handlers run."""
        from . import app

        app.handlers._run("frame_change_pre", self)
        for f in K.frame(float(frame) + subframe) or ():
            print("Warning:", f)
        shots = sorted((m.frame, i, m.camera) for i, m in enumerate(self.timeline_markers) if m.camera)
        if shots:
            self.camera = next((c for f, _, c in reversed(shots) if f <= frame), shots[0][2])
        app.handlers._run("frame_change_post", self)

    # effects that Genga does in one step after the render
    @property
    def use_nodes(self):
        return _ghost.get(("scene", "Scene", ""), {}).get("use_nodes", False)

    @use_nodes.setter
    def use_nodes(self, v):
        _ghost.setdefault(("scene", "Scene", ""), {})["use_nodes"] = bool(v)
        if v:
            note("a compositor", "colour and glow are in genga.ops.render.settings(bloom=..., vignette=..., contrast=...)")

    @property
    def node_tree(self):
        return compositor() if self.use_nodes else None

    @property
    def compositing_node_group(self):
        return _compositor.get("tree")

    @compositing_node_group.setter
    def compositing_node_group(self, t):
        _compositor["tree"] = t

    # sequencer
    @property
    def sequence_editor(self):
        return SequenceEditor(self, "sequence_editor.") if K.len("scene", "Scene", "strips") or _ghost.get(("scene", "Scene", ""), {}).get("vse") else None

    def sequence_editor_create(self):
        _ghost.setdefault(("scene", "Scene", ""), {})["vse"] = True
        return self.sequence_editor

    def sequence_editor_clear(self):
        K.set("scene", "Scene", "strips", [])

    def ray_cast(self, depsgraph, origin, direction, distance=1.70141e38):
        r = K.scene_ray(Vector(origin)._v, Vector(direction)._v, min(distance, 1e30))
        if not r["hit"] or r["distance"] > distance:
            return False, Vector(), Vector(), -1, None, Matrix()
        ob = by_name("objects", r["object"])
        m = ob.matrix_world.copy()
        inv = m.inverted_safe()
        o = inv @ Vector(origin)
        face = ob.ray_cast(o, (inv @ (Vector(origin) + Vector(direction))) - o)[3] if ob.type == "MESH" else -1
        return True, Vector(r["location"]), Vector(r["normal"]), face, ob, m

    def statistics(self, view_layer=None):
        return f"{self.name} | Objects {len(visible_names())}"

    def update(self):
        raise AttributeError("'Scene' object has no attribute 'update' (since Blender 2.80: bpy.context.view_layer.update())")

    def copy(self):
        raise unsupported("second scene in a file", "Save a copy with bpy.ops.wm.save_as_mainfile(filepath=..., copy=True).")


ghosts(Scene, "Scene")
register("scene", Scene, "scenes")


class Scenes(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return [K.get("scene", "Scene", "name")]

    def _make(self, name, i):
        return by_name("scene", "Scene")

    def new(self, name):
        raise unsupported("second scene in a file", "Save each scene as its own file.")

    def remove(self, s, do_unlink=True):
        raise RuntimeError("Error: Scene 'Scene' is the last local one, cannot be removed")


# ---------------------------------------------------------------- view layers


class LayerObjects(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return visible_names()

    def _make(self, name, i):
        return by_name("objects", name)

    @property
    def active(self):
        n = K.active()
        return by_name("objects", n) if n else None

    @active.setter
    def active(self, ob):
        if ob is not None and not isinstance(ob, Object):
            o = getattr(ob, "original", None)
            if not isinstance(o, Object):
                raise TypeError(f"bpy_struct: item.attr = val: LayerObjects.active expected a Object type, not {type(ob).__name__}")
            ob = o
        if ob is not None and ob._n in unlinked:
            raise RuntimeError(f"Error: Object '{ob._n}' can't be made active because it isn't in the view layer; link it first: bpy.context.collection.objects.link(ob)")
        K.set_active(ob.name if ob is not None else None)

    @property
    def selected(self):
        return selected_objects()


def selected_objects():
    s = K.selection()["objects"]
    order = {n: i for i, n in enumerate(K.names("objects"))}
    return [by_name("objects", n) for n in sorted(s, key=lambda n: order.get(n, 0)) if n in order and n not in unlinked]


class LayerCollection:
    """`view_layer.layer_collection`: which collections are shown"""

    def __init__(self, c):
        self.collection = c

    @property
    def name(self):
        return self.collection.name

    @property
    def children(self):
        l = [LayerCollection(c) for c in self.collection.children]
        if isinstance(self.collection, _objects.Master) and self.collection._n == "Scene Collection" and not K.has("collections", "Collection"):
            l.insert(0, LayerCollection(master("Collection")))
        elif isinstance(self.collection, _objects.Master) and self.collection._n == "Collection":
            l = []
        return _nodes._ByName(l)

    @property
    def exclude(self):
        return self.collection.hide_viewport and self.collection.hide_render

    @exclude.setter
    def exclude(self, v):
        self.collection.hide_viewport = self.collection.hide_render = bool(v)
        if v and K.active() in [o._n for o in self.collection.all_objects]:
            K.set_active(None)

    @property
    def hide_viewport(self):
        return self.collection.hide_viewport

    @hide_viewport.setter
    def hide_viewport(self, v):
        self.collection.hide_viewport = bool(v)

    holdout = indirect_only = False
    is_visible = property(lambda s: not s.collection.hide_viewport)

    def has_objects(self):
        return len(self.collection.objects) > 0

    def __eq__(self, o):
        return isinstance(o, LayerCollection) and o.collection == self.collection

    def __hash__(self):
        return hash(self.name)

    def __repr__(self):
        return f"<LayerCollection {self.name!r}>"


_active_collection = {}


def active_collection():
    n = _active_collection.get("name")
    if n and K.has("collections", n):
        return by_name("collections", n)
    if K.has("collections", "Collection") and _objects.in_scene("Collection"):
        return by_name("collections", "Collection")
    return master("Collection")


class ViewLayer(bpy_struct):
    __slots__ = ()
    name = Ghost("name", "ViewLayer")
    objects = property(LayerObjects)
    cycles = property(lambda s: Nil("view_layer.cycles"))
    eevee = property(lambda s: Nil("view_layer.eevee"))
    freestyle_settings = property(lambda s: Nil("view_layer.freestyle_settings"))
    aovs = property(lambda s: Nil("view_layer.aovs"))
    lightgroups = property(lambda s: Nil("view_layer.lightgroups"))
    material_override = Ghost("material_override", None, False)
    depsgraph = property(lambda s: Depsgraph())

    def update(self):
        _meshes.flush()
        K.refresh()

    def update_render_passes(self):
        pass

    @property
    def layer_collection(self):
        return LayerCollection(master("Scene Collection"))

    @property
    def active_layer_collection(self):
        return LayerCollection(active_collection())

    @active_layer_collection.setter
    def active_layer_collection(self, l):
        if not isinstance(l, LayerCollection):
            raise TypeError(f"bpy_struct: item.attr = val: ViewLayer.active_layer_collection expected a LayerCollection type, not {type(l).__name__}: use view_layer.layer_collection.children[name]")
        _active_collection["name"] = l.name

    def __repr__(self):
        return "bpy.data.scenes['Scene'].view_layers['ViewLayer']"


ghosts(ViewLayer, "ViewLayer")


class ViewLayers(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return [view_layer().name]

    def _make(self, name, i):
        return view_layer()

    def new(self, name):
        note("several view layers", "render again with other objects hidden")
        return view_layer()

    active = property(lambda s: view_layer())


def view_layer():
    return ViewLayer(by_name("scene", "Scene"), "view_layer.")


class DepsgraphInstance:
    def __init__(self, ob, m, i=0, of=None):
        self.object = ob
        self.instance_object = ob if of is not None else None
        self.matrix_world = m
        self.is_instance = of is not None
        self.parent = of
        self.random_id = i
        self.persistent_id = (i,)
        self.show_self = True


class Depsgraph:
    mode = "VIEWPORT"

    @property
    def objects(self):
        return [o.evaluated_get() for o in SceneObjects(None) if o.visible_get()]

    @property
    def object_instances(self):
        out = []
        for o in SceneObjects(None):
            if not o.visible_get():
                continue
            out.append(DepsgraphInstance(o.evaluated_get(), o.matrix_world.copy()))
            c = o.instance_collection
            if c is not None:
                for k, x in enumerate(c.all_objects):
                    out.append(DepsgraphInstance(x.evaluated_get(), o.matrix_world @ x.matrix_world, k, o))
        return out

    scene = scene_eval = property(lambda s: by_name("scene", "Scene"))
    view_layer = view_layer_eval = property(lambda s: view_layer())
    ids = property(lambda s: s.objects)
    updates = ()

    def update(self):
        _meshes.flush()
        K.refresh()

    def id_eval_get(self, i):
        return i.evaluated_get()

    def id_type_updated(self, t):
        return False


# ---------------------------------------------------------------- bpy.data


class TextBlock:
    """A text in `bpy.data.texts`; lives as long as Python runs"""

    def __init__(self, name):
        self.name = name
        self._s = ""
        self.filepath = ""

    def write(self, s):
        self._s += s

    def from_string(self, s):
        self._s = s

    def as_string(self):
        return self._s

    def clear(self):
        self._s = ""

    def as_module(self):
        import types

        m = types.ModuleType(self.name.removesuffix(".py"))
        exec(self._s, m.__dict__)
        return m

    @property
    def lines(self):
        class L:
            def __init__(self, b):
                self.body = b

        return [L(x) for x in self._s.split("\n")]


class Texts(bpy_prop_collection):
    __slots__ = ()
    ALL = {}

    def _names(self):
        return list(self.ALL)

    def _make(self, name, i):
        return self.ALL[name]

    def new(self, name):
        n = _objects.unique(name, self.ALL)
        self.ALL[n] = TextBlock(n)
        return self.ALL[n]

    def load(self, filepath, internal=False):
        t = self.new(os.path.basename(filepath))
        with open(K.path(filepath), encoding="utf-8") as f:
            t._s = f.read()
        t.filepath = filepath
        return t

    def remove(self, t, **k):
        self.ALL.pop(t.name, None)


class Particles(bpy_prop_collection):
    """`bpy.data.particles`: the settings of all particle systems"""

    __slots__ = ()
    FREE = {}

    def _all(self):
        return [ps.settings for n in K.names("objects") for ps in _objects.ParticleSystems(by_name("objects", n))]

    def _names(self):
        return [s.name for s in self._all()] + list(self.FREE)

    def _make(self, name, i):
        a = self._all()
        return a[i] if i < len(a) else self.FREE[name]

    def new(self, name):
        n = _objects.unique(name, self._names())
        self.FREE[n] = _objects.FreeSettings(n)
        return self.FREE[n]

    def remove(self, s, **k):
        self.FREE.pop(getattr(s, "name", ""), None)


class ShapeKeys(bpy_prop_collection):
    __slots__ = ()

    def _list(self):
        return [m for m in K.names("meshes") if K.layers(m, "key")]

    def _names(self):
        l = self._list()
        return ["Key" if i == 0 else f"Key.{i:03}" for i in range(len(l))]

    def _make(self, name, i):
        return _meshes.Key(by_name("meshes", self._list()[i]))


class Missing(bpy_prop_collection):
    """A kind of data Genga does not have."""

    __slots__ = ("what", "instead")

    def __init__(self, what, instead):
        self._o = None
        self.what = what
        self.instead = instead

    def _names(self):
        return []

    def new(self, *a, **k):
        raise unsupported(self.what, self.instead)

    load = new

    def remove(self, *a, **k):
        pass


class _Library:
    def __init__(self, path, link):
        self.path = path
        self.link = link

    def __enter__(self):
        class Side:
            pass

        a, b = Side(), Side()
        names = K.file_names(self.path)
        for k in ("objects", "materials", "collections", "node_groups", "meshes", "worlds", "actions", "images", "lights", "cameras", "armatures", "curves"):
            setattr(a, k, names.get(k, []))
            setattr(b, k, [])
        self.to = b
        return a, b

    def __exit__(self, t, e, tb):
        if t is not None:
            return False
        for k in ("collections", "objects", "materials", "node_groups", "meshes", "worlds", "actions", "images", "lights", "cameras", "armatures", "curves"):
            names = [n for n in getattr(self.to, k) if isinstance(n, str)]
            if names:
                before = set(K.names("objects"))
                new = K.file_take(self.path, k, names)
                if k == "collections":
                    unlinked.update("\0" + n for n in new)
                if k in ("objects", "collections"):
                    unlinked.update(n for n in K.names("objects") if n not in before)
                setattr(self.to, k, [by_name(k, n) for n in new])
        return False


class Libraries(Missing):
    __slots__ = ()

    def load(self, filepath, link=False, relative=False, assets_only=False, **k):
        p = K.path(filepath)
        if not os.path.exists(p):
            raise OSError(f"load: {filepath} failed to open blend file")
        if p.endswith(".blend"):
            raise unsupported("reader for .blend files", "Export the objects as .glb from Blender and use bpy.ops.import_scene.gltf(filepath=...).")
        return _Library(p, link)

    def write(self, *a, **k):
        raise unsupported("bpy.data.libraries.write", "Use bpy.ops.wm.save_as_mainfile(filepath=..., copy=True).")


class Worlds(IDs):
    __slots__ = ()

    def _names(self):
        _world()
        return IDs._names(self)

    def __getitem__(self, k):
        _world()
        return IDs.__getitem__(self, k)

    def __contains__(self, k):
        _world()
        return IDs.__contains__(self, k)

    def new(self, name):
        return self._new("worlds", name)


class WindowManagers(bpy_prop_collection):
    __slots__ = ()

    def _names(self):
        return ["WinMan"]

    def _make(self, name, i):
        return window_manager


class NamedIDs(IDs):
    """Datablocks that need nothing but a name."""

    __slots__ = ()

    def new(self, name):
        return self._new(self.kinds[0], name)


class BlendData:
    """bpy.data"""

    objects = Objects("objects")
    meshes = _meshes.Meshes("meshes")
    curves = _datas.Curves("curves", "texts")
    lights = _datas.Lights("lights")
    cameras = NamedIDs("cameras")
    armatures = NamedIDs("armatures")
    materials = _nodes.Materials("materials")
    node_groups = _nodes.NodeGroups("node_groups")
    worlds = Worlds("worlds")
    images = _datas.Images("images")
    sounds = _datas.Sounds("sounds")
    actions = _anim.Actions("actions")
    collections = _objects.Collections("collections")
    textures = _datas.Textures()
    fonts = _datas.Fonts()
    scenes = Scenes()
    texts = Texts()
    particles = Particles()
    shape_keys = ShapeKeys()
    window_managers = WindowManagers()
    libraries = Libraries("libraries", "")
    lattices = Missing("lattices", "Use SIMPLE_DEFORM, CURVE or CAST modifiers, or shape keys.")
    metaballs = Missing("metaballs", "Join spheres with a REMESH modifier.")
    grease_pencils = Missing("Grease Pencil", "Use curves with a bevel.")
    grease_pencils_v3 = annotations = grease_pencils
    volumes = Missing("volume objects", "Use a mesh with a Principled Volume shader.")
    speakers = Missing("speakers", "Use sound strips: scene.sequence_editor_create().strips.new_sound(...).")
    lightprobes = Missing("light probes", "They are not needed: light is traced.")
    hair_curves = Missing("hair curves", "Use a SCATTER modifier with a strand object.")
    pointclouds = Missing("point clouds", "Use a mesh with vertices only.")
    movieclips = Missing("motion tracking", "Track in another program and import the camera as glTF.")
    masks = Missing("masks", "")
    cache_files = Missing("cache files", "")
    brushes = Missing("brushes", "")
    palettes = Missing("palettes", "")
    linestyles = Missing("Freestyle line styles", "Use the toon engine.")
    screens = workspaces = Missing("screens", "")
    use_autopack = False
    is_dirty = True
    version = (5, 0, 0)

    @property
    def filepath(self):
        return K.file() or ""

    @property
    def is_saved(self):
        return K.file() is not None

    def batch_remove(self, ids):
        kinds = {}
        for i in ids:
            kinds.setdefault(i._k, []).append(i.name)
        for k, n in kinds.items():
            remove_ids(k, n)

    def orphans_purge(self, do_local_ids=True, do_linked_ids=True, do_recursive=False):
        n = 0
        while True:
            kinds = {}
            for k, x in K.orphans(list(_rna._classes)):
                if not getattr(by_name(k, x), "use_fake_user", False):
                    kinds.setdefault(k, []).append(x)
            if not kinds:
                return n
            for k, l in kinds.items():
                remove_ids(k, l)
                n += len(l)

    def user_map(self, subset=None, key_types=None, value_types=None):
        out = {}
        for o in self.objects:
            out.setdefault(o, set())
            if o.data is not None:
                out.setdefault(o.data, set()).add(o)
            for s in o.material_slots:
                if s.material is not None:
                    out.setdefault(s.material, set()).add(o.data)
        return {k: v for k, v in out.items() if subset is None or k in subset}

    def temp_data(self, filepath=None):
        raise unsupported("bpy.data.temp_data", "Use bpy.data itself.")

    def __getattr__(self, n):
        raise AttributeError(f"'BlendData' object has no attribute '{n}'")

    def __repr__(self):
        return f"<bpy_struct, BlendData at {self.filepath!r}>"


data = BlendData()


# ---------------------------------------------------------------- context


class _Device:
    def __init__(self, name, type):
        self.name = name
        self.type = type
        self.id = name
        self.use = True


class _CyclesPreferences:
    compute_device_type = "OPTIX"
    _list = None

    @property
    def devices(self):
        if self._list is None:
            try:
                r = K.call("render.devices", {})["result"]
                l = r.get("devices", r) if isinstance(r, dict) else r
                _CyclesPreferences._list = [_Device(d.get("name", "GPU"), "CPU" if "CPU" in str(d.get("kind", d.get("type", ""))).upper() else "OPTIX") for d in l]
            except (RuntimeError, AttributeError, TypeError):
                _CyclesPreferences._list = [_Device("GPU", "OPTIX"), _Device("CPU", "CPU")]
        return self._list

    def get_devices(self, *a):
        return [d for d in self.devices if d.type != "CPU"], [d for d in self.devices if d.type == "CPU"]

    refresh_devices = get_devices

    def get_devices_for_type(self, t):
        return [d for d in self.devices if d.type == t]

    def get_num_gpu_devices(self):
        return len([d for d in self.devices if d.type != "CPU"])


class _Addon:
    def __init__(self, p):
        self.preferences = p


class _Addons(dict):
    def get(self, k, default=None):
        return self[k] if k == "cycles" else default

    def __missing__(self, k):
        if k == "cycles":
            v = self[k] = _Addon(_CyclesPreferences())
            return v
        raise KeyError(f'bpy_prop_collection[key]: key "{k}" not found (Genga has no Blender add-ons)')


class _EditPreferences:
    """`preferences.edit`"""

    use_global_undo = True
    undo_steps = 32

    @property
    def keyframe_new_interpolation_type(self):
        return _anim.new_interpolation

    @keyframe_new_interpolation_type.setter
    def keyframe_new_interpolation_type(self, v):
        if v not in _anim.INTERPOLATION:
            raise enum_error("PreferencesEdit", "keyframe_new_interpolation_type", v, _anim.INTERPOLATION)
        _anim.new_interpolation = v


class Preferences:
    addons = _Addons()
    edit = _EditPreferences()

    def __getattr__(self, n):
        if n.startswith("__"):
            raise AttributeError(n)
        v = self.__dict__[n] = Nil(f"preferences.{n}")
        return v


preferences = Preferences()


class WindowManager(Nil):
    """`context.window_manager`: progress goes to Genga's own progress display, the rest is accepted"""

    def __init__(self):
        Nil.__init__(self, "window_manager")

    name = "WinMan"
    clipboard = ""

    def progress_begin(self, a, b):
        pass

    def progress_update(self, v):
        pass

    def progress_end(self):
        pass

    def invoke_props_dialog(self, op, **k):
        return op.execute(bpy_context()) if hasattr(op, "execute") else {"FINISHED"}

    invoke_popup = invoke_confirm = invoke_props_popup = invoke_props_dialog

    def fileselect_add(self, op):
        raise RuntimeError("Genga opens no file window from a script; pass filepath=... to the operator")

    def modal_handler_add(self, op):
        raise RuntimeError("Genga has no modal operators; do the work in execute()")

    def popup_menu(self, draw, title="", icon="NONE"):
        print(title)

    def __bool__(self):
        return True

    @property
    def windows(self):
        return []


window_manager = WindowManager()

MODES = {"SCULPT": "SCULPT", "VERTEX_PAINT": "PAINT_VERTEX", "WEIGHT_PAINT": "PAINT_WEIGHT", "OBJECT": "OBJECT", "POSE": "POSE"}


class _Override:
    """`with bpy.context.temp_override(...)`"""

    def __init__(self, context, values):
        self.c = context
        self.v = values

    def __enter__(self):
        s = K.selection()
        self.old = (s["active"], s["objects"])
        self.c._over.append(self.v)
        v = self.v
        sel = v.get("selected_objects", v.get("selected_editable_objects"))
        act = v.get("active_object", v.get("object"))
        self.moved = sel is not None or act is not None
        if sel is not None:
            K.select_set([o.name for o in sel])
        elif act is not None:
            K.select_set([act.name])
        if act is not None:
            K.set_active(act.name)
            if sel is None or act not in sel:
                K.select(act.name, sel is None)
        return self.c

    def __exit__(self, *a):
        self.c._over.remove(self.v)
        if self.moved:
            K.select_set([n for n in self.old[1] if K.has("objects", n)])
            if self.old[0] and K.has("objects", self.old[0]):
                K.set_active(self.old[0])
        return False


class Context:
    """bpy.context"""

    _over = []

    def __getattribute__(self, n):
        for v in reversed(Context._over):
            if n in v:
                return v[n]
        return object.__getattribute__(self, n)

    def __setattr__(self, n, v):
        raise AttributeError(f'bpy_struct: attribute "{n}" from "Context" is read-only' + ("; use bpy.context.view_layer.objects.active = ob" if n in ("active_object", "object") else ""))

    def __getattr__(self, n):
        raise AttributeError(f"'Context' object has no attribute '{n}'")

    def temp_override(self, window=None, screen=None, area=None, region=None, **k):
        return _Override(self, k)

    def copy(self):
        return {"object": self.object, "active_object": self.active_object, "selected_objects": self.selected_objects, "scene": self.scene, "view_layer": self.view_layer, "collection": self.collection}

    data = blend_data = property(lambda s: data)
    scene = property(lambda s: by_name("scene", "Scene"))
    view_layer = property(lambda s: view_layer())
    tool_settings = property(lambda s: s.scene.tool_settings)
    preferences = user_preferences = property(lambda s: preferences)
    window_manager = property(lambda s: window_manager)
    window = property(lambda s: Nil("context.window"))
    screen = property(lambda s: Nil("context.screen"))
    workspace = property(lambda s: Nil("context.workspace"))
    area = region = space_data = region_data = asset = property(lambda s: None)
    engine = property(lambda s: s.scene.render.engine)

    @property
    def layer_collection(self):
        return LayerCollection(active_collection())

    @property
    def collection(self):
        return active_collection()

    @property
    def active_object(self):
        n = K.active()
        return by_name("objects", n) if n else None

    object = active_object

    @property
    def edit_object(self):
        o = self.active_object
        return o if o is not None and K.mode() == "EDIT" else None

    @property
    def pose_object(self):
        o = self.active_object
        return o if o is not None and K.mode() == "POSE" else None

    @property
    def selected_objects(self):
        return selected_objects()

    selected_editable_objects = selected_objects

    @property
    def visible_objects(self):
        return [o for o in SceneObjects(None) if o.visible_get()]

    selectable_objects = editable_objects = visible_objects
    selected_ids = selected_objects

    @property
    def objects_in_mode(self):
        o = self.active_object
        return [o] if o is not None and K.mode() != "OBJECT" else []

    objects_in_mode_unique_data = objects_in_mode

    @property
    def mode(self):
        m = K.mode()
        if m == "EDIT":
            o = self.active_object
            return "EDIT_" + {"MESH": "MESH", "CURVE": "CURVE", "ARMATURE": "ARMATURE", "FONT": "TEXT"}.get(o.type if o else "MESH", "MESH")
        return MODES[m]

    @property
    def mesh(self):
        o = self.active_object
        return o.data if o is not None and o.type == "MESH" else None

    @property
    def armature(self):
        o = self.active_object
        return o.data if o is not None and o.type == "ARMATURE" else None

    @property
    def camera(self):
        o = self.active_object
        return o.data if o is not None and o.type == "CAMERA" else None

    @property
    def light(self):
        o = self.active_object
        return o.data if o is not None and o.type == "LIGHT" else None

    @property
    def material(self):
        o = self.active_object
        return o.active_material if o is not None else None

    @property
    def world(self):
        return self.scene.world

    @property
    def active_bone(self):
        a = self.armature
        n = K.selection()["bone"]
        if a is None or not n:
            return None
        return (a.edit_bones if K.mode() == "EDIT" else a.bones).get(n)

    @property
    def active_pose_bone(self):
        o = self.active_object
        n = K.selection()["bone"]
        return o.pose.bones.get(n) if o is not None and o.type == "ARMATURE" and n else None

    @property
    def selected_pose_bones(self):
        o = self.active_object
        return [o.pose.bones[n] for n in K.selection()["bones"] if n in o.pose.bones] if o is not None and o.type == "ARMATURE" else None

    visible_pose_bones = property(lambda s: list(s.active_object.pose.bones) if s.armature is not None else None)

    @property
    def selected_editable_bones(self):
        a = self.armature
        return [a.edit_bones[n] for n in K.selection()["bones"] if n in a.edit_bones] if a is not None else None

    selected_bones = selected_editable_bones

    @property
    def active_action(self):
        o = self.active_object
        return o.animation_data.action if o is not None and o.animation_data else None

    @property
    def sequencer_scene(self):
        return self.scene

    def evaluated_depsgraph_get(self):
        _meshes.flush()
        K.refresh()
        return Depsgraph()

    def path_resolve(self, path, coerce=True):
        return bpy_struct.path_resolve(self, path)


context = Context()


def bpy_context():
    return context
