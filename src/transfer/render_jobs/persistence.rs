//! A bounded header followed by the two input objects and the verified result.

use super::{Error, Header, JOB_LIMIT, Job, Receipt, State, sha256_hex, valid_digest, valid_uuid};
use std::sync::Arc;

const HEADER_LIMIT: usize = 16 * 1024;

impl Job {
    pub(super) fn encode(&self) -> Result<Vec<u8>, Error> {
        let header = serde_json::to_vec(&self.header).map_err(|_| Error::Failed)?;
        if header.len() > HEADER_LIMIT {
            return Err(Error::Quota);
        }
        let mut payload = Vec::new();
        payload.extend_from_slice(
            &u16::try_from(header.len())
                .map_err(|_| Error::Quota)?
                .to_le_bytes(),
        );
        payload.extend_from_slice(&header);
        for bytes in &self.data {
            payload.extend_from_slice(bytes);
        }
        Ok(payload)
    }

    pub(super) fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (size, bytes) = bytes.split_first_chunk::<2>().ok_or(Error::Integrity)?;
        let size = usize::from(u16::from_le_bytes(*size));
        if size > HEADER_LIMIT {
            return Err(Error::Integrity);
        }
        let (raw, mut tail) = bytes.split_at_checked(size).ok_or(Error::Integrity)?;
        let header: Header = serde_json::from_slice(raw).map_err(|_| Error::Integrity)?;
        if header.format != 1
            || !valid_digest(&header.owner)
            || !valid_uuid(&header.id)
            || !(1..(1 << 53)).contains(&header.sequence)
            || !(1..(1 << 53)).contains(&header.deadline)
        {
            return Err(Error::Integrity);
        }
        let mut data = [Arc::default(), Arc::default(), Arc::default()];
        for (size, object) in header.sizes.into_iter().zip(&mut data) {
            if size > JOB_LIMIT {
                return Err(Error::Integrity);
            }
            let count = usize::try_from(size).map_err(|_| Error::Integrity)?;
            let (block, rest) = tail.split_at_checked(count).ok_or(Error::Integrity)?;
            *object = Arc::new(block.to_vec());
            tail = rest;
        }
        if !tail.is_empty() {
            return Err(Error::Integrity);
        }
        let job = Self { header, data };
        job.validate()?;
        Ok(job)
    }

    fn validate(&self) -> Result<(), Error> {
        let header = &self.header;
        let inputs = header.request.inputs()?;
        for (i, input) in inputs.into_iter().enumerate() {
            if header.sizes[i] > input.bytes {
                return Err(Error::Integrity);
            }
            if header.sizes[i] == input.bytes {
                if sha256_hex(&self.data[i]) != input.sha256 {
                    return Err(Error::Integrity);
                }
                if i == 0 {
                    header.request.check_recipe(&self.data[i])?;
                }
            } else if matches!(header.state, State::Running | State::Failed(_)) {
                return Err(Error::Integrity);
            }
        }
        let valid = match &header.state {
            State::Preparing | State::Running | State::Failed(_) => header.sizes[2] == 0,
            State::Ready(receipt) | State::Acknowledged(receipt) => {
                header.sizes[..2] == [0, 0]
                    && header.sizes[2] > 0
                    && *receipt == Receipt::verified_mp4(sha256_hex(&self.data[2]), header.sizes[2])
            }
            State::Released(Some(receipt)) => {
                header.sizes == [0; 3]
                    && valid_digest(&receipt.sha256)
                    && (1..=JOB_LIMIT).contains(&receipt.bytes)
                    && *receipt == Receipt::verified_mp4(receipt.sha256.clone(), receipt.bytes)
            }
            State::Cancelled | State::Released(None) => header.sizes == [0; 3],
        };
        if !valid {
            return Err(Error::Integrity);
        }
        Ok(())
    }
}
