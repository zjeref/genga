//! The modifier stack.

mod deform;
mod generate;

pub use generate::{other_side, triangulate, weld};

use crate::*;

pub struct ModifierContext<'a> {
    pub frame: f32,
    pub fps: f32,
    /// final render: use render levels and `show_render`
    pub render: bool,
    pub matrix_world: Affine3A,
    pub scene: &'a dyn Resolver,
}
/// What a modifier makes: a mesh, and for SCATTER also copies of other objects.
#[derive(Clone, Default)]
pub struct Output {
    pub mesh: Arc<Mesh>,
    /// (object to copy, transform in this object's space, 0..1 random)
    pub instances: Vec<(String, Affine3A, f32)>,
}

/// Apply one modifier. CLOTH and COLLISION pass through: `genga-eval` runs those with `genga-sim`.
/// Bad settings (no target, missing vertex group) return the input and are not errors.
pub fn apply(mesh: &Arc<Mesh>, m: &Modifier, cx: &ModifierContext) -> Result<Output> {
    use ModifierKind::*;
    let shown = if cx.render { m.show_render } else { m.show_viewport };
    let same = || Ok(Output { mesh: mesh.clone(), instances: vec![] });
    if !shown {
        return same();
    }
    let input = &**mesh;
    let on = |flag: bool, v: Vec3| flag.then_some(v);
    let out: Option<Mesh> = match &m.kind {
        Clay(c) => return Ok(Output { mesh: Arc::new(crate::clay::mesh(c, cx.render, &mesh.materials)), instances: vec![] }),
        Subsurf { levels, render_levels, subdivision_type, use_creases } => {
            let n = if cx.render { *render_levels } else { *levels };
            return Ok(Output { mesh: subdiv::subdivide(mesh, n, *subdivision_type, *use_creases), instances: vec![] });
        }
        Mirror { use_axis, use_bisect_axis, use_bisect_flip_axis, use_clip: _, use_mirror_merge, merge_threshold, use_mirror_u, use_mirror_v, mirror_object } => {
            Some(generate::Mirror { axes: *use_axis, bisect: *use_bisect_axis, flip: *use_bisect_flip_axis, merge: use_mirror_merge.then_some(merge_threshold.max(0.0)), flip_uv: [*use_mirror_u, *use_mirror_v], object: mirror_object.as_deref() }.run(input, cx))
        }
        Array { fit_type, count, fit_length, curve, use_relative_offset, relative_offset_displace, use_constant_offset, constant_offset_displace, use_object_offset, offset_object, use_merge_vertices, merge_threshold } => Some(
            generate::Array {
                fit: *fit_type,
                count: *count,
                length: *fit_length,
                curve: curve.as_deref(),
                relative: on(*use_relative_offset, *relative_offset_displace),
                constant: on(*use_constant_offset, *constant_offset_displace),
                object: offset_object.as_deref().filter(|_| *use_object_offset),
                merge: use_merge_vertices.then_some(merge_threshold.max(0.0)),
            }
            .run(input, cx),
        ),
        Solidify { thickness, offset, use_even_offset, use_rim, use_rim_only, use_flip_normals, material_offset, vertex_group } => {
            Some(generate::Solidify { thickness: *thickness, offset: *offset, even: *use_even_offset, rim: *use_rim, rim_only: *use_rim_only, flip: *use_flip_normals, material_offset: *material_offset, group: vertex_group }.run(input))
        }
        Bevel { width, segments, profile, limit_method, angle_limit, affect, vertex_group, harden_normals } => {
            let o = bevel::BevelOptions { width: *width, segments: *segments, profile: *profile, clamp: true, harden_normals: *harden_normals };
            Some(bevel::modifier(input, &o, *limit_method, *angle_limit, *affect, vertex_group)?)
        }
        Boolean { operation, object } => match object.as_deref().and_then(|o| Some((cx.scene.mesh(o)?, cx.scene.matrix_world(o)?))) {
            Some((b, at)) => Some(boolean::boolean(input, &[(&b, cx.matrix_world.inverse() * at)], *operation)?),
            None => None,
        },
        Decimate { decimate_type, ratio, iterations, angle_limit } => Some(match decimate_type {
            DecimateType::Collapse => decimate::collapse(input, *ratio),
            DecimateType::Unsubdiv => decimate::unsubdivide(input, *iterations),
            DecimateType::Dissolve => decimate::dissolve(input, *angle_limit),
        }),
        Remesh { voxel_size, use_smooth_shade } => Some(remesh::voxel(input, *voxel_size, *use_smooth_shade)?),
        Triangulate {} => Some(triangulate(input)),
        Weld { merge_threshold } => Some(weld(input, *merge_threshold)),
        Wireframe { thickness, use_replace, use_boundary } => Some(generate::wireframe(input, *thickness, *use_replace, *use_boundary)),
        Screw { angle, screw_offset, iterations, steps, axis, use_merge_vertices } => Some(generate::Screw { angle: *angle, offset: *screw_offset, iterations: *iterations, steps: *steps, axis: *axis, merge: *use_merge_vertices }.run(input)),
        Skin { radius, branch_smoothing } => Some(skin::skin(input, *radius, *branch_smoothing)),
        Build { frame_start, frame_duration, use_reverse, use_random_order, seed } => Some(generate::build(input, *frame_start, *frame_duration, *use_reverse, *use_random_order, *seed, cx.frame)),
        Mask { vertex_group, invert_vertex_group, threshold } => Some(generate::mask(input, vertex_group, *invert_vertex_group, *threshold)),
        EdgeSplit { split_angle, use_edge_sharp } => Some(generate::edge_split(input, *split_angle, *use_edge_sharp)),
        Scatter { .. } => return scatter::scatter(mesh, &m.kind, cx),
        Armature { object, use_vertex_groups, use_deform_preserve_volume } => object.as_deref().filter(|_| *use_vertex_groups).and_then(|o| deform::armature(input, o, *use_deform_preserve_volume, cx)),
        Displace { strength, mid_level, direction, texture, vertex_group } => Some(deform::displace(input, *strength, *mid_level, *direction, texture, vertex_group, cx)),
        SimpleDeform { deform_method, deform_axis, angle, factor, origin, limits } => {
            let space = origin.as_deref().and_then(|o| cx.scene.matrix_world(o)).map_or(Affine3A::IDENTITY, |o| o.inverse() * cx.matrix_world);
            Some(deform::SimpleDeform { method: *deform_method, axis: *deform_axis, angle: *angle, factor: *factor, limits: *limits }.run(input, space))
        }
        Smooth { factor, iterations, use_axis, vertex_group } => Some(deform::smooth(input, *factor, *iterations, *use_axis, vertex_group)),
        Cast { cast_type, factor, radius, size } => Some(deform::cast(input, *cast_type, *factor, *radius, *size)),
        Wave { use_x, use_y, use_cyclic, height, width, narrowness, speed, time_offset, vertex_group } => Some(deform::wave(input, *use_x, *use_y, *use_cyclic, *height, *width, *narrowness, *speed, cx.frame - time_offset, vertex_group)),
        Shrinkwrap { target, wrap_method, offset, vertex_group } => target.as_deref().and_then(|t| deform::shrinkwrap(input, t, *wrap_method, *offset, vertex_group, cx)),
        Curve { object, deform_axis, vertex_group } => object.as_deref().and_then(|o| deform::along_curve(input, o, *deform_axis, vertex_group, cx)),
        Ocean { resolution, wave_scale, choppiness, wind_velocity, spatial_size, time, seed } => Some(ocean::ocean(input, &ocean::Sea { resolution: *resolution, wave_scale: *wave_scale, choppiness: *choppiness, wind_velocity: *wind_velocity, spatial_size: *spatial_size, seed: *seed }, *time)),
        Cloth(_) | Collision { .. } => None,
    };
    match out {
        Some(m) => Ok(Output { mesh: Arc::new(m), instances: vec![] }),
        None => same(),
    }
}
