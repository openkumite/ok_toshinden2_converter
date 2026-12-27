//! 3x3 matrices and the game's angles (4096 a full turn), through the pinned `libm`: the same bits on every platform.
#![allow(clippy::indexing_slicing)] // rows and columns 0..3 of fixed arrays
use std::f64::consts::PI;

pub type V3 = [f64; 3];
pub type M3 = [[f64; 3]; 3];
/// A rotation and a position.
pub type Place = (M3, V3);

pub fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
pub fn apply(a: &M3, v: V3) -> V3 {
    std::array::from_fn(|i| (0..3).map(|k| a[i][k] * v[k]).sum())
}
pub fn transpose(a: &M3) -> M3 {
    std::array::from_fn(|i| std::array::from_fn(|j| a[j][i]))
}
pub fn add(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] + b[i])
}
pub fn sub(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}
/// Sine and cosine of a game angle.
pub fn sin_cos(a: i32) -> (f64, f64) {
    libm::sincos(f64::from(a) * PI / 2048.)
}
/// The game's order (0x80180314): Ry(-y) * Rx(x) * Rz(z).
pub fn euler(r: [i32; 3]) -> M3 {
    let [(sx, cx), (sy, cy), (sz, cz)] = r.map(sin_cos);
    [
        [cy * cz - sy * sx * sz, -cy * sz - sy * sx * cz, -sy * cx],
        [cx * sz, cx * cz, -sx],
        [sy * cz + cy * sx * sz, -sy * sz + cy * sx * cz, cy * cx],
    ]
}
pub fn to_euler(m: &M3) -> [i32; 3] {
    let angle = |radians: f64| (radians * 2048. / PI).round() as i32;
    [
        angle(libm::asin((-m[1][2]).clamp(-1., 1.))),
        angle(libm::atan2(-m[0][2], m[2][2])),
        angle(libm::atan2(m[1][0], m[1][1])),
    ]
}
/// `w` as seen from `parent`.
pub fn local(w: Place, parent: Place) -> Place {
    let inv = transpose(&parent.0);
    (mul(&inv, &w.0), apply(&inv, sub(w.1, parent.1)))
}

/// Metres per game unit: fighters come out around human height.
pub const SCALE: f64 = 1. / 330.;

/// The game is x right, y down, z forward; glTF is y up, z toward the viewer.
pub fn position(v: V3) -> V3 {
    [v[0] * SCALE, -v[1] * SCALE, -v[2] * SCALE]
}
/// A rotation as a glTF quaternion, axes turned as in [`position`].
pub fn quaternion(m: &M3) -> [f64; 4] {
    let s = [1., -1., -1.];
    let m: M3 = std::array::from_fn(|i| std::array::from_fn(|j| m[i][j] * s[i] * s[j]));
    let t = m[0][0] + m[1][1] + m[2][2];
    let q = if t > 0. {
        let s = (t + 1.).sqrt() * 2.;
        [(m[2][1] - m[1][2]) / s, (m[0][2] - m[2][0]) / s, (m[1][0] - m[0][1]) / s, s / 4.]
    } else {
        let i = (0..3).max_by(|&a, &b| m[a][a].total_cmp(&m[b][b])).unwrap_or(0);
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        let s = (1. + m[i][i] - m[j][j] - m[k][k]).max(0.).sqrt() * 2.;
        let mut q = [0.; 4];
        q[i] = s / 4.;
        q[j] = (m[j][i] + m[i][j]) / s;
        q[k] = (m[k][i] + m[i][k]) / s;
        q[3] = (m[k][j] - m[j][k]) / s;
        q
    };
    let l = q.iter().map(|x| x * x).sum::<f64>().sqrt();
    q.map(|x| x / l)
}

#[test]
fn euler_round_trip() {
    for r in [[100, -700, 1500], [-900, 2000, -30], [0, 0, 0]] {
        assert_eq!(to_euler(&euler(r)), r);
    }
}
