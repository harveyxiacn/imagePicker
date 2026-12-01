//! Semantic "Style DNA" reference colour & tone matching (`match_reference_adjust`).
//!
//! Analyses a target and a reference image on ~4096 uniformly sampled pixels in linear
//! luminance and OKLab space, fitting global [`Adjust`] sliders and three-way [`Grading`]
//! wheels without external dependencies.

use crate::color::{dec_lut, lum, srgb_enc, to_oklab, wb_matrix};
use crate::{Adjust, Grading, RgbImage};

const MAX_SAMPLES: usize = 4096;
const MID_PV: f32 = 0.4614;

#[derive(Default)]
struct ZoneAcc {
    sum_a: f64,
    sum_b: f64,
    count: usize,
}

impl ZoneAcc {
    fn push(&mut self, a: f32, b: f32) {
        self.sum_a += a as f64;
        self.sum_b += b as f64;
        self.count += 1;
    }

    fn mean(&self) -> Option<[f32; 2]> {
        if self.count >= 16 {
            Some([
                (self.sum_a / self.count as f64) as f32,
                (self.sum_b / self.count as f64) as f32,
            ])
        } else {
            None
        }
    }
}

struct ImageStats {
    lums_lin: Vec<f32>,
    a_vals: Vec<f32>,
    b_vals: Vec<f32>,
    chromas: Vec<f32>,
    chroma_mean: f32,
    shadows: ZoneAcc,
    midtones: ZoneAcc,
    highlights: ZoneAcc,
}

fn analyse(img: &RgbImage) -> Option<ImageStats> {
    if img.width == 0
        || img.height == 0
        || img.data.len() < (img.width as usize * img.height as usize * 3)
    {
        return None;
    }
    let w = img.width as usize;
    let h = img.height as usize;
    let total = w * h;
    let (gw, gh) = if total <= MAX_SAMPLES {
        (w, h)
    } else {
        let s = (MAX_SAMPLES as f64 / total as f64).sqrt();
        let mut gw = ((w as f64 * s).round() as usize).clamp(1, w);
        let mut gh = ((h as f64 * s).round() as usize).clamp(1, h);
        while gw * gh > MAX_SAMPLES {
            if gw >= gh && gw > 1 {
                gw -= 1;
            } else if gh > 1 {
                gh -= 1;
            } else {
                break;
            }
        }
        (gw, gh)
    };

    let n = gw * gh;
    let lut = dec_lut();
    let mut lums_lin = Vec::with_capacity(n);
    let mut a_valid = Vec::with_capacity(n);
    let mut b_valid = Vec::with_capacity(n);
    let mut a_all = Vec::with_capacity(n);
    let mut b_all = Vec::with_capacity(n);
    let mut chromas = Vec::with_capacity(n);
    let mut chroma_sum = 0.0f64;
    let mut chroma_n = 0usize;
    let mut shadows = ZoneAcc::default();
    let mut midtones = ZoneAcc::default();
    let mut highlights = ZoneAcc::default();

    for gy in 0..gh {
        let y = (((gy as f64 + 0.5) / gh as f64) * h as f64) as usize;
        let y = y.min(h - 1);
        for gx in 0..gw {
            let x = (((gx as f64 + 0.5) / gw as f64) * w as f64) as usize;
            let x = x.min(w - 1);
            let i = (y * w + x) * 3;
            let lin = [
                lut[img.data[i] as usize],
                lut[img.data[i + 1] as usize],
                lut[img.data[i + 2] as usize],
            ];
            let y_lin = lum(lin);
            let lab = to_oklab(lin);
            let c = lab[1].hypot(lab[2]);
            lums_lin.push(y_lin);
            a_all.push(lab[1]);
            b_all.push(lab[2]);

            if lab[0] > 0.04 && lab[0] < 0.96 {
                a_valid.push(lab[1]);
                b_valid.push(lab[2]);
                chromas.push(c);
                chroma_sum += c as f64;
                chroma_n += 1;
            }
            if lab[0] < 0.35 {
                shadows.push(lab[1], lab[2]);
            } else if lab[0] <= 0.68 {
                midtones.push(lab[1], lab[2]);
            } else {
                highlights.push(lab[1], lab[2]);
            }
        }
    }

    let (mut a_vals, mut b_vals) = if a_valid.len() >= 8 {
        (a_valid, b_valid)
    } else {
        (a_all, b_all)
    };
    if chromas.is_empty() {
        for (&a, &b) in a_vals.iter().zip(&b_vals) {
            let c = a.hypot(b);
            chromas.push(c);
            chroma_sum += c as f64;
            chroma_n += 1;
        }
    }

    lums_lin.sort_by(|x, y| x.total_cmp(y));
    a_vals.sort_by(|x, y| x.total_cmp(y));
    b_vals.sort_by(|x, y| x.total_cmp(y));
    chromas.sort_by(|x, y| x.total_cmp(y));

    Some(ImageStats {
        lums_lin,
        a_vals,
        b_vals,
        chromas,
        chroma_mean: (chroma_sum / chroma_n.max(1) as f64) as f32,
        shadows,
        midtones,
        highlights,
    })
}

