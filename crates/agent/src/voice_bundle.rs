//! Extracts the voice runtime carried at the end of the Windows executable.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};

const MAGIC: &[u8; 16] = b"TEAM-LINK-VOICE1";
const FOOTER_LEN: u64 = 56;
pub const NO_WINDOW: u32 = 0x0800_0000;

pub fn system_tool(name: &str) -> io::Result<PathBuf> {
    let windows = std::env::var_os("SystemRoot").ok_or_else(|| io::Error::other("SystemRoot is unavailable"))?;
    Ok(PathBuf::from(windows).join("System32").join(name))
}

pub fn directory(configured: &Path) -> io::Result<PathBuf> {
    let mut exe = File::open(std::env::current_exe()?)?;
    let file_size = exe.metadata()?.len();
    if file_size < FOOTER_LEN {
        return Ok(configured.to_owned());
    }
    exe.seek(SeekFrom::End(-(FOOTER_LEN as i64)))?;
    let mut footer = [0; FOOTER_LEN as usize];
    exe.read_exact(&mut footer)?;
    if &footer[40..] != MAGIC {
        return Ok(configured.to_owned());
    }
    let size = u64::from_le_bytes(footer[..8].try_into().unwrap());
    let start = file_size.checked_sub(FOOTER_LEN).and_then(|end| end.checked_sub(size))
        .filter(|start| *start > 0 && size > 0 && size <= 512 * 1024 * 1024)
        .ok_or_else(|| io::Error::other("invalid bundled voice archive size"))?;
    let digest: [u8; 32] = footer[8..40].try_into().unwrap();
    let cache = PathBuf::from(std::env::var_os("LOCALAPPDATA")
        .ok_or_else(|| io::Error::other("LOCALAPPDATA is unavailable"))?)
        .join("CYBERSPYDE").join("Team Link").join("voice");
    fs::create_dir_all(&cache)?;
    let target = cache.join(digest.iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    if valid(&target) {
        return Ok(target);
    }

    let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let staging = cache.join(format!(".extract-{}-{nonce}", std::process::id()));
    fs::create_dir(&staging)?;
    let result = (|| {
        exe.seek(SeekFrom::Start(start))?;
        let mut sha = Sha256::new();
        let count = io::copy(&mut (&mut exe).take(size), &mut sha)?;
        let actual: [u8; 32] = sha.finalize().into();
        if count != size || actual != digest {
            return Err(io::Error::other("bundled voice checksum mismatch"));
        }
        exe.seek(SeekFrom::Start(start))?;
        let tar_path = system_tool("tar.exe")?;
        let mut tar = Command::new(tar_path)
            .args(["-xzf", "-", "-C"]).arg(&staging)
            .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null())
            .creation_flags(NO_WINDOW).spawn()?;
        let copied = (|| {
            let mut pipe = tar.stdin.take().expect("piped tar stdin");
            io::copy(&mut exe.take(size), &mut pipe)
        })();
        let exit = tar.wait()?;
        if copied? != size || !exit.success() || !valid(&staging) {
            return Err(io::Error::other("could not extract the bundled voice runtime"));
        }
        match fs::rename(&staging, &target) {
            Ok(()) => Ok(target),
            Err(_) if valid(&target) => Ok(target),
            Err(error) => Err(error),
        }
    })();
    if staging.exists() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

fn valid(dir: &Path) -> bool {
    ["node.exe", "speak.mjs", "model/onnx/model_quantized.onnx",
        "node_modules/kokoro-js/voices/bf_emma.bin", ".bundle-complete"]
        .iter().all(|path| dir.join(path).is_file())
}
