use crate::abi::{self, Bytes};
use crate::error::TranslationError;

use libloading::Library;
use sha2::{Digest, Sha256};

use std::collections::HashMap;
use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Mutex, OnceLock};

#[cfg(feature = "download")]
use crate::{
    DownloadProgress,
    model::{Callback, offline},
};
#[cfg(feature = "download")]
use std::{fs::OpenOptions, io::Write, time::Duration};

const MANIFEST: &str = include_str!("runtime-checksums.txt");
const RELEASE: &str = concat!("runtime-v", env!("CARGO_PKG_VERSION"));
const MAX_RUNTIME_BYTES: u64 = 512 * 1024 * 1024;

fn init_error(error: impl std::fmt::Display) -> TranslationError {
    TranslationError::InitError(error.to_string())
}

#[derive(Clone, Copy, Debug)]
struct Asset<'a> {
    #[cfg_attr(not(feature = "download"), allow(dead_code))]
    filename: &'a str,
    size: u64,
    sha256: &'a str,
}

fn platform() -> Result<(&'static str, &'static str), TranslationError> {
    if cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu")) {
        Ok(("x86_64-unknown-linux-gnu", "libtrad_runtime.so"))
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64", target_env = "gnu")) {
        Ok(("aarch64-unknown-linux-gnu", "libtrad_runtime.so"))
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Ok(("x86_64-apple-darwin", "libtrad_runtime.dylib"))
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Ok(("aarch64-apple-darwin", "libtrad_runtime.dylib"))
    } else if cfg!(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc")) {
        Ok(("x86_64-pc-windows-msvc", "trad_runtime.dll"))
    } else {
        Err(init_error("no official runtime for this target; use a compatible local runtime"))
    }
}

fn asset_for<'a>(
    manifest: &'a str,
    target: &str,
    name: &str,
) -> Result<Asset<'a>, TranslationError> {
    let expected_filename = format!("{target}-{name}");
    let mut found = None;

    for line in manifest.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut fields = line.split_whitespace();

        if fields.next() != Some(target) {
            continue;
        }

        let filename = fields.next().ok_or_else(|| init_error("invalid runtime manifest"))?;

        let size = fields
            .next()
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|n| *n > 0 && *n <= MAX_RUNTIME_BYTES)
            .ok_or_else(|| init_error("invalid runtime size"))?;

        let sha256 = fields.next().ok_or_else(|| init_error("missing runtime SHA-256"))?;

        if fields.next().is_some()
            || filename != expected_filename
            || sha256.len() != 64
            || !sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            || found.is_some()
        {
            return Err(init_error("invalid or duplicate runtime manifest entry"));
        }

        found = Some(Asset { filename, size, sha256 });
    }

    found.ok_or_else(|| {
        init_error(format!(
            "no pinned runtime for {target}; build native/ or install the release manifest"
        ))
    })
}

fn cache_root() -> Result<PathBuf, TranslationError> {
    if let Some(dir) = std::env::var_os("TRAD_CACHE_DIR") {
        let dir = PathBuf::from(dir);

        if !dir.is_absolute() {
            return Err(init_error("TRAD_CACHE_DIR must be absolute"));
        }

        Ok(dir)
    } else {
        dirs::cache_dir()
            .map(|p| p.join("trad"))
            .ok_or_else(|| init_error("cache directory unavailable"))
    }
}

fn installed_path() -> Result<(PathBuf, Asset<'static>), TranslationError> {
    let (target, name) = platform()?;
    let asset = asset_for(MANIFEST, target, name)?;
    let path =
        cache_root()?.join("runtime").join(RELEASE).join(target).join(asset.sha256).join(name);

    Ok((path, asset))
}

fn verify(path: &Path, asset: Asset<'_>) -> io::Result<bool> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() != asset.size {
        return Ok(false);
    }

    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut count = 0u64;

    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }

        count += n as u64;
        if count > asset.size {
            return Ok(false);
        }

        hasher.update(&buf[..n]);
    }

    Ok(count == asset.size && format!("{:x}", hasher.finalize()) == asset.sha256)
}

