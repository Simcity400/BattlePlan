use crate::{AudioConfig, Finished, Nv12Frame, VideoConfig, VideoSink, color::rgba_to_nv12_bt709, transport::cancelled};
use std::{
    ffi::c_void,
    fs, io,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    sync::OnceLock,
};
use windows::Win32::{
    Foundation::{HMODULE, RPC_E_CHANGED_MODE, S_FALSE, S_OK},
    Graphics::{
        Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
        Direct3D11::D3D11_SDK_VERSION,
        Dxgi::{IDXGIAdapter1, IDXGIFactory1},
    },
    Media::MediaFoundation::{
        IMFAttributes, IMFMediaBuffer, IMFMediaType, IMFSample, IMFSinkWriter, MF_API_VERSION,
        MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION,
        MF_MT_AAC_PAYLOAD_TYPE, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
        MF_MT_AUDIO_BLOCK_ALIGNMENT, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
        MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE,
        MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE, MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE,
        MF_MT_TRANSFER_FUNCTION, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_VIDEO_PRIMARIES,
        MF_MT_YUV_MATRIX, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, MF_SDK_VERSION,
        MF_LOW_LATENCY, MF_SINK_WRITER_STATISTICS, MF_TRANSCODE_CONTAINERTYPE, MFAudioFormat_AAC,
        MFAudioFormat_PCM, MFMediaType_Audio, MFMediaType_Video, MFNominalRange_16_235,
        MFSTARTUP_LITE, MFTranscodeContainerType_MPEG4, MFVideoFormat_H264, MFVideoFormat_NV12,
        MFVideoInterlace_Progressive, MFVideoPrimaries_BT709, MFVideoTransFunc_709,
        MFVideoTransferMatrix_BT709, CODECAPI_AVEncCommonBufferSize, CODECAPI_AVEncCommonMaxBitRate,
        CODECAPI_AVEncCommonMeanBitRate, CODECAPI_AVEncCommonQuality, CODECAPI_AVEncCommonRateControlMode,
        eAVEncCommonRateControlMode_CBR, eAVEncCommonRateControlMode_Quality,
    },
    System::{
        Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
        LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW, GetProcAddress, LoadLibraryW},
    },
};
use windows_core::{GUID, HRESULT, IUnknown, Interface, PCSTR, PCWSTR, s, w};

const H264_PROFILE_HIGH: u32 = 100;
const MAX_QUEUED_FRAMES: u64 = 4;
const ENCODER_STALL: std::time::Duration = std::time::Duration::from_secs(30);
const H264_PROFILE_MAIN: u32 = 77;
const MF_VERSION: u32 = (MF_SDK_VERSION << 16) | MF_API_VERSION;
const AMD_VENDOR: u32 = 0x1002;

type FnMfStartup = unsafe extern "system" fn(u32, u32) -> HRESULT;
type FnMfShutdown = unsafe extern "system" fn() -> HRESULT;
type FnMfCreateAttributes = unsafe extern "system" fn(*mut Option<IMFAttributes>, u32) -> HRESULT;
type FnMfCreateMediaType = unsafe extern "system" fn(*mut Option<IMFMediaType>) -> HRESULT;
type FnMfCreateMemoryBuffer = unsafe extern "system" fn(u32, *mut Option<IMFMediaBuffer>) -> HRESULT;
type FnMfCreateSample = unsafe extern "system" fn(*mut Option<IMFSample>) -> HRESULT;
type FnMfCreateSinkWriterFromUrl = unsafe extern "system" fn(
    PCWSTR,
    *mut c_void,
    *mut c_void,
    *mut Option<IMFSinkWriter>,
) -> HRESULT;

type FnCreateDxgiFactory = unsafe extern "system" fn(*const GUID, *mut Option<IDXGIFactory1>) -> HRESULT;
type FnCreateD3d11Device = unsafe extern "system" fn(
    *mut c_void,
    i32,
    *mut c_void,
    u32,
    *const i32,
    u32,
    u32,
    *mut Option<IUnknown>,
    *mut i32,
    *mut c_void,
) -> HRESULT;

struct MfApi {
    _plat: HMODULE,
    _rw: HMODULE,
    startup: FnMfStartup,
    shutdown: FnMfShutdown,
    create_attributes: FnMfCreateAttributes,
    create_media_type: FnMfCreateMediaType,
    create_memory_buffer: FnMfCreateMemoryBuffer,
    create_sample: FnMfCreateSample,
    create_sink_writer_from_url: FnMfCreateSinkWriterFromUrl,
}

// SAFETY: HMODULE handles and resolved function pointers from loaded system DLLs are process-wide and immutable.
unsafe impl Send for MfApi {}
// SAFETY: HMODULE handles and resolved function pointers from loaded system DLLs are process-wide and immutable.
unsafe impl Sync for MfApi {}

