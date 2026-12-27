//! photo <out folder> <panorama.hdr>...: photos cut from panoramas, so that the camera is known, and
//! what camera, ground and light the photo module finds in them.
use genga_core::*;
use genga_vision::photo::*;
fn main() -> Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let shots = [(20.0f32, 5.0f32, 0.0f32, 65.0f32), (140.0, 12.0, 2.0, 50.0), (250.0, 3.0, -3.0, 80.0)];
    let (mut tilts, mut rolls, mut lenses, mut suns) = (vec![], vec![], vec![], vec![]);
    for file in &a[2..] {
        let pan = image::ImageReader::open(file).unwrap().with_guessed_format().unwrap().decode().unwrap().to_rgb32f();
        let (pw, ph) = (pan.width() as f32, pan.height() as f32);
        let stem = std::path::Path::new(file).file_stem().unwrap().to_string_lossy().to_string();
        // the brightest place: the sun or the largest lamp
        let mut sun = Vec3::ZERO;
        for (x, y, p) in pan.enumerate_pixels() {
            let (lon, lat) = ((x as f32 + 0.5) / pw * std::f32::consts::TAU, (0.5 - (y as f32 + 0.5) / ph) * std::f32::consts::PI);
            let d = vec3(lon.sin() * lat.cos(), lon.cos() * lat.cos(), lat.sin());
            if lat > 0.0 { sun += d * (p.0[0] + p.0[1] + p.0[2]) * lat.cos() }
        }
        let sun = sun.normalize();
        for (k, (yaw, tilt, roll, fov)) in shots.iter().enumerate() {
            let size = glam::uvec2(1200, 800);
            let focal = 600.0 / (fov.to_radians() / 2.0).tan();
            let turn = Quat::from_rotation_z(-yaw.to_radians()) * Quat::from_rotation_x((90.0 - tilt).to_radians()) * Quat::from_rotation_z(roll.to_radians());
            let truth = View { turn, focal, sure: 1.0, lens_found: true };
            let mut sum = 0.0;
            let mut raw = vec![];
            for y in 0..size.y { for x in 0..size.x {
                let d = truth.ray(vec2(x as f32 + 0.5, y as f32 + 0.5), size.as_vec2()).normalize();
                let (u, v) = (d.x.atan2(d.y).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * pw, (0.5 - d.z.asin() / std::f32::consts::PI) * ph);
                let p = |x: f32, y: f32| Vec3::from(pan.get_pixel((x.rem_euclid(pw)) as u32 % pan.width(), (y.clamp(0.0, ph - 1.0)) as u32).0);
                let (u, v) = (u - 0.5, v - 0.5);
                let (fu, fv) = (u - u.floor(), v - v.floor());
                let c = p(u.floor(), v).lerp(p(u.floor() + 1.0, v), fu).lerp(p(u.floor(), v + 1.0).lerp(p(u.floor() + 1.0, v + 1.0), fu), fv);
                sum += c.element_sum().min(30.0) / 3.0;
                raw.push(c);
            } }
            let k0 = 0.32 / (sum / raw.len() as f32);
            let jpg = std::path::Path::new(file).with_extension("jpg");
            let fine = jpg.is_file().then(|| image::open(&jpg).unwrap().to_rgb8());
            let img = image::RgbImage::from_fn(size.x, size.y, |x, y| {
                if let Some(f) = &fine {
                    // four samples per pixel from the large picture
                    let mut c = Vec3::ZERO;
                    for (i, j) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        let d = truth.ray(vec2(x as f32 + i, y as f32 + j), size.as_vec2()).normalize();
                        let (u, v) = (d.x.atan2(d.y).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU * f.width() as f32, (0.5 - d.z.asin() / std::f32::consts::PI) * f.height() as f32);
                        c += Vec3::from(f.get_pixel((u as u32).min(f.width() - 1), (v as u32).min(f.height() - 1)).0.map(|c| c as f32)) / 4.0;
                    }
                    return image::Rgb(c.to_array().map(|c| c as u8));
                } let c = raw[(y * size.x + x) as usize] * k0; image::Rgb(c.to_array().map(|c| { let c = c / (1.0 + c / 6.0); (c.max(0.0).powf(1.0 / 2.2) * 255.0).min(255.0) as u8 })) });
            let l = lines(&img);
            let s = size.as_vec2();
            let v = from_lines(&l, &Known::default(), s);
            let n = near(&img, 518)?;
            let g = from_ground(&n, Some(focal), s);
            let show = |v: &Option<View>| v.map_or("-".into(), |v| format!("tilt {:+.1} roll {:+.1} fov {:.0} sure {:.2}{}", v.tilt().to_degrees() - tilt, v.roll().to_degrees() - roll, 2.0 * (600.0 / v.focal).atan().to_degrees(), v.sure, if v.lens_found { "" } else { " lens?" }));
            let mut light_text = String::from("no ground");
            let used = v.filter(|v| v.sure > 0.2).or(g).unwrap_or(truth);
            if let Some(m) = measure(&n, &used, s, 1.6) {
                let li = light(&img, &n, &used, m);
                // into the panorama's directions
                let to = turn * (used.turn.inverse() * li.to);
                light_text = format!("light off by {:.0} deg, sure {:.2}, sun {:.2} sky {:.2}", to.angle_between(sun).to_degrees(), li.sure, li.sun.element_sum() / 3.0, li.sky.element_sum() / 3.0);
                suns.push(to.angle_between(sun).to_degrees());
            }
            println!("{stem} {k}: true tilt {tilt} roll {roll} fov {fov} | edges ({}): {} | ground: {} | {light_text}", l.len(), show(&v), show(&g));
            if let Some(v) = v.filter(|v| v.sure > 0.2) { tilts.push((v.tilt().to_degrees() - tilt).abs()); rolls.push((v.roll().to_degrees() - roll).abs()); if v.lens_found { lenses.push((v.focal / focal - 1.0).abs() * 100.0) } }
            img.save(format!("{}/{stem}_{k}.jpg", a[1])).unwrap();
        }
    }
    let med = |v: &mut Vec<f32>| { v.sort_by(f32::total_cmp); (v.len(), v.get(v.len() / 2).copied().unwrap_or(0.0), v.last().copied().unwrap_or(0.0)) };
    println!("count, median, worst: tilt {:?} deg, roll {:?} deg, focal length {:?} %, light {:?} deg", med(&mut tilts), med(&mut rolls), med(&mut lenses), med(&mut suns));
    Ok(())
}
