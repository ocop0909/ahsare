//! Capability bitmask types for effect and privilege tracking.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::{BitAnd, BitAndAssign, BitOr, BitOrAssign, Not};

/// Bitmask representing runtime capabilities required or permitted for a function.
#[derive(
    Copy, Clone, Eq, PartialEq, Ord, PartialOrd, Hash, Debug, Default, Serialize, Deserialize,
)]
pub struct CapabilityMask(pub u64);

impl CapabilityMask {
    /// No side-effect capabilities required (pure computation).
    pub const PURE: Self = Self(0);
    /// Network access capability.
    pub const NET: Self = Self(1 << 0);
    /// Filesystem access capability.
    pub const FS: Self = Self(1 << 1);
    /// Wall/monotonic clock access capability.
    pub const CLOCK: Self = Self(1 << 2);
    /// Database access capability.
    pub const DB: Self = Self(1 << 3);
    /// Hardware enclave / TEE capability.
    pub const ENCLAVE: Self = Self(1 << 4);
    /// Hardware accelerator / GPU capability.
    pub const ACCEL: Self = Self(1 << 5);
    /// Quantum backend execution capability.
    pub const QUANTUM: Self = Self(1 << 6);
    /// Mesh state synchronization capability.
    pub const MESH: Self = Self(1 << 7);
    /// Calling a tool of the host (`tool("server.name", {..})`).
    pub const TOOLS: Self = Self(1 << 8);

    const ALL_NAMED: [(Self, &'static str); 9] = [
        (Self::NET, "NET"),
        (Self::FS, "FS"),
        (Self::CLOCK, "CLOCK"),
        (Self::DB, "DB"),
        (Self::ENCLAVE, "ENCLAVE"),
        (Self::ACCEL, "ACCEL"),
        (Self::QUANTUM, "QUANTUM"),
        (Self::MESH, "MESH"),
        (Self::TOOLS, "TOOLS"),
    ];

    /// Returns `true` if `self` contains all capability bits set in `other`.
    pub const fn contains(self, other: CapabilityMask) -> bool {
        (self.0 & other.0) == other.0
    }

    /// Returns the bitwise union of `self` and `other`.
    pub const fn union(self, other: CapabilityMask) -> CapabilityMask {
        Self(self.0 | other.0)
    }

    /// Returns the capabilities required by `self` that are missing from `allowed`.
    pub const fn missing_from(self, allowed: CapabilityMask) -> CapabilityMask {
        Self(self.0 & !allowed.0)
    }

    /// Returns `true` if no capability bits are set (`CapabilityMask::PURE`).
    pub const fn is_pure(self) -> bool {
        self.0 == 0
    }

    /// Returns the names of all defined capabilities set in `self`, in bit order.
    pub fn names(&self) -> Vec<&'static str> {
        let mut result = Vec::new();
        for (flag, name) in Self::ALL_NAMED {
            if self.contains(flag) {
                result.push(name);
            }
        }
        result
    }
}

impl BitOr for CapabilityMask {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOrAssign for CapabilityMask {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

impl BitAnd for CapabilityMask {
    type Output = Self;

    fn bitand(self, rhs: Self) -> Self::Output {
        Self(self.0 & rhs.0)
    }
}

impl BitAndAssign for CapabilityMask {
    fn bitand_assign(&mut self, rhs: Self) {
        self.0 &= rhs.0;
    }
}

impl Not for CapabilityMask {
    type Output = Self;

    fn not(self) -> Self::Output {
        Self(!self.0)
    }
}

impl fmt::Display for CapabilityMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_pure() {
            return f.write_str("PURE");
        }
        let names = self.names();
        if names.is_empty() {
            return write!(f, "0x{:x}", self.0);
        }
        f.write_str(&names.join(" | "))
    }
}
