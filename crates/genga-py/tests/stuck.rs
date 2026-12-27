//! In a file of its own, because the thread that is left behind disturbs other interpreters.
use genga_ops::Session;
use genga_py::Python;
use std::time::{Duration, Instant};

#[test]
fn one_endless_call_is_given_up() {
    let (mut s, mut py) = (Session::new(), Python::new());
    py.time_limit = Some(Duration::from_millis(500));
    let t = Instant::now();
    let o = py.run(&mut s, "import bpy\nbpy.context.object.name = 'Changed'\nsum(range(10**13))", None, &[]);
    assert!(o.error.unwrap().contains("ran longer than 0.5 seconds"));
    assert!(t.elapsed() < Duration::from_secs(8), "{:?}", t.elapsed());
    assert!(s.doc.objects.contains_key("Cube"));
    // a new interpreter takes over
    let o = py.run(&mut s, "import bpy, gc\ngc.collect()\nbpy.data.objects[0].name", None, &[]);
    assert_eq!(o.value.as_deref(), Some("'Camera'"), "{:?}", o.error);
}
