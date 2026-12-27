//! Drawing a view with the graphics card. [`Frame3d`] says what to draw; it is made on the window's
//! thread and drawn into textures of its own, which egui then shows. Plain vertex, index, instance
//! and uniform buffers only, so that OpenGL inside WSL can run it.

use bytemuck::{Pod, Zeroable};
use egui_wgpu::wgpu::{self, util::DeviceExt};
use genga_core::*;
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

pub const SAMPLES: u32 = 4;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const GEO: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// the four bytes of a float: float targets with one channel are missing on some drivers
const DIST: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const SHADOW_SIZE: u32 = 2048;

/// Everything one view shows. Two frames with the same `Arc` are the same picture and cost nothing.
#[derive(Clone, Default)]
pub struct Frame3d {
    pub id: u64,
    /// pixels
    pub size: [u32; 2],
    pub view: ViewUniform,
    pub instances: Vec<Inst>,
    pub meshes: Vec<MeshDraw>,
    /// see-through, drawn back to front after the others
    pub glassy: Vec<MeshDraw>,
    /// the selected ones again, for their outline
    pub outlined: Vec<MeshDraw>,
    pub wires: Vec<WireDraw>,
    /// 0 = hidden by surfaces, 1 = in front of everything
    pub layers: [Layer; 2],
    pub picture: Option<(Arc<image::RgbaImage>, u64)>,
}
#[derive(Clone, Default)]
pub struct Layer {
    pub fills: Vec<FillVert>,
    pub lines: Vec<Line>,
    pub dots: Vec<Dot>,
}
impl Layer {
    pub fn is_empty(&self) -> bool {
        self.fills.is_empty() && self.lines.is_empty() && self.dots.is_empty()
    }
}
#[derive(Clone)]
pub struct MeshDraw {
    pub mesh: Arc<RenderMesh>,
    /// `None` = all triangles
    pub slot: Option<u32>,
    pub instances: std::ops::Range<u32>,
    pub textures: Option<Arc<MaterialMaps>>,
}
/// Lines, points and tinted faces of a polygon mesh.
#[derive(Clone)]
pub struct WireDraw {
    pub mesh: Arc<Mesh>,
    /// instances for edges, selected edges, points, faces; the colours are in them
    pub edges: Option<u32>,
    pub picked_edges: Option<u32>,
    pub dots: Option<u32>,
    pub faces: Option<u32>,
    /// how many copies (edges only)
    pub count: u32,
    pub through: bool,
    pub active_vert: u32,
}
/// Pictures of a material for the quick preview.
#[derive(Debug, Default)]
pub struct MaterialMaps {
    pub base: Option<Arc<image::RgbaImage>>,
    /// green = roughness, blue = metallic
    pub rough_metal: Option<Arc<image::RgbaImage>>,
    /// for a toon material: its colours in the shade, like `base`
    pub normal: Option<Arc<image::RgbaImage>>,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct Inst {
    /// rows of the 3x4 matrix
    pub m: [[f32; 4]; 3],
    /// linear colour, 0..65535
    pub base: [u16; 4],
    /// metallic, roughness, flags, vertex colour amount
    pub mat: [u8; 4],
    pub id: u32,
    /// half floats: glow; shade colour and shift of a toon material; colour of selected parts
    pub emit: [u16; 4],
}
impl Inst {
    pub fn new(t: &Affine3A) -> Inst {
        Inst::default().placed(t)
    }
    pub fn placed(mut self, t: &Affine3A) -> Inst {
        let (m, p) = (t.matrix3.to_cols_array_2d(), t.translation.to_array());
        self.m = std::array::from_fn(|i| [m[0][i], m[1][i], m[2][i], p[i]]);
        self
    }
    pub fn color(mut self, c: [f32; 4]) -> Inst {
        self.base = c.map(|x| (x.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16);
        self
    }
    pub fn emit(mut self, c: [f32; 4]) -> Inst {
        self.emit = c.map(|x| half(x));
        self
    }
}
/// f32 to half float, without subnormals.
pub fn half(x: f32) -> u16 {
    let b = x.to_bits();
    let (s, e, m) = ((b >> 16 & 0x8000) as u16, (b >> 23 & 255) as i32 - 112, b >> 13 & 0x3ff);
    if e <= 0 { s } else if e >= 31 { s | 0x7bff } else { s | (e as u16) << 10 | m as u16 }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Line {
    pub a: [f32; 3],
    pub b: [f32; 3],
    pub ca: [u8; 4],
    pub cb: [u8; 4],
    /// points
    pub width: f32,
    /// length of dashes in points, 0 = solid
    pub dash: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Dot {
    pub p: [f32; 3],
    pub color: [u8; 4],
    /// rim; transparent = none
    pub edge: [u8; 4],
    /// diameter in points
    pub size: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct FillVert {
    pub p: [f32; 3],
    pub color: [u8; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct LightUniform {
    pub pos: [f32; 4],
    pub dir: [f32; 4],
    pub color: [f32; 4],
}
/// Same layout as `View` in the shader, where the fields are explained.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct ViewUniform {
    pub view: [[f32; 4]; 4],
    pub proj: [[f32; 4]; 4],
    pub inv_vp: [[f32; 4]; 4],
    pub inv_proj: [[f32; 4]; 4],
    pub shadow: [[f32; 4]; 4],
    pub cam: [f32; 4],
    pub size: [f32; 4],
    pub bg_top: [f32; 4],
    pub bg_bottom: [f32; 4],
    pub mode: [u32; 4],
    pub fx: [f32; 4],
    pub fx2: [f32; 4],
    pub sun: [f32; 4],
    pub grid_n: [f32; 4],
    pub grid_u: [f32; 4],
    pub grid_v: [f32; 4],
    pub grid_line: [f32; 4],
    pub axis_u: [f32; 4],
    pub axis_v: [f32; 4],
    pub select_line: [f32; 4],
    pub active_line: [f32; 4],
    pub world: [f32; 4],
    pub count: [u32; 4],
    pub lights: [LightUniform; 16],
}
impl Default for ViewUniform {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// Lives in egui's renderer and is shared by all 3D views of the window.
pub struct Gpu {
    p: Pipelines,
    meshes: HashMap<usize, GpuMesh>,
    wires: HashMap<usize, GpuWire>,
    textures: HashMap<usize, GpuTexture>,
    views: HashMap<u64, GpuView>,
    white: wgpu::TextureView,
    smooth: wgpu::Sampler,
    compare: wgpu::Sampler,
    repeat: wgpu::Sampler,
    tick: u64,
    pub stats: GpuStats,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct GpuStats {
    pub draws: u32,
    pub triangles: u64,
    pub uploaded: u64,
}
struct Pipelines {
    view_layout: wgpu::BindGroupLayout,
    maps_layout: wgpu::BindGroupLayout,
    ao_layout: wgpu::BindGroupLayout,
    final_layout: wgpu::BindGroupLayout,
    show_layout: wgpu::BindGroupLayout,
    mesh: wgpu::RenderPipeline,
    mesh_maps: wgpu::RenderPipeline,
    glass: wgpu::RenderPipeline,
    glass_maps: wgpu::RenderPipeline,
    data: wgpu::RenderPipeline,
    data_maps: wgpu::RenderPipeline,
    grid: wgpu::RenderPipeline,
    mask: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    line: wgpu::RenderPipeline,
    dot: wgpu::RenderPipeline,
    fill: wgpu::RenderPipeline,
    fill_solid: wgpu::RenderPipeline,
    /// hidden by surfaces / seen through them
    edit_line: [wgpu::RenderPipeline; 2],
    edit_fill: [wgpu::RenderPipeline; 2],
    edit_dot: [wgpu::RenderPipeline; 2],
    ao: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    show: wgpu::RenderPipeline,
}
struct GpuMesh {
    /// keeps the address from being used again
    src: Arc<RenderMesh>,
    pos: wgpu::Buffer,
    nrm: wgpu::Buffer,
    attr: wgpu::Buffer,
    index: wgpu::Buffer,
    /// (slot, first index, count)
    slots: Vec<(u32, u32, u32)>,
    count: u32,
    used: u64,
}
struct GpuWire {
    src: Arc<Mesh>,
    pos: wgpu::Buffer,
    /// per vertex: 1 selected, 2 active
    state: wgpu::Buffer,
    edges: wgpu::Buffer,
    edge_count: u32,
    picked: Option<Picked>,
    used: u64,
}
struct Picked {
    key: [usize; 3],
    active: u32,
    edges: Option<(wgpu::Buffer, u32)>,
    tris: Option<(wgpu::Buffer, u32)>,
}
struct GpuTexture {
    _src: Arc<image::RgbaImage>,
    view: wgpu::TextureView,
    used: u64,
}
/// A buffer that is written anew every time and grows when needed.
struct Stream {
    buf: wgpu::Buffer,
    usage: wgpu::BufferUsages,
}
impl Stream {
    fn new(d: &wgpu::Device, usage: wgpu::BufferUsages) -> Stream {
        Stream { buf: Self::make(d, 1024, usage), usage }
    }
    fn make(d: &wgpu::Device, size: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
        d.create_buffer(&wgpu::BufferDescriptor { label: Some("stream"), size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false })
    }
    fn write<T: Pod>(&mut self, d: &wgpu::Device, q: &wgpu::Queue, data: &[T]) -> u64 {
        let bytes: &[u8] = bytemuck::cast_slice(data);
        if bytes.is_empty() {
            return 0;
        }
        if self.buf.size() < bytes.len() as u64 {
            self.buf = Self::make(d, (bytes.len() as u64 * 3 / 2).next_multiple_of(256), self.usage);
        }
        q.write_buffer(&self.buf, 0, bytes);
        bytes.len() as u64
    }
}
struct Targets {
    size: [u32; 2],
    color: wgpu::TextureView,
    color_flat: wgpu::TextureView,
    geo: wgpu::TextureView,
    dist: wgpu::TextureView,
    depth: wgpu::TextureView,
    mask: wgpu::TextureView,
    mask_depth: wgpu::TextureView,
    ao: wgpu::TextureView,
    over: wgpu::TextureView,
    over_flat: wgpu::TextureView,
    front_flat: wgpu::TextureView,
    front_depth: wgpu::TextureView,
    data_depth: wgpu::TextureView,
    grid_flat: wgpu::TextureView,
    /// how much finer `geo`, `dist` and `mask` are
    fine: u32,
    out: wgpu::Texture,
    out_view: wgpu::TextureView,
}
struct GpuView {
    t: Targets,
    uniform: wgpu::Buffer,
    view_group: wgpu::BindGroup,
    ao_group: wgpu::BindGroup,
    final_group: Option<(usize, bool, wgpu::BindGroup)>,
    show_group: wgpu::BindGroup,
    shadow: Option<wgpu::TextureView>,
    no_shadow: wgpu::TextureView,
    picture: Option<(u64, wgpu::Texture, wgpu::TextureView)>,
    instances: Stream,
    lines: [Stream; 2],
    dots: [Stream; 2],
    fills: [Stream; 2],
    /// the frame that is in `out`
    drawn: Option<Arc<Frame3d>>,
    used: u64,
}

const INST_ATTRS: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![4 => Float32x4, 5 => Float32x4, 6 => Float32x4, 7 => Unorm16x4, 8 => Unorm8x4, 10 => Uint32, 9 => Float16x4];
const LINE_ATTRS: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Unorm8x4, 3 => Unorm8x4, 4 => Float32x2];
const DOT_ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4, 2 => Unorm8x4, 3 => Float32];
const FILL_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Unorm8x4];
const POS_ATTR: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0 => Float32x3];
const NRM_ATTR: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![1 => Snorm16x2];
const UV_ATTRS: [wgpu::VertexAttribute; 2] = wgpu::vertex_attr_array![2 => Float32x2, 3 => Unorm8x4];
const STATE_ATTR: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![1 => Uint32];

fn buffer_of<'a>(stride: u64, each: wgpu::VertexStepMode, attributes: &'a [wgpu::VertexAttribute]) -> Option<wgpu::VertexBufferLayout<'a>> {
    Some(wgpu::VertexBufferLayout { array_stride: stride, step_mode: each, attributes })
}

impl Pipelines {
    fn new(d: &wgpu::Device, target: wgpu::TextureFormat) -> Pipelines {
        use wgpu::{BindingType as B, CompareFunction as C, PrimitiveTopology as T, ShaderStages as S, VertexStepMode::*};
        let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("3d view"), source: wgpu::ShaderSource::Wgsl(include_str!("shaders.wgsl").into()) });
        let layout = |name: &str, stages: S, types: &[B]| {
            let entries: Vec<_> = types.iter().enumerate().map(|(i, ty)| wgpu::BindGroupLayoutEntry { binding: i as u32, visibility: stages, ty: *ty, count: None }).collect();
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some(name), entries: &entries })
        };
        let float = |filterable, multisampled| B::Texture { sample_type: wgpu::TextureSampleType::Float { filterable }, view_dimension: wgpu::TextureViewDimension::D2, multisampled };
        let sampler = B::Sampler(wgpu::SamplerBindingType::Filtering);
        let view_layout = layout("view", S::VERTEX_FRAGMENT, &[B::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }]);
        let maps_layout = layout("maps", S::FRAGMENT, &[float(true, false), float(true, false), float(true, false), sampler]);
        let show_layout = layout("show", S::FRAGMENT, &[float(true, false), sampler]);
        let ao_layout = {
            let e = |binding, ty| wgpu::BindGroupLayoutEntry { binding, visibility: S::FRAGMENT, ty, count: None };
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("contact"), entries: &[e(1, float(false, false)), e(2, float(false, false))] })
        };
        let final_layout = layout("final", S::FRAGMENT, &[
            float(false, false), float(false, false), float(false, false), float(false, false), float(false, false), float(false, false), float(false, false), float(true, false),
            B::Texture { sample_type: wgpu::TextureSampleType::Depth, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, sampler, B::Sampler(wgpu::SamplerBindingType::Comparison), float(false, false),
        ]);

        let premul = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let build = |name: &str, vs: &str, fs: Option<&str>, groups: &[&wgpu::BindGroupLayout], buffers: &[Option<wgpu::VertexBufferLayout>], topology: T, targets: &[(wgpu::TextureFormat, bool)], depth: Option<(bool, C)>, samples: u32, bias: i32| {
            let mut all = vec![Some(&view_layout)];
            all.extend(groups.iter().map(|g| Some(*g)));
            let lay = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some(name), bind_group_layouts: &all, immediate_size: 0 });
            let targets: Vec<_> = targets.iter().map(|(format, blend)| Some(wgpu::ColorTargetState { format: *format, blend: blend.then_some(premul), write_mask: wgpu::ColorWrites::ALL })).collect();
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&lay),
                vertex: wgpu::VertexState { module: &module, entry_point: Some(vs), compilation_options: Default::default(), buffers },
                primitive: wgpu::PrimitiveState { topology, ..Default::default() },
                depth_stencil: depth.map(|(write, compare)| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState { constant: bias, slope_scale: if bias == 0 { 0.0 } else { 2.0 }, clamp: 0.0 },
                }),
                multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
                fragment: fs.map(|fs| wgpu::FragmentState { module: &module, entry_point: Some(fs), compilation_options: Default::default(), targets: &targets }),
                multiview_mask: None,
                cache: None,
            })
        };
        let inst = || buffer_of(size_of::<Inst>() as u64, Instance, &INST_ATTRS);
        let mesh_in = [buffer_of(12, Vertex, &POS_ATTR), buffer_of(4, Vertex, &NRM_ATTR), buffer_of(12, Vertex, &UV_ATTRS), inst()];
        let edit_in = |each| [buffer_of(12, each, &POS_ATTR), buffer_of(4, each, &STATE_ATTR), inst()];
        let mesh = |name: &str, fs: &str, maps: bool, glass: bool| {
            let g: &[&wgpu::BindGroupLayout] = if maps { &[&maps_layout] } else { &[] };
            build(name, "vs_mesh", Some(fs), g, &mesh_in, T::TriangleList, &[(COLOR, glass)], Some((!glass, C::GreaterEqual)), SAMPLES, 0)
        };
        let data = |name: &str, fs: &str, maps: bool| {
            let g: &[&wgpu::BindGroupLayout] = if maps { &[&maps_layout] } else { &[] };
            build(name, "vs_mesh", Some(fs), g, &mesh_in, T::TriangleList, &[(GEO, false), (DIST, false)], Some((true, C::GreaterEqual)), 1, 0)
        };
        let over = |name: &str, vs: &str, fs: &str, buffers: &[Option<wgpu::VertexBufferLayout>], topology, write, compare| build(name, vs, Some(fs), &[], buffers, topology, &[(COLOR, true)], Some((write, compare)), SAMPLES, 0);
        let edit = |name: &str, vs: &str, fs: &str, each, topology| [C::GreaterEqual, C::Always].map(|c| over(name, vs, fs, &edit_in(each), topology, false, c));
        // the dots of a mesh are drawn four corners at a time, one instance per vertex; the object's
        // matrix then comes from an instance buffer that does not advance
        let dots_in = {
            let mut l = edit_in(Instance);
            l[2] = buffer_of(0, Instance, &INST_ATTRS);
            l
        };
        Pipelines {
            mesh: mesh("mesh", "fs_mesh", false, false),
            mesh_maps: mesh("mesh with maps", "fs_mesh_tex", true, false),
            glass: mesh("glass", "fs_mesh", false, true),
            glass_maps: mesh("glass with maps", "fs_mesh_tex", true, true),
            data: data("data", "fs_data", false),
            data_maps: data("data with maps", "fs_data_tex", true),
            mask: build("mask", "vs_mesh", Some("fs_mask"), &[], &mesh_in, T::TriangleList, &[(GEO, false)], Some((true, C::GreaterEqual)), 1, 0),
            grid: over("grid", "vs_full", "fs_grid", &[], T::TriangleList, false, C::GreaterEqual),
            shadow: build("shadow", "vs_shadow", None, &[], &mesh_in, T::TriangleList, &[], Some((true, C::LessEqual)), 1, 2),
            line: over("lines", "vs_line", "fs_line", &[buffer_of(size_of::<Line>() as u64, Instance, &LINE_ATTRS)], T::TriangleStrip, false, C::GreaterEqual),
            dot: over("dots", "vs_dot", "fs_dot", &[buffer_of(size_of::<Dot>() as u64, Instance, &DOT_ATTRS)], T::TriangleStrip, false, C::GreaterEqual),
            fill: over("fills", "vs_fill", "fs_fill", &[buffer_of(size_of::<FillVert>() as u64, Vertex, &FILL_ATTRS)], T::TriangleList, false, C::GreaterEqual),
            fill_solid: over("solid fills", "vs_fill", "fs_fill", &[buffer_of(size_of::<FillVert>() as u64, Vertex, &FILL_ATTRS)], T::TriangleList, true, C::GreaterEqual),
            edit_line: edit("mesh edges", "vs_edit", "fs_fill", Vertex, T::LineList),
            edit_fill: edit("mesh faces", "vs_edit", "fs_fill", Vertex, T::TriangleList),
            edit_dot: [C::GreaterEqual, C::Always].map(|c| over("mesh points", "vs_edit_dot", "fs_dot", &dots_in, T::TriangleStrip, false, c)),
            ao: build("contact shading", "vs_full", Some("fs_ao"), &[&ao_layout], &[], T::TriangleList, &[(wgpu::TextureFormat::R8Unorm, false)], None, 1, 0),
            finish: build("final", "vs_full", Some("fs_final"), &[&final_layout], &[], T::TriangleList, &[(COLOR, false)], None, 1, 0),
            show: build("show", "vs_full", Some("fs_show"), &[&show_layout], &[], T::TriangleList, &[(target, false)], None, 1, 0),
            view_layout,
            maps_layout,
            ao_layout,
            final_layout,
            show_layout,
        }
    }
}

