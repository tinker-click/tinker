//! Pictures a person adds to their files, made fit to store: a camera raw photo
//! (CR2, CR3, NEF, ARW, DNG…) becomes the full-size JPEG the camera put in it, and
//! a picture over the upload limit is scaled down to a JPEG that fits instead of
//! being refused. Shared by the desktop app and the mobile apps (`tinker-ffi`).

/// Camera raw photos, by extension: stored as the full-size JPEG the camera puts
/// in them (no browser shows the raw data itself).
pub const RAW_PHOTOS: &[&str] = &[
    "cr2", "cr3", "nef", "nrw", "arw", "srf", "sr2", "dng", "orf", "pef", "rw2", "raf", "srw",
    "erf", "kdc", "3fr", "mef", "mos",
];

/// Most bytes a picture the person adds may have: a larger one is made smaller
/// to fit the upload limit, so only this bounds what is read.
pub const MAX_PICTURE_BYTES: u64 = 256 << 20;

/// The file's extension, in lower case ("" without one).
fn extension(name: &str) -> String {
    std::path::Path::new(name)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Is this a camera raw photo, by its name?
pub fn is_raw_photo(name: &str) -> bool {
    RAW_PHOTOS.contains(&extension(name).as_str())
}

/// Pictures this engine decodes and can make smaller, by name (JPEG, PNG and WebP).
/// A GIF would stop moving and an SVG is drawn, so those are left as they are.
pub fn can_shrink(name: &str) -> bool {
    matches!(extension(name).as_str(), "jpg" | "jpeg" | "png" | "webp")
}

/// What to store for a picture a person adds, when it must change to be stored:
/// a camera raw photo becomes the JPEG in it, and a picture over `limit` bytes a
/// JPEG small enough, either named `<stem>.jpg`. `None` when the file is fine as
/// it is (or is not a picture this can change: the store then says why not).
pub fn for_upload(name: &str, bytes: &[u8], limit: u64) -> Result<Option<(String, Vec<u8>)>, String> {
    let raw = is_raw_photo(name);
    if !raw && !(can_shrink(name) && bytes.len() as u64 > limit) {
        return Ok(None);
    }
    if bytes.len() as u64 > MAX_PICTURE_BYTES {
        return Err(format!(
            "The picture is too large ({} MB); the limit is {} MB.",
            bytes.len() >> 20,
            MAX_PICTURE_BYTES >> 20
        ));
    }
    let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
    let jpeg = if raw { raw_to_jpeg(bytes, limit)? } else { shrink(bytes, limit)? };
    Ok(Some((format!("{stem}.jpg"), jpeg)))
}

/// A picture, upright, as a JPEG of at most `limit` bytes (scaled down as far as it takes).
pub fn shrink(bytes: &[u8], limit: u64) -> Result<Vec<u8>, String> {
    jpeg_within(&on_white(&upright_picture(bytes)?), limit)
}

/// A picture, upright, as a JPEG (quality 90) of the same size.
pub fn to_jpeg(bytes: &[u8]) -> Result<Vec<u8>, String> {
    shrink(bytes, u64::MAX)
}

/// Decode a picture and turn it upright (by its EXIF orientation).
fn upright_picture(bytes: &[u8]) -> Result<image::DynamicImage, String> {
    use image::ImageDecoder;
    let unreadable = |e: image::ImageError| format!("Could not read the picture: {e}");
    let mut decoder = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| format!("Could not read the picture: {e}"))?
        .into_decoder()
        .map_err(unreadable)?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// The picture on a white background: JPEG has no transparency.
fn on_white(img: &image::DynamicImage) -> image::RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let on_white = |c: u8| ((c as u16 * a as u16 + 255 * (255 - a as u16)) / 255) as u8;
        image::Rgb([on_white(r), on_white(g), on_white(b)])
    })
}

