"""bpy_extras.image_utils"""

import os

import bpy


def load_image(imagepath, dirname="", place_holder=False, recursive=False, ncase_cmp=True, convert_callback=None, verbose=False, relpath=None, check_existing=False, force_reload=False):
    p = imagepath if os.path.isabs(imagepath) or not dirname else os.path.join(dirname, imagepath)
    if os.path.exists(bpy.path.abspath(p)):
        return bpy.data.images.load(p, check_existing=check_existing)
    if recursive and dirname:
        for d, _, files in os.walk(dirname):
            if os.path.basename(imagepath) in files:
                return bpy.data.images.load(os.path.join(d, os.path.basename(imagepath)), check_existing=check_existing)
    if place_holder:
        return bpy.data.images.new(os.path.basename(imagepath), 128, 128)
    return None
