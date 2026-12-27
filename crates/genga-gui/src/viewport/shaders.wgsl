// The 3D view. Colours written here are display values (sRGB encoded); depth is reversed (1 = near).

struct SceneLight {
    // w: 0 point, 1 sun, 2 spot, 3 area
    pos: vec4f,
    // direction it shines, w: cosine of the outer cone
    dir: vec4f,
    // w: cosine of the inner cone
    color: vec4f,
}
struct View {
    view: mat4x4f,
    proj: mat4x4f,
    inv_vp: mat4x4f,
    inv_proj: mat4x4f,
    shadow: mat4x4f,
    // xyz position, w = 1; or direction to the viewer, w = 0 (orthographic)
    cam: vec4f,
    // width, height, pixels per point, how much finer the data about the points is (1 or 2)
    size: vec4f,
    bg_top: vec4f,
    bg_bottom: vec4f,
    // x: shading (0 solid, 1 material, 2 picture, 3 flat), y: outlines, z: grid (0 off, 1 floor, 2 view plane), w: face orientation
    mode: vec4u,
    // cavity ridge, cavity valley, contact shading strength, its reach in metres
    fx: vec4f,
    // x: shadow strength, y: alpha of the solid parts, z: line depth bias, w: outline width in pixels
    fx2: vec4f,
    // direction to the sun of the solid view, view space for studio light, world space for shadows
    sun: vec4f,
    // plane of the grid: normal, and its two axes; w of `grid_u`: smallest cell
    grid_n: vec4f,
    grid_u: vec4f,
    grid_v: vec4f,
    grid_line: vec4f,
    axis_u: vec4f,
    axis_v: vec4f,
    select_line: vec4f,
    active_line: vec4f,
    world: vec4f,
    // x: number of scene lights, y: use scene world
    count: vec4u,
    lights: array<SceneLight, 16>,
}
@group(0) @binding(0) var<uniform> V: View;

fn srgb(c: vec3f) -> vec3f {
    let x = max(c, vec3f(0.0));
    return select(1.055 * pow(x, vec3f(1.0 / 2.4)) - 0.055, x * 12.92, x <= vec3f(0.0031308));
}
fn oct_decode(e: vec2f) -> vec3f {
    var v = vec3f(e, 1.0 - abs(e.x) - abs(e.y));
    if v.z < 0.0 {
        v = vec3f((1.0 - abs(v.yx)) * select(vec2f(-1.0), vec2f(1.0), v.xy >= vec2f(0.0)), v.z);
    }
    return normalize(v);
}
fn oct_encode(n: vec3f) -> vec2f {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    return select((1.0 - abs(p.yx)) * select(vec2f(-1.0), vec2f(1.0), p >= vec2f(0.0)), p, n.z >= 0.0);
}
fn to_viewer(p: vec3f) -> vec3f {
    return normalize(V.cam.xyz - p * V.cam.w);
}
// how far a point is in front of the camera
fn dist_of(depth: f32) -> f32 {
    let p = V.inv_proj * vec4f(0.0, 0.0, depth, 1.0);
    return -p.z / p.w;
}

// ---------------------------------------------------------------- surfaces

struct MeshIn {
    @location(0) pos: vec3f,
    @location(1) nrm: vec2f,
    @location(2) uv: vec2f,
    @location(3) col: vec4f,
    @location(4) m0: vec4f,
    @location(5) m1: vec4f,
    @location(6) m2: vec4f,
    @location(7) base: vec4f,
    // metallic, roughness, flags/255 (1 toon, 2 normal map, 4 unlit, 8 active), vertex colour amount
    @location(8) mat: vec4f,
    @location(9) emit: vec4f,
    @location(10) id: u32,
}
struct MeshV {
    @builtin(position) clip: vec4f,
    @location(0) world: vec3f,
    @location(1) nrm: vec3f,
    @location(2) uv: vec2f,
    @location(3) base: vec4f,
    @location(4) mat: vec4f,
    @location(5) emit: vec4f,
    // id low, id high, mirrored
    @location(6) @interpolate(flat) id: vec4f,
}
fn place(i: MeshIn) -> MeshV {
    let p = vec4f(i.pos, 1.0);
    let w = vec3f(dot(i.m0, p), dot(i.m1, p), dot(i.m2, p));
    // columns of the cofactor matrix: right for normals under any scale
    let c0 = cross(i.m1.xyz, i.m2.xyz);
    let c1 = cross(i.m2.xyz, i.m0.xyz);
    let c2 = cross(i.m0.xyz, i.m1.xyz);
    let n = oct_decode(i.nrm);
    let mirrored = dot(i.m0.xyz, c0) < 0.0;
    var o: MeshV;
    o.clip = V.proj * (V.view * vec4f(w, 1.0));
    o.world = w;
    let wn = vec3f(dot(c0, n), dot(c1, n), dot(c2, n));
    o.nrm = wn * select(1.0, -1.0, mirrored) / max(length(wn), 1e-20);
    o.uv = i.uv;
    o.base = vec4f(mix(i.base.rgb, i.col.rgb, i.mat.w), i.base.a);
    o.mat = i.mat;
    o.emit = i.emit;
    o.id = vec4f(f32(i.id % 2039u), f32((i.id / 2039u) % 2039u), select(0.0, 1.0, mirrored), 0.0);
    return o;
}
@vertex fn vs_mesh(i: MeshIn) -> MeshV { return place(i); }

