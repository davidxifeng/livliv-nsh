//! Small 3D sums for a VRM's scene: points, quaternions and 4×4 matrices in `f64`,
//! composed in column-major order matching glTF / three.js conventions.

/// A point or a direction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3(pub [f64; 3]);

impl V3 {
    pub const ZERO: V3 = V3([0.0; 3]);
    pub const Y: V3 = V3([0.0, 1.0, 0.0]);
    pub const Z: V3 = V3([0.0, 0.0, 1.0]);

    pub fn new(x: f64, y: f64, z: f64) -> Self {
        Self([x, y, z])
    }

    pub fn x(self) -> f64 {
        self.0[0]
    }
    pub fn y(self) -> f64 {
        self.0[1]
    }
    pub fn z(self) -> f64 {
        self.0[2]
    }

    pub fn scale(self, k: f64) -> Self {
        Self([self.0[0] * k, self.0[1] * k, self.0[2] * k])
    }

    /// Component-wise product.
    pub fn mul_components(self, o: Self) -> Self {
        Self([self.0[0] * o.0[0], self.0[1] * o.0[1], self.0[2] * o.0[2]])
    }

    /// Linear interpolation from `self` to `o` by `t`.
    pub fn lerp(self, o: Self, t: f64) -> Self {
        Self([
            self.0[0] + (o.0[0] - self.0[0]) * t,
            self.0[1] + (o.0[1] - self.0[1]) * t,
            self.0[2] + (o.0[2] - self.0[2]) * t,
        ])
    }

    pub fn dot(self, o: Self) -> f64 {
        self.0[0] * o.0[0] + self.0[1] * o.0[1] + self.0[2] * o.0[2]
    }

    pub fn length(self) -> f64 {
        (self.0[0] * self.0[0] + self.0[1] * self.0[1] + self.0[2] * self.0[2]).sqrt()
    }

    /// Unit length, or zero where it was zero.
    pub fn normalized(self) -> Self {
        let l = self.length();
        if l == 0.0 {
            self
        } else {
            self.scale(1.0 / l)
        }
    }

    /// Euclidean distance to `o`.
    pub fn distance(self, o: Self) -> f64 {
        (self - o).length()
    }

    /// Rotates this vector by unit quaternion `q`.
    pub fn rotated(self, q: Quat) -> Self {
        let [x, y, z] = self.0;
        let [qx, qy, qz, qw] = q.0;
        // v + q.w * t + cross(q.xyz, t), with t = 2 * cross(q.xyz, v)
        let (tx, ty, tz) = (2.0 * (qy * z - qz * y), 2.0 * (qz * x - qx * z), 2.0 * (qx * y - qy * x));
        Self([x + qw * tx + qy * tz - qz * ty, y + qw * ty + qz * tx - qx * tz, z + qw * tz + qx * ty - qy * tx])
    }

    /// The point through `m`, with perspective divide.
    pub fn through(self, m: &Mat4) -> Self {
        let [x, y, z] = self.0;
        let e = &m.0;
        let w = e[3] * x + e[7] * y + e[11] * z + e[15];
        let k = if w == 0.0 { 1.0 } else { 1.0 / w };
        Self([
            (e[0] * x + e[4] * y + e[8] * z + e[12]) * k,
            (e[1] * x + e[5] * y + e[9] * z + e[13]) * k,
            (e[2] * x + e[6] * y + e[10] * z + e[14]) * k,
        ])
    }

    /// A direction through `m`: the point at `w = 0`, not divided.
    pub fn direction_through(self, m: &Mat4) -> Self {
        let [x, y, z] = self.0;
        let e = &m.0;
        Self([e[0] * x + e[4] * y + e[8] * z, e[1] * x + e[5] * y + e[9] * z, e[2] * x + e[6] * y + e[10] * z])
    }

    /// Transforms a normal vector by a row-major 3×3 normal matrix.
    pub fn through_normal(self, nm: &[[f64; 3]; 3]) -> Self {
        let [x, y, z] = self.0;
        Self([
            nm[0][0] * x + nm[0][1] * y + nm[0][2] * z,
            nm[1][0] * x + nm[1][1] * y + nm[1][2] * z,
            nm[2][0] * x + nm[2][1] * y + nm[2][2] * z,
        ])
    }
}