fn load_symbol<T: Copy>(module: HMODULE, name: PCSTR) -> Result<T, String> {
    // SAFETY: module is a live HMODULE from LoadLibraryW and name is a NUL-terminated ASCII symbol name.
    let ptr = unsafe { GetProcAddress(module, name) }.ok_or_else(|| {
        format!(
            "Missing Media Foundation entry point {}",
            // SAFETY: name is a valid static NUL-terminated ASCII string.
            unsafe { name.to_string() }.unwrap_or_default()
        )
    })?;
    // SAFETY: Caller supplies the exact ABI function pointer type for the requested Media Foundation symbol.
    Ok(unsafe { std::mem::transmute_copy(&ptr) })
}

fn api() -> Result<&'static MfApi, String> {
    static API: OnceLock<Result<MfApi, String>> = OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: Loading standard system DLLs dynamically avoids static import failure on Windows N editions.
        let plat = unsafe { LoadLibraryW(w!("mfplat.dll")) }.map_err(|_| {
            "Windows Media Foundation (mfplat.dll) is unavailable on this system. Windows N editions require the Media Feature Pack, or configure FFmpeg in Settings → Export encoding.".to_owned()
        })?;
        // SAFETY: Loading mfreadwrite.dll dynamically avoids static import failure on Windows N editions.
        let rw = unsafe { LoadLibraryW(w!("mfreadwrite.dll")) }.map_err(|_| {
            "Windows Media Foundation (mfreadwrite.dll) is unavailable on this system. Install the Media Feature Pack or configure FFmpeg in Settings → Export encoding.".to_owned()
        })?;
        Ok(MfApi {
            _plat: plat,
            _rw: rw,
            startup: load_symbol(plat, s!("MFStartup"))?,
            shutdown: load_symbol(plat, s!("MFShutdown"))?,
            create_attributes: load_symbol(plat, s!("MFCreateAttributes"))?,
            create_media_type: load_symbol(plat, s!("MFCreateMediaType"))?,
            create_memory_buffer: load_symbol(plat, s!("MFCreateMemoryBuffer"))?,
            create_sample: load_symbol(plat, s!("MFCreateSample"))?,
            create_sink_writer_from_url: load_symbol(rw, s!("MFCreateSinkWriterFromURL"))?,
        })
    })
    .as_ref()
    .map_err(Clone::clone)
}

struct SessionGuard {
    com_owned: bool,
    api: &'static MfApi,
}

impl SessionGuard {
    fn start(api: &'static MfApi) -> io::Result<Self> {
        // SAFETY: Initializing COM multithreaded apartment on the encoder thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let com_owned = if hr == S_OK || hr == S_FALSE {
            true
        } else if hr == RPC_E_CHANGED_MODE {
            false
        } else {
            return Err(io::Error::other(format!("COM initialization failed: {hr:?}")));
        };
        // SAFETY: api.startup is MFStartup loaded from mfplat.dll.
        let mf = unsafe { (api.startup)(MF_VERSION, MFSTARTUP_LITE) };
        if mf.is_err() {
            if com_owned {
                // SAFETY: Matches successful CoInitializeEx above.
                unsafe { CoUninitialize() };
            }
            return Err(io::Error::other(format!(
                "Windows Media Foundation startup failed: {mf:?}"
            )));
        }
        Ok(Self { com_owned, api })
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        // SAFETY: Pairs with successful MFStartup in SessionGuard::start.
        let _ = unsafe { (self.api.shutdown)() };
        if self.com_owned {
            // SAFETY: Pairs with successful CoInitializeEx in SessionGuard::start.
            unsafe { CoUninitialize() };
        }
    }
}

