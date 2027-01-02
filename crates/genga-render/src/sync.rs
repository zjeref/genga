//! Keeps the device's copy of the scene up to date, uploading only what changed.
//!
//! A mesh is known by the address of its `Arc` (we hold a clone, so the address stays taken). A new
//! `Arc` with the topology of one that is gone is the same thing after moving: its arrays are
//! replaced and its ray-tracing structure is refitted.

use crate::{device::*, holes::{Finder, Holes}, lights, shaders::*, tables::tables};
use bytemuck::cast_slice;
use crate::round::Rounder;
use genga_core::{Aabb, Affine3A, AnimeStyle, Engine, Error, EvalInstance, EvalLight, EvalScene, IndexMap, RenderMesh, Result, Vec3, Visibility, vec3};
use genga_kernel::{integrator::LOOK_AT_ALL, volume::CELL, path::{SORT_BITS, SORT_FIRST}, bsdf::is_covered, light::*, math as km, shade::{CLOSURE_EMISSION, CLOSURE_NONE, Closure}, svm::Programs, types::*};
use rayon::prelude::*;
use std::{collections::HashMap, sync::Arc};

// buffer names; meshes take MESH_KEYS from FIRST_MESH on
const TABLES: Key = 1;
const MESHES: Key = 2;
const INSTANCES: Key = 3;
const PREVIOUS: Key = 4;
const SLOTS: Key = 5;
const MATERIALS: Key = 6;
const CLOSURES: Key = 7;
const LIGHTS: Key = 8;
const LIGHT_NODES: Key = 9;
const TRAILS: Key = 10;
const OF_TRIANGLE: Key = 11;
const OF_INSTANCE: Key = 12;
const SKY: Key = 13;
const SKY_CDF: Key = 14;
const LIGHT_SUMS: Key = 15;
const LIGHT_GUIDE: Key = 16;
const CELLS: Key = 17;
const DRAWN_LIGHTS: Key = 18;
/// glowing things that light a drawing
const MOST_THINGS: usize = 64;
/// the grids of uneven media, one key each
const GRIDS: Key = 300;
const MOST_GRIDS: usize = 64;
/// cells along the longest side of an uneven medium, and in all grids together
const ALONG: f32 = 48.0;
const MOST_CELLS: f32 = 1_000_000.0;
/// the shaders' own keys start here
const SHADERS: Key = 1 << 40;
const FIRST_MESH: Key = 1000;
const MESH_KEYS: Key = 8;
/// ray-tracing shapes that stand for lamps
const SQUARE: u64 = u64::MAX - 1;
const BALL: u64 = u64::MAX - 2;

/// Something on the device: its address, and what it was made from.
struct MeshSlot {
    /// the shapes in the two position buffers: this frame's and the one before
    held: [Option<Arc<RenderMesh>>; 2],
    now: usize,
    islands: Option<u32>,
    address: [u64; MESH_KEYS as usize],
    seen: u64,
}

/// See [`Cells`].
struct Grid {
    cells: Cells,
    /// what the numbers depend on, now and when they were measured
    want: u64,
    have: u64,
}
// the list is an address on the device, like those in `Params`
unsafe impl Send for Grid {}
unsafe impl Sync for Grid {}

/// Device copy of a scene.
#[derive(Default)]
pub(crate) struct Synced {
    shaders: ShaderSet,
    pub warnings: Vec<String>,
    slots: Vec<Option<MeshSlot>>,
    by_address: HashMap<usize, u32>,
    turn: u64,
    tables: u64,
    lamp_shapes: bool,
    // last uploads: skipped when equal
    small: HashMap<Key, (Vec<u8>, u64)>,
    placed: Vec<(u64, Affine3A, u8)>,
    accel: Option<genga_kernel::accel::Accel>,
    /// what the light tables were made from
    lit_by: LitBy,
    lights: Option<Lights>,
    lamp_places: Vec<(bool, Affine3A)>,
    world: Option<(u64, World)>,
    pub frame: f32,
    pub line_color: [f32; 4],
    pub line_from_surface: f32,
    /// grows with every upload: same number, same scene
    pub changes: u64,
    /// the TOON engine needs a path-traced layer
    pub traced: bool,
    round: Rounder,
    /// grids over uneven media
    cells: Vec<Grid>,
    /// grows whenever a program or an image changes
    programs: u64,
    finder: Finder,
    /// what the device was told about holes, by mesh slot
    holes: HashMap<u32, Arc<Holes>>,
}
#[derive(Default, PartialEq)]
struct LitBy {
    lamps: Vec<EvalLight>,
    sun: Option<SunDisc>,
    /// glowing instances: index, mesh, place, light of each slot
    glowing: Vec<(usize, usize, Affine3A, Vec<Glow>)>,
    first: usize,
}
#[derive(Clone, Copy, PartialEq, Debug)]
struct Glow {
    radiance: Vec3,
    textured: bool,
}

