//! Binary `.ahsr` container serialization and integrity verification.

use crate::{AstError, AstModule};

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

    /// Validates the `.ahsr` magic header and 32-byte BLAKE3 checksum, then deserializes an [`AstModule`].
    pub fn decode_ahsr(bytes: &[u8]) -> Result<Self, AstError> {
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

        bincode::deserialize(payload).map_err(|e| AstError::Serialization(e.to_string()))
    }
}
