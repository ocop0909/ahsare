//! Binary `.ahsr` container serialization and integrity verification.

use bincode::Options;

use crate::limits::LimitScope;
use crate::{AstError, AstModule, DecodeLimits};

/// Six-byte magic header identifying Ahsare `.ahsr` v1 binary modules.
pub const AHSR_MAGIC: &[u8; 6] = b"AHSR\x00\x01";

const CHECKSUM_LEN: usize = 32;
const HEADER_LEN: usize = AHSR_MAGIC.len() + CHECKSUM_LEN;

impl AstModule {
    /// Serializes the module into the `.ahsr` binary format:
    /// `AHSR_MAGIC` (6 bytes) + BLAKE3 payload digest (32 bytes) + bincode payload.
    pub fn encode_ahsr(&self) -> Result<Vec<u8>, AstError> {
        let payload =
            bincode::serialize(self).map_err(|e| AstError::Serialization(e.to_string()))?;
        let checksum = blake3::hash(&payload);

        let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
        out.extend_from_slice(AHSR_MAGIC);
        out.extend_from_slice(checksum.as_bytes());
        out.extend_from_slice(&payload);
        Ok(out)
    }

    /// Validates the `.ahsr` magic header and 32-byte BLAKE3 checksum, then deserializes an [`AstModule`]
    /// under the default [`DecodeLimits`].
    pub fn decode_ahsr(bytes: &[u8]) -> Result<Self, AstError> {
        Self::decode_with_limits(bytes, &DecodeLimits::DEFAULT)
    }

    /// Like [`Self::decode_ahsr`] with an explicit input-size, node-count and string-size budget.
    pub fn decode_with_limits(bytes: &[u8], limits: &DecodeLimits) -> Result<Self, AstError> {
        if bytes.len() > limits.max_input_bytes {
            return Err(AstError::LimitExceeded {
                limit: "max_input_bytes",
                max: limits.max_input_bytes,
            });
        }
        if bytes.len() < AHSR_MAGIC.len() {
            if bytes == &AHSR_MAGIC[..bytes.len()] {
                return Err(AstError::TruncatedFile);
            }
            return Err(AstError::InvalidMagic);
        }

        if &bytes[..AHSR_MAGIC.len()] != AHSR_MAGIC {
            return Err(AstError::InvalidMagic);
        }

        if bytes.len() < HEADER_LEN {
            return Err(AstError::TruncatedFile);
        }

        let expected_bytes: [u8; CHECKSUM_LEN] = bytes[AHSR_MAGIC.len()..HEADER_LEN]
            .try_into()
            .map_err(|_| AstError::TruncatedFile)?;
        let expected_hash = blake3::Hash::from(expected_bytes);

        let payload = &bytes[HEADER_LEN..];
        let actual_hash = blake3::hash(payload);
        if actual_hash != expected_hash {
            return Err(AstError::ChecksumMismatch);
        }

        let scope = LimitScope::enter(limits);
        let result = bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .allow_trailing_bytes()
            .with_limit(limits.max_input_bytes as u64)
            .deserialize::<AstModule>(payload);
        result.map_err(|e| match scope.tripped() {
            Some("max_nodes") => AstError::LimitExceeded {
                limit: "max_nodes",
                max: limits.max_nodes,
            },
            Some(_) => AstError::LimitExceeded {
                limit: "max_string_bytes",
                max: limits.max_string_bytes,
            },
            None => AstError::Serialization(e.to_string()),
        })
    }
}
