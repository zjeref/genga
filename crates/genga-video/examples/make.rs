//! All built-in sounds and moods as files: `make <folder> [name part]`
fn main() {
    let a: Vec<String> = std::env::args().collect();
    std::fs::create_dir_all(&a[1]).unwrap();
    for k in genga_video::SOUNDS.iter().filter(|k| a.get(2).is_none_or(|n| k.name.contains(&**n))) {
        let t = std::time::Instant::now();
        let s = genga_video::make_sound(k.name, None, 1.0, 1).unwrap();
        let ms = t.elapsed().as_millis();
        println!("{:10} {:5.2} s {:6.1} LUFS {ms} ms", k.name, s.seconds(), genga_video::loudness(&s).unwrap_or(-99.0));
        s.save_wav(format!("{}/{}.wav", a[1], k.name)).unwrap();
    }
    for m in genga_video::MOODS.iter().filter(|m| a.get(2).is_none_or(|n| m.name.contains(&**n))) {
        let t = std::time::Instant::now();
        let s = genga_video::music(m.name, &genga_video::MusicOptions { seconds: 40.0, ..Default::default() }).unwrap();
        println!("{:10} {:.0} bpm, {}, {} bars: {}, {} ms", m.name, s.bpm, s.key, s.bars.len(), s.chords.join(" "), t.elapsed().as_millis());
        s.audio.save_wav(format!("{}/music-{}.wav", a[1], m.name)).unwrap();
    }
}
