use super::*;
use genga_kernel::shade::*;

mod every_node;
mod pictures;
mod sky_and_world;

type Tree = NodeTree;

fn scene(materials: Vec<(&str, Material)>) -> EvalScene {
    EvalScene { materials: materials.into_iter().map(|(n, m)| (n.to_string(), Arc::new(m))).collect(), ..Default::default() }
}
fn material(node_tree: Tree) -> Material {
    Material { node_tree, ..Default::default() }
}
/// A tree with an output node "Out" and these nodes and links.
fn tree(nodes: &[(&str, &str)], links: &[[&str; 4]]) -> Tree {
    let mut t = Tree::default();
    t.nodes.insert("Out".into(), Node::new("ShaderNodeOutputMaterial").unwrap());
    for (name, kind) in nodes {
        t.nodes.insert(name.to_string(), Node::new(kind).unwrap());
    }
    t.links = links.iter().map(|l| Link::from(LinkText(*l))).collect();
    t
}
struct LinkText<'a>([&'a str; 4]);
impl From<LinkText<'_>> for Link {
    fn from(l: LinkText) -> Link {
        let [a, b, c, d] = l.0.map(str::to_string);
        Link { from_node: a, from_socket: b, to_node: c, to_socket: d }
    }
}
fn set(t: &mut Tree, node: &str, input: &str, v: f32) {
    t.nodes[node].inputs.insert(input.into(), SocketValue::Float(v));
}
fn paint(t: &mut Tree, node: &str, input: &str, v: [f32; 3]) {
    t.nodes[node].inputs.insert(input.into(), SocketValue::Color([v[0], v[1], v[2], 1.0]));
}
fn choose(t: &mut Tree, node: &str, prop: &str, v: impl Into<Value>) {
    t.nodes[node].props.insert(prop.into(), v.into());
}
/// Compile one material; its set and warnings.
fn build(t: Tree) -> (ShaderSet, Vec<String>) {
    let mut s = ShaderSet::default();
    let w = s.update(&scene(vec![("M", material(t))]));
    (s, w)
}
fn shade(s: &ShaderSet, input: &ShadeInput) -> Closure {
    let host = s.on_host();
    unsafe { svm::surface(&host.programs(), s.materials[0].start, input, &NoProbe) }
}
fn passing(s: &ShaderSet, input: &ShadeInput) -> V3 {
    let host = s.on_host();
    s.materials[0].shadow.map_or(V3::ZERO, |p| unsafe { svm::transmittance(&host.programs(), p, input, &NoProbe) })
}
#[track_caller]
fn close(a: V3, b: [f32; 3], e: f32) {
    assert!((a.x - b[0]).abs() < e && (a.y - b[1]).abs() < e && (a.z - b[2]).abs() < e, "{a:?} is not {b:?}");
}

#[test]
fn default_material_is_a_constant_principled() {
    let (s, w) = build(Tree::principled());
    assert!(w.is_empty(), "{w:?}");
    let c = s.materials[0].constant.expect("nothing varies");
    assert_eq!((c.kind, c.alpha, c.ior, c.roughness, c.metallic), (CLOSURE_PRINCIPLED, 1.0, 1.5, 0.5, 0.0));
    close(c.color, [0.8, 0.8, 0.8], 1e-6);
    assert!(!s.materials[0].may_be_transparent && s.materials[0].emission == 0.0);
    // the program gives the same answer
    let p = shade(&s, &ShadeInput::NEUTRAL);
    assert_eq!((p.kind, p.color.x, p.sheen_roughness, p.coat_ior), (c.kind, c.color.x, c.sheen_roughness, c.coat_ior));
    // one more material than the scene has: for objects without one
    assert_eq!(s.materials.len(), 2);
}

#[test]
fn mix_shader_picks_a_side_with_the_right_probability() {
    let mut t = tree(
        &[("Mix", "ShaderNodeMixShader"), ("D", "ShaderNodeBsdfDiffuse"), ("G", "ShaderNodeBsdfGlossy")],
        &[["Mix", "Shader", "Out", "Surface"], ["D", "BSDF", "Mix", "Shader"], ["G", "BSDF", "Mix", "Shader_001"]],
    );
    set(&mut t, "Mix", "Fac", 0.3);
    let (s, w) = build(t);
    assert!(w.is_empty(), "{w:?}");
    let n = 1000;
    let glossy = (0..n).filter(|i| shade(&s, &ShadeInput { rnd: v2((*i as f32 + 0.5) / n as f32, 0.5), ..ShadeInput::NEUTRAL }).kind == CLOSURE_GLOSSY).count();
    assert_eq!(glossy, 300);
    let c = shade(&s, &ShadeInput::NEUTRAL);
    assert_eq!((c.weight.x, c.alpha), (1.0, 1.0));
}

