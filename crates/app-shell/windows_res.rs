use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;
const LANG_EN_US: u16 = 0x0409;

fn channel_label(version: &str) -> &'static str {
    if version.contains("-nightly.") {
        "Nightly"
    } else {
        "Alpha"
    }
}

fn parse_numeric_version(version: &str) -> ([u16; 4], bool) {
    let prerelease = version.contains('-');
    let core = version.split(['-', '+']).next().unwrap_or("");
    let mut parts = [0_u16; 4];
    for (slot, token) in parts.iter_mut().zip(core.split('.')) {
        *slot = token.parse::<u16>().unwrap_or(0);
    }
    (parts, prerelease)
}

fn align4(buf: &mut Vec<u8>) {
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

fn push_utf16_nul(buf: &mut Vec<u8>, text: &str) {
    for unit in text.encode_utf16() {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0_u16.to_le_bytes());
}

fn res_header(data_size: u32, res_type: u16, res_id: u16, lang: u16, memory_flags: u16) -> [u8; 32] {
    let mut out = [0_u8; 32];
    out[0..4].copy_from_slice(&data_size.to_le_bytes());
    out[4..8].copy_from_slice(&32_u32.to_le_bytes());
    out[8..10].copy_from_slice(&0xFFFF_u16.to_le_bytes());
    out[10..12].copy_from_slice(&res_type.to_le_bytes());
    out[12..14].copy_from_slice(&0xFFFF_u16.to_le_bytes());
    out[14..16].copy_from_slice(&res_id.to_le_bytes());
    out[16..20].copy_from_slice(&0_u32.to_le_bytes());
    out[20..22].copy_from_slice(&memory_flags.to_le_bytes());
    out[22..24].copy_from_slice(&lang.to_le_bytes());
    out[24..28].copy_from_slice(&0_u32.to_le_bytes());
    out[28..32].copy_from_slice(&0_u32.to_le_bytes());
    out
}

fn append_resource(buf: &mut Vec<u8>, res_type: u16, res_id: u16, data: &[u8]) {
    let len = u32::try_from(data.len()).expect("resource fits in u32");
    buf.extend_from_slice(&res_header(len, res_type, res_id, LANG_EN_US, 0x1030));
    buf.extend_from_slice(data);
    align4(buf);
}

fn parse_ico(bytes: &[u8]) -> (Vec<u8>, Vec<Vec<u8>>) {
    assert!(bytes.len() >= 6, "ico header truncated");
    let reserved = u16::from_le_bytes([bytes[0], bytes[1]]);
    let kind = u16::from_le_bytes([bytes[2], bytes[3]]);
    let count = u16::from_le_bytes([bytes[4], bytes[5]]);
    assert!(reserved == 0 && kind == 1 && count > 0, "invalid ico header");
    let dir_end = 6 + usize::from(count) * 16;
    assert!(bytes.len() >= dir_end, "ico directory truncated");

    let mut group = Vec::with_capacity(6 + usize::from(count) * 14);
    group.extend_from_slice(&0_u16.to_le_bytes());
    group.extend_from_slice(&1_u16.to_le_bytes());
    group.extend_from_slice(&count.to_le_bytes());

    let mut images = Vec::with_capacity(usize::from(count));
    for index in 0..usize::from(count) {
        let entry = &bytes[6 + index * 16..6 + (index + 1) * 16];
        let planes = u16::from_le_bytes([entry[4], entry[5]]).max(1);
        let bit_count = u16::from_le_bytes([entry[6], entry[7]]);
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]);
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]);
        let start = usize::try_from(offset).expect("ico offset fits in usize");
        let end = start + usize::try_from(size).expect("ico size fits in usize");
        assert!(end <= bytes.len(), "ico frame out of bounds");

        let icon_id = u16::try_from(index + 1).expect("icon id fits in u16");
        group.extend_from_slice(&entry[0..4]);
        group.extend_from_slice(&planes.to_le_bytes());
        group.extend_from_slice(&bit_count.to_le_bytes());
        group.extend_from_slice(&size.to_le_bytes());
        group.extend_from_slice(&icon_id.to_le_bytes());
        images.push(bytes[start..end].to_vec());
    }
    (group, images)
}

fn version_block(key: &str, value_type: u16, value_len: u16, value: &[u8], children: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&0_u16.to_le_bytes());
    out.extend_from_slice(&value_len.to_le_bytes());
    out.extend_from_slice(&value_type.to_le_bytes());
    push_utf16_nul(&mut out, key);
    align4(&mut out);
    out.extend_from_slice(value);
    for child in children {
        align4(&mut out);
        out.extend_from_slice(child);
    }
    let total = u16::try_from(out.len()).expect("version block fits in u16");
    out[0..2].copy_from_slice(&total.to_le_bytes());
    out
}