// light from the studio on a white surface, by direction in view space
fn studio(n: vec3f) -> vec3f {
    let l = vec3f(0.1675, 0.1678, 0.1697)
        + vec3f(-0.1147, -0.1232, -0.1238) * n.x + vec3f(0.1106, 0.1162, 0.1235) * n.y + vec3f(0.1617, 0.171, 0.173) * n.z
        + vec3f(-0.0562, -0.055, -0.0513) * n.x * n.y + vec3f(0.0876, 0.0868, 0.0857) * n.y * n.z
        + vec3f(0.0476, 0.0491, 0.0495) * (3.0 * n.z * n.z - 1.0) + vec3f(-0.0909, -0.0908, -0.0869) * n.x * n.z
        + vec3f(0.0038, 0.0038, 0.0034) * (n.x * n.x - n.y * n.y);
    return max(l, vec3f(0.028, 0.027, 0.025));
}

fn env(d: vec3f, rough: f32) -> vec3f {
    // a soft room: sky above, ground below, a big window and a strip light; blurrier when rough
    if V.count.y == 1u {
        return V.world.rgb;
    }
    let k = mix(9.0, 1.2, rough);
    let up = d.z;
    var c = mix(vec3f(0.17, 0.16, 0.15), vec3f(0.62, 0.68, 0.78), clamp(up * mix(1.6, 0.6, rough) * 0.5 + 0.5, 0.0, 1.0));
    let key = normalize(vec3f(-0.55, -0.55, 0.62));
    let rim = normalize(vec3f(0.75, 0.5, 0.35));
    let gain = mix(5.0, 1.1, sqrt(rough));
    c += vec3f(1.0, 0.95, 0.88) * gain * exp(-(1.0 - dot(d, key)) * k * 2.2);
    c += vec3f(0.75, 0.85, 1.0) * gain * 0.45 * exp(-(1.0 - dot(d, rim)) * k * 2.6);
    return c;
}
fn spec_scale(f0: vec3f, rough: f32, nv: f32) -> vec3f {
    let c0 = vec4f(-1.0, -0.0275, -0.572, 0.022);
    let c1 = vec4f(1.0, 0.0425, 1.04, -0.04);
    let r = rough * c0 + c1;
    let a = min(r.x * r.x, exp2(-9.28 * nv)) * r.x + r.y;
    return f0 * (-1.04 * a + r.z) + 1.04 * a + r.w;
}
// neutral, soft shoulder; keeps mid tones
fn tone(c: vec3f) -> vec3f {
    let x = max(c, vec3f(0.0));
    return srgb(x * (1.0 + x * 0.12) / (1.0 + x * 0.55));
}
fn lit(base: vec3f, metallic: f32, rough: f32, n: vec3f, v: vec3f, p: vec3f) -> vec3f {
    let nv = max(dot(n, v), 1e-3);
    let f0 = mix(vec3f(0.04), base, metallic);
    let r = reflect(-v, n);
    let diffuse = base * (1.0 - metallic);
    var c = vec3f(0.0);
    if V.count.y != 2u {
        c = diffuse * env(n, 1.0) + env(r, rough) * spec_scale(f0, rough, nv);
    }
    let a = max(rough * rough, 0.02);
    for (var k = 0u; k < V.count.x; k++) {
        let L = V.lights[k];
        var l = -L.dir.xyz;
        var e = L.color.rgb;
        if L.pos.w != 1.0 {
            let d = L.pos.xyz - p;
            let d2 = max(dot(d, d), 1e-4);
            l = d / sqrt(d2);
            e = e / d2;
            if L.pos.w == 2.0 {
                e *= smoothstep(L.dir.w, L.color.w, dot(-l, L.dir.xyz));
            } else if L.pos.w == 3.0 {
                e *= max(dot(-l, L.dir.xyz), 0.0);
            }
        }
        let nl = max(dot(n, l), 0.0);
        let h = normalize(l + v);
        let nh = max(dot(n, h), 0.0);
        let q = nh * nh * (a * a - 1.0) + 1.0;
        let g = a * a / (3.14159 * q * q) / max(4.0 * mix(nl * nv, 1.0, a * 0.5), 1e-3);
        let f = f0 + (1.0 - f0) * pow(1.0 - max(dot(h, v), 0.0), 5.0);
        c += (diffuse / 3.14159 + f * min(g, 60.0)) * e * nl;
    }
    return c;
}

