//! A .blend file with wrong numbers in it must not use up the memory of the computer.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};

struct Counting;
static NOW: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        PEAK.fetch_max(NOW.fetch_add(l.size(), Relaxed) + l.size(), Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        NOW.fetch_sub(l.size(), Relaxed);
        unsafe { System.dealloc(p, l) }
    }
}
#[global_allocator]
static MEMORY: Counting = Counting;

static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Highest use of memory while reading these bytes, and what came out.
fn read(name: &str, bytes: &[u8]) -> (usize, Option<genga_io::Imported>) {
    let _alone = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let path = std::env::temp_dir().join(format!("genga-{}-{name}.blend", std::process::id()));
    std::fs::write(&path, bytes).unwrap();
    let before = NOW.load(Relaxed);
    PEAK.store(before, Relaxed);
    let r = genga_io::import(&path, &Default::default());
    let peak = PEAK.load(Relaxed).saturating_sub(before);
    std::fs::remove_file(&path).ok();
    (peak, r.ok())
}

#[test]
fn counts_far_too_large() {
    let f = genga_io::blend::file::File::parse(include_bytes!("../src/blend/sample.blend").to_vec()).unwrap();
    let (bytes, numbers) = f.whole_numbers();
    let (good, r) = read("good", bytes);
    assert!(r.unwrap().warnings.is_empty());
    let most = good + (300 << 20);

    let is_count = |n: &str| ["tot", "num", "count", "len", "size", "level", "lvl", "res", "step", "iter", "seg", "pnts", "order", "gen_", "sch", "layers"].iter().any(|w| n.rsplit('.').next().unwrap().to_lowercase().contains(w));
    let counts: Vec<_> = numbers.into_iter().filter(|(n, _)| is_count(n)).collect();
    assert!(counts.len() > 300, "only {} counts found", counts.len());
    let huge = |bytes: &mut [u8], at: &std::ops::Range<usize>| {
        let n = at.len();
        bytes[at.clone()].copy_from_slice(&i64::MAX.to_le_bytes()[..n]);
        bytes[at.end - 1] = 0x7f;
    };
    // one at a time...
    for (i, (name, at)) in counts.iter().enumerate() {
        let mut b = bytes.to_vec();
        huge(&mut b, at);
        let (peak, r) = read("one", &b);
        assert!(peak < most, "number {i}, {name}: {} MB", peak >> 20);
        // ...and what it creates later is limited too
        for (n, o) in r.iter().flat_map(|r| &r.doc.objects) {
            for m in &o.modifiers {
                match m.kind {
                    genga_core::ModifierKind::Array { count, .. } => assert!(count < 1_000_000, "{n}: {count} copies"),
                    genga_core::ModifierKind::Subsurf { levels, render_levels, .. } => assert!(levels.max(render_levels) <= 9, "{n}: {levels} levels"),
                    _ => {}
                }
            }
        }
    }
    // ...and all at once
    let mut b = bytes.to_vec();
    counts.iter().for_each(|(_, at)| huge(&mut b, at));
    let (peak, _) = read("all", &b);
    println!("a good file takes {} MB", good >> 20);
    assert!(peak < most, "all together: {} MB", peak >> 20);
}

#[test]
fn a_small_file_that_unpacks_to_a_huge_one() {
    use std::io::Write;
    let mut z = flate2::write::GzEncoder::new(vec![], flate2::Compression::best());
    z.write_all(b"BLENDER-v293").unwrap();
    let nothing = vec![0; 1 << 20];
    (0..512).for_each(|_| z.write_all(&nothing).unwrap());
    let (peak, r) = read("bomb", &z.finish().unwrap());
    assert!(r.is_none() && peak < 400 << 20, "{} MB", peak >> 20);
}
