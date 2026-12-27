//! Very many flat lines, points and triangles, drawn by the graphics card straight from world
//! coordinates: UV layouts with hundreds of thousands of edges. Panning and zooming only change a
//! uniform; the data is sent again when its version changes.

use crate::canvas::Canvas;
use bytemuck::{Pod, Zeroable};
use egui::{Color32, Rect, Ui};
use egui_wgpu::{CallbackResources, CallbackTrait, wgpu};
use std::{collections::HashMap, sync::{Arc, Mutex}};

/// A line from `a` to `b`, `width` points wide on the screen. With `a == b` it is a square dot.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Line {
    pub a: [f32; 2],
    pub b: [f32; 2],
    pub color: [u8; 4],
    pub width: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Corner {
    pub at: [f32; 2],
    pub color: [u8; 4],
}
/// Drawn in this order.
#[derive(Default)]
pub struct Shapes {
    pub triangles: Vec<Corner>,
    pub lines: Vec<Line>,
}
pub fn line(a: [f32; 2], b: [f32; 2], color: Color32, width: f32) -> Line {
    Line { a, b, color: color.to_array(), width }
}
pub fn corner(at: [f32; 2], color: Color32) -> Corner {
    Corner { at, color: color.to_array() }
}

const SHADER: &str = "
struct View { offset: vec2f, scale: vec2f, size: vec2f, pixel: f32, linear: f32 };
@group(0) @binding(0) var<uniform> v: View;
struct Out { @builtin(position) at: vec4f, @location(0) color: vec4f, @location(1) edge: vec3f };
fn place(p: vec2f) -> vec2f { return p * v.scale + v.offset; }
fn clip(p: vec2f) -> vec4f { return vec4f(p.x / v.size.x * 2.0 - 1.0, 1.0 - p.y / v.size.y * 2.0, 0.0, 1.0); }
@vertex fn line(@builtin(vertex_index) i: u32, @location(0) a: vec2f, @location(1) b: vec2f, @location(2) color: vec4f, @location(3) width: f32) -> Out {
    var p = place(a);
    var q = place(b);
    var d = q - p;
    let l = length(d);
    d = select(vec2f(1.0, 0.0), d / max(l, 1e-6), l > 1e-4);
    let n = vec2f(-d.y, d.x);
    // one pixel more on each side for the soft edge
    let h = width * 0.5 + v.pixel;
    let e = select(0.0, h, l <= 1e-4);
    let side = select(-1.0, 1.0, (i & 1u) == 1u);
    let end = i / 2u % 2u == 1u;
    var at = select(p - d * e, q + d * e, end) + n * side * h;
    var o: Out;
    o.at = clip(at);
    o.color = color;
    o.edge = vec3f(side * h, select(0.0, select(-h, h, end), l <= 1e-4), width * 0.5);
    return o;
}
@vertex fn flat_(@location(0) p: vec2f, @location(1) color: vec4f) -> Out {
    var o: Out;
    o.at = clip(place(p));
    o.color = color;
    o.edge = vec3f(0.0, 0.0, 1e6);
    return o;
}
@fragment fn paint(i: Out) -> @location(0) vec4f {
    let far = max(abs(i.edge.x), abs(i.edge.y));
    let a = clamp((i.edge.z - far) / v.pixel + 0.5, 0.0, 1.0);
    // colours are premultiplied sRGB, blended like all of the window
    var c = i.color * a;
    if (v.linear > 0.5) { c = vec4f(pow(c.rgb, vec3f(2.2)), c.a); }
    return c;
}
";

struct Gpu {
    lines: wgpu::RenderPipeline,
    triangles: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    linear: bool,
    sets: HashMap<egui::Id, Set>,
}
struct Set {
    version: u64,
    view: wgpu::Buffer,
    bind: wgpu::BindGroup,
    lines: (wgpu::Buffer, u32),
    triangles: (wgpu::Buffer, u32),
}
/// Make the pipelines for the window's surface. Once, when the window opens.
pub fn prepare(cc: &eframe::CreationContext<'_>) {
    let Some(r) = &cc.wgpu_render_state else { return };
    let d = &r.device;
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("flat"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("flat"),
        entries: &[wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::VERTEX_FRAGMENT, ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None }, count: None }],
    });
    let pl = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("flat"), bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
    let pipe = |entry: &str, buffer: wgpu::VertexBufferLayout, topology| {
        d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("flat"),
            layout: Some(&pl),
            vertex: wgpu::VertexState { module: &module, entry_point: Some(entry), compilation_options: Default::default(), buffers: &[Some(buffer)] },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("paint"), compilation_options: Default::default(), targets: &[Some(wgpu::ColorTargetState { format: r.target_format, blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })] }),
            primitive: wgpu::PrimitiveState { topology, ..Default::default() },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let lines = pipe("line", wgpu::VertexBufferLayout { array_stride: size_of::<Line>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Unorm8x4, 3 => Float32] }, wgpu::PrimitiveTopology::TriangleStrip);
    let triangles = pipe("flat_", wgpu::VertexBufferLayout { array_stride: size_of::<Corner>() as u64, step_mode: wgpu::VertexStepMode::Vertex, attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Unorm8x4] }, wgpu::PrimitiveTopology::TriangleList);
    r.renderer.write().callback_resources.insert(Gpu { lines, triangles, layout, linear: r.target_format.is_srgb(), sets: HashMap::new() });
}

