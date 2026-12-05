//! A `.vrm` file: a binary glTF 2.0 (a GLB), looked through as `vrm.ts` does
//! before anything is decoded (`checkGlb`): its header, its JSON, the files it
//! names and how much it holds. The accessors then read typed data out of its
//! binary chunk, as three.js's GLTFLoader does (integers as the GPU would hand
//! them to a shader: raw, or 0..1 when the accessor says they are normalized).

use serde_json::Value;
use std::fmt;

/// What a VRM may hold before it is decoded (`VRM_LIMITS`): a real avatar stays far below these (VRoid: about 27 M
/// pixels).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// Its JSON, in bytes.
    pub json: usize,
    /// A texture's side, in pixels.
    pub texture_side: u32,
    /// Its texels in all.
    pub texels: u64,
    /// Its vertices.
    pub vertices: usize,
}

/// `VRM_LIMITS`.
pub const VRM_LIMITS: Limits = Limits { json: 32 << 20, texture_side: 8192, texels: 512 << 20, vertices: 16 << 20 };

/// A file this player refuses (`LivLivError` in the web player): its code, and what is wrong with it in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Refused {
    pub code: &'static str,
    pub message: String,
}

impl Refused {
    pub fn new(code: &'static str, name: &str, why: impl Into<String>) -> Self {
        Refused { code, message: format!("LivLiv: {name} {}", why.into()) }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A GLB: its JSON, and the bytes its buffer views read.
pub struct Glb {
    /// The file's name, for when something in it turns out to be damaged.
    pub name: String,
    pub json: Value,
    /// The binary chunk, then each buffer held as a data URI, one after another (`buffer_at` says where each is).
    bin: Vec<u8>,
    buffer_at: Vec<(usize, usize)>,
}

/// One typed table in the binary chunk (`accessors[i]`).
pub struct Accessor<'a> {
    data: &'a [u8],
    /// Bytes from one element to the next.
    stride: usize,
    count: usize,
    component: u32,
    /// How many components an element has.
    pub n: usize,
    normalized: bool,
    /// The elements the file overwrites one by one (`sparse`), and their values.
    sparse: Option<Box<Sparse<'a>>>,
}

struct Sparse<'a> {
    indices: Vec<u32>,
    values: &'a [u8],
}

/// The compression this player has no decoder for (`COMPRESSED`).
const COMPRESSED: [(&str, &str); 3] =
    [("KHR_draco_mesh_compression", "Draco"), ("EXT_meshopt_compression", "Meshopt"), ("KHR_texture_basisu", "KTX2")];

