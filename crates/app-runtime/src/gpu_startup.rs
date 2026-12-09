use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

pub const CACHE_VERSION: u32 = 1;
pub const CACHE_FILE: &str = "gpu-startup.json";
pub const PIPELINE_CACHE_FILE: &str = "scene-pipeline-cache.bin";
const PIPELINE_MAGIC: &[u8; 8] = b"BPPCA001";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayAdapterEntry {
    pub subkey: String,
    pub driver_desc: String,
    pub matching_device_id: Option<String>,
    pub vulkan_driver_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    pub path: PathBuf,
    pub len: u64,
    pub mtime_ns: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheKey {
    pub version: u32,
    pub power_preference: String,
    pub display_fingerprint: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedVulkanIcd {
    pub key: CacheKey,
    pub vendor_id: u32,
    pub device_id: u32,
    pub adapter_name: String,
    pub manifest: FileStamp,
    pub library: FileStamp,
}

#[derive(Clone, Debug)]
pub enum PreparedGpu {
    Disabled,
    Cached {
        cache_path: PathBuf,
        expected_vendor: u32,
        expected_device: u32,
    },
    Cold {
        cache_path: PathBuf,
        key: CacheKey,
        entries: Vec<DisplayAdapterEntry>,
    },
}

pub fn power_preference_key() -> String {
    match wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::HighPerformance) {
        wgpu::PowerPreference::None => "none".to_owned(),
        wgpu::PowerPreference::LowPower => "low-power".to_owned(),
        wgpu::PowerPreference::HighPerformance => "high-performance".to_owned(),
    }
}

pub fn parse_pci_ven_dev(matching_device_id: &str) -> Option<(u32, u32)> {
    let lower = matching_device_id.to_ascii_lowercase();
    let parse_hex = |marker: &str| -> Option<u32> {
        let start = lower.find(marker)? + marker.len();
        let hex = lower.get(start..start + 4)?;
        u32::from_str_radix(hex, 16).ok()
    };
    Some((parse_hex("ven_")?, parse_hex("dev_")?))
}

pub fn parse_icd_library_path(manifest_path: &Path, json_bytes: &[u8]) -> Option<PathBuf> {
    let value: serde_json::Value = serde_json::from_slice(json_bytes).ok()?;
    let raw = value.get("ICD")?.get("library_path")?.as_str()?;
    if raw.is_empty() {
        return None;
    }
    let library = PathBuf::from(raw);
    if library.is_absolute() {
        Some(library)
    } else {
        Some(manifest_path.parent()?.join(library))
    }
}

pub fn display_fingerprint(entries: &[DisplayAdapterEntry], extra_drivers: &[String]) -> String {
    let mut sorted_entries: Vec<_> = entries.to_vec();
    sorted_entries.sort_by(|a, b| a.subkey.cmp(&b.subkey).then_with(|| a.driver_desc.cmp(&b.driver_desc)));
    let mut sorted_drivers: Vec<_> = extra_drivers.to_vec();
    sorted_drivers.sort();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"battleplan-gpu-display-v1");
    for entry in &sorted_entries {
        hasher.update(b"\x1e");
        hasher.update(entry.subkey.as_bytes());
        hasher.update(b"\x1f");
        hasher.update(entry.driver_desc.as_bytes());
        hasher.update(b"\x1f");
        if let Some(id) = &entry.matching_device_id {
            hasher.update(id.as_bytes());
        }
        hasher.update(b"\x1f");
        if let Some(vk) = &entry.vulkan_driver_name {
            hasher.update(vk.as_bytes());
        }
    }
    hasher.update(b"\x1d");
    for driver in &sorted_drivers {
        hasher.update(b"\x1f");
        hasher.update(driver.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

pub fn file_stamp(path: &Path) -> Option<FileStamp> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let mtime_ns = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some(FileStamp { path: path.to_path_buf(), len: meta.len(), mtime_ns })
}

pub fn validate_cached<'a>(
    cached: &'a CachedVulkanIcd,
    expected: &CacheKey,
    stat_fn: impl Fn(&Path) -> Option<FileStamp>,
) -> Option<&'a CachedVulkanIcd> {
    if cached.key.version != CACHE_VERSION || cached.key != *expected {
        return None;
    }
    if stat_fn(&cached.manifest.path).as_ref() != Some(&cached.manifest) {
        return None;
    }
    if stat_fn(&cached.library.path).as_ref() != Some(&cached.library) {
        return None;
    }
    Some(cached)
}

