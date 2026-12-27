//! The networks: what they are for, where they come from, their licence, and the folder they are in.

use genga_core::{Error, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::Duration,
};

/// One file of weights.
pub struct Model {
    pub key: &'static str,
    pub name: &'static str,
    /// which operators need it
    pub used_for: &'static str,
    pub url: &'static str,
    /// of the file at `url`
    pub bytes: u64,
    pub sha256: &'static str,
    /// `url` is a zip archive with one .onnx file in it
    pub zipped: bool,
    pub license: &'static str,
    /// what is known about the terms of the pictures it learned from; docs/licences.md has the details
    pub data: &'static str,
    /// page that states the licence
    pub source: &'static str,
}

pub const PERSON: &str = "person";
pub const BODY: &str = "body";
pub const LIFT: &str = "lift";
pub const HAND: &str = "hand";
pub const FACE: &str = "face";
pub const DEPTH: &str = "depth";
pub const WORDS: &str = "words";

/// People, faces, hands and names of things: the pictures came with conditions.
pub const TERMS: &str = "trained on pictures with non-commercial terms, check before you sell";

pub const MODELS: &[Model] = &[
    Model {
        key: PERSON,
        name: "YOLOX-m HumanArt (finds people, photographed or drawn)",
        used_for: "motion.from_video",
        url: "https://download.openmmlab.com/mmpose/v1/projects/rtmposev1/onnx_sdk/yolox_m_8xb8-300e_humanart-c2c7a14a.zip",
        bytes: 94_223_081,
        sha256: "a000224fd8ba283202bc62d4a5fcdfe353adb9f468777dbac1ea2ada2093adde",
        zipped: true,
        license: "Apache-2.0",
        data: TERMS,
        source: "https://github.com/open-mmlab/mmpose/tree/main/projects/rtmpose",
    },
    Model {
        key: BODY,
        name: "RTMW-l (133 points of body, feet, hands and face)",
        used_for: "asset.rig, character.rig, motion.from_video",
        url: "https://download.openmmlab.com/mmpose/v1/projects/rtmw/onnx_sdk/rtmw-dw-x-l_simcc-cocktail14_270e-384x288_20231122.zip",
        bytes: 213_433_855,
        sha256: "a87e1af41a0a067776dba7d46e1c21c8f6e9f18e247e0e606718dd1f31e96ffd",
        zipped: true,
        license: "Apache-2.0",
        data: TERMS,
        source: "https://github.com/open-mmlab/mmpose/tree/main/projects/rtmpose",
    },
    Model {
        key: LIFT,
        name: "RTMW3D-x (how far in front or behind the points are)",
        used_for: "motion.from_video",
        url: "https://huggingface.co/Soykaf/RTMW3D-x/resolve/a4f0d54c52ee44ee4e1dda1936d714490c6234d2/onnx/rtmw3d-x_8xb64_cocktail14-384x288-b0a0eab7_20240626.onnx",
        bytes: 369_330_857,
        sha256: "4a289c0e99d47eb595e99679d9d4a2d1def1b4241f9adcbafba44b9ff585ebcd",
        zipped: false,
        license: "Apache-2.0",
        data: TERMS,
        source: "https://github.com/open-mmlab/mmpose/tree/main/projects/rtmpose3d",
    },
    Model {
        key: HAND,
        name: "RTMPose-m Hand5 (21 points of a hand)",
        used_for: "asset.rig, character.rig, motion.from_video",
        url: "https://download.openmmlab.com/mmpose/v1/projects/rtmposev1/onnx_sdk/rtmpose-m_simcc-hand5_pt-aic-coco_210e-256x256-74fb594_20230320.zip",
        bytes: 51_270_352,
        sha256: "45c9e1aa21b8fe33859973c49bce4647645d312e7a226e398a42f9137d44a56d",
        zipped: true,
        license: "Apache-2.0",
        data: TERMS,
        source: "https://github.com/open-mmlab/mmpose/tree/main/projects/rtmpose",
    },
    Model {
        key: FACE,
        name: "RTMPose-m Face6 (106 points of a face)",
        used_for: "asset.rig, character.rig, motion.from_video",
        url: "https://download.openmmlab.com/mmpose/v1/projects/rtmposev1/onnx_sdk/rtmpose-m_simcc-face6_pt-in1k_120e-256x256-72a37400_20230529.zip",
        bytes: 63_241_929,
        sha256: "810bc4821dca7d4f2c3f5640696952696d22a31be3b61fd6d17311f25cffe72a",
        zipped: true,
        license: "Apache-2.0",
        data: TERMS,
        source: "https://github.com/open-mmlab/mmpose/tree/main/projects/rtmpose",
    },
    Model {
        key: WORDS,
        name: "CLIP ViT-B/32, the half that sees (says what a thing is)",
        used_for: "asset.rig",
        url: "https://huggingface.co/Xenova/clip-vit-base-patch32/resolve/6b7c523703ae26e39be4b03774966f8571c7f523/onnx/vision_model_q4.onnx",
        bytes: 63_642_858,
        sha256: "0769eb1d2f6f68927bbfa6e5330df4c4c3c112f89cd43eae28baafa9e6bd34b4",
        zipped: false,
        license: "MIT",
        data: TERMS,
        source: "https://github.com/openai/CLIP/blob/main/LICENSE",
    },
    Model {
        key: DEPTH,
        name: "Depth Anything V2 Small (how far away everything in a picture is)",
        used_for: "image.depth, camera.match",
        url: "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/4472b7362082ad9968fee890ca0f1e5aca36b93d/onnx/model.onnx",
        bytes: 99_060_839,
        sha256: "afb6a5c28f3b6bf1618c6e43f02073ef9dfdc70e937502d51603e57b0a1df10c",
        zipped: false,
        license: "Apache-2.0",
        data: "the page names no terms for the training pictures",
        source: "https://huggingface.co/depth-anything/Depth-Anything-V2-Small",
    },
];

