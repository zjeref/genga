//! What has to be downloaded, from where, under which licence; checked and kept in one folder.

use crate::*;
use sha2::{Digest, Sha256};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

/// What a set of files makes possible.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pack {
    /// picture to model, 512 grid
    Draft,
    /// more weights for the 1024 grid
    Good,
    /// words to picture
    Words,
    /// the subject of a picture in another pose or from another side; uses the program and the reader of `Words`
    Views,
    /// one or two pictures to a drawn movement; uses the program of `Words`
    Motion,
    /// the movement of a scene drawn as a film; uses the program of `Words` and two files of `Motion`
    Guided,
}
impl Pack {
    pub fn name(self) -> &'static str {
        match self {
            Pack::Draft => "draft",
            Pack::Good => "good",
            Pack::Words => "words",
            Pack::Views => "views",
            Pack::Motion => "motion",
            Pack::Guided => "guided",
        }
    }
}
/// One file to download.
#[derive(Clone, Copy, Debug)]
pub struct File {
    pub pack: Pack,
    /// place under the folder; archives are unpacked into the folder with this name
    pub path: &'static str,
    pub url: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    pub what: &'static str,
    pub licence: &'static str,
    /// a file that is there once an archive is unpacked; empty for plain files
    pub proof: &'static str,
}
const TRELLIS: &str = "MIT (Microsoft TRELLIS.2)";
const DINO: &str = "DINOv3 licence by Meta, see https://ai.meta.com/resources/models-and-libraries/dinov3-license/";
macro_rules! weights {
    ($pack:expr, $name:literal, $bytes:expr, $sha:literal, $what:literal, $lic:expr) => {
        File { pack: $pack, path: concat!("models/", $name, ".gguf"), url: concat!("https://huggingface.co/ilintar/trellis2-gguf/resolve/b351a711f70feb136c98297c501a69b28586e594/q8/", $name, ".gguf"), bytes: $bytes, sha256: $sha, what: $what, licence: $lic, proof: "" }
    };
}
/// Everything, pinned to exact versions.
pub const FILES: &[File] = &[
    File {
        pack: Pack::Draft,
        path: "engine",
        url: "https://github.com/pwilkin/trellis.cpp/releases/download/v0.8.1/trellis-cuda-linux-x64.tar.gz",
        bytes: 715_328_705,
        sha256: "5257d222a7a4becb9a125aa80b24328f91da22987777d86b312bad4ab237edae",
        what: "trellis.cpp 0.8.1, the program, with NVIDIA's CUDA libraries",
        licence: "MIT; CUDA libraries: NVIDIA CUDA EULA",
        proof: "trellis-cli",
    },
    weights!(Pack::Draft, "birefnet", 882_749_024, "10c5dd4dcac904cf81c9a16180eb66f167dd52ab55867f54a44567b0b2babbc1", "BiRefNet, cuts the subject out", "MIT (BiRefNet)"),
    weights!(Pack::Draft, "dinov3", 323_657_920, "0dd4ffd4b46a248f5b7d49c35275d68461fbf73f57ddb4c1fa8afb4f7bb45a0d", "DINOv3 ViT-L, looks at the picture", DINO),
    weights!(Pack::Draft, "ss_flow", 1_376_059_040, "ea6d8a42b20661a5c6a52e5ffbdc1df7aca9b212792193873b418c69f871422c", "TRELLIS.2: rough shape", TRELLIS),
    weights!(Pack::Draft, "ss_dec", 147_379_392, "2790b5eecb261cc877d9bf175ce2bd6dd48cd65be8c042c5f5bc023dfca01cf7", "TRELLIS: rough shape, decoder", TRELLIS),
    weights!(Pack::Draft, "shape_flow_512", 1_376_125_952, "29b639f4ff22ded8f91b619376a835f64b9874b0ebcadb9ac6c305195bf5d1f9", "TRELLIS.2: shape", TRELLIS),
    weights!(Pack::Draft, "shape_dec", 881_361_568, "0de7c7a675022dd8696d526a9279e5a50b2a35c8a79452f434a72dc53d40f169", "TRELLIS.2: shape, decoder", TRELLIS),
    weights!(Pack::Draft, "tex_flow_512", 1_376_178_176, "389a2cbdda59d53b21e5989650d9d36b7ac603266eaef06712cd07a9fc377210", "TRELLIS.2: colours", TRELLIS),
    weights!(Pack::Draft, "tex_dec", 881_344_576, "88b4fced46455e02f316664d5c43584a311921dd9a1cdc1b7b7d981cca9214d4", "TRELLIS.2: colours, decoder", TRELLIS),
    weights!(Pack::Good, "shape_flow_1024", 1_376_125_952, "997e9fc10ab95fda11c4cd1cbaf425101980ac36a2ef80e9c83e0b9c4bfc9680", "TRELLIS.2: fine shape", TRELLIS),
    weights!(Pack::Good, "tex_flow_1024", 1_376_178_176, "cb2cb3aee74ba09c018f918ed8c146bc7e4f96335b61fa0d1fc1ff1a7811e6da", "TRELLIS.2: fine colours", TRELLIS),
    File {
        pack: Pack::Words,
        path: "words",
        url: "https://github.com/lemonade-sdk/stable-diffusion.cpp/releases/download/master-1288-183b051/sd-master-183b051-ubuntu-cuda-sm_all-x64.tar.xz",
        bytes: 631_171_856,
        sha256: "d0632216b00bd529269e5940c73075d609751690f27e092ebd69f44c5e8b49c0",
        what: "stable-diffusion.cpp, the program (built by AMD's Lemonade project), with NVIDIA's CUDA libraries",
        licence: "MIT; CUDA libraries: NVIDIA CUDA EULA",
        proof: "sd-cli",
    },
    File {
        pack: Pack::Words,
        path: "models/z_image_turbo.gguf",
        url: "https://huggingface.co/leejet/Z-Image-Turbo-GGUF/resolve/c61c0e422dc8b541b7548cf33a4ef8302b0f8085/z_image_turbo-Q4_K.gguf",
        bytes: 3_864_250_304,
        sha256: "14b375ab4f226bc5378f68f37e899ef3c2242b8541e61e2bc1aff40976086fbd",
        what: "Z-Image-Turbo by Alibaba Tongyi",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Words,
        path: "models/qwen3_4b.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-4B-GGUF/resolve/22c9fc8a8c7700b76a1789366280a6a5a1ad1120/Qwen3-4B-Q4_K_M.gguf",
        bytes: 2_497_281_312,
        sha256: "f6f851777709861056efcdad3af01da38b31223a3ba26e61a4f8bf3a2195813a",
        what: "Qwen3 4B, reads the words",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Words,
        path: "models/z_image_vae.safetensors",
        url: "https://huggingface.co/Tongyi-MAI/Z-Image-Turbo/resolve/f332072aa78be7aecdf3ee76d5c247082da564a6/vae/diffusion_pytorch_model.safetensors",
        bytes: 167_666_902,
        sha256: "f5b59a26851551b67ae1fe58d32e76486e1e812def4696a4bea97f16604d40a3",
        what: "Z-Image-Turbo: picture decoder",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Views,
        path: "models/flux2_klein_4b.gguf",
        url: "https://huggingface.co/leejet/FLUX.2-klein-4B-GGUF/resolve/3b1f5a9dc3abb32238b053aeb3d823c30afdacbd/flux-2-klein-4b-Q8_0.gguf",
        bytes: 4_300_629_440,
        sha256: "0bba6951258ec8f92d51114a8fa13e66828297bfff58a738f52729b3ef66fa28",
        what: "FLUX.2 klein 4B by Black Forest Labs, draws a subject in another pose and from other sides",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Views,
        path: "models/flux2_vae.safetensors",
        url: "https://huggingface.co/Comfy-Org/Flux-2-Klein-4B/resolve/5b3abca5c0dc1ecd4eaf3340868d09063fc1c965/split_files/vae/flux2-vae.safetensors",
        bytes: 336_211_292,
        sha256: "868fe7b343cc8f3a19dbcfcafbc3d5f888802be3f89bd81b65b3621a066ce8f3",
        what: "FLUX.2: picture decoder",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Motion,
        path: "models/animegen_high_Q4_K_M.gguf",
        url: "https://huggingface.co/NullpoLab/AnimeGen-I2V-GGUF/resolve/fa6e65aa71021f96cba36eda1979114b7495e562/I2V_high_noise_Q4_K_M.gguf",
        bytes: 9_661_569_664,
        sha256: "75faa2aee1b2a9a6d0dfd6b84524b7c0eaa0aaacee08706f98f358118f254c20",
        what: "AnimeGen-I2V by AIdeaLab (from Alibaba's Wan 2.2), plans the movement",
        licence: "Apache-2.0; AIdeaLab rules out real people, deception and sexualised minors",
        proof: "",
    },
    File {
        pack: Pack::Motion,
        path: "models/animegen_low_Q4_K_M.gguf",
        url: "https://huggingface.co/NullpoLab/AnimeGen-I2V-GGUF/resolve/fa6e65aa71021f96cba36eda1979114b7495e562/I2V_low_noise_Q4_K_M.gguf",
        bytes: 9_661_569_664,
        sha256: "02c32e0ff47463344c7bfe0b4bda371405a25e41d112f1732ae58267b707bd69",
        what: "AnimeGen-I2V by AIdeaLab, draws the details",
        licence: "Apache-2.0; AIdeaLab rules out real people, deception and sexualised minors",
        proof: "",
    },
    File {
        pack: Pack::Motion,
        path: "models/umt5-xxl-encoder-Q5_K_M.gguf",
        url: "https://huggingface.co/city96/umt5-xxl-encoder-gguf/resolve/b535255bee98c2b0a59ea7c0ae2dcd0c6657b3b7/umt5-xxl-encoder-Q5_K_M.gguf",
        bytes: 4_145_878_880,
        sha256: "eaea358bb438c5d211721a4feecc162000e3636e9cb96f51e216f1f44ebd12ce",
        what: "UMT5-XXL by Google, reads the words",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Motion,
        path: "models/wan_2.1_vae.safetensors",
        url: "https://huggingface.co/Comfy-Org/Wan_2.1_ComfyUI_repackaged/resolve/ddc3310a3aea914622253a6ef0f14b114ef62f3d/split_files/vae/wan_2.1_vae.safetensors",
        bytes: 253_815_318,
        sha256: "2fc39d31359a4b0a64f55876d8ff7fa8d780956ae2cb13463b0223e15148976b",
        what: "Wan 2.1 by Alibaba: picture decoder",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Motion,
        path: "models/loras/lora_i2v4_high.safetensors",
        url: "https://huggingface.co/lightx2v/Wan2.2-Lightning/resolve/18bccf8884ec0a078eed79785eb4ef13ea16ce1e/Wan2.2-I2V-A14B-4steps-lora-rank64-Seko-V1/high_noise_model.safetensors",
        bytes: 1_226_977_424,
        sha256: "d176c808d6fc461999b68e321efcb7501b20b8c3797523ed0df14f7d1deff11e",
        what: "Wan2.2-Lightning by LightX2V: 4 steps instead of 40, movement",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Motion,
        path: "models/loras/lora_i2v4_low.safetensors",
        url: "https://huggingface.co/lightx2v/Wan2.2-Lightning/resolve/18bccf8884ec0a078eed79785eb4ef13ea16ce1e/Wan2.2-I2V-A14B-4steps-lora-rank64-Seko-V1/low_noise_model.safetensors",
        bytes: 1_226_977_424,
        sha256: "024f21de095bc8fad9809ded3e9e49a2e170dcf27075da8145ba7d60d8aab7f9",
        what: "Wan2.2-Lightning by LightX2V, details",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Guided,
        path: "models/vace_high_Q4_K_S.gguf",
        url: "https://huggingface.co/QuantStack/Wan2.2-VACE-Fun-A14B-GGUF/resolve/93b339260b1d819e2c171dd7ca9e66a761d4a84d/HighNoise/Wan2.2-VACE-Fun-A14B-high-noise-Q4_K_S.gguf",
        bytes: 10_552_539_040,
        sha256: "35d99d193779be7d04c29453591d8dc266f110f7cbc2cc090126c172c514e551",
        what: "Wan2.2-VACE-Fun by Alibaba PAI, plans the movement along the guide",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Guided,
        path: "models/vace_low_Q4_K_S.gguf",
        url: "https://huggingface.co/QuantStack/Wan2.2-VACE-Fun-A14B-GGUF/resolve/93b339260b1d819e2c171dd7ca9e66a761d4a84d/LowNoise/Wan2.2-VACE-Fun-A14B-low-noise-Q4_K_S.gguf",
        bytes: 10_552_539_040,
        sha256: "bde561ed44958776a47cebfa35a5202c2b706987aebf76d46c1298cc6286fa3b",
        what: "Wan2.2-VACE-Fun by Alibaba PAI, draws the details",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Guided,
        path: "models/RealESRGAN_x4plus_anime_6B.pth",
        url: "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.2.4/RealESRGAN_x4plus_anime_6B.pth",
        bytes: 17_938_799,
        sha256: "f872d837d3c90ed2e05227bed711af5671a6fd1c9f7d7e91c911a61f155e99da",
        what: "Real-ESRGAN x4plus anime 6B by Xintao Wang, makes the lines of drawings crisp",
        licence: "BSD-3-Clause",
        proof: "",
    },
    File {
        pack: Pack::Guided,
        path: "models/loras/lora_t2v4_high.safetensors",
        url: "https://huggingface.co/lightx2v/Wan2.2-Lightning/resolve/18bccf8884ec0a078eed79785eb4ef13ea16ce1e/Wan2.2-T2V-A14B-4steps-lora-rank64-Seko-V1.1/high_noise_model.safetensors",
        bytes: 1_226_977_424,
        sha256: "698321cb86bd30c4af06c9b84e656a1048c8cb54e06d50694536fb5de37fde41",
        what: "Wan2.2-Lightning by LightX2V: 4 steps instead of 40, movement along a guide",
        licence: "Apache-2.0",
        proof: "",
    },
    File {
        pack: Pack::Guided,
        path: "models/loras/lora_t2v4_low.safetensors",
        url: "https://huggingface.co/lightx2v/Wan2.2-Lightning/resolve/18bccf8884ec0a078eed79785eb4ef13ea16ce1e/Wan2.2-T2V-A14B-4steps-lora-rank64-Seko-V1.1/low_noise_model.safetensors",
        bytes: 1_226_977_424,
        sha256: "ec95216e614b3c132c11bfb387b11feedf62163150ccc9068bca8a189771e75a",
        what: "Wan2.2-Lightning by LightX2V: 4 steps instead of 40, details along a guide",
        licence: "Apache-2.0",
        proof: "",
    },
];

