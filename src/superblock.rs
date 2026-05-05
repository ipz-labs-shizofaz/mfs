use crate::storage::BLOCK_SIZE;

pub const MAGIC: u32 = 0x4D465301;

#[derive(Clone, Copy, Debug)]
pub struct SuperBlock {
    pub magic: u32,
    pub block_size: u32,
    pub total_blocks: u32,
    pub num_inodes: u32,
    pub bitmap_start: u32,
    pub inode_start: u32,
    pub data_start: u32,
    pub root_inode: u32,
}

impl SuperBlock {
    pub fn to_block(&self) -> [u8; BLOCK_SIZE] {
        let mut b = [0u8; BLOCK_SIZE];
        b[0..4].copy_from_slice(&self.magic.to_le_bytes());
        b[4..8].copy_from_slice(&self.block_size.to_le_bytes());
        b[8..12].copy_from_slice(&self.total_blocks.to_le_bytes());
        b[12..16].copy_from_slice(&self.num_inodes.to_le_bytes());
        b[16..20].copy_from_slice(&self.bitmap_start.to_le_bytes());
        b[20..24].copy_from_slice(&self.inode_start.to_le_bytes());
        b[24..28].copy_from_slice(&self.data_start.to_le_bytes());
        b[28..32].copy_from_slice(&self.root_inode.to_le_bytes());
        b
    }

    pub fn from_block(b: &[u8; BLOCK_SIZE]) -> Self {
        let r = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        Self {
            magic: r(0),
            block_size: r(4),
            total_blocks: r(8),
            num_inodes: r(12),
            bitmap_start: r(16),
            inode_start: r(20),
            data_start: r(24),
            root_inode: r(28),
        }
    }
}