@group(1) @binding(0) var tex_base: texture_2d<f32>;
@group(1) @binding(1) var tex_mr: texture_2d<f32>;
@group(1) @binding(2) var tex_nrm: texture_2d<f32>;
@group(1) @binding(3) var samp: sampler;

// the side that is seen
fn towards(nrm: vec3f, v: vec3f, front: bool) -> vec3f {
    let n = normalize(nrm) * select(-1.0, 1.0, front);
    // a smooth normal may look away at the rim
    return normalize(n + v * max(0.0, 0.02 - dot(n, v)));
}
fn surface(i: MeshV, front: bool, tex: vec4f, mr: vec2f, bump: vec3f) -> vec4f {
    let v = to_viewer(i.world);
    let facing = front != (i.id.z > 0.5);
    let n = towards(i.nrm, v, facing);
    let flags = u32(i.mat.z * 255.0 + 0.5);
    let base = i.base.rgb * tex.rgb;
    let nv = normalize((V.view * vec4f(n, 0.0)).xyz);
    var c: vec3f;
    if (flags & 4u) != 0u {
        c = srgb(base);
    } else if V.mode.x == 1u {
        if (flags & 1u) != 0u {
            // toon: base in the light, `emit` in the shade
            let l = normalize(vec3f(-0.5, -0.55, 0.65));
            // a picture of the shade comes in the place of the normal map
            let shade = select(i.emit.rgb, pow(clamp(bump * 0.5 + 0.5, vec3f(0.0), vec3f(1.0)), vec3f(2.2)), (flags & 2u) != 0u);
            c = srgb(mix(shade, base, smoothstep(-0.02, 0.02, dot(n, l) - i.emit.w)));
        } else {
            var m = n;
            if bump.z > -1.5 {
                // tangent frame from the picture's own directions
                let dp1 = dpdx(i.world); let dp2 = dpdy(i.world);
                let du1 = dpdx(i.uv); let du2 = dpdy(i.uv);
                let a = cross(dp2, n); let b = cross(n, dp1);
                let t = a * du1.x + b * du2.x;
                let s = a * du1.y + b * du2.y;
                let k = inverseSqrt(max(max(dot(t, t), dot(s, s)), 1e-20));
                m = normalize(t * k * bump.x + s * k * bump.y + n * bump.z);
            }
            c = tone(lit(base, clamp(i.mat.x * mr.y, 0.0, 1.0), clamp(i.mat.y * mr.x, 0.03, 1.0), m, v, i.world) + i.emit.rgb);
        }
    } else if V.mode.x == 3u {
        c = srgb(base);
    } else {
        let peak = normalize(vec3f(-0.223, 0.191, 0.956));
        let s = 0.115 * exp((dot(nv, peak) - 1.0) * 26.0) + 0.018 * max(nv.z, 0.0);
        c = srgb(base * studio(nv) * 1.0 + s * (0.25 + 0.75 * (1.0 - i.mat.y)) * 1.2);
    }
    if V.mode.w == 1u {
        c = mix(c, select(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, 1.0), facing), 0.5);
    }
    let alpha = i.base.a * tex.a * V.fx2.y;
    return vec4f(c * alpha, alpha);
}
@fragment fn fs_mesh(i: MeshV, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    return surface(i, front, vec4f(1.0), vec2f(1.0), vec3f(0.0, 0.0, -2.0));
}
@fragment fn fs_mesh_tex(i: MeshV, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    var t = textureSample(tex_base, samp, i.uv);
    // cut-outs (leaves, hair cards): there or not there, with a hard edge
    if i.base.a > 0.98 {
        if t.a < 0.4 { discard; }
        t.a = 1.0;
    }
    t = vec4f(pow(t.rgb, vec3f(2.2)), t.a);
    let mr = textureSample(tex_mr, samp, i.uv);
    let b = textureSample(tex_nrm, samp, i.uv).xyz * 2.0 - 1.0;
    let flags = u32(i.mat.z * 255.0 + 0.5);
    let o = surface(i, front, t, mr.gb, select(vec3f(0.0, 0.0, -2.0), b, (flags & 2u) != 0u));
    if o.a < 0.02 { discard; }
    return o;
}