fn texture(d: &wgpu::Device, name: &str, size: [u32; 2], format: wgpu::TextureFormat, samples: u32, extra: wgpu::TextureUsages) -> wgpu::Texture {
    d.create_texture(&wgpu::TextureDescriptor {
        label: Some(name),
        size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        // what has samples is only drawn into: the GL driver of wgpu makes such a texture without them
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | if samples == 1 { wgpu::TextureUsages::TEXTURE_BINDING } else { wgpu::TextureUsages::empty() } | extra,
        view_formats: &[],
    })
}
fn group(d: &wgpu::Device, layout: &wgpu::BindGroupLayout, first: u32, items: &[wgpu::BindingResource]) -> wgpu::BindGroup {
    let entries: Vec<_> = items.iter().enumerate().map(|(i, r)| wgpu::BindGroupEntry { binding: first + i as u32, resource: r.clone() }).collect();
    d.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
}
fn tv(v: &wgpu::TextureView) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::TextureView(v)
}

impl Targets {
    fn new(d: &wgpu::Device, size: [u32; 2]) -> Targets {
        // four points per pixel for smooth outlines, unless the picture is very large
        let fine = if size[0] * size[1] < 3_500_000 && size[0].max(size[1]) <= 4096 { 2 } else { 1 };
        let none = wgpu::TextureUsages::empty();
        let t = |name: &str, f, samples| texture(d, name, size, f, samples, none).create_view(&Default::default());
        let x = |name: &str, f| texture(d, name, size.map(|s| s * fine), f, 1, none).create_view(&Default::default());
        let out = texture(d, "out", size, COLOR, 1, wgpu::TextureUsages::COPY_SRC);
        Targets {
            size,
            fine,
            color: t("color", COLOR, SAMPLES),
            color_flat: t("color resolved", COLOR, 1),
            geo: x("geo", GEO),
            dist: x("distance", DIST),
            data_depth: x("data depth", DEPTH),
            depth: t("depth", DEPTH, SAMPLES),
            mask: x("mask", GEO),
            mask_depth: x("mask depth", DEPTH),
            ao: t("contact", wgpu::TextureFormat::R8Unorm, 1),
            over: t("overlay", COLOR, SAMPLES),
            grid_flat: t("grid resolved", COLOR, 1),
            over_flat: t("overlay resolved", COLOR, 1),
            front_flat: t("front resolved", COLOR, 1),
            front_depth: t("front depth", DEPTH, SAMPLES),
            out_view: out.create_view(&Default::default()),
            out,
        }
    }
}