pub fn model(key: &str) -> &'static Model {
    MODELS.iter().find(|m| m.key == key).expect("a key of this file")
}

/// Where the weights are: `$GENGA_VISION_DIR`, else `genga/vision` in the user's data folder.
pub fn folder() -> PathBuf {
    if let Some(d) = std::env::var_os("GENGA_VISION_DIR").filter(|d| !d.is_empty()) {
        return d.into();
    }
    let data = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| std::env::home_dir().map(|h| h.join(".local/share"))).unwrap_or_else(std::env::temp_dir);
    data.join("genga/vision")
}

/// Are these on this computer? If not, the error says how to get them.
pub fn need(keys: &[&str]) -> Result<()> {
    let missing: Vec<&Model> = keys.iter().map(|k| model(k)).filter(|m| !m.ready()).collect();
    if missing.is_empty() {
        return Ok(());
    }
    let list: Vec<&str> = missing.iter().map(|m| m.key).collect();
    Err(Error::invalid(format!(
        "this needs {} that {} not on this computer yet: {} ({:.0} MB, {}{}). `vision.setup` tells more about them; `vision.setup` with {{\"models\": {}, \"confirm\": true}} downloads them",
        if list.len() == 1 { "a network" } else { "networks" },
        if list.len() == 1 { "is" } else { "are" },
        missing.iter().map(|m| m.name).collect::<Vec<_>>().join(", "),
        missing.iter().map(|m| m.bytes).sum::<u64>() as f64 / 1e6,
        missing.iter().map(|m| m.license).collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(" and "),
        if missing.iter().any(|m| m.data == TERMS) { format!("; {TERMS}") } else { String::new() },
        genga_core::json!(list)
    )))
}

impl Model {
    pub fn path(&self) -> PathBuf {
        folder().join(format!("{}-{}.onnx", self.key, &self.sha256[..8]))
    }
    fn part(&self) -> PathBuf {
        self.path().with_extension("part")
    }
    /// The file is complete: it only gets its name once its checksum was right.
    pub fn ready(&self) -> bool {
        self.path().is_file()
    }
    /// Bytes of an interrupted download.
    pub fn begun(&self) -> u64 {
        self.part().metadata().map_or(0, |m| m.len())
    }
    /// Download, check and unpack. Continues where an earlier try stopped. `progress` gets the bytes
    /// so far; returning `false` stops it.
    pub fn fetch(&self, progress: &mut dyn FnMut(u64) -> bool) -> Result<()> {
        if self.ready() {
            return Ok(());
        }
        let (part, dir) = (self.part(), folder());
        std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        let io = |e| Error::io(&part, e);
        let mut f = File::options().create(true).append(true).read(true).open(&part).map_err(io)?;
        let mut have = f.metadata().map_err(io)?.len();
        if have > self.bytes {
            f.set_len(0).map_err(io)?;
            have = 0;
        }
        let agent: ureq::Agent = ureq::Agent::config_builder().timeout_connect(Some(Duration::from_secs(20))).timeout_recv_response(Some(Duration::from_secs(60))).build().into();
        let mut tries = 0;
        while have < self.bytes {
            let before = have;
            match self.receive(&agent, &mut f, &mut have, progress) {
                Ok(true) => {}
                Ok(false) => return Err(Error::other("cancelled; the next vision.setup continues from here")),
                Err(e) => {
                    tries = if have > before { 1 } else { tries + 1 };
                    if tries > 3 {
                        return Err(Error::other(format!("{}: {e}. {:.0} of {:.0} MB are here; run vision.setup again to continue", self.url, have as f64 / 1e6, self.bytes as f64 / 1e6)));
                    }
                    std::thread::sleep(Duration::from_secs(tries));
                }
            }
        }
        f.seek(SeekFrom::Start(0)).map_err(io)?;
        let sum = checksum(&mut f).map_err(io)?;
        drop(f);
        if sum != self.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err(Error::other(format!("{} is not the expected file (checksum {sum}, expected {}); it was deleted", self.url, self.sha256)));
        }
        if self.zipped {
            let out = self.path().with_extension("unpacked");
            unzip_onnx(&part, &out)?;
            std::fs::rename(&out, self.path()).map_err(|e| Error::io(&out, e))?;
            let _ = std::fs::remove_file(&part);
        } else {
            std::fs::rename(&part, self.path()).map_err(io)?;
        }
        Ok(())
    }
    /// `Ok(false)` = stopped by `progress`.
    fn receive(&self, agent: &ureq::Agent, f: &mut File, have: &mut u64, progress: &mut dyn FnMut(u64) -> bool) -> std::result::Result<bool, String> {
        let mut req = agent.get(self.url);
        if *have > 0 {
            req = req.header("Range", format!("bytes={have}-"));
        }
        let mut r = req.call().map_err(|e| e.to_string())?;
        if *have > 0 && r.status() != 206 {
            // this server starts over
            f.set_len(0).map_err(|e| e.to_string())?;
            *have = 0;
        }
        let mut body = r.body_mut().as_reader();
        let mut buf = vec![0; 1 << 18];
        loop {
            if !progress(*have) {
                return Ok(false);
            }
            let n = body.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                return if *have >= self.bytes { Ok(true) } else { Err("the connection ended early".into()) };
            }
            f.write_all(&buf[..n]).map_err(|e| format!("cannot write: {e}"))?;
            *have += n as u64;
        }
    }
    /// Take a file that was downloaded by other means.
    pub fn adopt(&self, file: &Path) -> Result<()> {
        let mut f = File::open(file).map_err(|e| Error::io(file, e))?;
        let sum = checksum(&mut f).map_err(|e| Error::io(file, e))?;
        if sum != self.sha256 {
            return Err(Error::invalid(format!("{} is not {} (checksum {sum}, expected {})", file.display(), self.url, self.sha256)));
        }
        let dir = folder();
        std::fs::create_dir_all(&dir).map_err(|e| Error::io(&dir, e))?;
        let out = self.path().with_extension("unpacked");
        if self.zipped {
            unzip_onnx(file, &out)?;
        } else {
            std::fs::copy(file, &out).map_err(|e| Error::io(&out, e))?;
        }
        std::fs::rename(&out, self.path()).map_err(|e| Error::io(&out, e))
    }
}

