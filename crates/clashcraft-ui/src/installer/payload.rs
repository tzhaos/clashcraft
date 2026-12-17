//! Self-contained PE overlay direct-EXE payload packer (`CCSETUP2`), SHA-256 verifier,
//! atomic multi-binary extractor (`clashcraft.exe` + built-in `mihomo.exe`), and clean uninstaller
//! stub stripper (`#![forbid(unsafe_code)]`).
//!
//! Overlay trailer layout appended to `clashcraft-setup.exe` (`48` bytes total footer):
//! `[Deflate ZIP bytes: N] + [SHA-256 digest: 32 bytes] + [N as u64 LE: 8 bytes] + [b"CCSETUP2": 8 bytes]`

use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use clashcraft_core::write_atomic_bytes;
use sha2::{Digest, Sha256};
use zip::CompressionMethod;
use zip::write::SimpleFileOptions;

pub const SETUP_OVERLAY_MAGIC: &[u8; 8] = b"CCSETUP2";
const FOOTER_LEN: u64 = 48;
const MAX_EMBEDDED_PAYLOAD_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACTED_EXE_BYTES: usize = 256 * 1024 * 1024;
pub const UNINSTALLER_EXE_NAME: &str = "ClashCraft-Uninstall.exe";

/// Discovered direct-EXE installation payload backing `ClashCraft-Setup.exe`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetupPayloadSource {
    EmbeddedOverlay {
        exe_path: PathBuf,
        offset: u64,
        len: u64,
        sha256: [u8; 32],
    },
    ExternalFile(PathBuf),
}

/// Packs `stub_exe` + Deflate-compressed `payload_path` (`clashcraft.exe` or `.zip`) + optional
/// built-in `mihomo_exe` sidecar + 48-byte SHA-256 verified `CCSETUP2` trailer into `out_setup_exe`.
pub fn pack_embedded_setup_exe(
    stub_exe: &Path,
    payload_path: &Path,
    mihomo_exe: Option<&Path>,
    out_setup_exe: &Path,
) -> Result<u64, String> {
    let stub_bytes = fs::read(stub_exe)
        .map_err(|e| format!("Failed to read setup stub {}: {e}", stub_exe.display()))?;
    let clean_stub_len = inspect_overlay_bounds_in_slice(&stub_bytes)
        .map_or(stub_bytes.len(), |(offset, _)| offset);
    let clean_stub = &stub_bytes[..clean_stub_len];

    let raw_payload = fs::read(payload_path)
        .map_err(|e| format!("Failed to read payload {}: {e}", payload_path.display()))?;
    if raw_payload.is_empty() {
        return Err("Installer payload cannot be empty".to_owned());
    }

    let mihomo_bytes = match mihomo_exe {
        Some(p) => {
            let b = fs::read(p)
                .map_err(|e| format!("Failed to read bundled mihomo.exe {}: {e}", p.display()))?;
            if b.is_empty() {
                return Err(format!("Bundled mihomo.exe is empty: {}", p.display()));
            }
            Some(b)
        }
        None => None,
    };

    let zip_bytes = if mihomo_bytes.is_none() && is_zip_stream_with_exe(&raw_payload) {
        raw_payload
    } else {
        compress_bundle_to_zip_bytes(&raw_payload, mihomo_bytes.as_deref())?
    };

    let zip_len =
        u64::try_from(zip_bytes.len()).map_err(|_| "Compressed payload size overflow".to_owned())?;
    if zip_len > MAX_EMBEDDED_PAYLOAD_BYTES {
        return Err("Compressed payload exceeds 512 MB safety limit".to_owned());
    }

    let digest = Sha256::digest(&zip_bytes);
    let mut combined = Vec::with_capacity(clean_stub.len() + zip_bytes.len() + 48);
    combined.extend_from_slice(clean_stub);
    combined.extend_from_slice(&zip_bytes);
    combined.extend_from_slice(&digest);
    combined.extend_from_slice(&zip_len.to_le_bytes());
    combined.extend_from_slice(SETUP_OVERLAY_MAGIC);

    let total_len = u64::try_from(combined.len()).unwrap_or(0);
    if let Some(parent) = out_setup_exe.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create output directory {}: {e}", parent.display()))?;
    }
    write_atomic_bytes(out_setup_exe, &combined)
        .map_err(|e| format!("Failed to write bundled setup {}: {e}", out_setup_exe.display()))?;
    Ok(total_len)
}

