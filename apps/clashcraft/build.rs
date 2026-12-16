//! Pure-Rust Windows `.ico` -> `.res` resource embedder for `clashcraft.exe` and `clashcraft-setup.exe`.

#![forbid(unsafe_code)]

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const APP_ICO_REL_PATH: &str = "../../assets/app-icon/clashcraft.ico";
const TRAY_IDLE_ICO_REL_PATH: &str = "../../assets/app-icon/tray_idle.ico";
const TRAY_SYSPROXY_ICO_REL_PATH: &str = "../../assets/app-icon/tray_sysproxy.ico";
const TRAY_TUN_ICO_REL_PATH: &str = "../../assets/app-icon/tray_tun.ico";
const TRAY_DUAL_ICO_REL_PATH: &str = "../../assets/app-icon/tray_dual.ico";

const ALL_ICON_GROUPS: &[(u16, &str)] = &[
    (1, APP_ICO_REL_PATH),
    (2, TRAY_IDLE_ICO_REL_PATH),
    (3, TRAY_SYSPROXY_ICO_REL_PATH),
    (4, TRAY_TUN_ICO_REL_PATH),
    (5, TRAY_DUAL_ICO_REL_PATH),
];

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for &(_, rel) in ALL_ICON_GROUPS {
        println!("cargo:rerun-if-changed={rel}");
    }
    if env::var_os("CARGO_CFG_WINDOWS").is_none() {
        return Ok(());
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let mut app_groups = Vec::with_capacity(ALL_ICON_GROUPS.len());
    for &(group_id, rel) in ALL_ICON_GROUPS {
        app_groups.push((group_id, fs::read(manifest_dir.join(rel))?));
    }

    let out_dir = env::var("OUT_DIR")?;
    let app_res_path = Path::new(&out_dir).join("clashcraft.res");
    fs::write(&app_res_path, build_win32_res_from_icos(&app_groups)?)?;

    let setup_ico = fs::read(manifest_dir.join(APP_ICO_REL_PATH))?;
    let setup_res_path = Path::new(&out_dir).join("clashcraft-setup.res");
    fs::write(&setup_res_path, build_win32_res_from_icos(&[(1, setup_ico)])?)?;

    println!("cargo:rustc-link-arg-bin=clashcraft={}", app_res_path.display());
    println!(
        "cargo:rustc-link-arg-bin=clashcraft-setup={}",
        setup_res_path.display()
    );
    Ok(())
}

fn build_win32_res_from_icos(groups: &[(u16, Vec<u8>)]) -> Result<Vec<u8>, &'static str> {
    let total_cap: usize = groups.iter().map(|(_, b)| b.len() + 256).sum();
    let mut res = Vec::with_capacity(total_cap + 64);
    write_resource_entry(&mut res, 0, 0, &[], 0, 0);

    let mut next_icon_id: u16 = 1;

    for &(group_id, ref ico) in groups {
        if ico.len() < 6 {
            return Err("ICO header truncated");
        }
        let reserved = u16::from_le_bytes([ico[0], ico[1]]);
        let ico_type = u16::from_le_bytes([ico[2], ico[3]]);
        let count = u16::from_le_bytes([ico[4], ico[5]]);
        if reserved != 0 || ico_type != 1 || count == 0 {
            return Err("invalid ICO header");
        }

        let dir_end = 6usize + usize::from(count) * 16usize;
        if ico.len() < dir_end {
            return Err("ICO directory truncated");
        }

        let mut group_dir = Vec::with_capacity(6 + usize::from(count) * 14);
        group_dir.extend_from_slice(&0u16.to_le_bytes());
        group_dir.extend_from_slice(&1u16.to_le_bytes());
        group_dir.extend_from_slice(&count.to_le_bytes());

        for index in 0..usize::from(count) {
            let entry = &ico[6 + index * 16..6 + (index + 1) * 16];
            let bytes_in_res =
                u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
            let image_offset =
                u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
            let Some(image_end) = image_offset.checked_add(bytes_in_res) else {
                return Err("ICO entry offset overflow");
            };
            if image_end > ico.len() {
                return Err("ICO entry data out of bounds");
            }

            let icon_id = next_icon_id;
            next_icon_id = next_icon_id
                .checked_add(1)
                .ok_or("too many ICO images across groups")?;

            write_resource_entry(
                &mut res,
                RT_ICON,
                icon_id,
                &ico[image_offset..image_end],
                0x1030,
                0x0409,
            );

            group_dir.extend_from_slice(&entry[..12]);
            group_dir.extend_from_slice(&icon_id.to_le_bytes());
        }

        write_resource_entry(&mut res, RT_GROUP_ICON, group_id, &group_dir, 0x1030, 0x0409);
    }

    Ok(res)
}

fn write_resource_entry(
    out: &mut Vec<u8>,
    res_type: u16,
    res_id: u16,
    data: &[u8],
    mem_flags: u16,
    lang_id: u16,
) {
    let data_size = u32::try_from(data.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&data_size.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&mem_flags.to_le_bytes());
    out.extend_from_slice(&lang_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}
