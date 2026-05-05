use crate::bitmap::Bitmap;
use crate::dir::{DIR_ENTRY_SIZE, DirEntry, MAX_NAME};
use crate::inode::{DIRECT, INDIRECT_PTRS, INODE_SIZE, Inode, T_DIR, T_FREE, T_REG};
use crate::storage::{BLOCK_SIZE, Storage, err};
use crate::superblock::{MAGIC, SuperBlock};

use std::io::Result;
use std::path::Path;

pub const MAX_OPEN: usize = 64;

#[derive(Clone, Copy, Debug)]
struct OpenFile {
    ino: u32,
    offset: u64,
}

pub struct Fs {
    storage: Storage,
    sb: SuperBlock,
    open: Vec<Option<OpenFile>>,
}

impl Fs {
    // formatting / mounting
    pub fn mkfs<P: AsRef<Path>>(path: P, size_bytes: u64, num_inodes: u32) -> Result<Self> {
        if size_bytes < 8 * BLOCK_SIZE as u64 {
            return err("image too small");
        }
        let total_blocks = (size_bytes / BLOCK_SIZE as u64) as u32;
        let bitmap_blocks = (total_blocks + 4095) / 4096;
        let inode_blocks =
            (num_inodes * INODE_SIZE as u32 + BLOCK_SIZE as u32 - 1) / BLOCK_SIZE as u32;
        let bitmap_start = 1u32;
        let inode_start = bitmap_start + bitmap_blocks;
        let data_start = inode_start + inode_blocks;
        if data_start >= total_blocks {
            return err("image too small for given inode count");
        }
        let sb = SuperBlock {
            magic: MAGIC,
            block_size: BLOCK_SIZE as u32,
            total_blocks,
            num_inodes,
            bitmap_start,
            inode_start,
            data_start,
            root_inode: 0,
        };

        let storage = Storage::create(&path, size_bytes)?;
        // zero everything (set_len already created sparse zeros, but write zeros explicitly for safety)
        let zero = [0u8; BLOCK_SIZE];
        for b in 0..total_blocks {
            storage.write_block(b, &zero)?;
        }
        storage.write_block(0, &sb.to_block())?;

        let fs = Self {
            storage,
            sb,
            open: vec![None; MAX_OPEN],
        };

        // mark reserved blocks as used in bitmap
        for b in 0..data_start {
            fs.bitmap().set(b, true)?;
        }

        // create root directory inode (inode 0)
        let mut root = Inode::empty();
        root.itype = T_DIR;
        root.nlink = 1;
        fs.write_inode(0, &root)?;

        Ok(fs)
    }

    pub fn mount<P: AsRef<Path>>(path: P) -> Result<Self> {
        let storage = Storage::open(path)?;
        let sb_block = storage.read_block(0)?;
        let sb = SuperBlock::from_block(&sb_block);
        if sb.magic != MAGIC {
            return err("bad magic / not an mfs image");
        }
        if sb.block_size as usize != BLOCK_SIZE {
            return err("block size mismatch");
        }
        Ok(Self {
            storage,
            sb,
            open: vec![None; MAX_OPEN],
        })
    }

