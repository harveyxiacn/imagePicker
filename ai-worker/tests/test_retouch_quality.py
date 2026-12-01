"""Lightweight regression tests for inpaint Lab ring matching and feathered tiled upscaling."""

from __future__ import annotations

import cv2
import numpy as np

from imagepicker_ai.enhance.ops import upscale_tiled
from imagepicker_ai.inpaint.core import FillEngine, inpaint_arrays
from imagepicker_ai.tiling import run_tiled


def _lab(rgb: np.ndarray) -> np.ndarray:
    return cv2.cvtColor(rgb, cv2.COLOR_RGB2LAB).astype(np.float32)


def test_inpaint_lab_ring_matching_corrects_luminance_and_chroma_cast():
    """Lab ring matching should remove model colour/luma shift inside the hole."""
    h, w = 512, 512
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    # Smooth natural gradient background (warm peach -> teal)
    clean = np.stack(
        [
            150.0 + 35.0 * (xx / w),
            135.0 + 25.0 * (yy / h),
            120.0 - 20.0 * (xx / w),
        ],
        axis=2,
    )
    clean_u8 = np.clip(np.rint(clean), 0, 255).astype(np.uint8)

    mask = np.zeros((h, w), np.float32)
    mask[210:300, 210:300] = 1.0
    hole = mask > 0.5

    # Mock fill engine returns the clean crop shifted in Lab space (within limits: L-14, a+8, b-9).
    def shifted_fill(crop: np.ndarray, _m: np.ndarray) -> np.ndarray:
        crop_lab = cv2.cvtColor(crop, cv2.COLOR_RGB2LAB).astype(np.float32)
        # crop matches clean outside the hole, so let's reconstruct clean inside the crop size
        # by returning the clean crop itself with an injected Lab cast.
        shifted = crop_lab + np.array([-14.0, 8.0, -9.0], np.float32)
        shifted = np.clip(np.rint(shifted), 0, 255).astype(np.uint8)
        return cv2.cvtColor(shifted, cv2.COLOR_LAB2RGB)

    # Put clean inside `img` outside hole, and corrupted block inside hole; our engine uses
    # clean_u8 directly via closure so the mock simulates a model that predicts clean + cast.
    def biased_oracle_engine(crop: np.ndarray, _m: np.ndarray) -> np.ndarray:
        assert crop.shape[:2] == (512, 512)
        return shifted_fill(clean_u8, _m)

    img = clean_u8.copy()
    img[hole] = [20, 220, 20]  # arbitrary removed object inside the hole

    out = inpaint_arrays(img, mask, FillEngine(512, biased_oracle_engine), grain=False)
    assert out is not None
    x, y, pw, ph = out.rect
    comp = img.copy()
    alpha = out.patch[..., 3:4].astype(np.float32) / 255.0
    comp[y : y + ph, x : x + pw] = np.rint(
        comp[y : y + ph, x : x + pw] * (1.0 - alpha) + out.patch[..., :3] * alpha
    ).astype(np.uint8)

    # Uncorrected model output would have ~14+ Lab units of error; ring matching brings it close.
    raw_err = float(np.linalg.norm((_lab(biased_oracle_engine(clean_u8, mask)) - _lab(clean_u8))[hole], axis=1).mean())
    matched_err = float(np.linalg.norm((_lab(comp) - _lab(clean_u8))[hole], axis=1).mean())
    assert raw_err > 15.0
    assert matched_err < 4.5, (raw_err, matched_err)
    # Outside the patch rect, pixels are untouched.
    assert np.array_equal(comp[:50, :50], img[:50, :50])