impl Synced {
    /// Upload unless the same bytes are there already.
    fn put<T: Copy>(&mut self, d: &mut dyn Backend, key: Key, data: &[T]) -> Result<u64> {
        // plain `repr(C)` structs without interesting padding
        let bytes = unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), size_of_val(data)) };
        if let Some((old, at)) = self.small.get(&key) {
            if old.as_slice() == bytes {
                return Ok(*at);
            }
        }
        self.changes += 1;
        let at = if bytes.is_empty() { d.upload(key, &[0; 16])? } else { d.upload(key, bytes)? };
        self.small.insert(key, (bytes.to_vec(), at));
        Ok(at)
    }

    pub fn update(&mut self, d: &mut dyn Backend, scene: &EvalScene) -> Result<Params> {
        self.turn += 1;
        let round = if scene.scene.render.engine == Engine::Toon { self.round.apply(scene) } else { None };
        let scene = round.as_ref().unwrap_or(scene);
        self.frame = scene.frame;
        self.line_color = scene.scene.line.color;
        self.line_from_surface = scene.scene.line.color_from_surface;
        if self.tables == 0 {
            self.tables = d.upload(TABLES, cast_slice(tables()))?;
        }

        // ---- shaders
        self.warnings = self.shaders.update(scene);
        let (changes, version) = (&mut self.changes, &mut self.programs);
        let programs = self.shaders.upload(&mut |k, bytes| {
            *changes += 1;
            *version += 1;
            match bytes {
                Some(b) => d.upload(SHADERS + k, b),
                None => {
                    d.free(SHADERS + k);
                    Ok(0)
                }
            }
        })?;
        let infos = std::mem::take(&mut self.shaders.materials);
        let r = self.rest(d, scene, &infos, programs);
        self.shaders.materials = infos;
        r
    }

    fn rest(&mut self, d: &mut dyn Backend, scene: &EvalScene, infos: &[MaterialInfo], programs: Programs) -> Result<Params> {
        // materials that move by themselves
        self.changes += infos.iter().any(|m| m.moves) as u64;
        // ---- materials
        let default = infos.len().saturating_sub(1);
        let style = |i: usize| scene.materials.get_index(i).map_or(0, |(_, m)| match m.anime_style {
            AnimeStyle::Painted => 0,
            AnimeStyle::Cel => MAT_CEL,
            AnimeStyle::Traced => MAT_TRACED,
        });
        let over = |i: usize| scene.materials.get_index(i).is_some_and(|(_, m)| m.show_through);
        let solid = |i: usize| scene.materials.get_index(i).map_or([0.8, 0.8, 0.8, 1.0], |(_, m)| m.preview_color());
        let index = |i: usize| scene.materials.get_index(i).map_or(0.0, |(_, m)| m.pass_index as f32);
        let table: Vec<MaterialData> = infos
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let flag = |b: bool, f: u32| if b { f } else { 0 };
                // nothing connected to Surface compiles to a surface without any light; with a medium inside it is not there at all
                let empty = m.volume.is_some() && m.constant.is_some_and(|c| c.kind == CLOSURE_NONE || (c.kind == CLOSURE_EMISSION && c.emission.max_component() <= 0.0));
                let s = solid(i);
                MaterialData {
                    start: m.start,
                    volume: m.volume.unwrap_or(!0),
                    shadow: m.shadow.unwrap_or(0),
                    // a brushed one needs its tangent: the shader brings it
                    flags: flag(m.constant.is_some_and(|c| c.anisotropic == 0.0), MAT_CONSTANT) | flag(m.shadow.is_some(), MAT_CLEAR) | flag(m.is_toon, MAT_TOON) | flag(m.backface_culling, MAT_CULL) | flag(m.emission > 0.0, MAT_EMITS) | flag(empty, MAT_VOLUME_ONLY) | flag(m.volume.is_some() && m.medium.is_none(), MAT_THICK_STEPS) | style(i) | flag(over(i), MAT_OVER) | flag(m.far_constant.is_some_and(|c| c.anisotropic == 0.0), MAT_FAR_CONSTANT),
                    solid: km::v4(s[0], s[1], s[2], s[3]),
                    index: index(i),
                    medium: m.medium.unwrap_or_default(),
                    far: m.far,
                    asks: m.asks.unwrap_or(!0),
                    pad: [0; 3],
                }
            })
            .collect();
        let closures: Vec<Closure> = infos.iter().map(|m| m.constant.or(m.far_constant).unwrap_or(Closure::DEFAULT)).collect();
        let materials = self.put(d, MATERIALS, &table)?;
        let closures = self.put(d, CLOSURES, &closures)?;
        let clear: Vec<bool> = infos.iter().map(|m| m.may_be_transparent || m.volume.is_some() || (m.emission > 0.0 && m.constant.is_none_or(|c| is_covered(&c)))).collect();
        let glow: Vec<Glow> = infos
            .iter()
            .map(|m| match m.constant {
                Some(c) if m.emission > 0.0 => {
                    let e = c.emission * c.alpha;
                    let radiance = vec3(e.x, e.y, e.z).max(Vec3::ZERO);
                    // coat and sheen dim it differently in every direction: the shadow ray has to look
                    if is_covered(&c) { Glow { radiance: Vec3::splat(radiance.element_sum() / 3.0), textured: true } } else { Glow { radiance, textured: false } }
                }
                _ => Glow { radiance: Vec3::splat(m.emission.max(0.0)), textured: true },
            })
            .collect();

        // ---- meshes
        let holes = self.find_holes(d, scene, infos);
        let mesh_of = self.meshes(d, scene, &holes)?;

        // ---- instances
        let mut names: HashMap<usize, (u32, u32, bool, bool)> = HashMap::new();
        let mut slot_table: Vec<u32> = vec![];
        let mut data = Vec::with_capacity(scene.instances.len());
        let mut previous = Vec::with_capacity(scene.instances.len());
        let mut place = Vec::with_capacity(scene.instances.len() + scene.lights.len());
        let mut glowing = vec![];
        let sort = sort_keys(infos);
        let (mut any_clear, mut any_catcher, mut any_volume, mut any_skin, mut any_rare, mut any_nearby, mut any_over) = (false, false, false, false, false, false, false);
        self.traced = false;
        for (k, i) in scene.instances.iter().enumerate() {
            let slot = mesh_of[k];
            let m = self.slots[slot as usize].as_ref().unwrap();
            // instances of one object share their list of materials
            let (first, count, is_clear, glows) = *names.entry(Arc::as_ptr(&i.materials) as *const u8 as usize).or_insert_with(|| {
                let first = slot_table.len() as u32;
                slot_table.extend(i.materials.iter().map(|n| n.as_deref().and_then(|n| scene.materials.get_index_of(n)).unwrap_or(default) as u32));
                if i.materials.is_empty() {
                    slot_table.push(default as u32);
                }
                let mine = &slot_table[first as usize..];
                (first, mine.len() as u32, mine.iter().any(|m| clear[*m as usize]), mine.iter().any(|m| glow[*m as usize].radiance.max_element() > 0.0))
            });
            let mine = &slot_table[first as usize..(first + count) as usize];
            any_volume |= mine.iter().any(|m| infos[*m as usize].volume.is_some());
            any_skin |= mine.iter().any(|m| infos[*m as usize].has_subsurface);
            any_rare |= mine.iter().any(|m| infos[*m as usize].is_toon || infos[*m as usize].asks_late);
            any_nearby |= mine.iter().any(|m| infos[*m as usize].traces_rays);
            let mut mask = i.visibility.0 & 15;
            if i.visibility.has(Visibility::SHADOW) {
                mask |= if is_clear { SEE_SHADOW_CLEAR } else { SEE_SHADOW } as u8;
                any_clear |= is_clear;
            }
            if mask as u32 & SEE_CAMERA != 0 {
                self.traced |= mine.iter().any(|m| table[*m as usize].flags & (MAT_TRACED | MAT_TOON) == MAT_TRACED);
                if mine.iter().any(|m| over(*m as usize)) {
                    mask |= SEE_OVER as u8;
                    any_over = true;
                }
            }
            // a collapsed or broken transform can neither be hit nor inverted
            let usable = usable_transform(&i.transform).filter(|_| i.mesh.tri_count() > 0);
            let fine = usable.is_some();
            let transform = usable.unwrap_or(Affine3A::IDENTITY);
            if !fine {
                mask = 0;
            }
            if glows && fine && mask != 0 {
                glowing.push((k, Arc::as_ptr(&i.mesh) as usize, transform, mine.iter().map(|m| glow[*m as usize]).collect::<Vec<_>>()));
            }
            let prev = i.prev_mesh.as_ref().filter(|p| !Arc::ptr_eq(p, &i.mesh)).and_then(|p| (0..2).find(|h| m.held[*h].as_ref().is_some_and(|x| Arc::ptr_eq(x, p))));
            let catcher = i.visibility.has(Visibility::SHADOW_CATCHER);
            any_catcher |= catcher;
            let c = i.color;
            data.push(InstanceData {
                object_to_world: m34(&transform),
                world_to_object: m34(&transform.inverse()),
                color: km::v4(c[0], c[1], c[2], c[3]),
                previous: prev.map_or(std::ptr::null(), |h| m.address[h] as _),
                mesh: slot,
                slots: first,
                slot_count: count,
                flags: if catcher { INST_CATCHER } else { 0 } | if i.visibility.has(Visibility::HOLDOUT) { INST_HOLDOUT } else { 0 } | if mine.iter().any(|m| infos[*m as usize].asks.is_some()) { INST_ASKS } else { 0 },
                lights: !0,
                random: i.random,
                pass_index: i.pass_index as f32,
                particle_age: i.particle_age,
                scale: largest_stretch(&transform),
                offset: safe_offset(&transform, &i.mesh.bounds),
                sort: sort[mine[0] as usize],
                cells: !0,
                pad: 0,
            });
            previous.push(m34(&if i.prev_transform.is_finite() && fine { i.prev_transform } else { transform }));
            place.push((slot as u64, transform, mask));
        }

        // ---- lights
        let lit_by = LitBy { lamps: scene.lights.clone(), sun: self.shaders.world.sun, glowing, first: data.len() };
        if self.lights.is_none() || self.lit_by != lit_by {
            self.light_tables(d, scene, &lit_by)?;
            self.lit_by = lit_by;
        }
        let mut offset = 0;
        for (k, mesh, ..) in &self.lit_by.glowing {
            let _ = mesh;
            data[*k].lights = offset;
            offset += scene.instances[*k].mesh.tri_count() as u32;
        }
        let lamp_places = self.lamp_places.clone();
        for (round, t) in &lamp_places {
            place.push((if *round { BALL } else { SQUARE }, *t, (SEE_DIFFUSE | SEE_GLOSSY | SEE_TRANSMISSION) as u8));
        }
        if !lamp_places.is_empty() && !self.lamp_shapes {
            let (p, t) = square();
            d.mesh(SQUARE, &p, &t, false)?;
            let (p, t) = ball();
            d.mesh(BALL, &p, &t, false)?;
            self.lamp_shapes = true;
        }

        self.grids(d, scene, infos, &slot_table, &mut data)?;
        let instances = self.put(d, INSTANCES, &data)?;
        let previous = self.put(d, PREVIOUS, &previous)?;
        let slots = self.put(d, SLOTS, &slot_table)?;
        if self.accel.is_none() || self.placed != place {
            let list: Vec<Instance> = place.iter().map(|(mesh, t, mask)| Instance { mesh: *mesh, object_to_world: *t, mask: *mask }).collect();
            self.accel = Some(d.scene(&list)?);
            self.changes += 1;
            self.placed = place;
        }
        let world = self.sky(d, scene)?;
        any_volume |= world.volume != !0;
        let thick_sky = self.shaders.world.volume.is_some() && self.shaders.world.medium.is_none();
        let meshes: Vec<MeshData> = self.slots.iter().map(|s| s.as_ref().map_or(EMPTY_MESH, |s| s.data())).collect();
        let meshes = self.put(d, MESHES, &meshes)?;

        let mut p: Params = unsafe { std::mem::zeroed() };
        p.accel = self.accel.unwrap();
        p.programs = programs;
        p.meshes = meshes as _;
        p.instances = instances as _;
        p.previous = previous as _;
        p.cells = self.put_cells(d)? as _;
        p.slots = slots as _;
        p.materials = materials as _;
        p.closures = closures as _;
        p.tables = self.tables as _;
        p.lights = self.lights.unwrap();
        p.lights.first_instance = scene.instances.len() as u32;
        p.world = world;
        let textured_light = self.lit_by.glowing.iter().any(|g| g.3.iter().any(|g| g.textured && g.radiance.x > 0.0));
        let clear_shadows = any_clear || any_volume || textured_light;
        let flag = |b: bool, f: u32| if b { f } else { 0 };
        p.settings.flags = flag(clear_shadows, SET_CLEAR_SHADOWS) | flag(any_volume, SET_VOLUMES) | flag(thick_sky, SET_THICK_STEPS) | flag(any_catcher, SET_CATCHERS) | flag(clear_shadows || any_skin, SET_RICH) | flag(any_catcher || any_rare, SET_RARE) | flag(any_nearby, SET_NEARBY) | flag(any_over, SET_OVER);
        p.settings.time = scene.time;
        p.settings.frame = scene.frame;
        Ok(p)
    }

    /// Which uneven media can have a grid. They are filled by [`Synced::measure`].
    fn grids(&mut self, d: &mut dyn Backend, scene: &EvalScene, infos: &[MaterialInfo], slots: &[u32], data: &mut [InstanceData]) -> Result<()> {
        let uneven = |m: &MaterialInfo| m.volume.is_some() && m.medium.is_none();
        let default = infos.len() - 1;
        let info = |k: u32| &infos[(k as usize).min(default)];
        let of = |i: &InstanceData| &slots[i.slots as usize..(i.slots + i.slot_count) as usize];
        let list: Vec<usize> = data.iter().enumerate().filter(|(_, i)| of(i).iter().any(|m| uneven(info(*m))) && of(i).iter().all(|m| !uneven(info(*m)) || info(*m).bounds)).map(|(k, _)| k).take(MOST_GRIDS).collect();
        let along = ALONG.min((MOST_CELLS / list.len().max(1) as f32).cbrt());
        let mut old = std::mem::take(&mut self.cells);
        for (n, k) in list.iter().enumerate() {
            let i = &mut data[*k];
            i.cells = n as u32;
            let mesh = self.slots[i.mesh as usize].as_ref().ok_or_else(|| Error::other("internal: a medium without a mesh"))?.data();
            let t = scene.instances[*k].transform.matrix3;
            let size = Vec3::new(mesh.size.x, mesh.size.y, mesh.size.z);
            let world = size * Vec3::new(t.x_axis.length(), t.y_axis.length(), t.z_axis.length());
            let count = (world / world.max_element().max(1e-30) * along).ceil().clamp(Vec3::ONE, Vec3::splat(along.ceil()));
            let [nx, ny, nz] = count.to_array().map(|v| v as u32);
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            let moves = of(i).iter().any(|m| uneven(info(*m)) && info(*m).moves);
            let m = &i.object_to_world;
            let numbers = [size.x, size.y, size.z, mesh.lo.x, mesh.lo.y, mesh.lo.z, i.color.x, i.color.y, i.color.z, i.color.w, i.random, i.pass_index, i.particle_age, if moves { scene.time } else { 0.0 }, if moves { scene.frame } else { 0.0 }];
            m.r.iter().flat_map(|r| [r.x, r.y, r.z, r.w]).chain(numbers).for_each(|x| x.to_bits().hash(&mut h));
            (of(i), self.programs, nx, ny, nz).hash(&mut h);
            let want = h.finish() | 1;
            // (what was measured in another place of the list lies in another buffer)
            let before = old.get_mut(n).filter(|g| (g.cells.nx, g.cells.ny, g.cells.nz) == (nx, ny, nz));
            let (list, have, bounds) = match before {
                Some(g) => (g.cells.list, g.have, (g.cells.least, g.cells.most, g.cells.glow)),
                None => (d.output(GRIDS + n as Key, (nx * ny * nz) as usize * CELL * 16)? as *mut km::V4, 0, (km::V3::ZERO, km::V3::ZERO, 0.0)),
            };
            let per = Vec3::new(nx as f32, ny as f32, nz as f32) / size;
            let cells = Cells { lo: mesh.lo, nx, size: mesh.size, ny, per: lights::kv(per), nz, least: bounds.0, instance: *k as u32, most: bounds.1, glow: bounds.2, list, pad: [0; 2] };
            self.cells.push(Grid { cells, want, have });
        }
        for n in list.len()..old.len() {
            d.free(GRIDS + n as Key);
        }
        Ok(())
    }
    fn put_cells(&mut self, d: &mut dyn Backend) -> Result<u64> {
        let table: Vec<Cells> = self.cells.iter().map(|g| g.cells).collect();
        self.put(d, CELLS, &table)
    }
    /// Before a path-traced picture: how thick are the uneven media in every cell? Only what changed is asked again.
    pub fn measure(&mut self, d: &mut dyn Backend, p: &mut Params) -> Result<()> {
        if self.cells.iter().all(|g| g.want == g.have) {
            return Ok(());
        }
        let start = std::time::Instant::now();
        for n in 0..self.cells.len() {
            let g = &self.cells[n];
            if g.want == g.have {
                continue;
            }
            let (w, h) = (g.cells.nx, g.cells.ny * g.cells.nz);
            d.launch(&Params { mode: MODE_CELLS, coarse: n as u32, x0: 0, y0: 0, ..*p }, w, h)?;
            let mut list = vec![[km::V4::splat(0.0); CELL]; (w * h) as usize];
            d.download(GRIDS + n as Key, unsafe { std::slice::from_raw_parts_mut(list.as_mut_ptr().cast::<u8>(), size_of_val(&list[..])) })?;
            let c = &mut self.cells[n].cells;
            (c.least, c.most, c.glow) = list.iter().fold((km::V3::splat(f32::INFINITY), km::V3::ZERO, 0.0), |(a, b, g), v| (a.min(v[0].xyz()), b.max(v[1].xyz()), v[0].w.max(g)));
            self.cells[n].have = self.cells[n].want;
        }
        p.cells = self.put_cells(d)? as _;
        log::debug!("{} grids of uneven media measured in {:.1} ms", self.cells.len(), start.elapsed().as_secs_f32() * 1e3);
        Ok(())
    }

    /// Holes in leaves and the like, by the address of the mesh.
    fn find_holes(&mut self, d: &dyn Backend, scene: &EvalScene, infos: &[MaterialInfo]) -> HashMap<usize, Arc<Holes>> {
        let mut out = HashMap::new();
        // in solid view and for Ambient Occlusion a leaf has no holes; a holdout has none either
        let solid = scene.scene.render.engine == Engine::Solid || infos.iter().any(|m| m.traces_rays);
        if !d.takes_holes() || solid || !infos.iter().any(|m| m.cut.is_some()) || scene.instances.iter().any(|i| i.visibility.has(Visibility::SHADOW_CATCHER) || i.visibility.has(Visibility::HOLDOUT)) {
            self.finder.next();
            return out;
        }
        // every user of a mesh has to have the same holes
        let mut users: IndexMap<usize, (&EvalInstance, Vec<&MaterialInfo>, bool)> = IndexMap::new();
        for i in &scene.instances {
            let mut mine: Vec<&MaterialInfo> = i.materials.iter().map(|n| &infos[n.as_deref().and_then(|n| scene.materials.get_index_of(n)).unwrap_or(infos.len() - 1)]).collect();
            if mine.is_empty() {
                mine.push(&infos[infos.len() - 1]);
            }
            users.entry(Arc::as_ptr(&i.mesh) as usize).and_modify(|(_, m, same)| *same &= Finder::kinds(m) == Finder::kinds(&mine)).or_insert((i, mine, true));
        }
        let mut finder = std::mem::take(&mut self.finder);
        finder.next();
        let host = self.shaders.on_host();
        for (a, (i, mine, same)) in users {
            if let Some(h) = if same { finder.find(&host.programs(), &i.mesh, &mine, i.prev_mesh.is_some()) } else { None } {
                out.insert(a, h);
            }
        }
        drop(host);
        self.finder = finder;
        out
    }
    /// Tell the device. Returns whether the mesh has to be built again.
    fn set_holes(&mut self, d: &mut dyn Backend, s: u32, want: Option<&Arc<Holes>>) -> bool {
        let have = self.holes.get(&s);
        if have.map(Arc::as_ptr) == want.map(Arc::as_ptr) || have.zip(want).is_some_and(|(a, b)| a.is_like(b)) {
            return false;
        }
        match want {
            Some(h) => self.holes.insert(s, h.clone()),
            None => self.holes.remove(&s),
        };
        d.holes(s as u64, want.cloned());
        true
    }
    /// Bring all meshes to the device; returns the slot of every instance.
    fn meshes(&mut self, d: &mut dyn Backend, scene: &EvalScene, holes: &HashMap<usize, Arc<Holes>>) -> Result<Vec<u32>> {
        let turn = self.turn;
        let mut out = vec![!0u32; scene.instances.len()];
        let mut new: IndexMap<usize, &EvalInstance> = IndexMap::new();
        for (k, i) in scene.instances.iter().enumerate() {
            let a = Arc::as_ptr(&i.mesh) as usize;
            if let Some(s) = self.by_address.get(&a) {
                self.slots[*s as usize].as_mut().unwrap().seen = turn;
                out[k] = *s;
            } else {
                new.entry(a).or_insert(i);
            }
        }
        // slots nobody uses any more, by topology: a moved mesh takes the place of its old self
        let mut idle: HashMap<u64, Vec<u32>> = HashMap::new();
        for (s, m) in self.slots.iter().enumerate() {
            if let Some(m) = m.as_ref().filter(|m| m.seen != turn) {
                idle.entry(m.mesh().topology).or_default().push(s as u32);
            }
        }
        // the slow parts of new meshes, side by side
        let islands: Vec<Option<(Vec<u32>, u32)>> = new.values().collect::<Vec<_>>().par_iter().map(|i| if idle.contains_key(&i.mesh.topology) { None } else { islands(&i.mesh) }).collect();
        for ((a, i), islands) in new.iter().zip(islands) {
            let m = &i.mesh;
            check(m, &i.object)?;
            let old = idle.get_mut(&m.topology).and_then(|v| v.pop());
            let s = match old {
                Some(s) => {
                    self.by_address.remove(&(Arc::as_ptr(self.slots[s as usize].as_ref().unwrap().mesh()) as usize));
                    self.refresh(d, s, i, holes.get(a))?;
                    s
                }
                None => {
                    let s = self.slots.iter().position(|s| s.is_none()).unwrap_or(self.slots.len());
                    if s == self.slots.len() {
                        self.slots.push(None);
                    }
                    self.set_holes(d, s as u32, holes.get(a));
                    self.fresh(d, s as u32, m, islands)?;
                    s as u32
                }
            };
            self.slots[s as usize].as_mut().unwrap().seen = turn;
            self.by_address.insert(*a, s);
        }
        for s in 0..self.slots.len() {
            if self.slots[s].as_ref().is_some_and(|m| m.seen != turn) {
                let m = self.slots[s].take().unwrap();
                self.by_address.remove(&(Arc::as_ptr(m.mesh()) as usize));
                self.holes.remove(&(s as u32));
                d.free_mesh(s as u64);
                (0..MESH_KEYS).for_each(|k| d.free(key(s as u32, k)));
            }
        }
        // materials may have changed on meshes that did not
        if !holes.is_empty() || !self.holes.is_empty() {
            let known: Vec<(usize, u32)> = self.by_address.iter().map(|(a, s)| (*a, *s)).collect();
            for (a, s) in known {
                if self.set_holes(d, s, holes.get(&a)) {
                    let m = self.slots[s as usize].as_ref().unwrap().mesh().clone();
                    d.mesh(s as u64, &m.positions, &m.indices, false)?;
                    self.accel = None;
                }
            }
        }
        for (k, i) in scene.instances.iter().enumerate() {
            if out[k] == !0 {
                out[k] = self.by_address[&(Arc::as_ptr(&i.mesh) as usize)];
            }
            // the shape one frame ago, when it is not in the other buffer already
            if let Some(p) = i.prev_mesh.as_ref().filter(|p| p.topology == i.mesh.topology && p.positions.len() == i.mesh.positions.len()) {
                let s = self.slots[out[k] as usize].as_mut().unwrap();
                if !s.held.iter().flatten().any(|h| Arc::ptr_eq(h, p)) {
                    let other = 1 - s.now;
                    s.address[other] = d.upload(key(out[k], other as Key), cast_slice(&p.positions))?;
                    s.held[other] = Some(p.clone());
                }
            }
        }
        Ok(out)
    }
    fn fresh(&mut self, d: &mut dyn Backend, s: u32, m: &Arc<RenderMesh>, islands: Option<(Vec<u32>, u32)>) -> Result<()> {
        self.accel = None;
        d.mesh(s as u64, &m.positions, &m.indices, false)?;
        let mut a = [0; MESH_KEYS as usize];
        a[0] = d.upload(key(s, 0), cast_slice(&m.positions))?;
        a[2] = d.upload(key(s, 2), cast_slice(&m.normals))?;
        a[3] = d.upload(key(s, 3), cast_slice(&m.indices))?;
        a[4] = d.upload(key(s, 4), cast_slice(&m.tri_material))?;
        if !m.uvs.is_empty() {
            a[5] = d.upload(key(s, 5), cast_slice(&m.uvs))?;
        }
        if !m.colors.is_empty() {
            a[6] = d.upload(key(s, 6), cast_slice(&m.colors))?;
        }
        if let Some((list, _)) = &islands {
            a[7] = d.upload(key(s, 7), cast_slice(list))?;
        }
        self.slots[s as usize] = Some(MeshSlot { held: [Some(m.clone()), None], now: 0, islands: islands.map(|i| i.1), address: a, seen: 0 });
        Ok(())
    }
    /// The same triangles somewhere else.
    fn refresh(&mut self, d: &mut dyn Backend, s: u32, i: &EvalInstance, holes: Option<&Arc<Holes>>) -> Result<()> {
        let m = &i.mesh;
        // the instances have to be placed again: their bounds have changed
        self.accel = None;
        let same = !self.set_holes(d, s, holes);
        d.mesh(s as u64, &m.positions, &m.indices, same)?;
        let slot = self.slots[s as usize].as_mut().unwrap();
        let old = slot.mesh().clone();
        // write over the older of the two shapes, unless that is the one asked for as "previous"
        let wanted = |h: &Option<Arc<RenderMesh>>| h.as_ref().zip(i.prev_mesh.as_ref()).is_some_and(|(a, b)| Arc::ptr_eq(a, b));
        let to = if wanted(&slot.held[1 - slot.now]) { slot.now } else { 1 - slot.now };
        slot.address[to] = d.upload(key(s, to as Key), cast_slice(&m.positions))?;
        slot.held[to] = Some(m.clone());
        slot.now = to;
        slot.address[2] = d.upload(key(s, 2), cast_slice(&m.normals))?;
        // arrays are shared between frames unless something edited them
        if !old.tri_material.ptr_eq(&m.tri_material) {
            slot.address[4] = d.upload(key(s, 4), cast_slice(&m.tri_material))?;
        }
        if !old.uvs.ptr_eq(&m.uvs) {
            slot.address[5] = if m.uvs.is_empty() { 0 } else { d.upload(key(s, 5), cast_slice(&m.uvs))? };
        }
        if !old.colors.ptr_eq(&m.colors) {
            slot.address[6] = if m.colors.is_empty() { 0 } else { d.upload(key(s, 6), cast_slice(&m.colors))? };
        }
        Ok(())
    }

    fn light_tables(&mut self, d: &mut dyn Backend, scene: &EvalScene, by: &LitBy) -> Result<()> {
        let (mut local, mut suns, mut stands) = (vec![], vec![], vec![]);
        self.lamp_places.clear();
        for l in &by.lamps {
            let Some((light, shape)) = lights::lamp(l) else { continue };
            if light.kind == LIGHT_SUN {
                suns.push(light);
                continue;
            }
            if let Some(t) = shape {
                self.lamp_places.push((matches!(light.kind, LIGHT_SPHERE | LIGHT_SPOT), t));
                stands.push(local.len() as u32);
            }
            local.push(light);
        }
        suns.extend(by.sun.and_then(lights::sun_disc));
        let lamps = local.len();
        let (mut drawn, mut things) = ([&local[..], &suns].concat(), vec![]);
        let mut of_triangle = vec![];
        for (k, _, t, slots) in &by.glowing {
            let m = &scene.instances[*k].mesh;
            let made: Vec<Option<Light>> = (0..m.tri_count())
                .into_par_iter()
                .with_min_len(1024)
                .map(|f| {
                    let g = slots[(m.tri_material[f] as usize).min(slots.len() - 1)];
                    if g.radiance.max_element() <= 0.0 {
                        return None;
                    }
                    lights::triangle(m.indices[f].map(|v| t.transform_point3(m.positions[v as usize])), g.radiance, g.textured, *k as u32, f as u32)
                })
                .collect();
            things.extend(lights::thing(&made.iter().flatten().copied().collect::<Vec<_>>()));
            for l in made {
                of_triangle.push(l.map_or(!0, |l| {
                    local.push(l);
                    local.len() as u32 - 1
                }));
            }
        }
        let power = |l: &Light| (l.radiance.x + l.radiance.y + l.radiance.z) * l.area;
        things.sort_by(|a, b| power(b).total_cmp(&power(a)));
        drawn.extend(things.into_iter().take(MOST_THINGS));
        // a few lamps are worth a look each; what shines beyond them is picked with the tree
        let alone = [local.len(), lamps].into_iter().find(|n| *n <= LOOK_AT_ALL as usize).unwrap_or(0);
        let (tree, place) = lights::tree(&mut local[alone..]);
        for i in of_triangle.iter_mut().chain(&mut stands).filter(|i| **i != !0 && **i >= alone as u32) {
            *i = alone as u32 + place[*i as usize - alone];
        }
        let (local_count, sun_count) = (local.len() as u32, suns.len() as u32);
        local.extend(suns);
        self.lights = Some(Lights {
            list: self.put(d, LIGHTS, &local)? as _,
            nodes: self.put(d, LIGHT_NODES, &tree.nodes)? as _,
            trails: self.put(d, TRAILS, &tree.trails)? as _,
            sums: self.put(d, LIGHT_SUMS, &tree.sums)? as _,
            guide: self.put(d, LIGHT_GUIDE, &tree.guide)? as _,
            of_triangle: self.put(d, OF_TRIANGLE, &of_triangle)? as _,
            local_count,
            sun_count,
            first_instance: 0,
            alone: alone as u32,
            of_instance: self.put(d, OF_INSTANCE, &stands)? as _,
            drawn: self.put(d, DRAWN_LIGHTS, &drawn)? as _,
            drawn_count: drawn.len() as u32,
            pad: 0,
        });
        Ok(())
    }

    fn sky(&mut self, d: &mut dyn Backend, scene: &EvalScene) -> Result<World> {
        let info = self.shaders.world.clone();
        let mist = scene.world.as_ref().filter(|w| w.use_mist && w.mist_depth > 0.0);
        let mut w = World {
            start: if info.constant.is_some() { !0 } else { info.start }, volume: info.volume.unwrap_or(!0), map: std::ptr::null(), map_width: info.width, map_height: info.height, cdf: std::ptr::null(), cdf_width: 0, cdf_height: 0, constant: km::V3::ZERO,
            mist_start: mist.map_or(0.0, |w| w.mist_start), mist_color: mist.map_or(km::V3::ZERO, |w| w.mist_color.into_v3()), mist_depth: mist.map_or(0.0, |w| w.mist_depth), medium: info.medium.unwrap_or_default(),
        };
        if let Some(c) = info.constant {
            w.constant = c.into_v3();
        } else if (info.width * info.height) as usize == info.pixels.len() && !info.pixels.is_empty() {
            if self.world.as_ref().is_none_or(|w| w.0 != info.version) {
                let (cdf, cw, ch, avg) = lights::sky_table(info.width, info.height, &info.pixels);
                let mut new = w;
                self.changes += 1;
                new.map = d.upload(SKY, cast_slice(&info.pixels))? as _;
                new.cdf = d.upload(SKY_CDF, cast_slice(&cdf))? as _;
                (new.cdf_width, new.cdf_height, new.constant) = (cw, ch, lights::kv(avg));
                self.world = Some((info.version, new));
            }
            let old = self.world.as_ref().unwrap().1;
            (w.map, w.cdf, w.cdf_width, w.cdf_height, w.constant) = (old.map, old.cdf, old.cdf_width, old.cdf_height, old.constant);
            return Ok(w);
        }
        if self.world.take().is_some() {
            d.free(SKY);
            d.free(SKY_CDF);
        }
        Ok(w)
    }
}