    fn bitmap(&self) -> Bitmap<'_> {
        Bitmap {
            storage: &self.storage,
            start_block: self.sb.bitmap_start,
            total_bits: self.sb.total_blocks,
        }
    }

    // inode IO
    fn inode_offset(&self, n: u32) -> u64 {
        self.sb.inode_start as u64 * BLOCK_SIZE as u64 + n as u64 * INODE_SIZE as u64
    }

    fn read_inode(&self, n: u32) -> Result<Inode> {
        if n >= self.sb.num_inodes {
            return err("inode number out of range");
        }
        let mut buf = [0u8; INODE_SIZE];
        self.storage.read_at(self.inode_offset(n), &mut buf)?;
        Ok(Inode::from_bytes(&buf))
    }

    fn write_inode(&self, n: u32, ino: &Inode) -> Result<()> {
        if n >= self.sb.num_inodes {
            return err("inode number out of range");
        }
        self.storage.write_at(self.inode_offset(n), &ino.to_bytes())
    }

    fn alloc_inode(&self) -> Result<u32> {
        for n in 0..self.sb.num_inodes {
            let ino = self.read_inode(n)?;
            if ino.itype == T_FREE {
                return Ok(n);
            }
        }
        err("no free inodes")
    }

    // block alloc
    fn alloc_block(&self) -> Result<u32> {
        let bm = self.bitmap();
        match bm.find_free()? {
            Some(b) => {
                bm.set(b, true)?;
                let zero = [0u8; BLOCK_SIZE];
                self.storage.write_block(b, &zero)?;
                Ok(b)
            }
            None => err("no free data blocks"),
        }
    }

    fn free_block(&self, b: u32) -> Result<()> {
        if b == 0 || b < self.sb.data_start {
            return Ok(());
        }
        self.bitmap().set(b, false)
    }

    // file block map
    fn file_get_block(&self, ino: &Inode, idx: u32) -> Result<u32> {
        let idx = idx as usize;
        if idx < DIRECT {
            return Ok(ino.direct[idx]);
        }
        if idx < DIRECT + INDIRECT_PTRS {
            if ino.indirect == 0 {
                return Ok(0);
            }
            let buf = self.storage.read_block(ino.indirect)?;
            let off = (idx - DIRECT) * 4;
            return Ok(u32::from_le_bytes(buf[off..off + 4].try_into().unwrap()));
        }
        err("file offset exceeds max file size")
    }

    fn file_set_block(&self, ino: &mut Inode, idx: u32, blk: u32) -> Result<()> {
        let idx = idx as usize;
        if idx < DIRECT {
            ino.direct[idx] = blk;
            return Ok(());
        }
        if idx >= DIRECT + INDIRECT_PTRS {
            return err("file offset exceeds max file size");
        }
        if ino.indirect == 0 {
            if blk == 0 {
                return Ok(());
            }
            ino.indirect = self.alloc_block()?;
        }
        let mut buf = self.storage.read_block(ino.indirect)?;
        let off = (idx - DIRECT) * 4;
        buf[off..off + 4].copy_from_slice(&blk.to_le_bytes());
        self.storage.write_block(ino.indirect, &buf)?;
        if blk == 0 && buf.iter().all(|&x| x == 0) {
            self.free_block(ino.indirect)?;
            ino.indirect = 0;
        }
        Ok(())
    }

    fn free_file_data(&self, ino: &mut Inode) -> Result<()> {
        for i in 0..DIRECT {
            if ino.direct[i] != 0 {
                self.free_block(ino.direct[i])?;
                ino.direct[i] = 0;
            }
        }
        if ino.indirect != 0 {
            let buf = self.storage.read_block(ino.indirect)?;
            for i in 0..INDIRECT_PTRS {
                let off = i * 4;
                let b = u32::from_le_bytes(buf[off..off + 4].try_into().unwrap());
                if b != 0 {
                    self.free_block(b)?;
                }
            }
            self.free_block(ino.indirect)?;
            ino.indirect = 0;
        }
        ino.size = 0;
        Ok(())
    }

    fn release_inode(&self, n: u32) -> Result<()> {
        let mut ino = self.read_inode(n)?;
        self.free_file_data(&mut ino)?;
        let cleared = Inode::empty();
        self.write_inode(n, &cleared)?;
        Ok(())
    }

    // file read/write
    fn read_file(&self, ino: &Inode, off: u64, len: usize) -> Result<Vec<u8>> {
        let size = ino.size as u64;
        if off >= size || len == 0 {
            return Ok(Vec::new());
        }
        let end = (off + len as u64).min(size);
        let mut out = Vec::with_capacity((end - off) as usize);
        let mut cur = off;
        while cur < end {
            let blk_idx = (cur / BLOCK_SIZE as u64) as u32;
            let blk_off = (cur % BLOCK_SIZE as u64) as usize;
            let n = ((end - cur) as usize).min(BLOCK_SIZE - blk_off);
            let blk = self.file_get_block(ino, blk_idx)?;
            if blk == 0 {
                out.extend(std::iter::repeat(0u8).take(n));
            } else {
                let buf = self.storage.read_block(blk)?;
                out.extend_from_slice(&buf[blk_off..blk_off + n]);
            }
            cur += n as u64;
        }
        Ok(out)
    }

    fn write_file(&self, ino: &mut Inode, off: u64, data: &[u8]) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let end = off + data.len() as u64;
        let max_bytes = (DIRECT + INDIRECT_PTRS) as u64 * BLOCK_SIZE as u64;
        if end > max_bytes {
            return err("write exceeds max file size");
        }
        let mut cur = off;
        let mut i = 0usize;
        while cur < end {
            let blk_idx = (cur / BLOCK_SIZE as u64) as u32;
            let blk_off = (cur % BLOCK_SIZE as u64) as usize;
            let n = ((end - cur) as usize).min(BLOCK_SIZE - blk_off);
            let chunk = &data[i..i + n];
            let blk = self.file_get_block(ino, blk_idx)?;
            let chunk_zero = chunk.iter().all(|&x| x == 0);

            if blk == 0 {
                // hole - only allocate if chunk has non-zero data or partial+nonzero
                if !chunk_zero {
                    let new_blk = self.alloc_block()?;
                    let mut buf = [0u8; BLOCK_SIZE];
                    buf[blk_off..blk_off + n].copy_from_slice(chunk);
                    self.storage.write_block(new_blk, &buf)?;
                    self.file_set_block(ino, blk_idx, new_blk)?;
                }
                // chunk_zero into hole -> still a hole, do nothing
            } else {
                let mut buf = self.storage.read_block(blk)?;
                buf[blk_off..blk_off + n].copy_from_slice(chunk);
                if buf.iter().all(|&x| x == 0) {
                    self.free_block(blk)?;
                    self.file_set_block(ino, blk_idx, 0)?;
                } else {
                    self.storage.write_block(blk, &buf)?;
                }
            }
            cur += n as u64;
            i += n;
        }
        if end > ino.size as u64 {
            ino.size = end as u32;
        }
        Ok(())
    }

    fn truncate_inode(&self, ino: &mut Inode, new_size: u32) -> Result<()> {
        let max_bytes = (DIRECT + INDIRECT_PTRS) * BLOCK_SIZE;
        if new_size as usize > max_bytes {
            return err("new size exceeds max file size");
        }
        if new_size >= ino.size {
            // grow - sparse, no allocations
            ino.size = new_size;
            return Ok(());
        }
        // shrink: free blocks beyond new_size; partial block: zero tail
        let new_blocks = (new_size as u64 + BLOCK_SIZE as u64 - 1) / BLOCK_SIZE as u64;
        let old_blocks = (ino.size as u64 + BLOCK_SIZE as u64 - 1) / BLOCK_SIZE as u64;

        // free fully-discarded blocks
        for idx in new_blocks..old_blocks {
            let blk = self.file_get_block(ino, idx as u32)?;
            if blk != 0 {
                self.free_block(blk)?;
                self.file_set_block(ino, idx as u32, 0)?;
            }
        }
        // partial last block: zero tail
        let tail = (new_size as u64) % BLOCK_SIZE as u64;
        if tail != 0 && new_blocks > 0 {
            let last_idx = (new_blocks - 1) as u32;
            let blk = self.file_get_block(ino, last_idx)?;
            if blk != 0 {
                let mut buf = self.storage.read_block(blk)?;
                for b in &mut buf[tail as usize..] {
                    *b = 0;
                }
                if buf.iter().all(|&x| x == 0) {
                    self.free_block(blk)?;
                    self.file_set_block(ino, last_idx, 0)?;
                } else {
                    self.storage.write_block(blk, &buf)?;
                }
            }
        }
        ino.size = new_size;
        Ok(())
    }

    // directory ops (root only)
    fn dir_iter(&self, dir: &Inode) -> Result<Vec<(u32, DirEntry)>> {
        let mut out = Vec::new();
        let bytes = self.read_file(dir, 0, dir.size as usize)?;
        let mut off = 0u32;
        while (off as usize) + DIR_ENTRY_SIZE <= bytes.len() {
            let e = DirEntry::from_bytes(&bytes[off as usize..off as usize + DIR_ENTRY_SIZE]);
            out.push((off, e));
            off += DIR_ENTRY_SIZE as u32;
        }
        Ok(out)
    }

    fn dir_find(&self, dir: &Inode, name: &str) -> Result<Option<(u32, DirEntry)>> {
        for (off, e) in self.dir_iter(dir)? {
            if e.is_valid() && e.name_str() == name {
                return Ok(Some((off, e)));
            }
        }
        Ok(None)
    }

    fn dir_add(&self, dir_ino: u32, name: &str, ino: u32) -> Result<()> {
        let mut dir = self.read_inode(dir_ino)?;
        let entry = match DirEntry::from_str(name, ino) {
            Some(e) => e,
            None => return err("invalid file name"),
        };
        // try invalid slot first
        for (off, e) in self.dir_iter(&dir)? {
            if !e.is_valid() {
                self.write_file(&mut dir, off as u64, &entry.to_bytes())?;
                self.write_inode(dir_ino, &dir)?;
                return Ok(());
            }
        }
        // append
        let off = dir.size as u64;
        self.write_file(&mut dir, off, &entry.to_bytes())?;
        self.write_inode(dir_ino, &dir)?;
        Ok(())
    }

    fn dir_remove(&self, dir_ino: u32, name: &str) -> Result<u32> {
        let mut dir = self.read_inode(dir_ino)?;
        let (off, e) = match self.dir_find(&dir, name)? {
            Some(x) => x,
            None => return err("no such name"),
        };
        let mut empty = DirEntry::empty();
        empty.ino = e.ino;
        self.write_file(&mut dir, off as u64, &empty.to_bytes())?;
        self.write_inode(dir_ino, &dir)?;
        Ok(e.ino)
    }

    // public commands
    pub fn ls(&self) -> Result<Vec<(u32, String)>> {
        let dir = self.read_inode(self.sb.root_inode)?;
        let mut out = Vec::new();
        for (_, e) in self.dir_iter(&dir)? {
            if e.is_valid() {
                out.push((e.ino, e.name_str().to_string()));
            }
        }
        Ok(out)
    }

    pub fn stat(&self, name: &str) -> Result<(u32, Inode)> {
        let dir = self.read_inode(self.sb.root_inode)?;
        let (_, e) = match self.dir_find(&dir, name)? {
            Some(x) => x,
            None => return err("no such name"),
        };
        let ino = self.read_inode(e.ino)?;
        Ok((e.ino, ino))
    }

    pub fn create(&self, name: &str) -> Result<u32> {
        if name.len() > MAX_NAME || name.is_empty() {
            return err("invalid name length");
        }
        let dir = self.read_inode(self.sb.root_inode)?;
        if self.dir_find(&dir, name)?.is_some() {
            return err("name already exists");
        }
        let n = self.alloc_inode()?;
        let mut ino = Inode::empty();
        ino.itype = T_REG;
        ino.nlink = 1;
        ino.size = 0;
        self.write_inode(n, &ino)?;
        self.dir_add(self.sb.root_inode, name, n)?;
        Ok(n)
    }

    pub fn open(&mut self, name: &str) -> Result<usize> {
        let dir = self.read_inode(self.sb.root_inode)?;
        let (_, e) = match self.dir_find(&dir, name)? {
            Some(x) => x,
            None => return err("no such name"),
        };
        let ino = self.read_inode(e.ino)?;
        if ino.itype != T_REG {
            return err("not a regular file");
        }
        for (i, slot) in self.open.iter_mut().enumerate() {
            if slot.is_none() {
                *slot = Some(OpenFile {
                    ino: e.ino,
                    offset: 0,
                });
                return Ok(i);
            }
        }
        err("too many open files")
    }

    pub fn close(&mut self, fd: usize) -> Result<()> {
        if fd >= self.open.len() || self.open[fd].is_none() {
            return err("bad fd");
        }
        let of = self.open[fd].take().unwrap();
        let ino = self.read_inode(of.ino)?;
        if ino.itype != T_FREE && ino.nlink == 0 && !self.is_open(of.ino) {
            self.release_inode(of.ino)?;
        }
        Ok(())
    }

    fn is_open(&self, ino: u32) -> bool {
        self.open
            .iter()
            .any(|s| matches!(s, Some(o) if o.ino == ino))
    }

    pub fn seek(&mut self, fd: usize, offset: u64) -> Result<()> {
        let slot = self.open.get_mut(fd).and_then(|s| s.as_mut());
        match slot {
            Some(o) => {
                o.offset = offset;
                Ok(())
            }
            None => err("bad fd"),
        }
    }

    pub fn read(&mut self, fd: usize, size: usize) -> Result<Vec<u8>> {
        let of = match self.open.get(fd).and_then(|s| s.as_ref()) {
            Some(o) => *o,
            None => return err("bad fd"),
        };
        let ino = self.read_inode(of.ino)?;
        let data = self.read_file(&ino, of.offset, size)?;
        self.open[fd].as_mut().unwrap().offset = of.offset + size as u64;
        Ok(data)
    }

    pub fn write(&mut self, fd: usize, data: &[u8]) -> Result<()> {
        let of = match self.open.get(fd).and_then(|s| s.as_ref()) {
            Some(o) => *o,
            None => return err("bad fd"),
        };
        let mut ino = self.read_inode(of.ino)?;
        self.write_file(&mut ino, of.offset, data)?;
        self.write_inode(of.ino, &ino)?;
        self.open[fd].as_mut().unwrap().offset = of.offset + data.len() as u64;
        Ok(())
    }

    pub fn link(&self, name1: &str, name2: &str) -> Result<()> {
        if name2.is_empty() || name2.len() > MAX_NAME {
            return err("invalid target name length");
        }
        let dir = self.read_inode(self.sb.root_inode)?;
        if self.dir_find(&dir, name2)?.is_some() {
            return err("target name already exists");
        }
        let (_, e) = match self.dir_find(&dir, name1)? {
            Some(x) => x,
            None => return err("source name not found"),
        };
        let mut ino = self.read_inode(e.ino)?;
        if ino.itype != T_REG {
            return err("can only link regular files");
        }
        ino.nlink += 1;
        self.write_inode(e.ino, &ino)?;
        self.dir_add(self.sb.root_inode, name2, e.ino)?;
        Ok(())
    }

    pub fn unlink(&mut self, name: &str) -> Result<()> {
        let inum = self.dir_remove(self.sb.root_inode, name)?;
        let mut ino = self.read_inode(inum)?;
        if ino.nlink > 0 {
            ino.nlink -= 1;
        }
        self.write_inode(inum, &ino)?;
        if ino.nlink == 0 && !self.is_open(inum) {
            self.release_inode(inum)?;
        }
        Ok(())
    }

    pub fn truncate(&self, name: &str, new_size: u32) -> Result<()> {
        let dir = self.read_inode(self.sb.root_inode)?;
        let (_, e) = match self.dir_find(&dir, name)? {
            Some(x) => x,
            None => return err("no such name"),
        };
        let mut ino = self.read_inode(e.ino)?;
        if ino.itype != T_REG {
            return err("cannot truncate non-regular file");
        }
        self.truncate_inode(&mut ino, new_size)?;
        self.write_inode(e.ino, &ino)?;
        Ok(())
    }

    pub fn sb(&self) -> &SuperBlock {
        &self.sb
    }

    pub fn root(&self) -> Result<Inode> {
        self.read_inode(self.sb.root_inode)
    }

    pub fn count_used_blocks(&self) -> Result<u32> {
        let bm = self.bitmap();
        let mut c = 0u32;
        for b in 0..self.sb.total_blocks {
            if bm.get(b)? {
                c += 1;
            }
        }
        Ok(c)
    }
}
