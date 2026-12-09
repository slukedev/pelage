//! Icon pixels: safe PNG decoding, premultiplied Lanczos resizing, compositing and encoding.

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

/// Largest PNG file read, in bytes.
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// Largest width or height decoded. Icons need 1024; at 4096 the decoded pixels and the
/// resizer's working buffer stay within a few hundred MiB.
pub const MAX_DIMENSION: u32 = 4096;
/// Smallest width and height of an icon source.
pub const MIN_SOURCE: u32 = 1024;

/// An 8-bit RGBA image with straight (not premultiplied) alpha.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// `width * height * 4` bytes, row by row.
    pub pixels: Vec<u8>,
}

impl Rgba {
    /// A `width` by `height` image filled with one colour.
    pub fn filled(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let count = width as usize * height as usize;
        Self {
            width,
            height,
            pixels: rgba.iter().copied().cycle().take(count * 4).collect(),
        }
    }

    /// The pixel at `x`, `y`.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.pixels[i],
            self.pixels[i + 1],
            self.pixels[i + 2],
            self.pixels[i + 3],
        ]
    }

    /// Whether every pixel is fully opaque.
    pub fn is_opaque(&self) -> bool {
        self.pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255)
    }

    /// Encodes as an 8-bit RGBA PNG. The bytes depend only on the pixels: no time, no text.
    pub fn to_png(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.width, self.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Balanced);
        // Writing into a Vec only fails on dimensions that do not match the buffer, which the
        // type rules out; an empty result would then fail the caller's own checks.
        if let Ok(mut writer) = encoder.write_header() {
            let _ = writer.write_image_data(&self.pixels);
        }
        out
    }

    /// Composites onto an opaque colour, giving an opaque image.
    pub fn flatten(&self, background: [u8; 3]) -> Self {
        let mut pixels = self.pixels.clone();
        for p in pixels.as_chunks_mut::<4>().0 {
            let a = u32::from(p[3]);
            for (c, bg) in p.iter_mut().take(3).zip(background) {
                *c = ((u32::from(*c) * a + u32::from(bg) * (255 - a) + 127) / 255) as u8;
            }
            p[3] = 255;
        }
        Self {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// Cuts the image to the largest centred circle, with a one-pixel anti-aliased edge.
    pub fn circle(&self) -> Self {
        let mut out = self.clone();
        let r = self.width.min(self.height) as f32 / 2.0;
        let (cx, cy) = (self.width as f32 / 2.0, self.height as f32 / 2.0);
        for y in 0..self.height {
            for x in 0..self.width {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                let coverage = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
                let i = (y as usize * self.width as usize + x as usize) * 4 + 3;
                out.pixels[i] = (f32::from(out.pixels[i]) * coverage).round() as u8;
            }
        }
        out
    }

    /// Places `self` at `x`, `y` on a `width` by `height` canvas of `background` (transparent
    /// when `None`), compositing over it.
    pub fn place_on(
        &self,
        width: u32,
        height: u32,
        x: u32,
        y: u32,
        background: Option<[u8; 3]>,
    ) -> Self {
        let mut canvas = match background {
            Some([r, g, b]) => Self::filled(width, height, [r, g, b, 255]),
            None => Self::filled(width, height, [0, 0, 0, 0]),
        };
        for sy in 0..self.height {
            let ty = sy + y;
            if ty >= height {
                break;
            }
            for sx in 0..self.width {
                let tx = sx + x;
                if tx >= width {
                    break;
                }
                let src = self.pixel(sx, sy);
                let i = (ty as usize * width as usize + tx as usize) * 4;
                let dst = &mut canvas.pixels[i..i + 4];
                let sa = f32::from(src[3]) / 255.0;
                let da = f32::from(dst[3]) / 255.0;
                let oa = sa + da * (1.0 - sa);
                if oa > 0.0 {
                    for c in 0..3 {
                        let premul = f32::from(src[c]) * sa + f32::from(dst[c]) * da * (1.0 - sa);
                        dst[c] = (premul / oa).round().clamp(0.0, 255.0) as u8;
                    }
                }
                dst[3] = (oa * 255.0).round() as u8;
            }
        }
        canvas
    }
}

/// Reads a PNG icon, refusing files and dimensions over the limits before decoding.
///
/// Any colour type and bit depth is accepted and converted to 8-bit RGBA: palette, grayscale,
/// 16-bit and `tRNS` transparency included.
pub fn decode_png(field: &'static str, path: &Path) -> Result<Rgba> {
    let mut reader = open_png(field, path)?;
    let info = reader.info();
    let (width, height) = (info.width, info.height);
    let mut buffer = vec![
        0;
        reader.output_buffer_size().ok_or_else(|| Error::icon(
            field,
            path,
            "is too large to decode"
        ))?
    ];
    let frame = reader
        .next_frame(&mut buffer)
        .map_err(|e| Error::icon(field, path, format!("could not be decoded: {e}")))?;
    buffer.truncate(frame.buffer_size());
    let pixel_count = width as usize * height as usize;
    let pixels = match frame.color_type {
        png::ColorType::Rgba => buffer,
        png::ColorType::Rgb => buffer
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buffer
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buffer.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => {
            return Err(Error::icon(
                field,
                path,
                "has a palette the decoder did not expand",
            ));
        }
    };
    if pixels.len() != pixel_count * 4 {
        return Err(Error::icon(field, path, "decoded to an unexpected size"));
    }
    Ok(Rgba {
        width,
        height,
        pixels,
    })
}

/// Checks a PNG icon's header (format, limits, square, at least 1024) without decoding pixels.
pub fn check_png(field: &'static str, path: &Path) -> Result<(u32, u32)> {
    let reader = open_png(field, path)?;
    Ok((reader.info().width, reader.info().height))
}

fn open_png(
    field: &'static str,
    path: &Path,
) -> Result<png::Reader<std::io::BufReader<std::fs::File>>> {
    let file = std::fs::File::open(path)
        .map_err(|e| Error::icon(field, path, format!("could not be opened: {e}")))?;
    let metadata = file
        .metadata()
        .map_err(|e| Error::icon(field, path, format!("could not be read: {e}")))?;
    if !metadata.is_file() {
        return Err(Error::icon(field, path, "is not a regular file"));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return Err(Error::icon(
            field,
            path,
            format!(
                "is {} bytes; the limit is 64 MiB. Export a smaller PNG",
                metadata.len()
            ),
        ));
    }
    let mut file = std::io::BufReader::new(file);
    let mut signature = [0u8; 8];
    let is_png = file.read_exact(&mut signature).is_ok()
        && signature == [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if !is_png {
        return Err(Error::icon(
            field,
            path,
            "is not a PNG file; export the icon as PNG",
        ));
    }
    let file = file.into_inner();
    let mut file = std::io::BufReader::new(file);
    std::io::Seek::rewind(&mut file)
        .map_err(|e| Error::icon(field, path, format!("could not be read: {e}")))?;

    let mut decoder = png::Decoder::new_with_limits(
        file,
        png::Limits {
            bytes: MAX_DIMENSION as usize * MAX_DIMENSION as usize * 8 + 1024 * 1024,
        },
    );
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    decoder.set_ignore_text_chunk(true);
    let reader = decoder
        .read_info()
        .map_err(|e| Error::icon(field, path, format!("is not a valid PNG: {e}")))?;
    let (width, height) = (reader.info().width, reader.info().height);
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        return Err(Error::icon(
            field,
            path,
            format!(
                "is {width}x{height}; the limit is {MAX_DIMENSION}x{MAX_DIMENSION}. Export it at 1024x1024"
            ),
        ));
    }
    if width != height {
        return Err(Error::icon(
            field,
            path,
            format!("is {width}x{height}; an icon must be square"),
        ));
    }
    if width < MIN_SOURCE {
        return Err(Error::icon(
            field,
            path,
            format!(
                "is {width}x{height}; export it at 1024x1024 or larger so every size stays sharp"
            ),
        ));
    }
    Ok(reader)
}

/// Premultiplied float pixels, the working form for resizing.
#[derive(Clone)]
struct Premultiplied {
    width: u32,
    height: u32,
    /// r*a, g*a, b*a, a, each 0..=1.
    data: Vec<f32>,
}

impl Premultiplied {
    fn from_rgba(image: &Rgba) -> Self {
        let data = image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let a = f32::from(p[3]) / 255.0;
                [
                    f32::from(p[0]) / 255.0 * a,
                    f32::from(p[1]) / 255.0 * a,
                    f32::from(p[2]) / 255.0 * a,
                    a,
                ]
            })
            .collect();
        Self {
            width: image.width,
            height: image.height,
            data,
        }
    }

    fn to_rgba(&self) -> Rgba {
        let pixels = self
            .data
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| {
                let a = p[3].clamp(0.0, 1.0);
                let alpha = (a * 255.0).round() as u8;
                if alpha == 0 {
                    return [0, 0, 0, 0];
                }
                let channel = |c: f32| ((c / a).clamp(0.0, 1.0) * 255.0).round() as u8;
                [channel(p[0]), channel(p[1]), channel(p[2]), alpha]
            })
            .collect();
        Rgba {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// Halves both dimensions with a 2x2 box average (premultiplied, so no dark fringes).
    fn half(&self) -> Self {
        let (w, h) = (self.width / 2, self.height / 2);
        let stride = self.width as usize * 4;
        let mut data = Vec::with_capacity(w as usize * h as usize * 4);
        for y in 0..h as usize {
            let row0 = &self.data[2 * y * stride..(2 * y + 1) * stride];
            let row1 = &self.data[(2 * y + 1) * stride..(2 * y + 2) * stride];
            for x in 0..w as usize {
                for c in 0..4 {
                    let i = 8 * x + c;
                    data.push((row0[i] + row0[i + 4] + row1[i] + row1[i + 4]) * 0.25);
                }
            }
        }
        Self {
            width: w,
            height: h,
            data,
        }
    }

    /// Lanczos-3 resample to `size` by `size`, horizontal pass then vertical.
    fn lanczos(&self, size: u32) -> Self {
        let horizontal = resample_axis(
            &self.data,
            self.width as usize,
            self.height as usize,
            size as usize,
            true,
        );
        let vertical = resample_axis(
            &horizontal,
            size as usize,
            self.height as usize,
            size as usize,
            false,
        );
        Self {
            width: size,
            height: size,
            data: vertical,
        }
    }
}

