use std::fs::{File, OpenOptions};
use std::io::{self, Result};
use std::os::unix::fs::FileExt;
use std::path::Path;

pub const BLOCK_SIZE: usize = 512;

pub struct Storage {
    file: File,
}

impl Storage {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(path)?;
        Ok(Self { file })
    }

    pub fn create<P: AsRef<Path>>(path: P, size_bytes: u64) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(path)?;
        file.set_len(size_bytes)?;
        Ok(Self { file })
    }

    pub fn read_block(&self, n: u32) -> Result<[u8; BLOCK_SIZE]> {
        let mut buf = [0u8; BLOCK_SIZE];
        self.file.read_exact_at(&mut buf, n as u64 * BLOCK_SIZE as u64)?;
        Ok(buf)
    }

    pub fn write_block(&self, n: u32, buf: &[u8; BLOCK_SIZE]) -> Result<()> {
        self.file.write_all_at(buf, n as u64 * BLOCK_SIZE as u64)
    }

    pub fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        self.file.read_exact_at(buf, offset)
    }

    pub fn write_at(&self, offset: u64, buf: &[u8]) -> Result<()> {
        self.file.write_all_at(buf, offset)
    }

}

pub fn err<T>(msg: &str) -> Result<T> {
    Err(io::Error::new(io::ErrorKind::Other, msg))
}