fn compress_bundle_to_zip_bytes(
    clashcraft_exe_bytes: &[u8],
    mihomo_exe_bytes: Option<&[u8]>,
) -> Result<Vec<u8>, String> {
    let est = clashcraft_exe_bytes.len() / 2 + mihomo_exe_bytes.map_or(0, |b| b.len() / 2);
    let cursor = Cursor::new(Vec::with_capacity(est));
    let mut writer = zip::ZipWriter::new(cursor);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(9));

    writer
        .start_file("clashcraft.exe", opts)
        .map_err(|e| format!("Failed to start clashcraft.exe payload entry: {e}"))?;
    writer
        .write_all(clashcraft_exe_bytes)
        .map_err(|e| format!("Failed to compress clashcraft.exe payload: {e}"))?;

    if let Some(core_bytes) = mihomo_exe_bytes {
        writer
            .start_file("mihomo.exe", opts)
            .map_err(|e| format!("Failed to start mihomo.exe payload entry: {e}"))?;
        writer
            .write_all(core_bytes)
            .map_err(|e| format!("Failed to compress mihomo.exe payload: {e}"))?;
    }

    let finished = writer
        .finish()
        .map_err(|e| format!("Failed to finalize compressed payload: {e}"))?;
    Ok(finished.into_inner())
}

fn is_zip_stream_with_exe(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"PK\x03\x04") {
        return false;
    }
    let Ok(mut archive) = zip::ZipArchive::new(Cursor::new(bytes)) else {
        return false;
    };
    for idx in 0..archive.len() {
        if let Ok(entry) = archive.by_index(idx)
            && !entry.is_dir()
            && let Ok(name) = entry.name()
            && name.to_ascii_lowercase().ends_with(".exe")
        {
            return true;
        }
    }
    false
}

/// Extracts all bundled `.exe` binaries (`clashcraft.exe` and `mihomo.exe`) from `zip_bytes`
/// atomically into `target_dir`.
fn extract_bundle_exes_to_dir(zip_bytes: &[u8], target_dir: &Path) -> Result<(PathBuf, u64), String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| format!("Corrupt embedded archive stream: {e}"))?;
    fs::create_dir_all(target_dir).map_err(|e| {
        format!(
            "Failed to create installation folder {}: {e}",
            target_dir.display()
        )
    })?;

    let mut total_bytes = 0u64;
    let mut main_exe_written = false;

    for idx in 0..archive.len() {
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("Failed to inspect payload entry {idx}: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let Ok(raw_name) = entry.name() else {
            continue;
        };
        let Some(leaf) = Path::new(&*raw_name).file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let low = leaf.to_ascii_lowercase();
        let canonical_leaf = match low.as_str() {
            "clashcraft.exe" => {
                main_exe_written = true;
                "clashcraft.exe"
            }
            "mihomo.exe" => "mihomo.exe",
            "geoip.metadb" => "geoip.metadb",
            "geosite.dat" => "geosite.dat",
            "country.mmdb" => "country.mmdb",
            "geoip.dat" => "geoip.dat",
            _ if low.ends_with(".exe") && low.contains("mihomo") => "mihomo.exe",
            _ => continue,
        };

        let cap = usize::try_from(entry.size())
            .unwrap_or(16 * 1024 * 1024)
            .min(MAX_EXTRACTED_EXE_BYTES);
        let mut out = Vec::with_capacity(cap);
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("Failed to decompress {canonical_leaf}: {e}"))?;
            if n == 0 {
                break;
            }
            if out.len().saturating_add(n) > MAX_EXTRACTED_EXE_BYTES {
                return Err(format!("{canonical_leaf} exceeds 256 MB safety bound"));
            }
            out.extend_from_slice(&buf[..n]);
        }
        if out.is_empty() {
            return Err(format!("Extracted {canonical_leaf} payload is empty"));
        }
        total_bytes = total_bytes.saturating_add(u64::try_from(out.len()).unwrap_or(0));
        let dest = target_dir.join(canonical_leaf);
        write_atomic_bytes(&dest, &out)
            .map_err(|e| format!("Failed to write {}: {e}", dest.display()))?;
    }

    if !main_exe_written {
        return Err("Embedded payload did not contain clashcraft.exe".to_owned());
    }
    Ok((target_dir.join("clashcraft.exe"), total_bytes))
}

