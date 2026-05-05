use mfs::fs::Fs;
use mfs::inode::{T_DIR, T_FREE, T_REG};

use std::io::{BufRead, Write};

fn main() {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut state: Option<Fs> = None;

    let _ = writeln!(out, "mfs REPL (type 'help' for commands)");
    let _ = out.flush();

    for line in stdin.lock().lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => break,
        };
        let raw = line.trim();
        if raw.is_empty() {
            continue;
        }
        // Split into cmd and rest-of-line (rest keeps spaces intact for write data)
        let (cmd, rest) = match raw.split_once(char::is_whitespace) {
            Some((c, r)) => (c, r.trim_start()),
            None => (raw, ""),
        };

        let result: Result<(), String> = (|| -> Result<(), String> {
            match cmd {
                "help" => {
                    println!(
                        "{}",
                        [
                            "mkfs <path> <size_bytes> <num_inodes>",
                            "mount <path>",
                            "stat <name>",
                            "ls",
                            "create <name>",
                            "open <name>",
                            "close <fd>",
                            "seek <fd> <offset>",
                            "read <fd> <size>",
                            "write <fd> <data>          (data may contain spaces)",
                            "writehex <fd> <hex>",
                            "writezero <fd> <count>",
                            "link <name1> <name2>",
                            "unlink <name>",
                            "truncate <name> <size>",
                            "df",
                            "quit",
                        ]
                        .join("\n")
                    );
                    Ok(())
                }
                "quit" | "exit" => std::process::exit(0),
                "mkfs" => {
                    let mut a = rest.splitn(3, char::is_whitespace);
                    let path = a
                        .next()
                        .ok_or("usage: mkfs <path> <size_bytes> <num_inodes>")?;
                    let size: u64 = a
                        .next()
                        .ok_or("missing size_bytes")?
                        .parse()
                        .map_err(|_| "bad size")?;
                    let n: u32 = a
                        .next()
                        .ok_or("missing num_inodes")?
                        .parse()
                        .map_err(|_| "bad num_inodes")?;
                    state = Some(Fs::mkfs(path, size, n).map_err(|e| e.to_string())?);
                    println!("mkfs ok");
                    Ok(())
                }
                "mount" => {
                    state = Some(Fs::mount(rest).map_err(|e| e.to_string())?);
                    let sb = state.as_ref().unwrap().sb();
                    println!(
                        "mounted: blocks={} inodes={} block_size={}",
                        sb.total_blocks, sb.num_inodes, sb.block_size
                    );
                    Ok(())
                }
                _ => {
                    let fs = state.as_mut().ok_or("no FS mounted; use mkfs or mount")?;
                    dispatch(fs, cmd, rest)
                }
            }
        })();

        if let Err(e) = result {
            println!("error: {}", e);
        }
    }
}

fn args(rest: &str) -> Vec<&str> {
    rest.split_whitespace().collect()
}