fn lanczos3(x: f32) -> f32 {
    const A: f32 = 3.0;
    if x == 0.0 {
        return 1.0;
    }
    if x.abs() >= A {
        return 0.0;
    }
    let px = std::f32::consts::PI * x;
    A * px.sin() * (px / A).sin() / (px * px)
}

/// For each output index, the first source index and the normalized weights.
fn contributions(src: usize, dst: usize) -> Vec<(usize, Vec<f32>)> {
    let scale = src as f32 / dst as f32;
    let support = 3.0 * scale.max(1.0);
    let filter_scale = scale.max(1.0);
    (0..dst)
        .map(|i| {
            let center = (i as f32 + 0.5) * scale;
            let start = ((center - support).floor().max(0.0)) as usize;
            let end = ((center + support).ceil() as usize).min(src);
            let mut weights: Vec<f32> = (start..end)
                .map(|j| lanczos3((j as f32 + 0.5 - center) / filter_scale))
                .collect();
            let sum: f32 = weights.iter().sum();
            if sum != 0.0 {
                weights.iter_mut().for_each(|w| *w /= sum);
            }
            (start, weights)
        })
        .collect()
}

fn resample_axis(
    data: &[f32],
    width: usize,
    height: usize,
    dst: usize,
    horizontal: bool,
) -> Vec<f32> {
    let src_len = if horizontal { width } else { height };
    let table = contributions(src_len, dst);
    let (out_w, out_h) = if horizontal {
        (dst, height)
    } else {
        (width, dst)
    };
    let mut out = vec![0f32; out_w * out_h * 4];
    for y in 0..out_h {
        for x in 0..out_w {
            let (start, weights) = if horizontal { &table[x] } else { &table[y] };
            let mut acc = [0f32; 4];
            for (k, w) in weights.iter().enumerate() {
                let (sx, sy) = if horizontal {
                    (start + k, y)
                } else {
                    (x, start + k)
                };
                let i = (sy * width + sx) * 4;
                for c in 0..4 {
                    acc[c] += data[i + c] * w;
                }
            }
            let o = (y * out_w + x) * 4;
            // Lanczos rings: keep alpha in range and colour within alpha (premultiplied).
            let a = acc[3].clamp(0.0, 1.0);
            out[o + 3] = a;
            for c in 0..3 {
                out[o + c] = acc[c].clamp(0.0, a);
            }
        }
    }
    out
}