fn inspect_overlay_bounds_in_slice(bytes: &[u8]) -> Option<(usize, usize)> {
    if bytes.len() < 48 {
        return None;
    }
    let footer_start = bytes.len() - 48;
    let magic = &bytes[bytes.len() - 8..];
    if magic != SETUP_OVERLAY_MAGIC {
        return None;
    }
    let mut len_buf = [0u8; 8];
    len_buf.copy_from_slice(&bytes[bytes.len() - 16..bytes.len() - 8]);
    let payload_len = usize::try_from(u64::from_le_bytes(len_buf)).ok()?;
    if payload_len == 0 || payload_len > footer_start {
        return None;
    }
    Some((footer_start - payload_len, payload_len))
}

/// Probes `exe_path` for an embedded `CCSETUP2` direct-EXE overlay without reading the full binary.
pub fn probe_embedded_overlay(exe_path: &Path) -> Result<Option<SetupPayloadSource>, String> {
    let mut file = File::open(exe_path)
        .map_err(|e| format!("Failed to open executable {}: {e}", exe_path.display()))?;
    let total_len = file
        .metadata()
        .map_err(|e| format!("Failed to stat {}: {e}", exe_path.display()))?
        .len();
    if total_len <= FOOTER_LEN {
        return Ok(None);
    }

    file.seek(SeekFrom::End(-(FOOTER_LEN as i64)))
        .map_err(|e| format!("Seek footer failed: {e}"))?;
    let mut footer = [0u8; 48];
    file.read_exact(&mut footer)
        .map_err(|e| format!("Read footer failed: {e}"))?;

    if &footer[40..48] != SETUP_OVERLAY_MAGIC {
        return Ok(None);
    }

    let mut sha256 = [0u8; 32];
    sha256.copy_from_slice(&footer[0..32]);
    let mut len_bytes = [0u8; 8];
    len_bytes.copy_from_slice(&footer[32..40]);
    let payload_len = u64::from_le_bytes(len_bytes);
    if payload_len == 0 || payload_len > MAX_EMBEDDED_PAYLOAD_BYTES {
        return Err("Invalid embedded setup payload length".to_owned());
    }
    let payload_end = total_len - FOOTER_LEN;
    if payload_len > payload_end {
        return Err("Corrupt embedded setup trailer offset".to_owned());
    }
    let offset = payload_end - payload_len;
    Ok(Some(SetupPayloadSource::EmbeddedOverlay {
        exe_path: exe_path.to_path_buf(),
        offset,
        len: payload_len,
        sha256,
    }))
}

/// Resolves the direct-EXE payload source from explicit CLI path, embedded `CCSETUP2` PE overlay,
/// or adjacent portable `.zip` / `clashcraft.exe` sidecar.
pub fn resolve_setup_payload(explicit_payload: Option<&Path>) -> Result<SetupPayloadSource, String> {
    if let Some(p) = explicit_payload {
        if p.is_file() {
            return Ok(SetupPayloadSource::ExternalFile(p.to_path_buf()));
        }
        return Err(format!("Specified setup payload not found: {}", p.display()));
    }

    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(embedded) = probe_embedded_overlay(&cur_exe)? {
            return Ok(embedded);
        }
        if let Some(dir) = cur_exe.parent() {
            for candidate in [
                "ClashCraft-windows-x64-portable.zip",
                "ClashCraft-windows-arm64-portable.zip",
                "clashcraft.exe",
            ] {
                let sidecar = dir.join(candidate);
                if sidecar.is_file() && sidecar != cur_exe {
                    return Ok(SetupPayloadSource::ExternalFile(sidecar));
                }
            }
        }
    }

    Err(crate::i18n::tr("Embedded installer payload not found in setup executable.").to_owned())
}

