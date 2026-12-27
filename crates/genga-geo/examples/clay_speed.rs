//! `clay_speed file.genga ...`: how long the clay models in these files take, and what comes out.

use genga_core::*;
use genga_geo::clay;
use std::time::Instant;

fn main() {
    for f in std::env::args().skip(1) {
        let doc = file::load(std::path::Path::new(&f)).unwrap().doc;
        for (n, o) in &doc.objects {
            for m in &o.modifiers {
                let ModifierKind::Clay(c) = m.kind.clone() else { continue };
                for (what, render) in [("window", false), ("render", true)] {
                    let mut best = f32::INFINITY;
                    let mut mesh = clay::mesh(&c, render, &[]);
                    // the work of all threads: says more than the clock when the machine is busy
                    let cpu = || std::fs::read_to_string("/proc/self/stat").ok().and_then(|s| s.rsplit(')').next()?.split_whitespace().nth(11)?.parse::<f32>().ok()).unwrap_or(0.0) * 10.0;
                    let before = cpu();
                    for _ in 0..7 {
                        let t = Instant::now();
                        mesh = clay::mesh(&c, render, &[]);
                        best = best.min(t.elapsed().as_secs_f32() * 1000.0);
                    }
                    let work = (cpu() - before) / 7.0;
                    let b = mesh.bounds().size();
                    let f = clay::Field::new(&c);
                    let ext = b.max_element();
                    let mut off: Vec<(f32, Vec3)> = mesh.positions.iter().map(|p| (f.distance(*p).abs() / ext * 1e4, *p)).collect();
                    off.sort_by(|a, b| b.0.total_cmp(&a.0));
                    let facing = mesh.face_normals();
                    let mut bad: Vec<(f32, Vec3)> = (0..mesh.face_count()).map(|i| {
                        let v = mesh.face_verts(i);
                        let c = v.iter().map(|v| mesh.positions[*v as usize]).sum::<Vec3>() / v.len() as f32;
                        (facing[i].dot(f.normal(c, ext * 1e-5)), c)
                    }).collect();
                    bad.sort_by(|a, b| a.0.total_cmp(&b.0));
                    if std::env::var("TURNED").is_ok() && !render {
                        for i in (0..mesh.face_count()).filter(|i| facing[*i].dot(f.normal(mesh.face_verts(*i).iter().map(|v| mesh.positions[*v as usize]).sum::<Vec3>() / mesh.face_verts(*i).len() as f32, ext * 1e-5)) < 0.5).step_by(40).take(12) {
                            println!("  turned {:?}", mesh.face_verts(i).iter().map(|v| (mesh.positions[*v as usize] * 1000.0, f.distance(mesh.positions[*v as usize]) * 1000.0)).collect::<Vec<_>>());
                        }
                    }
                    if std::env::var("WHERE").is_ok() {
                        // which shapes the faces belong to, by the nearest surface
                        let mut count = vec![0usize; c.shapes.len()];
                        let one: Vec<clay::Field> = c.shapes.iter().map(|s| clay::Field::new(&ClaySettings { shapes: vec![ClayShape { op: ClayOp::Add, ..s.clone() }], ..Default::default() })).collect();
                        for (_, p) in &bad {
                            let i = (0..one.len()).min_by(|a, b| one[*a].distance(*p).abs().total_cmp(&one[*b].distance(*p).abs())).unwrap();
                            count[i] += 1;
                        }
                        let mut bins = vec![(0usize, 0f32); 24];
                        for (i, (_, p)) in bad.iter().enumerate() {
                            let _ = i;
                            bins[(((p.z - mesh.bounds().min.z) / b.z * 24.0) as usize).min(23)].0 += 1;
                        }
                        println!("  by height {:?}", bins.iter().map(|b| b.0).collect::<Vec<_>>());
                        println!("  {}", c.shapes.iter().zip(count).map(|(s, n)| format!("{} {n}", s.name)).collect::<Vec<_>>().join(", "));
                    }
                    // the middles of edges say whether a corner is cut off
                    let mut cut: Vec<(f32, Vec3)> = mesh.edges.iter().map(|e| (mesh.positions[e[0] as usize] + mesh.positions[e[1] as usize]) * 0.5).map(|p| (f.distance(p).abs() / ext * 1e4, p)).collect();
                    cut.sort_by(|a, b| b.0.total_cmp(&a.0));
                    if std::env::var("CUT").is_ok() && !render {
                        let mut e: Vec<_> = mesh.edges.iter().map(|e| [mesh.positions[e[0] as usize], mesh.positions[e[1] as usize]]).collect();
                        e.sort_by(|a, b| f.distance((b[0] + b[1]) * 0.5).abs().total_cmp(&f.distance((a[0] + a[1]) * 0.5).abs()));
                        e.iter().take(12).for_each(|e| println!("  cut {:?}", e));
                    }
                    println!("  middle of edges off: worst {:.0} at {}, 99 % {:.1}, over 20: {}", cut[0].0, cut[0].1, cut[cut.len() / 100].0, cut.iter().filter(|c| c.0 > 20.0).count());
                    println!("  off the surface, 1/10000 of the size: worst {:.1} at {}, 99 % {:.2}; faces turned away > 30 deg: {} (worst {:.2} at {})", off[0].0, off[0].1, off[off.len() / 100].0, bad.iter().filter(|b| b.0 < 0.866).count(), bad[0].0, bad[0].1);
                    println!("{n:16} {what}: {:3} shapes {:6} faces {:6} vertices {best:6.1} ms ({work:.0} ms of work)  size {:.3} {:.3} {:.3}", c.shapes.len(), mesh.face_count(), mesh.positions.len(), b.x, b.y, b.z);
                }
            }
        }
    }
}
