"""bmesh.geometry"""


def intersect_face_point(face, point):
    from mathutils.geometry import intersect_point_tri

    c = [l.vert._co for l in face._loops]
    return any(intersect_point_tri(point, c[0], a, b) is not None for a, b in zip(c[1:], c[2:]))
