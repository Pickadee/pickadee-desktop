//! Camera colour to sRGB, the dcraw way: the camera's XYZ→camera matrix (D65) times sRGB→XYZ
//! gives sRGB→camera; each row is scaled to sum to 1 so that white stays white; the inverse takes
//! white-balanced camera RGB to linear sRGB.

pub const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

const SRGB_TO_XYZ: [[f64; 3]; 3] =
    [[0.4124564, 0.3575761, 0.1804375], [0.2126729, 0.7151522, 0.0721750], [0.0193339, 0.1191920, 0.9503041]];

/// Row-major 3×3 matrix taking white-balanced camera RGB to linear sRGB; None when the camera
/// matrix can't be inverted.
pub fn rgb_from_cam(xyz_to_cam: &[f32; 9]) -> Option<[f32; 9]> {
    let mut cam_from_rgb = [[0.0f64; 3]; 3];
    for (i, row) in cam_from_rgb.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            *v = (0..3).map(|k| f64::from(xyz_to_cam[i * 3 + k]) * SRGB_TO_XYZ[k][j]).sum();
        }
        let sum: f64 = row.iter().sum();
        if sum.abs() < 1e-9 {
            return None;
        }
        row.iter_mut().for_each(|v| *v /= sum);
    }
    let inv = invert3(&cam_from_rgb)?;
    let mut out = [0f32; 9];
    for i in 0..3 {
        for j in 0..3 {
            out[i * 3 + j] = inv[i][j] as f32;
        }
    }
    Some(out)
}

fn invert3(m: &[[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let det = m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    Some([
        [
            (m[1][1] * m[2][2] - m[1][2] * m[2][1]) / det,
            (m[0][2] * m[2][1] - m[0][1] * m[2][2]) / det,
            (m[0][1] * m[1][2] - m[0][2] * m[1][1]) / det,
        ],
        [
            (m[1][2] * m[2][0] - m[1][0] * m[2][2]) / det,
            (m[0][0] * m[2][2] - m[0][2] * m[2][0]) / det,
            (m[0][2] * m[1][0] - m[0][0] * m[1][2]) / det,
        ],
        [
            (m[1][0] * m[2][1] - m[1][1] * m[2][0]) / det,
            (m[0][1] * m[2][0] - m[0][0] * m[2][1]) / det,
            (m[0][0] * m[1][1] - m[0][1] * m[1][0]) / det,
        ],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const XYZ_TO_SRGB: [f32; 9] =
        [3.2404542, -1.5371385, -0.4985314, -0.9692660, 1.8760108, 0.0415560, 0.0556434, -0.2040259, 1.0572252];
    const A6700_D65: [f32; 9] = [0.6972, -0.2408, -0.06, -0.433, 1.2101, 0.2515, -0.0388, 0.1277, 0.5847];

    #[test]
    fn an_srgb_camera_needs_no_conversion() {
        let m = rgb_from_cam(&XYZ_TO_SRGB).unwrap();
        for (i, v) in m.iter().enumerate() {
            let expected = if i % 4 == 0 { 1.0 } else { 0.0 };
            assert!((v - expected).abs() < 1e-3, "{m:?}");
        }
    }

    #[test]
    fn white_stays_white() {
        let m = rgb_from_cam(&A6700_D65).unwrap();
        for row in m.chunks(3) {
            assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-4, "{m:?}");
        }
    }

    #[test]
    fn a_singular_matrix_has_no_inverse() {
        assert_eq!(rgb_from_cam(&[0.0; 9]), None);
    }
}