impl MeshSlot {
    fn mesh(&self) -> &Arc<RenderMesh> {
        self.held[self.now].as_ref().unwrap()
    }
    fn data(&self) -> MeshData {
        let m = self.mesh();
        let a = &self.address;
        let (lo, size) = texture_box(m);
        MeshData {
            positions: a[self.now] as _, normals: a[2] as _, uvs: a[5] as _, colors: a[6] as _, indices: a[3] as _, tri_material: a[4] as _, islands: a[7] as _,
            lo: lights::kv(lo), island_count: self.islands.unwrap_or(1), size: lights::kv(size), pad: [0; 3],
        }
    }
}
/// Lowest corner and size of the box in which "Generated" goes from 0 to 1. Like Blender's it is 1 m thick
/// where the mesh is flat, so that "Generated" is 0.5 there.
pub(crate) fn texture_box(m: &RenderMesh) -> (Vec3, Vec3) {
    let flat = Vec3::select(m.bounds.size().cmpgt(Vec3::ZERO), Vec3::ZERO, Vec3::ONE);
    (if m.bounds.is_empty() { Vec3::ZERO } else { m.bounds.min - flat * 0.5 }, m.bounds.size() + flat)
}
const EMPTY_MESH: MeshData = MeshData {
    positions: std::ptr::null(), normals: std::ptr::null(), uvs: std::ptr::null(), colors: std::ptr::null(), indices: std::ptr::null(), tri_material: std::ptr::null(), islands: std::ptr::null(),
    lo: km::V3::ZERO, island_count: 0, size: km::V3::ZERO, pad: [0; 3],
};
trait IntoV3 {
    fn into_v3(self) -> km::V3;
}
impl IntoV3 for [f32; 3] {
    fn into_v3(self) -> km::V3 {
        km::v3(self[0], self[1], self[2])
    }
}
fn key(slot: u32, k: Key) -> Key {
    FIRST_MESH + slot as Key * MESH_KEYS + k
}
/// Materials whose rays go through the same code get the same number: the GPU shades those together.
fn sort_keys(infos: &[MaterialInfo]) -> Vec<u32> {
    let mut kinds: IndexMap<(u32, u32), ()> = IndexMap::new();
    let most = (1 << SORT_BITS) - SORT_FIRST;
    infos
        .iter()
        .map(|m| {
            let what = m.constant.map_or((!0, m.start), |c| {
                let lobes = [c.transmission > 0.0, c.metallic > 0.0, c.metallic < 1.0, c.subsurface > 0.0, c.coat > 0.0, c.sheen > 0.0, c.emission.max_component() > 0.0, c.thin_film_thickness > 0.0];
                (c.kind, lobes.iter().fold(0, |a, b| a << 1 | *b as u32))
            });
            SORT_FIRST + kinds.insert_full(what, ()).0 as u32 % most
        })
        .collect()
}
fn largest_stretch(t: &Affine3A) -> f32 {
    let m = t.matrix3;
    m.x_axis.length().max(m.y_axis.length()).max(m.z_axis.length())
}
/// How far to step off a surface so that rounding can never put a ray on the wrong side: a few ulps
/// of every number that takes part (world position, translation, object coordinates).
fn safe_offset(t: &Affine3A, b: &Aabb) -> km::V2 {
    const ULPS: f32 = 6.0 * f32::EPSILON;
    let object = if b.is_empty() { 0.0 } else { b.min.abs().max(b.max.abs()).max_element() } * largest_stretch(t);
    km::v2(ULPS * (t.translation.abs().max_element() + object), ULPS)
}
/// Arrays that do not fit together would make the kernel read wild memory.
fn check(m: &RenderMesh, object: &str) -> Result<()> {
    let n = m.positions.len();
    let ok = m.normals.len() == n && (m.uvs.is_empty() || m.uvs.len() == n) && (m.colors.is_empty() || m.colors.len() == n) && m.tri_material.len() == m.indices.len();
    if ok && m.indices.par_iter().with_min_len(65536).all(|t| t.iter().all(|i| (*i as usize) < n)) { Ok(()) } else { Err(Error::other(format!("the render mesh of \"{object}\" is broken (its arrays do not fit together)"))) }
}

