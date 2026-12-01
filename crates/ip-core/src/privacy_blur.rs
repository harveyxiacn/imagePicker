//! Pure-Rust, zero-extra-dependency privacy masking for social sharing.
//!
//! Applies adaptive Gaussian-approximated blur (3-pass separable box blur) or
//! adaptive mosaic pixelation over elliptical face regions with soft-feathered
//! edges so non-face background pixels remain untouched.

use image::{Rgb, RgbImage};
use serde::{Deserialize, Serialize};

/// Privacy redaction mode applied to detected face regions before sharing/export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivacyBlurMode {
    /// Leave the image unmodified.
    #[default]
    None,
    /// Apply an adaptive-radius 3-pass box blur (Gaussian approximation) inside
    /// a soft-feathered ellipse over each face.
    Blur,
    /// Apply an adaptive block-size mosaic pixelation inside a soft-feathered
    /// ellipse over each face.
    Pixelate,
}

/// Normalised (`[0.0, 1.0]`) face bounding box in display orientation, matching
/// `face.bbox_{x,y,w,h}` in the catalog database.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FaceBox {
    /// Left edge as a fraction of image width.
    pub x: f32,
    /// Top edge as a fraction of image height.
    pub y: f32,
    /// Box width as a fraction of image width.
    pub w: f32,
    /// Box height as a fraction of image height.
    pub h: f32,
}

/// Inner ellipse radius (in normalised ellipse units) where mask opacity is 1.0.
const FEATHER_INNER: f32 = 0.80;
/// Outer ellipse radius (in normalised ellipse units) where mask opacity drops to 0.0.
const FEATHER_OUTER: f32 = 1.08;

/// Apply privacy masking in-place to `img` over the given normalised `boxes`.
///
/// - `PrivacyBlurMode::None` or empty `boxes` / zero-sized image is a fast no-op.
/// - Invalid (`!is_finite()`, non-positive size) or fully out-of-bounds boxes are
///   safely ignored.
/// - Partially out-of-bounds boxes are clamped to the image bounds.
/// - Pixels outside every face's feathered ellipse (`dist >= FEATHER_OUTER`) are
///   never modified.
pub fn apply_privacy_mask(img: &mut RgbImage, boxes: &[FaceBox], mode: PrivacyBlurMode) {
    if mode == PrivacyBlurMode::None || boxes.is_empty() {
        return;
    }
    let (img_w, img_h) = img.dimensions();
    if img_w == 0 || img_h == 0 {
        return;
    }

    for &face in boxes {
        let Some(geom) = resolve_face_geometry(face, img_w, img_h) else {
            continue;
        };
        match mode {
            PrivacyBlurMode::None => {}
            PrivacyBlurMode::Blur => apply_blur_region(img, &geom),
            PrivacyBlurMode::Pixelate => apply_pixelate_region(img, &geom),
        }
    }
}

/// Pixel-space geometry for a validated face ellipse that intersects the image.
struct FaceGeometry {
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
    /// Clamped ROI covering the outer feathered ellipse: `[x0, x1) x [y0, y1)`.
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    /// Characteristic face dimension in pixels (`min(face_w, face_h)`).
    face_dim: f32,
}

fn resolve_face_geometry(face: FaceBox, img_w: u32, img_h: u32) -> Option<FaceGeometry> {
    if !face.x.is_finite()
        || !face.y.is_finite()
        || !face.w.is_finite()
        || !face.h.is_finite()
        || face.w <= 0.0
        || face.h <= 0.0
    {
        return None;
    }

    let wf = img_w as f32;
    let hf = img_h as f32;

    let box_w = face.w * wf;
    let box_h = face.h * hf;
    let cx = (face.x + face.w * 0.5) * wf;
    let cy = (face.y + face.h * 0.5) * hf;
    let rx = (box_w * 0.5).max(1.0);
    let ry = (box_h * 0.5).max(1.0);

    let outer_rx = rx * FEATHER_OUTER;
    let outer_ry = ry * FEATHER_OUTER;

    let left = (cx - outer_rx).floor();
    let top = (cy - outer_ry).floor();
    let right = (cx + outer_rx).ceil();
    let bottom = (cy + outer_ry).ceil();

    // Completely outside the image bounds.
    if right <= 0.0 || bottom <= 0.0 || left >= wf || top >= hf {
        return None;
    }

    let x0 = left.clamp(0.0, wf) as u32;
    let y0 = top.clamp(0.0, hf) as u32;
    let x1 = right.clamp(0.0, wf) as u32;
    let y1 = bottom.clamp(0.0, hf) as u32;

    if x0 >= x1 || y0 >= y1 {
        return None;
    }

    Some(FaceGeometry {
        cx,
        cy,
        rx,
        ry,
        x0,
        y0,
        x1,
        y1,
        face_dim: box_w.min(box_h).max(1.0),
    })
}

