use mfs::fs::Fs;
use mfs::inode::{DIRECT, T_REG};

fn tmp_path(label: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir();
    d.join(format!("mfs_test_{}_{}.img", label, std::process::id()))
}

#[test]
fn create_open_write_read() {
    let p = tmp_path("crud");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("hello").unwrap();
    let fd = fs.open("hello").unwrap();
    fs.write(fd, b"world").unwrap();
    fs.seek(fd, 0).unwrap();
    let data = fs.read(fd, 5).unwrap();
    assert_eq!(data, b"world");
    fs.close(fd).unwrap();
    let _ = std::fs::remove_file(&p);
}

#[test]
fn ls_lists_entries() {
    let p = tmp_path("ls");
    let fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("a").unwrap();
    fs.create("b").unwrap();
    fs.create("c").unwrap();
    let entries = fs.ls().unwrap();
    let mut names: Vec<_> = entries.iter().map(|(_, n)| n.clone()).collect();
    names.sort();
    assert_eq!(names, vec!["a", "b", "c"]);
    let _ = std::fs::remove_file(&p);
}

#[test]
fn stat_reflects_writes() {
    let p = tmp_path("stat");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("f").unwrap();
    let fd = fs.open("f").unwrap();
    fs.write(fd, &[0xAB; 1000]).unwrap();
    let (_, ino) = fs.stat("f").unwrap();
    assert_eq!(ino.itype, T_REG);
    assert_eq!(ino.nlink, 1);
    assert_eq!(ino.size, 1000);
    assert!(ino.direct[0] != 0);
    assert!(ino.direct[1] != 0);
    fs.close(fd).unwrap();
    let _ = std::fs::remove_file(&p);
}

#[test]
fn link_and_unlink_share_inode() {
    let p = tmp_path("link");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("a").unwrap();
    let fd = fs.open("a").unwrap();
    fs.write(fd, b"shared").unwrap();
    fs.close(fd).unwrap();

    fs.link("a", "b").unwrap();
    let (na, _) = fs.stat("a").unwrap();
    let (nb, ib) = fs.stat("b").unwrap();
    assert_eq!(na, nb);
    assert_eq!(ib.nlink, 2);

    fs.unlink("a").unwrap();
    let (_, ib2) = fs.stat("b").unwrap();
    assert_eq!(ib2.nlink, 1);

    let fd = fs.open("b").unwrap();
    fs.seek(fd, 0).unwrap();
    let data = fs.read(fd, 6).unwrap();
    assert_eq!(data, b"shared");
    fs.close(fd).unwrap();
    let _ = std::fs::remove_file(&p);
}

#[test]
fn unlink_open_keeps_alive_until_close() {
    let p = tmp_path("openlive");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("x").unwrap();
    let fd = fs.open("x").unwrap();
    fs.write(fd, b"live data").unwrap();
    fs.unlink("x").unwrap();
    fs.seek(fd, 0).unwrap();
    let data = fs.read(fd, 9).unwrap();
    assert_eq!(data, b"live data");
    fs.close(fd).unwrap();
    let new = fs.create("y").unwrap();
    let entries = fs.ls().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].1, "y");
    assert_eq!(entries[0].0, new);
    let _ = std::fs::remove_file(&p);
}

#[test]
fn sparse_truncate_no_block_alloc() {
    let p = tmp_path("sparse");
    let fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    let used_before = fs.count_used_blocks().unwrap();
    fs.create("big").unwrap();
    let used_after_create = fs.count_used_blocks().unwrap();
    fs.truncate("big", 50_000).unwrap();
    let used_after_trunc = fs.count_used_blocks().unwrap();
    assert_eq!(used_after_trunc, used_after_create);
    let (_, ino) = fs.stat("big").unwrap();
    assert_eq!(ino.size, 50_000);
    for d in &ino.direct {
        assert_eq!(*d, 0);
    }
    assert_eq!(ino.indirect, 0);
    let _ = used_before;
    let _ = std::fs::remove_file(&p);
}