/// One decoded source and the sizes made from it so far.
///
/// Downscaling first halves with a premultiplied box filter while the image is at least twice
/// the target, then finishes with Lanczos-3, so each size costs about the same however small.
pub struct Resizer {
    levels: Vec<Premultiplied>,
    cache: HashMap<u32, Rgba>,
    source: Rgba,
}

impl Resizer {
    /// Prepares `source`, which must be square.
    pub fn new(source: Rgba) -> Self {
        Self {
            levels: vec![Premultiplied::from_rgba(&source)],
            cache: HashMap::new(),
            source,
        }
    }

    /// The source as decoded.
    pub fn source(&self) -> &Rgba {
        &self.source
    }

    /// The icon at `size` by `size`.
    pub fn square(&mut self, size: u32) -> Rgba {
        if size == self.source.width {
            return self.source.clone();
        }
        if let Some(image) = self.cache.get(&size) {
            return image.clone();
        }
        loop {
            let last = &self.levels[self.levels.len() - 1];
            if last.width / 2 >= size.saturating_mul(2) && last.width.is_multiple_of(2) {
                let next = last.half();
                self.levels.push(next);
            } else {
                break;
            }
        }
        let level = self
            .levels
            .iter()
            .rev()
            .find(|level| level.width >= size.saturating_mul(2))
            .unwrap_or(&self.levels[0]);
        let image = level.lanczos(size).to_rgba();
        self.cache.insert(size, image.clone());
        image
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_png(
        path: &Path,
        width: u32,
        height: u32,
        color: png::ColorType,
        depth: png::BitDepth,
        data: &[u8],
    ) {
        let file = std::fs::File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, width, height);
        encoder.set_color(color);
        encoder.set_depth(depth);
        if color == png::ColorType::Indexed {
            encoder.set_palette(vec![255, 0, 0, 0, 0, 255]);
            encoder.set_trns(vec![255, 128]);
        }
        encoder
            .write_header()
            .unwrap()
            .write_image_data(data)
            .unwrap();
    }