thread_local! {
    static HERE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
/// Use another folder on this thread; for tests with a pretended generator.
pub fn use_home(dir: Option<PathBuf>) {
    HERE.with(|h| *h.borrow_mut() = dir);
}
/// Where the generators live: `GENGA_GEN_DIR`, or the user's data folder.
pub fn home() -> PathBuf {
    if let Some(d) = HERE.with(|h| h.borrow().clone()) {
        return d;
    }
    if let Some(d) = std::env::var_os("GENGA_GEN_DIR").filter(|d| !d.is_empty()) {
        return d.into();
    }
    let data = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    data.join("genga/gen")
}
/// Does this computer have what the programs need? The error says what is missing.
pub fn supported() -> Result<()> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return Err(Error::unsupported("generating models works on Linux with an NVIDIA card so far (also in WSL2 on Windows)"));
    }
    Ok(())
}

pub fn files(pack: Pack) -> impl Iterator<Item = &'static File> {
    FILES.iter().filter(move |f| f.pack == pack)
}
impl File {
    pub fn is_here(&self, dir: &Path) -> bool {
        let p = dir.join(self.path);
        if self.proof.is_empty() { std::fs::metadata(&p).is_ok_and(|m| m.len() == self.bytes) } else { find(&p, self.proof).is_some() }
    }
}
/// A file somewhere below a folder; archives pack their content in different depths.
pub fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    let p = dir.join(name);
    if p.is_file() {
        return Some(p);
    }
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir()).find_map(|p| find(&p, name))
}
impl File {
    /// Belongs to one of these packs, or is something they need: `Good` builds on `Draft`, `Views`, `Motion`
    /// and `Guided` run in the program of `Words`, and some share the files that read words and write pictures.
    pub fn is_for(&self, packs: &[Pack]) -> bool {
        let has = |p: Pack| packs.contains(&p);
        has(self.pack)
            || self.pack == Pack::Draft && has(Pack::Good)
            || self.path == "words" && (has(Pack::Views) || has(Pack::Motion) || has(Pack::Guided))
            || self.path == "models/qwen3_4b.gguf" && has(Pack::Views)
            || ["models/umt5-xxl-encoder-Q5_K_M.gguf", "models/wan_2.1_vae.safetensors"].contains(&self.path) && has(Pack::Guided)
    }
}
pub fn is_ready(dir: &Path, pack: Pack) -> bool {
    missing(dir, &[pack]).is_empty()
}
pub fn missing(dir: &Path, packs: &[Pack]) -> Vec<&'static File> {
    FILES.iter().filter(|f| f.is_for(packs) && !f.is_here(dir)).collect()
}
/// "4.2 GB"
pub fn size(bytes: u64) -> String {
    if bytes >= 950_000_000 { format!("{:.1} GB", bytes as f64 / 1e9) } else { format!("{:.0} MB", (bytes as f64 / 1e6).max(1.0)) }
}
/// Bytes left on the disk of a folder (or of its nearest parent that exists).
pub fn free_space(dir: &Path) -> Option<u64> {
    let dir = dir.ancestors().find(|d| d.exists())?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        // SAFETY: `c` is a valid string and `s` is large enough; both live through the call.
        unsafe {
            let mut s: libc::statvfs = std::mem::zeroed();
            return (libc::statvfs(c.as_ptr(), &mut s) == 0).then_some(s.f_bavail as u64 * s.f_frsize as u64);
        }
    }
    #[allow(unreachable_code)]
    None
}