fn keep_amd_helper_loaded() -> Option<()> {
    // SAFETY: dxgi.dll is a system library and stays loaded for the life of this process.
    let dxgi = unsafe { LoadLibraryW(w!("dxgi.dll")) }.ok()?;
    let create_factory: FnCreateDxgiFactory = load_symbol(dxgi, s!("CreateDXGIFactory1")).ok()?;
    let (wanted, mut factory) = (IDXGIFactory1::IID, None);
    // SAFETY: factory is a valid out-pointer for the interface the IID names.
    unsafe { create_factory(&raw const wanted, &raw mut factory) }.ok().ok()?;
    let factory = factory?;
    // SAFETY: enumerating and describing the adapters of a live factory.
    let of_amd = |adapter: &IDXGIAdapter1| unsafe { adapter.GetDesc1() }.is_ok_and(|told| told.VendorId == AMD_VENDOR);
    // SAFETY: EnumAdapters1 fails past the last adapter, which ends the walk.
    let adapter = (0..).map_while(|at| unsafe { factory.EnumAdapters1(at) }.ok()).find(of_amd)?;
    // SAFETY: d3d11.dll is a system library and stays loaded for the life of this process.
    let d3d11 = unsafe { LoadLibraryW(w!("d3d11.dll")) }.ok()?;
    let create_device: FnCreateD3d11Device = load_symbol(d3d11, s!("D3D11CreateDevice")).ok()?;
    let mut device = None;
    // SAFETY: adapter is live, device is a valid out-pointer and every other pointer is optional.
    let made = unsafe {
        create_device(adapter.as_raw(), D3D_DRIVER_TYPE_UNKNOWN.0, std::ptr::null_mut(), 0, std::ptr::null(), 0, D3D11_SDK_VERSION, &raw mut device, std::ptr::null_mut(), std::ptr::null_mut())
    };
    made.ok().ok()?;
    let mut helper = HMODULE::default();
    // SAFETY: the device holds its driver's helper loaded, and pinning keeps it so until this process ends.
    let _ = unsafe { GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN, w!("amdihk64.dll"), &raw mut helper) };
    drop(device);
    Some(())
}

pub fn probe() -> Result<String, String> {
    let api = api()?;
    let _guard = SessionGuard::start(api).map_err(|error| error.to_string())?;
    Ok("Windows Media Foundation (H.264 / AAC)".to_owned())
}

fn pack_u64(hi: u32, lo: u32) -> u64 {
    (u64::from(hi) << 32) | u64::from(lo)
}

fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    let abs = std::path::absolute(path)?;
    let mut wide: Vec<u16> = abs.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Output path contains NUL"));
    }
    wide.push(0);
    Ok(wide)
}

fn create_attributes(api: &MfApi, initial: u32) -> io::Result<IMFAttributes> {
    let mut out = None;
    // SAFETY: out is a valid pointer to Option<IMFAttributes>.
    let hr = unsafe { (api.create_attributes)(&raw mut out, initial) };
    hr.ok().map_err(io::Error::other)?;
    out.ok_or_else(|| io::Error::other("MFCreateAttributes returned null"))
}

fn create_media_type(api: &MfApi) -> io::Result<IMFMediaType> {
    let mut out = None;
    // SAFETY: out is a valid pointer to Option<IMFMediaType>.
    let hr = unsafe { (api.create_media_type)(&raw mut out) };
    hr.ok().map_err(io::Error::other)?;
    out.ok_or_else(|| io::Error::other("MFCreateMediaType returned null"))
}

fn create_sink_writer(
    api: &MfApi,
    path: &Path,
    hardware: bool,
) -> io::Result<IMFSinkWriter> {
    let attrs = create_attributes(api, 3)?;
    // SAFETY: Valid COM attribute setters on newly created IMFAttributes.
    unsafe {
        attrs
            .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
            .map_err(io::Error::other)?;
        attrs
            .SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, u32::from(hardware))
            .map_err(io::Error::other)?;
        attrs.SetUINT32(&MF_LOW_LATENCY, 1).map_err(io::Error::other)?;
    }
    let wide = wide_path(path)?;
    let mut writer = None;
    // SAFETY: wide is NUL-terminated UTF-16 and attrs is a valid IMFAttributes COM pointer.
    let hr = unsafe {
        (api.create_sink_writer_from_url)(
            PCWSTR(wide.as_ptr()),
            std::ptr::null_mut(),
            attrs.as_raw(),
            &raw mut writer,
        )
    };
    hr.ok().map_err(io::Error::other)?;
    writer.ok_or_else(|| io::Error::other("MFCreateSinkWriterFromURL returned null"))
}

fn encoding_parameters(api: &MfApi, config: &VideoConfig) -> io::Result<Option<IMFAttributes>> {
    let values: Vec<(windows_core::GUID, u32)> = match config.rate {
        crate::Rate::Quality => return Ok(None),
        crate::Rate::Capped(bps) => vec![
            (CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_CBR.0 as u32),
            (CODECAPI_AVEncCommonMeanBitRate, bps),
            (CODECAPI_AVEncCommonMaxBitRate, bps),
            (CODECAPI_AVEncCommonBufferSize, VideoConfig::buffer_bits(bps)),
        ],
        crate::Rate::Constant => vec![(CODECAPI_AVEncCommonRateControlMode, eAVEncCommonRateControlMode_Quality.0 as u32), (CODECAPI_AVEncCommonQuality, crate::PROBE_MF_QUALITY)],
    };
    let attrs = create_attributes(api, values.len() as u32)?;
    for (key, value) in values {
        // SAFETY: attrs is a valid IMFAttributes and key a CODECAPI GUID the sink writer passes to the encoder.
        unsafe { attrs.SetUINT32(&raw const key, value) }.map_err(io::Error::other)?;
    }
    Ok(Some(attrs))
}