impl GpuView {
    fn new(d: &wgpu::Device, p: &Pipelines, smooth: &wgpu::Sampler, size: [u32; 2]) -> GpuView {
        let t = Targets::new(d, size);
        let uniform = d.create_buffer(&wgpu::BufferDescriptor { label: Some("view"), size: size_of::<ViewUniform>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let v = wgpu::BufferUsages::VERTEX;
        let two = || [Stream::new(d, v), Stream::new(d, v)];
        GpuView {
            view_group: group(d, &p.view_layout, 0, &[uniform.as_entire_binding()]),
            ao_group: group(d, &p.ao_layout, 1, &[tv(&t.geo), tv(&t.dist)]),
            show_group: group(d, &p.show_layout, 0, &[tv(&t.out_view), wgpu::BindingResource::Sampler(smooth)]),
            final_group: None,
            shadow: None,
            no_shadow: texture(d, "no shadow", [1, 1], DEPTH, 1, wgpu::TextureUsages::empty()).create_view(&Default::default()),
            picture: None,
            instances: Stream::new(d, v),
            lines: two(),
            dots: two(),
            fills: two(),
            drawn: None,
            used: 0,
            uniform,
            t,
        }
    }
}

/// Unit vector to two 16-bit numbers.
fn oct(n: Vec3) -> [i16; 2] {
    let s = n.x.abs() + n.y.abs() + n.z.abs();
    let p = if s > 0.0 { vec2(n.x, n.y) / s } else { vec2(0.0, 0.0) };
    let p = if n.z >= 0.0 { p } else { vec2((1.0 - p.y.abs()).copysign(p.x), (1.0 - p.x.abs()).copysign(p.y)) };
    [(p.x * 32767.0) as i16, (p.y * 32767.0) as i16]
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct UvColor {
    uv: [f32; 2],
    color: [u8; 4],
}

impl GpuMesh {
    /// `old`: a mesh with the same topology whose index and attribute buffers can stay.
    fn new(d: &wgpu::Device, q: &wgpu::Queue, m: &Arc<RenderMesh>, old: Option<GpuMesh>, sent: &mut u64) -> GpuMesh {
        let nrm: Vec<[i16; 2]> = m.normals.par_iter().with_min_len(8192).map(|n| oct(*n)).collect();
        *sent += m.positions.len() as u64 * 16;
        if let Some(mut o) = old.filter(|o| o.src.positions.len() == m.positions.len() && !m.positions.is_empty()) {
            q.write_buffer(&o.pos, 0, bytemuck::cast_slice(&m.positions));
            q.write_buffer(&o.nrm, 0, bytemuck::cast_slice(&nrm));
            o.src = m.clone();
            return o;
        }
        let make = |bytes: &[u8], usage| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("mesh"), contents: if bytes.is_empty() { &[0; 16] } else { bytes }, usage: usage | wgpu::BufferUsages::COPY_DST });
        let (v, i) = (wgpu::BufferUsages::VERTEX, wgpu::BufferUsages::INDEX);
        let attr: Vec<UvColor> = (0..m.positions.len()).into_par_iter().with_min_len(8192).map(|k| UvColor { uv: m.uvs.get(k).map_or([0.0; 2], |u| [u.x, 1.0 - u.y]), color: m.colors.get(k).map_or([255; 4], |c| c.map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)) }).collect();
        // triangles of one material together
        let first = m.tri_material.first().copied().unwrap_or(0);
        let (index, slots) = if m.tri_material.iter().all(|s| *s == first) {
            (make(bytemuck::cast_slice(&m.indices), i), vec![(first, 0, m.indices.len() as u32 * 3)])
        } else {
            let mut order: Vec<u32> = (0..m.indices.len() as u32).collect();
            order.par_sort_by_key(|t| m.tri_material[*t as usize]);
            let sorted: Vec<[u32; 3]> = order.par_iter().with_min_len(8192).map(|t| m.indices[*t as usize]).collect();
            let mut slots: Vec<(u32, u32, u32)> = vec![];
            for (k, t) in order.iter().enumerate() {
                let s = m.tri_material[*t as usize];
                match slots.last_mut() {
                    Some(l) if l.0 == s => l.2 += 3,
                    _ => slots.push((s, k as u32 * 3, 3)),
                }
            }
            (make(bytemuck::cast_slice(&sorted), i), slots)
        };
        *sent += m.positions.len() as u64 * 12 + m.indices.len() as u64 * 12;
        GpuMesh { pos: make(bytemuck::cast_slice(&m.positions), v), nrm: make(bytemuck::cast_slice(&nrm), v), attr: make(bytemuck::cast_slice(&attr), v), index, slots, count: m.indices.len() as u32 * 3, used: 0, src: m.clone() }
    }
}