/// Get one file: from `from` (a folder that has it already) or from the network. `progress` hears the
/// bytes that are there and returns `false` to stop; what was loaded so far stays for the next time.
pub fn fetch(f: &File, dir: &Path, from: Option<&Path>, progress: &mut dyn FnMut(u64, &str) -> bool) -> Result<()> {
    if f.is_here(dir) {
        return Ok(());
    }
    let target = dir.join(f.path);
    let name = f.url.rsplit('/').next().unwrap_or(f.path);
    let parent = if f.proof.is_empty() { target.parent().unwrap_or(dir).to_path_buf() } else { dir.join("download") };
    std::fs::create_dir_all(&parent).map_err(|e| Error::io(&parent, e))?;
    // a copy that somebody else has made
    if let Some(from) = from {
        let base = f.path.rsplit('/').next().unwrap();
        if let Some(have) = [base, name].iter().find_map(|n| find(from, n)).filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() == f.bytes)) {
            check(&have, f, progress)?;
            let to = if f.proof.is_empty() { target.clone() } else { parent.join(name) };
            _ = std::fs::remove_file(&to);
            // the same disk needs no second copy
            std::fs::hard_link(&have, &to).or_else(|_| std::fs::copy(&have, &to).map(|_| ())).map_err(|e| Error::io(&to, e))?;
            return if f.proof.is_empty() { Ok(()) } else { unpack(f, &to, &target, progress) };
        }
        return Err(Error::invalid(format!("{} is not in {}; leave out \"from\" to download it", name, from.display())));
    }
    let part = parent.join(format!("{name}.part"));
    let have = || std::fs::metadata(&part).map_or(0, |m| m.len());
    if have() > f.bytes {
        _ = std::fs::remove_file(&part);
    }
    if let Some(free) = free_space(dir) {
        // an archive needs room for itself and for what comes out of it
        let need = (f.bytes - have()) + if f.proof.is_empty() { 0 } else { f.bytes * 2 };
        if free < need + 200_000_000 {
            return Err(Error::other(format!("the disk is full: {} needs {}, {} are free on the disk of {}. Make room or set GENGA_GEN_DIR to a folder on another disk", name, size(need), size(free), dir.display())));
        }
    }
    if have() < f.bytes {
        let mut curl = Command::new("curl")
            .args(["-fsSL", "--retry", "5", "--retry-delay", "2", "-A", "curl", "-C", "-", "--connect-timeout", "30", "--speed-limit", "1000", "--speed-time", "60", "-o"])
            .arg(&part)
            .arg(f.url)
            .stdin(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| Error::other("the program \"curl\" is needed for downloads; install it and call gen.setup again"))?;
        let state = loop {
            if let Some(s) = curl.try_wait().map_err(|e| Error::io(&part, e))? {
                break s;
            }
            if !progress(have(), f.what) {
                _ = curl.kill();
                _ = curl.wait();
                return Err(Error::other("cancelled; what was downloaded stays, call gen.setup again to go on"));
            }
            std::thread::sleep(Duration::from_millis(300));
        };
        if !state.success() {
            let mut why = String::new();
            _ = curl.stderr.take().map(|mut e| e.read_to_string(&mut why));
            return Err(Error::other(format!("downloading {name} stopped after {} ({}). Call gen.setup again, it goes on where it stopped", size(have()), why.trim())));
        }
    }
    if let Err(e) = check(&part, f, progress) {
        _ = std::fs::remove_file(&part);
        return Err(e);
    }
    if f.proof.is_empty() {
        return std::fs::rename(&part, &target).map_err(|e| Error::io(&target, e));
    }
    unpack(f, &part, &target, progress)
}
/// Is the file what it should be?
fn check(p: &Path, f: &File, progress: &mut dyn FnMut(u64, &str) -> bool) -> Result<()> {
    let mut file = std::fs::File::open(p).map_err(|e| Error::io(p, e))?;
    let (mut h, mut buf, mut done) = (Sha256::new(), vec![0u8; 1 << 22], 0u64);
    loop {
        let n = file.read(&mut buf).map_err(|e| Error::io(p, e))?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        done += n as u64;
        if done % (1 << 28) < n as u64 && !progress(f.bytes, "checking") {
            return Err(Error::other("cancelled"));
        }
    }
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got == f.sha256 {
        return Ok(());
    }
    Err(Error::other(format!("{} is damaged or was changed: its checksum is {got}, not {}. Call gen.setup again to load it anew", p.display(), f.sha256)))
}
fn unpack(f: &File, archive: &Path, target: &Path, progress: &mut dyn FnMut(u64, &str) -> bool) -> Result<()> {
    progress(f.bytes, "unpacking");
    // into a new folder first, so that half an archive never counts as installed
    let fresh = target.with_extension("new");
    _ = std::fs::remove_dir_all(&fresh);
    std::fs::create_dir_all(&fresh).map_err(|e| Error::io(&fresh, e))?;
    let out = Command::new("tar").arg("-xf").arg(archive).arg("-C").arg(&fresh).stdin(Stdio::null()).output().map_err(|_| Error::other("the program \"tar\" is needed to unpack the generator; install it and call gen.setup again"))?;
    if !out.status.success() || find(&fresh, f.proof).is_none() {
        _ = std::fs::remove_dir_all(&fresh);
        return Err(Error::other(format!("{} could not be unpacked: {}", archive.display(), String::from_utf8_lossy(&out.stderr).trim())));
    }
    _ = std::fs::remove_dir_all(target);
    std::fs::rename(&fresh, target).map_err(|e| Error::io(target, e))?;
    _ = std::fs::remove_file(archive);
    Ok(())
}

