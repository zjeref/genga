//! CPU device: all cores, one ray at a time through eight-wide trees.

use super::*;
use bvh::*;
use genga_kernel::{accel::*, integrator};
#[cfg(test)]
use genga_kernel::trace::Hit;
use rayon::prelude::*;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Cpu {
    // u128 keeps everything 16-byte aligned
    buffers: HashMap<Key, Vec<u128>>,
    queue: Queue,
    meshes: HashMap<u64, MeshTree<Wide>>,
    top: (Vec<WideNode>, Vec<AccelInstance>),
    /// do without AVX2
    #[cfg(test)]
    pub plain: bool,
}

#[cfg(test)]
impl Cpu {
    pub fn without_avx2() -> Cpu {
        Cpu { plain: true, ..Default::default() }
    }
}
impl Backend for Cpu {
    fn kind(&self) -> Device {
        Device::Cpu
    }
    fn name(&self) -> String {
        format!("CPU ({} threads)", rayon::current_num_threads())
    }
    fn upload(&mut self, key: Key, bytes: &[u8]) -> Result<u64> {
        let a = self.output(key, bytes.len())?;
        let b = self.buffers.get_mut(&key).unwrap();
        bytemuck::cast_slice_mut::<u128, u8>(b)[..bytes.len()].copy_from_slice(bytes);
        Ok(a)
    }
    fn output(&mut self, key: Key, bytes: usize) -> Result<u64> {
        let b = self.buffers.entry(key).or_default();
        b.clear();
        b.resize(bytes.div_ceil(16).max(1), 0);
        Ok(b.as_ptr() as u64)
    }
    fn download(&mut self, key: Key, out: &mut [u8]) -> Result<()> {
        let b = self.buffers.get(&key).ok_or_else(|| Error::other("no such buffer"))?;
        out.copy_from_slice(&bytemuck::cast_slice::<u128, u8>(b)[..out.len()]);
        Ok(())
    }
    fn free(&mut self, key: Key) {
        self.buffers.remove(&key);
    }
    fn mesh(&mut self, id: u64, positions: &[Vec3], indices: &[[u32; 3]], refit: bool) -> Result<()> {
        let indices = usable_triangles(positions, indices)?;
        if !self.queue.add(id, positions, &indices, refit) {
            let old = self.meshes.remove(&id).filter(|_| refit);
            self.meshes.insert(id, MeshTree::update(old, positions, &indices));
        }
        Ok(())
    }
    fn free_mesh(&mut self, id: u64) {
        self.queue.remove(id);
        self.meshes.remove(&id);
    }
    fn scene(&mut self, list: &[Instance]) -> Result<Accel> {
        let jobs: Vec<_> = self.queue.take().into_iter().map(|(id, w)| (id, self.meshes.remove(&id).filter(|_| w.refit), w)).collect();
        self.meshes.par_extend(jobs.into_par_iter().map(|(id, old, w)| (id, MeshTree::update(old, &w.positions, &w.indices))));
        self.top = top_tree::<Wide>(list, |id| self.meshes.get(&id).map(|m| Placed { nodes: m.nodes.as_ptr() as u64, tris: m.tris.as_ptr() as u64, bounds: m.bounds }));
        let (nodes, instances) = &self.top;
        Ok(Accel { nodes: nodes.as_ptr() as u64, instances: instances.as_ptr(), instance_count: instances.len() as u32, ..Accel::EMPTY })
    }
    fn launch(&mut self, p: &Params, width: u32, height: u32) -> Result<()> {
        match integrator::kernel_of(p) {
            integrator::PATH => run::<{ integrator::PATH }>(p, width, height),
            integrator::SKIN => run::<{ integrator::SKIN }>(p, width, height),
            integrator::NEARBY => run::<{ integrator::NEARBY }>(p, width, height),
            integrator::FOG => run::<{ integrator::FOG }>(p, width, height),
            integrator::FULL => run::<{ integrator::FULL }>(p, width, height),
            integrator::TOON => run::<{ integrator::TOON }>(p, width, height),
            integrator::SOLID => run::<{ integrator::SOLID }>(p, width, height),
            integrator::FILM => run::<{ integrator::FILM }>(p, width, height),
            k => unreachable!("the processor has no kernel {k}"),
        }
        Ok(())
    }
    #[cfg(test)]
    fn rays(&mut self, accel: &Accel, rays: &[Ray], any: bool) -> Result<(Vec<Hit>, f32)> {
        let t = Shared(WideTracer(*accel));
        let start = std::time::Instant::now();
        let hits = rays.par_iter().with_min_len(256).map(|r| { let t = &t; unsafe { t.0.trace(r.o, r.d, r.tmin, r.tmax, r.mask, any, self.plain) } }).collect();
        Ok((hits, start.elapsed().as_secs_f32() * 1e3))
    }
}
fn run<const KERNEL: usize>(p: &Params, width: u32, height: u32) {
    let t = Shared(WideTracer(p.accel));
    const TILE: u32 = 16;
    let (nx, ny) = (width.div_ceil(TILE), height.div_ceil(TILE));
    (0..nx * ny).into_par_iter().for_each(|k| {
        let t = &t;
        let (x0, y0) = (k % nx * TILE, k / nx * TILE);
        for y in y0..(y0 + TILE).min(height) {
            for x in x0..(x0 + TILE).min(width) {
                unsafe { integrator::pixel_of::<_, KERNEL>(p, &t.0, x, y) };
            }
        }
    });
}

struct Shared(WideTracer);
unsafe impl Sync for Shared {}