/// Encode as a JPEG (quality 90) of at most `limit` bytes: scaled down (never up)
/// as far as it takes.
fn jpeg_within(img: &image::RgbImage, limit: u64) -> Result<Vec<u8>, String> {
    let encode = |img: &image::RgbImage| {
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
            .encode(
                img.as_raw(),
                img.width(),
                img.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|e| format!("Could not write the JPG: {e}"))?;
        Ok::<_, String>(jpeg)
    };
    let mut jpeg = encode(img)?;
    let mut scale = 1.0_f64;
    for _ in 0..8 {
        if jpeg.len() as u64 <= limit {
            return Ok(jpeg);
        }
        // A JPEG's size goes roughly with its area; aim a little under.
        scale *= ((limit as f64 / jpeg.len() as f64).sqrt() * 0.95).min(0.9);
        let w = ((img.width() as f64 * scale).round() as u32).max(1);
        let h = ((img.height() as f64 * scale).round() as u32).max(1);
        jpeg = encode(&image::imageops::resize(
            img,
            w,
            h,
            image::imageops::FilterType::Triangle,
        ))?;
    }
    if jpeg.len() as u64 <= limit {
        Ok(jpeg)
    } else {
        Err("Could not make the picture small enough.".into())
    }
}

/// The largest JPEG a camera raw photo carries (cameras put a full-size one in for
/// showing it), upright and as a JPEG of at most `limit` bytes.
pub fn raw_to_jpeg(bytes: &[u8], limit: u64) -> Result<Vec<u8>, String> {
    use image::codecs::jpeg::JpegDecoder;
    use image::ImageDecoder;
    let decoder = |at: usize| JpegDecoder::new(std::io::Cursor::new(&bytes[at..])).ok();
    // Every place a JPEG may start, largest picture first.
    let mut found: Vec<(u64, usize)> = bytes
        .windows(3)
        .enumerate()
        .filter(|(_, w)| *w == [0xFF, 0xD8, 0xFF])
        .filter_map(|(at, _)| {
            let (w, h) = decoder(at)?.dimensions();
            Some((w as u64 * h as u64, at))
        })
        .collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    let raw_orientation = tiff_orientation(bytes)
        .or_else(|| cr3_orientation(bytes))
        .and_then(image::metadata::Orientation::from_exif)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    for (_, at) in found {
        let Some(mut d) = decoder(at) else { continue };
        let own = d
            .orientation()
            .unwrap_or(image::metadata::Orientation::NoTransforms);
        let Ok(mut img) = image::DynamicImage::from_decoder(d) else {
            continue;
        };
        img.apply_orientation(if own == image::metadata::Orientation::NoTransforms {
            raw_orientation
        } else {
            own
        });
        return jpeg_within(&img.to_rgb8(), limit);
    }
    Err("Could not read the photo: it has no picture this app can show.".into())
}

/// The UUID of the box Canon keeps a CR3 photo's metadata in, inside `moov`.
const CANON_UUID: [u8; 16] = [
    0x85, 0xc0, 0xb6, 0x87, 0x82, 0x0f, 0x11, 0xe0, 0x81, 0x11, 0xf4, 0xce, 0x46, 0x2b, 0x6a, 0x48,
];

/// The boxes of an ISO media file (CR3, like MP4 and HEIC) laid one after another
/// in `bytes`: each one's type and contents (after a `uuid` box's UUID too).
fn iso_boxes(bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 0usize;
    std::iter::from_fn(move || {
        let head = bytes.get(at..at + 8)?;
        let kind: [u8; 4] = head[4..8].try_into().ok()?;
        let (size, start) = match u32::from_be_bytes(head[0..4].try_into().ok()?) {
            0 => (bytes.len() - at, at + 8), // to the end
            1 => {
                let large = u64::from_be_bytes(bytes.get(at + 8..at + 16)?.try_into().ok()?);
                (usize::try_from(large).ok()?, at + 16)
            }
            n => (n as usize, at + 8),
        };
        let end = at.checked_add(size)?;
        if end > bytes.len() || start > end {
            return None;
        }
        at = end;
        Some((kind, &bytes[start..end]))
    })
}