fn configure_writer(
    api: &MfApi,
    config: &VideoConfig,
    audio: Option<AudioConfig>,
    path: &Path,
    hardware: bool,
    profile: u32,
) -> io::Result<(IMFSinkWriter, u32, Option<u32>)> {
    let writer = create_sink_writer(api, path, hardware)
        .map_err(|e| io::Error::other(format!("MFCreateSinkWriterFromURL: {e}")))?;
    let out_video = create_media_type(api)?;
    let bitrate = config.mean_bitrate();
    // SAFETY: Valid COM calls on out_video media type.
    unsafe {
        out_video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(io::Error::other)?;
        out_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(io::Error::other)?;
        out_video.SetUINT32(&MF_MT_AVG_BITRATE, bitrate).map_err(io::Error::other)?;
        out_video
            .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(io::Error::other)?;
        out_video
            .SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(config.width, config.height))
            .map_err(io::Error::other)?;
        out_video
            .SetUINT64(&MF_MT_FRAME_RATE, pack_u64(config.fps, 1))
            .map_err(io::Error::other)?;
        out_video
            .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))
            .map_err(io::Error::other)?;
        out_video.SetUINT32(&MF_MT_MPEG2_PROFILE, profile).map_err(io::Error::other)?;
        out_video
            .SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)
            .map_err(io::Error::other)?;
        out_video
            .SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)
            .map_err(io::Error::other)?;
        out_video
            .SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)
            .map_err(io::Error::other)?;
        out_video
            .SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
            .map_err(io::Error::other)?;
    }
    // SAFETY: out_video is a valid configured IMFMediaType.
    let video_stream = unsafe { writer.AddStream(&out_video) }
        .map_err(|e| io::Error::other(format!("AddStream(video): {e}")))?;

    let in_video = create_media_type(api)?;
    // SAFETY: Valid COM calls on in_video media type.
    unsafe {
        in_video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(io::Error::other)?;
        in_video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(io::Error::other)?;
        in_video
            .SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)
            .map_err(io::Error::other)?;
        in_video
            .SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(config.width, config.height))
            .map_err(io::Error::other)?;
        in_video
            .SetUINT64(&MF_MT_FRAME_RATE, pack_u64(config.fps, 1))
            .map_err(io::Error::other)?;
        in_video
            .SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack_u64(1, 1))
            .map_err(io::Error::other)?;
        in_video
            .SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0 as u32)
            .map_err(io::Error::other)?;
        in_video
            .SetUINT32(&MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0 as u32)
            .map_err(io::Error::other)?;
        in_video
            .SetUINT32(&MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0 as u32)
            .map_err(io::Error::other)?;
        in_video
            .SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)
            .map_err(io::Error::other)?;
    }
    let encoding = encoding_parameters(api, config)?;
    // SAFETY: in_video is a valid configured IMFMediaType for video_stream; encoding is a valid attribute store or None.
    unsafe { writer.SetInputMediaType(video_stream, &in_video, encoding.as_ref()) }
        .map_err(|e| io::Error::other(format!("SetInputMediaType(video): {e}")))?;

    let audio_stream = if let Some(audio) = audio {
        let out_audio = create_media_type(api)?;
        // SAFETY: Valid COM calls on out_audio media type.
        unsafe {
            out_audio.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(io::Error::other)?;
            out_audio.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).map_err(io::Error::other)?;
            out_audio.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(io::Error::other)?;
            out_audio
                .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, audio.sample_rate)
                .map_err(io::Error::other)?;
            out_audio
                .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(audio.channels))
                .map_err(io::Error::other)?;
            out_audio
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, audio.bitrate / 8)
                .map_err(io::Error::other)?;
            out_audio.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(io::Error::other)?;
            out_audio
                .SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29)
                .map_err(io::Error::other)?;
        }
        // SAFETY: out_audio is a valid configured IMFMediaType.
        let idx = unsafe { writer.AddStream(&out_audio) }
            .map_err(|e| io::Error::other(format!("AddStream(audio): {e}")))?;

        let in_audio = create_media_type(api)?;
        let block_align = u32::from(audio.channels) * 2;
        // SAFETY: Valid COM calls on in_audio media type.
        unsafe {
            in_audio.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(io::Error::other)?;
            in_audio.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(io::Error::other)?;
            in_audio.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(io::Error::other)?;
            in_audio
                .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, audio.sample_rate)
                .map_err(io::Error::other)?;
            in_audio
                .SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, u32::from(audio.channels))
                .map_err(io::Error::other)?;
            in_audio.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, block_align).map_err(io::Error::other)?;
            in_audio
                .SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, audio.sample_rate * block_align)
                .map_err(io::Error::other)?;
        }
        // SAFETY: in_audio is a valid configured IMFMediaType for idx.
        unsafe { writer.SetInputMediaType(idx, &in_audio, None) }
            .map_err(|e| io::Error::other(format!("SetInputMediaType(audio): {e}")))?;
        Some(idx)
    } else {
        None
    };

    // SAFETY: All streams are configured on writer.
    unsafe { writer.BeginWriting() }
        .map_err(|e| io::Error::other(format!("BeginWriting: {e}")))?;
    Ok((writer, video_stream, audio_stream))
}

