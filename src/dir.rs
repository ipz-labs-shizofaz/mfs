pub const MAX_NAME: usize = 28;
pub const DIR_ENTRY_SIZE: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct DirEntry {
    pub name: [u8; MAX_NAME],
    pub ino: u32,
}

impl DirEntry {
    pub fn empty() -> Self {
        Self {
            name: [0; MAX_NAME],
            ino: 0,
        }
    }

    pub fn from_str(name: &str, ino: u32) -> Option<Self> {
        let bytes = name.as_bytes();
        if bytes.is_empty() || bytes.len() > MAX_NAME {
            return None;
        }
        if bytes.contains(&0) {
            return None;
        }
        let mut buf = [0u8; MAX_NAME];
        buf[..bytes.len()].copy_from_slice(bytes);
        Some(Self { name: buf, ino })
    }

    pub fn name_str(&self) -> &str {
        let end = self.name.iter().position(|&b| b == 0).unwrap_or(MAX_NAME);
        std::str::from_utf8(&self.name[..end]).unwrap_or("?")
    }

    pub fn is_valid(&self) -> bool {
        self.name[0] != 0
    }

    pub fn to_bytes(&self) -> [u8; DIR_ENTRY_SIZE] {
        let mut b = [0u8; DIR_ENTRY_SIZE];
        b[..MAX_NAME].copy_from_slice(&self.name);
        b[MAX_NAME..].copy_from_slice(&self.ino.to_le_bytes());
        b
    }

    pub fn from_bytes(b: &[u8]) -> Self {
        let mut name = [0u8; MAX_NAME];
        name.copy_from_slice(&b[..MAX_NAME]);
        let ino = u32::from_le_bytes(b[MAX_NAME..MAX_NAME + 4].try_into().unwrap());
        Self { name, ino }
    }
}
