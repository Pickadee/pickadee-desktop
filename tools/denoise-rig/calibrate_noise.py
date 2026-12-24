"""The constant behind the viewer's noise estimate (ui/src/lib/viewer/pipeline.ts, `sigma`).

The probe shader stores, for each block, the mean |Laplacian| over 4x4 neighbouring pixels; the
noise is read from a low quantile of those blocks. This simulates unit white noise and prints
where each quantile lands, per unit sigma. pipeline.ts uses the 2% quantile: 2.341.

    python tools/denoise-rig/calibrate_noise.py
"""
import numpy as np

QUANTILES = (2, 3, 5, 10)


def main() -> None:
    rng = np.random.default_rng(1)
    found = []
    for _ in range(20):
        n = rng.standard_normal((6 * 128, 6 * 192))
        lap = (4 * n[1:-1, 1:-1] - 2 * (n[1:-1, :-2] + n[1:-1, 2:] + n[:-2, 1:-1] + n[2:, 1:-1])
               + n[:-2, :-2] + n[:-2, 2:] + n[2:, :-2] + n[2:, 2:])
        a = np.abs(lap)
        # One block of 4x4 neighbouring Laplacians per probe texel.
        h, w = (a.shape[0] // 6) * 6, (a.shape[1] // 6) * 6
        blocks = a[:h, :w].reshape(h // 6, 6, w // 6, 6)[:, :4, :, :4].mean(axis=(1, 3))
        found.append([np.percentile(blocks, q) for q in QUANTILES])
    found = np.array(found)
    for i, q in enumerate(QUANTILES):
        print(f"{q:>2}% of blocks: {found[:, i].mean():.4f} sigma (+- {found[:, i].std():.4f})")
    print(f"mean |Laplacian| of one pixel: {6 * np.sqrt(2 / np.pi):.4f} sigma")


if __name__ == "__main__":
    main()