// what the last pass has to know about every point: normal in view space, object, depth. In pictures
// of their own (`V.size.w` times finer than the screen), because the driver cannot read single samples
struct Data {
    @location(0) geo: vec4f,
    // the depth buffer itself cannot be read on every driver either
    @location(1) depth: vec4f,
}
fn data(i: MeshV, front: bool) -> Data {
    let nv = normalize((V.view * vec4f(towards(i.nrm, to_viewer(i.world), front != (i.id.z > 0.5)), 0.0)).xyz);
    let q = V.proj * (V.view * vec4f(i.world, 1.0));
    var o: Data;
    o.geo = vec4f(oct_encode(nv), i.id.x, i.id.y);
    o.depth = unpack4x8unorm(bitcast<u32>(max(q.z / q.w, 1e-12)));
    return o;
}
@fragment fn fs_data(i: MeshV, @builtin(front_facing) front: bool) -> Data { return data(i, front); }
@fragment fn fs_data_tex(i: MeshV, @builtin(front_facing) front: bool) -> Data {
    if textureSample(tex_base, samp, i.uv).a < select(0.02, 0.4, i.base.a > 0.98) { discard; }
    return data(i, front);
}

// selected objects alone: r = distance, g = 1 selected / 2 active, b a = id
@fragment fn fs_mask(i: MeshV) -> @location(0) vec4f {
    let flags = u32(i.mat.z * 255.0 + 0.5);
    return vec4f(-(V.view * vec4f(i.world, 1.0)).z, select(1.0, 2.0, (flags & 8u) != 0u), i.id.x, i.id.y);
}
@vertex fn vs_shadow(i: MeshIn) -> @builtin(position) vec4f {
    let p = vec4f(i.pos, 1.0);
    return V.shadow * vec4f(dot(i.m0, p), dot(i.m1, p), dot(i.m2, p), 1.0);
}

// ---------------------------------------------------------------- overlays

fn pull(clip: vec4f, steps: f32) -> vec4f {
    // towards the viewer, so that lines on a surface win
    var c = clip;
    let b = V.fx2.z * steps;
    c.z = select(c.z + b * 0.02 * c.w, c.z * (1.0 + b), V.cam.w > 0.5);
    return c;
}

struct LineV {
    @builtin(position) clip: vec4f,
    @location(0) color: vec4f,
    // across in pixels, half width, along in pixels, dash; times `w`, to stay linear on the screen
    @location(1) at: vec4f,
    @location(2) w: f32,
}
@vertex fn vs_line(@builtin(vertex_index) k: u32, @location(0) a: vec3f, @location(1) b: vec3f, @location(2) ca: vec4f, @location(3) cb: vec4f, @location(4) shape: vec2f) -> LineV {
    var va = V.view * vec4f(a, 1.0);
    var vb = V.view * vec4f(b, 1.0);
    if V.cam.w > 0.5 {
        // cut at the near plane, or the line turns inside out
        let near = -V.proj[3][2];
        if va.z > near && vb.z > near {
            var o: LineV;
            o.clip = vec4f(2.0, 2.0, 2.0, 1.0);
            return o;
        }
        if va.z > near { va = mix(va, vb, (va.z - near) / (va.z - vb.z)); }
        if vb.z > near { vb = mix(vb, va, (vb.z - near) / (vb.z - va.z)); }
    }
    let pa = V.proj * va;
    let pb = V.proj * vb;
    let half_size = V.size.xy * 0.5;
    let sa = pa.xy / pa.w * half_size;
    let sb = pb.xy / pb.w * half_size;
    let len = length(sb - sa);
    let dir = select(vec2f(1.0, 0.0), (sb - sa) / max(len, 1e-6), len > 1e-4);
    let end = f32(k & 1u);
    let side = f32((k >> 1u) & 1u) * 2.0 - 1.0;
    let w = shape.x * V.size.z * 0.5;
    let r = w + 0.75;
    var o: LineV;
    let c = select(pa, pb, end > 0.5);
    let off = (vec2f(-dir.y, dir.x) * side * r + dir * (end * 2.0 - 1.0) * 0.5) / half_size;
    o.clip = pull(vec4f(c.xy + off * c.w, c.zw), 1.0);
    o.color = select(ca, cb, end > 0.5);
    o.w = o.clip.w;
    o.at = vec4f(side * r, w, end * len, shape.y * V.size.z) * o.w;
    return o;
}
@fragment fn fs_line(i: LineV) -> @location(0) vec4f {
    let at = i.at / i.w;
    var a = clamp(at.y + 0.5 - abs(at.x), 0.0, 1.0) * i.color.a;
    if at.w > 0.0 {
        a *= step(fract(at.z / (at.w * 2.0)), 0.5);
    }
    if a < 0.004 { discard; }
    return vec4f(i.color.rgb * a, a);
}

