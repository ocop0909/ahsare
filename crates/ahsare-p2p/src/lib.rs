//! End-to-end authenticated encrypted P2P Delta-CRDT synchronization over TCP.
//!
//! Uses pure-Rust BLAKE3 keyed XOF stream encryption paired with a keyed BLAKE3 MAC
//! (Encrypt-then-MAC) to replicate [`ahsare_runtime::DeltaCrdtMap<i64>`] across localhost TCP peers.

mod crypto;
mod error;
mod peer;

pub use crypto::{decrypt_frame, encrypt_frame, NONCE_LEN, ROOM_KEY_LEN, TAG_LEN};
pub use error::P2pError;
pub use peer::EncryptedP2pPeer;

#[cfg(test)]
mod tests;