fn cache_valid(path: &Path, asset: Asset<'_>) -> Result<bool, TranslationError> {
    match verify(path, asset) {
        Ok(valid) => Ok(valid),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

#[cfg(feature = "download")]
fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }

    builder.create(path)
}

#[cfg(feature = "download")]
fn install(
    path: &Path,
    asset: Asset<'_>,
    callback: Option<&Callback>,
) -> Result<(), TranslationError> {
    if cache_valid(path, asset)? {
        return Ok(());
    }

    if offline() {
        return Err(init_error(format!(
            "offline: missing or invalid runtime at {}",
            path.display()
        )));
    }

    let parent = path.parent().ok_or_else(|| init_error("invalid runtime cache path"))?;
    private_dir(parent)?;

    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(parent.join("install.lock"))?;

    lock.lock()?;

    if cache_valid(path, asset)? {
        return Ok(());
    }

    let partial = parent.join("runtime.part");
    match fs::remove_file(&partial) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }

    let url =
        format!("https://github.com/nehu3n/trad/releases/download/{RELEASE}/{}", asset.filename);
    let result = (|| -> Result<(), TranslationError> {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(30))
            .timeout_read(Duration::from_secs(60))
            .timeout_write(Duration::from_secs(30))
            .build();

        let response = agent
            .get(&url)
            .call()
            .map_err(|e| TranslationError::DownloadError(format!("runtime: {e}")))?;

        let total = asset.size as usize;

        if let Some(cb) = callback {
            cb(DownloadProgress::Started { file: asset.filename.into(), total_bytes: total });
        }

        let mut reader = response.into_reader().take(asset.size + 1);
        let mut output = OpenOptions::new().write(true).create_new(true).open(&partial)?;

        let mut buf = [0u8; 64 * 1024];
        let mut downloaded = 0usize;
        let mut hasher = Sha256::new();

        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }

            downloaded += n;
            if downloaded > total {
                return Err(TranslationError::DownloadError("runtime exceeds pinned size".into()));
            }

            output.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);

            if let Some(cb) = callback {
                cb(DownloadProgress::Progress {
                    file: asset.filename.into(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                });
            }
        }

        if downloaded != total || format!("{:x}", hasher.finalize()) != asset.sha256 {
            return Err(TranslationError::DownloadError("runtime size or SHA-256 mismatch".into()));
        }

        output.sync_all()?;
        drop(output);

        if path.exists() {
            fs::remove_file(path)?;
        }

        fs::rename(&partial, path)?;
        if let Some(cb) = callback {
            cb(DownloadProgress::Finished { file: asset.filename.into() });
        }

        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }

    result
}

pub(crate) struct Runtime {
    _library: Library,
    create: abi::Create,
    translate: abi::Translate,
    destroy: abi::Destroy,
}

impl Runtime {
    pub(crate) fn cached() -> Result<&'static Self, TranslationError> {
        let (path, asset) = installed_path()?;

        if !cache_valid(&path, asset)? {
            return Err(init_error("runtime absent or invalid; call setup() first"));
        }

