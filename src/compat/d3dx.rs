//! DirectX 8 math types used by the game, reimplemented in Rust.
//!
//! The original uses D3DX's row-major matrices (`m[row][col]` with the
//! translation in row 3); these types keep that convention.

use std::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

pub type D3DCOLOR = u32;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct D3DXVECTOR2 {
    pub x: f32,
    pub y: f32,
}

impl D3DXVECTOR2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct D3DXVECTOR3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl D3DXVECTOR3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    #[must_use]
    pub fn length(&self) -> f32 {
        (self.x * self.x + self.y * self.y + self.z * self.z).sqrt()
    }

    #[must_use]
    pub fn length_sq(&self) -> f32 {
        self.x * self.x + self.y * self.y + self.z * self.z
    }
}

impl Add for D3DXVECTOR3 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}
impl Sub for D3DXVECTOR3 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}
impl Neg for D3DXVECTOR3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}
impl Mul<f32> for D3DXVECTOR3 {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}
impl Div<f32> for D3DXVECTOR3 {
    type Output = Self;
    fn div(self, rhs: f32) -> Self {
        Self::new(self.x / rhs, self.y / rhs, self.z / rhs)
    }
}
impl AddAssign for D3DXVECTOR3 {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}
impl SubAssign for D3DXVECTOR3 {
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct D3DXVECTOR4 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

impl D3DXVECTOR4 {
    pub const fn new(x: f32, y: f32, z: f32, w: f32) -> Self {
        Self { x, y, z, w }
    }
}

/// Row-major 4x4, matching `D3DXMATRIX::m[row][col]`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct D3DXMATRIX {
    pub m: [[f32; 4]; 4],
}

impl Default for D3DXMATRIX {
    fn default() -> Self {
        Self::identity()
    }
}