/// GCC's OpenMP library, which the program needs and most, but not all, systems have.
const GOMP: File = File {
    pack: Pack::Draft,
    path: "lib/libgomp.so.1",
    url: "https://snapshot.debian.org/archive/debian/20250101T000000Z/pool/main/g/gcc-12/libgomp1_12.2.0-14_amd64.deb",
    bytes: 115_808,
    sha256: "1dbc499d2055cb128fa4ed678a7adbcced3d882b3509e26d5aa3742a4b9e5b2f",
    what: "GCC's OpenMP library, which this system lacks",
    licence: "GPL-3 with the GCC Runtime Library Exception; used as a separate file",
    proof: "libgomp.so.1.0.0",
};
/// The library is missing on this system: this is the file that brings it.
pub fn openmp(dir: &Path) -> Option<&'static File> {
    let usual = ["/usr/lib/x86_64-linux-gnu", "/usr/lib64", "/lib/x86_64-linux-gnu", "/usr/lib", "/lib64"];
    let here = dir.join("lib/libgomp.so.1").is_file() || usual.iter().any(|d| Path::new(d).join("libgomp.so.1").exists());
    (!here).then_some(&GOMP)
}
/// Get it and take the library out of the Debian package: an `ar` file with a `tar.xz` in it.
pub fn fetch_openmp(dir: &Path, progress: &mut dyn FnMut(u64, &str) -> bool) -> Result<()> {
    let plain = File { path: "download/openmp.deb", proof: "", ..GOMP };
    fetch(&plain, dir, None, progress)?;
    let deb = dir.join(plain.path);
    let all = std::fs::read(&deb).map_err(|e| Error::io(&deb, e))?;
    let (mut at, mut data) = (8, None);
    while let Some(head) = all.get(at..at + 60) {
        let text = |r: std::ops::Range<usize>| String::from_utf8_lossy(&head[r]).trim().to_string();
        let len: usize = text(48..58).parse().unwrap_or(0);
        if text(0..16).starts_with("data.tar") {
            data = all.get(at + 60..at + 60 + len);
            break;
        }
        at += 60 + len + len % 2;
    }
    let data = data.ok_or_else(|| Error::other("the package with the OpenMP library could not be read"))?;
    let tar = dir.join("download/openmp.tar.xz");
    std::fs::write(&tar, data).map_err(|e| Error::io(&tar, e))?;
    let lib = dir.join("lib");
    unpack(&GOMP, &tar, &dir.join("download/openmp"), progress)?;
    let found = find(&dir.join("download/openmp"), GOMP.proof).ok_or_else(|| Error::other("the package has no OpenMP library"))?;
    std::fs::create_dir_all(&lib).map_err(|e| Error::io(&lib, e))?;
    let to = lib.join("libgomp.so.1");
    std::fs::copy(&found, &to).map_err(|e| Error::io(&to, e))?;
    _ = std::fs::remove_dir_all(dir.join("download/openmp"));
    _ = std::fs::remove_file(&deb);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_complete() {
        for f in FILES {
            assert!(f.url.starts_with("https://") && f.sha256.len() == 64 && f.bytes > 1_000_000 && !f.licence.is_empty(), "{f:?}");
            // pinned: no link that changes under our feet
            assert!(!f.url.contains("/main/") && !f.url.contains("latest"), "{}", f.url);
        }
        let sum = |p| files(p).map(|f| f.bytes).sum::<u64>();
        assert_eq!((size(sum(Pack::Draft)), size(sum(Pack::Good)), size(sum(Pack::Words))), ("8.0 GB".into(), "2.8 GB".into(), "7.2 GB".into()));
    }
    #[test]
    fn a_wrong_file_is_refused() {
        let d = std::env::temp_dir().join(format!("genga-gen-setup-{}", std::process::id()));
        std::fs::create_dir_all(d.join("from")).unwrap();
        std::fs::write(d.join("from/x.gguf"), b"hello").unwrap();
        let f = File { pack: Pack::Draft, path: "models/x.gguf", url: "https://example.org/x.gguf", bytes: 5, sha256: "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824", what: "", licence: "", proof: "" };
        let to = d.join("to");
        fetch(&f, &to, Some(&d.join("from")), &mut |_, _| true).unwrap();
        assert!(f.is_here(&to));
        // same length, other content
        std::fs::remove_file(d.join("from/x.gguf")).unwrap();
        std::fs::write(d.join("from/x.gguf"), b"jello").unwrap();
        std::fs::remove_file(to.join("models/x.gguf")).unwrap();
        let e = fetch(&f, &to, Some(&d.join("from")), &mut |_, _| true).unwrap_err().to_string();
        assert!(e.contains("checksum") && !f.is_here(&to), "{e}");
        let e = fetch(&f, &to, Some(&d.join("nowhere")), &mut |_, _| true).unwrap_err().to_string();
        assert!(e.contains("leave out"), "{e}");
        std::fs::remove_dir_all(&d).unwrap();
    }
}