impl GpuWire {
    fn new(d: &wgpu::Device, q: &wgpu::Queue, m: &Arc<Mesh>, old: Option<GpuWire>, sent: &mut u64) -> GpuWire {
        *sent += m.positions.len() as u64 * 12;
        if let Some(mut o) = old {
            let same = o.src.edges.ptr_eq(&m.edges) && o.src.positions.len() == m.positions.len() && !m.positions.is_empty();
            if same {
                if !o.src.positions.ptr_eq(&m.positions) {
                    q.write_buffer(&o.pos, 0, bytemuck::cast_slice(&m.positions));
                }
                if !(o.src.face_offsets.ptr_eq(&m.face_offsets) && o.src.corner_verts.ptr_eq(&m.corner_verts)) {
                    o.picked = None;
                }
                o.src = m.clone();
                return o;
            }
        }
        let make = |bytes: &[u8], usage| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("wire"), contents: if bytes.is_empty() { &[0; 16] } else { bytes }, usage: usage | wgpu::BufferUsages::COPY_DST });
        *sent += m.edges.len() as u64 * 8 + m.positions.len() as u64 * 4;
        GpuWire {
            pos: make(bytemuck::cast_slice(&m.positions), wgpu::BufferUsages::VERTEX),
            state: make(&vec![0; m.positions.len() * 4], wgpu::BufferUsages::VERTEX),
            edges: make(bytemuck::cast_slice(&m.edges), wgpu::BufferUsages::INDEX),
            edge_count: m.edges.len() as u32 * 2,
            picked: None,
            used: 0,
            src: m.clone(),
        }
    }
    /// Bring the selection up to date.
    fn pick(&mut self, d: &wgpu::Device, q: &wgpu::Queue, active: u32) {
        let m = &self.src;
        let key = [m.vert_select.id(), m.edge_select.id(), m.face_select.id()];
        if self.picked.as_ref().is_some_and(|p| p.key == key && p.active == active) {
            return;
        }
        let n = m.positions.len();
        let mut state: Vec<u32> = if m.vert_select.len() == n { m.vert_select.par_iter().with_min_len(8192).map(|s| *s as u32 & 1).collect() } else { vec![0; n] };
        if let Some(s) = state.get_mut(active as usize) {
            *s |= 2;
        }
        if n > 0 {
            q.write_buffer(&self.state, 0, bytemuck::cast_slice(&state));
        }
        let make = |ids: Vec<u32>| (!ids.is_empty()).then(|| (d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("picked"), contents: bytemuck::cast_slice(&ids), usage: wgpu::BufferUsages::INDEX }), ids.len() as u32));
        let edges = make(if m.edge_select.len() == m.edges.len() { m.edges.par_iter().zip(&m.edge_select[..]).with_min_len(8192).filter(|(_, s)| **s != 0).flat_map_iter(|(e, _)| *e).collect() } else { vec![] });
        let tris = make(if m.face_select.contains(&1) {
            let (t, f) = m.triangulate();
            t.par_iter().zip(&f).with_min_len(8192).filter(|(_, f)| m.face_select.get(**f as usize).is_some_and(|s| *s != 0)).flat_map_iter(|(t, _)| t.map(|c| m.corner_verts[c as usize])).collect()
        } else {
            vec![]
        });
        self.picked = Some(Picked { key, active, edges, tris });
    }
}