pub(crate) struct MfEncoder {
    api: &'static MfApi,
    writer: Option<IMFSinkWriter>,
    config: VideoConfig,
    audio: Option<AudioConfig>,
    hardware: bool,
    video_stream: u32,
    audio_stream: Option<u32>,
    frame_bytes: usize,
    fps: u64,
    audio_rate: u64,
    staged_path: PathBuf,
    backend_label: String,
    frames: u64,
    audio_frames: u64,
    _session: SessionGuard,
}

impl MfEncoder {
    pub(crate) fn open(config: VideoConfig, audio: Option<AudioConfig>, staged_path: PathBuf) -> io::Result<Self> {
        config.validate()?;
        let frame_bytes = config.nv12_frame_bytes()?;
        let api = api().map_err(io::Error::other)?;
        let session = SessionGuard::start(api)?;
        if !config.software {
            keep_amd_helper_loaded();
        }
        let attempts = [
            (true, H264_PROFILE_HIGH, "Windows Media Foundation (Hardware H.264 High)"),
            (true, H264_PROFILE_MAIN, "Windows Media Foundation (Hardware H.264 Main)"),
            (false, H264_PROFILE_HIGH, "Windows Media Foundation (Software H.264 High)"),
            (false, H264_PROFILE_MAIN, "Windows Media Foundation (Software H.264 Main)"),
        ];
        let mut last_error = None;
        for (hardware, profile, label) in attempts.into_iter().filter(|(hardware, ..)| !(config.software && *hardware)) {
            let _ = fs::remove_file(&staged_path);
            match configure_writer(api, &config, audio, &staged_path, hardware, profile) {
                Ok((writer, video_stream, audio_stream)) => {
                    return Ok(Self {
                        api,
                        writer: Some(writer),
                        frame_bytes,
                        fps: u64::from(config.fps),
                        audio_rate: u64::from(audio.map_or(crate::AUDIO_SAMPLE_RATE, |a| a.sample_rate)),
                        config,
                        audio,
                        hardware,
                        video_stream,
                        audio_stream,
                        staged_path,
                        backend_label: label.to_owned(),
                        frames: 0,
                        audio_frames: 0,
                        _session: session,
                    });
                }
                Err(error) => last_error = Some(error),
            }
        }
        let _ = fs::remove_file(&staged_path);
        let cause = last_error.map_or_else(|| "unknown error".to_owned(), |e| e.to_string());
        Err(io::Error::other(format!(
            "Media Foundation rejected {}x{} @ {} fps H.264 (hardware and software): {cause}",
            config.width, config.height, config.fps
        )))
    }

    pub(crate) fn label(&self) -> &str {
        &self.backend_label
    }

    pub(crate) fn frame_bytes(&self) -> usize {
        self.frame_bytes
    }

    pub(crate) fn counts(&self) -> (u64, u64) {
        (self.frames, self.audio_frames)
    }

    fn fallback_to_software(&mut self) -> io::Result<()> {
        drop(self.writer.take());
        let attempts = [
            (H264_PROFILE_HIGH, "Windows Media Foundation (Software H.264 High)"),
            (H264_PROFILE_MAIN, "Windows Media Foundation (Software H.264 Main)"),
        ];
        let mut last_error = None;
        for (profile, label) in attempts {
            let _ = fs::remove_file(&self.staged_path);
            match configure_writer(self.api, &self.config, self.audio, &self.staged_path, false, profile) {
                Ok((writer, video_stream, audio_stream)) => {
                    self.writer = Some(writer);
                    self.video_stream = video_stream;
                    self.audio_stream = audio_stream;
                    self.hardware = false;
                    self.backend_label = label.to_owned();
                    return Ok(());
                }
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| io::Error::other("Software H.264 fallback failed")))
    }