pub fn find_manifest_for_adapter(entries: &[DisplayAdapterEntry], vendor_id: u32, device_id: u32) -> Option<PathBuf> {
    entries.iter().find_map(|entry| {
        let id = entry.matching_device_id.as_deref()?;
        let (ven, dev) = parse_pci_ven_dev(id)?;
        if ven == vendor_id && dev == device_id {
            entry.vulkan_driver_name.as_deref().filter(|s| !s.is_empty()).map(PathBuf::from)
        } else {
            None
        }
    })
}

pub fn read_cache(path: &Path) -> Option<CachedVulkanIcd> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn write_cache(path: &Path, entry: &CachedVulkanIcd) {
    let Ok(bytes) = serde_json::to_vec_pretty(entry) else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let temp = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&temp, bytes).is_ok() {
        let _ = std::fs::rename(&temp, path);
    }
}

pub fn shader_digest(sources: &[&str]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PIPELINE_MAGIC);
    for source in sources {
        hasher.update(&(source.len() as u64).to_le_bytes());
        hasher.update(source.as_bytes());
    }
    *hasher.finalize().as_bytes()
}

pub fn needs_record(prepared: &PreparedGpu, info: &wgpu::AdapterInfo) -> bool {
    match prepared {
        PreparedGpu::Disabled => false,
        PreparedGpu::Cold { .. } => info.backend == wgpu::Backend::Vulkan && info.device_type != wgpu::DeviceType::Cpu,
        PreparedGpu::Cached { expected_vendor, expected_device, .. } => {
            info.backend != wgpu::Backend::Vulkan || info.vendor != *expected_vendor || info.device != *expected_device
        }
    }
}

fn backend_tag(backend: wgpu::Backend) -> u8 {
    match backend {
        wgpu::Backend::Noop => 0,
        wgpu::Backend::Vulkan => 1,
        wgpu::Backend::Metal => 2,
        wgpu::Backend::Dx12 => 3,
        wgpu::Backend::Gl => 4,
        wgpu::Backend::BrowserWebGpu => 5,
    }
}

fn device_type_tag(kind: wgpu::DeviceType) -> u8 {
    match kind {
        wgpu::DeviceType::Other => 0,
        wgpu::DeviceType::IntegratedGpu => 1,
        wgpu::DeviceType::DiscreteGpu => 2,
        wgpu::DeviceType::VirtualGpu => 3,
        wgpu::DeviceType::Cpu => 4,
    }
}

fn texture_format_tag(format: wgpu::TextureFormat) -> u8 {
    match format {
        wgpu::TextureFormat::Bgra8Unorm => 1,
        wgpu::TextureFormat::Bgra8UnormSrgb => 2,
        wgpu::TextureFormat::Rgba8Unorm => 3,
        wgpu::TextureFormat::Rgba8UnormSrgb => 4,
        wgpu::TextureFormat::Rgba16Float => 5,
        wgpu::TextureFormat::Rgb10a2Unorm => 6,
        _ => 0,
    }
}

pub fn pipeline_cache_key(info: &wgpu::AdapterInfo, format: wgpu::TextureFormat, shader_digest: [u8; 32]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(PIPELINE_MAGIC);
    hasher.update(&shader_digest);
    hasher.update(&[
        backend_tag(info.backend),
        device_type_tag(info.device_type),
        texture_format_tag(format),
        format.components(),
        u8::from(format.is_srgb()),
    ]);
    hasher.update(&format.block_copy_size(None).unwrap_or(0).to_le_bytes());
    hasher.update(&info.vendor.to_le_bytes());
    hasher.update(&info.device.to_le_bytes());
    hasher.update(b"\x1f");
    hasher.update(info.driver.as_bytes());
    hasher.update(b"\x1f");
    hasher.update(info.driver_info.as_bytes());
    *hasher.finalize().as_bytes()
}

