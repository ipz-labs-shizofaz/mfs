pub const INODE_SIZE: usize = 64;
pub const DIRECT: usize = 12;
pub const INDIRECT_PTRS: usize = 128;

pub const T_FREE: u8 = 0;
pub const T_REG: u8 = 1;
pub const T_DIR: u8 = 2;

#[derive(Clone, Copy, Debug)]
pub struct Inode {
    pub itype: u8,
    pub nlink: u16,
    pub size: u32,
    pub direct: [u32; DIRECT],
    pub indirect: u32,
}

impl Inode {
    pub fn empty() -> Self {
        Self {
            itype: T_FREE,
            nlink: 0,
            size: 0,
            direct: [0; DIRECT],
            indirect: 0,
        }
    }

    pub fn to_bytes(&self) -> [u8; INODE_SIZE] {
        let mut b = [0u8; INODE_SIZE];
        b[0] = self.itype;
        b[1] = 0;
        b[2..4].copy_from_slice(&self.nlink.to_le_bytes());
        b[4..8].copy_from_slice(&self.size.to_le_bytes());
        for i in 0..DIRECT {
            let off = 8 + i * 4;
            b[off..off + 4].copy_from_slice(&self.direct[i].to_le_bytes());
        }
        b[56..60].copy_from_slice(&self.indirect.to_le_bytes());
        b
    }

    pub fn from_bytes(b: &[u8]) -> Self {
        let r = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let mut direct = [0u32; DIRECT];
        for i in 0..DIRECT {
            direct[i] = r(8 + i * 4);
        }
        Self {
            itype: b[0],
            nlink: u16::from_le_bytes(b[2..4].try_into().unwrap()),
            size: r(4),
            direct,
            indirect: r(56),
        }
    }
}