/// `checkGlb`: a `.vrm` looked through as any file from anyone, before it is parsed: a GLB, nothing outside
/// itself, no compression this player can decode, and its images and meshes within `VRM_LIMITS`.
pub fn check_glb(bytes: &[u8], name: &str) -> Result<Glb, Refused> {
    let bad = |code, why: String| Refused::new(code, name, why);
    let head = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    if bytes.len() < 20 || head(0) != 0x46546c67 {
        return Err(bad("not-a-model", "is not a VRM: it should begin as a binary glTF does".into()));
    }
    let version = head(4);
    if version != 2 {
        return Err(bad("not-a-model", format!("is a glTF of version {version}, and VRM uses 2")));
    }
    let json_len = head(12) as usize;
    if head(16) != 0x4e4f534a {
        return Err(bad("invalid", "is damaged (no JSON where a binary glTF has it)".into()));
    }
    if json_len > VRM_LIMITS.json {
        return Err(bad("too-large", format!("is not one this player reads: its JSON has {json_len} bytes, more than {}", VRM_LIMITS.json)));
    }
    if 20 + json_len > bytes.len() {
        return Err(bad("invalid", "is damaged or cut short".into()));
    }
    // The JSON is UTF-8 with spaces at its end; what does not parse is damage.
    let text = String::from_utf8_lossy(&bytes[20..20 + json_len]);
    let json: Value = match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
        Ok(json) if json.is_object() => json,
        // Anything else that parses is read as nothing (as the web player does), and then fails for want of a VRM in it.
        Ok(_) => Value::Object(Default::default()),
        Err(_) => return Err(bad("invalid", "is damaged (its JSON does not parse)".into())),
    };
    let list = |key: &str| json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
    for entry in list("buffers").iter().chain(list("images")) {
        if let Some(uri) = entry.get("uri").and_then(Value::as_str).filter(|uri| !uri.starts_with("data:")) {
            return Err(bad(
                "invalid",
                format!("names a file outside itself ({}), and a .vrm has to hold everything it needs", uri.chars().take(80).collect::<String>()),
            ));
        }
    }
    for (ext, what) in COMPRESSED {
        if list("extensionsUsed").iter().any(|u| u.as_str() == Some(ext)) {
            return Err(bad(
                "missing-feature",
                format!("is compressed with {what}, and this player has no decoder for that. Export it uncompressed"),
            ));
        }
    }
    // Each accessor of positions is counted once, however many primitives share it.
    let mut positions = std::collections::BTreeSet::new();
    for mesh in list("meshes") {
        for primitive in mesh.get("primitives").and_then(Value::as_array).into_iter().flatten() {
            if let Some(i) = primitive.pointer("/attributes/POSITION").and_then(Value::as_u64) {
                positions.insert(i);
            }
        }
    }
    let count = |i: &u64| list("accessors").get(*i as usize).and_then(|a| a.get("count")).and_then(Value::as_u64).unwrap_or(0);
    let vertices: u64 = positions.iter().fold(0u64, |acc, i| acc.saturating_add(count(i)));
    if vertices > VRM_LIMITS.vertices as u64 {
        return Err(bad("too-large", format!("has {vertices} vertices, more than {}", VRM_LIMITS.vertices)));
    }
    // Where the binary chunk starts, and each picture's size from its first bytes.
    let binary = 20usize.checked_add(json_len).and_then(|n| n.checked_add(8)).ok_or_else(|| bad("invalid", "is damaged or cut short".into()))?;
    let mut texels = 0u64;
    let views = list("bufferViews");
    for image in list("images") {
        let view = match image.get("bufferView").and_then(Value::as_u64) {
            Some(i) => {
                let idx = usize::try_from(i).map_err(|_| bad("invalid", format!("is damaged (bufferViews[{i}] is not there)")))?;
                views.get(idx).ok_or_else(|| bad("invalid", format!("is damaged (bufferViews[{i}] is not there)")))?
            }
            None => continue,
        };
        let offset = usize::try_from(view.get("byteOffset").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(usize::MAX);
        let length = usize::try_from(view.get("byteLength").and_then(Value::as_u64).unwrap_or(0)).unwrap_or(usize::MAX);
        let start = binary.saturating_add(offset).min(bytes.len());
        let end = start.saturating_add(length).min(bytes.len());
        let Some([w, h]) = picture_size(&bytes[start..end]) else { continue };
        texels = texels.saturating_add(u64::from(w) * u64::from(h));
        if w > VRM_LIMITS.texture_side || h > VRM_LIMITS.texture_side || texels > VRM_LIMITS.texels {
            return Err(bad(
                "too-large",
                format!(
                    "has pictures too large for this player ({w} x {h}; {} px a side and {} pixels in all at most)",
                    VRM_LIMITS.texture_side, VRM_LIMITS.texels
                ),
            ));
        }
    }
    // The binary chunk, right after the JSON one, then whatever buffers hold as data URIs.
    let mut bin = Vec::new();
    let mut buffer_at = Vec::new();
    for (i, buffer) in list("buffers").iter().enumerate() {
        let start = bin.len();
        let held = |why: String| bad("invalid", format!("holds a buffer this player cannot read (buffers[{i}]): {why}"));
        match buffer.get("uri").and_then(Value::as_str) {
            None if i == 0 => {
                let len = if bytes.len() >= binary { head(binary - 8) as usize } else { 0 };
                bin.extend_from_slice(&bytes[binary.min(bytes.len())..(binary + len).min(bytes.len())]);
            }
            Some(uri) => {
                let (kind, payload) = uri.split_at(uri.find(',').unwrap_or(uri.len()));
                let Some(decoded) = base64(payload.strip_prefix(',').unwrap_or("")) else {
                    return Err(held("its data is not base64".into()));
                };
                if !kind.ends_with(";base64") {
                    return Err(held("its data is not base64".into()));
                }
                bin.extend_from_slice(&decoded);
            }
            _ => return Err(held("it is not in the file".into())),
        }
        buffer_at.push((start, bin.len()));
    }
    Ok(Glb { name: name.to_owned(), json, bin, buffer_at })
}

