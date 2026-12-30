//! Windows local camera choices and explicit format discovery.
#![allow(unsafe_code)]
use sha2::{Digest, Sha256};
use std::{marker::PhantomData, ptr, rc::Rc};
use windows::{
    Win32::{
        Media::MediaFoundation::{
            IMFActivate, IMFMediaSource, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MFCreateAttributes,
            MFEnumDeviceSources,
        },
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
    },
    core::GUID,
};

type DeviceKey = [u8; 32];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DeviceError {
    System,
    Invalid,
    Ambiguous,
    Missing,
    Unavailable,
    NoModes,
}

struct Activations(*mut Option<IMFActivate>, u32);

impl Drop for Activations {
    fn drop(&mut self) {
        if self.0.is_null() {
            return;
        }
        // SAFETY: MF transfers the array and a reference to each activation.
        unsafe {
            for at in 0..self.1 {
                ptr::drop_in_place(self.0.add(at as usize));
            }
            CoTaskMemFree(Some(self.0.cast()));
        }
    }
}

pub(super) struct Source(pub(super) IMFMediaSource);

impl Drop for Source {
    fn drop(&mut self) {
        // SAFETY: drop the reader before the owner shuts down the activated source.
        let _ = unsafe { self.0.Shutdown() };
    }
}

struct Thread(PhantomData<Rc<()>>);

impl Drop for Thread {
    fn drop(&mut self) {
        // SAFETY: a successful MTA initialization on this worker owns one matching call.
        unsafe { CoUninitialize() };
    }
}

pub(super) struct Session {
    _runtime: crate::recording::host_runtime::MediaFoundationRuntime,
    _thread: Thread,
}

pub(super) fn initialize() -> Result<Session, DeviceError> {
    // SAFETY: this worker owns an MTA reference. Do not construct a guard on failure.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
        .ok()
        .map_err(|_| DeviceError::System)?;
    let thread = Thread(PhantomData);
    let runtime = crate::recording::host_runtime::MediaFoundationRuntime::startup()
        .map_err(|_| DeviceError::System)?;
    Ok(Session {
        _runtime: runtime,
        _thread: thread,
    })
}

fn attribute(item: &IMFActivate, key: &GUID, limit: u32) -> Option<String> {
    // SAFETY: the live activation object remains owned by the enumeration guard.
    let len = unsafe { item.GetStringLength(key) }.ok()?;
    if len == 0 || len > limit {
        return None;
    }
    let n = usize::try_from(len).ok()?;
    let mut buffer = vec![0u16; n.checked_add(1)?];
    let mut written = 0;
    // SAFETY: GetString receives room for the UTF-16 data and the terminating NUL.
    unsafe { item.GetString(key, &mut buffer, Some(&raw mut written)) }.ok()?;
    if written != len || buffer[n] != 0 || buffer[..n].contains(&0) {
        return None;
    }
    String::from_utf16(&buffer[..n]).ok()
}

fn label(name: &str) -> String {
    name.chars()
        .filter(|ch| {
            !ch.is_control()
                && !matches!(ch,
                    '\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'
                )
        })
        .take(100)
        .collect::<String>()
        .trim()
        .to_owned()
}

struct Entry {
    key: DeviceKey,
    label: String,
    activation: IMFActivate,
}

fn entries() -> Result<Vec<Entry>, DeviceError> {
    let mut attrs = None;
    let mut raw = ptr::null_mut();
    let mut count = 0;
    // SAFETY: valid COM session. Out parameters live through enumeration and the returned
    // references transfer to the guard before validation or any other fallible operation.
    let owned = unsafe {
        MFCreateAttributes(&raw mut attrs, 1).map_err(|_| DeviceError::System)?;
        let attrs = attrs.ok_or(DeviceError::System)?;
        attrs
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .map_err(|_| DeviceError::System)?;
        MFEnumDeviceSources(&attrs, &raw mut raw, &raw mut count)
            .map_err(|_| DeviceError::System)?;
        Activations(raw, count)
    };
    if count > 64 || count > 0 && raw.is_null() {
        return Err(DeviceError::Invalid);
    }
    let mut out = Vec::new();
    for at in 0..owned.1 {
        // SAFETY: the guard owns count entries, the index is in range and the reference is cloned.
        let item = unsafe { &*owned.0.add(at as usize) };
        let Some(item) = item.as_ref() else { continue };
        let Some(link) = attribute(
            item,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
            32767,
        ) else {
            continue;
        };
        let name = attribute(item, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, 512).unwrap_or_default();
        let key: DeviceKey = Sha256::digest(link.as_bytes()).into();
        if out.iter().any(|entry: &Entry| entry.key == key) {
            return Err(DeviceError::Ambiguous);
        }
        out.push(Entry {
            key,
            label: label(&name),
            activation: item.clone(),
        });
    }
    Ok(out)
}

pub(crate) fn list() -> Result<Vec<(DeviceKey, String)>, DeviceError> {
    let _session = initialize()?;
    Ok(entries()?.into_iter().map(|x| (x.key, x.label)).collect())
}

fn exactly_one<T>(mut matches: impl Iterator<Item = T>) -> Result<T, DeviceError> {
    let first = matches.next().ok_or(DeviceError::Missing)?;
    if matches.next().is_some() {
        return Err(DeviceError::Ambiguous);
    }
    Ok(first)
}

pub(super) fn open(selected: &DeviceKey) -> Result<Source, DeviceError> {
    let device = exactly_one(
        entries()?
            .into_iter()
            .filter(|entry| &entry.key == selected),
    )?;
    // SAFETY: only the exact, still present, unambiguous user selection can be activated.
    unsafe { device.activation.ActivateObject::<IMFMediaSource>() }
        .map(Source)
        .map_err(|_| DeviceError::Unavailable)
}

#[cfg(test)]
mod tests {
    use super::{DeviceError, exactly_one, label};
    #[test]
    fn missing_and_ambiguous_never_select_another_endpoint() {
        assert_eq!(exactly_one([1, 1].into_iter()), Err(DeviceError::Ambiguous));
        assert_eq!(
            exactly_one(std::iter::empty::<u8>()),
            Err(DeviceError::Missing)
        );
        assert_eq!(exactly_one([7].into_iter()), Ok(7));
        assert_eq!(label(" \nAA\u{202e}BC\u{2069}\r"), "AABC");
        assert_eq!(label(&"я".repeat(150)).chars().count(), 100);
    }
}