struct DotV {
    @builtin(position) clip: vec4f,
    @location(0) color: vec4f,
    @location(1) edge: vec4f,
    @location(2) at: vec3f,
}
fn dot_at(clip: vec4f, k: u32, size: f32, bias: f32) -> DotV {
    let c = vec2f(f32(k & 1u), f32((k >> 1u) & 1u)) * 2.0 - 1.0;
    let r = size * V.size.z * 0.5;
    var o: DotV;
    o.at = vec3f(c * (r + 1.0), r);
    o.clip = pull(vec4f(clip.xy + c * (r + 1.0) / (V.size.xy * 0.5) * clip.w, clip.zw), bias);
    return o;
}
@vertex fn vs_dot(@builtin(vertex_index) k: u32, @location(0) p: vec3f, @location(1) color: vec4f, @location(2) edge: vec4f, @location(3) size: f32) -> DotV {
    var o = dot_at(V.proj * (V.view * vec4f(p, 1.0)), k, size, 3.0);
    o.color = color;
    o.edge = edge;
    return o;
}
@fragment fn fs_dot(i: DotV) -> @location(0) vec4f {
    let d = length(i.at.xy);
    let a = clamp(i.at.z + 0.5 - d, 0.0, 1.0);
    let ring = clamp(d - (i.at.z - 1.0 * V.size.z) + 0.5, 0.0, 1.0) * step(0.01, i.edge.a);
    let c = mix(i.color, i.edge, ring);
    if a * c.a < 0.004 { discard; }
    return vec4f(c.rgb, 1.0) * a * c.a;
}

struct FillV {
    @builtin(position) clip: vec4f,
    @location(0) color: vec4f,
}
@vertex fn vs_fill(@location(0) p: vec3f, @location(1) color: vec4f) -> FillV {
    var o: FillV;
    o.clip = pull(V.proj * (V.view * vec4f(p, 1.0)), 0.5);
    o.color = vec4f(color.rgb * color.a, color.a);
    return o;
}
@fragment fn fs_fill(i: FillV) -> @location(0) vec4f { return i.color; }

// ---------------------------------------------------------------- editing a mesh
// colours come with the draw: `base` = normal, `emit` = selected

struct EditIn {
    @location(0) pos: vec3f,
    // 1 selected, 2 active
    @location(1) state: u32,
    @location(4) m0: vec4f,
    @location(5) m1: vec4f,
    @location(6) m2: vec4f,
    @location(7) base: vec4f,
    @location(8) mat: vec4f,
    @location(9) emit: vec4f,
}
fn edit_clip(i: EditIn) -> vec4f {
    let p = vec4f(i.pos, 1.0);
    return V.proj * (V.view * vec4f(dot(i.m0, p), dot(i.m1, p), dot(i.m2, p), 1.0));
}
fn edit_color(i: EditIn) -> vec4f {
    return select(i.base, i.emit, (i.state & 1u) != 0u);
}
@vertex fn vs_edit(i: EditIn) -> FillV {
    var o: FillV;
    // mat.x: how far in front
    o.clip = pull(edit_clip(i), i.mat.x * 255.0 * 0.25);
    let c = select(i.base, edit_color(i), i.mat.y > 0.5);
    o.color = vec4f(c.rgb * c.a, c.a);
    return o;
}
@vertex fn vs_edit_dot(@builtin(vertex_index) k: u32, i: EditIn) -> DotV {
    var o = dot_at(edit_clip(i), k, i.mat.z * 255.0 * 0.25 * select(1.0, 1.25, (i.state & 1u) != 0u), 3.5);
    o.color = select(edit_color(i), vec4f(1.0), (i.state & 2u) != 0u);
    o.edge = vec4f(0.0);
    return o;
}

// ---------------------------------------------------------------- picture