/// Number the connected pieces of a mesh; `None` when there is only one.
fn islands(m: &RenderMesh) -> Option<(Vec<u32>, u32)> {
    let n = m.vert_source.iter().max().map_or(0, |v| *v as usize + 1).max(if m.vert_source.is_empty() { m.positions.len() } else { 0 });
    let source = |v: u32| if m.vert_source.is_empty() { v } else { m.vert_source[v as usize] };
    let mut parent: Vec<u32> = (0..n as u32).collect();
    fn find(p: &mut [u32], mut i: u32) -> u32 {
        while p[i as usize] != i {
            p[i as usize] = p[p[i as usize] as usize];
            i = p[i as usize];
        }
        i
    }
    for t in m.indices.iter() {
        let mut a = find(&mut parent, source(t[0]));
        for k in 1..3 {
            let b = find(&mut parent, source(t[k]));
            parent[a.max(b) as usize] = a.min(b);
            a = a.min(b);
        }
    }
    let mut number = vec![!0u32; n];
    let mut count = 0;
    let out = m
        .indices
        .iter()
        .map(|t| {
            let r = find(&mut parent, source(t[0])) as usize;
            if number[r] == !0 {
                number[r] = count;
                count += 1;
            }
            number[r]
        })
        .collect();
    (count > 1).then_some((out, count))
}