fn quantile(sorted: &[f32], q: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    if sorted.len() == 1 {
        return sorted[0];
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() - 1) as f32;
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let f = pos - lo as f32;
    sorted[lo] + (sorted[hi] - sorted[lo]) * f
}

fn apply_ev_lin(y: f32, ev: f32) -> f32 {
    let mut v = y * ev.exp2();
    if ev > 0.0 {
        let knee = 1.0 - 0.25 * ev.clamp(0.0, 1.0);
        if v > knee {
            v = knee + (1.0 - knee) * (1.0 - (-(v - knee) / (1.0 - knee)).exp());
        }
    }
    v.clamp(0.0, 1.0)
}

fn apply_contrast_enc(p: f32, contrast: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    if contrast == 0.0 {
        return p;
    }
    let c = contrast / 100.0;
    let e = if c >= 0.0 {
        1.0 + 0.8 * c
    } else {
        1.0 / (1.0 + 0.8 * -c)
    };
    if p < MID_PV {
        MID_PV * (p / MID_PV).powf(e)
    } else {
        1.0 - (1.0 - MID_PV) * ((1.0 - p) / (1.0 - MID_PV)).powf(e)
    }
}

fn wb_grey_oklab_shift(temp: f32, tint: f32) -> [f32; 2] {
    if temp == 0.0 && tint == 0.0 {
        return [0.0, 0.0];
    }
    let m = wb_matrix(temp, tint);
    let g = 0.21586f32; // linear value of sRGB 128/255
    let o = [
        ((m[0] + m[1] + m[2]) * g).max(0.0),
        ((m[3] + m[4] + m[5]) * g).max(0.0),
        ((m[6] + m[7] + m[8]) * g).max(0.0),
    ];
    let lab = to_oklab(o);
    [lab[1], lab[2]]
}

fn wheel_from_shift(da: f32, db: f32, strength: f32) -> [f32; 2] {
    let mag = da.hypot(db);
    if mag <= 0.002 || strength <= 0.0 {
        return [0.0, 0.0];
    }
    let hue = db.atan2(da).to_degrees().rem_euclid(360.0);
    // Grading amounts scale OKLab a/b by 0.07 inside prep.rs; cap at 0.55 for subtle splits.
    let amt = ((mag * 0.75) / 0.07).clamp(0.0, 0.55) * strength;
    [hue, amt]
}

fn clean_zero(v: f32) -> f32 {
    if v.abs() < 1e-5 {
        0.0
    } else {
        v
    }
}