fn checksum(f: &mut File) -> std::io::Result<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0; 1 << 20];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            return Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect());
        }
        h.update(&buf[..n]);
    }
}

/// The .onnx file of a zip archive.
fn unzip_onnx(zip: &Path, out: &Path) -> Result<()> {
    let bad = || Error::invalid(format!("{} is not a zip archive with an .onnx file", zip.display()));
    let io = |e| Error::io(zip, e);
    let mut f = File::open(zip).map_err(io)?;
    let len = f.metadata().map_err(io)?.len();
    let tail = len.min(66_000);
    let mut end = vec![0; tail as usize];
    f.seek(SeekFrom::Start(len - tail)).map_err(io)?;
    f.read_exact(&mut end).map_err(io)?;
    let u16_at = |b: &[u8], i: usize| b.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at = |b: &[u8], i: usize| b.get(i..i + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let at = end.windows(4).rposition(|w| w == b"PK\x05\x06").ok_or_else(bad)?;
    let (size, start) = (u32_at(&end, at + 12).ok_or_else(bad)?, u32_at(&end, at + 16).ok_or_else(bad)?);
    let mut dir = vec![0; size.min(1 << 24)];
    f.seek(SeekFrom::Start(start as u64)).map_err(io)?;
    f.read_exact(&mut dir).map_err(io)?;
    let mut i = 0;
    while dir.get(i..i + 4) == Some(b"PK\x01\x02") {
        let get = |o| u16_at(&dir, i + o).ok_or_else(bad);
        let (method, name, extra, comment) = (get(10)?, get(28)?, get(30)?, get(32)?);
        let (packed, local) = (u32_at(&dir, i + 20).ok_or_else(bad)?, u32_at(&dir, i + 42).ok_or_else(bad)?);
        if dir.get(i + 46..i + 46 + name).is_some_and(|n| n.ends_with(b".onnx")) {
            let mut head = [0; 30];
            f.seek(SeekFrom::Start(local as u64)).map_err(io)?;
            f.read_exact(&mut head).map_err(io)?;
            let skip = u16_at(&head, 26).unwrap() + u16_at(&head, 28).unwrap();
            f.seek(SeekFrom::Current(skip as i64)).map_err(io)?;
            let data = f.take(packed as u64);
            let mut to = File::create(out).map_err(|e| Error::io(out, e))?;
            let r = match method {
                0 => std::io::copy(&mut { data }, &mut to),
                8 => std::io::copy(&mut flate2::read::DeflateDecoder::new(data), &mut to),
                _ => return Err(bad()),
            };
            return r.map(drop).map_err(|e| Error::io(out, e));
        }
        i += 46 + name + extra + comment;
    }
    Err(bad())
}
