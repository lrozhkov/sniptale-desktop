//! Protected-at-rest recording media helpers.

use std::path::Path;

use crate::transfer::{
    protected_file::{
        PROTECTED_MEDIA_ALGORITHM, ProtectedMediaInfo, protect_file_in_place, protect_new_file,
    },
    protected_key::{ProtectedMediaKey, new_protected_media_key, unprotect_media_key},
};

use super::RecordingTransferStoreError;

pub(super) fn protect_recording_media(
    path: &Path,
) -> Result<(u64, String, ProtectedMediaKey), RecordingTransferStoreError> {
    let (protection, key) = new_protected_media_key(PROTECTED_MEDIA_ALGORITHM)
        .map_err(|_| RecordingTransferStoreError::Protection)?;
    let (_, nonce_prefix) = unprotect_media_key(&protection, PROTECTED_MEDIA_ALGORITHM)
        .map_err(|_| RecordingTransferStoreError::Protection)?;
    let info = protect_file_in_place(path, &key, nonce_prefix)
        .map_err(|_| RecordingTransferStoreError::Protection)?;
    Ok((info.plaintext_bytes, info.plaintext_sha256, protection))
}

pub(super) fn protect_member(
    input: &mut std::fs::File,
    output: &Path,
) -> Result<(ProtectedMediaInfo, ProtectedMediaKey), RecordingTransferStoreError> {
    let (wrapped, mut key) = new_protected_media_key(PROTECTED_MEDIA_ALGORITHM)
        .map_err(|_| RecordingTransferStoreError::Protection)?;
    let result = unprotect_media_key(&wrapped, PROTECTED_MEDIA_ALGORITHM);
    key.fill(0);
    let (mut verified, prefix) = result.map_err(|_| RecordingTransferStoreError::Protection)?;
    let info = protect_new_file(
        input,
        output,
        &verified,
        prefix,
        crate::protocol::RECORDING_MAX_TOTAL_BYTES,
    );
    verified.fill(0);
    info.map(|info| (info, wrapped))
        .map_err(|_| RecordingTransferStoreError::Protection)
}
