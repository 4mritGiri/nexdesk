//! Clipboard sync (text and images) between the two computers. Contents are never logged.
//! Linux uses the X11 selection protocol (Wayland desktops through XWayland); other systems poll the system clipboard.
#[cfg(target_os = "linux")]
mod x11;
#[cfg(target_os = "linux")]
pub use x11::ClipSync;

#[cfg(not(target_os = "linux"))]
mod portable;
#[cfg(not(target_os = "linux"))]
pub use portable::ClipSync;

/// A clipboard picture as straight RGBA, the form both sides compare and re-encode.
pub(crate) struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// Largest decoded clipboard picture, in pixels (8192 x 8192).
const MAX_IMAGE_PIXELS: u64 = 8192 * 8192;

impl Image {
    /// Decode PNG bytes from the other computer or a local app; `None` for anything that is not a
    /// well-formed PNG within the size limits.
    pub(crate) fn from_png(png: &[u8]) -> Option<Image> {
        use std::io::Cursor;
        let mut r = image::ImageReader::with_format(Cursor::new(png), image::ImageFormat::Png);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(u32::from(crate::wire::MAX_DIM));
        limits.max_image_height = Some(u32::from(crate::wire::MAX_DIM));
        limits.max_alloc = Some(MAX_IMAGE_PIXELS * 4 * 2);
        r.limits(limits);
        let img = r.decode().ok()?;
        if u64::from(img.width()) * u64::from(img.height()) > MAX_IMAGE_PIXELS {
            return None;
        }
        let rgba = img.into_rgba8();
        Some(Image {
            w: rgba.width(),
            h: rgba.height(),
            rgba: rgba.into_raw(),
        })
    }

    /// Fresh PNG bytes; `None` when the picture is empty or the result is over `MAX_CLIP_IMAGE`.
    pub(crate) fn to_png(&self) -> Option<Vec<u8>> {
        if self.w == 0 || self.h == 0 || self.rgba.len() != self.w as usize * self.h as usize * 4 {
            return None;
        }
        let mut out = Vec::new();
        image::write_buffer_with_format(
            &mut std::io::Cursor::new(&mut out),
            &self.rgba,
            self.w,
            self.h,
            image::ExtendedColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .ok()?;
        (out.len() <= crate::wire::MAX_CLIP_IMAGE).then_some(out)
    }

    /// Identifies the picture, so a copy is not sent back to where it came from.
    pub(crate) fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (self.w, self.h, &self.rgba).hash(&mut h);
        h.finish()
    }
}

/// What was last copied on either side.
#[derive(PartialEq, Eq)]
pub(crate) enum Last {
    Text(String),
    Image(u64),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_round_trip_and_garbage_is_refused() {
        let img = Image {
            w: 3,
            h: 2,
            rgba: (0..24).map(|i| i as u8 * 10).collect(),
        };
        let png = img.to_png().expect("encode");
        let back = Image::from_png(&png).expect("decode");
        assert_eq!((back.w, back.h), (3, 2));
        assert!(back.rgba == img.rgba);
        assert_eq!(back.key(), img.key());
        assert!(Image::from_png(b"\x89PNG\r\n\x1a\nnot really").is_none());
        assert!(Image::from_png(b"GIF89a").is_none(), "only PNG");
        let empty = Image {
            w: 0,
            h: 0,
            rgba: Vec::new(),
        };
        assert!(empty.to_png().is_none());
    }

    #[test]
    fn huge_declared_size_is_refused_before_decoding() {
        // a valid PNG header that claims 30000 x 30000 pixels
        let mut png = Image {
            w: 1,
            h: 1,
            rgba: vec![0; 4],
        }
        .to_png()
        .expect("encode");
        png[16..20].copy_from_slice(&30000u32.to_be_bytes());
        png[20..24].copy_from_slice(&30000u32.to_be_bytes());
        // keep the header checksum valid, so the size limit is what refuses it
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        assert!(Image::from_png(&png).is_none());
    }

    fn crc32(b: &[u8]) -> u32 {
        let mut c = !0u32;
        for &x in b {
            c ^= u32::from(x);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    0xEDB8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
}