/// Verifies SHA-256 integrity of `source` and atomically deploys `clashcraft.exe` (plus bundled
/// `mihomo.exe`) into `<target_dir>\`. Returns `(installed_exe_path, total_uncompressed_bytes)`.
pub fn deploy_verified_exe_to_dir(
    source: &SetupPayloadSource,
    target_dir: &Path,
) -> Result<(PathBuf, u64), String> {
    match source {
        SetupPayloadSource::ExternalFile(path) => {
            let raw = fs::read(path)
                .map_err(|e| format!("Failed to read payload {}: {e}", path.display()))?;
            if raw.is_empty() {
                return Err(format!("Payload file is empty: {}", path.display()));
            }
            if is_zip_stream_with_exe(&raw) {
                extract_bundle_exes_to_dir(&raw, target_dir)
            } else {
                fs::create_dir_all(target_dir).map_err(|e| {
                    format!(
                        "Failed to create installation folder {}: {e}",
                        target_dir.display()
                    )
                })?;
                let target_exe = target_dir.join("clashcraft.exe");
                let mut total = u64::try_from(raw.len()).unwrap_or(0);
                write_atomic_bytes(&target_exe, &raw)
                    .map_err(|e| format!("Failed to write {}: {e}", target_exe.display()))?;
                if let Some(src_dir) = path.parent() {
                    for asset in [
                        "mihomo.exe",
                        "geoip.metadb",
                        "geosite.dat",
                        "country.mmdb",
                        "geoip.dat",
                    ] {
                        let sidecar = src_dir.join(asset);
                        if sidecar.is_file()
                            && let Ok(asset_bytes) = fs::read(&sidecar)
                        {
                            total =
                                total.saturating_add(u64::try_from(asset_bytes.len()).unwrap_or(0));
                            let dest_asset = target_dir.join(asset);
                            write_atomic_bytes(&dest_asset, &asset_bytes).map_err(|e| {
                                format!("Failed to write {}: {e}", dest_asset.display())
                            })?;
                        }
                    }
                }
                Ok((target_exe, total))
            }
        }
        SetupPayloadSource::EmbeddedOverlay {
            exe_path,
            offset,
            len,
            sha256,
        } => {
            let byte_len =
                usize::try_from(*len).map_err(|_| "Payload size overflow".to_owned())?;
            let mut file = File::open(exe_path)
                .map_err(|e| format!("Failed to open setup binary {}: {e}", exe_path.display()))?;
            file.seek(SeekFrom::Start(*offset))
                .map_err(|e| format!("Failed to seek embedded payload: {e}"))?;
            let mut buf = vec![0u8; byte_len];
            file.read_exact(&mut buf)
                .map_err(|e| format!("Failed to read embedded payload bytes: {e}"))?;

            let actual: [u8; 32] = Sha256::digest(&buf).into();
            if &actual != sha256 {
                return Err(
                    crate::i18n::tr("Setup package integrity check (SHA-256) failed.").to_owned(),
                );
            }
            extract_bundle_exes_to_dir(&buf, target_dir)
        }
    }
}

/// Extracts the clean Setup GUI stub from `setup_exe` (stripping any embedded payload overlay)
/// and writes it atomically to `<target_dir>\ClashCraft-Uninstall.exe`.
pub fn deploy_clean_uninstaller_stub(
    setup_exe: &Path,
    target_dir: &Path,
) -> Result<PathBuf, String> {
    let raw = fs::read(setup_exe)
        .map_err(|e| format!("Failed to read setup binary {}: {e}", setup_exe.display()))?;
    let clean_len =
        inspect_overlay_bounds_in_slice(&raw).map_or(raw.len(), |(offset, _)| offset);
    let clean_stub = &raw[..clean_len];
    fs::create_dir_all(target_dir).map_err(|e| {
        format!(
            "Failed to create installation folder {}: {e}",
            target_dir.display()
        )
    })?;
    let uninst_path = target_dir.join(UNINSTALLER_EXE_NAME);
    if setup_exe
        .to_string_lossy()
        .eq_ignore_ascii_case(&uninst_path.to_string_lossy())
    {
        return Ok(uninst_path);
    }
    write_atomic_bytes(&uninst_path, clean_stub)
        .map_err(|e| format!("Failed to write {}: {e}", uninst_path.display()))?;
    Ok(uninst_path)
}

