//! Compares versions of the renderer while tuning it. Every version runs in a program of its own (one
//! program only ever loads one set of kernels), one after the other, and they take turns: a card that
//! gets warm or is used by others then treats all alike.
//! With --noise also how grainy the pictures are, and the time for equally good ones against the first.
//! `tune --kernels DIR,DIR [--file scenes.json] [--only still] [--engine PATH] [--samples 4] [--rounds 3] [--device OPTIX]`
//! Each DIR is a `GENGA_KERNEL_OUT` of tools/build-kernel.sh, or `PROGRAM@DIR` with an older build of
//! this program (DIR may be empty: the kernels inside the program). `NAME=VALUE;DIR` sets a variable.
#[path = "common/mod.rs"]
mod common;
use common::load;
use genga_core::{Device, Engine, EvalScene, RenderSettings};
use genga_render::*;
use serde_json::Value as Json;
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn option(name: &str) -> Option<String> {
    let mut a = std::env::args().skip_while(|a| a != name);
    a.next().and(a.next())
}
/// How much two pictures with different random numbers differ, relative to their brightness, and that.
fn noise(r: &mut Renderer, view: &View, set: &RenderSettings) -> Result<(f32, f32)> {
    let view = View { width: view.width / 2, height: view.height / 2, ..view.clone() };
    let mut shot = |seed| r.render(&view, &RenderSettings { samples: 64, preview_samples: 64, seed, ..set.clone() }, &mut |_| true);
    let (a, b) = (shot(11)?, shot(12)?);
    let (mut e, mut sum) = (vec![], 0.0);
    for (a, b) in a.color.iter().zip(&b.color) {
        let one = |k: usize| (a[k] - b[k]).powi(2) * 0.5 / ((0.5 * (a[k] + b[k])).powi(2) + 0.01);
        e.push((one(0) + one(1) + one(2)) / 3.0);
        sum += (a[0] + a[1] + a[2] + b[0] + b[1] + b[2]) as f64 / 6.0;
    }
    // the few fireflies are another matter
    e.sort_by(f32::total_cmp);
    let n = e.len() - e.len() / 1000;
    Ok(((e[..n].iter().map(|x| *x as f64).sum::<f64>() / n as f64).sqrt() as f32, (sum / e.len() as f64) as f32))
}
/// A version: measures one scene, prints milliseconds per sample of a few pictures.
fn measure(scene: &Json) -> Result<()> {
    let size: Vec<u32> = option("--size").unwrap_or("1920x1080".into()).split('x').map(|v| v.parse().unwrap()).collect();
    let samples = option("--samples").map_or(4, |s| s.parse().unwrap());
    let device: Device = serde_json::from_value(Json::String(option("--device").unwrap_or("OPTIX".into())))?;
    let engine: Engine = serde_json::from_value(Json::String(option("--engine").unwrap_or("PATH".into())))?;
    let mut r = Renderer::new(device)?;
    let scene: EvalScene = load(scene, None)?.0;
    let view = View { width: size[0], height: size[1], ..View::of(&scene)? };
    let set = RenderSettings { engine, samples, preview_samples: samples, use_adaptive_sampling: false, ..scene.scene.render.clone() };
    r.sync(&scene)?;
    if std::env::args().any(|a| a == "--noise") {
        let (e, mean) = noise(&mut r, &view, &set)?;
        println!("{e} {mean}");
        return Ok(());
    }
    if std::env::args().any(|a| a == "--race") {
        // everything a picture costs once the program runs: scene onto the card, 64 samples, picture back
        let samples = if option("--samples").is_some() { samples } else { 64 };
        for _ in 0..4 {
            let start = std::time::Instant::now();
            let mut r = Renderer::new(device)?;
            r.sync(&scene)?;
            let f = r.render(&view, &RenderSettings { samples, use_denoising: false, ..set.clone() }, &mut |_| true)?;
            print!("{:.2} (trace {:.2}) ", start.elapsed().as_secs_f32(), f.stats.trace_ms * 1e-3);
        }
        println!();
        return Ok(());
    }
    // the first ones find out how much fits into a launch
    for k in 0..8 {
        let s = r.render(&view, &set, &mut |_| true)?.stats;
        if k >= 3 {
            print!("{} ", s.trace_ms / s.samples);
            log::info!("{:.1} rays per sample", s.rays as f32 / (s.samples * (size[0] * size[1]) as f32));
        }
    }
    println!();
    Ok(())
}
fn sorted(mut t: Vec<f32>) -> Vec<f32> {
    t.sort_by(f32::total_cmp);
    t
}
fn main() -> Result<()> {
    common::show_log();
    let file = option("--file").unwrap_or(format!("{}/../../tools/compare/scenes/speed.json", env!("CARGO_MANIFEST_DIR")));
    let all: Json = serde_json::from_str(&std::fs::read_to_string(file)?)?;
    let scenes = all.as_object().ok_or("a scene file is an object of scenes")?;
    if let Some(name) = option("--measure") {
        return measure(&scenes[&name]);
    }
    let rounds: usize = option("--rounds").map_or(3, |r| r.parse().unwrap());
    let names: Vec<String> = option("--kernels").ok_or("--kernels DIR,DIR")?.split(',').map(|s| s.to_string()).collect();
    // one program after the other: together they would need too much memory
    let run = |version: &str, scene: &str, noise: bool| -> Result<Vec<f32>> {
        let own = std::env::current_exe()?.to_string_lossy().to_string();
        let (set, n) = version.split_once(';').unwrap_or(("", version));
        let (program, dir) = n.split_once('@').unwrap_or((&own, n));
        let mut c = Command::new(program);
        c.args(["--measure", scene]).args(std::env::args().skip(1).filter(|a| noise || a != "--noise"));
        if !dir.is_empty() {
            c.env("GENGA_KERNEL_DIR", dir);
        }
        if let Some((k, v)) = set.split_once('=') {
            c.env(k, v);
        }
        let out = String::from_utf8(c.stderr(Stdio::inherit()).output()?.stdout)?;
        let v: Vec<f32> = out.split_whitespace().filter_map(|v| v.parse().ok()).collect();
        if v.is_empty() { Err(format!("{version} gave no numbers for {scene}: {out}").into()) } else { Ok(v) }
    };
    let short = |k: &String| {
        let value = k.split_once('=').map_or("", |s| s.1.split(';').next().unwrap());
        format!("{value}{}", k.trim_end_matches('@').rsplit('/').next().unwrap())
    };
    let row = |what: &str, v: &[f32], digits: usize| println!("{what:<16}{}", v.iter().map(|x| format!("{x:>12.digits$}")).collect::<String>());
    println!("{:<16}{}", "ms per sample", names.iter().map(|k| format!("{:>12}", short(k))).collect::<String>());
    for name in scenes.keys() {
        if option("--only").is_some_and(|o| !o.split(',').any(|o| o == name)) {
            continue;
        }
        let mut times = vec![vec![]; names.len()];
        let mut middles = vec![vec![]; names.len()];
        for _ in 0..rounds {
            for (k, n) in names.iter().enumerate() {
                let t = sorted(run(n, name, false)?);
                middles[k].push(t[t.len() / 2]);
                times[k].extend(t);
            }
        }
        let of = |f: &dyn Fn(Vec<f32>) -> f32| times.iter().map(|t| f(sorted(t.clone()))).collect::<Vec<f32>>();
        row(name, &of(&|t| t[t.len() / 2]), 2);
        row("  fastest", &of(&|t| t[0]), 2);
        row("  slowest", &of(&|t| t[t.len() - 1]), 2);
        // against the first one, round by round
        let ratios: Vec<Vec<f32>> = middles.iter().map(|t| sorted(t.iter().zip(&middles[0]).map(|(a, b)| a / b).collect())).collect();
        let ratio: Vec<f32> = ratios.iter().map(|r| r[r.len() / 2]).collect();
        row("  ratio", &ratio, 3);
        row("   from", &ratios.iter().map(|r| r[0]).collect::<Vec<_>>(), 3);
        row("   to", &ratios.iter().map(|r| r[r.len() - 1]).collect::<Vec<_>>(), 3);
        if std::env::args().any(|a| a == "--noise") {
            let n = names.iter().map(|k| run(k, name, true)).collect::<Result<Vec<_>>>()?;
            row("  noise at 64", &n.iter().map(|n| n[0]).collect::<Vec<_>>(), 4);
            row("  brightness", &n.iter().map(|n| n[1]).collect::<Vec<_>>(), 4);
            row("  same noise", &n.iter().zip(&ratio).map(|(a, r)| r * (a[0] / n[0][0]).powi(2)).collect::<Vec<_>>(), 3);
        }
    }
    Ok(())
}