def test_inpaint_lab_ring_matching_respects_clamping_limits():
    """Extreme model bias must stay clamped without overflow or NaN."""
    h, w = 512, 512
    img = np.full((h, w, 3), 130, np.uint8)
    mask = np.zeros((h, w), np.float32)
    mask[220:280, 220:280] = 1.0

    def extreme_dark_engine(crop: np.ndarray, _m: np.ndarray) -> np.ndarray:
        return np.full_like(crop, 20)

    out = inpaint_arrays(img, mask, FillEngine(512, extreme_dark_engine), grain=False)
    assert out is not None
    assert np.isfinite(out.patch).all()
    # Correction is capped (18 Lab L units), so 20 cannot jump all the way to 130.
    x, y, pw, ph = out.rect
    cx, cy = 250 - x, 250 - y
    centre_luma = float(out.patch[cy, cx, :3].mean())
    assert 25.0 < centre_luma < 105.0, centre_luma


def test_upscale_tiled_feathered_stitching_smooths_tile_seams():
    """Feathered overlap stitching (blend=True) must suppress tile-boundary discontinuities."""
    h, w = 103, 79
    yy, xx = np.mgrid[0:h, 0:w].astype(np.float32)
    img = np.stack(
        [
            80.0 + 90.0 * (xx / w),
            90.0 + 80.0 * (yy / h),
            120.0 + 40.0 * np.sin(xx * 0.1),
        ],
        axis=2,
    ).astype(np.uint8)

    # Simulate a restoration network whose window attention dims near tile borders.
    def border_attenuated_x2(batch: np.ndarray) -> np.ndarray:
        _, _, th, tw = batch.shape
        up = np.repeat(np.repeat(batch, 2, axis=2), 2, axis=3)
        wy = np.ones(th * 2, np.float32)
        wx = np.ones(tw * 2, np.float32)
        wy[:6] = 0.85
        wy[-6:] = 0.85
        wx[:6] = 0.85
        wx[-6:] = 0.85
        return np.clip(up * (wy[None, None, :, None] * wx[None, None, None, :]), 0.0, 1.0)

    progress_log: list[tuple[int, int]] = []
    feathered = upscale_tiled(
        img,
        border_attenuated_x2,
        scale=2,
        tile=64,
        strength=1.0,
        progress=lambda d, t: progress_log.append((d, t)),
    )
    assert feathered.shape == (h * 2, w * 2, 3)
    assert len(progress_log) >= 4
    assert progress_log[-1][0] == progress_log[-1][1]

    # Compare interior tile seam smoothness against unblended hard cropping (blend=False).
    unblended = run_tiled(img, border_attenuated_x2, tile=64, overlap=16, scale=2, blend=False)
    # With tile=64, overlap=16, step=32: interior x-seam sits around x = 48*2 = 96.
    seam_band = slice(20, 140), slice(60, 130)
    gx_feathered = np.abs(np.diff(feathered[seam_band].astype(np.float32), axis=1)).max()
    gx_unblended = np.abs(np.diff(unblended[seam_band].astype(np.float32), axis=1)).max()
    assert gx_feathered < gx_unblended * 0.6 or gx_feathered < 6.0, (gx_feathered, gx_unblended)


def test_upscale_tiled_strength_blends_with_bicubic():
    """strength=0 matches bicubic resize; strength=0.5 blends halfway with the upscaled output."""
    rng = np.random.default_rng(7)
    img = rng.integers(30, 220, (53, 71, 3), dtype=np.uint8)
    scale = 2
    bicubic = cv2.resize(img, (71 * scale, 53 * scale), interpolation=cv2.INTER_CUBIC)

    def brighter_x2(batch: np.ndarray) -> np.ndarray:
        up = np.repeat(np.repeat(batch, scale, axis=2), scale, axis=3)
        return np.clip(up + 0.15, 0.0, 1.0)

    out_0 = upscale_tiled(img, brighter_x2, scale=scale, tile=48, strength=0.0)
    out_half = upscale_tiled(img, brighter_x2, scale=scale, tile=48, strength=0.5)
    out_1 = upscale_tiled(img, brighter_x2, scale=scale, tile=48, strength=1.0)

    assert out_0.shape == bicubic.shape
    assert np.array_equal(out_0, bicubic)
    mid = (bicubic.astype(np.float32) + out_1.astype(np.float32)) * 0.5
    assert np.abs(out_half.astype(np.float32) - mid).max() <= 1.5