impl std::ops::Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        Self([self.0[0] + o.0[0], self.0[1] + o.0[1], self.0[2] + o.0[2]])
    }
}

impl std::ops::Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        Self([self.0[0] - o.0[0], self.0[1] - o.0[1], self.0[2] - o.0[2]])
    }
}

/// A rotation `[x, y, z, w]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat(pub [f64; 4]);

impl Quat {
    pub const IDENTITY: Quat = Quat([0.0, 0.0, 0.0, 1.0]);

    /// Intrinsic XYZ Euler angles to quaternion.
    pub fn from_euler(x: f64, y: f64, z: f64) -> Self {
        let (c1, c2, c3) = ((x / 2.0).cos(), (y / 2.0).cos(), (z / 2.0).cos());
        let (s1, s2, s3) = ((x / 2.0).sin(), (y / 2.0).sin(), (z / 2.0).sin());
        Self([
            s1 * c2 * c3 + c1 * s2 * s3,
            c1 * s2 * c3 - s1 * c2 * s3,
            c1 * c2 * s3 + s1 * s2 * c3,
            c1 * c2 * c3 - s1 * s2 * s3,
        ])
    }

    /// Shortest rotation taking unit vector `from` to unit vector `to`.
    pub fn from_to(from: V3, to: V3) -> Self {
        let mut r = from.dot(to) + 1.0;
        let q = if r < f64::EPSILON {
            r = 0.0;
            if from.x().abs() > from.z().abs() {
                [-from.y(), from.x(), 0.0, r]
            } else {
                [0.0, -from.z(), from.y(), r]
            }
        } else {
            [
                from.y() * to.z() - from.z() * to.y(),
                from.z() * to.x() - from.x() * to.z(),
                from.x() * to.y() - from.y() * to.x(),
                r,
            ]
        };
        Self(q).normalized()
    }

    /// The upper 3×3 of `m` (with unit columns) as a rotation.
    pub fn from_matrix(m: &Mat4) -> Self {
        let e = &m.0;
        let (m11, m12, m13) = (e[0], e[4], e[8]);
        let (m21, m22, m23) = (e[1], e[5], e[9]);
        let (m31, m32, m33) = (e[2], e[6], e[10]);
        let trace = m11 + m22 + m33;
        let q = if trace > 0.0 {
            let s = 0.5 / (trace + 1.0).sqrt();
            [(m32 - m23) * s, (m13 - m31) * s, (m21 - m12) * s, 0.25 / s]
        } else if m11 > m12 && m11 > m33 {
            let s = 2.0 * (1.0 + m11 - m22 - m33).sqrt();
            [0.25 * s, (m12 + m21) / s, (m13 + m31) / s, (m32 - m23) / s]
        } else if m22 > m33 {
            let s = 2.0 * (1.0 + m22 - m11 - m33).sqrt();
            [(m12 + m21) / s, 0.25 * s, (m23 + m32) / s, (m13 - m31) / s]
        } else {
            let s = 2.0 * (1.0 + m33 - m11 - m22).sqrt();
            [(m13 + m31) / s, (m23 + m32) / s, 0.25 * s, (m21 - m12) / s]
        };
        Self(q)
    }

    pub fn normalized(self) -> Self {
        let l = (self.0[0] * self.0[0] + self.0[1] * self.0[1] + self.0[2] * self.0[2] + self.0[3] * self.0[3]).sqrt();
        if l == 0.0 {
            Self([0.0, 0.0, 0.0, 1.0])
        } else {
            Self(self.0.map(|v| v / l))
        }
    }

    /// Quaternion product: `self * o`.
    pub fn mul(self, o: Quat) -> Quat {
        let [ax, ay, az, aw] = self.0;
        let [bx, by, bz, bw] = o.0;
        Quat([
            ax * bw + aw * bx + ay * bz - az * by,
            ay * bw + aw * by + az * bx - ax * bz,
            az * bw + aw * bz + ax * by - ay * bx,
            aw * bw - ax * bx - ay * by - az * bz,
        ])
    }