    fn sample(&self, len: usize, fill: impl FnOnce(&mut [u8]) -> io::Result<()>, start_hns: i64, duration_hns: i64) -> io::Result<IMFSample> {
        let len32 = u32::try_from(len).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "Sample exceeds 4 GiB"))?;
        let mut buffer = None;
        // SAFETY: buffer is a valid out-pointer to Option<IMFMediaBuffer>.
        let hr = unsafe { (self.api.create_memory_buffer)(len32, &raw mut buffer) };
        hr.ok().map_err(io::Error::other)?;
        let buffer = buffer.ok_or_else(|| io::Error::other("MFCreateMemoryBuffer returned null"))?;
        let mut dst = std::ptr::null_mut();
        // SAFETY: locking a newly created memory buffer of at least len bytes.
        unsafe { buffer.Lock(&raw mut dst, None, None) }.map_err(io::Error::other)?;
        // SAFETY: Lock returned a writable region of at least len bytes that stays valid until Unlock.
        let filled = fill(unsafe { std::slice::from_raw_parts_mut(dst, len) });
        // SAFETY: pairs with the successful Lock above.
        unsafe { buffer.Unlock() }.map_err(io::Error::other)?;
        filled?;
        // SAFETY: len32 does not exceed the buffer's capacity.
        unsafe { buffer.SetCurrentLength(len32) }.map_err(io::Error::other)?;
        let mut sample = None;
        // SAFETY: sample is a valid out-pointer to Option<IMFSample>.
        let hr = unsafe { (self.api.create_sample)(&raw mut sample) };
        hr.ok().map_err(io::Error::other)?;
        let sample = sample.ok_or_else(|| io::Error::other("MFCreateSample returned null"))?;
        // SAFETY: attaching the filled buffer and HNS timestamps to a new sample.
        unsafe {
            sample.AddBuffer(&buffer).map_err(io::Error::other)?;
            sample.SetSampleTime(start_hns).map_err(io::Error::other)?;
            sample.SetSampleDuration(duration_hns).map_err(io::Error::other)?;
        }
        Ok(sample)
    }

    fn write(&self, stream: u32, kind: &str, sample: &IMFSample) -> io::Result<()> {
        let writer = self.writer.as_ref().ok_or_else(|| io::Error::other("Media Foundation writer is already closed"))?;
        // SAFETY: stream was returned by AddStream on this writer and sample is a valid IMFSample.
        unsafe { writer.WriteSample(stream, sample) }.map_err(|e| io::Error::other(format!("WriteSample({kind}): {e}")))
    }

    pub(crate) fn push_video_with(&mut self, fill: impl FnOnce(&mut [u8]) -> io::Result<()>) -> io::Result<Option<String>> {
        let start_hns = i64::try_from(u128::from(self.frames) * 10_000_000 / u128::from(self.fps)).unwrap_or(i64::MAX);
        let next_hns = i64::try_from(u128::from(self.frames + 1) * 10_000_000 / u128::from(self.fps)).unwrap_or(i64::MAX);
        let sample = self.sample(self.frame_bytes, fill, start_hns, (next_hns - start_hns).max(1))?;
        let mut updated_label = None;
        if let Err(err) = self.write(self.video_stream, "video", &sample) {
            if self.hardware && self.frames == 0 && self.audio_frames == 0 {
                self.fallback_to_software()?;
                self.write(self.video_stream, "video-sw", &sample)?;
                updated_label = Some(self.backend_label.clone());
            } else {
                return Err(err);
            }
        }
        self.frames += 1;
        self.bound_queue()?;
        Ok(updated_label)
    }

    fn bound_queue(&self) -> io::Result<()> {
        let writer = self.writer.as_ref().ok_or_else(|| io::Error::other("Media Foundation writer is already closed"))?;
        let mut last_encoded = None;
        let mut since = std::time::Instant::now();
        loop {
            let mut stats = MF_SINK_WRITER_STATISTICS { cb: std::mem::size_of::<MF_SINK_WRITER_STATISTICS>() as u32, ..Default::default() };
            // SAFETY: stats is a properly sized MF_SINK_WRITER_STATISTICS with cb set, and video_stream belongs to this writer.
            unsafe { writer.GetStatistics(self.video_stream, &raw mut stats) }.map_err(|e| io::Error::other(format!("GetStatistics: {e}")))?;
            if stats.qwNumSamplesReceived.saturating_sub(stats.qwNumSamplesEncoded) <= MAX_QUEUED_FRAMES {
                return Ok(());
            }
            if last_encoded != Some(stats.qwNumSamplesEncoded) {
                last_encoded = Some(stats.qwNumSamplesEncoded);
                since = std::time::Instant::now();
            } else if since.elapsed() > ENCODER_STALL {
                return Err(io::Error::other(format!(
                    "the H.264 encoder stopped taking frames after {} of {}",
                    stats.qwNumSamplesEncoded, stats.qwNumSamplesReceived
                )));
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    pub(crate) fn push_audio_with(&mut self, bytes: usize, fill: impl FnOnce(&mut [u8]) -> io::Result<()>) -> io::Result<()> {
        let block = usize::from(crate::AUDIO_CHANNELS) * 2;
        if bytes % block != 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Stereo PCM chunk must hold whole sample frames"));
        }
        let Some(stream) = self.audio_stream else {
            let mut sink = vec![0u8; bytes];
            return fill(&mut sink);
        };
        if bytes == 0 {
            return Ok(());
        }
        let sample_frames = (bytes / block) as u64;
        let start_hns = i64::try_from(u128::from(self.audio_frames) * 10_000_000 / u128::from(self.audio_rate)).unwrap_or(i64::MAX);
        let next_hns =
            i64::try_from(u128::from(self.audio_frames + sample_frames) * 10_000_000 / u128::from(self.audio_rate)).unwrap_or(i64::MAX);
        let sample = self.sample(bytes, fill, start_hns, (next_hns - start_hns).max(1))?;
        self.write(stream, "audio", &sample)?;
        self.audio_frames += sample_frames;
        Ok(())
    }

    pub(crate) fn finish(mut self, cancel: &std::sync::atomic::AtomicBool) -> io::Result<Finished> {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            self.abort();
            return Err(cancelled());
        }
        let writer = self.writer.take().ok_or_else(|| io::Error::other("Media Foundation writer was already finalized"))?;
        // SAFETY: Finalize flushes pending samples and writes the MP4 index.
        let finalized = unsafe { writer.Finalize() }.map_err(|e| io::Error::other(format!("Finalize: {e}")));
        drop(writer);
        if let Err(error) = finalized {
            let _ = fs::remove_file(&self.staged_path);
            return Err(error);
        }
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            let _ = fs::remove_file(&self.staged_path);
            return Err(cancelled());
        }
        if let Err(error) = crate::mp4_boxes::relocate_moov_before_mdat_cancellable(&self.staged_path, cancel) {
            let _ = fs::remove_file(&self.staged_path);
            return Err(error);
        }
        Ok(Finished { path: self.staged_path.clone(), frames: self.frames, audio_frames: self.audio_frames, backend: self.backend_label.clone() })
    }

    pub(crate) fn abort(mut self) {
        drop(self.writer.take());
        let _ = fs::remove_file(&self.staged_path);
    }
}