    fn temp(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("ng-app-image-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn opaque_solid_colour_stays_exactly_that_colour_at_every_size() {
        let mut resizer = Resizer::new(Rgba::filled(1024, 1024, [30, 111, 217, 255]));
        for size in [16, 20, 29, 44, 60, 108, 150, 180, 256, 512, 620] {
            let image = resizer.square(size);
            assert!(
                image
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|p| *p == [30, 111, 217, 255]),
                "size {size}"
            );
        }
    }

    #[test]
    fn transparent_edges_do_not_darken() {
        // A red disc on fully transparent black: straight-alpha resizing would mix in the black.
        let mut source = Rgba::filled(1024, 1024, [0, 0, 0, 0]);
        for y in 0..1024u32 {
            for x in 0..1024u32 {
                let (dx, dy) = (x as i32 - 512, y as i32 - 512);
                if dx * dx + dy * dy < 400 * 400 {
                    let i = (y as usize * 1024 + x as usize) * 4;
                    source.pixels[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
                }
            }
        }
        let mut resizer = Resizer::new(source);
        for size in [16, 37, 64, 180] {
            let image = resizer.square(size);
            let edge_pixels: Vec<_> = image
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 0 && p[3] < 255)
                .collect();
            assert!(!edge_pixels.is_empty(), "size {size} has no edge");
            assert!(
                edge_pixels
                    .iter()
                    .all(|p| p[0] >= 250 && p[1] <= 3 && p[2] <= 3),
                "size {size}"
            );
        }
    }