/// Fit global [`Adjust`] sliders and three-way [`Grading`] wheels so `target` matches the
/// tonal and chromatic look ("Style DNA") of `reference`, scaled by `strength` (`0..=1`).
///
/// Note: `Adjust.temp` in `ip-render` is measured in Kelvin (`-3000..3000`, see `wb_matrix`),
/// so white-balance temperature shifts are mapped to `[-1500, 1500]` K while `tint` is mapped
/// to `[-60, 60]`.
pub fn match_reference_adjust(target: &RgbImage, reference: &RgbImage, strength: f32) -> Adjust {
    let s = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if s <= 0.0 {
        return Adjust::default();
    }
    let (Some(tgt), Some(ref_)) = (analyse(target), analyse(reference)) else {
        return Adjust::default();
    };

    // ---- 1. Tone & exposure from quantiles (p02 / p10 / p50 / p90 / p98)
    let p02_t = quantile(&tgt.lums_lin, 0.02);
    let p10_t = quantile(&tgt.lums_lin, 0.10);
    let p50_t = quantile(&tgt.lums_lin, 0.50);
    let p90_t = quantile(&tgt.lums_lin, 0.90);
    let p98_t = quantile(&tgt.lums_lin, 0.98);

    let p02_r = quantile(&ref_.lums_lin, 0.02);
    let p10_r = quantile(&ref_.lums_lin, 0.10);
    let p50_r = quantile(&ref_.lums_lin, 0.50);
    let p90_r = quantile(&ref_.lums_lin, 0.90);
    let p98_r = quantile(&ref_.lums_lin, 0.98);

    let ev_raw = (p50_r.max(2e-3) / p50_t.max(2e-3)).log2().clamp(-1.5, 1.5);

    let e02_ev = srgb_enc(apply_ev_lin(p02_t, ev_raw));
    let e10_ev = srgb_enc(apply_ev_lin(p10_t, ev_raw));
    let e90_ev = srgb_enc(apply_ev_lin(p90_t, ev_raw));
    let e98_ev = srgb_enc(apply_ev_lin(p98_t, ev_raw));

    let e02_r = srgb_enc(p02_r);
    let e10_r = srgb_enc(p10_r);
    let e90_r = srgb_enc(p90_r);
    let e98_r = srgb_enc(p98_r);

    let span_t = (e90_ev - e10_ev).max(0.06);
    let span_r = (e90_r - e10_r).max(0.06);
    let contrast_raw = ((span_r / span_t).ln() * 68.0).clamp(-50.0, 50.0);

    let e02_pred = apply_contrast_enc(e02_ev, contrast_raw);
    let e10_pred = apply_contrast_enc(e10_ev, contrast_raw);
    let e90_pred = apply_contrast_enc(e90_ev, contrast_raw);
    let e98_pred = apply_contrast_enc(e98_ev, contrast_raw);

    let d10 = e10_r - e10_pred;
    let d90 = e90_r - e90_pred;
    let shadows_raw = (d10 * 160.0).clamp(-55.0, 55.0);
    let highlights_raw = (d90 * 160.0).clamp(-55.0, 55.0);
    let blacks_raw = (((e02_r - e02_pred) - d10 * 0.5) * 140.0).clamp(-45.0, 45.0);
    let whites_raw = (((e98_r - e98_pred) - d90 * 0.5) * 140.0).clamp(-45.0, 45.0);

    // ---- 2. White balance from OKLab a*/b* medians
    let da_med = quantile(&ref_.a_vals, 0.50) - quantile(&tgt.a_vals, 0.50);
    let db_med = quantile(&ref_.b_vals, 0.50) - quantile(&tgt.b_vals, 0.50);
    let temp_raw = (db_med * 15_000.0).clamp(-1500.0, 1500.0);
    // Warm Planckian shifts naturally carry a slight +a* tilt; subtract it so warm casts
    // primarily drive `temp` instead of leaking into `tint`.
    let tint_raw = ((da_med - 0.15 * db_med) * 1_400.0).clamp(-60.0, 60.0);

    // ---- 3. Vibrance & saturation from OKLab chroma ratio
    let c_mean_t = tgt.chroma_mean;
    let c_mean_r = ref_.chroma_mean;
    let c_low_t = quantile(&tgt.chromas, 0.35);
    let c_low_r = quantile(&ref_.chromas, 0.35);
    let sat_ratio = (c_mean_r + 0.015) / (c_mean_t + 0.015);
    let low_ratio = (c_low_r + 0.015) / (c_low_t + 0.015);
    let saturation_raw = ((sat_ratio - 1.0) * 45.0).clamp(-45.0, 45.0);
    let vibrance_raw = ((low_ratio - 1.0) * 50.0).clamp(-45.0, 45.0);

    // ---- 4. Three-way split-tone grading from per-zone residual OKLab shifts
    let wb_shift = wb_grey_oklab_shift(temp_raw, tint_raw);
    let zone_wheel = |tz: &ZoneAcc, rz: &ZoneAcc| -> [f32; 2] {
        match (tz.mean(), rz.mean()) {
            (Some(ta), Some(ra)) => {
                let da = ra[0] - ta[0] - wb_shift[0];
                let db = ra[1] - ta[1] - wb_shift[1];
                wheel_from_shift(da, db, s)
            }
            _ => [0.0, 0.0],
        }
    };
    let w_sh = zone_wheel(&tgt.shadows, &ref_.shadows);
    let w_mid = zone_wheel(&tgt.midtones, &ref_.midtones);
    let w_hi = zone_wheel(&tgt.highlights, &ref_.highlights);
    let grading = if w_sh[1] > 0.0 || w_mid[1] > 0.0 || w_hi[1] > 0.0 {
        Some(Grading {
            shadows: w_sh,
            midtones: w_mid,
            highlights: w_hi,
            balance: 0.0,
        })
    } else {
        None
    };

    Adjust {
        exposure: clean_zero(ev_raw * s),
        contrast: clean_zero(contrast_raw * s),
        highlights: clean_zero(highlights_raw * s),
        shadows: clean_zero(shadows_raw * s),
        whites: clean_zero(whites_raw * s),
        blacks: clean_zero(blacks_raw * s),
        temp: clean_zero(temp_raw * s),
        tint: clean_zero(tint_raw * s),
        vibrance: clean_zero(vibrance_raw * s),
        saturation: clean_zero(saturation_raw * s),
        grading,
        ..Adjust::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{macbeth, scene, solid, tint};
    use crate::{create_renderer, EditStack, NoAssets, Op, RenderRequest};

    fn render(img: &RgbImage, adj: Adjust) -> RgbImage {
        create_renderer(false)
            .render(&RenderRequest {
                source: img,
                stack: &EditStack {
                    version: 1,
                    ops: vec![Op::Global(adj)],
                },
                masks: &NoAssets,
                luts: &NoAssets,
                max_long_edge: None,
            })
            .expect("render")
    }

    #[test]
    fn identical_image_produces_near_zero_adjust() {
        let img = scene(160, 120, 7);
        let adj = match_reference_adjust(&img, &img, 1.0);
        assert!(adj.exposure.abs() < 1e-4, "{adj:?}");
        assert!(adj.contrast.abs() < 1e-3, "{adj:?}");
        assert!(adj.highlights.abs() < 1e-3, "{adj:?}");
        assert!(adj.shadows.abs() < 1e-3, "{adj:?}");
        assert!(adj.whites.abs() < 1e-3, "{adj:?}");
        assert!(adj.blacks.abs() < 1e-3, "{adj:?}");
        assert!(adj.temp.abs() < 1e-2, "{adj:?}");
        assert!(adj.tint.abs() < 1e-3, "{adj:?}");
        assert!(adj.vibrance.abs() < 1e-3, "{adj:?}");
        assert!(adj.saturation.abs() < 1e-3, "{adj:?}");
        assert!(adj.grading.is_none(), "{adj:?}");
    }

    #[test]
    fn brighter_reference_yields_positive_exposure_within_bounds() {
        let target = scene(160, 120, 3);
        let dark_tgt = tint(&target, [0.45, 0.45, 0.45]);
        let bright_ref = render(
            &target,
            Adjust {
                exposure: 0.9,
                ..Default::default()
            },
        );
        let adj = match_reference_adjust(&dark_tgt, &bright_ref, 1.0);
        assert!(adj.exposure > 0.5 && adj.exposure <= 1.5, "{adj:?}");

        let rev = match_reference_adjust(&bright_ref, &dark_tgt, 1.0);
        assert!(rev.exposure < -0.5 && rev.exposure >= -1.5, "{rev:?}");
    }

    #[test]
    fn warmer_reference_yields_positive_temp_and_cooler_negative() {
        let target = scene(180, 120, 5);
        let warm_ref = render(
            &target,
            Adjust {
                temp: 1100.0,
                ..Default::default()
            },
        );
        let cool_ref = render(
            &target,
            Adjust {
                temp: -1100.0,
                ..Default::default()
            },
        );
        let adj_warm = match_reference_adjust(&target, &warm_ref, 1.0);
        let adj_cool = match_reference_adjust(&target, &cool_ref, 1.0);
        assert!(adj_warm.temp > 150.0, "{adj_warm:?}");
        assert!(adj_cool.temp < -150.0, "{adj_cool:?}");
    }

    #[test]
    fn saturated_reference_yields_positive_vibrance_and_saturation() {
        let target = macbeth(180, 120);
        let vivid_ref = render(
            &target,
            Adjust {
                saturation: 45.0,
                vibrance: 35.0,
                ..Default::default()
            },
        );
        let muted_ref = render(
            &target,
            Adjust {
                saturation: -55.0,
                ..Default::default()
            },
        );
        let adj_vivid = match_reference_adjust(&target, &vivid_ref, 1.0);
        let adj_muted = match_reference_adjust(&target, &muted_ref, 1.0);
        assert!(
            adj_vivid.saturation > 5.0 && adj_vivid.saturation <= 45.0,
            "{adj_vivid:?}"
        );
        assert!(
            adj_vivid.vibrance > 5.0 && adj_vivid.vibrance <= 45.0,
            "{adj_vivid:?}"
        );
        assert!(
            adj_muted.saturation < -8.0 && adj_muted.saturation >= -45.0,
            "{adj_muted:?}"
        );
    }

    #[test]
    fn split_toning_reference_populates_subtle_color_grading() {
        let target = scene(160, 120, 9);
        let cin_ref = render(
            &target,
            Adjust {
                grading: Some(Grading {
                    shadows: [215.0, 0.45],
                    midtones: [0.0, 0.0],
                    highlights: [45.0, 0.35],
                    balance: 0.0,
                }),
                ..Default::default()
            },
        );
        let adj = match_reference_adjust(&target, &cin_ref, 1.0);
        let g = adj.grading.expect("expected color grading");
        assert!(g.shadows[1] > 0.05 && g.shadows[1] <= 0.55, "{g:?}");
        assert!(g.highlights[1] > 0.05 && g.highlights[1] <= 0.55, "{g:?}");
        // Shadows wheel should point near cyan/blue (~215 deg), highlights near warm gold (~45 deg).
        let sh_diff = ((g.shadows[0] - 215.0 + 540.0) % 360.0) - 180.0;
        let hi_diff = ((g.highlights[0] - 45.0 + 540.0) % 360.0) - 180.0;
        assert!(sh_diff.abs() < 40.0, "shadows hue {}: {g:?}", g.shadows[0]);
        assert!(
            hi_diff.abs() < 40.0,
            "highlights hue {}: {g:?}",
            g.highlights[0]
        );
    }

    #[test]
    fn strength_scales_linearly_and_handles_edge_inputs() {
        let target = scene(128, 96, 2);
        let reference = render(
            &target,
            Adjust {
                exposure: 0.7,
                contrast: 25.0,
                temp: 700.0,
                saturation: 30.0,
                ..Default::default()
            },
        );
        let full = match_reference_adjust(&target, &reference, 1.0);
        let half = match_reference_adjust(&target, &reference, 0.5);
        let zero = match_reference_adjust(&target, &reference, 0.0);
        assert_eq!(zero, Adjust::default());
        assert!((half.exposure - full.exposure * 0.5).abs() < 1e-4);
        assert!((half.contrast - full.contrast * 0.5).abs() < 1e-3);
        assert!((half.temp - full.temp * 0.5).abs() < 1e-2);
        assert!((half.saturation - full.saturation * 0.5).abs() < 1e-3);

        // Large image > 4096 pixels exercises uniform downsampling.
        let big_t = solid(128, 128, [80, 90, 100]);
        let big_r = solid(128, 128, [160, 150, 120]);
        let adj_big = match_reference_adjust(&big_t, &big_r, 1.0);
        assert!(
            adj_big.exposure > 0.5 && adj_big.temp > 100.0,
            "{adj_big:?}"
        );
    }
}