fn pcm_bytes(pcm: &[i16]) -> Vec<u8> {
    pcm.iter().flat_map(|sample| sample.to_le_bytes()).collect()
}

enum MfCommand {
    PushVideo { nv12: Vec<u8>, reply: std::sync::mpsc::SyncSender<io::Result<Option<String>>> },
    PushAudio { pcm: Vec<u8>, reply: std::sync::mpsc::SyncSender<io::Result<()>> },
    Finish { cancel: std::sync::Arc<std::sync::atomic::AtomicBool>, reply: std::sync::mpsc::SyncSender<io::Result<Finished>> },
    Abort,
}

pub(crate) struct MfSink {
    tx: Option<std::sync::mpsc::SyncSender<MfCommand>>,
    handle: Option<std::thread::JoinHandle<()>>,
    width: u32,
    height: u32,
    rgba_bytes: usize,
    staged_path: PathBuf,
    backend_label: String,
    frames: u64,
    audio_frames: u64,
    finished: bool,
}

impl MfSink {
    pub fn open(config: &VideoConfig, audio: Option<AudioConfig>, staged_path: &Path) -> io::Result<Self> {
        let rgba_bytes = config.rgba_frame_bytes()?;
        let (init_tx, init_rx) = std::sync::mpsc::sync_channel::<io::Result<String>>(1);
        let (cmd_tx, cmd_rx) = std::sync::mpsc::sync_channel::<MfCommand>(2);
        let worker_cfg = config.clone();
        let worker_path = staged_path.to_path_buf();
        let handle = std::thread::Builder::new()
            .name("mf-encoder".to_owned())
            .spawn(move || {
                let mut encoder = match MfEncoder::open(worker_cfg, audio, worker_path) {
                    Ok(encoder) => {
                        let _ = init_tx.send(Ok(encoder.label().to_owned()));
                        encoder
                    }
                    Err(error) => {
                        let _ = init_tx.send(Err(error));
                        return;
                    }
                };
                while let Ok(cmd) = cmd_rx.recv() {
                    match cmd {
                        MfCommand::PushVideo { nv12, reply } => {
                            let _ = reply.send(encoder.push_video_with(|dst| {
                                dst.copy_from_slice(&nv12);
                                Ok(())
                            }));
                        }
                        MfCommand::PushAudio { pcm, reply } => {
                            let _ = reply.send(encoder.push_audio_with(pcm.len(), |dst| {
                                dst.copy_from_slice(&pcm);
                                Ok(())
                            }));
                        }
                        MfCommand::Finish { cancel, reply } => {
                            let _ = reply.send(encoder.finish(&cancel));
                            return;
                        }
                        MfCommand::Abort => {
                            encoder.abort();
                            return;
                        }
                    }
                }
                encoder.abort();
            })
            .map_err(|e| io::Error::other(format!("Couldn’t start Media Foundation thread: {e}")))?;

        let backend_label = match init_rx.recv() {
            Ok(Ok(label)) => label,
            Ok(Err(error)) => {
                let _ = handle.join();
                return Err(error);
            }
            Err(_) => {
                let _ = handle.join();
                return Err(io::Error::other("Media Foundation thread stopped during initialization"));
            }
        };

        Ok(Self {
            tx: Some(cmd_tx),
            handle: Some(handle),
            width: config.width,
            height: config.height,
            rgba_bytes,
            staged_path: staged_path.to_path_buf(),
            backend_label,
            frames: 0,
            audio_frames: 0,
            finished: false,
        })
    }

