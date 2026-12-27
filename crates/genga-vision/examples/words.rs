//! Makes `src/words.bin` from `src/words.txt`: what CLIP's text network says to each word.
//! words <folder with vocab.json, merges.txt and text_model_quantized.onnx of Xenova/clip-vit-base-patch32>
use rten_tensor::{NdTensor, prelude::*};
use std::collections::HashMap;

/// CLIP's way to cut plain English into pieces: letters are joined pair by pair, common pairs first.
fn pieces(word: &str, rank: &HashMap<(String, String), usize>) -> Vec<String> {
    let mut w: Vec<String> = word.chars().map(String::from).collect();
    w.last_mut().unwrap().push_str("</w>");
    while let Some((_, i)) = (1..w.len()).filter_map(|i| Some((*rank.get(&(w[i - 1].clone(), w[i].clone()))?, i))).min() {
        let next = w.remove(i);
        w[i - 1].push_str(&next);
    }
    w
}
fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).expect("the folder"));
    let text = |n: &str| std::fs::read_to_string(dir.join(n)).unwrap();
    let vocab: HashMap<String, i32> = serde_json::from_str(&text("vocab.json")).unwrap();
    let rank = text("merges.txt").lines().skip(1).filter_map(|l| l.split_once(' ').map(|(a, b)| (a.to_string(), b.to_string()))).enumerate().map(|(i, p)| (p, i)).collect();
    let net = rten::Model::load_file(dir.join("text_model_quantized.onnx")).unwrap();
    let ask = |s: &str| -> Vec<f32> {
        let mut ids = vec![49406];
        for w in s.to_lowercase().replace('-', " - ").split_whitespace() {
            ids.extend(pieces(w, &rank).iter().map(|p| vocab[p]));
        }
        ids.push(49407);
        let x = NdTensor::from_data([1, ids.len()], ids);
        let out = net.run(vec![(net.input_ids()[0], x.view().into())], &[net.node_id("text_embeds").unwrap()], None).unwrap();
        let t: rten_tensor::Tensor<f32> = out.into_iter().next().unwrap().try_into().unwrap();
        unit(t.to_vec())
    };
    let mut out = vec![];
    for line in include_str!("../src/words.txt").lines() {
        for w in line.split_once(": ").unwrap().1.split(", ") {
            let a = if w.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
            let says = [format!("a 3d model of {a} {w}"), format!("{a} {w}"), format!("a render of {a} {w} on a grey background"), format!("a picture of {a} {w} game asset")].map(|s| ask(&s));
            let v = unit((0..512).map(|i| says.iter().map(|s| s[i]).sum()).collect());
            let most = v.iter().fold(0f32, |a, b| a.max(b.abs()));
            out.extend(v.iter().map(|x| (x / most * 127.0).round() as i8 as u8));
        }
    }
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/src/words.bin"), &out).unwrap();
    println!("{} words", out.len() / 512);
}
fn unit(v: Vec<f32>) -> Vec<f32> {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    v.iter().map(|x| x / l).collect()
}