fn version_string(key: &str, value: &str) -> Vec<u8> {
    let mut encoded = Vec::new();
    push_utf16_nul(&mut encoded, value);
    let wchars = u16::try_from(encoded.len() / 2).expect("version string fits in u16");
    version_block(key, 1, wchars, &encoded, &[])
}

fn build_version_info(version: &str, product_name: &str, file_name: &str, description: &str) -> Vec<u8> {
    let ([major, minor, patch, build], prerelease) = parse_numeric_version(version);
    let ms = (u32::from(major) << 16) | u32::from(minor);
    let ls = (u32::from(patch) << 16) | u32::from(build);
    let flags: u32 = if prerelease { 0x2 } else { 0x0 };

    let mut fixed = Vec::with_capacity(52);
    for word in [
        0xFEEF_04BD_u32,
        0x0001_0000_u32,
        ms,
        ls,
        ms,
        ls,
        0x0000_003F_u32,
        flags,
        0x0004_0004_u32,
        0x0000_0001_u32,
        0_u32,
        0_u32,
        0_u32,
    ] {
        fixed.extend_from_slice(&word.to_le_bytes());
    }

    let entries = vec![
        version_string("CompanyName", "BattlePlan"),
        version_string("FileDescription", description),
        version_string("FileVersion", version),
        version_string("InternalName", file_name),
        version_string("LegalCopyright", "Copyright (c) BattlePlan contributors"),
        version_string("OriginalFilename", file_name),
        version_string("ProductName", product_name),
        version_string("ProductVersion", version),
    ];
    let string_table = version_block("040904b0", 1, 0, &[], &entries);
    let string_file_info = version_block("StringFileInfo", 1, 0, &[], &[string_table]);

    let mut translation = Vec::with_capacity(4);
    translation.extend_from_slice(&LANG_EN_US.to_le_bytes());
    translation.extend_from_slice(&0x04B0_u16.to_le_bytes());
    let var = version_block("Translation", 0, 4, &translation, &[]);
    let var_file_info = version_block("VarFileInfo", 1, 0, &[], &[var]);

    version_block("VS_VERSION_INFO", 0, 52, &fixed, &[string_file_info, var_file_info])
}

fn build_res(manifest: Option<&[u8]>, icon: &[u8], (version, channel): (&str, &str), file_name: &str, description: &str) -> Vec<u8> {
    let mut res = Vec::new();
    res.extend_from_slice(&res_header(0, 0, 0, 0, 0));

    let (group, images) = parse_ico(icon);
    for (index, image) in images.iter().enumerate() {
        let icon_id = u16::try_from(index + 1).expect("icon id fits in u16");
        append_resource(&mut res, RT_ICON, icon_id, image);
    }
    append_resource(&mut res, RT_GROUP_ICON, 1, &group);

    let product_name = format!("BattlePlan ({channel})");
    let version_info = build_version_info(version, &product_name, file_name, description);
    append_resource(&mut res, RT_VERSION, 1, &version_info);
    if let Some(manifest) = manifest {
        append_resource(&mut res, RT_MANIFEST, 1, manifest);
    }
    res
}

fn repo_file(manifest_dir: &Path, relative: &str) -> PathBuf {
    let path = manifest_dir.join(relative);
    println!("cargo:rerun-if-changed={}", path.display());
    path
}

pub fn emit(bin: &str, description: &str, dev: bool) {
    println!("cargo:rerun-if-env-changed=BATTLEPLAN_VERSION");
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let manifest_path = repo_file(&manifest_dir, "../engine-heap/segment-heap.manifest");
    let alpha_icon_path = repo_file(&manifest_dir, "../../packaging/windows/assets/icon.ico");
    let nightly_icon_path = repo_file(&manifest_dir, "../../packaging/windows/assets/nightly.ico");
    let dev_icon_path = repo_file(&manifest_dir, "../../packaging/windows/assets/dev.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows")
        || env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc")
    {
        return;
    }

    let version = env::var("BATTLEPLAN_VERSION")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION"));
    let channel = if dev { "Dev" } else { channel_label(&version) };
    let icon_path = match channel {
        "Dev" => &dev_icon_path,
        "Nightly" => &nightly_icon_path,
        _ => &alpha_icon_path,
    };
    let manifest = (!dev).then(|| fs::read(&manifest_path).expect("read segment-heap.manifest"));
    let icon = fs::read(icon_path).expect("read Windows icon");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_path = out_dir.join(format!("{bin}.res"));
    fs::write(&res_path, build_res(manifest.as_deref(), &icon, (&version, channel), &format!("{bin}.exe"), description))
        .expect("write the program's resources");
    println!("cargo:rustc-link-arg-bin={bin}={}", res_path.display());
}
