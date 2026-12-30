//! A bounded key header, a fresh nonce and one authenticated ciphertext.

use super::{Error, MAX_BYTES, Record, io_error};
use crate::transfer::protected_key::{
    MEDIA_KEY_BYTES, ProtectedMediaKey, new_protected_media_key, unprotect_media_key,
    validate_protected_media_key,
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce, aead::AeadInPlace};
use std::{
    fs::File,
    io::{Read, Write},
};

const ALGORITHM: &str = "render-snapshot-xchacha20poly1305-v1";
const MAX_HEADER: usize = 16 * 1024;
const NONCE_BYTES: usize = 24;
const TAG_BYTES: usize = 16;
const PREFIX_BYTES: usize = size_of::<u16>() + NONCE_BYTES;

fn cipher(key: &mut [u8; MEDIA_KEY_BYTES]) -> Result<XChaCha20Poly1305, Error> {
    let result = XChaCha20Poly1305::new_from_slice(key);
    key.fill(0);
    result.map_err(|_| Error::Integrity)
}

pub(super) fn write(file: &mut File, bytes: &[u8]) -> Result<String, Error> {
    let (wrapped, mut raw) = new_protected_media_key(ALGORITHM).map_err(|_| Error::Failed)?;
    let cipher = cipher(&mut raw)?;
    let header = serde_json::to_vec(&wrapped).map_err(|_| Error::Failed)?;
    if header.len() > MAX_HEADER {
        return Err(Error::Failed);
    }
    let length = u16::try_from(header.len()).map_err(|_| Error::Failed)?;
    let mut nonce = [0; NONCE_BYTES];
    getrandom::fill(&mut nonce).map_err(|_| Error::Failed)?;
    let mut ciphertext = Vec::with_capacity(bytes.len() + TAG_BYTES);
    ciphertext.extend_from_slice(bytes);
    cipher
        .encrypt_in_place(XNonce::from_slice(&nonce), &header, &mut ciphertext)
        .map_err(|_| Error::Failed)?;
    file.write_all(&length.to_le_bytes())
        .and_then(|()| file.write_all(&header))
        .and_then(|()| file.write_all(&nonce))
        .and_then(|()| file.write_all(&ciphertext))
        .map_err(|error| io_error(&error))?;
    Ok(URL_SAFE_NO_PAD.encode(nonce))
}

pub(super) fn read(mut file: File, size: u64) -> Result<Record, Error> {
    let size = usize::try_from(size).map_err(|_| Error::Quota)?;
    if size > PREFIX_BYTES + MAX_HEADER + MAX_BYTES + TAG_BYTES {
        return Err(Error::Quota);
    }
    let mut length = [0; 2];
    file.read_exact(&mut length)
        .map_err(|error| io_error(&error))?;
    let length = usize::from(u16::from_le_bytes(length));
    let body = size
        .checked_sub(PREFIX_BYTES + length)
        .ok_or(Error::Integrity)?;
    if !(1..=MAX_HEADER).contains(&length) || !(TAG_BYTES..=MAX_BYTES + TAG_BYTES).contains(&body) {
        return Err(Error::Integrity);
    }
    let mut header = vec![0; length];
    let mut nonce = [0; NONCE_BYTES];
    file.read_exact(&mut header)
        .and_then(|()| file.read_exact(&mut nonce))
        .map_err(|error| io_error(&error))?;
    let wrapped: ProtectedMediaKey =
        serde_json::from_slice(&header).map_err(|_| Error::Integrity)?;
    validate_protected_media_key(&wrapped, ALGORITHM).map_err(|_| Error::Integrity)?;
    let (mut raw, _) = unprotect_media_key(&wrapped, ALGORITHM).map_err(|_| Error::Integrity)?;
    let cipher = cipher(&mut raw)?;
    let mut bytes = vec![0; body];
    file.read_exact(&mut bytes)
        .map_err(|error| io_error(&error))?;
    if file.read(&mut [0]).map_err(|error| io_error(&error))? != 0 {
        return Err(Error::Integrity);
    }
    cipher
        .decrypt_in_place(XNonce::from_slice(&nonce), &header, &mut bytes)
        .map_err(|_| Error::Integrity)?;
    Ok(Record {
        version: URL_SAFE_NO_PAD.encode(nonce),
        bytes,
    })
}
