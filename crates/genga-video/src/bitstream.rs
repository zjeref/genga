//! Encoder output to what MP4 and WebM want: parameter sets apart, length prefixes instead of start
//! codes.

use crate::{Codec, mp4::bx};

/// NAL units of an Annex B stream (H.264, HEVC).
fn nals(b: &[u8]) -> Vec<&[u8]> {
    let mut starts = vec![];
    let mut i = 0;
    while i + 3 <= b.len() {
        if b[i + 2] > 1 {
            i += 3;
        } else if b[i..i + 3] == [0, 0, 1] {
            starts.push(i);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut v = vec![];
    for (k, s) in starts.iter().enumerate() {
        let end = starts.get(k + 1).copied().unwrap_or(b.len());
        let mut n = &b[s + 3..end];
        while let [rest @ .., 0] = n {
            n = rest;
        }
        if !n.is_empty() {
            v.push(n);
        }
    }
    v
}
fn is_parameter_set(codec: Codec, nal: &[u8]) -> bool {
    match codec {
        Codec::H264 => matches!(nal[0] & 31, 7 | 8),
        Codec::Hevc => matches!((nal[0] >> 1) & 63, 32..=34),
        Codec::Av1 => false,
    }
}
fn is_delimiter(codec: Codec, nal: &[u8]) -> bool {
    match codec {
        Codec::H264 => nal[0] & 31 == 9,
        Codec::Hevc => (nal[0] >> 1) & 63 == 35,
        Codec::Av1 => false,
    }
}

/// OBUs of an AV1 temporal unit: (type, whole OBU, payload).
pub fn obus(mut b: &[u8]) -> Vec<(u8, &[u8], &[u8])> {
    let mut v = vec![];
    while let Some(&h) = b.first() {
        let kind = (h >> 3) & 15;
        let mut head = 1 + ((h >> 2) & 1) as usize;
        let size = if h & 2 != 0 {
            let (mut n, mut k) = (0usize, 0);
            loop {
                let Some(&c) = b.get(head) else { return v };
                head += 1;
                n |= ((c & 127) as usize) << (7 * k);
                k += 1;
                if c & 128 == 0 || k == 8 {
                    break n;
                }
            }
        } else {
            b.len().saturating_sub(head)
        };
        let Some(all) = b.get(..head + size) else { return v };
        v.push((kind, all, &all[head..]));
        b = &b[head + size..];
    }
    v
}

/// One access unit as it is stored in a file. Parameter sets found on the way go to `header` when it
/// is still empty.
pub fn sample(codec: Codec, data: &[u8], header: &mut Vec<u8>) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 16);
    if codec == Codec::Av1 {
        let fresh = header.is_empty();
        for (kind, all, _) in obus(data) {
            if kind == 1 && fresh {
                *header = all.to_vec();
            }
            // temporal delimiters and padding stay out of files
            if kind != 2 && kind != 15 {
                out.extend(all);
            }
        }
        return out;
    }
    let fresh = header.is_empty();
    for n in nals(data) {
        if is_parameter_set(codec, n) {
            if fresh {
                header.extend([0, 0, 0, 1]);
                header.extend(n);
            }
        } else if !is_delimiter(codec, n) {
            out.extend((n.len() as u32).to_be_bytes());
            out.extend(n);
        }
    }
    out
}

