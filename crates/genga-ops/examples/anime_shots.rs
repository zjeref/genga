//! Renders frames of a scene the way films do, for judging the anime engine:
//! `anime_shots steps.json[,more.json] out_folder [first..last[:step]] [--measure n] [--reference samples]`.
//! The steps are `[{"op": "file.import", ...}, ...]`. Prints times per stage and how much neighbouring
//! frames differ. `--reference 1024` renders with that many samples and without a denoiser; the last line,
//! "flicker", is then what the numbers of a normal run compare with. GENGA_LOG=1: also where the time goes.

use genga_core::*;
use genga_ops::Session;
use genga_render::View;
use std::time::Instant;

struct Print;
impl log::Log for Print {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, r: &log::Record) {
        eprintln!("    {}", r.args())
    }
    fn flush(&self) {}
}

fn main() -> Result<()> {
    if std::env::var_os("GENGA_LOG").is_some() {
        _ = log::set_logger(&Print);
        log::set_max_level(log::LevelFilter::Debug);
    }
    let a: Vec<String> = std::env::args().skip(1).collect();
    let flag = |n: &str| a.iter().position(|x| x == n);
    let mut s = Session::with(Doc::empty());
    for file in a[0].split(',') {
        if file.ends_with(".genga") {
            s = Session::open(file)?.0;
            continue;
        }
        let text = std::fs::read_to_string(file).map_err(|e| Error::io(file, e))?;
        for mut step in serde_json::from_str::<Vec<serde_json::Map<String, Value>>>(&text)? {
            let op = step.remove("op").unwrap_or_default();
            let op = op.as_str().unwrap_or("").to_string();
            match s.call(&op, Value::Object(step)) {
                Ok(r) => r.warnings.iter().for_each(|w| println!("{op}: note: {w}")),
                Err(e) => println!("{op} FAILED: {e}"),
            }
        }
    }
    std::fs::create_dir_all(&a[1]).map_err(|e| Error::io(&a[1], e))?;
    let (range, step) = a.get(2).filter(|r| r.contains("..")).map_or(("1..1", 1.0), |r| r.split_once(':').map_or((r.as_str(), 1.0), |(r, s)| (r, s.parse().unwrap())));
    let (from, to): (f32, f32) = range.split_once("..").map(|(a, b)| (a.parse().unwrap(), b.parse().unwrap())).unwrap();
    let again = flag("--measure").map_or(1, |i| a[i + 1].parse().unwrap());
    let reference: Option<u32> = flag("--reference").map(|i| a[i + 1].parse().unwrap());
    let mut last: Option<image::RgbaImage> = None;
    // the two frames before
    let mut film: Vec<image::RgbaImage> = vec![];
    let (mut wobble, mut worst, mut counted) = (0f64, 0f64, 0);
    let mut frame = from;
    while frame <= to {
        for _ in 0..again {
            let doc = s.doc.clone();
            let t = Instant::now();
            let scene = s.eval_render(&doc, frame);
            let eval = t.elapsed().as_secs_f32() * 1e3;
            let r = s.renderer()?;
            let t = Instant::now();
            r.sync(&scene)?;
            let sync = t.elapsed().as_secs_f32() * 1e3;
            let t = Instant::now();
            let mut set = scene.scene.render.clone();
            if let Some(n) = reference {
                (set.samples, set.use_denoising, set.use_adaptive_sampling) = (n, false, false);
            }
            r.trace(&View::of(&scene)?, &set, &mut |_| true)?;
            let render = t.elapsed().as_secs_f32() * 1e3;
            r.warnings().iter().for_each(|w| println!("  note: {w}"));
            let t = Instant::now();
            let (p, stats) = r.develop(&scene.scene, frame)?;
            let finish = t.elapsed().as_secs_f32() * 1e3;
            let (trace, denoise, samples, device) = (stats.trace_ms, stats.denoise_ms, stats.samples, stats.device);
            let diff = last.as_ref().map(|l| l.iter().zip(p.iter()).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / l.len() as f64 * 4.0 / 3.0);
            println!("frame {frame}: eval {eval:.1}  sync {sync:.1}  render {render:.1} (trace {trace:.1}, denoise {denoise:.1}, {samples:.2} samples)  finish {finish:.1} ms{}  {device}", diff.map_or(String::new(), |d| format!("  changed {d:.4}/255")));
            last = Some(p);
        }
        // Steady motion changes a pixel steadily. What goes up and comes down again within three frames
        // flickers: the second difference, per pixel.
        film.push(last.clone().unwrap());
        if film.len() == 3 {
            let mut all: Vec<f32> = film[0].pixels().zip(film[1].pixels()).zip(film[2].pixels()).map(|((a, b), c)| (0..3).map(|k| (a[k] as f32 + c[k] as f32 - 2.0 * b[k] as f32).abs() * 0.5).fold(0.0, f32::max)).collect();
            wobble += all.iter().map(|x| *x as f64).sum::<f64>() / all.len() as f64;
            let k = all.len() * 99 / 100;
            worst += *all.select_nth_unstable_by(k, f32::total_cmp).1 as f64;
            counted += 1;
            film.remove(0);
        }
        let path = format!("{}/{:04}.png", a[1], frame);
        last.as_ref().unwrap().save(&path).unwrap();
        frame += step;
    }
    if counted > 0 {
        println!("flicker: {:.3}/255 on average, {:.1}/255 in the worst hundredth of the picture", wobble / counted as f64, worst / counted as f64);
    }
    Ok(())
}
