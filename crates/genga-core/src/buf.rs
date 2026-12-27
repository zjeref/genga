//! `Buf<T>`: a `Vec<T>` that is free to clone. Meshes are made of these, so copying a mesh (for undo,
//! for a modifier that only moves vertices) shares every array that did not change.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use std::{ops::Deref, sync::Arc};

pub struct Buf<T>(Arc<Vec<T>>);

impl<T> Buf<T> {
    pub fn new() -> Self {
        Buf(Arc::new(Vec::new()))
    }
    /// Same allocation? Cheap "did this change" test for caches.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    /// Stable while nobody mutates it; use as a cache key together with keeping a clone alive.
    pub fn id(&self) -> usize {
        Arc::as_ptr(&self.0) as usize
    }
}
impl<T: Clone> Buf<T> {
    /// Mutable access; copies first if the data is shared.
    pub fn make_mut(&mut self) -> &mut Vec<T> {
        Arc::make_mut(&mut self.0)
    }
    pub fn into_vec(self) -> Vec<T> {
        Arc::try_unwrap(self.0).unwrap_or_else(|a| (*a).clone())
    }
}
impl<T> Clone for Buf<T> {
    fn clone(&self) -> Self {
        Buf(self.0.clone())
    }
}
impl<T> Default for Buf<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T> Deref for Buf<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.0
    }
}
impl<T> From<Vec<T>> for Buf<T> {
    fn from(v: Vec<T>) -> Self {
        Buf(Arc::new(v))
    }
}
impl<T> FromIterator<T> for Buf<T> {
    fn from_iter<I: IntoIterator<Item = T>>(it: I) -> Self {
        Buf(Arc::new(it.into_iter().collect()))
    }
}
impl<'a, T> IntoIterator for &'a Buf<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl<T: std::fmt::Debug> std::fmt::Debug for Buf<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.len() <= 16 { self.0.fmt(f) } else { write!(f, "[{} items]", self.len()) }
    }
}
impl<T: PartialEq> PartialEq for Buf<T> {
    fn eq(&self, o: &Self) -> bool {
        self.ptr_eq(o) || self.0 == o.0
    }
}

/// Arrays up to this many items are written as plain JSON (readable, editable by hand);
/// longer ones as `"z:<base64 of deflated little-endian bytes>"`.
const INLINE: usize = 64;

impl<T: Serialize + bytemuck::NoUninit> Serialize for Buf<T> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        if self.len() <= INLINE {
            return self.0.serialize(s);
        }
        use base64::Engine;
        use std::io::Write;
        let bytes: &[u8] = bytemuck::cast_slice(self);
        let mut z = flate2::write::ZlibEncoder::new(Vec::with_capacity(bytes.len() / 2), flate2::Compression::fast());
        z.write_all(bytes).map_err(serde::ser::Error::custom)?;
        let z = z.finish().map_err(serde::ser::Error::custom)?;
        s.serialize_str(&format!("z:{}", base64::engine::general_purpose::STANDARD.encode(z)))
    }
}
impl<'de, T: DeserializeOwned + bytemuck::AnyBitPattern> Deserialize<'de> for Buf<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged, bound = "T: DeserializeOwned")]
        enum Repr<T> {
            Packed(String),
            Plain(Vec<T>),
        }
        use base64::Engine;
        use serde::de::Error;
        use std::io::Read;
        match Repr::<T>::deserialize(d)? {
            Repr::Plain(v) => Ok(v.into()),
            Repr::Packed(s) => {
                let s = s.strip_prefix("z:").ok_or_else(|| D::Error::custom("packed array must start with \"z:\""))?;
                let z = base64::engine::general_purpose::STANDARD.decode(s).map_err(D::Error::custom)?;
                let mut bytes = Vec::new();
                flate2::read::ZlibDecoder::new(&z[..]).read_to_end(&mut bytes).map_err(D::Error::custom)?;
                let size = std::mem::size_of::<T>();
                if size == 0 || bytes.len() % size != 0 {
                    return Err(D::Error::custom("packed array has a wrong length"));
                }
                Ok(bytes.chunks_exact(size).map(bytemuck::pod_read_unaligned).collect())
            }
        }
    }
}
