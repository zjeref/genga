//! Checks that hold for every node in the catalogue.

use super::*;

/// Every setting of every node: the defaults, then one enum or switch changed at a time.
fn variants(def: &NodeDef) -> Vec<Node> {
    let plain = Node::new(&def.kind).unwrap();
    let mut all = vec![plain.clone()];
    for p in &def.props {
        let choices: Vec<Value> = match &p.kind {
            PropKind::Enum(names) => names.iter().map(|n| n.as_str().into()).collect(),
            PropKind::Bool => vec![true.into(), false.into()],
            _ => vec![],
        };
        for c in choices.into_iter().filter(|c| *c != p.default) {
            let mut n = plain.clone();
            n.props.insert(p.name.clone(), c);
            all.push(n);
        }
    }
    all
}
struct Dice(u32);
impl Dice {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        let x = ((self.0 >> ((self.0 >> 28) + 4)) ^ self.0).wrapping_mul(277_803_737);
        ((x >> 22) ^ x) as f32 / u32::MAX as f32
    }
    fn below(&mut self, n: usize) -> usize {
        ((self.next() * n as f32) as usize).min(n - 1)
    }
}
fn somewhere(d: &mut Dice) -> ShadeInput {
    let mut r = |a: f32| (d.next() - 0.5) * 2.0 * a;
    let normal = v3(r(1.0), r(1.0), r(1.0) + 0.01).normalize();
    let q = v3(r(5.0), r(5.0), r(5.0));
    ShadeInput {
        position: q,
        object_position: q,
        normal,
        geo_normal: normal,
        object_normal: normal,
        incoming: (normal + v3(r(0.5), r(0.5), r(0.5))).normalize(),
        tangent: normal.frame().0,
        uv: v2(r(3.0), r(3.0)),
        generated: v3(r(1.0), r(1.0), r(1.0)),
        color: v4(r(1.0), r(1.0), r(1.0), 1.0),
        footprint: r(0.01).abs(),
        footprint_uv: r(0.01).abs(),
        object_random: r(1.0).abs(),
        rnd: v2(r(1.0).abs(), r(1.0).abs()),
        ..ShadeInput::NEUTRAL
    }
}

/// A node with typed-in numbers is worked out when compiling, one with links while rendering.
#[test]
fn folding_gives_the_same_result_as_running() {
    let mut dice = Dice(7);
    let mut checked = 0;
    for def in node_defs().values() {
        if def.inputs.iter().any(|s| s.kind == SocketKind::Shader) || def.kind.contains("Group") || def.kind.contains("Output") || def.kind == "NodeReroute" {
            continue;
        }
        for variant in variants(def) {
            let mut typed = Tree::default();
            typed.nodes.insert("N".into(), variant.clone());
            let mut linked = typed.clone();
            // adds zero to a number that is known only while rendering
            linked.nodes.insert("Info".into(), Node::new("ShaderNodeObjectInfo").unwrap());
            for (i, s) in def.inputs.iter().enumerate() {
                let Some(default) = &s.default else { continue };
                let number = |d: &mut Dice, v: f32| if s.max - s.min < 1e6 { s.min + (s.max - s.min) * d.next() } else { v + d.next() * 2.0 - 0.5 };
                let at = format!("In{i}");
                let own = default.as_rgba();
                if matches!(s.kind, SocketKind::Vector | SocketKind::Color) {
                    let mut v = [0, 1, 2].map(|k| number(&mut dice, own[k]));
                    if variant.prop_str("data_type") == "FLOAT" {
                        // a number typed into a colour socket
                        v = [v[0]; 3];
                    }
                    let v = if s.kind == SocketKind::Color { SocketValue::Color([v[0], v[1], v[2], 1.0]) } else { SocketValue::Vector(v.into()) };
                    typed.nodes["N"].inputs.insert(s.name.clone(), v.clone());
                    linked.nodes.insert(at.clone(), Node::new("ShaderNodeVectorMath").unwrap());
                    let v = v.as_rgba();
                    linked.nodes[&at].inputs.insert("Vector".into(), SocketValue::Vector([v[0], v[1], v[2]].into()));
                    linked.links.push(LinkText(["Info", "Location", &at, "Vector_001"]).into());
                    linked.links.push(LinkText([&at, "Vector", "N", &s.name]).into());
                } else {
                    let v = number(&mut dice, own[0]);
                    typed.nodes["N"].inputs.insert(s.name.clone(), SocketValue::Float(v));
                    linked.nodes.insert(at.clone(), Node::new("ShaderNodeMath").unwrap());
                    set(&mut linked, &at, "Value", v);
                    linked.links.push(LinkText(["Info", "Object Index", &at, "Value_001"]).into());
                    linked.links.push(LinkText([&at, "Value", "N", &s.name]).into());
                }
            }
            let sc = EvalScene::default();
            let points: Vec<ShadeInput> = (0..3).map(|_| ShadeInput { object_to_world: M34::IDENTITY, ..somewhere(&mut dice) }).collect();
            for out in def.outputs.iter().filter(|o| o.kind != SocketKind::Shader) {
                let (a, b) = (evaluate(&sc, &typed, "N", &out.name, &points), evaluate(&sc, &linked, "N", &out.name, &points));
                let (Ok(a), Ok(b)) = (&a, &b) else {
                    // a picture that is not set
                    assert!(def.kind.contains("Image") || def.kind.contains("Environment"), "{}: {a:?} {b:?}", def.kind);
                    continue;
                };
                for (x, y) in a.iter().flatten().zip(b.iter().flatten()) {
                    assert!(x.is_finite() && (x - y).abs() <= 2e-5 * x.abs().max(1.0), "{} {} {:?}: folded {a:?}, run {b:?}", def.kind, out.name, variant.props);
                }
                checked += 1;
            }
        }
    }
    assert!(checked > 350, "{checked}");
}

