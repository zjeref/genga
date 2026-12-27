"""bpy_extras.view3d_utils: these need a window."""


def _no(*a, **k):
    raise RuntimeError("there is no 3D view in a script; for the camera use bpy_extras.object_utils.world_to_camera_view(scene, camera, point)")


region_2d_to_vector_3d = region_2d_to_origin_3d = region_2d_to_location_3d = location_3d_to_region_2d = _no
