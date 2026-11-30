use std::{ffi::c_void, path::Path, ptr};

pub const LIBRARY: &str = if cfg!(windows) { "dxcompiler.dll" } else { "libdxcompiler.so" };

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

impl Guid {
    const fn from_u128(value: u128) -> Self {
        Self {
            data1: (value >> 96) as u32,
            data2: (value >> 80) as u16,
            data3: (value >> 64) as u16,
            data4: (value as u64).to_be_bytes(),
        }
    }
}

type HResult = i32;

const CLSID_DXC_COMPILER: Guid = Guid::from_u128(0x73e22d93_e6ce_47f3_b5bf_f0664f39c1b0);
const IID_COMPILER3: Guid = Guid::from_u128(0x228b4687_5a6a_4730_900c_9702b2203f54);
const IID_RESULT: Guid = Guid::from_u128(0x58346cda_dde7_4497_9461_6f87af5e0659);
const IID_VERSION_INFO2: Guid = Guid::from_u128(0xfb6904c4_42f0_4b62_9c46_983af7da7c83);
const CP_UTF8: u32 = 65001;

#[cfg(windows)]
type WideChar = u16;
#[cfg(not(windows))]
type WideChar = u32;

fn wide(text: &str) -> Vec<WideChar> {
    #[cfg(windows)]
    let units: Vec<WideChar> = text.encode_utf16().collect();
    #[cfg(not(windows))]
    let units: Vec<WideChar> = text.chars().map(u32::from).collect();
    units.into_iter().chain([0]).collect()
}

type CreateInstance =
    unsafe extern "system" fn(clsid: *const Guid, iid: *const Guid, out: *mut *mut c_void) -> HResult;

#[repr(C)]
struct UnknownVtbl {
    query_interface:
        unsafe extern "system" fn(this: *mut c_void, iid: *const Guid, out: *mut *mut c_void) -> HResult,
    _add_ref: unsafe extern "system" fn(this: *mut c_void) -> std::ffi::c_ulong,
    release: unsafe extern "system" fn(this: *mut c_void) -> std::ffi::c_ulong,
}

#[repr(C)]
struct Buffer {
    ptr: *const c_void,
    size: usize,
    encoding: u32,
}

#[repr(C)]
struct Compiler3Vtbl {
    unknown: UnknownVtbl,
    compile: unsafe extern "system" fn(
        this: *mut c_void,
        source: *const Buffer,
        arguments: *const *const WideChar,
        count: u32,
        include: *mut c_void,
        iid: *const Guid,
        out: *mut *mut c_void,
    ) -> HResult,
}

#[repr(C)]
struct ResultVtbl {
    unknown: UnknownVtbl,
    status: unsafe extern "system" fn(this: *mut c_void, status: *mut HResult) -> HResult,
    result: unsafe extern "system" fn(this: *mut c_void, blob: *mut *mut c_void) -> HResult,
    errors: unsafe extern "system" fn(this: *mut c_void, blob: *mut *mut c_void) -> HResult,
}

#[repr(C)]
struct BlobVtbl {
    unknown: UnknownVtbl,
    pointer: unsafe extern "system" fn(this: *mut c_void) -> *mut c_void,
    size: unsafe extern "system" fn(this: *mut c_void) -> usize,
}

#[repr(C)]
struct VersionInfo2Vtbl {
    unknown: UnknownVtbl,
    version: unsafe extern "system" fn(this: *mut c_void, major: *mut u32, minor: *mut u32) -> HResult,
    _flags: unsafe extern "system" fn(this: *mut c_void, flags: *mut u32) -> HResult,
    commit: unsafe extern "system" fn(this: *mut c_void, count: *mut u32, hash: *mut *mut std::ffi::c_char) -> HResult,
}

struct Com<V>(ptr::NonNull<*const V>);

impl<V> Com<V> {
    /// # Safety
    /// `raw` is null or an interface pointer of `V`'s layout, whose reference this takes.
    unsafe fn from_raw(raw: *mut c_void) -> Option<Self> {
        ptr::NonNull::new(raw.cast()).map(Self)
    }

    fn this(&self) -> *mut c_void {
        self.0.as_ptr().cast()
    }

    fn vtbl(&self) -> &V {
        // SAFETY: a live interface pointer starts with its vtable pointer, which outlives the reference.
        unsafe { &**self.0.as_ptr() }
    }

    fn query<W>(&self, iid: &Guid) -> Option<Com<W>> {
        let mut out = ptr::null_mut();
        // SAFETY: every vtable here begins with IUnknown's; a success hands over one reference.
        let hr = unsafe {
            let unknown = &*(*self.0.as_ptr()).cast::<UnknownVtbl>();
            (unknown.query_interface)(self.this(), iid, &raw mut out)
        };
        // SAFETY: on success `out` is an interface pointer of the layout `iid` names.
        (hr >= 0).then(|| unsafe { Com::from_raw(out) }).flatten()
    }
}

impl<V> Drop for Com<V> {
    fn drop(&mut self) {
        // SAFETY: every vtable here begins with IUnknown's; this holds one reference.
        unsafe {
            let unknown = &*(*self.0.as_ptr()).cast::<UnknownVtbl>();
            (unknown.release)(self.this());
        }
    }
}

fn blob_bytes(blob: &Com<BlobVtbl>) -> Vec<u8> {
    // SAFETY: the blob owns `size` bytes at `pointer` while it lives.
    unsafe {
        let pointer = (blob.vtbl().pointer)(blob.this()).cast::<u8>();
        let size = (blob.vtbl().size)(blob.this());
        if pointer.is_null() || size == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(pointer, size).to_vec()
        }
    }
}

