//! Pictures the model fetches from the web (`http_request`) are shrunk before they
//! go into its context: scaled down and re-encoded as a JPEG until the file fits
//! the size set in Settings (the desktop's `Config::web_image_kb`, the mobile
//! apps' preferences). Shared by the desktop app and the mobile apps (`tinker-ffi`).

use base64::Engine;
use image::{imageops::FilterType, DynamicImage, RgbImage};
use serde_json::{json, Value};

/// The smallest, default and largest size, in KB, a web picture may be in the model's context.
pub const WEB_IMAGE_KB_MIN: u32 = 10;
pub const WEB_IMAGE_KB_DEFAULT: u32 = 75;
pub const WEB_IMAGE_KB_MAX: u32 = 150;

pub fn clamp_web_image_kb(kb: u32) -> u32 {
    kb.clamp(WEB_IMAGE_KB_MIN, WEB_IMAGE_KB_MAX)
}

/// No side is longer than this to start with: larger pictures cost the model more
/// without it seeing more.
const START_SIDE: u32 = 1568;
/// JPEG qualities tried at each size, best first.
const QUALITIES: [u8; 4] = [80, 65, 50, 35];
/// Below this the picture is no use to anyone.
const MIN_SIDE: u32 = 16;

/// A picture re-encoded to fit.
pub struct Fitted {
    pub jpeg: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// Scale and re-encode `bytes` (any JPEG, PNG, GIF or WebP) as a JPEG of at most
/// `max_bytes`. Transparent parts become white; an animation keeps its first frame.
pub fn fit(bytes: &[u8], max_bytes: usize) -> Result<Fitted, String> {
    let img =
        image::load_from_memory(bytes).map_err(|e| format!("not a picture it can read ({e})"))?;
    let rgb = flatten(&img);
    let (w, h) = rgb.dimensions();
    let longest = w.max(h).max(1);
    let mut side = longest.min(START_SIDE);
    loop {
        let scaled = if side < longest {
            let nw = ((w as u64 * side as u64) / longest as u64).max(1) as u32;
            let nh = ((h as u64 * side as u64) / longest as u64).max(1) as u32;
            image::imageops::resize(&rgb, nw, nh, FilterType::Triangle)
        } else {
            rgb.clone()
        };
        let mut smallest = usize::MAX;
        for q in QUALITIES {
            let jpeg = encode(&scaled, q)?;
            if jpeg.len() <= max_bytes {
                return Ok(Fitted {
                    jpeg,
                    width: scaled.width(),
                    height: scaled.height(),
                });
            }
            smallest = smallest.min(jpeg.len());
        }
        if side <= MIN_SIDE {
            return Err(format!(
                "it is still larger than {max_bytes} bytes at its smallest"
            ));
        }
        // The file grows with the area: aim straight for the size, at least a tenth smaller.
        let ratio = (max_bytes as f64 / smallest as f64).sqrt() * 0.95;
        side = ((side as f64 * ratio.min(0.9)) as u32).max(MIN_SIDE);
    }
}

fn flatten(img: &DynamicImage) -> RgbImage {
    let rgba = img.to_rgba8();
    let mut out = RgbImage::new(rgba.width(), rgba.height());
    for (o, p) in out.pixels_mut().zip(rgba.pixels()) {
        let a = p[3] as u32;
        for c in 0..3 {
            o[c] = ((p[c] as u32 * a + 255 * (255 - a)) / 255) as u8;
        }
    }
    out
}

fn encode(img: &RgbImage, quality: u8) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(img)
        .map_err(|e| format!("could not write the JPEG ({e})"))?;
    Ok(out)
}