    /// Multiplicative inverse (equals conjugate for unit quaternions).
    pub fn inverse(self) -> Quat {
        let l2 = self.0[0] * self.0[0] + self.0[1] * self.0[1] + self.0[2] * self.0[2] + self.0[3] * self.0[3];
        if l2 == 0.0 {
            return Self::IDENTITY;
        }
        Self([-self.0[0] / l2, -self.0[1] / l2, -self.0[2] / l2, self.0[3] / l2])
    }

    /// Spherical linear interpolation to `o` by `t`.
    pub fn slerp(self, o: Quat, t: f64) -> Quat {
        if t == 0.0 {
            return self;
        }
        if t == 1.0 {
            return o;
        }
        let [x, y, z, w] = self.0;
        let [mut bx, mut by, mut bz, mut bw] = o.0;
        let mut cos = w * bw + x * bx + y * by + z * bz;
        if cos < 0.0 {
            bx = -bx;
            by = -by;
            bz = -bz;
            bw = -bw;
            cos = -cos;
        }
        if cos >= 1.0 {
            return self;
        }
        let sin2 = 1.0 - cos * cos;
        if sin2 <= f64::EPSILON {
            let s = 1.0 - t;
            return Self([s * x + t * bx, s * y + t * by, s * z + t * bz, s * w + t * bw]).normalized();
        }
        let sin = sin2.sqrt();
        let half = sin.atan2(cos);
        let (ra, rb) = (((1.0 - t) * half).sin() / sin, (t * half).sin() / sin);
        Self([x * ra + bx * rb, y * ra + by * rb, z * ra + bz * rb, w * ra + bw * rb])
    }
}

/// A 4×4 column-major matrix: `0[column * 4 + row]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4(pub [f64; 16]);

