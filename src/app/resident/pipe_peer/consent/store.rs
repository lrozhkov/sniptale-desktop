//! Bounded consent state parsing and authenticated atomic persistence.

use super::{AgentPipeConsentRequest, ConnectionTrustStoreError, TRUST_FORMAT_VERSION};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::Path,
};

const MAX_TRUSTED: usize = 32;
const MAX_FILE_BYTES: usize = 128 * 1024;

pub(super) fn load_trust_store(
    path: &Path,
    authentication_key: Option<&[u8]>,
) -> Result<TrustedConnectionStore, ConnectionTrustStoreError> {
    let mut payload = Vec::new();
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(TrustedConnectionStore::default());
        }
        Err(_) => return Err(ConnectionTrustStoreError::Io),
    };
    file.take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut payload)
        .map_err(|_| ConnectionTrustStoreError::Io)?;
    if payload.len() > MAX_FILE_BYTES {
        return Err(ConnectionTrustStoreError::Json);
    }
    if let Some(key) = authentication_key {
        payload = crate::ipc::open_persisted_trust(&payload, key)
            .map_err(|_| ConnectionTrustStoreError::Json)?;
    }
    let store: TrustedConnectionStore =
        serde_json::from_slice(&payload).map_err(|_| ConnectionTrustStoreError::Json)?;
    if store.format_version == TRUST_FORMAT_VERSION && store.trusted.len() <= MAX_TRUSTED {
        Ok(store)
    } else {
        Err(ConnectionTrustStoreError::UnsupportedFormat)
    }
}

/// Prepare the exact bounded file before a prompt can offer to remember a new pair.
pub(super) struct PendingGrant<'a> {
    expected: &'a TrustedConnectionStore,
    authentication_key: Option<&'a [u8]>,
    payload: Vec<u8>,
}

impl PendingGrant<'_> {
    pub(super) fn commit(self, path: &Path) -> Result<(), ConnectionTrustStoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|_| ConnectionTrustStoreError::Io)?;
        }
        // Only one resident writer can own the pending file. Compare after acquiring it,
        // never across the time spent waiting for the user to answer.
        let pending = path.with_extension("pending");
        let mut file = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&pending)
            .map_err(|error| {
                if error.kind() == std::io::ErrorKind::AlreadyExists {
                    ConnectionTrustStoreError::Unavailable
                } else {
                    ConnectionTrustStoreError::Io
                }
            })?;
        let result = (|| {
            file.write_all(&self.payload)
                .and_then(|()| file.sync_all())
                .map_err(|_| ConnectionTrustStoreError::Io)?;
            if load_trust_store(path, self.authentication_key)? != *self.expected {
                return Err(ConnectionTrustStoreError::Unavailable);
            }
            std::fs::rename(&pending, path).map_err(|_| ConnectionTrustStoreError::Io)
        })();
        if result.is_err() {
            drop(file);
            let _ = std::fs::remove_file(&pending);
        }
        result
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TrustedConnectionStore {
    format_version: u8,
    trusted: Vec<TrustedConnectionKey>,
}

impl TrustedConnectionStore {
    pub(super) fn contains(&self, key: &TrustedConnectionKey) -> bool {
        self.trusted.iter().any(|trusted| trusted == key)
    }

    pub(super) fn prepare<'a>(
        &'a self,
        key: TrustedConnectionKey,
        authentication_key: Option<&'a [u8]>,
    ) -> Result<PendingGrant<'a>, ConnectionTrustStoreError> {
        if self.trusted.len() >= MAX_TRUSTED {
            return Err(ConnectionTrustStoreError::Unavailable);
        }
        let mut next = self.clone();
        next.format_version = TRUST_FORMAT_VERSION;
        next.trusted.push(key);
        let mut payload =
            serde_json::to_vec_pretty(&next).map_err(|_| ConnectionTrustStoreError::Json)?;
        if let Some(secret) = authentication_key {
            payload = crate::ipc::seal_persisted_trust(&payload, secret)
                .map_err(|_| ConnectionTrustStoreError::Unavailable)?;
        }
        if payload.len() > MAX_FILE_BYTES {
            return Err(ConnectionTrustStoreError::Unavailable);
        }
        Ok(PendingGrant {
            expected: self,
            authentication_key,
            payload,
        })
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TrustedConnectionKey {
    extension_origin: String,
    host_exe_sha256: String,
    parent_fingerprint: String,
}

impl TrustedConnectionKey {
    pub(super) fn from_request(request: &AgentPipeConsentRequest) -> Self {
        Self {
            extension_origin: request.extension_origin.clone(),
            host_exe_sha256: request.connection.host_exe_sha256.clone(),
            parent_fingerprint: request.connection.parent_fingerprint.clone(),
        }
    }
}

#[test]
fn authenticated_store_obeys_read_limits() -> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("trusted-connections.json");
    let secret = Some(b"synthetic-installation".as_slice());
    let pair = |i| TrustedConnectionKey {
        extension_origin: "extension".to_owned(),
        host_exe_sha256: format!("{i:064x}"),
        parent_fingerprint: "parent".to_owned(),
    };
    let mut store = TrustedConnectionStore::default();
    let mut oversized = pair(0);
    oversized.extension_origin = "x".repeat(MAX_FILE_BYTES);
    assert!(store.prepare(oversized.clone(), None).is_err());
    assert!(store.prepare(oversized, secret).is_err());
    assert!(!path.exists());
    for i in 1..=MAX_TRUSTED {
        store
            .prepare(pair(i), secret)
            .map_err(|_| "prepare")?
            .commit(&path)
            .map_err(|_| "commit")?;
        store = load_trust_store(&path, secret).map_err(|_| "read")?;
        assert!(store.contains(&pair(i)));
    }
    let before = std::fs::read(&path)?;
    assert!(store.prepare(pair(MAX_TRUSTED + 1), secret).is_err());
    assert!(load_trust_store(&path, Some(b"other-installation")).is_err());
    assert!(store.contains(&pair(1)));
    assert_eq!(std::fs::read(&path)?, before);
    store.trusted.push(pair(MAX_TRUSTED + 1));
    std::fs::write(&path, serde_json::to_vec(&store)?)?;
    assert!(matches!(
        load_trust_store(&path, None),
        Err(ConnectionTrustStoreError::UnsupportedFormat)
    ));
    Ok(())
}