#[test]
fn transparent_shader_becomes_alpha_and_emission_is_not_picked() {
    let mut t = tree(
        &[("Mix", "ShaderNodeMixShader"), ("T", "ShaderNodeBsdfTransparent"), ("Add", "ShaderNodeAddShader"), ("D", "ShaderNodeBsdfDiffuse"), ("E", "ShaderNodeEmission")],
        &[["Mix", "Shader", "Out", "Surface"], ["T", "BSDF", "Mix", "Shader"], ["Add", "Shader", "Mix", "Shader_001"], ["D", "BSDF", "Add", "Shader"], ["E", "Emission", "Add", "Shader_001"]],
    );
    set(&mut t, "Mix", "Fac", 0.25);
    set(&mut t, "E", "Strength", 4.0);
    paint(&mut t, "E", "Color", [1.0, 0.5, 0.0]);
    let (s, w) = build(t);
    assert!(w.is_empty(), "{w:?}");
    for r in [0.0, 0.3, 0.99] {
        let c = shade(&s, &ShadeInput { rnd: v2(r, 0.5), ..ShadeInput::NEUTRAL });
        assert_eq!((c.kind, c.alpha), (CLOSURE_DIFFUSE, 0.25));
        close(c.emission, [4.0, 2.0, 0.0], 1e-6);
        close(c.weight, [1.0, 1.0, 1.0], 1e-6);
    }
    let m = &s.materials[0];
    assert!(m.may_be_transparent && (m.emission - 0.25 * (4.0 * 0.2126 + 2.0 * 0.7152)).abs() < 1e-4, "{}", m.emission);
    close(passing(&s, &ShadeInput::NEUTRAL), [0.75, 0.75, 0.75], 1e-6);
}

#[test]
fn adding_shaders_doubles_the_weight_of_the_picked_one() {
    let t = tree(
        &[("Add", "ShaderNodeAddShader"), ("D", "ShaderNodeBsdfDiffuse"), ("G", "ShaderNodeBsdfGlossy")],
        &[["Add", "Shader", "Out", "Surface"], ["D", "BSDF", "Add", "Shader"], ["G", "BSDF", "Add", "Shader_001"]],
    );
    let (s, _) = build(t);
    let at = |r: f32| shade(&s, &ShadeInput { rnd: v2(r, 0.5), ..ShadeInput::NEUTRAL });
    assert_eq!((at(0.6).kind, at(0.4).kind), (CLOSURE_DIFFUSE, CLOSURE_GLOSSY));
    close(at(0.6).weight, [2.0, 2.0, 2.0], 1e-6);
}

#[test]
fn problems_become_warnings_and_magenta() {
    let pink = |t: Tree, text: &str| {
        let (s, w) = build(t);
        assert!(w.iter().any(|w| w.contains(text) && w.contains("\"M\"")), "{text}: {w:?}");
        let c = shade(&s, &ShadeInput::NEUTRAL);
        close(c.emission, [1.0, 0.0, 1.0], 1e-6);
        assert_eq!(c.alpha, 1.0);
    };
    let mut t = Tree::principled();
    let p = t.surface().unwrap().0.clone();
    let mut odd = Node::new("ShaderNodeValue").unwrap();
    odd.kind = "ShaderNodeFromTheFuture".into();
    t.nodes.insert("X".into(), odd);
    t.links.push(LinkText(["X", "Value", &p, "Roughness"]).into());
    pink(t, "ShaderNodeFromTheFuture");
    let mut t = Tree::principled();
    t.links.push(LinkText(["Gone", "Value", &p, "Roughness"]).into());
    pink(t, "does not exist");
    let mut t = Tree::principled();
    let mut g = Node::new("ShaderNodeGroup").unwrap();
    g.props.insert("node_tree".into(), "nowhere".into());
    t.nodes.insert("G".into(), g);
    t.links.push(LinkText(["G", "Out", &p, "Roughness"]).into());
    pink(t, "nowhere");
    pink(Tree::default(), "no Material Output");
}

