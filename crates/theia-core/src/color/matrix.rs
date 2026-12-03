/// A 3x3 matrix stored row-major for readable CPU-side calculations.
/// `to_wgsl_columns` converts it to the column-major, 16-byte-column layout of
/// a WGSL `mat3x3<f32>` in a uniform buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Matrix3 {
    values: [[f64; 3]; 3],
}

impl Matrix3 {
    pub const fn new(values: [[f64; 3]; 3]) -> Self {
        Self { values }
    }

    pub const fn rows(&self) -> &[[f64; 3]; 3] {
        &self.values
    }

    pub fn multiply(self, right: Self) -> Self {
        let mut result = [[0.0; 3]; 3];
        for (row_index, row) in result.iter_mut().enumerate() {
            for (column_index, value) in row.iter_mut().enumerate() {
                for shared_index in 0..3 {
                    *value += self.values[row_index][shared_index]
                        * right.values[shared_index][column_index];
                }
            }
        }
        Self::new(result)
    }

    pub fn multiply_vector(self, vector: [f64; 3]) -> [f64; 3] {
        self.values
            .map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
    }

    /// Multiply in f32, as the shader does.
    pub fn multiply_vector_f32(self, vector: [f32; 3]) -> [f32; 3] {
        self.to_f32_rows()
            .map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
    }

    pub fn inverse(self) -> Option<Self> {
        let [[a, b, c], [d, e, f], [g, h, i]] = self.values;
        let determinant = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);

        if determinant.abs() < f64::EPSILON {
            return None;
        }

        let inverse_determinant = 1.0 / determinant;
        Some(Self::new([
            [
                (e * i - f * h) * inverse_determinant,
                (c * h - b * i) * inverse_determinant,
                (b * f - c * e) * inverse_determinant,
            ],
            [
                (f * g - d * i) * inverse_determinant,
                (a * i - c * g) * inverse_determinant,
                (c * d - a * f) * inverse_determinant,
            ],
            [
                (d * h - e * g) * inverse_determinant,
                (b * g - a * h) * inverse_determinant,
                (a * e - b * d) * inverse_determinant,
            ],
        ]))
    }

    pub fn to_f32_rows(self) -> [[f32; 3]; 3] {
        self.values.map(|row| row.map(|value| value as f32))
    }

    /// WGSL matrices are column-major, and each `vec3` column occupies a full
    /// 16-byte slot in a uniform buffer, so the fourth value is padding.
    pub fn to_wgsl_columns(self) -> [[f32; 4]; 3] {
        let rows = self.to_f32_rows();
        std::array::from_fn(|column| [rows[0][column], rows[1][column], rows[2][column], 0.0])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wgsl_matrix_has_padded_columns() {
        let matrix = Matrix3::new([[1.0, 2.0, 3.0], [4.0, 5.0, 6.0], [7.0, 8.0, 9.0]]);
        assert_eq!(
            matrix.to_wgsl_columns(),
            [
                [1.0, 4.0, 7.0, 0.0],
                [2.0, 5.0, 8.0, 0.0],
                [3.0, 6.0, 9.0, 0.0]
            ]
        );
    }

    #[test]
    fn inverse_undoes_multiplication() {
        let matrix = Matrix3::new([[2.0, 0.5, 0.0], [0.1, 1.5, 0.3], [0.0, 0.2, 1.0]]);
        let identity = matrix.multiply(matrix.inverse().expect("invertible"));
        for (row_index, row) in identity.rows().iter().enumerate() {
            for (column_index, value) in row.iter().enumerate() {
                let expected = if row_index == column_index { 1.0 } else { 0.0 };
                assert!((value - expected).abs() < 1.0e-12);
            }
        }
    }
}
