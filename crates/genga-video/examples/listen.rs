//! What Genga hears in a sound file: `listen <file>...`
fn main() {
    for p in std::env::args().skip(1) {
        let a = genga_video::Audio::load(&p).unwrap();
        let t = std::time::Instant::now();
        let r = genga_video::analyze(&a);
        println!("{p}: {:.1} s, {:?} LUFS, peak {:.2}, {:?} bpm, {} beats, {} hits, in {:.2} s", r.seconds, r.loudness, r.peak, r.tempo, r.beats.len(), r.hits.len(), t.elapsed().as_secs_f32());
        println!("  beats {:.3?}\n  bars {:.2?}\n  silence {:.2?}\n  speech {:.2?}\n  hits {:.3?}", &r.beats[..r.beats.len().min(12)], &r.bars[..r.bars.len().min(6)], r.silence, r.speech, &r.hits[..r.hits.len().min(12)]);
    }
}