        // SAFETY: runtime is the pinned official asset, in a trusted user cache.
        unsafe { Self::load_trusted(&path) }
    }

    #[cfg(feature = "download")]
    pub(crate) fn setup(callback: Option<&Callback>) -> Result<&'static Self, TranslationError> {
        let (path, asset) = installed_path()?;

        install(&path, asset, callback)?;
        Self::cached()
    }

    pub(crate) unsafe fn load_trusted(path: &Path) -> Result<&'static Self, TranslationError> {
        static LOADED: OnceLock<Mutex<HashMap<PathBuf, &'static Runtime>>> = OnceLock::new();

        let path = fs::canonicalize(path)?;
        let mut loaded = LOADED
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
            .map_err(|_| init_error("runtime registry poisoned"))?;

        if let Some(&runtime) = loaded.get(&path) {
            return Ok(runtime);
        }

        // SAFETY: caller must guarantee this is trusted code with the correct ABI.
        #[cfg(windows)]
        let library: Library = unsafe {
            use libloading::os::windows::{
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
                Library as WinLibrary,
            };

            WinLibrary::load_with_flags(
                &path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
            .map_err(init_error)?
            .into()
        };

        #[cfg(not(windows))]
        let library = unsafe { Library::new(&path) }.map_err(init_error)?;

        // SAFETY: these exact symbol types are defined in the shared ABI module.
        let version = *unsafe { library.get::<abi::AbiVersion>(b"trad_runtime_abi_version\0") }
            .map_err(init_error)?;

        let actual = unsafe { version() };
        if actual != abi::VERSION {
            return Err(init_error(format!("runtime ABI {actual}, expected {}", abi::VERSION)));
        }

        let create =
            *unsafe { library.get::<abi::Create>(b"trad_runtime_create\0") }.map_err(init_error)?;

        let translate = *unsafe { library.get::<abi::Translate>(b"trad_runtime_translate\0") }
            .map_err(init_error)?;

        let destroy = *unsafe { library.get::<abi::Destroy>(b"trad_runtime_destroy\0") }
            .map_err(init_error)?;

        let runtime: &'static Runtime =
            Box::leak(Box::new(Self { _library: library, create, translate, destroy }));

        loaded.insert(path, runtime);
        Ok(runtime)
    }

    pub(crate) fn create(&'static self, path: &Path) -> Result<Engine, TranslationError> {
        let path = path.to_str().ok_or_else(|| init_error("invalid UTF-8 model path"))?;

        let mut bytes = Vec::<u8>::new();
        // SAFETY: all buffers remain alive during the synchronous call.
        let handle = unsafe { (self.create)(Bytes::from_str(path), receive, context(&mut bytes)) };
        let handle = NonNull::new(handle)
            .ok_or_else(|| init_error(message(bytes, "runtime initialization failed")))?;

        Ok(Engine { runtime: self, handle })
    }
}

fn context(bytes: &mut Vec<u8>) -> *mut c_void {
    (bytes as *mut Vec<u8>).cast()
}

unsafe extern "C" fn receive(context: *mut c_void, bytes: Bytes) {
    // SAFETY: the context points to our Vec and the ABI supplies a valid
    // borrowed buffer. The data is copied before returning to the runtime.
    let output = unsafe { &mut *context.cast::<Vec<u8>>() };
    output.extend_from_slice(unsafe { bytes.as_slice() });
}

fn message(bytes: Vec<u8>, fallback: &str) -> String {
    if bytes.is_empty() { fallback.into() } else { String::from_utf8_lossy(&bytes).into_owned() }
}

pub(crate) struct Engine {
    runtime: &'static Runtime,
    handle: NonNull<c_void>,
}

// SAFETY: the exact ABI implements the handle with a Send + Sync CT2
// Translator (checked in native/src/lib.rs). Arc keeps it alive for calls.
unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    pub(crate) fn translate(
        &self,
        text: &str,
        source: &str,
        target: &str,
    ) -> Result<String, TranslationError> {
        let mut bytes = Vec::<u8>::new();
        let code = unsafe {
            (self.runtime.translate)(
                self.handle.as_ptr(),
                Bytes::from_str(text),
                Bytes::from_str(source),
                Bytes::from_str(target),
                receive,
                context(&mut bytes),
            )
        };

        if code != abi::OK {
            return Err(TranslationError::TranslationFailed(message(
                bytes,
                "runtime translation failed",
            )));
        }

        String::from_utf8(bytes).map_err(|e| TranslationError::TranslationFailed(e.to_string()))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // SAFETY: this is the unique owner of this handle.
        unsafe { (self.runtime.destroy)(self.handle.as_ptr()) };
    }
}