#[test]
fn circles_end_with_a_warning() {
    let mut t = Tree::principled();
    let p = t.surface().unwrap().0.clone();
    for n in ["A", "B"] {
        t.nodes.insert(n.into(), Node::new("ShaderNodeMath").unwrap());
    }
    t.links.push(LinkText(["A", "Value", "B", "Value"]).into());
    t.links.push(LinkText(["B", "Value", "A", "Value"]).into());
    t.links.push(LinkText(["A", "Value", &p, "Roughness"]).into());
    let (s, w) = build(t);
    assert!(w.iter().any(|w| w.contains("circle")), "{w:?}");
    assert_eq!(shade(&s, &ShadeInput::NEUTRAL).kind, CLOSURE_PRINCIPLED);
    // shaders and reroutes in a ring
    let t = tree(&[("A", "ShaderNodeMixShader"), ("R", "NodeReroute")], &[["A", "Shader", "Out", "Surface"], ["R", "Output", "A", "Shader"], ["A", "Shader", "R", "Input"]]);
    assert!(build(t).1.iter().any(|w| w.contains("circle")));
    let t = tree(&[("R", "NodeReroute"), ("Q", "NodeReroute")], &[["R", "Output", "Out", "Surface"], ["Q", "Output", "R", "Input"], ["R", "Output", "Q", "Input"]]);
    assert!(build(t).1.iter().any(|w| w.contains("circle")));
}

/// Nodes that feed the roughness of a glossy shader: the easiest output to read back.
fn roughness_of(t: &mut Tree, node: &str, output: &str) {
    t.nodes.insert("G".into(), Node::new("ShaderNodeBsdfGlossy").unwrap());
    t.links.push(LinkText(["G", "BSDF", "Out", "Surface"]).into());
    t.links.push(LinkText([node, output, "G", "Roughness"]).into());
}

#[test]
fn only_what_changed_is_compiled_again() {
    let mut sc = scene((0..5).map(|i| (["A", "B", "C", "D", "E"][i], material(Tree::principled()))).collect());
    let mut s = ShaderSet::default();
    s.update(&sc);
    let programs = |s: &ShaderSet| s.compiled.values().map(|c| c.surface.as_ptr()).collect::<Vec<_>>();
    let (first, version) = (programs(&s), s.code_version);
    s.update(&sc);
    assert_eq!((programs(&s), s.code_version), (first.clone(), version));

    let mut t = Tree::principled();
    let p = t.surface().unwrap().0.clone();
    set(&mut t, &p, "Roughness", 0.1);
    sc.materials["C"] = Arc::new(material(t));
    s.update(&sc);
    let second = programs(&s);
    assert_eq!((0..5).map(|i| second[i] == first[i]).collect::<Vec<_>>(), [true, true, false, true, true]);
    assert!(s.code_version > version);
    assert_eq!(s.materials[2].constant.unwrap().roughness, 0.1);
    assert_eq!(shade(&s, &ShadeInput::NEUTRAL).roughness, 0.5);

    // another order and one less: nothing to compile, numbers follow the scene
    let c = sc.materials.shift_remove("C").unwrap();
    sc.materials.shift_remove("A");
    sc.materials.insert("C".into(), c);
    s.update(&sc);
    let third = programs(&s);
    assert_eq!(third, [second[1], second[3], second[4], second[2]]);
    assert_eq!((s.materials.len(), s.materials[3].constant.unwrap().roughness), (5, 0.1));
}

