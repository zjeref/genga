//! Prints every operator with its parameters: `cargo run -p genga-ops --example oplist [domain...]`.
fn main() {
    let want: Vec<String> = std::env::args().skip(1).collect();
    for d in genga_ops::registry().iter() {
        if want.is_empty() || want.iter().any(|w| d.name.starts_with(&format!("{w}."))) {
            let p: Vec<String> = d.params().iter().map(|(n, _, req)| format!("{n}{}", if *req { "" } else { "?" })).collect();
            println!("- `{} {{{}}}` {}", d.name, p.join(", "), d.summary());
        }
    }
}
