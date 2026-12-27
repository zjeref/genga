//! Looks into a .blend file: `blend file.blend [Struct ...]`; `@CODE` prints the first block of that kind.
use genga_io::blend::file::File;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let t = std::time::Instant::now();
    let f = File::parse(std::fs::read(&args[0]).unwrap()).unwrap();
    println!("version {}, {} blocks, {:.3} s", f.version, f.blocks.len(), t.elapsed().as_secs_f32());
    for a in &args[1..] {
        if let Some(code) = a.strip_prefix('@') {
            for b in f.blocks.iter().filter(|b| b.code.starts_with(code.as_bytes())).take(40) {
                if let Some(x) = f.open(b) {
                    println!("{} {} {}", a, x.kind(), x.sub("id").text("name"));
                }
            }
        } else if let Some(out) = a.strip_prefix("json=") {
            // all datablocks, one at a time
            use std::io::Write;
            let mut w = std::io::BufWriter::new(std::fs::File::create(out).unwrap());
            let mut comma = "{";
            for x in f.blocks.iter().filter(|b| b.code[2..] == [0, 0]).filter_map(|b| f.open(b)) {
                let name = serde_json::to_string(&x.sub("id").text("name")).unwrap();
                write!(w, "{comma}{name}: {}", x.json(4, &mut 100_000)).unwrap();
                comma = ",\n";
            }
            writeln!(w, "}}").unwrap();
        } else {
            println!("{a}: {}\n", f.describe(a));
        }
    }
}