impl Gpu {
    /// `target` is the format of the window.
    pub fn new(d: &wgpu::Device, q: &wgpu::Queue, target: wgpu::TextureFormat) -> Gpu {
        let p = Pipelines::new(d, target);
        let sampler = |mode| {
            d.create_sampler(&wgpu::SamplerDescriptor { mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::MipmapFilterMode::Linear, address_mode_u: mode, address_mode_v: mode, ..Default::default() })
        };
        let (smooth, repeat) = (sampler(wgpu::AddressMode::ClampToEdge), sampler(wgpu::AddressMode::Repeat));
        let white = upload(d, q, &image::RgbaImage::from_pixel(1, 1, image::Rgba([255; 4]))).create_view(&Default::default());
        let compare = d.create_sampler(&wgpu::SamplerDescriptor { compare: Some(wgpu::CompareFunction::LessEqual), mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, ..Default::default() });
        Gpu { p, meshes: HashMap::new(), wires: HashMap::new(), textures: HashMap::new(), views: HashMap::new(), white, smooth, compare, repeat, tick: 0, stats: GpuStats::default() }
    }

    /// The finished picture of a view, for tests.
    pub fn picture(&self, id: u64) -> Option<&wgpu::Texture> {
        self.views.get(&id).map(|v| &v.t.out)
    }