impl Default for Mat4 {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Mat4 {
    pub const IDENTITY: Mat4 =
        Mat4([1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);

    fn at(&self, r: usize, c: usize) -> f64 {
        self.0[c * 4 + r]
    }

    /// Composes translation `p`, rotation `q`, and scale `s`.
    pub fn compose(p: V3, q: Quat, s: V3) -> Mat4 {
        let [x, y, z, w] = q.0;
        let (x2, y2, z2) = (x + x, y + y, z + z);
        let (xx, xy, xz) = (x * x2, x * y2, x * z2);
        let (yy, yz, zz) = (y * y2, y * z2, z * z2);
        let (wx, wy, wz) = (w * x2, w * y2, w * z2);
        let [sx, sy, sz] = s.0;
        Mat4([
            (1.0 - (yy + zz)) * sx,
            (xy + wz) * sx,
            (xz - wy) * sx,
            0.0,
            (xy - wz) * sy,
            (1.0 - (xx + zz)) * sy,
            (yz + wx) * sy,
            0.0,
            (xz + wy) * sz,
            (yz - wx) * sz,
            (1.0 - (xx + yy)) * sz,
            0.0,
            p.0[0],
            p.0[1],
            p.0[2],
            1.0,
        ])
    }

    /// Matrix product `self * o`.
    pub fn mul(self, o: Mat4) -> Mat4 {
        let mut t = [0.0; 16];
        for c in 0..4 {
            for r in 0..4 {
                t[4 * c + r] = self.at(r, 0) * o.at(0, c) + self.at(r, 1) * o.at(1, c) + self.at(r, 2) * o.at(2, c) + self.at(r, 3) * o.at(3, c);
            }
        }
        Mat4(t)
    }

    /// Translation matrix by `p`.
    pub fn translation(p: V3) -> Mat4 {
        let mut m = Self::IDENTITY;
        m.0[12..15].copy_from_slice(&p.0);
        m
    }

    /// Translation column of the matrix.
    pub fn position(&self) -> V3 {
        V3::new(self.0[12], self.0[13], self.0[14])
    }

    /// Perspective projection frustum from `near` to `far`.
    pub fn perspective(left: f64, right: f64, top: f64, bottom: f64, near: f64, far: f64) -> Mat4 {
        let x = 2.0 * near / (right - left);
        let y = 2.0 * near / (top - bottom);
        let a = (right + left) / (right - left);
        let b = (top + bottom) / (top - bottom);
        let c = -far / (far - near);
        let d = -far * near / (far - near);
        Mat4([x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, a, b, c, -1.0, 0.0, 0.0, d, 0.0])
    }

    /// General 4×4 inverse; all zeros when singular.
    pub fn inverse(self) -> Mat4 {
        let m = |r: usize, c: usize| self.at(r, c);
        let (b00, b01, b02, b03, b04, b05) = (
            m(0, 0) * m(1, 1) - m(0, 1) * m(1, 0),
            m(0, 0) * m(1, 2) - m(0, 2) * m(1, 0),
            m(0, 0) * m(1, 3) - m(0, 3) * m(1, 0),
            m(0, 1) * m(1, 2) - m(0, 2) * m(1, 1),
            m(0, 1) * m(1, 3) - m(0, 3) * m(1, 1),
            m(0, 2) * m(1, 3) - m(0, 3) * m(1, 2),
        );
        let (b06, b07, b08, b09, b10, b11) = (
            m(2, 0) * m(3, 1) - m(2, 1) * m(3, 0),
            m(2, 0) * m(3, 2) - m(2, 2) * m(3, 0),
            m(2, 0) * m(3, 3) - m(2, 3) * m(3, 0),
            m(2, 1) * m(3, 2) - m(2, 2) * m(3, 1),
            m(2, 1) * m(3, 3) - m(2, 3) * m(3, 1),
            m(2, 2) * m(3, 3) - m(2, 3) * m(3, 2),
        );
        let det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
        if det == 0.0 {
            return Mat4([0.0; 16]);
        }
        let k = 1.0 / det;
        Mat4([
            (m(1, 1) * b11 - m(1, 2) * b10 + m(1, 3) * b09) * k,
            (m(1, 2) * b08 - m(1, 0) * b11 - m(1, 3) * b07) * k,
            (m(1, 0) * b10 - m(1, 1) * b08 + m(1, 3) * b06) * k,
            (m(1, 1) * b07 - m(1, 0) * b09 - m(1, 2) * b06) * k,
            (m(0, 2) * b10 - m(0, 1) * b11 - m(0, 3) * b09) * k,
            (m(0, 0) * b11 - m(0, 2) * b08 + m(0, 3) * b07) * k,
            (m(0, 1) * b08 - m(0, 0) * b10 - m(0, 3) * b06) * k,
            (m(0, 0) * b09 - m(0, 1) * b07 + m(0, 2) * b06) * k,
            (m(3, 1) * b05 - m(3, 2) * b04 + m(3, 3) * b03) * k,
            (m(3, 2) * b02 - m(3, 0) * b05 - m(3, 3) * b01) * k,
            (m(3, 0) * b04 - m(3, 1) * b02 + m(3, 3) * b00) * k,
            (m(3, 1) * b01 - m(3, 0) * b03 - m(3, 2) * b00) * k,
            (m(2, 2) * b04 - m(2, 1) * b05 - m(2, 3) * b03) * k,
            (m(2, 0) * b05 - m(2, 2) * b02 + m(2, 3) * b01) * k,
            (m(2, 1) * b02 - m(2, 0) * b04 - m(2, 3) * b00) * k,
            (m(2, 0) * b03 - m(2, 1) * b01 + m(2, 2) * b00) * k,
        ])
    }

    /// Fast inverse for affine matrices (bottom row `[0, 0, 0, 1]`); all zeros when singular.
    pub fn inverse_affine(self) -> Mat4 {
        let e = &self.0;
        let (m00, m10, m20) = (e[0], e[1], e[2]);
        let (m01, m11, m21) = (e[4], e[5], e[6]);
        let (m02, m12, m22) = (e[8], e[9], e[10]);
        let (tx, ty, tz) = (e[12], e[13], e[14]);

        let c00 = m11 * m22 - m12 * m21;
        let c01 = m12 * m20 - m10 * m22;
        let c02 = m10 * m21 - m11 * m20;
        let det = m00 * c00 + m01 * c01 + m02 * c02;
        if det == 0.0 {
            return Mat4([0.0; 16]);
        }
        let k = 1.0 / det;
        let r00 = c00 * k;
        let r10 = c01 * k;
        let r20 = c02 * k;
        let r01 = (m02 * m21 - m01 * m22) * k;
        let r11 = (m00 * m22 - m02 * m20) * k;
        let r21 = (m01 * m20 - m00 * m21) * k;
        let r02 = (m01 * m12 - m02 * m11) * k;
        let r12 = (m02 * m10 - m00 * m12) * k;
        let r22 = (m00 * m11 - m01 * m10) * k;
        Mat4([
            r00,
            r10,
            r20,
            0.0,
            r01,
            r11,
            r21,
            0.0,
            r02,
            r12,
            r22,
            0.0,
            -(r00 * tx + r01 * ty + r02 * tz),
            -(r10 * tx + r11 * ty + r12 * tz),
            -(r20 * tx + r21 * ty + r22 * tz),
            1.0,
        ])
    }

    /// The 3×3 that turns normals with this matrix, as rows: its inverse, transposed.
    pub fn normal_matrix(self) -> [[f64; 3]; 3] {
        let inv = self.inverse();
        [[inv.at(0, 0), inv.at(1, 0), inv.at(2, 0)], [inv.at(0, 1), inv.at(1, 1), inv.at(2, 1)], [inv.at(0, 2), inv.at(1, 2), inv.at(2, 2)]]
    }

    /// Decomposes into translation, rotation, and scale.
    pub fn decompose(&self) -> (V3, Quat, V3) {
        let mut sx = V3::new(self.at(0, 0), self.at(1, 0), self.at(2, 0)).length();
        let sy = V3::new(self.at(0, 1), self.at(1, 1), self.at(2, 1)).length();
        let sz = V3::new(self.at(0, 2), self.at(1, 2), self.at(2, 2)).length();
        // a mirrored matrix: one scale counted negative
        if self.determinant() < 0.0 {
            sx = -sx;
        }
        let position = V3::new(self.at(0, 3), self.at(1, 3), self.at(2, 3));
        let mut r = *self;
        for (c, k) in [sx, sy, sz].into_iter().enumerate() {
            for i in 0..3 {
                r.0[4 * c + i] *= 1.0 / k;
            }
        }
        (position, Quat::from_matrix(&r), V3::new(sx, sy, sz))
    }

    /// Determinant, expanded along the first column.
    pub fn determinant(&self) -> f64 {
        let minor = |skip: usize| {
            let rows: [usize; 3] = match skip {
                0 => [1, 2, 3],
                1 => [0, 2, 3],
                2 => [0, 1, 3],
                _ => [0, 1, 2],
            };
            let a = |i: usize, j: usize| self.at(rows[i], j + 1);
            a(0, 0) * (a(1, 1) * a(2, 2) - a(1, 2) * a(2, 1))
                - a(0, 1) * (a(1, 0) * a(2, 2) - a(1, 2) * a(2, 0))
                + a(0, 2) * (a(1, 0) * a(2, 1) - a(1, 1) * a(2, 0))
        };
        self.at(0, 0) * minor(0) - self.at(1, 0) * minor(1) + self.at(2, 0) * minor(2) - self.at(3, 0) * minor(3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: f64 = 1e-12;
    const SQRT1_2: f64 = std::f64::consts::FRAC_1_SQRT_2;

    fn cross(a: V3, b: V3) -> V3 {
        V3::new(
            a.y() * b.z() - a.z() * b.y(),
            a.z() * b.x() - a.x() * b.z(),
            a.x() * b.y() - a.y() * b.x(),
        )
    }

    #[test]
    fn a_composed_matrix_decomposes_and_inverts() {
        let x_axis = V3::new(1.0, 0.0, 0.0);
        let m = Mat4::compose(V3::new(1.0, 2.0, 3.0), Quat::from_euler(0.3, -1.2, 0.7), V3::new(2.0, 3.0, 0.5));
        let (p, q, s) = m.decompose();
        assert!((p - V3::new(1.0, 2.0, 3.0)).length() < T, "{p:?}");
        assert!((s - V3::new(2.0, 3.0, 0.5)).length() < T, "{s:?}");
        // the same turn: the x axis goes where the original quaternion sends it
        let turned = x_axis.rotated(q).normalized();
        let want = x_axis.rotated(Quat::from_euler(0.3, -1.2, 0.7)).normalized();
        assert!(turned.distance(want) < T, "{turned:?} vs {want:?}");
        let eye = m.mul(m.inverse());
        let eye_aff = m.mul(m.inverse_affine());
        for i in 0..16 {
            assert!((eye.0[i] - Mat4::IDENTITY.0[i]).abs() < T, "{i}");
            assert!((eye_aff.0[i] - Mat4::IDENTITY.0[i]).abs() < T, "affine {i}");
        }
        // a normal through the normal matrix stays at right angles to the surface
        let n = V3::new(0.3, 0.5, 0.8).normalized();
        let nm = m.normal_matrix();
        let turned = n.through_normal(&nm);
        // two directions of the surface, through the matrix, are both at right angles to it
        let t1 = cross(n, x_axis).normalized();
        let t2 = cross(n, t1).normalized();
        assert!(turned.dot(t1.direction_through(&m)) < T);
        assert!(turned.dot(t2.direction_through(&m)) < T);
        assert!((m.determinant() - 2.0 * 3.0 * 0.5).abs() < T);
    }

    #[test]
    fn a_quaternion_slerps_its_ends() {
        let x_axis = V3::new(1.0, 0.0, 0.0);
        let a = Quat::from_euler(0.0, 0.4, 0.0);
        let b = Quat::from_euler(0.0, 1.4, 0.0);
        assert_eq!(a.slerp(b, 0.0), a);
        assert_eq!(a.slerp(b, 1.0), b);
        let mid = a.slerp(b, 0.5);
        let half = Quat::from_euler(0.0, 0.9, 0.0);
        assert!((mid.0[1] - half.0[1]).abs() < T && (mid.0[3] - half.0[3]).abs() < T, "{mid:?}");
        let q = Quat::from_to(x_axis, V3::Y);
        assert!((q.0[2] - SQRT1_2).abs() < T && (q.0[3] - SQRT1_2).abs() < T, "{q:?}");
        // a quarter turn about y, as the Euler XYZ order composes it, then its inverse
        let r = Quat::from_euler(0.0, std::f64::consts::FRAC_PI_2, 0.0);
        let v = x_axis.rotated(r);
        assert!(v.distance(V3([0.0, 0.0, -1.0])) < T, "{v:?}");
        assert!((x_axis.rotated(r.mul(r.inverse())) - x_axis).length() < T);
    }

    #[test]
    fn a_perspective_matrix_divides_by_depth() {
        // a camera at the origin looking down -z: 2 high and 4/3 wide at 1 ahead, so 20 high at 10 ahead.
        // The origin's depth is the middle of the frame, and a point on the frustum's edge is at its edge.
        let p = Mat4::perspective(-2.0 / 3.0, 2.0 / 3.0, 1.0, -1.0, 1.0, 1000.0);
        let at = |x: f64, y: f64, z: f64| V3::new(x, y, z).through(&p);
        let mid = at(0.0, 0.0, -10.0);
        assert!(mid.x().abs() < T && mid.y().abs() < T, "{mid:?}");
        let edge = at(20.0 / 3.0, 10.0, -10.0);
        assert!((edge.x() - 1.0).abs() < T && (edge.y() - 1.0).abs() < T, "{edge:?}");
        // the near plane is 0 in depth and the far one 1
        assert!(at(0.0, 0.0, -1.0).z().abs() < T && (at(0.0, 0.0, -1000.0).z() - 1.0).abs() < T);
    }
}
