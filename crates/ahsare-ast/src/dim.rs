//! Dimensional analysis vector for physical and domain units.

use serde::{Deserialize, Serialize};

/// Seven-element dimensional exponent vector:
/// `[Length/Meter, Mass/Kilogram, Time/Second, Current/Ampere, Temp/Kelvin, Currency/USD, Info/Byte]`.
#[derive(Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Default, Serialize, Deserialize)]
pub struct DimVec(pub [i8; 7]);

impl DimVec {
    /// Dimensionless scalar quantity (`[0, 0, 0, 0, 0, 0, 0]`).
    pub const SCALAR: Self = Self([0, 0, 0, 0, 0, 0, 0]);
    /// Length dimension in meters (`[1, 0, 0, 0, 0, 0, 0]`).
    pub const METER: Self = Self([1, 0, 0, 0, 0, 0, 0]);
    /// Mass dimension in kilograms (`[0, 1, 0, 0, 0, 0, 0]`).
    pub const KILOGRAM: Self = Self([0, 1, 0, 0, 0, 0, 0]);
    /// Time dimension in seconds (`[0, 0, 1, 0, 0, 0, 0]`).
    pub const SECOND: Self = Self([0, 0, 1, 0, 0, 0, 0]);
    /// Electric current dimension in amperes (`[0, 0, 0, 1, 0, 0, 0]`).
    pub const AMPERE: Self = Self([0, 0, 0, 1, 0, 0, 0]);
    /// Thermodynamic temperature dimension in kelvin (`[0, 0, 0, 0, 1, 0, 0]`).
    pub const KELVIN: Self = Self([0, 0, 0, 0, 1, 0, 0]);
    /// Currency dimension in USD (`[0, 0, 0, 0, 0, 1, 0]`).
    pub const USD: Self = Self([0, 0, 0, 0, 0, 1, 0]);
    /// Information size dimension in bytes (`[0, 0, 0, 0, 0, 0, 1]`).
    pub const BYTE: Self = Self([0, 0, 0, 0, 0, 0, 1]);
    /// Velocity dimension (`METER / SECOND`, `[1, 0, -1, 0, 0, 0, 0]`).
    pub const VELOCITY: Self = Self([1, 0, -1, 0, 0, 0, 0]);
    /// Acceleration dimension (`METER / SECOND^2`, `[1, 0, -2, 0, 0, 0, 0]`).
    pub const ACCELERATION: Self = Self([1, 0, -2, 0, 0, 0, 0]);

    /// Combines two unit vectors for multiplication by adding exponents.
    pub const fn mul_dims(self, other: Self) -> Self {
        Self([
            self.0[0] + other.0[0],
            self.0[1] + other.0[1],
            self.0[2] + other.0[2],
            self.0[3] + other.0[3],
            self.0[4] + other.0[4],
            self.0[5] + other.0[5],
            self.0[6] + other.0[6],
        ])
    }

    /// Combines two unit vectors for division by subtracting exponents.
    pub const fn div_dims(self, other: Self) -> Self {
        Self([
            self.0[0] - other.0[0],
            self.0[1] - other.0[1],
            self.0[2] - other.0[2],
            self.0[3] - other.0[3],
            self.0[4] - other.0[4],
            self.0[5] - other.0[5],
            self.0[6] - other.0[6],
        ])
    }

    /// Returns `true` if all exponents are zero ([`DimVec::SCALAR`]).
    pub const fn is_scalar(self) -> bool {
        matches!(self.0, [0, 0, 0, 0, 0, 0, 0])
    }
}