/// From `avcC` / `hvcC` back to Annex B.
pub fn parameter_sets(codec: Codec, config: &[([u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut out = vec![];
    let get = |k: &[u8; 4]| config.iter().find(|c| &c.0 == k).map(|c| &c.1[..]).unwrap_or(&[]);
    let mut take = |b: &mut &[u8], n: usize| {
        for _ in 0..n {
            let Some(len) = b.get(..2).map(|l| u16::from_be_bytes([l[0], l[1]]) as usize) else { return };
            let Some(set) = b.get(2..2 + len) else { return };
            out.extend([0, 0, 0, 1]);
            out.extend(set);
            *b = &b[2 + len..];
        }
    };
    match codec {
        Codec::H264 => {
            let mut b = get(b"avcC").get(5..).unwrap_or(&[]);
            for _ in 0..2 {
                let n = b.first().map_or(0, |n| (n & 31) as usize);
                b = b.get(1..).unwrap_or(&[]);
                take(&mut b, n);
            }
        }
        Codec::Hevc => {
            let mut b = get(b"hvcC").get(22..).unwrap_or(&[]);
            let arrays = b.first().copied().unwrap_or(0);
            b = b.get(1..).unwrap_or(&[]);
            for _ in 0..arrays {
                let n = b.get(1..3).map_or(0, |n| u16::from_be_bytes([n[0], n[1]]) as usize);
                b = b.get(3..).unwrap_or(&[]);
                take(&mut b, n);
            }
        }
        Codec::Av1 => {}
    }
    out
}

/// Length prefixes (`prefix` bytes long) back to start codes.
pub fn annex_b(mut b: &[u8], prefix: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len() + 16);
    while b.len() > prefix {
        let n = b[..prefix].iter().fold(0, |n, b| n << 8 | *b as usize);
        let Some(nal) = b.get(prefix..prefix + n) else { break };
        out.extend([0, 0, 0, 1]);
        out.extend(nal);
        b = &b[prefix + n..];
    }
    out
}

/// Sample entry name and configuration box for MP4.
pub fn config(codec: Codec, header: &[u8]) -> Option<([u8; 4], Vec<u8>)> {
    let sets = nals(header);
    let with_len = |v: &mut Vec<u8>, n: &[u8]| {
        v.extend((n.len() as u16).to_be_bytes());
        v.extend(n);
    };
    match codec {
        Codec::H264 => {
            let sps = sets.iter().find(|n| n[0] & 31 == 7 && n.len() > 4)?;
            let pps: Vec<_> = sets.iter().filter(|n| n[0] & 31 == 8).collect();
            let mut c = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
            with_len(&mut c, sps);
            c.push(pps.len() as u8);
            pps.iter().for_each(|p| with_len(&mut c, p));
            if sps[1] >= 100 {
                c.extend([0xfd, 0xf8, 0xf8, 0]); // 4:2:0, 8 bit
            }
            Some((*b"avc1", bx(b"avcC", &[&c])))
        }
        Codec::Hevc => {
            let of = |t: u8| sets.iter().filter(|n| (n[0] >> 1) & 63 == t).copied().collect::<Vec<_>>();
            let sps = unescape(of(33).first()?);
            let mut c = vec![1];
            c.extend(sps.get(3..15)?); // profile, tier, level
            c.extend([0xf0, 0, 0xfc, 0xfd, 0xf8, 0xf8, 0, 0, 0x0f, 3]);
            for t in [32, 33, 34] {
                let n = of(t);
                c.push(0x80 | t);
                c.extend((n.len() as u16).to_be_bytes());
                n.iter().for_each(|n| with_len(&mut c, n));
            }
            Some((*b"hvc1", bx(b"hvcC", &[&c])))
        }
        Codec::Av1 => {
            let (_, all, body) = obus(header).into_iter().find(|o| o.0 == 1)?;
            Some((*b"av01", bx(b"av1C", &[&av1c(body), all])))
        }
    }
}
/// The four bytes that start `av1C` (MP4) and CodecPrivate (WebM), from a sequence header.
pub fn av1c(seq: &[u8]) -> [u8; 4] {
    let mut at = 0;
    let mut bits = |n: usize| {
        (0..n).fold(0u32, |v, _| {
            let b = seq.get(at / 8).map_or(0, |x| x >> (7 - at % 8) & 1);
            at += 1;
            v << 1 | b as u32
        })
    };
    let profile = bits(3);
    bits(1);
    let (mut level, mut tier) = (0, 0);
    if bits(1) == 1 {
        level = bits(5);
    } else {
        if bits(1) == 1 {
            bits(32);
            bits(32);
            if bits(1) == 1 {
                let zeros = (0..32).take_while(|_| bits(1) == 0).count();
                bits(zeros);
            }
            if bits(1) == 1 {
                bits(32);
                bits(15);
            }
        }
        bits(1); // initial display delay
        bits(5);
        bits(12);
        level = level.max(bits(5));
        if level > 7 {
            tier = bits(1);
        }
    }
    // 8 bit, 4:2:0, chroma on the left
    [0x81, (profile << 5 | level) as u8, (tier << 7 | 0b1101) as u8, 0]
}
/// Without the emulation prevention bytes.
fn unescape(n: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(n.len());
    for (i, b) in n.iter().enumerate() {
        if *b == 3 && i >= 2 && n[i - 1] == 0 && n[i - 2] == 0 {
            continue;
        }
        v.push(*b);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn annex_b_to_samples() {
        let sps = [0x67, 100, 0, 40, 9];
        let pps = [0x68, 7];
        let s = [&[0, 0, 0, 1][..], &sps, &[0, 0, 1], &pps, &[0, 0, 0, 1, 9, 16], &[0, 0, 0, 1, 0x65, 1, 2, 0, 0, 3, 1], &[0, 0, 1, 0x65, 5]].concat();
        let mut h = vec![];
        assert_eq!(sample(Codec::H264, &s, &mut h), [0, 0, 0, 7, 0x65, 1, 2, 0, 0, 3, 1, 0, 0, 0, 2, 0x65, 5]);
        let (k, c) = config(Codec::H264, &h).unwrap();
        assert_eq!((&k, &c[8..]), (b"avc1", &[1, 100, 0, 40, 0xff, 0xe1, 0, 5, 0x67, 100, 0, 40, 9, 1, 0, 2, 0x68, 7, 0xfd, 0xf8, 0xf8, 0][..]));
        assert!(config(Codec::H264, &[]).is_none());
    }
    #[test]
    fn obu_walk() {
        // delimiter, sequence header of 3 bytes, frame of 2
        let b = [0x12, 0, 0x0a, 3, 1, 2, 3, 0x32, 2, 8, 9];
        let mut h = vec![];
        assert_eq!(sample(Codec::Av1, &b, &mut h), [0x0a, 3, 1, 2, 3, 0x32, 2, 8, 9]);
        assert_eq!(h, [0x0a, 3, 1, 2, 3]);
        assert_eq!(obus(&b[..6]).len(), 1, "cut off data is left out");
    }
}