/// Width and height from the start of a PNG or a JPEG (other kinds: unknown, left to the decoder) (`pictureSize`).
fn picture_size(b: &[u8]) -> Option<[u32; 2]> {
    let u32_at = |at: usize| u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    let u16_at = |at: usize| u16::from_be_bytes([b[at], b[at + 1]]);
    if b.len() >= 24 && u32_at(0) == 0x89504e47 {
        return Some([u32_at(16), u32_at(20)]);
    }
    if b.len() < 4 || u16_at(0) != 0xffd8 {
        return None;
    }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xff {
            i += 1;
            continue;
        }
        let m = b[i + 1];
        if (0xc0..=0xcf).contains(&m) && m != 0xc4 && m != 0xc8 && m != 0xcc {
            return Some([u32::from(u16_at(i + 7)), u32::from(u16_at(i + 5))]);
        }
        i += 2 + usize::from(u16_at(i + 2));
    }
    None
}

/// The bytes a base64 text holds.
pub(crate) fn base64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut carry = [0u8; 4];
    let mut have = 0;
    for c in text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        carry[have] = value(c)?;
        have += 1;
        if have == 4 {
            out.extend_from_slice(&[carry[0] << 2 | carry[1] >> 4, carry[1] << 4 | carry[2] >> 2, carry[2] << 6 | carry[3]]);
            have = 0;
        }
    }
    match have {
        2 => out.push(carry[0] << 2 | carry[1] >> 4),
        3 => out.extend_from_slice(&[carry[0] << 2 | carry[1] >> 4, carry[1] << 4 | carry[2] >> 2]),
        _ => {}
    }
    Some(out)
}

/// How many bytes one component of a kind takes.
fn size_of(component: u32) -> usize {
    match component {
        5120 | 5121 => 1,
        5122 | 5123 => 2,
        _ => 4,
    }
}

/// One component, as the 32 bits it was written with.
fn read(b: &[u8], at: usize, component: u32) -> u32 {
    let b = b.get(at..at + size_of(component)).unwrap_or(&[0; 4][..size_of(component)]);
    match component {
        5120 => i8::from_le_bytes([b[0]]) as u32,
        5121 => b[0] as u32,
        5122 => i16::from_le_bytes([b[0], b[1]]) as u32,
        5123 => u16::from_le_bytes([b[0], b[1]]) as u32,
        _ => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
    }
}

/// One component as a float, as a shader would have it: `normalized`, or the integer itself.
fn as_float(bits: u32, component: u32, normalized: bool) -> f32 {
    match (component, normalized) {
        (5126, _) => f32::from_bits(bits),
        (5120, true) => (bits as i8 as f32 / 127.0).max(-1.0),
        (5121, true) => bits as f32 / 255.0,
        (5122, true) => (bits as i16 as f32 / 32767.0).max(-1.0),
        (5123, true) => bits as f32 / 65535.0,
        _ => bits as f32,
    }
}

impl Glb {
    /// `a.b[2].c` of the JSON (a JSON pointer), as whatever is there.
    pub fn at(&self, path: &str) -> Option<&Value> {
        self.json.pointer(path)
    }

    /// A list of the JSON (`meshes`, `nodes`, ...), empty when it is not there.
    pub fn list(&self, key: &str) -> &[Value] {
        self.json.get(key).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }

    /// What a picture (`images[index]`) holds: its buffer view's bytes, or its data URI decoded; None when the
    /// file does not hold it whole.
    pub(crate) fn picture(&self, index: usize) -> Option<Vec<u8>> {
        let image = self.list("images").get(index)?;
        let number = |value: Option<&Value>| value.and_then(Value::as_u64);
        match number(image.get("bufferView")) {
            Some(view) => {
                let view = self.list("bufferViews").get(usize::try_from(view).ok()?)?;
                let buffer = self.buffer_at.get(usize::try_from(number(view.get("buffer")).unwrap_or(0)).ok()?)?;
                let start = usize::try_from(number(view.get("byteOffset")).unwrap_or(0)).ok()?;
                let end = start.checked_add(usize::try_from(number(view.get("byteLength")).unwrap_or(0)).ok()?)?;
                self.bin.get(buffer.0.checked_add(start)?..buffer.0.checked_add(end)?).map(<[u8]>::to_vec)
            }
            None => image.get("uri").and_then(Value::as_str).and_then(|uri| uri.split_once(',')).and_then(|(_, payload)| base64(payload)),
        }
    }

    /// Accessor `index`: its bytes, and what it holds. Refused as damage when it reads outside the file.
    pub fn accessor(&self, index: usize) -> Result<Accessor<'_>, Refused> {
        let damaged = |what: String| Refused::new("invalid", &self.name, format!("is damaged ({what})"));
        let accessor = self.list("accessors").get(index).ok_or_else(|| damaged(format!("accessors[{index}] is not there")))?;
        let component = accessor.get("componentType").and_then(Value::as_u64).unwrap_or(0) as u32;
        let n = match accessor.get("type").and_then(Value::as_str) {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            Some("MAT2") => 4,
            Some("MAT3") => 9,
            Some("MAT4") => 16,
            _ => return Err(damaged(format!("accessors[{index}] is of a type this player does not read"))),
        };
        if !matches!(component, 5120..=5123 | 5125 | 5126) {
            return Err(damaged(format!("accessors[{index}] is of a component type this player does not read")));
        }
        let count_raw = accessor.get("count").and_then(Value::as_u64).unwrap_or(0);
        let count = usize::try_from(count_raw)
            .ok()
            .filter(|&c| c <= VRM_LIMITS.vertices && c.checked_mul(n).is_some_and(|total| total <= VRM_LIMITS.vertices * 4))
            .ok_or_else(|| Refused::new("too-large", &self.name, format!("has an accessor too large (accessors[{index}] count {count_raw})")))?;
        let size = size_of(component);
        // Without a view of its own, an accessor is all zeros until its sparse table fills it.
        let (data, stride) = match accessor.get("bufferView").and_then(Value::as_u64) {
            Some(view) => self.view(Some(view), accessor.get("byteOffset").and_then(Value::as_u64), count, n, size)?,
            None => (&[][..], 0),
        };
        let sparse = accessor.get("sparse").map(|sparse| -> Result<_, Refused> {
            let entries_raw = sparse.get("count").and_then(Value::as_u64).unwrap_or(0);
            let entries = usize::try_from(entries_raw)
                .ok()
                .filter(|&e| e <= count)
                .ok_or_else(|| damaged(format!("accessors[{index}] sparse count exceeds accessor count")))?;
            let indices = sparse.get("indices");
            let kind = indices.and_then(|i| i.get("componentType")).and_then(Value::as_u64).unwrap_or(5125) as u32;
            let (index_bytes, stride) = self.view(
                indices.and_then(|i| i.get("bufferView")).and_then(Value::as_u64),
                indices.and_then(|i| i.get("byteOffset")).and_then(Value::as_u64),
                entries,
                1,
                size_of(kind),
            )?;
            let values = sparse.get("values");
            let (bytes, _) = self.view(
                values.and_then(|v| v.get("bufferView")).and_then(Value::as_u64),
                values.and_then(|v| v.get("byteOffset")).and_then(Value::as_u64),
                entries,
                n,
                size,
            )?;
            Ok(Box::new(Sparse { indices: (0..entries).map(|k| read(index_bytes, k * stride, kind)).collect(), values: bytes }))
        });
        Ok(Accessor {
            data,
            stride,
            count,
            component,
            n,
            normalized: accessor.get("normalized").and_then(Value::as_bool).unwrap_or(false),
            sparse: sparse.transpose()?,
        })
    }

    /// Where a buffer view's bytes are, and how long an element's are there: `count` elements of `n` components.
    fn view(&self, view: Option<u64>, offset: Option<u64>, count: usize, n: usize, size: usize) -> Result<(&[u8], usize), Refused> {
        let damaged = |what: String| Refused::new("invalid", &self.name, format!("is damaged ({what})"));
        let view_raw = view.ok_or_else(|| damaged("a bufferView is not there".into()))?;
        let view = usize::try_from(view_raw).map_err(|_| damaged(format!("bufferViews[{view_raw}] is not there")))?;
        let entry = self.list("bufferViews").get(view).ok_or_else(|| damaged(format!("bufferViews[{view}] is not there")))?;
        let buf_idx = usize::try_from(entry.get("buffer").and_then(Value::as_u64).unwrap_or(0))
            .map_err(|_| damaged(format!("bufferViews[{view}] names a buffer that is not there")))?;
        let buffer = self
            .buffer_at
            .get(buf_idx)
            .ok_or_else(|| damaged(format!("bufferViews[{view}] names a buffer that is not there")))?;
        let bytes = &self.bin[buffer.0..buffer.1];
        let view_offset = usize::try_from(entry.get("byteOffset").and_then(Value::as_u64).unwrap_or(0))
            .map_err(|_| damaged(format!("bufferViews[{view}] reads outside the file")))?;
        let acc_offset = usize::try_from(offset.unwrap_or(0))
            .map_err(|_| damaged(format!("bufferViews[{view}] reads outside the file")))?;
        let start = view_offset
            .checked_add(acc_offset)
            .ok_or_else(|| damaged(format!("bufferViews[{view}] reads outside the file")))?;
        let elem = size
            .checked_mul(n)
            .ok_or_else(|| damaged(format!("bufferViews[{view}] reads outside the file")))?;
        let stride = match entry.get("byteStride").and_then(Value::as_u64) {
            Some(s) => usize::try_from(s)
                .map_err(|_| damaged(format!("bufferViews[{view}] reads outside the file")))?
                .max(elem),
            None => elem,
        };
        let needed = if count == 0 {
            0
        } else {
            stride
                .checked_mul(count - 1)
                .and_then(|s| s.checked_add(elem))
                .ok_or_else(|| damaged(format!("bufferViews[{view}] reads outside the file")))?
        };
        let end = start
            .checked_add(needed)
            .ok_or_else(|| damaged(format!("bufferViews[{view}] reads outside the file")))?;
        if end > bytes.len() {
            return Err(damaged(format!("bufferViews[{view}] reads outside the file")));
        }
        Ok((&bytes[start..], stride))
    }
}