/// Normalizes an installation directory (`D:` or `D:\` -> `D:\ClashCraft`).
#[must_use]
pub fn normalize_install_target_dir(raw: &str) -> PathBuf {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return PathBuf::new();
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return PathBuf::from(format!("{trimmed}\\ClashCraft"));
    }
    let stripped = trimmed.trim_end_matches(['\\', '/']);
    if stripped.is_empty() {
        return PathBuf::from(trimmed).join("ClashCraft");
    }
    let sb = stripped.as_bytes();
    if sb.len() == 2 && sb[0].is_ascii_alphabetic() && sb[1] == b':' {
        return PathBuf::from(format!("{stripped}\\ClashCraft"));
    }
    let candidate = PathBuf::from(stripped);
    if candidate.file_name().is_none() {
        candidate.join("ClashCraft")
    } else {
        candidate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_probe_and_deploy_roundtrip_deploys_clashcraft_and_bundled_mihomo() {
        let tmp = tempfile::tempdir().ok();
        assert!(tmp.is_some());
        let Some(tmp) = tmp else { return };
        let stub = tmp.path().join("stub.exe");
        let payload = tmp.path().join("clashcraft.exe");
        let mihomo = tmp.path().join("mihomo.exe");
        let bundled = tmp.path().join("ClashCraft-Setup.exe");
        let dest = tmp.path().join("installed");

        assert!(fs::write(&stub, b"MZ-STUB-BINARY-HEADER").is_ok());
        assert!(fs::write(&payload, b"MZ-CLASHCRAFT-MAIN-PAYLOAD-123456").is_ok());
        assert!(fs::write(&mihomo, b"MZ-MIHOMO-META-BUILT-IN-KERNEL-987654").is_ok());

        let packed_len = pack_embedded_setup_exe(&stub, &payload, Some(&mihomo), &bundled);
        assert!(packed_len.is_ok());

        let probed = probe_embedded_overlay(&bundled).ok().flatten();
        assert!(probed.is_some());
        let Some(source) = probed else { return };

        let deployed = deploy_verified_exe_to_dir(&source, &dest);
        assert!(deployed.is_ok());
        let installed_bytes = fs::read(dest.join("clashcraft.exe")).unwrap_or_default();
        assert_eq!(installed_bytes, b"MZ-CLASHCRAFT-MAIN-PAYLOAD-123456");
        let core_bytes = fs::read(dest.join("mihomo.exe")).unwrap_or_default();
        assert_eq!(core_bytes, b"MZ-MIHOMO-META-BUILT-IN-KERNEL-987654");

        let uninst = deploy_clean_uninstaller_stub(&bundled, &dest);
        assert!(uninst.is_ok());
        let stub_out = fs::read(dest.join(UNINSTALLER_EXE_NAME)).unwrap_or_default();
        assert_eq!(stub_out, b"MZ-STUB-BINARY-HEADER");
    }

    #[test]
    fn normalize_install_dir_handles_drive_roots() {
        assert_eq!(
            normalize_install_target_dir("D:"),
            PathBuf::from(r"D:\ClashCraft")
        );
        assert_eq!(
            normalize_install_target_dir(r"D:\"),
            PathBuf::from(r"D:\ClashCraft")
        );
        assert_eq!(
            normalize_install_target_dir(r"C:\Apps\ClashCraft\"),
            PathBuf::from(r"C:\Apps\ClashCraft")
        );
    }
}
