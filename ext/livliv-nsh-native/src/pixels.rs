//! Decoded images: premultiplied RGBA with its mipmaps, as the frame targets
//! of NSH take them and as the web player uploads them.

/// An image decoded: every view showing the model uploads it on its next frame.
/// Only level 0 is kept in CPU memory; mipmap levels are generated on demand during GPU upload.
#[derive(Debug)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    /// RGBA8 pixels (premultiplied for `decode`, straight for `decode_straight`).
    pub rgba: Vec<u8>,
}

impl Pixels {
    /// Total number of mipmap levels from `(width, height)` down to `1 × 1`.
    pub fn mip_count(&self) -> u32 {
        let max_dim = self.width.max(self.height).max(1);
        u32::BITS - max_dim.leading_zeros()
    }

    /// Visits level 0 (`&self.rgba`) and each halved mip level down to `1 × 1` without retaining CPU mips.
    pub fn for_each_mip(&self, mut f: impl FnMut(u32, u32, u32, &[u8])) {
        let (mut w, mut h) = (self.width, self.height);
        f(0, w, h, &self.rgba);
        let mut level = 0u32;
        let mut prev: Option<Vec<u8>> = None;
        while w > 1 || h > 1 {
            let src: &[u8] = prev.as_deref().unwrap_or(&self.rgba);
            let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
            let next = halve(w, h, src, nw, nh);
            w = nw;
            h = nh;
            level += 1;
            f(level, w, h, &next);
            prev = Some(next);
        }
    }
}

/// Decodes `bytes` (WebP, PNG) to premultiplied RGBA and its mipmaps.
pub fn decode(bytes: Vec<u8>) -> Result<Pixels, String> {
    decode_with(bytes, true)
}

/// A picture as a texture shows it.
#[derive(Debug)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// RGBA8, straight.
    pub rgba: Vec<u8>,
}

/// Decodes `bytes` (PNG, JPEG, WebP) as it is drawn, the way a VRM's textures are: not premultiplied,
/// with no mipmaps of its own (the GPU makes them).
pub fn straight(bytes: &[u8]) -> Result<Picture, String> {
    let image = image::load_from_memory(bytes).map_err(|e| format!("a picture it shows cannot be decoded ({e})"))?.to_rgba8();
    let (width, height) = (image.width(), image.height());
    Ok(Picture { width, height, rgba: image.into_raw() })
}

/// Decodes `bytes` keeping the colour as it was drawn (`premultiply` false): what the player
/// reads the closed lash line from, where a colour is measured, not drawn.
pub fn decode_straight(bytes: Vec<u8>) -> Result<Pixels, String> {
    decode_with(bytes, false)
}

fn decode_with(bytes: Vec<u8>, premultiply: bool) -> Result<Pixels, String> {
    let image = image::load_from_memory(&bytes).map_err(|e| format!("not an image: {e}"))?;
    let image = image.to_rgba8();
    let (width, height) = (image.width(), image.height());
    let mut data = image.into_raw();
    if premultiply {
        for px in data.chunks_exact_mut(4) {
            let a = px[3] as u32;
            for c in &mut px[..3] {
                *c = ((*c as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Ok(Pixels { width, height, rgba: data })
}

/// The 2×2 box average of a level of `w` × `h` into `nw` × `nh` (an odd side's
/// last row and column average two).
fn halve(w: u32, h: u32, src: &[u8], nw: u32, nh: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        for x in 0..nw {
            let (x0, y0) = (x * 2, y * 2);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let mut sum = [0u32; 4];
            for (px, py) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
                let at = ((py * w + px) * 4) as usize;
                for k in 0..4 {
                    sum[k] += src[at + k] as u32;
                }
            }
            for s in sum {
                out.push(((s + 2) / 4) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use image::ImageEncoder;

    use super::*;

    /// A 4 × 4 PNG whose first pixel is (0, 255, 7) at half opacity: (0, 128, 4, 128) premultiplied.
    fn png() -> Vec<u8> {
        let pixels: Vec<u8> = (0..16).flat_map(|i| [i, 255 - i, 7, 128]).collect();
        let image = image::RgbaImage::from_raw(4, 4, pixels).expect("pixels");
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut std::io::Cursor::new(&mut png))
            .write_image(image.as_raw(), 4, 4, image::ExtendedColorType::Rgba8)
            .expect("a PNG");
        png
    }

    #[test]
    fn an_odd_level_halves_with_its_last_pixel_averaged_twice() {
        // One row of three: 0 and 100 average to 50, the last 200 is averaged with itself.
        let src: Vec<u8> = [[0, 0, 0, 0], [100, 100, 100, 255], [200, 200, 200, 255]]
            .into_iter()
            .flatten()
            .collect();
        assert_eq!(halve(3, 1, &src, 2, 1), vec![50, 50, 50, 128, 200, 200, 200, 255]);
    }

    #[test]
    fn a_decoded_image_is_premultiplied_down_to_one_pixel() {
        let decoded = decode(png()).expect("an image");
        assert_eq!((decoded.width, decoded.height), (4, 4));
        assert_eq!(decoded.mip_count(), 3);
        let mut dims = Vec::new();
        decoded.for_each_mip(|_, w, h, _| dims.push((w, h)));
        assert_eq!(dims, [(4, 4), (2, 2), (1, 1)]);
        assert_eq!(&decoded.rgba[..4], &[0, 128, 4, 128]);
    }

    #[test]
    fn what_is_not_an_image_is_refused() {
        assert!(decode(vec![1, 2, 3, 4]).unwrap_err().starts_with("not an image"));
    }
}
