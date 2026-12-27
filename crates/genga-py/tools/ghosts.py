"""Makes ../python/bpy/_ghosts.py: names and default values of settings that Blender's scripting
interface has, so that scripts which touch one that Genga does not have go on working.

    refblender rna.py rna.json          # asks a running Blender for its public interface
    python3 ghosts.py rna.json
"""

import json
import os
import sys

STRUCTS = """
Object Mesh Curve TextCurve SplineBezierPoint BezierSplinePoint SplinePoint Spline Light PointLight SunLight SpotLight AreaLight Camera CameraDOFSettings Armature Bone EditBone Pose PoseBone
Material World WorldLighting WorldMistSettings Image ColorManagedInputColorspaceSettings Sound Collection Scene RenderSettings SceneEEVEE RaytraceEEVEE SceneDisplay
ColorManagedViewSettings ColorManagedDisplaySettings ImageFormatSettings FFmpegSettings UnitSettings View3DCursor ToolSettings ViewLayer LayerCollection
Modifier SubsurfModifier MirrorModifier ArrayModifier SolidifyModifier BevelModifier BooleanModifier DecimateModifier RemeshModifier TriangulateModifier WeldModifier
WireframeModifier ScrewModifier SkinModifier BuildModifier MaskModifier EdgeSplitModifier ArmatureModifier DisplaceModifier SimpleDeformModifier SmoothModifier CastModifier WaveModifier
ShrinkwrapModifier CurveModifier OceanModifier ClothModifier CollisionModifier CollisionSettings ClothSettings ClothCollisionSettings
Constraint CopyLocationConstraint CopyRotationConstraint CopyScaleConstraint CopyTransformsConstraint LimitLocationConstraint LimitRotationConstraint LimitScaleConstraint
LimitDistanceConstraint TrackToConstraint DampedTrackConstraint LockedTrackConstraint StretchToConstraint FollowPathConstraint ChildOfConstraint KinematicConstraint FloorConstraint
ShrinkwrapConstraint RigidBodyObject RigidBodyWorld RigidBodyConstraint FieldSettings ParticleSystem ParticleSettings Key ShapeKey
Action FCurve Keyframe FModifier FModifierCycles FModifierNoise NlaTrack NlaStrip Driver DriverVariable DriverTarget TimelineMarker AnimData
Node NodeSocket NodeLink ColorRamp ColorRampElement CurveMapping CurveMap CurveMapPoint TexMapping ImageUser
ImageTexture CloudsTexture VoronoiTexture MusgraveTexture MarbleTexture WoodTexture MagicTexture BlendTexture StucciTexture NoiseTexture DistortedNoiseTexture
SequenceEditor Strip ImageStrip MovieStrip SoundStrip ColorStrip TextStrip EffectStrip StripTransform StripCrop MeshVertex MeshEdge MeshPolygon MeshLoop MeshUVLoopLayer VertexGroup
""".split()

# from older versions, still in many scripts
OLD = {
    "Object": {"show_transparent": False, "cycles_visibility": None, "slow_parent_offset": 0.0, "empty_image_offset": [0.0, 0.0]},
    "Mesh": {"use_auto_smooth": False, "auto_smooth_angle": 0.5235987901687622, "use_customdata_edge_crease": False, "use_customdata_edge_bevel": False, "use_customdata_vertex_bevel": False},
    "Material": {"shadow_method": "OPAQUE", "use_sss_translucency": False},
    "SceneEEVEE": {
        "use_gtao": False, "gtao_distance": 0.2, "gtao_factor": 1.0, "gtao_quality": 0.25, "use_gtao_bent_normals": True, "use_gtao_bounce": True, "use_ssr": False, "use_ssr_refraction": False,
        "use_ssr_halfres": True, "ssr_quality": 0.25, "ssr_max_roughness": 0.5, "ssr_thickness": 0.2, "ssr_border_fade": 0.075, "ssr_firefly_fac": 10.0, "use_soft_shadows": True,
        "shadow_cube_size": "512", "shadow_cubemap_size": "512", "shadow_cascade_size": "1024", "use_shadow_high_bitdepth": False, "use_volumetric_lights": True, "sss_samples": 7,
        "sss_jitter_threshold": 0.3, "volumetric_shadow_samples": 16, "gi_auto_bake": False, "use_motion_blur": False, "motion_blur_shutter": 0.5, "motion_blur_samples": 8, "bloom_knee": 0.5,
        "bloom_clamp": 0.0, "use_taa_reprojection": True, "light_threshold": 0.01,
    },
    "RenderSettings": {"tile_x": 64, "tile_y": 64, "use_antialiasing": True, "antialiasing_samples": "8", "alpha_mode": "SKY", "use_save_buffers": False, "motion_blur_samples": 1},
    "ParticleSettings": {"use_modifier_stack": False, "use_render_emitter": True, "roughness_2": 0.0, "use_advanced_hair": False},
    "Light": {"use_contact_shadow": False, "contact_shadow_distance": 0.2, "contact_shadow_bias": 0.03, "shadow_buffer_bias": 1.0, "shadow_buffer_clip_start": 0.05, "shadow_cascade_max_distance": 200.0, "use_square": False},
    "World": {"horizon_color": [0.05, 0.05, 0.05], "use_sky_blend": False, "zenith_color": [0.01, 0.01, 0.01]},
    "ShadersNode": {},
    "Action": {"use_frame_range": False, "id_root": "OBJECT"},
    "BevelModifier": {"use_only_vertices": False, "offset_type": "OFFSET"},
    "Scene": {"use_nodes": False, "use_audio_sync": False},
}


def value(p):
    t = p["t"]
    d = p.get("d")
    if t == "POINTER" or t == "COLLECTION":
        return None
    if d is None:
        d = {"BOOLEAN": False, "INT": 0, "FLOAT": 0.0, "STRING": "", "ENUM": ""}[t]
    if isinstance(d, float):
        return float(f"{d:.7g}")
    if isinstance(d, list) and d and isinstance(d[0], float):
        return [float(f"{x:.7g}") for x in d]
    return d


def main(path):
    structs = json.load(open(path))["structs"]
    out = {}
    for s in STRUCTS:
        lines = {}
        for name, p in structs.get(s, {"p": {}})["p"].items():
            if p["t"] == "COLLECTION" or name in ("rna_type", "type", "name"):
                continue
            lines[name] = value(p)
        lines.update(OLD.get(s, {}))
        if lines:
            out[s] = "\n".join(k if v is None else f"{k}={v!r}" for k, v in lines.items())
        elif s not in structs:
            print("not in this version:", s)
    ops = json.load(open(path))["ops"]
    here = os.path.dirname(os.path.abspath(__file__))
    with open(os.path.join(here, "..", "python", "bpy", "_ghosts.py"), "w") as f:
        f.write('"""Made by tools/ghosts.py; do not edit. Names and defaults of Blender\'s settings."""\n\nGHOSTS = {\n')
        for k, v in out.items():
            f.write(f"    {k!r}: {v!r},\n")
        f.write("}\n")
    with open(os.path.join(here, "..", "python", "bpy", "_opnames.py"), "w") as f:
        f.write('"""Made by tools/ghosts.py; do not edit. Blender\'s operators and their parameters."""\n\nOPS = {\n')
        for k, v in sorted(ops.items()):
            f.write(f"    {k!r}: {' '.join(v)!r},\n")
        f.write("}\n")


main(sys.argv[1])