#[test]
fn a_changed_group_reaches_every_material_that_uses_it() {
    let group = |v: f32| {
        let mut g = NodeGroup::default();
        g.node_tree.nodes.insert("In".into(), Node::new("NodeGroupInput").unwrap());
        g.node_tree.nodes.insert("Sum".into(), Node::new("ShaderNodeMath").unwrap());
        g.node_tree.nodes.insert("End".into(), Node::new("NodeGroupOutput").unwrap());
        set(&mut g.node_tree, "Sum", "Value_001", v);
        for l in [["In", "Much", "Sum", "Value"], ["Sum", "Value", "End", "Result"]] {
            g.node_tree.links.push(LinkText(l).into());
        }
        g.inputs.push(GroupSocket { name: "Much".into(), kind: SocketKind::Float, default: Some(SocketValue::Float(0.25)) });
        g.outputs.push(GroupSocket { name: "Result".into(), kind: SocketKind::Float, default: None });
        Arc::new(g)
    };
    let mut user = tree(&[("Call", "ShaderNodeGroup")], &[]);
    choose(&mut user, "Call", "node_tree", "Adder");
    roughness_of(&mut user, "Call", "Result");
    let mut other = user.clone();
    set(&mut other, "Call", "Much", 0.5);
    let mut sc = scene(vec![("A", material(user)), ("B", material(other)), ("C", material(Tree::principled()))]);
    sc.node_groups.insert("Adder".into(), group(0.1));
    let mut s = ShaderSet::default();
    assert!(s.update(&sc).is_empty());
    let r = |s: &ShaderSet| [0, 1].map(|i| s.materials[i].constant.unwrap().roughness);
    assert_eq!(r(&s), [0.35, 0.6]);
    let c = s.compiled["C"].surface.as_ptr();
    sc.node_groups.insert("Adder".into(), group(0.2));
    s.update(&sc);
    assert_eq!(r(&s), [0.45, 0.7]);
    assert_eq!(s.compiled["C"].surface.as_ptr(), c);
    // a group that contains itself
    let mut own = (*group(0.0)).clone();
    let mut call = Node::new("ShaderNodeGroup").unwrap();
    call.props.insert("node_tree".into(), "Adder".into());
    own.node_tree.nodes.insert("Again".into(), call);
    own.node_tree.links = vec![LinkText(["Again", "Result", "End", "Result"]).into()];
    sc.node_groups.insert("Adder".into(), Arc::new(own));
    assert!(!s.update(&sc).is_empty());
}

#[test]
fn muted_nodes_and_reroutes_pass_things_through() {
    let mut t = tree(&[("V", "ShaderNodeValue"), ("M", "ShaderNodeMath"), ("R", "NodeReroute"), ("Q", "NodeReroute")], &[["V", "Value", "R", "Input"], ["R", "Output", "Q", "Input"], ["Q", "Output", "M", "Value"]]);
    t.nodes["V"].outputs.insert("Value".into(), SocketValue::Float(0.4));
    set(&mut t, "M", "Value_001", 0.3);
    choose(&mut t, "M", "operation", "MULTIPLY");
    roughness_of(&mut t, "M", "Value");
    let r = |t: &Tree| build(t.clone()).0.materials[0].constant.unwrap().roughness;
    assert!((r(&t) - 0.12).abs() < 1e-6);
    t.nodes["M"].mute = true;
    assert_eq!(r(&t), 0.4);
    // a muted shader node lets its first shader through
    let mut t = tree(
        &[("Mix", "ShaderNodeMixShader"), ("D", "ShaderNodeBsdfDiffuse"), ("G", "ShaderNodeBsdfGlossy")],
        &[["Mix", "Shader", "Out", "Surface"], ["D", "BSDF", "Mix", "Shader"], ["G", "BSDF", "Mix", "Shader_001"]],
    );
    t.nodes["Mix"].mute = true;
    let (s, _) = build(t);
    assert_eq!((s.materials[0].constant.unwrap().kind, s.materials[0].constant.unwrap().weight.x), (CLOSURE_DIFFUSE, 1.0));
}

#[test]
fn unused_and_unreachable_parts_cost_nothing() {
    let mut t = tree(&[("N", "ShaderNodeTexNoise"), ("Mix", "ShaderNodeMix"), ("S", "ShaderNodeMixShader"), ("E", "ShaderNodeEmission")], &[["N", "Color", "Mix", "B"], ["N", "Color", "E", "Color"]]);
    choose(&mut t, "Mix", "data_type", "RGBA");
    set(&mut t, "Mix", "Factor", 0.0);
    set(&mut t, "S", "Fac", 0.0);
    let p = t.add(Node::new("ShaderNodeBsdfPrincipled").unwrap());
    for l in [["Mix", "Result", &p, "Base Color"], [&p, "BSDF", "S", "Shader"], ["E", "Emission", "S", "Shader_001"], ["S", "Shader", "Out", "Surface"]] {
        t.links.push(LinkText(l).into());
    }
    let (s, w) = build(t);
    assert!(w.is_empty(), "{w:?}");
    assert!(s.materials[0].constant.is_some() && s.materials[0].emission == 0.0);
}

