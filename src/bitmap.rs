use crate::storage::{BLOCK_SIZE, Storage};
use std::io::Result;

pub struct Bitmap<'a> {
    pub storage: &'a Storage,
    pub start_block: u32,
    pub total_bits: u32,
}

impl<'a> Bitmap<'a> {
    pub fn get(&self, bit: u32) -> Result<bool> {
        let blk = self.start_block + bit / (BLOCK_SIZE as u32 * 8);
        let off_in_blk = (bit % (BLOCK_SIZE as u32 * 8)) as usize;
        let buf = self.storage.read_block(blk)?;
        Ok(buf[off_in_blk / 8] & (1 << (off_in_blk % 8)) != 0)
    }

    pub fn set(&self, bit: u32, value: bool) -> Result<()> {
        let blk = self.start_block + bit / (BLOCK_SIZE as u32 * 8);
        let off = (bit % (BLOCK_SIZE as u32 * 8)) as usize;
        let mut buf = self.storage.read_block(blk)?;
        let m = 1u8 << (off % 8);
        if value {
            buf[off / 8] |= m;
        } else {
            buf[off / 8] &= !m;
        }
        self.storage.write_block(blk, &buf)
    }

    pub fn find_free(&self) -> Result<Option<u32>> {
        let blocks_in_bm = (self.total_bits + (BLOCK_SIZE as u32 * 8) - 1) / (BLOCK_SIZE as u32 * 8);
        for bb in 0..blocks_in_bm {
            let buf = self.storage.read_block(self.start_block + bb)?;
            for (byte_i, &byte) in buf.iter().enumerate() {
                if byte == 0xFF {
                    continue;
                }
                for bit_i in 0..8 {
                    if byte & (1 << bit_i) == 0 {
                        let bit = bb * (BLOCK_SIZE as u32 * 8) + byte_i as u32 * 8 + bit_i as u32;
                        if bit < self.total_bits {
                            return Ok(Some(bit));
                        }
                    }
                }
            }
        }
        Ok(None)
    }
}