fn square() -> (Vec<Vec3>, Vec<[u32; 3]>) {
    (vec![vec3(-1.0, -1.0, 0.0), vec3(1.0, -1.0, 0.0), vec3(1.0, 1.0, 0.0), vec3(-1.0, 1.0, 0.0)], vec![[0, 1, 2], [0, 2, 3]])
}
/// A polyhedron around the unit ball.
fn ball() -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut p: Vec<Vec3> = vec![Vec3::X, Vec3::Y, Vec3::Z, -Vec3::X, -Vec3::Y, -Vec3::Z];
    let mut t: Vec<[u32; 3]> = vec![[0, 1, 2], [1, 3, 2], [3, 4, 2], [4, 0, 2], [1, 0, 5], [3, 1, 5], [4, 3, 5], [0, 4, 5]];
    for _ in 0..2 {
        t = t
            .iter()
            .flat_map(|&[a, b, c]| {
                let mut mid = |x: u32, y: u32| {
                    p.push((p[x as usize] + p[y as usize]).normalize());
                    p.len() as u32 - 1
                };
                let (ab, bc, ca) = (mid(a, b), mid(b, c), mid(c, a));
                [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
            })
            .collect();
    }
    let nearest = t.iter().map(|f| { let [a, b, c] = f.map(|i| p[i as usize]); (b - a).cross(c - a).normalize().dot(a).abs() }).fold(1.0, f32::min);
    (p.iter().map(|v| *v / nearest * 1.0001).collect(), t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use genga_core::{Mesh, Primitive};
    #[test]
    fn islands_are_found() {
        let mut m = Primitive::from_name("cube").unwrap().build();
        assert!(islands(&RenderMesh::from_mesh(&m)).is_none(), "a flat cube is one piece although its corners are split");
        let two = Mesh::from_polygons(m.positions.iter().copied().chain(m.positions.iter().map(|p| *p + Vec3::X * 5.0)).collect(), &(0..12).map(|f| m.face_verts(f % 6).iter().map(|v| v + (f / 6 * 8) as u32).collect::<Vec<_>>()).collect::<Vec<_>>(), &[]).unwrap();
        m = two;
        let r = RenderMesh::from_mesh(&m);
        let (list, n) = islands(&r).unwrap();
        assert_eq!(n, 2);
        for (t, i) in r.indices.iter().zip(&list) {
            assert_eq!((r.positions[t[0] as usize].x > 2.5) as u32, *i);
        }
    }
    #[test]
    fn ball_surrounds_the_unit_sphere() {
        let (p, t) = ball();
        for f in t {
            let [a, b, c] = f.map(|i| p[i as usize]);
            let n = (b - a).cross(c - a).normalize();
            assert!(n.dot(a) >= 1.0, "outward and outside");
            assert!(a.length() < 1.12);
        }
    }
}