impl D3DXMATRIX {
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            m: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    /// `m[row]`, matching the C++ `.m[row][col]` access.
    #[must_use]
    pub fn row(&self, row: usize) -> [f32; 4] {
        self.m[row]
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct D3DXQUATERNION {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(non_snake_case, reason = "DirectX SDK field names are kept verbatim")]
pub struct D3DVIEWPORT8 {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub minZ: f32,
    pub maxZ: f32,
}

#[must_use]
pub fn d3dx_to_radian(degrees: f32) -> f32 {
    degrees * (std::f32::consts::PI / 180.0)
}

#[must_use]
pub fn d3dx_vec3_dot(a: &D3DXVECTOR3, b: &D3DXVECTOR3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

#[must_use]
pub fn d3dx_vec3_cross(a: &D3DXVECTOR3, b: &D3DXVECTOR3) -> D3DXVECTOR3 {
    D3DXVECTOR3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

#[must_use]
pub fn d3dx_vec3_length(v: &D3DXVECTOR3) -> f32 {
    v.length()
}

#[must_use]
pub fn d3dx_vec3_length_sq(v: &D3DXVECTOR3) -> f32 {
    v.length_sq()
}

/// Returns the normalized vector; the original returns `NULL` for a zero-length
/// vector, so use [`d3dx_vec3_normalize_opt`] when that matters.
#[must_use]
pub fn d3dx_vec3_normalize(v: &D3DXVECTOR3) -> D3DXVECTOR3 {
    let len = v.length();
    if len == 0.0 {
        return *v;
    }
    *v / len
}

#[must_use]
pub fn d3dx_vec3_normalize_opt(v: &D3DXVECTOR3) -> Option<D3DXVECTOR3> {
    let len = v.length();
    (len != 0.0).then(|| *v / len)
}

#[must_use]
pub fn d3dx_vec3_transform_coord(v: &D3DXVECTOR3, m: &D3DXMATRIX) -> D3DXVECTOR3 {
    let x = v.x * m.m[0][0] + v.y * m.m[1][0] + v.z * m.m[2][0] + m.m[3][0];
    let y = v.x * m.m[0][1] + v.y * m.m[1][1] + v.z * m.m[2][1] + m.m[3][1];
    let z = v.x * m.m[0][2] + v.y * m.m[1][2] + v.z * m.m[2][2] + m.m[3][2];
    let w = v.x * m.m[0][3] + v.y * m.m[1][3] + v.z * m.m[2][3] + m.m[3][3];
    let inv = if w == 0.0 { 1.0 } else { 1.0 / w };
    D3DXVECTOR3::new(x * inv, y * inv, z * inv)
}

#[must_use]
pub fn d3dx_matrix_identity() -> D3DXMATRIX {
    D3DXMATRIX::identity()
}

/// `D3DXMatrixMultiply(out, a, b)` — row-major `out = a * b`.
#[must_use]
pub fn d3dx_matrix_multiply(a: &D3DXMATRIX, b: &D3DXMATRIX) -> D3DXMATRIX {
    let mut out = D3DXMATRIX::identity();
    for row in 0..4 {
        for col in 0..4 {
            out.m[row][col] = (0..4).map(|k| a.m[row][k] * b.m[k][col]).sum();
        }
    }
    out
}

#[must_use]
pub fn d3dx_matrix_rotation_x(angle: f32) -> D3DXMATRIX {
    let (s, c) = angle.sin_cos();
    let mut m = D3DXMATRIX::identity();
    m.m[1][1] = c;
    m.m[1][2] = s;
    m.m[2][1] = -s;
    m.m[2][2] = c;
    m
}

#[must_use]
pub fn d3dx_matrix_rotation_y(angle: f32) -> D3DXMATRIX {
    let (s, c) = angle.sin_cos();
    let mut m = D3DXMATRIX::identity();
    m.m[0][0] = c;
    m.m[0][2] = -s;
    m.m[2][0] = s;
    m.m[2][2] = c;
    m
}

#[must_use]
pub fn d3dx_matrix_rotation_z(angle: f32) -> D3DXMATRIX {
    let (s, c) = angle.sin_cos();
    let mut m = D3DXMATRIX::identity();
    m.m[0][0] = c;
    m.m[0][1] = s;
    m.m[1][0] = -s;
    m.m[1][1] = c;
    m
}

#[must_use]
pub fn d3dx_matrix_perspective_fov_lh(fov_y: f32, aspect: f32, zn: f32, zf: f32) -> D3DXMATRIX {
    let y_scale = 1.0 / (fov_y * 0.5).tan();
    let mut m = D3DXMATRIX::identity();
    m.m[0][0] = y_scale / aspect;
    m.m[1][1] = y_scale;
    m.m[2][2] = zf / (zf - zn);
    m.m[2][3] = 1.0;
    m.m[3][2] = -zn * zf / (zf - zn);
    m.m[3][3] = 0.0;
    m
}

#[must_use]
pub fn d3dx_matrix_look_at_lh(eye: &D3DXVECTOR3, at: &D3DXVECTOR3, up: &D3DXVECTOR3) -> D3DXMATRIX {
    let zaxis = d3dx_vec3_normalize(&(*at - *eye));
    let xaxis = d3dx_vec3_normalize(&d3dx_vec3_cross(up, &zaxis));
    let yaxis = d3dx_vec3_cross(&zaxis, &xaxis);

    let mut m = D3DXMATRIX::identity();
    m.m[0][0] = xaxis.x;
    m.m[0][1] = yaxis.x;
    m.m[0][2] = zaxis.x;
    m.m[1][0] = xaxis.y;
    m.m[1][1] = yaxis.y;
    m.m[1][2] = zaxis.y;
    m.m[2][0] = xaxis.z;
    m.m[2][1] = yaxis.z;
    m.m[2][2] = zaxis.z;
    m.m[3][0] = -d3dx_vec3_dot(&xaxis, eye);
    m.m[3][1] = -d3dx_vec3_dot(&yaxis, eye);
    m.m[3][2] = -d3dx_vec3_dot(&zaxis, eye);
    m
}

#[must_use]
pub fn d3dx_vec3_project(
    v: &D3DXVECTOR3,
    viewport: &D3DVIEWPORT8,
    projection: &D3DXMATRIX,
    view: &D3DXMATRIX,
    world: &D3DXMATRIX,
) -> D3DXVECTOR3 {
    let world_view = d3dx_matrix_multiply(world, view);
    let world_view_proj = d3dx_matrix_multiply(&world_view, projection);
    let mut out = d3dx_vec3_transform_coord(v, &world_view_proj);
    out.x = (out.x + 1.0) * (viewport.width as f32 * 0.5) + viewport.x as f32;
    out.y = (1.0 - out.y) * (viewport.height as f32 * 0.5) + viewport.y as f32;
    out.z = out.z * (viewport.maxZ - viewport.minZ) + viewport.minZ;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vec3_project_centers_ndc_origin_in_viewport() {
        let viewport = D3DVIEWPORT8 {
            x: 32,
            y: 16,
            width: 384,
            height: 448,
            minZ: 0.5,
            maxZ: 1.0,
        };
        let id = D3DXMATRIX::identity();
        let projected =
            d3dx_vec3_project(&D3DXVECTOR3::new(0.0, 0.0, 0.0), &viewport, &id, &id, &id);
        assert_eq!(projected.x, 224.0);
        assert_eq!(projected.y, 240.0);
        assert_eq!(projected.z, 0.5);
    }
}