struct Full {
    @builtin(position) clip: vec4f,
    @location(0) uv: vec2f,
}
@vertex fn vs_full(@builtin(vertex_index) k: u32) -> Full {
    let p = vec2f(f32((k << 1u) & 2u), f32(k & 2u));
    var o: Full;
    o.clip = vec4f(p * 2.0 - 1.0, 0.0, 1.0);
    o.uv = vec2f(p.x, 1.0 - p.y);
    return o;
}

@group(1) @binding(0) var t_color: texture_2d<f32>;
@group(1) @binding(1) var t_geo: texture_2d<f32>;
@group(1) @binding(2) var t_depth: texture_2d<f32>;
@group(1) @binding(3) var t_mask: texture_2d<f32>;
@group(1) @binding(4) var t_ao: texture_2d<f32>;
@group(1) @binding(5) var t_over: texture_2d<f32>;
@group(1) @binding(6) var t_front: texture_2d<f32>;
@group(1) @binding(7) var t_picture: texture_2d<f32>;
@group(1) @binding(8) var t_shadow: texture_depth_2d;
@group(1) @binding(9) var s_smooth: sampler;
@group(1) @binding(10) var s_shadow: sampler_comparison;
@group(1) @binding(11) var t_grid: texture_2d<f32>;

// the points of the data below one pixel
fn samples() -> i32 { return i32(V.size.w * V.size.w); }
fn sub(p: vec2i, k: i32) -> vec2i { return p * i32(V.size.w) + vec2i(k & 1, k >> 1u); }
fn depth_at(p: vec2i, k: i32) -> f32 { return bitcast<f32>(pack4x8unorm(textureLoad(t_depth, sub(p, k), 0))); }
fn geo_at(p: vec2i, k: i32) -> vec4f { return textureLoad(t_geo, sub(p, k), 0); }
fn mask_at(p: vec2i, k: i32) -> vec4f { return textureLoad(t_mask, sub(p, k), 0); }
fn clampi(p: vec2i) -> vec2i { return clamp(p, vec2i(0), vec2i(V.size.xy) - 1); }
fn at_pixel(p: vec2i, depth: f32) -> vec3f {
    let uv = (vec2f(p) + 0.5) / V.size.xy;
    let q = V.inv_proj * vec4f(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    return q.xyz / q.w;
}

// how much of the half sphere above a point is covered close by
@fragment fn fs_ao(i: Full) -> @location(0) vec4f {
    let p = vec2i(i.clip.xy);
    let d = depth_at(p, 0);
    if d <= 0.0 { return vec4f(1.0); }
    let c = at_pixel(p, d);
    let n = oct_decode(geo_at(p, 0).xy);
    let reach = V.fx.w;
    // metres to pixels here
    let one = V.proj * vec4f(reach, 0.0, c.z, 1.0);
    let zero = V.proj * vec4f(0.0, 0.0, c.z, 1.0);
    let radius = min(abs(one.x / one.w - zero.x / zero.w) * V.size.x * 0.5, V.size.y * 0.25);
    if radius < 1.5 { return vec4f(1.0); }
    // 4x4 pattern; the blur in the last pass removes it
    let turn = f32((((p.x & 3) * 4 + (p.y & 3)) * 7) & 15) / 16.0;
    var sum = 0.0;
    for (var k = 0; k < 10; k++) {
        let t = (f32(k) + turn) / 10.0;
        let a = (f32(k) * 2.399963 + turn * 6.2832);
        let q = p + vec2i(vec2f(cos(a), sin(a)) * radius * t * t + vec2f(cos(a), sin(a)) * 1.5);
        let dq = depth_at(clampi(q), 0);
        if dq <= 0.0 { continue; }
        let e = at_pixel(clampi(q), dq) - c;
        let l = length(e);
        sum += max(dot(n, e) / max(l, 1e-6) - 0.08, 0.0) * clamp(1.0 - l / (reach * 1.5), 0.0, 1.0);
    }
    return vec4f(clamp(1.0 - sum / 10.0 * 2.2, 0.0, 1.0));
}
fn smooth_ao(p: vec2i, d: f32) -> f32 {
    let z = dist_of(d);
    var sum = 0.0;
    var w = 0.0;
    for (var y = -2; y < 2; y++) {
        for (var x = -2; x < 2; x++) {
            let q = clampi(p + vec2i(x, y));
            let dq = depth_at(q, 0);
            let k = select(0.0, exp(-abs(dist_of(max(dq, 1e-12)) - z) / (V.fx.w * 0.3 + 1e-6)), dq > 0.0) + 1e-5;
            sum += textureLoad(t_ao, q, 0).r * k;
            w += k;
        }
    }
    return sum / w;
}
fn normal_at(p: vec2i) -> vec3f {
    let q = clampi(p);
    if depth_at(q, 0) <= 0.0 { return vec3f(0.0); }
    return oct_decode(geo_at(q, 0).xy);
}
// > 0 on ridges, < 0 in valleys
fn curvature(p: vec2i) -> f32 {
    let r = max(1, i32(V.size.z));
    let me = geo_at(p, 0).zw;
    var q = array<vec2i, 4>(p + vec2i(r, 0), p - vec2i(r, 0), p + vec2i(0, r), p - vec2i(0, r));
    for (var k = 0; k < 4; k++) {
        if any(geo_at(clampi(q[k]), 0).zw != me) || depth_at(clampi(q[k]), 0) <= 0.0 { return 0.0; }
    }
    return normal_at(q[0]).x - normal_at(q[1]).x + normal_at(q[3]).y - normal_at(q[2]).y;
}
fn shadowed(p: vec3f, n: vec3f) -> f32 {
    let q = V.shadow * vec4f(p + n * V.sun.w, 1.0);
    let uv = vec2f(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
    if any(uv < vec2f(0.002)) || any(uv > vec2f(0.998)) { return 0.0; }
    let one = 1.0 / vec2f(textureDimensions(t_shadow));
    var s = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            s += textureSampleCompareLevel(t_shadow, s_shadow, uv + vec2f(f32(x), f32(y)) * one, q.z - 0.0015);
        }
    }
    return 1.0 - s / 9.0;
}
fn grid_lines(uv: vec2f, fw: vec2f, cell: f32, width: f32) -> f32 {
    let d = abs(fract(uv / cell - 0.5) - 0.5) * cell / fw;
    // a direction in which lines come closer than a few pixels fades out
    let room = clamp((cell / fw - 3.0) / 6.0, vec2f(0.0), vec2f(1.0));
    let a = clamp(width * 0.5 + 0.5 - d, vec2f(0.0), vec2f(1.0)) * room;
    return max(a.x, a.y);
}

