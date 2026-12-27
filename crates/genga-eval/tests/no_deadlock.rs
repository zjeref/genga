//! Many objects that share one mesh with shape keys, evaluated in parallel for the first time: the shared
//! table must not be built while its lock is held (that froze the whole program once). It only happens when
//! some threads have nothing left to do and help building the table, hence the other, quick objects.
use genga_core::{Primitive, *};
use genga_eval::{Evaluator, Quality};
use std::{sync::mpsc, time::Duration};

#[test]
fn many_objects_with_one_shape_key_mesh() {
    let (done, wait) = mpsc::channel();
    std::thread::spawn(move || {
        let mut shared = Primitive::UvSphere { segments: 96, rings: 48, radius: 1.0 }.build();
        let base = shared.positions.clone();
        for k in 0..40 {
            let positions: Vec<Vec3> = base.iter().map(|p| *p * (1.0 + 0.1 * k as f32)).collect();
            shared.shape_keys.push(ShapeKey { name: format!("k{k}"), positions: positions.into() });
        }
        for round in 0..100 {
            let mut d = Doc::empty();
            d.add_mesh("Shared", shared.clone());
            let n = 12 + round % 50 * 2;
            for i in 0..n {
                let mut o = Object::new(ObjectData::Mesh("Shared".into()));
                o.shape_keys.insert("k3".into(), 0.001 * (i + 1) as f32);
                d.add_object(&format!("o{i}"), o);
                d.add_mesh(&format!("quick{i}"), Primitive::Cube { size: 1.0 }.build());
                d.add_object(&format!("quick{i}"), Object::new(ObjectData::Mesh(format!("quick{i}"))));
            }
            let s = Evaluator::new().eval(&d, 1.0, Quality::Render);
            assert_eq!(s.objects.len(), 2 * n);
        }
        let _ = done.send(());
    });
    match wait.recv_timeout(Duration::from_secs(60)) {
        Ok(()) => {}
        Err(mpsc::RecvTimeoutError::Timeout) => panic!("the evaluator hangs"),
        Err(e) => panic!("{e}"),
    }
}