impl<'a> Accessor<'a> {
    /// How many elements there are.
    pub fn count(&self) -> usize {
        self.count
    }

    /// Component `i` of the table (counting every element's in turn).
    fn component(&self, i: usize) -> u32 {
        read(self.data, (i / self.n) * self.stride + (i % self.n) * size_of(self.component), self.component)
    }

    /// Every component as a float: `count` elements of `n` each, in order.
    pub fn floats(&self) -> Vec<f32> {
        let mut out: Vec<f32> = (0..self.count * self.n).map(|i| as_float(self.component(i), self.component, self.normalized)).collect();
        if let Some(sparse) = &self.sparse {
            for (k, index) in sparse.indices.iter().enumerate() {
                let at = *index as usize * self.n;
                if at >= out.len() {
                    continue;
                }
                for (c, v) in out[at..at + self.n].iter_mut().enumerate() {
                    *v = as_float(read(sparse.values, (k * self.n + c) * size_of(self.component), self.component), self.component, self.normalized);
                }
            }
        }
        out
    }

    /// Every component as an integer: the corners of a primitive's triangles, the joints of a skin.
    pub fn ints(&self) -> Vec<u32> {
        let mut out: Vec<u32> = (0..self.count * self.n).map(|i| self.component(i)).collect();
        if let Some(sparse) = &self.sparse {
            for (k, index) in sparse.indices.iter().enumerate() {
                let at = *index as usize * self.n;
                if at >= out.len() {
                    continue;
                }
                for (c, v) in out[at..at + self.n].iter_mut().enumerate() {
                    *v = read(sparse.values, (k * self.n + c) * size_of(self.component), self.component);
                }
            }
        }
        out
    }