/// What the model gets from a web request that was made with its body in base64.
/// A picture (`image/*`, other than SVG, which is text) larger than `max_bytes` is
/// shrunk to fit, or left out if it cannot be; anything else goes back as it was
/// asked for (`asked_base64` false: the body as text).
pub fn for_model(mut v: Value, max_bytes: usize, asked_base64: bool) -> Value {
    let b64 = base64::engine::general_purpose::STANDARD;
    let ctype = v["headers"]["content-type"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let is_picture = ctype.starts_with("image/") && !ctype.starts_with("image/svg");
    let bytes = b64
        .decode(v["body"].as_str().unwrap_or_default())
        .unwrap_or_default();
    if !is_picture {
        if !asked_base64 {
            v["body"] = String::from_utf8_lossy(&bytes).into_owned().into();
        }
        return v;
    }
    // A picture is never any use as text, so it stays in base64 however it was asked for.
    v["encoding"] = "base64".into();
    if bytes.len() <= max_bytes {
        return v;
    }
    let kb = max_bytes / 1024;
    match fit(&bytes, max_bytes) {
        Ok(f) => {
            v["body"] = b64.encode(&f.jpeg).into();
            v["headers"]["content-type"] = "image/jpeg".into();
            v["headers"]["content-length"] = f.jpeg.len().to_string().into();
            v["image"] = json!({
                "original_bytes": bytes.len(),
                "bytes": f.jpeg.len(),
                "width": f.width,
                "height": f.height,
                "note": format!("Scaled down and re-encoded as a JPEG to fit the {kb} KB limit for web pictures (set in Settings)."),
            });
        }
        Err(e) => {
            v["body"] = "".into();
            v["image"] = json!({
                "original_bytes": bytes.len(),
                "note": format!("Left out: {e}, and web pictures are limited to {kb} KB (set in Settings)."),
            });
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A noisy picture, which JPEG cannot squeeze much: the hard case.
    fn noisy_png(w: u32, h: u32) -> Vec<u8> {
        let mut seed = 12345u32;
        let img = image::RgbaImage::from_fn(w, h, |_, _| {
            seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
            let b = seed.to_le_bytes();
            image::Rgba([b[1], b[2], b[3], 200])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    fn answer(ctype: &str, bytes: &[u8]) -> Value {
        json!({
            "status": 200,
            "headers": { "content-type": ctype },
            "body": base64::engine::general_purpose::STANDARD.encode(bytes),
        })
    }

    #[test]
    fn large_pictures_are_shrunk_to_fit() {
        let png = noisy_png(2000, 1500);
        assert!(png.len() > 1_000_000);
        for kb in [10, 75, 150] {
            let max = kb * 1024;
            let v = for_model(answer("image/png", &png), max, true);
            let body = base64::engine::general_purpose::STANDARD
                .decode(v["body"].as_str().unwrap())
                .unwrap();
            assert!(
                !body.is_empty() && body.len() <= max,
                "{kb} KB: got {}",
                body.len()
            );
            assert_eq!(v["headers"]["content-type"], "image/jpeg");
            assert!(v["image"]["width"].as_u64().unwrap() <= START_SIDE as u64);
            image::load_from_memory(&body).unwrap();
        }
    }

    #[test]
    fn small_pictures_and_other_answers_are_left_alone() {
        let png = noisy_png(20, 20);
        let v = for_model(answer("image/png", &png), 75 * 1024, false);
        assert_eq!(v["headers"]["content-type"], "image/png");
        assert_eq!(v["encoding"], "base64");
        assert!(v.get("image").is_none());

        let v = for_model(
            answer("text/html; charset=utf-8", b"<p>hi</p>"),
            1024,
            false,
        );
        assert_eq!(v["body"], "<p>hi</p>");
        let svg = answer("image/svg+xml", b"<svg/>");
        assert_eq!(for_model(svg.clone(), 1, true)["body"], svg["body"]);
    }

    #[test]
    fn unreadable_pictures_are_left_out() {
        let v = for_model(answer("image/png", &[7u8; 5000]), 1024, true);
        assert_eq!(v["body"], "");
        assert!(v["image"]["note"].as_str().unwrap().starts_with("Left out"));
    }
}
