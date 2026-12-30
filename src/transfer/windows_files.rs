//! Safe Windows filesystem metadata projection; no raw handles cross this owner-local adapter.
#![cfg(windows)]

use std::os::windows::fs::MetadataExt;

pub(super) fn is_reparse_point(metadata: &std::fs::Metadata) -> bool {
    metadata.file_attributes() & 0x400 != 0
}

use std::{
    fs::{File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
use windows::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

pub(super) fn render_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options
        .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0);
    options
}

pub(super) fn pin_render_directory(path: &Path) -> io::Result<File> {
    let directory = render_file_options()
        // Attribute-only handles do not participate in Windows share checks.
        .access_mode((FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES).0)
        .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS).0)
        .open(path)?;
    let entry = directory.metadata()?;
    if !entry.is_dir() || is_reparse_point(&entry) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(directory)
}