pub fn encode_pipeline_cache(key: [u8; 32], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(PIPELINE_MAGIC.len() + 32 + data.len());
    out.extend_from_slice(PIPELINE_MAGIC);
    out.extend_from_slice(&key);
    out.extend_from_slice(data);
    out
}

pub fn decode_pipeline_cache<'a>(bytes: &'a [u8], expected_key: &[u8; 32]) -> Option<&'a [u8]> {
    let header_len = PIPELINE_MAGIC.len() + 32;
    if bytes.len() <= header_len || &bytes[..PIPELINE_MAGIC.len()] != PIPELINE_MAGIC {
        return None;
    }
    if &bytes[PIPELINE_MAGIC.len()..header_len] != expected_key {
        return None;
    }
    Some(&bytes[header_len..])
}

pub fn load_pipeline_cache(cache_dir: &Path, info: &wgpu::AdapterInfo, format: wgpu::TextureFormat, shader_digest: [u8; 32]) -> Option<Vec<u8>> {
    let key = pipeline_cache_key(info, format, shader_digest);
    let bytes = std::fs::read(cache_dir.join(PIPELINE_CACHE_FILE)).ok()?;
    decode_pipeline_cache(&bytes, &key).map(|slice| slice.to_vec())
}

pub fn save_pipeline_cache(cache_dir: &Path, info: &wgpu::AdapterInfo, format: wgpu::TextureFormat, shader_digest: [u8; 32], data: &[u8]) {
    if data.is_empty() {
        return;
    }
    let key = pipeline_cache_key(info, format, shader_digest);
    let encoded = encode_pipeline_cache(key, data);
    let path = cache_dir.join(PIPELINE_CACHE_FILE);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let temp = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&temp, encoded).is_ok() {
        let _ = std::fs::rename(&temp, &path);
    }
}