/// The orientation of a CR3 photo: in the TIFF in its `CMT1` box, which is in
/// Canon's `uuid` box inside `moov`.
fn cr3_orientation(bytes: &[u8]) -> Option<u8> {
    let (_, moov) = iso_boxes(bytes).find(|(kind, _)| kind == b"moov")?;
    let (_, canon) =
        iso_boxes(moov).find(|(kind, body)| kind == b"uuid" && body.starts_with(&CANON_UUID))?;
    let (_, cmt1) = iso_boxes(&canon[16..]).find(|(kind, _)| kind == b"CMT1")?;
    tiff_orientation(cmt1)
}

/// The orientation (EXIF tag 0x0112) in the first IFD of a TIFF-based raw photo.
fn tiff_orientation(bytes: &[u8]) -> Option<u8> {
    let le = match bytes.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |i: usize| {
        let b = bytes.get(i..i + 2)?;
        Some(if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        })
    };
    let u32_at = |i: usize| {
        let b: [u8; 4] = bytes.get(i..i + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    let ifd = u32_at(4)? as usize;
    let n = u16_at(ifd)? as usize;
    (0..n.min(1000))
        .map(|i| ifd + 2 + i * 12)
        .find(|&e| u16_at(e) == Some(0x0112))
        .and_then(|e| u16_at(e + 8))
        .and_then(|v| u8::try_from(v).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(w: u32, h: u32) -> image::RgbImage {
        let mut seed = 1u32;
        image::RgbImage::from_fn(w, h, |_, _| {
            let mut next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            };
            image::Rgb([next(), next(), next()])
        })
    }

    fn jpeg(img: &image::RgbImage) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(img).unwrap();
        out
    }

    #[test]
    fn a_picture_over_the_limit_becomes_a_jpeg_that_fits() {
        let mut png = std::io::Cursor::new(Vec::new());
        noise(800, 600).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let png = png.into_inner();
        let (name, out) = for_upload("big.png", &png, 100_000).unwrap().unwrap();
        assert_eq!(name, "big.jpg");
        assert!(out.len() <= 100_000);
        let img = image::load_from_memory(&out).unwrap();
        assert!(img.width() < 800 && img.width() > img.height());
        // Within the limit, or not a picture this changes: left alone.
        assert!(for_upload("big.png", &png, 10 << 20).unwrap().is_none());
        assert!(for_upload("a.gif", &[0; 100], 10).unwrap().is_none());
        assert!(for_upload("notes.txt", &[0; 100], 10).unwrap().is_none());
    }

    #[test]
    fn raw_photos_become_the_jpeg_in_them_upright() {
        let preview = jpeg(&noise(300, 200));
        let thumb = jpeg(&noise(30, 20));
        // CR2 and the like: a TIFF whose first IFD says "rotate 90° clockwise" (6).
        let mut tiff = b"II*\x00\x08\x00\x00\x00".to_vec();
        tiff.extend([1, 0, 0x12, 0x01, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        let mut cr2 = tiff.clone();
        cr2.extend(&thumb);
        cr2.extend(b"raw sensor data \xFF\xD8\xFF not a jpeg");
        cr2.extend(&preview);
        // CR3: ISO boxes, the orientation in moov > Canon's uuid box > CMT1.
        let iso_box = |kind: &[u8; 4], body: &[u8]| {
            let mut b = ((body.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend(kind);
            b.extend(body);
            b
        };
        let mut canon = CANON_UUID.to_vec();
        canon.extend(iso_box(b"CMT1", &tiff));
        let mut cr3 = iso_box(b"ftyp", b"crx \x00\x00\x00\x01crx isom");
        cr3.extend(iso_box(b"moov", &iso_box(b"uuid", &canon)));
        cr3.extend(iso_box(b"mdat", &[thumb.as_slice(), &preview].concat()));
        assert_eq!(cr3_orientation(&cr3), Some(6));
        for (name, bytes) in [("IMG_1.CR2", &cr2), ("IMG_2.cr3", &cr3)] {
            let (stored, out) = for_upload(name, bytes, 1 << 20).unwrap().unwrap();
            assert_eq!(stored, format!("{}.jpg", &name[..5]));
            let img = image::load_from_memory(&out).unwrap();
            assert_eq!((img.width(), img.height()), (200, 300), "{name}");
        }
        assert!(for_upload("x.nef", b"II*\x00nothing", 1 << 20).is_err());
    }
}
