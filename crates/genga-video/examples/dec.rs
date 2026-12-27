use genga_video::*;
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut m = Movie::open(&a[0]).unwrap();
    println!("{:?}", m.info());
    let fps = m.info().fps as f64;
    for k in a[1].split(',') {
        let k: f64 = k.parse().unwrap();
        let p = m.at((k + 0.5) / fps).unwrap();
        println!("{k}: {:?} {:?}", p.get_pixel(20, 15), p.get_pixel(300, 230));
    }
}
