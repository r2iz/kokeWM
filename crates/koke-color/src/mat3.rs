// SPDX-License-Identifier: GPL-3.0-or-later
use crate::error::ColorError;

/// A 3×3 matrix acting on column vectors, stored by rows: `self.0[row][column]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat3(pub [[f64; 3]; 3]);

impl Mat3 {
    /// The identity.
    pub const IDENTITY: Mat3 = Mat3([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);

    /// The product `self · v`.
    pub fn apply(&self, v: [f64; 3]) -> [f64; 3] {
        self.0
            .map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
    }

    /// The inverse. Fails with [`ColorError::SingularMatrix`] if there is none (or it is
    /// not finite).
    pub fn inverse(&self) -> Result<Mat3, ColorError> {
        let m = &self.0;
        // The cofactor of (r, c), with indices taken cyclically.
        let cofactor = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det = (0..3).map(|c| m[0][c] * cofactor(0, c)).sum::<f64>();
        // Hadamard's bound: |det| is at most the product of the row lengths.
        let bound: f64 = m
            .iter()
            .map(|row| row.iter().map(|v| v * v).sum::<f64>().sqrt())
            .product();
        if !det.is_finite() || det.abs() <= 1e-12 * bound {
            return Err(ColorError::SingularMatrix);
        }
        let inverse = Mat3(std::array::from_fn(|r| {
            std::array::from_fn(|c| cofactor(c, r) / det)
        }));
        if inverse.0.iter().flatten().all(|v| v.is_finite()) {
            Ok(inverse)
        } else {
            Err(ColorError::SingularMatrix)
        }
    }
}

/// `a * b` applies `b` first, then `a`.
impl std::ops::Mul for Mat3 {
    type Output = Mat3;

    fn mul(self, rhs: Mat3) -> Mat3 {
        Mat3(std::array::from_fn(|r| {
            std::array::from_fn(|c| (0..3).map(|k| self.0[r][k] * rhs.0[k][c]).sum())
        }))
    }
}
