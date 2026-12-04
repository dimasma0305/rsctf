//! Private, unlinked, size-bounded image storage. No archive-sized RAM buffers.
use super::Failure;
use std::{
    fs::File,
    io::{self, Read, Seek, Write},
    os::unix::fs::{FileExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub(super) struct Spool {
    pub file: File,
    pub len: u64,
    limit: u64,
    directory: PathBuf,
}

impl Spool {
    pub fn new_in(directory: &Path, limit: u64) -> Result<Self, Failure> {
        let stats = nix::sys::statvfs::statvfs(directory).map_err(|_| Failure::Storage)?;
        let available = stats
            .blocks_available()
            .saturating_mul(stats.fragment_size());
        let required = limit.saturating_add(512 * 1024 * 1024);
        if available < required {
            tracing::warn!(
                available_bytes = available,
                required_bytes = required,
                "ZIP patch spool has insufficient free storage"
            );
            return Err(Failure::StorageLimit);
        }
        let path = directory.join(format!("rsctf-image-{}", uuid::Uuid::new_v4()));
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| failure(e, Failure::StorageLimit))?;
        std::fs::remove_file(&path).map_err(|_| Failure::Storage)?;
        Ok(Self {
            file,
            len: 0,
            limit,
            directory: directory.to_owned(),
        })
    }

    pub fn sibling(&self, limit: u64) -> Result<Self, Failure> {
        Self::new_in(&self.directory, limit)
    }

    pub fn reader(&self) -> io::Result<File> {
        let mut file = self.file.try_clone()?;
        file.rewind()?;
        Ok(file)
    }

    pub fn slice(&self, offset: u64, len: u64) -> Slice<'_> {
        Slice {
            file: &self.file,
            offset,
            remaining: len,
        }
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let mut out = Self::new_in(&std::env::temp_dir(), bytes.len() as u64).unwrap();
        out.write_all(bytes).unwrap();
        out
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    pub fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        self.reader().unwrap().read_to_end(&mut bytes).unwrap();
        bytes
    }
}

impl Write for Spool {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() as u64 > self.limit.saturating_sub(self.len) {
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "archive size limit",
            ));
        }
        let written = self.file.write(bytes)?;
        self.len += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

pub(super) struct Slice<'a> {
    file: &'a File,
    offset: u64,
    remaining: u64,
}

impl Read for Slice<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let size = self.remaining.min(buf.len() as u64) as usize;
        let count = self.file.read_at(&mut buf[..size], self.offset)?;
        if count == 0 && self.remaining > 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        self.offset += count as u64;
        self.remaining -= count as u64;
        Ok(count)
    }
}

pub(super) fn failure(error: io::Error, oversized: Failure) -> Failure {
    match error.kind() {
        io::ErrorKind::FileTooLarge => oversized,
        io::ErrorKind::StorageFull => Failure::StorageLimit,
        _ => Failure::Storage,
    }
}
