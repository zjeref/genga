//! Broken files must give errors, not crashes: `fuzz <folder with films and sounds> [rounds]`
use genga_video::{Audio, Movie, subtitles};
use std::{panic, time::Instant};
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let rounds: u32 = a.get(1).and_then(|v| v.parse().ok()).unwrap_or(200);
    let mut seed = 12345u64;
    let mut rnd = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    let tmp = std::env::temp_dir().join(format!("genga-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    for f in std::fs::read_dir(&a[0]).unwrap().map(|f| f.unwrap().path()).filter(|p| p.is_file()) {
        let bytes = std::fs::read(&f).unwrap();
        let (mut ok, mut bad, mut worst) = (0, 0, 0.0f32);
        for r in 0..rounds {
            let mut b = bytes.clone();
            match r % 4 {
                0 => b.truncate(rnd() as usize % b.len()),
                k => for _ in 0..1 + rnd() % 20 {
                    // near the start or the end, where the indexes are
                    let n = b.len();
                    let near = n.min(3000);
                    let at = match k { 1 => rnd() as usize % near, 2 => n - 1 - rnd() as usize % near, _ => rnd() as usize % n };
                    b[at] = match rnd() % 4 { 0 => 0, 1 => 255, _ => rnd() as u8 };
                },
            }
            let p = tmp.join(format!("x.{}", f.extension().unwrap().to_string_lossy()));
            std::fs::write(&p, &b).unwrap();
            let t = Instant::now();
            let done = panic::catch_unwind(|| {
                let m = Movie::open(&p).and_then(|mut m| { m.at(0.3)?; m.at(0.1)?; m.at(9.0) }).is_ok();
                let s = Audio::load(&p).is_ok();
                subtitles::read(&b).ok();
                m || s
            });
            worst = worst.max(t.elapsed().as_secs_f32());
            match done {
                Ok(true) => ok += 1,
                Ok(false) => bad += 1,
                Err(_) => { std::fs::copy(&p, tmp.join(format!("crash-{r}-{}", f.file_name().unwrap().to_string_lossy()))).unwrap(); println!("CRASH {} round {r}", f.display()); }
            }
        }
        println!("{:24} {ok} read, {bad} refused, longest {worst:.2} s", f.file_name().unwrap().to_string_lossy());
    }
}
