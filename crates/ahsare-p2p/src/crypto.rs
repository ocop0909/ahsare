//! Pure-Rust BLAKE3 Encrypt-then-MAC authenticated frame encryption.

use crate::P2pError;

/// Length in bytes of the symmetric room key.
pub const ROOM_KEY_LEN: usize = 32;

/// Length in bytes of the per-frame nonce.
pub const NONCE_LEN: usize = 24;

/// Length in bytes of the keyed BLAKE3 authentication tag.
pub const TAG_LEN: usize = 32;

const ENC_KEY_CONTEXT: &str = "ahsare-p2p-enc-v1";
const MAC_KEY_CONTEXT: &str = "ahsare-p2p-mac-v1";

fn derive_frame_keys(room_key: &[u8; 32], nonce: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut key_plus_nonce = [0u8; ROOM_KEY_LEN + NONCE_LEN];
    key_plus_nonce[..ROOM_KEY_LEN].copy_from_slice(room_key);
    key_plus_nonce[ROOM_KEY_LEN..].copy_from_slice(nonce);

    let enc_key = blake3::derive_key(ENC_KEY_CONTEXT, &key_plus_nonce);
    let mac_key = blake3::derive_key(MAC_KEY_CONTEXT, &key_plus_nonce);
    (enc_key, mac_key)
}

fn xor_keystream(enc_key: &[u8; 32], input: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; input.len()];
    blake3::Hasher::new_keyed(enc_key)
        .finalize_xof()
        .fill(&mut out);
    for (dst, src) in out.iter_mut().zip(input.iter()) {
        *dst ^= *src;
    }
    out
}

fn constant_time_eq_32(expected: &[u8; TAG_LEN], actual: &[u8]) -> bool {
    if actual.len() != TAG_LEN {
        return false;
    }
    let mut diff = 0u8;
    for (a, b) in expected.iter().zip(actual.iter()) {
        diff |= a ^ b;
    }
    std::hint::black_box(diff) == 0
}

/// Encrypts and authenticates `plaintext` under `room_key` and `nonce` using
/// BLAKE3 keyed XOF stream encryption followed by a keyed BLAKE3 MAC (Encrypt-then-MAC).
///
/// The returned frame layout is `nonce (24 bytes) || ciphertext || tag (32 bytes)`.
pub fn encrypt_frame(room_key: &[u8; 32], nonce: [u8; 24], plaintext: &[u8]) -> Vec<u8> {
    let (enc_key, mac_key) = derive_frame_keys(room_key, &nonce);
    let ciphertext = xor_keystream(&enc_key, plaintext);

    let mut mac_hasher = blake3::Hasher::new_keyed(&mac_key);
    mac_hasher.update(&nonce);
    mac_hasher.update(&ciphertext);
    let tag = mac_hasher.finalize();

    let mut frame = Vec::with_capacity(NONCE_LEN + ciphertext.len() + TAG_LEN);
    frame.extend_from_slice(&nonce);
    frame.extend_from_slice(&ciphertext);
    frame.extend_from_slice(tag.as_bytes());
    frame
}

/// Verifies the BLAKE3 MAC tag in constant time and decrypts `frame` under `room_key`.
///
/// Returns [`P2pError::AuthenticationFailed`] on any bit flip, truncation, or wrong `room_key`.
pub fn decrypt_frame(room_key: &[u8; 32], frame: &[u8]) -> Result<Vec<u8>, P2pError> {
    if frame.len() < NONCE_LEN + TAG_LEN {
        return Err(P2pError::AuthenticationFailed);
    }

    let (nonce, rest) = frame.split_at(NONCE_LEN);
    let (ciphertext, received_tag) = rest.split_at(rest.len() - TAG_LEN);

    let (enc_key, mac_key) = derive_frame_keys(room_key, nonce);

    let mut mac_hasher = blake3::Hasher::new_keyed(&mac_key);
    mac_hasher.update(nonce);
    mac_hasher.update(ciphertext);
    let expected_tag = mac_hasher.finalize();

    if !constant_time_eq_32(expected_tag.as_bytes(), received_tag) {
        return Err(P2pError::AuthenticationFailed);
    }

    Ok(xor_keystream(&enc_key, ciphertext))
}