    fn abort_inner(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(MfCommand::Abort);
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        let _ = fs::remove_file(&self.staged_path);
    }

    fn send_video(&mut self, nv12: Vec<u8>) -> io::Result<()> {
        let tx = self.tx.as_ref().ok_or_else(|| io::Error::other("Media Foundation writer is already closed"))?;
        let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
        tx.send(MfCommand::PushVideo { nv12, reply: reply_tx }).map_err(|_| io::Error::other("Media Foundation thread stopped unexpectedly"))?;
        let updated = reply_rx.recv().map_err(|_| io::Error::other("Media Foundation thread stopped unexpectedly"))??;
        if let Some(label) = updated {
            self.backend_label = label;
        }
        self.frames += 1;
        Ok(())
    }
}

impl Drop for MfSink {
    fn drop(&mut self) {
        self.abort_inner();
    }
}

impl VideoSink for MfSink {
    fn push_video_rgba(&mut self, rgba: &[u8]) -> io::Result<()> {
        if rgba.len() != self.rgba_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("Expected {} RGBA bytes, got {}", self.rgba_bytes, rgba.len())));
        }
        let mut nv12 = Vec::new();
        rgba_to_nv12_bt709(rgba, self.width as usize, self.height as usize, &mut nv12);
        self.send_video(nv12)
    }

    fn push_video_nv12(&mut self, frame: &Nv12Frame<'_>) -> io::Result<()> {
        frame.validate([self.width, self.height])?;
        let mut nv12 = Vec::new();
        frame.write_tight(&mut nv12);
        self.send_video(nv12)
    }

    fn push_audio_stereo_i16(&mut self, pcm: &[i16]) -> io::Result<()> {
        if pcm.is_empty() {
            return Ok(());
        }
        if pcm.len() % 2 != 0 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "Stereo PCM chunk must hold an even number of samples"));
        }
        let tx = self.tx.as_ref().ok_or_else(|| io::Error::other("Media Foundation writer is already closed"))?;
        let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
        tx.send(MfCommand::PushAudio { pcm: pcm_bytes(pcm), reply: reply_tx })
            .map_err(|_| io::Error::other("Media Foundation thread stopped unexpectedly"))?;
        reply_rx.recv().map_err(|_| io::Error::other("Media Foundation thread stopped unexpectedly"))??;
        self.audio_frames += (pcm.len() / 2) as u64;
        Ok(())
    }

    fn frames_written(&self) -> u64 {
        self.frames
    }

    fn audio_frames_written(&self) -> u64 {
        self.audio_frames
    }

    fn backend_name(&self) -> &str {
        &self.backend_label
    }

    fn finish(self: Box<Self>) -> io::Result<Finished> {
        let never = std::sync::atomic::AtomicBool::new(false);
        self.finish_cancellable(&never)
    }

    fn finish_cancellable(mut self: Box<Self>, cancel: &std::sync::atomic::AtomicBool) -> io::Result<Finished> {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            self.abort();
            return Err(cancelled());
        }
        self.finished = true;
        let tx = self.tx.take().ok_or_else(|| io::Error::other("Media Foundation writer was already finalized"))?;
        let shared_cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
        tx.send(MfCommand::Finish { cancel: std::sync::Arc::clone(&shared_cancel), reply: reply_tx })
            .map_err(|_| io::Error::other("Media Foundation thread stopped unexpectedly"))?;
        let result = loop {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                shared_cancel.store(true, std::sync::atomic::Ordering::Release);
            }
            match reply_rx.recv_timeout(std::time::Duration::from_millis(25)) {
                Ok(res) => break res,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    break Err(io::Error::other("Media Foundation thread stopped unexpectedly"));
                }
            }
        };
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        result
    }

    fn abort(mut self: Box<Self>) {
        self.abort_inner();
    }
}
