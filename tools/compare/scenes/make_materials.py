"""Writes materials.json: every material twice, on a ball in an all-white world (what it reflects by
angle) and under lamps (the shape of its highlights). python3 make_materials.py"""
import json, os

P = "ShaderNodeBsdfPrincipled"
def p(**k): return {"node": P, "inputs": {n.replace("_", " "): v for n, v in k.items()}}
def b(node, **k): return {"node": "ShaderNode" + node, "inputs": {n.replace("_", " "): v for n, v in k.items()}}
grey, red, white = [.8, .8, .8, 1], [.8, .2, .1, 1], [1, 1, 1, 1]
mats = {
    "diffuse": b("BsdfDiffuse", Color=red),
    "diffuse_rough": b("BsdfDiffuse", Color=red, Roughness=1.0),
    "plastic": p(Base_Color=red),
    "plastic_sharp": p(Base_Color=red, Roughness=0.1),
    "plastic_mirror": p(Base_Color=red, Roughness=0.0),
    "plastic_rough": p(Base_Color=red, Roughness=1.0),
    "plastic_ior2": p(Base_Color=red, IOR=2.0, Roughness=0.3),
    "spec_none": p(Base_Color=red, Specular_IOR_Level=0.0),
    "spec_full": p(Base_Color=red, Specular_IOR_Level=1.0, Roughness=0.3),
    "spec_tint": p(Base_Color=red, Specular_Tint=[.1, .3, 1, 1], Roughness=0.3),
    "chalk": p(Base_Color=red, Diffuse_Roughness=1.0),
    "metal_sharp": p(Base_Color=[1, .7, .3, 1], Metallic=1.0, Roughness=0.1),
    "metal": p(Base_Color=[1, .7, .3, 1], Metallic=1.0, Roughness=0.4),
    "metal_rough": p(Base_Color=[1, .7, .3, 1], Metallic=1.0, Roughness=0.9),
    "metal_mirror": p(Base_Color=[.9, .5, .3, 1], Metallic=1.0, Roughness=0.0),
    "metal_edge": p(Base_Color=[.6, .5, .4, 1], Specular_Tint=[.2, .5, 1, 1], Metallic=1.0, Roughness=0.2),
    "metal_aniso": p(Base_Color=grey, Metallic=1.0, Roughness=0.4, Anisotropic=0.8),
    "half_metal": p(Base_Color=red, Metallic=0.5, Roughness=0.4),
    "glossy": b("BsdfGlossy", Color=red, Roughness=0.3),
    "glass": b("BsdfGlass", Color=white, Roughness=0.0, IOR=1.45),
    "glass_tint": b("BsdfGlass", Color=[.9, .5, .3, 1], Roughness=0.0, IOR=1.45),
    "glass_rough": b("BsdfGlass", Color=white, Roughness=0.4, IOR=1.45),
    "p_glass": p(Base_Color=[.9, .5, .3, 1], Transmission_Weight=1.0, Roughness=0.0),
    "p_glass_rough": p(Base_Color=[.9, .5, .3, 1], Transmission_Weight=1.0, Roughness=0.4),
    "half_glass": p(Base_Color=[.9, .5, .3, 1], Transmission_Weight=0.5, Roughness=0.2),
    "refraction": b("BsdfRefraction", Color=white, Roughness=0.2, IOR=1.45),
    "translucent": b("BsdfTranslucent", Color=red),
    "coat": p(Base_Color=red, Coat_Weight=1.0, Roughness=0.6),
    "coat_tint": p(Base_Color=grey, Coat_Weight=1.0, Coat_Tint=[1, .3, .1, 1], Coat_Roughness=0.2, Roughness=0.6),
    "coat_metal": p(Base_Color=[1, .7, .3, 1], Metallic=1.0, Coat_Weight=1.0, Coat_Roughness=0.03, Roughness=0.6),
    "coat_glow": p(Base_Color=[0, 0, 0, 1], Coat_Weight=1.0, Coat_Tint=[1, .3, .1, 1], Coat_Roughness=0.2, Emission_Color=white, Emission_Strength=1.0, Specular_IOR_Level=0.0),
    "sheen": p(Base_Color=[.1, .1, .3, 1], Sheen_Weight=1.0),
    "sheen_sharp": p(Base_Color=[.1, .1, .3, 1], Sheen_Weight=1.0, Sheen_Roughness=0.2, Sheen_Tint=[1, .5, .5, 1]),
    "sheen_glow": p(Base_Color=[0, 0, 0, 1], Sheen_Weight=1.0, Emission_Color=white, Emission_Strength=1.0, Specular_IOR_Level=0.0),
    "velvet": b("BsdfSheen", Color=red, Roughness=0.4),
    "glow": p(Base_Color=[0, 0, 0, 1], Emission_Color=[1, .5, .2, 1], Emission_Strength=1.0),
    "skin": p(Base_Color=[.8, .5, .4, 1], Subsurface_Weight=1.0, Subsurface_Scale=0.05, Roughness=0.5),
    "wax": p(Base_Color=[.8, .7, .3, 1], Subsurface_Weight=1.0, Subsurface_Scale=0.3, Subsurface_Radius=[1, 1, 1], Roughness=0.3),
    "wax_half": p(Base_Color=[.8, .7, .3, 1], Subsurface_Weight=0.5, Subsurface_Scale=0.3, Roughness=0.3),
    "sss": b("SubsurfaceScattering", Color=red, Scale=0.2, Radius=[1, .5, .25]),
    "film_metal": p(Base_Color=grey, Metallic=1.0, Roughness=0.2, Thin_Film_Thickness=400.0, Thin_Film_IOR=1.6),
    "film_plastic": p(Base_Color=[.05, .05, .05, 1], Roughness=0.1, Thin_Film_Thickness=400.0, Thin_Film_IOR=1.6),
    "film_glass": p(Base_Color=white, Transmission_Weight=1.0, Roughness=0.0, Thin_Film_Thickness=300.0),
    "alpha": p(Base_Color=red, Alpha=0.4),
}
cam = {"location": [0, -6, 0], "target": [0, 0, 0], "data": {"lens": 90}}
out = {}
for n, m in mats.items():
    ball = {"type": "sphere", "material": m}
    out["f_" + n] = {"camera": cam, "world": [1, 1, 1], "objects": [ball], "size": [96, 96], "samples": 512}
    out["l_" + n] = {
        "camera": {"location": [0, -6, 1.5], "target": [0, 0, 0], "data": {"lens": 70}}, "world": [.05, .05, .05], "size": [96, 96], "samples": 2048,
        "lights": [{"type": "AREA", "location": [2.5, -3, 3], "target": [0, 0, 0], "data": {"energy": 200, "shape": "SQUARE", "size": 1.5}},
                   {"type": "POINT", "location": [-3, 2, 2], "data": {"energy": 300, "shadow_soft_size": 0.4}}],
        "objects": [ball, {"type": "plane", "location": [0, 0, -1], "scale": [10, 10, 1], "material": b("BsdfDiffuse", Color=[.5, .5, .5, 1])}],
    }
json.dump(out, open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "materials.json"), "w"), indent=0)