#[cfg(windows)]
mod imp {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::Path;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_DWORD, REG_MULTI_SZ, REG_SZ, RegCloseKey, RegEnumKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW,
    };

    use super::{CACHE_FILE, CACHE_VERSION, CacheKey, CachedVulkanIcd, DisplayAdapterEntry, PreparedGpu, display_fingerprint, file_stamp, find_manifest_for_adapter, parse_icd_library_path, power_preference_key, read_cache, validate_cached, write_cache};

    const DISPLAY_CLASS_KEY: &str = r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}";
    const KHRO_DRIVERS_KEY: &str = r"SOFTWARE\Khronos\Vulkan\Drivers";

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text).encode_wide().chain(std::iter::once(0)).collect()
    }

    fn read_reg_string(key: HKEY, name: &str) -> Option<String> {
        let wide_name = wide(name);
        let mut kind = 0u32;
        let mut bytes = 0u32;
        // SAFETY: `key` is an open HKEY, `wide_name` is NUL-terminated UTF-16, and null lpData queries the required size.
        let status = unsafe { RegQueryValueExW(key, wide_name.as_ptr(), std::ptr::null(), &raw mut kind, std::ptr::null_mut(), &raw mut bytes) };
        if status != ERROR_SUCCESS || bytes == 0 || (kind != REG_SZ && kind != REG_MULTI_SZ) {
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        // SAFETY: `buf` has at least `bytes` bytes of writable memory for the queried value.
        let status = unsafe { RegQueryValueExW(key, wide_name.as_ptr(), std::ptr::null(), &raw mut kind, buf.as_mut_ptr().cast(), &raw mut bytes) };
        if status != ERROR_SUCCESS {
            return None;
        }
        let words = (bytes as usize) / 2;
        let slice = &buf[..words.min(buf.len())];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        OsString::from_wide(&slice[..end]).into_string().ok().filter(|s| !s.is_empty())
    }

    fn read_display_adapters() -> Vec<DisplayAdapterEntry> {
        let mut out = Vec::new();
        let subkey = wide(DISPLAY_CLASS_KEY);
        let mut root: HKEY = std::ptr::null_mut();
        // SAFETY: `subkey` is NUL-terminated UTF-16; `root` receives an HKEY closed before returning.
        if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &raw mut root) } != ERROR_SUCCESS {
            return out;
        }
        let mut index = 0u32;
        let mut name_buf = [0u16; 256];
        loop {
            let mut len = name_buf.len() as u32;
            // SAFETY: `root` is an open HKEY and `name_buf` holds `len` u16 elements.
            let status = unsafe { RegEnumKeyExW(root, index, name_buf.as_mut_ptr(), &raw mut len, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) };
            index += 1;
            if status != ERROR_SUCCESS {
                break;
            }
            let sub = OsString::from_wide(&name_buf[..len as usize]).to_string_lossy().into_owned();
            if !sub.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let wide_sub = wide(&sub);
            let mut child: HKEY = std::ptr::null_mut();
            // SAFETY: `root` is open, `wide_sub` is NUL-terminated, and `child` is closed inside this iteration.
            if unsafe { RegOpenKeyExW(root, wide_sub.as_ptr(), 0, KEY_READ, &raw mut child) } != ERROR_SUCCESS {
                continue;
            }
            let driver_desc = read_reg_string(child, "DriverDesc").unwrap_or_default();
            let matching_device_id = read_reg_string(child, "MatchingDeviceId");
            let vulkan_driver_name = read_reg_string(child, "VulkanDriverName");
            // SAFETY: `child` was opened above and is not used after closing.
            unsafe { RegCloseKey(child) };
            if !driver_desc.is_empty() || vulkan_driver_name.is_some() {
                out.push(DisplayAdapterEntry { subkey: sub, driver_desc, matching_device_id, vulkan_driver_name });
            }
        }
        // SAFETY: `root` was opened above and is closed once here.
        unsafe { RegCloseKey(root) };
        out
    }

    fn read_khronos_drivers() -> Vec<String> {
        let mut out = Vec::new();
        let subkey = wide(KHRO_DRIVERS_KEY);
        let mut root: HKEY = std::ptr::null_mut();
        // SAFETY: `subkey` is NUL-terminated UTF-16; `root` is closed before returning.
        if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, subkey.as_ptr(), 0, KEY_READ, &raw mut root) } != ERROR_SUCCESS {
            return out;
        }
        let mut index = 0u32;
        let mut name_buf = [0u16; 1024];
        loop {
            let mut name_len = name_buf.len() as u32;
            let mut kind = 0u32;
            let mut value = 0u32;
            let mut value_len = size_of::<u32>() as u32;
            // SAFETY: `root` is open; `name_buf` holds `name_len` u16 elements and `value` holds 4 bytes.
            let status = unsafe {
                RegEnumValueW(
                    root,
                    index,
                    name_buf.as_mut_ptr(),
                    &raw mut name_len,
                    std::ptr::null_mut(),
                    &raw mut kind,
                    (&raw mut value).cast(),
                    &raw mut value_len,
                )
            };
            index += 1;
            if status != ERROR_SUCCESS {
                break;
            }
            if kind == REG_DWORD && value == 0 {
                let path = OsString::from_wide(&name_buf[..name_len as usize]).to_string_lossy().into_owned();
                if !path.is_empty() {
                    out.push(path);
                }
            }
        }
        // SAFETY: `root` was opened above and is closed once here.
        unsafe { RegCloseKey(root) };
        out
    }

    fn user_set_env(name: &str) -> bool {
        std::env::var_os(name).is_some_and(|v| !v.is_empty())
    }

    fn user_wants_vulkan_layers() -> bool {
        if ["VK_LOADER_LAYERS_DISABLE", "VK_INSTANCE_LAYERS", "RENDERDOC_HOOK_EGL", "SteamAppId"]
            .into_iter()
            .any(user_set_env)
        {
            return true;
        }
        std::env::vars_os().any(|(k, v)| {
            !v.is_empty()
                && k.to_str().is_some_and(|name| name.starts_with("ENABLE_VK_LAYER_"))
        })
    }

    pub fn prepare_single_threaded(cache_dir: &Path) -> PreparedGpu {
        if ["WGPU_BACKEND", "VK_DRIVER_FILES", "VK_ICD_FILENAMES", "VK_LOADER_DRIVERS_SELECT"]
            .into_iter()
            .any(user_set_env)
        {
            return PreparedGpu::Disabled;
        }
        if !user_wants_vulkan_layers() {
            // SAFETY: Called on the main thread before spawning worker threads or initializing graphics drivers.
            unsafe { std::env::set_var("VK_LOADER_LAYERS_DISABLE", "~implicit~") };
        }
        let entries = read_display_adapters();
        let extra = read_khronos_drivers();
        let key = CacheKey {
            version: CACHE_VERSION,
            power_preference: power_preference_key(),
            display_fingerprint: display_fingerprint(&entries, &extra),
        };
        let cache_path = cache_dir.join(CACHE_FILE);
        if let Some(cached) = read_cache(&cache_path)
            && validate_cached(&cached, &key, file_stamp).is_some()
        {
            // SAFETY: Called on the main thread before spawning worker threads or initializing graphics drivers.
            unsafe { std::env::set_var("VK_DRIVER_FILES", &cached.manifest.path) };
            return PreparedGpu::Cached {
                cache_path,
                expected_vendor: cached.vendor_id,
                expected_device: cached.device_id,
            };
        }
        PreparedGpu::Cold { cache_path, key, entries }
    }

    pub fn record_after_open(prepared: &PreparedGpu, info: &wgpu::AdapterInfo) {
        match prepared {
            PreparedGpu::Disabled => {}
            PreparedGpu::Cached { cache_path, expected_vendor, expected_device, .. } => {
                if info.backend != wgpu::Backend::Vulkan || info.vendor != *expected_vendor || info.device != *expected_device {
                    let _ = std::fs::remove_file(cache_path);
                }
            }
            PreparedGpu::Cold { cache_path, key, entries } => {
                if info.backend != wgpu::Backend::Vulkan || info.device_type == wgpu::DeviceType::Cpu {
                    return;
                }
                let Some(manifest_path) = find_manifest_for_adapter(entries, info.vendor, info.device) else {
                    return;
                };
                let Ok(json_bytes) = std::fs::read(&manifest_path) else {
                    return;
                };
                let Some(library_path) = parse_icd_library_path(&manifest_path, &json_bytes) else {
                    return;
                };
                let (Some(manifest), Some(library)) = (file_stamp(&manifest_path), file_stamp(&library_path)) else {
                    return;
                };
                write_cache(
                    cache_path,
                    &CachedVulkanIcd {
                        key: key.clone(),
                        vendor_id: info.vendor,
                        device_id: info.device,
                        adapter_name: info.name.clone(),
                        manifest,
                        library,
                    },
                );
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use super::PreparedGpu;

    pub fn prepare_single_threaded(_cache_dir: &Path) -> PreparedGpu {
        PreparedGpu::Disabled
    }

    pub fn record_after_open(_prepared: &PreparedGpu, _info: &wgpu::AdapterInfo) {}
}

pub use imp::{prepare_single_threaded, record_after_open};

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_entries() -> Vec<DisplayAdapterEntry> {
        vec![
            DisplayAdapterEntry {
                subkey: "0000".into(),
                driver_desc: "Example Discrete GPU".into(),
                matching_device_id: Some(r"pci\ven_10de&dev_2b85".into()),
                vulkan_driver_name: Some("/drivers/nv/nv-vk64.json".into()),
            },
            DisplayAdapterEntry {
                subkey: "0001".into(),
                driver_desc: "Example Integrated GPU".into(),
                matching_device_id: Some(r"PCI\VEN_1002&DEV_13C0&REV_CB".into()),
                vulkan_driver_name: Some("/drivers/amd/amd-vulkan64.json".into()),
            },
        ]
    }

    #[test]
    fn parses_pci_vendor_and_device_ids_case_insensitively() {
        assert_eq!(parse_pci_ven_dev(r"pci\ven_10de&dev_2b85"), Some((0x10de, 0x2b85)));
        assert_eq!(parse_pci_ven_dev(r"PCI\VEN_1002&DEV_13C0&REV_CB"), Some((0x1002, 0x13c0)));
        assert_eq!(parse_pci_ven_dev("not-a-pci-id"), None);
    }

    #[test]
    fn parses_khronos_icd_library_path_relative_and_absolute() {
        let manifest = Path::new("/drivers/nv/nv-vk64.json");
        let relative = br#"{"file_format_version":"1.0.1","ICD":{"library_path":"./nvoglv64.dll"}}"#;
        assert_eq!(parse_icd_library_path(manifest, relative), Some(PathBuf::from("/drivers/nv/./nvoglv64.dll")));
        assert_eq!(parse_icd_library_path(manifest, b"{bad json"), None);
    }

    #[test]
    fn gpu_startup_cache_invalidates_on_any_key_or_file_change() {
        let entries = sample_entries();
        let fp = display_fingerprint(&entries, &[]);
        let key = CacheKey { version: CACHE_VERSION, power_preference: "high-performance".into(), display_fingerprint: fp };
        let manifest = FileStamp { path: PathBuf::from("/drivers/nv/nv-vk64.json"), len: 512, mtime_ns: 1_000 };
        let library = FileStamp { path: PathBuf::from("/drivers/nv/nvoglv64.dll"), len: 70_000_000, mtime_ns: 2_000 };
        let cached = CachedVulkanIcd {
            key: key.clone(),
            vendor_id: 0x10de,
            device_id: 0x2b85,
            adapter_name: "Example Discrete GPU".into(),
            manifest: manifest.clone(),
            library: library.clone(),
        };
        let stat_ok = |path: &Path| {
            if path == manifest.path {
                Some(manifest.clone())
            } else if path == library.path {
                Some(library.clone())
            } else {
                None
            }
        };
        assert!(validate_cached(&cached, &key, stat_ok).is_some(), "exact match hits");

        let other_power = CacheKey { power_preference: "low-power".into(), ..key.clone() };
        assert!(validate_cached(&cached, &other_power, stat_ok).is_none(), "power preference change invalidates");

        let mut changed_entries = entries;
        changed_entries[0].vulkan_driver_name = Some("/drivers/nv-new/nv-vk64.json".into());
        let other_fp = CacheKey { display_fingerprint: display_fingerprint(&changed_entries, &[]), ..key.clone() };
        assert!(validate_cached(&cached, &other_fp, stat_ok).is_none(), "driver registry change invalidates");

        let bumped_lib = |path: &Path| {
            if path == manifest.path {
                Some(manifest.clone())
            } else if path == library.path {
                Some(FileStamp { mtime_ns: 2_001, ..library.clone() })
            } else {
                None
            }
        };
        assert!(validate_cached(&cached, &key, bumped_lib).is_none(), "library mtime change invalidates");

        let missing_manifest = |path: &Path| (path == library.path).then(|| library.clone());
        assert!(validate_cached(&cached, &key, missing_manifest).is_none(), "missing manifest invalidates");

        let old_version = CachedVulkanIcd { key: CacheKey { version: CACHE_VERSION + 1, ..key.clone() }, ..cached };
        assert!(validate_cached(&old_version, &key, stat_ok).is_none(), "schema version mismatch invalidates");
    }

    #[test]
    fn pipeline_cache_envelope_validates_key_and_rejects_corruption() {
        let key_a = *blake3::hash(b"key-a").as_bytes();
        let key_b = *blake3::hash(b"key-b").as_bytes();
        let payload = b"compiled-pipeline-bytes";
        let encoded = encode_pipeline_cache(key_a, payload);
        assert_eq!(decode_pipeline_cache(&encoded, &key_a), Some(payload.as_slice()));
        assert_eq!(decode_pipeline_cache(&encoded, &key_b), None, "mismatched key rejected");
        assert_eq!(decode_pipeline_cache(&encoded[..10], &key_a), None, "truncated envelope rejected");
        let mut bad_magic = encoded;
        bad_magic[0] ^= 0xff;
        assert_eq!(decode_pipeline_cache(&bad_magic, &key_a), None, "corrupt magic rejected");
    }
}