    #[test]
    fn resizing_produces_the_requested_size() {
        let mut resizer = Resizer::new(Rgba::filled(1024, 1024, [1, 2, 3, 4]));
        let image = resizer.square(48);
        assert_eq!(
            (image.width, image.height, image.pixels.len()),
            (48, 48, 48 * 48 * 4)
        );
    }

    #[test]
    fn resizing_to_the_source_size_returns_the_source() {
        let source = Rgba::filled(1024, 1024, [1, 2, 3, 255]);
        let mut resizer = Resizer::new(source.clone());
        assert_eq!(resizer.square(1024), source);
    }

    #[test]
    fn resizing_is_deterministic() {
        let mut source = Rgba::filled(1024, 1024, [0, 0, 0, 255]);
        for (i, p) in source.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            p[0] = (i % 251) as u8;
            p[1] = (i % 13 * 19) as u8;
        }
        let a = Resizer::new(source.clone()).square(100).to_png();
        let b = Resizer::new(source).square(100).to_png();
        assert_eq!(a, b);
    }

    #[test]
    fn flatten_composites_onto_the_background() {
        let image = Rgba::filled(1, 1, [255, 255, 255, 0]).flatten([10, 20, 30]);
        assert_eq!(image.pixel(0, 0), [10, 20, 30, 255]);
        let half = Rgba::filled(1, 1, [255, 0, 0, 128]).flatten([0, 0, 255]);
        assert_eq!(half.pixel(0, 0), [128, 0, 127, 255]);
    }

    #[test]
    fn circle_clears_corners_and_keeps_the_centre() {
        let image = Rgba::filled(48, 48, [9, 9, 9, 255]).circle();
        assert_eq!(image.pixel(0, 0)[3], 0);
        assert_eq!(image.pixel(24, 24)[3], 255);
    }

    #[test]
    fn place_on_centres_on_a_transparent_canvas() {
        let image = Rgba::filled(2, 2, [1, 2, 3, 255]).place_on(4, 4, 1, 1, None);
        assert_eq!(image.pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(image.pixel(1, 1), [1, 2, 3, 255]);
    }

    #[test]
    fn place_on_composites_over_a_background() {
        let image = Rgba::filled(1, 1, [255, 255, 255, 0]).place_on(2, 1, 0, 0, Some([5, 6, 7]));
        assert_eq!(image.pixel(0, 0), [5, 6, 7, 255]);
    }

    #[test]
    fn png_round_trips_through_decode() {
        let path = temp("roundtrip.png");
        let image = Rgba::filled(1024, 1024, [12, 34, 56, 78]);
        std::fs::write(&path, image.to_png()).unwrap();
        assert_eq!(decode_png("[icon] source", &path).unwrap(), image);
    }

    #[test]
    fn decode_converts_16_bit_rgb() {
        let path = temp("rgb16.png");
        let data: Vec<u8> = [0xFFu8, 0xFF, 0x80, 0x00, 0x00, 0x00].repeat(1024 * 1024);
        write_png(
            &path,
            1024,
            1024,
            png::ColorType::Rgb,
            png::BitDepth::Sixteen,
            &data,
        );
        assert_eq!(
            decode_png("f", &path).unwrap().pixel(5, 5),
            [255, 128, 0, 255]
        );
    }

    #[test]
    fn decode_converts_grayscale() {
        let path = temp("gray.png");
        write_png(
            &path,
            1024,
            1024,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &vec![77; 1024 * 1024],
        );
        assert_eq!(
            decode_png("f", &path).unwrap().pixel(0, 0),
            [77, 77, 77, 255]
        );
    }

    #[test]
    fn decode_converts_grayscale_alpha() {
        let path = temp("gray-alpha.png");
        write_png(
            &path,
            1024,
            1024,
            png::ColorType::GrayscaleAlpha,
            png::BitDepth::Eight,
            &[9, 10].repeat(1024 * 1024),
        );
        assert_eq!(decode_png("f", &path).unwrap().pixel(0, 0), [9, 9, 9, 10]);
    }

    #[test]
    fn decode_expands_a_palette_with_transparency() {
        let path = temp("palette.png");
        // 1-bit indices: alternate 0 and 1 across each row.
        write_png(
            &path,
            1024,
            1024,
            png::ColorType::Indexed,
            png::BitDepth::One,
            &vec![0b0101_0101; 128 * 1024],
        );
        let image = decode_png("f", &path).unwrap();
        assert_eq!(image.pixel(0, 0), [255, 0, 0, 255]);
        assert_eq!(image.pixel(1, 0), [0, 0, 255, 128]);
    }

    #[test]
    fn decode_rejects_a_non_png() {
        let path = temp("fake.png");
        std::fs::write(&path, b"GIF89a not a png").unwrap();
        let message = decode_png("[icon] source", &path).unwrap_err().to_string();
        assert!(message.contains("not a PNG"), "{message}");
    }

    #[test]
    fn decode_rejects_a_truncated_png() {
        let path = temp("truncated.png");
        let bytes = Rgba::filled(1024, 1024, [1, 2, 3, 255]).to_png();
        std::fs::write(&path, &bytes[..40]).unwrap();
        assert!(decode_png("f", &path).is_err());
    }

    #[test]
    fn decode_rejects_a_non_square_source() {
        let path = temp("wide.png");
        write_png(
            &path,
            1100,
            1024,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &vec![0; 1100 * 1024],
        );
        assert!(
            decode_png("f", &path)
                .unwrap_err()
                .to_string()
                .contains("square")
        );
    }

    #[test]
    fn decode_rejects_a_small_source() {
        let path = temp("small.png");
        write_png(
            &path,
            512,
            512,
            png::ColorType::Grayscale,
            png::BitDepth::Eight,
            &vec![0; 512 * 512],
        );
        assert!(
            decode_png("f", &path)
                .unwrap_err()
                .to_string()
                .contains("1024x1024")
        );
    }

    #[test]
    fn decode_rejects_dimensions_over_the_limit_before_decoding() {
        // A header claiming 5000x5000 with no image data: refused from the header alone.
        let path = temp("bomb.png");
        let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        let mut ihdr = b"IHDR".to_vec();
        ihdr.extend_from_slice(&5000u32.to_be_bytes());
        ihdr.extend_from_slice(&5000u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        bytes.extend_from_slice(&13u32.to_be_bytes());
        bytes.extend_from_slice(&ihdr);
        let crc = crc32(&ihdr);
        bytes.extend_from_slice(&crc.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(b"IDAT");
        bytes.extend_from_slice(&crc32(b"IDAT").to_be_bytes());
        std::fs::write(&path, bytes).unwrap();
        let message = decode_png("f", &path).unwrap_err().to_string();
        assert!(message.contains("4096"), "{message}");
    }

    #[test]
    fn decode_rejects_a_file_over_64_mib_before_reading_it() {
        let path = temp("huge.png");
        let file = std::fs::File::create(&path).unwrap();
        file.set_len(MAX_FILE_BYTES + 1).unwrap();
        let message = decode_png("f", &path).unwrap_err().to_string();
        std::fs::remove_file(&path).unwrap();
        assert!(message.contains("64 MiB"), "{message}");
    }

    #[test]
    fn decode_rejects_a_directory() {
        let dir = temp("dir.png");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(decode_png("f", &dir).is_err());
    }

    #[test]
    fn check_reads_only_the_header() {
        let path = temp("check.png");
        std::fs::write(&path, Rgba::filled(1024, 1024, [0; 4]).to_png()).unwrap();
        assert_eq!(check_png("f", &path).unwrap(), (1024, 1024));
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = 0xFFFF_FFFFu32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
}