/// # Safety
/// `text` is a string DXC allocated with its task allocator and nothing uses again.
unsafe fn free_task_memory(text: *mut std::ffi::c_char) {
    #[cfg(windows)]
    // SAFETY: DXC allocates returned strings with CoTaskMemAlloc on Windows.
    unsafe {
        windows_sys::Win32::System::Com::CoTaskMemFree(text.cast());
    }
    #[cfg(not(windows))]
    // SAFETY: DXC's task allocator outside Windows is the C heap.
    unsafe {
        libc::free(text.cast());
    }
}

fn open(path: &Path) -> Result<libloading::Library, libloading::Error> {
    #[cfg(windows)]
    {
        use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library};
        // SAFETY: DXC's initialisers only set up its own state; its dependencies resolve beside it.
        unsafe { Library::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH) }.map(Into::into)
    }
    #[cfg(not(windows))]
    {
        use libloading::os::unix::{Library, RTLD_LOCAL, RTLD_NOW};
        // SAFETY: DXC's initialisers only set up its own state.
        unsafe { Library::open(Some(path), RTLD_NOW | RTLD_LOCAL) }.map(Into::into)
    }
}

pub(crate) struct Library {
    create: CreateInstance,
    _loaded: libloading::Library,
}

impl Library {
    pub(crate) fn load(path: &Path) -> Result<Self, String> {
        let library = open(path).map_err(|error| format!("{LIBRARY} did not load: {error}"))?;
        // SAFETY: DxcCreateInstance has this signature in every DXC build; the library it points
        // into lives in `_loaded` as long as `create` does.
        let create = unsafe { library.get::<CreateInstance>(b"DxcCreateInstance\0") }
            .map(|symbol| *symbol)
            .map_err(|_| format!("{LIBRARY} has no DxcCreateInstance"))?;
        Ok(Self { create, _loaded: library })
    }

    fn compiler(&self) -> Result<Com<Compiler3Vtbl>, String> {
        let mut out = ptr::null_mut();
        // SAFETY: both GUIDs and the out pointer are valid for the call.
        let hr = unsafe { (self.create)(&CLSID_DXC_COMPILER, &IID_COMPILER3, &raw mut out) };
        if hr < 0 {
            return Err(format!("DXC made no compiler (HRESULT {hr:#010x})"));
        }
        // SAFETY: a successful DxcCreateInstance hands over an IDxcCompiler3 reference.
        unsafe { Com::from_raw(out) }.ok_or_else(|| "DXC made no compiler".to_owned())
    }

    pub(crate) fn version(&self) -> Result<String, String> {
        const MISSING: &str = "DXC reports no version";
        let info = self.compiler()?.query::<VersionInfo2Vtbl>(&IID_VERSION_INFO2).ok_or(MISSING)?;
        let (mut major, mut minor, mut _commits, mut hash) = (0, 0, 0, ptr::null_mut());
        // SAFETY: the out pointers are valid; a returned hash is a NUL-terminated task-allocated string.
        unsafe {
            if (info.vtbl().version)(info.this(), &raw mut major, &raw mut minor) < 0
                || (info.vtbl().commit)(info.this(), &raw mut _commits, &raw mut hash) < 0
                || hash.is_null()
            {
                return Err(MISSING.into());
            }
            let text = std::ffi::CStr::from_ptr(hash).to_string_lossy().into_owned();
            free_task_memory(hash);
            Ok(format!("{major}.{minor} {text}"))
        }
    }

    pub(crate) fn compile(&self, source: &str, arguments: &[String]) -> Result<Vec<u8>, String> {
        let compiler = self.compiler()?;
        let wide: Vec<Vec<WideChar>> = arguments.iter().map(|argument| wide(argument)).collect();
        let pointers: Vec<*const WideChar> = wide.iter().map(|argument| argument.as_ptr()).collect();
        let buffer = Buffer { ptr: source.as_ptr().cast(), size: source.len(), encoding: CP_UTF8 };
        let mut out = ptr::null_mut();
        // SAFETY: the source, the NUL-terminated arguments and the out pointer outlive the call.
        let hr = unsafe {
            (compiler.vtbl().compile)(
                compiler.this(),
                &raw const buffer,
                pointers.as_ptr(),
                pointers.len() as u32,
                ptr::null_mut(),
                &IID_RESULT,
                &raw mut out,
            )
        };
        // SAFETY: a successful Compile hands over an IDxcResult reference.
        let result = (hr >= 0).then(|| unsafe { Com::<ResultVtbl>::from_raw(out) }).flatten();
        let Some(result) = result else {
            return Err(format!("DXC did not compile (HRESULT {hr:#010x})"));
        };
        let mut status = 0;
        // SAFETY: the result is live, and each successful call hands over one blob reference.
        unsafe {
            if (result.vtbl().status)(result.this(), &raw mut status) < 0 {
                return Err("DXC gave no status".into());
            }
            if status < 0 {
                let mut errors = ptr::null_mut();
                let text = match ((result.vtbl().errors)(result.this(), &raw mut errors) >= 0)
                    .then(|| Com::<BlobVtbl>::from_raw(errors))
                    .flatten()
                {
                    Some(blob) => String::from_utf8_lossy(&blob_bytes(&blob)).trim_end_matches('\0').to_owned(),
                    None => String::new(),
                };
                return Err(if text.is_empty() { format!("HRESULT {status:#010x}") } else { text });
            }
            let mut object = ptr::null_mut();
            if (result.vtbl().result)(result.this(), &raw mut object) < 0 {
                return Err("DXC gave no object".into());
            }
            let blob = Com::<BlobVtbl>::from_raw(object).ok_or("DXC gave no object")?;
            Ok(blob_bytes(&blob))
        }
    }
}