// floor and axes; the depth they are at decides, sample by sample, what hides them
struct GridOut {
    @location(0) color: vec4f,
    @builtin(frag_depth) depth: f32,
}
@fragment fn fs_grid(i: Full) -> GridOut {
    let ndc = vec2f(i.uv.x * 2.0 - 1.0, 1.0 - i.uv.y * 2.0);
    let near = V.inv_vp * vec4f(ndc, 1.0, 1.0);
    let far = V.inv_vp * vec4f(ndc, 1e-6, 1.0);
    let ro = near.xyz / near.w;
    let rd = normalize(far.xyz / far.w - ro);
    let slope = dot(rd, V.grid_n.xyz);
    let t = -dot(ro, V.grid_n.xyz) / select(slope, 1e-9, abs(slope) < 1e-9);
    let hit = ro + rd * t;
    let guv = vec2f(dot(hit, V.grid_u.xyz), dot(hit, V.grid_v.xyz));
    let fw = max(fwidth(guv), vec2f(1e-9));

    // the scale moves smoothly from one power of ten to the next
    let px = V.size.z;
    let one = max(length(fw) * 0.7071, 1e-9) * 14.0 * px;
    let level = max(log(one) / log(10.0), log(V.grid_u.w) / log(10.0));
    let cell = pow(10.0, ceil(level));
    let fade = smoothstep(0.0, 1.0, clamp(ceil(level) - level, 0.0, 1.0) * 1.6);
    let a = max(grid_lines(guv, fw, cell, px) * fade * 0.55, grid_lines(guv, fw, cell * 10.0, px));
    var gc = vec4f(V.grid_line.rgb, a * V.grid_line.a);
    let da = abs(guv) / fw;
    let ax = clamp(px * 0.65 + 0.5 - da.y, 0.0, 1.0) * V.axis_u.a;
    let ay = clamp(px * 0.65 + 0.5 - da.x, 0.0, 1.0) * V.axis_v.a;
    gc = mix(gc, vec4f(V.axis_u.rgb, 1.0), ax);
    gc = mix(gc, vec4f(V.axis_v.rgb, 1.0), ay);
    var o: GridOut;
    // behind everything, unless it is the floor
    o.depth = 1e-7;
    if V.mode.z == 1u {
        // looking along the plane, or far away: gone
        gc.a *= smoothstep(0.0, 0.14, abs(slope));
        let q = V.proj * (V.view * vec4f(hit, 1.0));
        if q.w <= 0.0 || V.cam.w > 0.5 && t <= 0.0 { gc.a = 0.0; }
        let gd = q.z / q.w;
        o.depth = clamp(gd + select(1e-5, gd * 1e-4, V.cam.w > 0.5), 0.0, 1.0);
    }
    o.color = vec4f(gc.rgb * gc.a, gc.a);
    return o;
}