    /// Draw a frame into its own texture, unless it is there already.
    pub fn draw(&mut self, d: &wgpu::Device, q: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, f: &Arc<Frame3d>) {
        let size = [f.size[0].clamp(1, 8192), f.size[1].clamp(1, 8192)];
        if self.views.get(&f.id).is_none_or(|v| v.t.size != size) {
            self.views.insert(f.id, GpuView::new(d, &self.p, &self.smooth, size));
        }
        let view = self.views.get_mut(&f.id).unwrap();
        if view.drawn.as_ref().is_some_and(|x| Arc::ptr_eq(x, f)) {
            return;
        }
        view.drawn = Some(f.clone());
        self.tick += 1;
        view.used = self.tick;
        let mut stats = GpuStats::default();
        // ------------------------------------------------ uploads
        for m in f.meshes.iter().chain(&f.glassy).chain(&f.outlined) {
            let k = Arc::as_ptr(&m.mesh) as usize;
            if !self.meshes.contains_key(&k) {
                // the last version of the same mesh, if nobody else still shows it
                let old = self.meshes.iter().find(|(_, g)| g.src.topology == m.mesh.topology && m.mesh.topology != 0 && g.used < self.tick).map(|(k, _)| *k);
                let old = old.and_then(|k| self.meshes.remove(&k));
                self.meshes.insert(k, GpuMesh::new(d, q, &m.mesh, old, &mut stats.uploaded));
            }
            self.meshes.get_mut(&k).unwrap().used = self.tick;
            for t in m.textures.iter().flat_map(|t| [&t.base, &t.rough_metal, &t.normal]).flatten() {
                let k = Arc::as_ptr(t) as usize;
                let g = self.textures.entry(k).or_insert_with(|| GpuTexture { view: upload(d, q, t).create_view(&Default::default()), _src: t.clone(), used: 0 });
                g.used = self.tick;
            }
        }
        for w in &f.wires {
            let k = Arc::as_ptr(&w.mesh) as usize;
            if !self.wires.contains_key(&k) {
                let old = self.wires.iter().find(|(_, g)| g.src.edges.ptr_eq(&w.mesh.edges) && g.used < self.tick).map(|(k, _)| *k);
                let old = old.and_then(|k| self.wires.remove(&k));
                self.wires.insert(k, GpuWire::new(d, q, &w.mesh, old, &mut stats.uploaded));
            }
            let g = self.wires.get_mut(&k).unwrap();
            g.used = self.tick;
            if w.picked_edges.is_some() || w.dots.is_some() || w.faces.is_some() {
                g.pick(d, q, w.active_vert);
            }
        }
        let mut uniform = f.view;
        uniform.size[3] = view.t.fine as f32;
        q.write_buffer(&view.uniform, 0, bytemuck::bytes_of(&uniform));
        stats.uploaded += view.instances.write(d, q, &f.instances);
        for k in 0..2 {
            stats.uploaded += view.lines[k].write(d, q, &f.layers[k].lines) + view.dots[k].write(d, q, &f.layers[k].dots) + view.fills[k].write(d, q, &f.layers[k].fills);
        }
        if let Some((img, serial)) = &f.picture {
            if view.picture.as_ref().is_none_or(|p| p.0 != *serial) {
                let old = view.picture.take().filter(|p| (p.1.width(), p.1.height()) == img.dimensions()).map(|p| p.1);
                let t = match old {
                    Some(t) => {
                        write_texture(q, &t, 0, img);
                        t
                    }
                    None => {
                        view.final_group = None;
                        upload_plain(d, q, img)
                    }
                };
                view.picture = Some((*serial, t.clone(), t.create_view(&Default::default())));
            }
        }
        let shadows = f.view.fx2[0] > 0.0;
        if shadows && view.shadow.is_none() {
            view.shadow = Some(texture(d, "shadow", [SHADOW_SIZE; 2], DEPTH, 1, wgpu::TextureUsages::empty()).create_view(&Default::default()));
        }

        // ------------------------------------------------ passes
        let (meshes, wires, textures, p) = (&self.meshes, &self.wires, &self.textures, &self.p);
        let draw_meshes = |pass: &mut wgpu::RenderPass, list: &[MeshDraw], pipes: Option<[&wgpu::RenderPipeline; 2]>, stats: &mut GpuStats| {
            let mut now: Option<(*const RenderMesh, bool)> = None;
            for m in list {
                let g = &meshes[&(Arc::as_ptr(&m.mesh) as usize)];
                if g.count == 0 || m.instances.is_empty() {
                    continue;
                }
                let maps = pipes.is_some() && m.textures.is_some();
                if let Some(pipes) = pipes.filter(|_| now.is_none_or(|n| n.1 != maps)) {
                    pass.set_pipeline(pipes[maps as usize]);
                }
                if let Some(t) = m.textures.as_ref().filter(|_| maps) {
                    let get = |i: &Option<Arc<image::RgbaImage>>| i.as_ref().and_then(|i| textures.get(&(Arc::as_ptr(i) as usize))).map_or(&self.white, |t| &t.view);
                    let g = group(d, &p.maps_layout, 0, &[tv(get(&t.base)), tv(get(&t.rough_metal)), tv(get(&t.normal)), wgpu::BindingResource::Sampler(&self.repeat)]);
                    pass.set_bind_group(1, &g, &[]);
                }
                if now.is_none_or(|n| n.0 != Arc::as_ptr(&m.mesh)) {
                    pass.set_vertex_buffer(0, g.pos.slice(..));
                    pass.set_vertex_buffer(1, g.nrm.slice(..));
                    pass.set_vertex_buffer(2, g.attr.slice(..));
                    pass.set_index_buffer(g.index.slice(..), wgpu::IndexFormat::Uint32);
                }
                now = Some((Arc::as_ptr(&m.mesh), maps));
                let (first, count) = match m.slot {
                    None => (0, g.count),
                    Some(s) => match g.slots.iter().find(|x| x.0 == s) {
                        Some(x) => (x.1, x.2),
                        None => continue,
                    },
                };
                pass.draw_indexed(first..first + count, 0, m.instances.clone());
                stats.draws += 1;
                stats.triangles += (count / 3) as u64 * m.instances.len() as u64;
            }
        };
        let clear = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
        let discard = wgpu::Operations { store: wgpu::StoreOp::Discard, ..clear };
        let color = |view, resolve_target, ops| Some(wgpu::RenderPassColorAttachment { view, resolve_target, ops, depth_slice: None });
        let depth = |view, load| Some(wgpu::RenderPassDepthStencilAttachment { view, depth_ops: Some(wgpu::Operations { load, store: wgpu::StoreOp::Store }), stencil_ops: None });
        let t = &view.t;
        if let Some(s) = view.shadow.as_ref().filter(|_| shadows) {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("shadow"), depth_stencil_attachment: depth(s, wgpu::LoadOp::Clear(1.0)), ..Default::default() });
            pass.set_bind_group(0, &view.view_group, &[]);
            pass.set_vertex_buffer(3, view.instances.buf.slice(..));
            pass.set_pipeline(&p.shadow);
            draw_meshes(&mut pass, &f.meshes, None, &mut stats);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("surfaces"),
                color_attachments: &[color(&t.color, Some(&t.color_flat), discard)],
                depth_stencil_attachment: depth(&t.depth, wgpu::LoadOp::Clear(0.0)),
                ..Default::default()
            });
            pass.set_bind_group(0, &view.view_group, &[]);
            pass.set_vertex_buffer(3, view.instances.buf.slice(..));
            draw_meshes(&mut pass, &f.meshes, Some([&p.mesh, &p.mesh_maps]), &mut stats);
            draw_meshes(&mut pass, &f.glassy, Some([&p.glass, &p.glass_maps]), &mut stats);
        }
        // object lines, contact shading, cavity, shadows and the outline of the selection need more than colours
        let v = &f.view;
        if v.mode[1] > 0 || v.fx[0] > 0.0 || v.fx[1] > 0.0 || v.fx[2] > 0.0 || v.fx2[0] > 0.0 || v.fx2[3] > 0.0 {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("data"), color_attachments: &[color(&t.geo, None, clear), color(&t.dist, None, clear)], depth_stencil_attachment: depth(&t.data_depth, wgpu::LoadOp::Clear(0.0)), ..Default::default() });
            pass.set_bind_group(0, &view.view_group, &[]);
            pass.set_vertex_buffer(3, view.instances.buf.slice(..));
            draw_meshes(&mut pass, &f.meshes, Some([&p.data, &p.data_maps]), &mut stats);
            if v.fx2[1] < 1.0 {
                draw_meshes(&mut pass, &f.glassy, Some([&p.data, &p.data_maps]), &mut stats);
            }
        }
        if f.view.fx2[3] > 0.0 {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("selection"), color_attachments: &[color(&t.mask, None, clear)], depth_stencil_attachment: depth(&t.mask_depth, wgpu::LoadOp::Clear(0.0)), ..Default::default() });
            pass.set_bind_group(0, &view.view_group, &[]);
            pass.set_vertex_buffer(3, view.instances.buf.slice(..));
            pass.set_pipeline(&p.mask);
            draw_meshes(&mut pass, &f.outlined, None, &mut stats);
        }
        if f.view.fx[2] > 0.0 {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("contact shading"), color_attachments: &[color(&t.ao, None, clear)], ..Default::default() });
            pass.set_bind_group(0, &view.view_group, &[]);
            pass.set_bind_group(1, &view.ao_group, &[]);
            pass.set_pipeline(&p.ao);
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("grid"), color_attachments: &[color(&t.over, Some(&t.grid_flat), discard)], depth_stencil_attachment: depth(&t.depth, wgpu::LoadOp::Load), ..Default::default() });
            if f.view.mode[2] > 0 {
                pass.set_bind_group(0, &view.view_group, &[]);
                pass.set_pipeline(&p.grid);
                pass.draw(0..3, 0..1);
            }
        }
        for k in 0..2 {
            let l = &f.layers[k];
            let (flat, ds) = if k == 0 { (&t.over_flat, depth(&t.depth, wgpu::LoadOp::Load)) } else { (&t.front_flat, depth(&t.front_depth, wgpu::LoadOp::Clear(0.0))) };
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("overlay"), color_attachments: &[color(&t.over, Some(flat), discard)], depth_stencil_attachment: ds, ..Default::default() });
            pass.set_bind_group(0, &view.view_group, &[]);
            if k == 0 {
                for w in &f.wires {
                    let g = &wires[&(Arc::as_ptr(&w.mesh) as usize)];
                    let x = w.through as usize;
                    let at = |i: u32| view.instances.buf.slice(i as u64 * size_of::<Inst>() as u64..);
                    pass.set_vertex_buffer(0, g.pos.slice(..));
                    pass.set_vertex_buffer(1, g.state.slice(..));
                    if let (Some(i), Some((b, n))) = (w.faces, g.picked.as_ref().and_then(|p| p.tris.as_ref())) {
                        pass.set_pipeline(&p.edit_fill[x]);
                        pass.set_vertex_buffer(2, at(i));
                        pass.set_index_buffer(b.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..*n, 0, 0..1);
                    }
                    if let Some(i) = w.edges.filter(|_| g.edge_count > 0) {
                        pass.set_pipeline(&p.edit_line[x]);
                        pass.set_vertex_buffer(2, at(i));
                        pass.set_index_buffer(g.edges.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..g.edge_count, 0, 0..w.count);
                        stats.draws += 1;
                    }
                    if let (Some(i), Some((b, n))) = (w.picked_edges, g.picked.as_ref().and_then(|p| p.edges.as_ref())) {
                        pass.set_pipeline(&p.edit_line[x]);
                        pass.set_vertex_buffer(2, at(i));
                        pass.set_index_buffer(b.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..*n, 0, 0..1);
                    }
                    if let Some(i) = w.dots.filter(|_| !w.mesh.positions.is_empty()) {
                        pass.set_pipeline(&p.edit_dot[x]);
                        pass.set_vertex_buffer(2, at(i));
                        pass.draw(0..4, 0..w.mesh.positions.len() as u32);
                    }
                }
            }
            if !l.fills.is_empty() {
                pass.set_pipeline(if k == 0 { &p.fill } else { &p.fill_solid });
                pass.set_vertex_buffer(0, view.fills[k].buf.slice(..));
                pass.draw(0..l.fills.len() as u32, 0..1);
            }
            if !l.lines.is_empty() {
                pass.set_pipeline(&p.line);
                pass.set_vertex_buffer(0, view.lines[k].buf.slice(..));
                pass.draw(0..4, 0..l.lines.len() as u32);
            }
            if !l.dots.is_empty() {
                pass.set_pipeline(&p.dot);
                pass.set_vertex_buffer(0, view.dots[k].buf.slice(..));
                pass.draw(0..4, 0..l.dots.len() as u32);
            }
        }
        {
            let shadow = view.shadow.as_ref().filter(|_| shadows).unwrap_or(&view.no_shadow);
            let key = (view.picture.as_ref().map_or(0, |p| p.1.width() as usize), shadows);
            if view.final_group.as_ref().is_none_or(|g| (g.0, g.1) != key) {
                let pic = view.picture.as_ref().map_or(&self.white, |p| &p.2);
                let g = group(d, &p.final_layout, 0, &[tv(&t.color_flat), tv(&t.geo), tv(&t.dist), tv(&t.mask), tv(&t.ao), tv(&t.over_flat), tv(&t.front_flat), tv(pic), tv(shadow), wgpu::BindingResource::Sampler(&self.smooth), wgpu::BindingResource::Sampler(&self.compare), tv(&t.grid_flat)]);
                view.final_group = Some((key.0, key.1, g));
            }
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor { label: Some("final"), color_attachments: &[color(&t.out_view, None, clear)], ..Default::default() });
            pass.set_bind_group(0, &view.view_group, &[]);
            pass.set_bind_group(1, &view.final_group.as_ref().unwrap().2, &[]);
            pass.set_pipeline(&p.finish);
            pass.draw(0..3, 0..1);
        }
        self.stats = stats;
        // forget what nobody shows any more
        if self.tick % 32 == 0 {
            let t = self.tick;
            self.views.retain(|_, v| v.used + 300 > t);
            self.meshes.retain(|_, m| m.used + 64 > t || Arc::strong_count(&m.src) > 1);
            self.wires.retain(|_, m| m.used + 64 > t || Arc::strong_count(&m.src) > 1);
            self.textures.retain(|_, m| m.used + 64 > t || Arc::strong_count(&m._src) > 1);
        }
    }

    pub fn show(&self, id: u64, pass: &mut wgpu::RenderPass<'static>) {
        if let Some(v) = self.views.get(&id) {
            pass.set_pipeline(&self.p.show);
            pass.set_bind_group(0, &v.view_group, &[]);
            pass.set_bind_group(1, &v.show_group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn write_texture(q: &wgpu::Queue, t: &wgpu::Texture, level: u32, img: &image::RgbaImage) {
    q.write_texture(
        wgpu::TexelCopyTextureInfo { texture: t, mip_level: level, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        img,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(img.width() * 4), rows_per_image: None },
        wgpu::Extent3d { width: img.width(), height: img.height(), depth_or_array_layers: 1 },
    );
}
fn upload_plain(d: &wgpu::Device, q: &wgpu::Queue, img: &image::RgbaImage) -> wgpu::Texture {
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("picture"),
        size: wgpu::Extent3d { width: img.width().max(1), height: img.height().max(1), depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    write_texture(q, &t, 0, img);
    t
}
/// With smaller versions for distant surfaces.
fn upload(d: &wgpu::Device, q: &wgpu::Queue, img: &image::RgbaImage) -> wgpu::Texture {
    let levels = 32 - img.width().max(img.height()).max(1).leading_zeros();
    let t = d.create_texture(&wgpu::TextureDescriptor {
        label: Some("map"),
        size: wgpu::Extent3d { width: img.width(), height: img.height(), depth_or_array_layers: 1 },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    write_texture(q, &t, 0, img);
    let mut last = None;
    for l in 1..levels {
        let src: &image::RgbaImage = last.as_ref().unwrap_or(img);
        let (w, h) = ((src.width() / 2).max(1), (src.height() / 2).max(1));
        let (sw, sh) = src.dimensions();
        let mut small = image::RgbaImage::new(w, h);
        small.par_chunks_exact_mut(w as usize * 4).enumerate().for_each(|(y, row)| {
            for x in 0..w as usize {
                for c in 0..4 {
                    let at = |dx: u32, dy: u32| src.as_raw()[(((y as u32 * 2 + dy).min(sh - 1) * sw + (x as u32 * 2 + dx).min(sw - 1)) * 4) as usize + c] as u32;
                    row[x * 4 + c] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                }
            }
        });
        write_texture(q, &t, l, &small);
        last = Some(small);
    }
    t
}

/// What egui calls to draw a view.
pub struct Paint(pub Arc<Frame3d>);
impl egui_wgpu::CallbackTrait for Paint {
    fn prepare(&self, d: &wgpu::Device, q: &wgpu::Queue, _s: &egui_wgpu::ScreenDescriptor, enc: &mut wgpu::CommandEncoder, r: &mut egui_wgpu::CallbackResources) -> Vec<wgpu::CommandBuffer> {
        if let Some(g) = r.get_mut::<Gpu>() {
            g.draw(d, q, enc, &self.0);
        }
        vec![]
    }
    fn paint(&self, _i: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, r: &egui_wgpu::CallbackResources) {
        if let Some(g) = r.get::<Gpu>() {
            g.show(self.0.id, pass);
        }
    }
}
/// Call once when the window exists.
pub fn install(rs: &egui_wgpu::RenderState) {
    let g = Gpu::new(&rs.device, &rs.queue, rs.target_format);
    rs.renderer.write().callback_resources.insert(g);
}