    /// `count` 4x4 matrices, column-major as three.js keeps them (a skin's inverse bind matrices).
    pub fn mat4s(&self) -> Vec<[f32; 16]> {
        self.floats().as_chunks::<16>().0.to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `checkGlb` says of a spoiled fixture, under its own name.
    fn refused(fixture: &str) -> Refused {
        check_glb(&std::fs::read(format!("tests/golden/vrm/{fixture}")).unwrap(), fixture).err().expect("it loads")
    }

    #[test]
    fn what_the_web_player_refuses_it_refuses_alike() {
        // its words, as long as they are the web player's (that one can take a decoder this player cannot)
        let draco = refused("tiny-draco.vrm");
        let want: Value = serde_json::from_str(include_str!("../tests/golden/vrm-draco.json")).unwrap();
        let want = want["error"]["message"].as_str().unwrap();
        let shared = draco.message.chars().zip(want.chars()).take_while(|(a, b)| a == b).count();
        assert_eq!(draco.code, "missing-feature");
        assert!(shared >= 52, "{} vs {want}", draco.message);
        // the same of a KTX2 picture: only the codec's name is the file's own
        let basisu = refused("tiny-basisu.vrm");
        let want: Value = serde_json::from_str(include_str!("../tests/golden/vrm-basisu.json")).unwrap();
        let want = want["error"]["message"].as_str().unwrap();
        let shared = basisu.message.chars().zip(want.chars()).take_while(|&(a, b)| a == b).count();
        assert_eq!(basisu.code, "missing-feature");
        assert!(shared >= 52, "{} vs {want}", basisu.message);
        for (fixture, golden) in [("tiny-outside.vrm", "vrm-outside"), ("tiny-big.vrm", "vrm-big")] {
            let got = refused(fixture);
            let want: Value = serde_json::from_str(&std::fs::read_to_string(format!("tests/golden/{golden}.json")).unwrap()).unwrap();
            assert_eq!(got.code, want["error"]["code"].as_str().unwrap(), "{}", got.message);
            assert_eq!(got.message, want["error"]["message"].as_str().unwrap());
        }
    }

    #[test]
    fn a_good_file_opens_and_its_accessors_read() {
        let glb = check_glb(&std::fs::read("tests/golden/vrm/tiny1.vrm").unwrap(), "tiny1.vrm").unwrap();
        assert_eq!(glb.list("nodes").len(), 19);
        let p = glb.accessor(0).unwrap();
        assert_eq!((p.count(), p.n), (8, 3));
        assert_eq!(&p.floats()[..6], &[-0.5, -0.5, -0.5, 0.5, -0.5, -0.5]);
        assert_eq!(
            glb.accessor(1).unwrap().ints(),
            vec![0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 3, 7, 6, 3, 6, 2, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5]
        );
        // an accessor that is not there is damage, as one that reads outside the file is
        assert!(glb.accessor(2).is_err());
    }

    #[test]
    fn the_blender_shape_opens_too() {
        // a picture of one pixel, and a texture coordinate table on a view of its own
        let glb = check_glb(&std::fs::read("tests/golden/vrm/tiny1-mtoon.vrm").unwrap(), "tiny1-mtoon.vrm").unwrap();
        let uv = glb.accessor(2).unwrap();
        assert_eq!((uv.count(), uv.n), (8, 2));
        assert_eq!(uv.floats()[..4], [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(glb.at("/images/0/mimeType").and_then(Value::as_str), Some("image/png"));
        // and the picture's bytes are where its view says
        let view = &glb.list("bufferViews")[3];
        let start = view["byteOffset"].as_u64().unwrap() as usize;
        let len = view["byteLength"].as_u64().unwrap() as usize;
        assert_eq!(len, 70);
        assert_eq!(&glb.bin[start..start + 4], &[0x89, b'P', b'N', b'G']);
    }

    #[test]
    fn a_damaged_file_is_said_to_be() {
        let said = |bytes: &[u8]| check_glb(bytes, "x.vrm").map(|_| ()).unwrap_err().message;
        assert_eq!(said(b"glTF"), "LivLiv: x.vrm is not a VRM: it should begin as a binary glTF does");
        assert_eq!(
            said(b"glTF\x01\0\0\0\x28\0\0\0\x04\0\0\0JSON"),
            "LivLiv: x.vrm is a glTF of version 1, and VRM uses 2"
        );
        // JSON that does not parse
        let mut glb = std::fs::read("tests/golden/vrm/tiny1.vrm").unwrap();
        glb[20] = b'x';
        assert!(said(&glb).ends_with("is damaged (its JSON does not parse)"));
    }

    #[test]
    fn a_table_that_reads_outside_the_file_is_damage() {
        // the same file, saying its corners are a thousand times as many: they would run past its binary chunk
        let glb = std::fs::read("tests/golden/vrm/tiny1.vrm").unwrap();
        let json_len = u32::from_le_bytes([glb[12], glb[13], glb[14], glb[15]]) as usize;
        let json = String::from_utf8_lossy(&glb[20..20 + json_len]).replace("\"count\":8,", "\"count\":8000,");
        assert!(json.contains("\"count\":8000"));
        let mut out = glb[..20].to_vec();
        let padded = json.len() + (4 - json.len() % 4) % 4;
        out[12..16].copy_from_slice(&(padded as u32).to_le_bytes());
        out.extend_from_slice(json.as_bytes());
        out.resize(20 + padded, b' ');
        out.extend_from_slice(&glb[20 + json_len..]);
        // it is still a file, and only the table that reads too far is refused
        let glb = check_glb(&out, "x.vrm").unwrap();
        assert!(glb.accessor(1).is_ok());
        assert_eq!(glb.accessor(0).err().expect("it reads outside the file").message, "LivLiv: x.vrm is damaged (bufferViews[0] reads outside the file)");
    }

    fn build_glb(json: &Value, bin: &[u8]) -> Vec<u8> {
        let mut json_bytes = serde_json::to_vec(json).unwrap();
        while !json_bytes.len().is_multiple_of(4) {
            json_bytes.push(b' ');
        }
        let mut bin_bytes = bin.to_vec();
        while !bin_bytes.len().is_multiple_of(4) {
            bin_bytes.push(0);
        }
        let total = 12 + 8 + json_bytes.len() + 8 + bin_bytes.len();
        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&0x46546c67u32.to_le_bytes());
        out.extend_from_slice(&2u32.to_le_bytes());
        out.extend_from_slice(&(total as u32).to_le_bytes());
        out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x4e4f534au32.to_le_bytes());
        out.extend_from_slice(&json_bytes);
        out.extend_from_slice(&(bin_bytes.len() as u32).to_le_bytes());
        out.extend_from_slice(&0x004e4942u32.to_le_bytes());
        out.extend_from_slice(&bin_bytes);
        out
    }

    #[test]
    fn malformed_buffer_views_overflows_and_huge_unbacked_accessors_are_refused() {
        // Out-of-bounds image bufferView must return Err instead of panicking.
        let bad_img = build_glb(&serde_json::json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": 16 }],
            "bufferViews": [],
            "images": [{ "bufferView": 99, "mimeType": "image/png" }]
        }), &[0u8; 16]);
        assert_eq!(check_glb(&bad_img, "bad_img.vrm").err().expect("refused").code, "invalid");

        // Overflowing byteOffset + needed in accessor view() must return Err instead of wrapping/panicking.
        let overflow_acc = build_glb(&serde_json::json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": 16 }],
            "bufferViews": [{ "buffer": 0, "byteOffset": u64::MAX - 4, "byteLength": 16 }],
            "accessors": [{ "bufferView": 0, "byteOffset": 8, "componentType": 5126, "count": 1, "type": "VEC3" }]
        }), &[0u8; 16]);
        let glb = check_glb(&overflow_acc, "overflow.vrm").unwrap();
        assert_eq!(glb.accessor(0).err().expect("refused").code, "invalid");

        // Huge count on an accessor without a bufferView must be refused before allocating.
        let huge_unbacked = build_glb(&serde_json::json!({
            "asset": { "version": "2.0" },
            "buffers": [{ "byteLength": 4 }],
            "accessors": [{ "componentType": 5126, "count": 1_000_000_000u64, "type": "VEC3" }]
        }), &[0u8; 4]);
        let glb = check_glb(&huge_unbacked, "huge.vrm").unwrap();
        assert_eq!(glb.accessor(0).err().expect("refused").code, "too-large");
    }
}