#[test]
fn sparse_hole_reads_zero() {
    let p = tmp_path("hole");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("h").unwrap();
    fs.truncate("h", 10000).unwrap();
    let fd = fs.open("h").unwrap();
    fs.seek(fd, 5000).unwrap();
    let data = fs.read(fd, 100).unwrap();
    assert_eq!(data, vec![0u8; 100]);
    fs.close(fd).unwrap();
    let _ = std::fs::remove_file(&p);
}

#[test]
fn write_zero_chunk_into_hole_no_alloc() {
    let p = tmp_path("zerohole");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("z").unwrap();
    let fd = fs.open("z").unwrap();
    let used_before = fs.count_used_blocks().unwrap();
    fs.write(fd, &[0u8; 600]).unwrap();
    let used_after = fs.count_used_blocks().unwrap();
    assert_eq!(used_before, used_after);
    let (_, ino) = fs.stat("z").unwrap();
    assert_eq!(ino.size, 600);
    fs.close(fd).unwrap();
    let _ = std::fs::remove_file(&p);
}

#[test]
fn overwrite_to_zero_frees_block() {
    let p = tmp_path("zfree");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("f").unwrap();
    let fd = fs.open("f").unwrap();
    fs.write(fd, b"abcdef").unwrap();
    let used_with_data = fs.count_used_blocks().unwrap();
    fs.seek(fd, 0).unwrap();
    fs.write(fd, &[0u8; 6]).unwrap();
    let used_after_zero = fs.count_used_blocks().unwrap();
    assert!(used_after_zero < used_with_data);
    let (_, ino) = fs.stat("f").unwrap();
    assert_eq!(ino.size, 6);
    assert_eq!(ino.direct[0], 0);
    fs.close(fd).unwrap();
    let _ = std::fs::remove_file(&p);
}

#[test]
fn indirect_block_used_for_large_offset() {
    let p = tmp_path("indirect");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("i").unwrap();
    let fd = fs.open("i").unwrap();
    let direct_max = (DIRECT * 512) as u64;
    fs.seek(fd, direct_max + 100).unwrap();
    fs.write(fd, b"X").unwrap();
    let (_, ino) = fs.stat("i").unwrap();
    assert!(ino.indirect != 0);
    fs.seek(fd, direct_max + 100).unwrap();
    let data = fs.read(fd, 1).unwrap();
    assert_eq!(data, b"X");
    fs.close(fd).unwrap();
    let _ = std::fs::remove_file(&p);
}

#[test]
fn truncate_shrink_frees_blocks() {
    let p = tmp_path("shrink");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("s").unwrap();
    let fd = fs.open("s").unwrap();
    fs.write(fd, &[1u8; 5000]).unwrap();
    let used_full = fs.count_used_blocks().unwrap();
    fs.close(fd).unwrap();
    fs.truncate("s", 100).unwrap();
    let used_small = fs.count_used_blocks().unwrap();
    assert!(used_small < used_full);
    let (_, ino) = fs.stat("s").unwrap();
    assert_eq!(ino.size, 100);
    let _ = std::fs::remove_file(&p);
}

#[test]
fn mount_persists_across_sessions() {
    let p = tmp_path("persist");
    {
        let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
        fs.create("foo").unwrap();
        let fd = fs.open("foo").unwrap();
        fs.write(fd, b"persistent").unwrap();
        fs.close(fd).unwrap();
    }
    {
        let mut fs = Fs::mount(&p).unwrap();
        let fd = fs.open("foo").unwrap();
        fs.seek(fd, 0).unwrap();
        let data = fs.read(fd, 10).unwrap();
        assert_eq!(data, b"persistent");
        fs.close(fd).unwrap();
    }
    let _ = std::fs::remove_file(&p);
}

#[test]
fn unlink_invalid_dir_slot_reused() {
    let p = tmp_path("slotreuse");
    let mut fs = Fs::mkfs(&p, 1024 * 1024, 32).unwrap();
    fs.create("a").unwrap();
    fs.create("b").unwrap();
    let dir_before = fs.root().unwrap();
    fs.unlink("a").unwrap();
    fs.create("c").unwrap();
    let dir_after = fs.root().unwrap();
    assert_eq!(dir_before.size, dir_after.size);
    let _ = std::fs::remove_file(&p);
}
