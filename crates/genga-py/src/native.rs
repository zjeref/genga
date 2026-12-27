//! The `_genga` module of the interpreter: every function of [`crate::host::table`] as a Python
//! function, with Python values converted on the way in and out.

use crate::host::{Host, Val};
use genga_core::{Value, json};
use rustpython_vm as vm;
use std::{cell::RefCell, sync::{Arc, Mutex}};
use vm::{
    AsObject, PyObjectRef, PyRef, PyResult, VirtualMachine,
    builtins::{PyDict, PyFloat, PyInt, PyList, PyModule, PyStr, PyTuple},
    function::FuncArgs,
};

thread_local! {
    /// The host of the script running on this thread.
    pub static HOST: RefCell<Host> = RefCell::new(Host::default());
    pub static GATE: RefCell<Option<Arc<Mutex<bool>>>> = const { RefCell::new(None) };
}
/// Do something with the session; `None` when the run was given up meanwhile.
pub fn with_gate<R>(f: impl FnOnce() -> R) -> Option<R> {
    let gate = GATE.with(|g| g.borrow().clone())?;
    let open = gate.lock().unwrap_or_else(|e| e.into_inner());
    open.then(f)
}

fn float(o: &PyObjectRef, vm: &VirtualMachine) -> Option<f64> {
    if let Some(f) = o.downcast_ref_if_exact::<PyFloat>(vm) {
        return Some(f.to_f64());
    }
    o.downcast_ref::<PyInt>().map(|i| i.try_to_primitive::<i64>(vm).unwrap_or(0) as f64)
}
/// The items of a list or tuple.
fn with_items<R>(o: &PyObjectRef, f: impl FnOnce(&[PyObjectRef]) -> R) -> Option<R> {
    if let Some(l) = o.downcast_ref::<PyList>() {
        Some(f(&l.borrow_vec()))
    } else {
        o.downcast_ref::<PyTuple>().map(|t| f(t.as_slice()))
    }
}
/// What a value looks like from the outside: mathutils types give their numbers, proxies their name.
fn unwrap(o: &PyObjectRef, vm: &VirtualMachine) -> PyResult<Option<PyObjectRef>> {
    for attr in ["_v", "_m", "_n"] {
        if let Some(v) = vm.get_attribute_opt(o, attr)? {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

/// Python -> plain data.
fn to_value(o: &PyObjectRef, vm: &VirtualMachine, depth: u32) -> PyResult<Value> {
    if depth > 64 {
        return Err(vm.new_value_error("this value is nested too deeply (does it contain itself?)"));
    }
    if vm.is_none(o) {
        return Ok(Value::Null);
    }
    if let Some(s) = o.downcast_ref::<PyStr>() {
        return Ok(Value::String(s.to_string_lossy().into_owned()));
    }
    if let Some(f) = o.downcast_ref::<PyFloat>() {
        let f = f.to_f64();
        if !f.is_finite() {
            return Err(vm.new_value_error(format!("{f} is not a usable number")));
        }
        return Ok(json!(f));
    }
    if let Some(i) = o.downcast_ref::<PyInt>() {
        if o.class().is(vm.ctx.types.bool_type) {
            return Ok(Value::Bool(i.try_to_primitive::<i64>(vm)? != 0));
        }
        return Ok(json!(i.try_to_primitive::<i64>(vm)?));
    }
    if let Some(r) = with_items(o, |l| l.iter().map(|x| to_value(x, vm, depth + 1)).collect::<PyResult<Vec<_>>>()) {
        return Ok(Value::Array(r?));
    }
    if let Some(d) = o.downcast_ref::<PyDict>() {
        let mut m = genga_core::Value::Object(Default::default());
        for (k, v) in d.to_owned() {
            m[k.str(vm)?.to_string_lossy().as_ref()] = to_value(&v, vm, depth + 1)?;
        }
        return Ok(m);
    }
    if let Some(v) = unwrap(o, vm)? {
        return to_value(&v, vm, depth + 1);
    }
    // sets, ranges, generators, arrays
    match vm.extract_elements_with(o, |x| to_value(&x, vm, depth + 1)) {
        Ok(v) => Ok(Value::Array(v)),
        Err(_) => Err(vm.new_type_error(format!("cannot use a {} here", o.class().name()))),
    }
}

/// Append all numbers in nested sequences; `sizes` gets the length of every inner sequence.
fn flatten(o: &PyObjectRef, vm: &VirtualMachine, out: &mut impl FnMut(f64), sizes: &mut Option<Vec<i64>>, depth: u32) -> PyResult<usize> {
    if let Some(f) = float(o, vm) {
        out(f);
        return Ok(1);
    }
    if depth > 8 {
        return Err(vm.new_type_error("expected numbers, got deeply nested lists"));
    }
    let mut each = |l: &[PyObjectRef]| -> PyResult<usize> {
        let mut n = 0;
        for x in l {
            n += flatten(x, vm, out, sizes, depth + 1)?;
        }
        Ok(n)
    };
    let n = if let Some(r) = with_items(o, &mut each) {
        r?
    } else if let Some(v) = unwrap(o, vm)? {
        return flatten(&v, vm, out, sizes, depth);
    } else {
        let l: Vec<PyObjectRef> = vm.extract_elements_with(o, Ok).map_err(|_| vm.new_type_error(format!("expected numbers, got {}", o.class().name())))?;
        each(&l)?
    };
    if depth == 1 {
        if let Some(s) = sizes {
            s.push(n as i64);
        }
    }
    Ok(n)
}
fn floats(o: &PyObjectRef, vm: &VirtualMachine) -> PyResult<Val> {
    let mut v = vec![];
    flatten(o, vm, &mut |f| v.push(f as f32), &mut None, 0)?;
    Ok(Val::F(v))
}
fn ints(o: &PyObjectRef, vm: &VirtualMachine, sizes: &mut Option<Vec<i64>>) -> PyResult<Val> {
    let mut v = vec![];
    flatten(o, vm, &mut |f| v.push(f as i64), sizes, 0)?;
    Ok(Val::I(v))
}

/// Arguments of a call; mesh data in bulk skips the detour through JSON.
fn arguments(name: &str, a: Vec<PyObjectRef>, vm: &VirtualMachine) -> PyResult<Vec<Val>> {
    let plain = |o: &PyObjectRef| -> PyResult<Val> {
        let long = with_items(o, |l| l.len() > 64 && l.iter().all(|x| x.downcast_ref_if_exact::<PyFloat>(vm).is_some())).unwrap_or(false);
        if long { floats(o, vm) } else { to_value(o, vm, 0).map(Val::J) }
    };
    match (name, a.len()) {
        // name, vertices, edges, faces -> flat arrays and the size of every face
        ("mesh_pydata", 4) => {
            let mut sizes = Some(vec![]);
            Ok(vec![plain(&a[0])?, floats(&a[1], vm)?, ints(&a[2], vm, &mut None)?, ints(&a[3], vm, &mut sizes)?, Val::I(sizes.unwrap())])
        }
        ("bvh_new" | "mesh_normals", 2) => {
            let mut sizes = Some(vec![]);
            Ok(vec![floats(&a[0], vm)?, ints(&a[1], vm, &mut sizes)?, Val::I(sizes.unwrap())])
        }
        ("mesh_write", 3) => Ok(vec![plain(&a[0])?, plain(&a[1])?, floats(&a[2], vm)?]),
        ("png", 5) => Ok(vec![plain(&a[0])?, plain(&a[1])?, plain(&a[2])?, floats(&a[3], vm)?, plain(&a[4])?]),
        ("weight_add" | "weight_remove", 3..) => a.iter().enumerate().map(|(i, x)| if i == 2 { ints(x, vm, &mut None) } else { plain(x) }).collect(),
        _ => a.iter().map(plain).collect(),
    }
}

/// Plain data -> Python.
fn from_value(v: &Value, vm: &VirtualMachine) -> PyObjectRef {
    match v {
        Value::Null => vm.ctx.none(),
        Value::Bool(b) => vm.ctx.new_bool(*b).into(),
        Value::Number(n) => match n.as_i64() {
            Some(i) => vm.ctx.new_int(i).into(),
            None => vm.ctx.new_float(n.as_f64().unwrap_or(0.0)).into(),
        },
        Value::String(s) => vm.ctx.new_str(s.as_str()).into(),
        Value::Array(a) => vm.ctx.new_list(a.iter().map(|x| from_value(x, vm)).collect()).into(),
        Value::Object(m) => {
            let d = vm.ctx.new_dict();
            for (k, v) in m {
                let _ = d.set_item(k.as_str(), from_value(v, vm), vm);
            }
            d.into()
        }
    }
}
fn result(v: Val, vm: &VirtualMachine) -> PyObjectRef {
    match v {
        Val::J(v) => from_value(&v, vm),
        Val::F(v) => vm.ctx.new_list(v.into_iter().map(|x| vm.ctx.new_float(x as f64).into()).collect()).into(),
        Val::I(v) => vm.ctx.new_list(v.into_iter().map(|x| vm.ctx.new_int(x).into()).collect()).into(),
    }
}

fn run(name: &'static str, args: FuncArgs, vm: &VirtualMachine) -> PyResult {
    let a = arguments(name, args.args, vm)?;
    let r = HOST.with(|h| match h.try_borrow_mut() {
        Ok(mut h) => with_gate(|| h.call(name, &a).map_err(|e| e.to_string())),
        Err(_) => Some(Err("Genga is busy with another call".into())),
    });
    let Some(r) = r else { return Err(vm.new_exception_msg(vm.ctx.exceptions.keyboard_interrupt.to_owned(), "the script was stopped".into())) };
    r.map(|v| result(v, vm)).map_err(|e| vm.new_runtime_error(e))
}

/// Compile a script so that running it gives the value of its last expression.
fn compile(source: vm::builtins::PyStrRef, path: vm::builtins::PyStrRef, vm: &VirtualMachine) -> PyResult<PyRef<vm::builtins::PyCode>> {
    let s = source.to_string_lossy();
    vm.compile(&s, vm::compiler::Mode::BlockExpr, path.to_string_lossy().into_owned()).map_err(|e| e.into_pyexception(vm, Some(&s)))
}

macro_rules! names {
    ($($n:literal)*) => {
        /// The functions scripts can reach, in the order of the module's dictionary.
        #[cfg(test)]
        pub const NAMES: &[&str] = &[$($n),*];
        fn fill(d: &vm::builtins::PyDictRef, vm: &VirtualMachine) -> PyResult<()> {
            $( d.set_item($n, vm.new_function($n, |a: FuncArgs, vm: &VirtualMachine| run($n, a, vm)).into(), vm)?; )*
            Ok(())
        }
    };
}
names! {
    "print" "names" "count" "has" "get" "find" "set" "len" "keys" "list_insert" "list_remove" "list_move" "map_set" "map_rename" "new" "copy" "rename" "remove" "orphans"
    "users" "call" "ops" "op_help" "op_search" "defaults" "path" "file" "file_names" "file_take" "png" "pixels" "image_save"
    "world" "set_world" "basis" "set_basis" "parent_inverse" "bone_matrix" "pose_bones" "refresh" "curve_picked" "set_data" "bones" "bounds" "selection" "active" "mode" "set_active" "select" "selected" "select_set" "select_bones" "children"
    "collections_of" "link" "unlink" "ray" "near" "scene_ray"
    "frame" "key" "unkey" "numbers" "fcurves" "fcurve_new" "fcurve_remove" "fcurve_get" "fcurve_set" "fcurve_eval" "fcurve_update" "keys_len" "keys_co" "keys_set_co" "keys_add"
    "keys_insert" "keys_remove" "key_get" "key_set"
    "node_defs" "nodes" "node_new" "node_remove" "nodes_clear" "node_rename" "node_get" "node_set" "socket_get" "socket_set" "links" "link_new" "link_remove"
    "mesh_counts" "mesh_read" "mesh_at" "mesh_write" "mesh_put" "mesh_pydata" "mesh_shape" "mesh_clear" "mesh_assign" "mesh_check" "mesh_transform" "mesh_flip" "mesh_bevel" "mesh_smooth" "mesh_tris" "mesh_normals"
    "mesh_eval" "mesh_new_temp" "mesh_free" "mesh_keep" "layers" "layer_info" "layer_new" "layer_remove" "layer_rename" "weight_add" "weight_remove" "weights_of" "weights_in"
    "weights_all" "weights_put" "bvh_new" "bvh_mesh" "bvh_object" "bvh_free" "bvh_ray" "bvh_near" "bvh_range" "bvh_overlap" "noise" "noise_fractal" "noise_cell" "noise_voronoi"
}

/// Make the module and register it.
pub fn install(vm: &VirtualMachine) -> PyResult<PyRef<PyModule>> {
    let d = vm.ctx.new_dict();
    fill(&d, vm)?;
    d.set_item("compile", vm.new_function("compile", compile).into(), vm)?;
    d.set_item("local", vm.ctx.new_bool(true).into(), vm)?;
    let m = vm.new_module("_genga", d, None);
    vm.sys_module.get_attr("modules", vm)?.set_item("_genga", m.clone().into(), vm)?;
    Ok(m)
}

#[cfg(test)]
mod tests {
    /// A misspelt host function would only show when a script reaches that line.
    #[test]
    fn shim_calls_what_exists() {
        fn walk(dir: &std::path::Path, f: &mut impl FnMut(&str, &str)) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, f);
                } else if p.extension().is_some_and(|x| x == "py") {
                    f(p.to_str().unwrap(), &std::fs::read_to_string(&p).unwrap());
                }
            }
        }
        let mut bad = vec![];
        walk(concat!(env!("CARGO_MANIFEST_DIR"), "/python").as_ref(), &mut |file, text| {
            for (i, _) in text.match_indices("K.").filter(|(i, _)| !text[..*i].ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '.')) {
                let n: String = text[i + 2..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                if !n.is_empty() && !super::NAMES.contains(&&*n) && !["compile", "local"].contains(&&*n) {
                    bad.push(format!("{file}: K.{n}"));
                }
            }
        });
        assert!(bad.is_empty(), "{bad:#?}");
    }
}
