//! NexDesk patch: H.264 for the graphics pipeline through Cisco's prebuilt OpenH264.
//!
//! The library is loaded at run time, never built in: Cisco's binaries carry their H.264
//! patent licence, a source build does not. `openh264` only loads files whose SHA-256 is a
//! known Cisco release (2.6.0 / 2.7.0), so a distribution rebuild is refused and NexDesk
//! simply runs without H.264 (servers then use the other graphics pipeline codecs).

use std::path::PathBuf;

use ironrdp_egfx::decode::{H264Decoder, OpenH264Decoder};
use tracing::{debug, info};

/// File names of Cisco's Linux releases (as downloaded) and the usual installed names.
const NAMES: [&str; 5] = [
    "libopenh264-2.7.0-linux64.8.so",
    "libopenh264-2.6.0-linux64.8.so",
    "libopenh264.so.8",
    "libopenh264.so.2.7.0",
    "libopenh264.so.2.6.0",
];

/// Where to look, in order: `$NEXDESK_OPENH264` (a file), NexDesk's data folder, then the
/// system library folders.
pub(crate) fn candidates() -> Vec<PathBuf> {
    candidates_with(std::env::var_os("NEXDESK_OPENH264"))
}

/// [`candidates`] with the override given instead of read from the environment.
fn candidates_with(override_path: Option<std::ffi::OsString>) -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(p) = override_path.filter(|p| !p.is_empty()) {
        v.push(PathBuf::from(p));
    }
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let mut dirs: Vec<PathBuf> = data.into_iter().map(|d| d.join("nexdesk/openh264")).collect();
    for d in [
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/lib64",
        "/usr/lib",
        "/usr/local/lib",
    ] {
        dirs.push(PathBuf::from(d));
    }
    for d in dirs {
        for n in NAMES {
            v.push(d.join(n));
        }
    }
    v
}

/// The first candidate that is a genuine Cisco OpenH264, ready to decode; `None` without one.
pub(crate) fn load() -> Option<Box<dyn H264Decoder>> {
    for path in candidates().into_iter().filter(|p| p.is_file()) {
        match OpenH264Decoder::from_library_path(&path) {
            Ok(decoder) => {
                info!(path = %path.display(), "H.264 decoding enabled (Cisco OpenH264)");
                return Some(Box::new(decoder));
            }
            // e.g. a distribution rebuild: its hash is not a Cisco release
            Err(e) => debug!(path = %path.display(), error = %e, "Not usable as OpenH264"),
        }
    }
    debug!("No Cisco OpenH264 found; H.264 stays off");
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_env_override_comes_first_and_system_folders_are_searched() {
        // not through the environment: tests run in parallel and another one reads it
        let c = candidates_with(Some("/opt/x/libopenh264.so".into()));
        assert_eq!(c[0], PathBuf::from("/opt/x/libopenh264.so"));
        assert!(c.iter().any(|p| p == &PathBuf::from("/usr/lib/x86_64-linux-gnu/libopenh264.so.8")));
    }

    /// With `NEXDESK_OPENH264=/path/to/libopenh264-2.7.0-linux64.8.so` (Cisco's binary):
    /// a picture encoded by OpenH264 comes back through NexDesk's decoder with its size and,
    /// within H.264's loss, its colours. Skipped without the library.
    #[test]
    fn a_frame_survives_encode_and_decode() {
        let Some(lib) = std::env::var_os("NEXDESK_OPENH264").map(PathBuf::from) else {
            eprintln!("skipped: set NEXDESK_OPENH264 to Cisco's OpenH264 binary");
            return;
        };
        let (w, h) = (64usize, 48usize);
        // left half red, right half blue
        let rgb: Vec<u8> = (0..w * h)
            .flat_map(|i| if i % w < w / 2 { [220u8, 30, 30] } else { [30u8, 30, 220] })
            .collect();
        let api = openh264::OpenH264API::from_blob_path(&lib).expect("Cisco OpenH264");
        // `EncoderConfig::default()` leaves the bitrate at 0, which OpenH264 refuses
        let config = openh264::encoder::EncoderConfig::new()
            .bitrate(openh264::encoder::BitRate::from_bps(1_000_000));
        let mut enc = openh264::encoder::Encoder::with_api_config(api, config).expect("encoder");
        let yuv = openh264::formats::YUVBuffer::from_rgb8_source(openh264::formats::RgbSliceU8::new(&rgb, (w, h)));
        let stream = enc.encode(&yuv).expect("encode").to_vec();

        let mut dec = OpenH264Decoder::from_library_path(&lib).expect("decoder");
        let frame = H264Decoder::decode(&mut dec, &stream).expect("decode");
        assert_eq!((frame.width(), frame.height()), (w as u32, h as u32));
        let px = |x: usize, y: usize| {
            let i = (y * w + x) * 4;
            (frame.data()[i], frame.data()[i + 1], frame.data()[i + 2])
        };
        let (r, _, b) = px(8, 24);
        assert!(r > 150 && b < 100, "left is red: {:?}", px(8, 24));
        let (r, _, b) = px(56, 24);
        assert!(b > 150 && r < 100, "right is blue: {:?}", px(56, 24));
    }

    #[test]
    fn a_file_that_is_not_cisco_openh264_is_refused() {
        let dir = std::env::temp_dir().join(format!("nd-h264-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("libopenh264.so.8");
        std::fs::write(&fake, b"not a library").unwrap();
        assert!(OpenH264Decoder::from_library_path(&fake).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