struct Paint {
    id: egui::Id,
    version: u64,
    /// taken by the first frame that needs it
    new: Arc<Mutex<Option<Shapes>>>,
    offset: [f32; 2],
    scale: [f32; 2],
    rect: Rect,
}
/// Draw a set of shapes inside of the canvas. `make` is only called when `version` is new for `id`.
pub fn paint(ui: &Ui, c: &Canvas, id: egui::Id, version: u64, make: impl FnOnce() -> Shapes) {
    // the data waits here until a frame is really drawn: egui may throw a pass away
    type Waiting = (u64, Arc<Mutex<Option<Shapes>>>);
    let old: Option<Waiting> = ui.data(|d| d.get_temp(id.with("flat")));
    let new = match old.filter(|w| w.0 == version) {
        Some(w) => w.1,
        None => {
            let n = Arc::new(Mutex::new(Some(make())));
            ui.data_mut(|d| d.insert_temp::<Waiting>(id.with("flat"), (version, n.clone())));
            n
        }
    };
    let zero = c.at(0.0, 0.0) - c.rect.min.to_vec2();
    let one = c.at(1.0, 1.0) - c.rect.min.to_vec2();
    let clip = c.rect.intersect(ui.clip_rect());
    ui.painter().with_clip_rect(clip).add(egui_wgpu::Callback::new_paint_callback(c.rect, Paint { id, version, new, offset: [zero.x, zero.y], scale: [one.x - zero.x, one.y - zero.y], rect: c.rect }));
}
impl CallbackTrait for Paint {
    fn prepare(&self, d: &wgpu::Device, q: &wgpu::Queue, screen: &egui_wgpu::ScreenDescriptor, _e: &mut wgpu::CommandEncoder, res: &mut CallbackResources) -> Vec<wgpu::CommandBuffer> {
        use wgpu::util::DeviceExt;
        let Some(g) = res.get_mut::<Gpu>() else { return vec![] };
        let view = [self.offset[0], self.offset[1], self.scale[0], self.scale[1], self.rect.width(), self.rect.height(), 1.0 / screen.pixels_per_point, g.linear as u8 as f32];
        if let Some(s) = self.new.lock().unwrap().take() {
            let buf = |bytes: &[u8]| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("flat"), contents: if bytes.is_empty() { &[0; 24] } else { bytes }, usage: wgpu::BufferUsages::VERTEX });
            let uniform = d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("flat view"), contents: bytemuck::cast_slice(&view), usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST });
            let bind = d.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("flat"), layout: &g.layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
            // an area that was closed leaves its set behind: keep only a few
            if g.sets.len() > 16 && !g.sets.contains_key(&self.id) {
                g.sets.clear();
            }
            g.sets.insert(self.id, Set { version: self.version, view: uniform, bind, lines: (buf(bytemuck::cast_slice(&s.lines)), s.lines.len() as u32), triangles: (buf(bytemuck::cast_slice(&s.triangles)), s.triangles.len() as u32) });
        }
        if let Some(s) = g.sets.get(&self.id) {
            q.write_buffer(&s.view, 0, bytemuck::cast_slice(&view));
        }
        vec![]
    }
    fn paint(&self, _info: egui::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, res: &CallbackResources) {
        let Some(g) = res.get::<Gpu>() else { return };
        let Some(s) = g.sets.get(&self.id).filter(|s| s.version == self.version) else { return };
        pass.set_bind_group(0, &s.bind, &[]);
        if s.triangles.1 > 0 {
            pass.set_pipeline(&g.triangles);
            pass.set_vertex_buffer(0, s.triangles.0.slice(..));
            pass.draw(0..s.triangles.1, 0..1);
        }
        if s.lines.1 > 0 {
            pass.set_pipeline(&g.lines);
            pass.set_vertex_buffer(0, s.lines.0.slice(..));
            pass.draw(0..4, 0..s.lines.1);
        }
    }
}