/// Smoothstep alpha in `[0.0, 1.0]` for pixel `(px, py)` against the face ellipse.
#[inline]
fn ellipse_alpha(px: u32, py: u32, geom: &FaceGeometry) -> f32 {
    let dx = (px as f32 + 0.5 - geom.cx) / geom.rx;
    let dy = (py as f32 + 0.5 - geom.cy) / geom.ry;
    let dist_sq = dx * dx + dy * dy;
    if dist_sq >= FEATHER_OUTER * FEATHER_OUTER {
        return 0.0;
    }
    if dist_sq <= FEATHER_INNER * FEATHER_INNER {
        return 1.0;
    }
    let dist = dist_sq.sqrt();
    let t = ((FEATHER_OUTER - dist) / (FEATHER_OUTER - FEATHER_INNER)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
fn blend_rgb(src: Rgb<u8>, dst: Rgb<u8>, alpha: f32) -> Rgb<u8> {
    if alpha >= 1.0 {
        return dst;
    }
    let inv = 1.0 - alpha;
    Rgb([
        (src[0] as f32 * inv + dst[0] as f32 * alpha)
            .round()
            .clamp(0.0, 255.0) as u8,
        (src[1] as f32 * inv + dst[1] as f32 * alpha)
            .round()
            .clamp(0.0, 255.0) as u8,
        (src[2] as f32 * inv + dst[2] as f32 * alpha)
            .round()
            .clamp(0.0, 255.0) as u8,
    ])
}

/// Adaptive-radius 3-pass separable box blur (Gaussian approximation) over a
/// padded local ROI, blended back through the soft-feathered ellipse mask.
fn apply_blur_region(img: &mut RgbImage, geom: &FaceGeometry) {
    let (img_w, img_h) = img.dimensions();
    let radius = ((geom.face_dim * 0.14).round() as usize).clamp(3, 48);
    let pad = (radius * 2) as u32;

    let bx0 = geom.x0.saturating_sub(pad);
    let by0 = geom.y0.saturating_sub(pad);
    let bx1 = (geom.x1.saturating_add(pad)).min(img_w);
    let by1 = (geom.y1.saturating_add(pad)).min(img_h);

    let bw = (bx1 - bx0) as usize;
    let bh = (by1 - by0) as usize;
    if bw == 0 || bh == 0 {
        return;
    }

    let mut buf = vec![[0u8; 3]; bw * bh];
    for y in 0..bh {
        let sy = by0 + y as u32;
        let row_off = y * bw;
        for x in 0..bw {
            let p = img.get_pixel(bx0 + x as u32, sy);
            buf[row_off + x] = p.0;
        }
    }

    let mut tmp = vec![[0u8; 3]; bw * bh];
    for _ in 0..3 {
        box_blur_horizontal(&buf, &mut tmp, bw, bh, radius);
        box_blur_vertical(&tmp, &mut buf, bw, bh, radius);
    }

    for py in geom.y0..geom.y1 {
        let ly = (py - by0) as usize;
        let row_off = ly * bw;
        for px in geom.x0..geom.x1 {
            let alpha = ellipse_alpha(px, py, geom);
            if alpha <= 0.0 {
                continue;
            }
            let lx = (px - bx0) as usize;
            let blurred = Rgb(buf[row_off + lx]);
            let orig = *img.get_pixel(px, py);
            img.put_pixel(px, py, blend_rgb(orig, blurred, alpha));
        }
    }
}

/// 1D horizontal sliding-window box blur with edge clamping (O(1) per pixel).
fn box_blur_horizontal(src: &[[u8; 3]], dst: &mut [[u8; 3]], w: usize, h: usize, radius: usize) {
    let win = (radius * 2 + 1) as u32;
    let half = win / 2;
    let max_x = w - 1;

    for y in 0..h {
        let row = y * w;
        let mut sum = [0u32; 3];

        // Initialise window centred at x = 0.
        let left_edge = src[row];
        let left_count = (radius + 1) as u32;
        sum[0] = left_edge[0] as u32 * left_count;
        sum[1] = left_edge[1] as u32 * left_count;
        sum[2] = left_edge[2] as u32 * left_count;
        for dx in 1..=radius {
            let p = src[row + dx.min(max_x)];
            sum[0] += p[0] as u32;
            sum[1] += p[1] as u32;
            sum[2] += p[2] as u32;
        }

        for x in 0..w {
            dst[row + x] = [
                ((sum[0] + half) / win) as u8,
                ((sum[1] + half) / win) as u8,
                ((sum[2] + half) / win) as u8,
            ];

            let out_idx = x.saturating_sub(radius);
            let in_idx = (x + radius + 1).min(max_x);
            let p_out = src[row + out_idx];
            let p_in = src[row + in_idx];
            sum[0] = sum[0] + p_in[0] as u32 - p_out[0] as u32;
            sum[1] = sum[1] + p_in[1] as u32 - p_out[1] as u32;
            sum[2] = sum[2] + p_in[2] as u32 - p_out[2] as u32;
        }
    }
}

/// 1D vertical sliding-window box blur with edge clamping (O(1) per pixel).
fn box_blur_vertical(src: &[[u8; 3]], dst: &mut [[u8; 3]], w: usize, h: usize, radius: usize) {
    let win = (radius * 2 + 1) as u32;
    let half = win / 2;
    let max_y = h - 1;

    for x in 0..w {
        let mut sum = [0u32; 3];

        // Initialise window centred at y = 0.
        let top_edge = src[x];
        let top_count = (radius + 1) as u32;
        sum[0] = top_edge[0] as u32 * top_count;
        sum[1] = top_edge[1] as u32 * top_count;
        sum[2] = top_edge[2] as u32 * top_count;
        for dy in 1..=radius {
            let p = src[dy.min(max_y) * w + x];
            sum[0] += p[0] as u32;
            sum[1] += p[1] as u32;
            sum[2] += p[2] as u32;
        }

        for y in 0..h {
            dst[y * w + x] = [
                ((sum[0] + half) / win) as u8,
                ((sum[1] + half) / win) as u8,
                ((sum[2] + half) / win) as u8,
            ];

            let out_y = y.saturating_sub(radius);
            let in_y = (y + radius + 1).min(max_y);
            let p_out = src[out_y * w + x];
            let p_in = src[in_y * w + x];
            sum[0] = sum[0] + p_in[0] as u32 - p_out[0] as u32;
            sum[1] = sum[1] + p_in[1] as u32 - p_out[1] as u32;
            sum[2] = sum[2] + p_in[2] as u32 - p_out[2] as u32;
        }
    }
}

/// Adaptive block-size mosaic pixelation over the face ellipse.
fn apply_pixelate_region(img: &mut RgbImage, geom: &FaceGeometry) {
    let block = ((geom.face_dim / 10.0).round() as u32).clamp(4, 64);

    let mut by = geom.y0;
    while by < geom.y1 {
        let by_end = (by + block).min(geom.y1);
        let mut bx = geom.x0;
        while bx < geom.x1 {
            let bx_end = (bx + block).min(geom.x1);

            // Average RGB over the block.
            let mut sum = [0u64; 3];
            let mut count = 0u64;
            for py in by..by_end {
                for px in bx..bx_end {
                    let p = img.get_pixel(px, py).0;
                    sum[0] += p[0] as u64;
                    sum[1] += p[1] as u64;
                    sum[2] += p[2] as u64;
                    count += 1;
                }
            }

            if let Some(avg_r) = (sum[0] + count / 2).checked_div(count) {
                let avg = Rgb([
                    avg_r as u8,
                    (sum[1] + count / 2).checked_div(count).unwrap_or(0) as u8,
                    (sum[2] + count / 2).checked_div(count).unwrap_or(0) as u8,
                ]);
                for py in by..by_end {
                    for px in bx..bx_end {
                        let alpha = ellipse_alpha(px, py, geom);
                        if alpha <= 0.0 {
                            continue;
                        }
                        let orig = *img.get_pixel(px, py);
                        img.put_pixel(px, py, blend_rgb(orig, avg, alpha));
                    }
                }
            }

            bx = bx_end;
        }
        by = by_end;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a deterministic high-frequency checkerboard image so both blur and
    /// pixelation produce a clearly measurable variance drop inside the mask.
    fn checkerboard_image(w: u32, h: u32) -> RgbImage {
        let mut img = RgbImage::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let high = ((x ^ y) & 1) == 0;
                let pixel = if high {
                    Rgb([240, 220, 200])
                } else {
                    Rgb([20, 40, 60])
                };
                img.put_pixel(x, y, pixel);
            }
        }
        img
    }

    fn region_luma_variance(img: &RgbImage, x0: u32, y0: u32, x1: u32, y1: u32) -> f64 {
        let mut vals = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let p = img.get_pixel(x, y).0;
                let luma = 0.299 * p[0] as f64 + 0.587 * p[1] as f64 + 0.114 * p[2] as f64;
                vals.push(luma);
            }
        }
        let mean = vals.iter().sum::<f64>() / vals.len() as f64;
        vals.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / vals.len() as f64
    }

    #[test]
    fn none_mode_leaves_image_unchanged() {
        let orig = checkerboard_image(128, 128);
        let mut img = orig.clone();
        let boxes = [FaceBox {
            x: 0.25,
            y: 0.25,
            w: 0.5,
            h: 0.5,
        }];
        apply_privacy_mask(&mut img, &boxes, PrivacyBlurMode::None);
        assert_eq!(img.as_raw(), orig.as_raw());
    }

    #[test]
    fn blur_smooths_face_and_preserves_background() {
        let orig = checkerboard_image(160, 160);
        let mut img = orig.clone();
        let face = FaceBox {
            x: 0.30,
            y: 0.30,
            w: 0.40,
            h: 0.40,
        };
        let before_var = region_luma_variance(&orig, 64, 64, 96, 96);

        apply_privacy_mask(&mut img, &[face], PrivacyBlurMode::Blur);

        let after_var = region_luma_variance(&img, 64, 64, 96, 96);
        assert!(
            after_var < before_var * 0.05,
            "expected strong variance drop inside blurred face: before={before_var:.1}, after={after_var:.1}"
        );

        // Background corners well outside the feathered ellipse must remain byte-for-byte identical.
        for y in 0..24 {
            for x in 0..24 {
                assert_eq!(img.get_pixel(x, y), orig.get_pixel(x, y));
            }
        }
        for y in 136..160 {
            for x in 136..160 {
                assert_eq!(img.get_pixel(x, y), orig.get_pixel(x, y));
            }
        }
    }

    #[test]
    fn pixelate_quantizes_face_and_preserves_background() {
        let orig = checkerboard_image(160, 160);
        let mut img = orig.clone();
        let face = FaceBox {
            x: 0.25,
            y: 0.25,
            w: 0.50,
            h: 0.50,
        };
        let before_var = region_luma_variance(&orig, 64, 64, 96, 96);

        apply_privacy_mask(&mut img, &[face], PrivacyBlurMode::Pixelate);

        let after_var = region_luma_variance(&img, 64, 64, 96, 96);
        assert!(
            after_var < before_var * 0.05,
            "expected mosaic blocks to collapse checkerboard variance: before={before_var:.1}, after={after_var:.1}"
        );

        // Background corners outside the ellipse must be untouched.
        for y in 0..20 {
            for x in 0..20 {
                assert_eq!(img.get_pixel(x, y), orig.get_pixel(x, y));
            }
        }
        for y in 140..160 {
            for x in 140..160 {
                assert_eq!(img.get_pixel(x, y), orig.get_pixel(x, y));
            }
        }
    }

    #[test]
    fn out_of_bounds_and_empty_boxes_are_safe() {
        let orig = checkerboard_image(64, 64);

        // Empty slice.
        let mut img = orig.clone();
        apply_privacy_mask(&mut img, &[], PrivacyBlurMode::Blur);
        assert_eq!(img.as_raw(), orig.as_raw());

        // Invalid & completely out-of-bounds boxes.
        let bad_boxes = [
            FaceBox {
                x: 0.2,
                y: 0.2,
                w: 0.0,
                h: 0.3,
            },
            FaceBox {
                x: 0.2,
                y: 0.2,
                w: -0.1,
                h: 0.3,
            },
            FaceBox {
                x: f32::NAN,
                y: 0.2,
                w: 0.2,
                h: 0.2,
            },
            FaceBox {
                x: 0.2,
                y: f32::INFINITY,
                w: 0.2,
                h: 0.2,
            },
            FaceBox {
                x: 2.0,
                y: 2.0,
                w: 0.3,
                h: 0.3,
            },
            FaceBox {
                x: -1.5,
                y: -1.5,
                w: 0.2,
                h: 0.2,
            },
        ];
        apply_privacy_mask(&mut img, &bad_boxes, PrivacyBlurMode::Blur);
        apply_privacy_mask(&mut img, &bad_boxes, PrivacyBlurMode::Pixelate);
        assert_eq!(img.as_raw(), orig.as_raw());

        // Partially overlapping border box must not panic and must only affect the border.
        let edge_box = FaceBox {
            x: -0.1,
            y: -0.1,
            w: 0.35,
            h: 0.35,
        };
        apply_privacy_mask(&mut img, &[edge_box], PrivacyBlurMode::Blur);
        apply_privacy_mask(&mut img, &[edge_box], PrivacyBlurMode::Pixelate);
        // Far opposite corner stays untouched.
        assert_eq!(img.get_pixel(63, 63), orig.get_pixel(63, 63));
    }

    #[test]
    fn serde_roundtrip_uses_snake_case() {
        assert_eq!(
            serde_json::to_string(&PrivacyBlurMode::None).unwrap(),
            "\"none\""
        );
        assert_eq!(
            serde_json::to_string(&PrivacyBlurMode::Blur).unwrap(),
            "\"blur\""
        );
        assert_eq!(
            serde_json::to_string(&PrivacyBlurMode::Pixelate).unwrap(),
            "\"pixelate\""
        );
        let parsed: PrivacyBlurMode = serde_json::from_str("\"pixelate\"").unwrap();
        assert_eq!(parsed, PrivacyBlurMode::Pixelate);
    }
}