@fragment fn fs_final(i: Full) -> @location(0) vec4f {
    let p = vec2i(i.clip.xy);
    let ndc = vec2f(i.uv.x * 2.0 - 1.0, 1.0 - i.uv.y * 2.0);
    let sky = mix(V.bg_bottom, V.bg_top, 1.0 - i.uv.y).rgb;
    var c = sky;
    let depth = depth_at(p, 0);
    if V.mode.x == 2u {
        let pic = textureSampleLevel(t_picture, s_smooth, i.uv, 0.0);
        c = pic.rgb + sky * (1.0 - pic.a);
    } else {
        let col = textureLoad(t_color, p, 0);
        var s = col.rgb;
        if depth > 0.0 {
            var k = 1.0;
            if V.fx.z > 0.0 { k *= mix(1.0, smooth_ao(p, depth), V.fx.z); }
            if V.fx2.x > 0.0 {
                let w = V.inv_vp * vec4f(ndc, depth, 1.0);
                let n = transpose(mat3x3f(V.view[0].xyz, V.view[1].xyz, V.view[2].xyz)) * normal_at(p);
                let away = clamp(1.0 - dot(n, V.sun.xyz) * 6.0, 0.0, 1.0);
                k *= 1.0 - V.fx2.x * max(shadowed(w.xyz / w.w, n), away);
            }
            if V.fx.x > 0.0 || V.fx.y > 0.0 {
                let u = curvature(p);
                k *= 1.0 + clamp(max(u, 0.0) * V.fx.x + min(u, 0.0) * V.fx.y, -0.6, 0.8);
            }
            s *= k;
        }
        c = s + sky * (1.0 - col.a);
    }

    // thin dark lines where one object ends
    if V.mode.y == 1u && V.mode.x != 2u {
        var hits = 0.0;
        for (var k = 0; k < samples(); k++) {
            let me = geo_at(p, k).zw;
            let a = geo_at(clampi(p + vec2i(1, 0)), k).zw;
            let b = geo_at(clampi(p + vec2i(0, 1)), k).zw;
            hits += select(0.0, 1.0, any(a != me) || any(b != me));
        }
        c = mix(c, vec3f(0.0), hits / f32(samples()) * 0.55);
    }

    let grid = textureLoad(t_grid, p, 0);
    c = grid.rgb + c * (1.0 - grid.a);

    // outline of what is selected
    if V.fx2.w > 0.0 {
        let r = V.fx2.w;
        var e = array<vec2f, 8>(vec2f(1.0, 0.0), vec2f(-1.0, 0.0), vec2f(0.0, 1.0), vec2f(0.0, -1.0), vec2f(0.7071, 0.7071), vec2f(-0.7071, 0.7071), vec2f(0.7071, -0.7071), vec2f(-0.7071, -0.7071));
        var line = vec4f(0.0);
        for (var k = 0; k < samples(); k++) {
            let me = mask_at(p, k);
            var best = me;
            var found = false;
            for (var j = 0; j < 8; j++) {
                let o = mask_at(clampi(p + vec2i(round(e[j] * r))), k);
                if any(o.zw != me.zw) || (o.y == 0.0) != (me.y == 0.0) {
                    found = true;
                    if o.y > best.y || best.y == 0.0 { best = o; }
                }
            }
            if found {
                let d = depth_at(p, k);
                let front = d <= 0.0 || dist_of(d) > best.x * 0.996 - 0.002 || me.y > 0.0 && dist_of(d) > me.x * 0.996 - 0.002;
                let col = select(V.select_line, V.active_line, best.y > 1.5);
                let a = select(0.35, 1.0, front);
                line += vec4f(col.rgb * a, a);
            }
        }
        line /= f32(samples());
        c = line.rgb + c * (1.0 - line.a);
    }
    let over = textureLoad(t_over, p, 0);
    c = over.rgb + c * (1.0 - over.a);
    let front = textureLoad(t_front, p, 0);
    c = front.rgb + c * (1.0 - front.a);
    return vec4f(c, 1.0);
}

@group(1) @binding(0) var t_out: texture_2d<f32>;
@group(1) @binding(1) var s_out: sampler;
@fragment fn fs_show(i: Full) -> @location(0) vec4f { return textureSampleLevel(t_out, s_out, i.uv, 0.0); }