#[test]
fn two_hundred_materials_compile_quickly() {
    let mut sc = EvalScene::default();
    for i in 0..200 {
        let mut t = Tree::principled();
        let p = t.surface().unwrap().0.clone();
        let mut names = vec![];
        for k in ["ShaderNodeTexCoord", "ShaderNodeMapping", "ShaderNodeTexNoise", "ShaderNodeValToRGB", "ShaderNodeTexVoronoi", "ShaderNodeMath", "ShaderNodeBump"] {
            names.push(t.add(Node::new(k).unwrap()));
        }
        let [co, map, noise, ramp, cells, sum, bump] = &names[..] else { unreachable!() };
        set(&mut t, noise, "Scale", 1.0 + i as f32);
        for l in [
            [co, "Object", map, "Vector"],
            [map, "Vector", noise, "Vector"],
            [map, "Vector", cells, "Vector"],
            [noise, "Fac", ramp, "Fac"],
            [ramp, "Color", &p, "Base Color"],
            [noise, "Fac", sum, "Value"],
            [cells, "Distance", sum, "Value_001"],
            [sum, "Value", bump, "Height"],
            [bump, "Normal", &p, "Normal"],
        ] {
            t.links.push(LinkText(l).into());
        }
        sc.materials.insert(format!("M{i}"), Arc::new(material(t)));
    }
    let mut s = ShaderSet::default();
    let start = std::time::Instant::now();
    let w = s.update(&sc);
    let first = start.elapsed();
    assert!(w.is_empty(), "{w:?}");
    let start = std::time::Instant::now();
    s.update(&sc);
    println!("200 materials: {first:?}, again: {:?}, {} words", start.elapsed(), s.code.len());
    // a debug build on a busy machine: only a guard against something absurd
    assert!(first.as_millis() < 2000);
}

/// What the Ambient Occlusion node asks is known before the material runs, unless its inputs change from place
/// to place; and light that bounces off a surface unseen gets a program without bumps and questions.
#[test]
fn questions_are_known_beforehand() {
    let edges = [["AO", "AO", "P", "Roughness"], ["AO2", "AO", "P", "Metallic"], ["AO3", "AO", "P", "Coat Weight"], ["P", "BSDF", "Out", "Surface"]];
    let nodes = [("P", "ShaderNodeBsdfPrincipled"), ("AO", "ShaderNodeAmbientOcclusion"), ("AO2", "ShaderNodeAmbientOcclusion"), ("AO3", "ShaderNodeAmbientOcclusion"), ("N", "ShaderNodeTexNoise"), ("B", "ShaderNodeBump"), ("C", "ShaderNodeTexChecker")];
    let mut t = tree(&nodes, &edges);
    for (n, d) in [("AO", 0.1), ("AO2", 0.1), ("AO3", 0.5)] {
        set(&mut t, n, "Distance", d);
    }
    let asks = |t: &Tree| {
        let (s, w) = build(t.clone());
        assert!(w.is_empty(), "{w:?}");
        let m = s.materials[0];
        (m.asks.map_or(0, |at| s.code[at as usize]), m.asks_late, m.far != m.start, m.far_constant.is_some())
    };
    // two of them ask the same
    assert_eq!(asks(&t), (2, false, true, true));
    t.links.push(Link::from(LinkText(["N", "Fac", "AO3", "Distance"])));
    assert_eq!(asks(&t), (1, true, true, true));
    // a bump in front of a colour that changes: far away only the colour is left
    let t = tree(&nodes, &[["N", "Fac", "B", "Height"], ["B", "Normal", "P", "Normal"], ["N", "Color", "P", "Base Color"], ["P", "BSDF", "Out", "Surface"]]);
    assert_eq!(asks(&t), (0, false, true, false));
    // noise leaves out its finest grain there
    let t = tree(&nodes, &[["N", "Color", "P", "Base Color"], ["P", "BSDF", "Out", "Surface"]]);
    assert_eq!(asks(&t), (0, false, true, false));
    // nothing to leave out: one program for both
    let t = tree(&nodes, &[["C", "Color", "P", "Base Color"], ["P", "BSDF", "Out", "Surface"]]);
    assert_eq!(asks(&t), (0, false, false, false));
    // holes that depend on what is near
    let t = tree(&nodes, &[["AO", "AO", "P", "Alpha"], ["P", "BSDF", "Out", "Surface"]]);
    assert!(asks(&t).1);
}