/// Every shader with every setting ends up as a closure or a medium without complaints.
#[test]
fn every_shader_compiles() {
    let mut checked = std::collections::HashSet::new();
    for def in node_defs().values() {
        for n in variants(def) {
            for out in def.outputs.iter().filter(|o| o.kind == SocketKind::Shader) {
                let volume = def.kind.contains("Volume");
                if def.kind.contains("Group") || def.kind.contains("Background") {
                    continue;
                }
                checked.insert(&def.kind);
                let mut t = tree(&[], &[["N", &out.name, "Out", if volume { "Volume" } else { "Surface" }]]);
                t.nodes.insert("N".into(), n.clone());
                let (s, w) = build(t);
                assert!(w.is_empty(), "{}: {w:?}", def.kind);
                let m = &s.materials[0];
                let combines = matches!(def.kind.as_str(), "ShaderNodeMixShader" | "ShaderNodeAddShader");
                assert!(if volume { m.volume.is_some() } else { combines || m.constant.unwrap().kind != CLOSURE_NONE }, "{}", def.kind);
            }
        }
    }
    // all of them, except Background
    assert!(checked.len() >= 18, "{checked:?}");
}

/// Trees nobody would build: every link fits somewhere, nothing makes sense. All must compile and
/// give numbers.
#[test]
fn nonsense_never_breaks_a_render() {
    let defs: Vec<&NodeDef> = node_defs().values().filter(|d| !d.kind.starts_with("NodeGroup")).collect();
    let mut dice = Dice(1);
    for round in 0..400 {
        let mut t = tree(&[], &[]);
        let count = 2 + dice.below(14);
        for i in 0..count {
            let def = defs[dice.below(defs.len())];
            let mut choices = variants(def);
            let mut n = choices.swap_remove(dice.below(choices.len()));
            for v in n.inputs.values_mut() {
                let mut x = || [0.0, 1.0, -1.0, 1e30, -3.7, 0.25, f32::MAX][dice.below(7)];
                match v {
                    SocketValue::Float(f) => *f = x(),
                    SocketValue::Color(c) => *c = [x(), x(), x(), 1.0],
                    SocketValue::Vector(c) => *c = [x(), x(), x()].into(),
                    _ => {}
                }
            }
            n.mute = dice.next() < 0.05;
            t.nodes.insert(format!("N{i}"), n);
        }
        let shader = |k: SocketKind| k == SocketKind::Shader;
        let names: Vec<String> = t.nodes.keys().cloned().collect();
        for to in &names {
            for s in &t.nodes[to].def().inputs {
                if dice.next() > if shader(s.kind) { 1.0 } else { 0.6 } {
                    continue;
                }
                let from: Vec<(&String, &String)> = names.iter().flat_map(|n| t.nodes[n].def().outputs.iter().filter(|o| shader(o.kind) == shader(s.kind)).map(move |o| (n, &o.name))).collect();
                if !from.is_empty() {
                    let (n, o) = from[dice.below(from.len())];
                    let l = LinkText([n, o, to, &s.name]).into();
                    t.links.push(l);
                }
            }
        }
        let mut sc = scene(vec![("M", material(t.clone()))]);
        let mut world = World::default();
        world.node_tree = t.clone();
        let out = world.node_tree.nodes.get_mut("Out").unwrap();
        *out = Node::new("ShaderNodeOutputWorld").unwrap();
        if round % 8 == 0 {
            sc.world = Some(Arc::new(world));
        }
        let mut s = ShaderSet::default();
        s.update(&sc);
        assert!(s.world.pixels.iter().flatten().all(|x| x.is_finite() && *x >= 0.0));
        let host = s.on_host();
        for _ in 0..10 {
            let at = somewhere(&mut dice);
            let c = shade(&s, &at);
            let numbers = [c.color, c.emission, c.weight, c.normal, v3(c.alpha, c.roughness, c.ior), v3(c.metallic, c.transmission, c.coat)];
            assert!(numbers.iter().all(|v| (v.x + v.y + v.z).is_finite()), "{numbers:?}\n{}", serde_json::to_string(&t).unwrap());
            assert!((0.0..=1.0).contains(&c.alpha));
            let p = passing(&s, &at);
            assert!(p.x >= 0.0 && p.x <= 1.0 && p.y >= 0.0 && p.z <= 1.0, "{p:?}\n{}", serde_json::to_string(&t).unwrap());
            if let Some(v) = s.materials[0].volume {
                let m = unsafe { svm::medium(&host.programs(), v, &at) };
                assert!([m.absorption, m.scattering, m.emission].iter().all(|v| v.x >= 0.0 && (v.x + v.y + v.z).is_finite()));
            }
        }
    }
}