fn dispatch(fs: &mut Fs, cmd: &str, rest: &str) -> Result<(), String> {
    match cmd {
        "ls" => {
            for (n, name) in fs.ls().map_err(|e| e.to_string())? {
                println!("{}\t{}", n, name);
            }
            Ok(())
        }
        "stat" => {
            let a = args(rest);
            let name = a.first().ok_or("usage: stat <name>")?;
            let (n, ino) = fs.stat(name).map_err(|e| e.to_string())?;
            let typ = match ino.itype {
                T_REG => "regular",
                T_DIR => "directory",
                T_FREE => "free",
                _ => "?",
            };
            println!(
                "inode={} type={} nlink={} size={}",
                n, typ, ino.nlink, ino.size
            );
            print!("direct=[");
            for (i, b) in ino.direct.iter().enumerate() {
                if i > 0 {
                    print!(", ");
                }
                print!("{}", b);
            }
            println!("]");
            println!("indirect={}", ino.indirect);
            Ok(())
        }
        "create" => {
            let a = args(rest);
            let name = a.first().ok_or("usage: create <name>")?;
            let n = fs.create(name).map_err(|e| e.to_string())?;
            println!("created inode={}", n);
            Ok(())
        }
        "open" => {
            let a = args(rest);
            let name = a.first().ok_or("usage: open <name>")?;
            let fd = fs.open(name).map_err(|e| e.to_string())?;
            println!("fd={}", fd);
            Ok(())
        }
        "close" => {
            let a = args(rest);
            let fd: usize = a
                .first()
                .ok_or("usage: close <fd>")?
                .parse()
                .map_err(|_| "bad fd")?;
            fs.close(fd).map_err(|e| e.to_string())?;
            println!("closed");
            Ok(())
        }
        "seek" => {
            let a = args(rest);
            let fd: usize = a
                .first()
                .ok_or("usage: seek <fd> <offset>")?
                .parse()
                .map_err(|_| "bad fd")?;
            let off: u64 = a
                .get(1)
                .ok_or("missing offset")?
                .parse()
                .map_err(|_| "bad offset")?;
            fs.seek(fd, off).map_err(|e| e.to_string())?;
            println!("seek ok");
            Ok(())
        }
        "read" => {
            let a = args(rest);
            let fd: usize = a
                .first()
                .ok_or("usage: read <fd> <size>")?
                .parse()
                .map_err(|_| "bad fd")?;
            let size: usize = a
                .get(1)
                .ok_or("missing size")?
                .parse()
                .map_err(|_| "bad size")?;
            let data = fs.read(fd, size).map_err(|e| e.to_string())?;
            println!("read {} bytes", data.len());
            let mut s = String::new();
            for &b in &data {
                if (0x20..0x7f).contains(&b) || b == b'\n' || b == b'\t' {
                    s.push(b as char);
                } else {
                    s.push_str(&format!("\\x{:02x}", b));
                }
            }
            println!("{}", s);
            Ok(())
        }
        "write" => {
            let (fd_str, data) = rest
                .split_once(char::is_whitespace)
                .ok_or("usage: write <fd> <data>")?;
            let fd: usize = fd_str.parse().map_err(|_| "bad fd")?;
            fs.write(fd, data.as_bytes()).map_err(|e| e.to_string())?;
            println!("wrote {} bytes", data.len());
            Ok(())
        }
        "writehex" => {
            let (fd_str, hex) = rest
                .split_once(char::is_whitespace)
                .ok_or("usage: writehex <fd> <hex>")?;
            let fd: usize = fd_str.parse().map_err(|_| "bad fd")?;
            let bytes = decode_hex(hex.trim())?;
            fs.write(fd, &bytes).map_err(|e| e.to_string())?;
            println!("wrote {} bytes", bytes.len());
            Ok(())
        }
        "writezero" => {
            let a = args(rest);
            let fd: usize = a
                .first()
                .ok_or("usage: writezero <fd> <count>")?
                .parse()
                .map_err(|_| "bad fd")?;
            let count: usize = a
                .get(1)
                .ok_or("missing count")?
                .parse()
                .map_err(|_| "bad count")?;
            let zeros = vec![0u8; count];
            fs.write(fd, &zeros).map_err(|e| e.to_string())?;
            println!("wrote {} zero bytes", count);
            Ok(())
        }
        "link" => {
            let a = args(rest);
            let n1 = a.first().ok_or("usage: link <name1> <name2>")?;
            let n2 = a.get(1).ok_or("missing name2")?;
            fs.link(n1, n2).map_err(|e| e.to_string())?;
            println!("linked");
            Ok(())
        }
        "unlink" => {
            let a = args(rest);
            let name = a.first().ok_or("usage: unlink <name>")?;
            fs.unlink(name).map_err(|e| e.to_string())?;
            println!("unlinked");
            Ok(())
        }
        "truncate" => {
            let a = args(rest);
            let name = a.first().ok_or("usage: truncate <name> <size>")?;
            let size: u32 = a
                .get(1)
                .ok_or("missing size")?
                .parse()
                .map_err(|_| "bad size")?;
            fs.truncate(name, size).map_err(|e| e.to_string())?;
            println!("truncated");
            Ok(())
        }
        "df" => {
            let used = fs.count_used_blocks().map_err(|e| e.to_string())?;
            let sb = fs.sb();
            println!(
                "used={} total={} free={}",
                used,
                sb.total_blocks,
                sb.total_blocks - used
            );
            Ok(())
        }
        _ => Err(format!("unknown command: {}", cmd)),
    }
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    if s.len() % 2 != 0 {
        return Err("hex must have even length".into());
    }
    let mut out = Vec::with_capacity(s.len() / 2);
    let bytes = s.as_bytes();
    for i in (0..bytes.len()).step_by(2) {
        let hi = hex_digit(bytes[i])?;
        let lo = hex_digit(bytes[i + 1])?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn hex_digit(b: u8) -> Result<u8, String> {
    match b {
        b'0'..=b'9' => Ok(b - b'0'),
        b'a'..=b'f' => Ok(b - b'a' + 10),
        b'A'..=b'F' => Ok(b - b'A' + 10),
        _ => Err(format!("bad hex digit: {}", b as char)),
    }
}
