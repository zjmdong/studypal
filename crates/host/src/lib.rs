//! Stands in for Tauri when the backend runs under a native interface. It has the same
//! names as the part of Tauri the backend uses, so those sources build unchanged.
pub use reqwest::Url;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::{
    any::{Any, TypeId},
    collections::HashMap,
    future::Future,
    marker::PhantomData,
    ops::Deref,
    path::PathBuf,
    pin::Pin,
    sync::{Arc, RwLock},
};
pub use studypal_host_macros::{command, generate_handler};

pub type Pending = Pin<Box<dyn Future<Output = Result<Value, Value>> + Send>>;

#[derive(Debug)]
pub struct Error(String);
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What reaches the interface outside of command replies.
pub enum Message<'a> {
    Event(&'a str, &'a Value),
    Channel(u64, &'a Value),
    Bytes(u64, &'a [u8]),
}
type Sink = dyn Fn(Message<'_>) + Send + Sync;

pub struct Version(String);
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
pub struct PackageInfo {
    pub version: Version,
}

struct Inner {
    states: RwLock<HashMap<TypeId, Arc<dyn Any + Send + Sync>>>,
    package: PackageInfo,
    identifier: String,
    sink: Box<Sink>,
}
#[derive(Clone)]
pub struct AppHandle(Arc<Inner>);
impl AppHandle {
    pub fn new(
        identifier: &str,
        version: &str,
        sink: impl Fn(Message<'_>) + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(Inner {
            states: RwLock::default(),
            package: PackageInfo {
                version: Version(version.into()),
            },
            identifier: identifier.into(),
            sink: Box::new(sink),
        }))
    }
    pub fn package_info(&self) -> &PackageInfo {
        &self.0.package
    }
    /// The interface quits as usual and opens the app again.
    pub fn restart(&self) -> ! {
        let _ = self.emit("restart", ());
        loop {
            std::thread::park();
        }
    }
}

pub struct State<'r, T>(Arc<T>, PhantomData<&'r T>);
impl<T> Clone for State<'_, T> {
    fn clone(&self) -> Self {
        Self(self.0.clone(), PhantomData)
    }
}
impl<T> Deref for State<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

pub struct Paths<'a>(&'a str);
#[cfg(target_os = "macos")]
impl Paths<'_> {
    fn home(&self, rest: &str) -> Result<PathBuf> {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join(rest))
            .ok_or_else(|| Error("no home folder".into()))
    }
    pub fn app_data_dir(&self) -> Result<PathBuf> {
        Ok(self.home("Library/Application Support")?.join(self.0))
    }
    /// The same folder on macOS. Only release builds of the shared code ask for it.
    pub fn app_local_data_dir(&self) -> Result<PathBuf> {
        self.app_data_dir()
    }
    pub fn app_log_dir(&self) -> Result<PathBuf> {
        Ok(self.home("Library/Logs")?.join(self.0))
    }
    pub fn download_dir(&self) -> Result<PathBuf> {
        self.home("Downloads")
    }
    pub fn desktop_dir(&self) -> Result<PathBuf> {
        self.home("Desktop")
    }
}

/// The same folders as Tauri.
#[cfg(windows)]
impl Paths<'_> {
    fn known(&self, id: &windows_sys::core::GUID) -> Result<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::{System::Com::CoTaskMemFree, UI::Shell::SHGetKnownFolderPath};
        let mut text = std::ptr::null_mut();
        // SAFETY: on success `text` is a NUL-terminated string. It is freed in either case.
        unsafe {
            let code = SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut text);
            let folder = (code == 0).then(|| {
                let length = (0..).take_while(|&i| *text.add(i) != 0).count();
                std::ffi::OsString::from_wide(std::slice::from_raw_parts(text, length)).into()
            });
            CoTaskMemFree(text.cast());
            folder.ok_or_else(|| Error(format!("folder not found: {code:#x}")))
        }
    }
    pub fn app_data_dir(&self) -> Result<PathBuf> {
        let folder = self.known(&windows_sys::Win32::UI::Shell::FOLDERID_RoamingAppData)?;
        Ok(folder.join(self.0))
    }
    pub fn app_local_data_dir(&self) -> Result<PathBuf> {
        let folder = self.known(&windows_sys::Win32::UI::Shell::FOLDERID_LocalAppData)?;
        Ok(folder.join(self.0))
    }
    pub fn app_log_dir(&self) -> Result<PathBuf> {
        Ok(self.app_local_data_dir()?.join("logs"))
    }
    pub fn download_dir(&self) -> Result<PathBuf> {
        self.known(&windows_sys::Win32::UI::Shell::FOLDERID_Downloads)
    }
    pub fn desktop_dir(&self) -> Result<PathBuf> {
        self.known(&windows_sys::Win32::UI::Shell::FOLDERID_Desktop)
    }
}

pub trait Manager {
    fn app_handle(&self) -> &AppHandle;
    fn manage<T: Send + Sync + 'static>(&self, value: T) {
        let mut states = self.app_handle().0.states.write().unwrap();
        states.insert(TypeId::of::<T>(), Arc::new(value));
    }
    fn state<T: Send + Sync + 'static>(&self) -> State<'_, T> {
        let states = self.app_handle().0.states.read().unwrap();
        let value = states.get(&TypeId::of::<T>()).cloned();
        let value = value.and_then(|v| v.downcast().ok());
        State(value.expect("state is managed before use"), PhantomData)
    }
    fn path(&self) -> Paths<'_> {
        Paths(&self.app_handle().0.identifier)
    }
}
impl Manager for AppHandle {
    fn app_handle(&self) -> &AppHandle {
        self
    }
}

pub trait Emitter: Manager {
    fn emit<S: Serialize + Clone>(&self, event: &str, data: S) -> Result<()> {
        let data = serde_json::to_value(data).map_err(|e| Error(e.to_string()))?;
        (self.app_handle().0.sink)(Message::Event(event, &data));
        Ok(())
    }
    fn emit_to<S: Serialize + Clone>(&self, _target: &str, event: &str, data: S) -> Result<()> {
        self.emit(event, data)
    }
}
impl<T: Manager> Emitter for T {}

/// The one main window. The backend only sends events through it.
pub struct WebviewWindow(AppHandle);
impl WebviewWindow {
    pub fn new(app: AppHandle) -> Self {
        Self(app)
    }
    pub fn label(&self) -> &str {
        "main"
    }
}
impl Manager for WebviewWindow {
    fn app_handle(&self) -> &AppHandle {
        &self.0
    }
}

pub mod ipc {
    use super::*;
    pub enum InvokeResponseBody {
        Json(String),
        Raw(Vec<u8>),
    }
    pub trait IpcResponse {
        fn body(self) -> Result<InvokeResponseBody>;
    }
    impl IpcResponse for InvokeResponseBody {
        fn body(self) -> Result<InvokeResponseBody> {
            Ok(self)
        }
    }
    impl<T: Serialize> IpcResponse for T {
        fn body(self) -> Result<InvokeResponseBody> {
            serde_json::to_string(&self)
                .map(InvokeResponseBody::Json)
                .map_err(|e| Error(e.to_string()))
        }
    }
    pub struct Channel<T = InvokeResponseBody> {
        app: AppHandle,
        id: u64,
        kind: PhantomData<fn(T)>,
    }
    impl<T> Clone for Channel<T> {
        fn clone(&self) -> Self {
            Self::new(self.app.clone(), self.id)
        }
    }
    impl<T> Channel<T> {
        pub(crate) fn new(app: AppHandle, id: u64) -> Self {
            Self {
                app,
                id,
                kind: PhantomData,
            }
        }
        pub fn send(&self, data: T) -> Result<()>
        where
            T: IpcResponse,
        {
            let sink = &self.app.0.sink;
            match data.body()? {
                InvokeResponseBody::Raw(bytes) => sink(Message::Bytes(self.id, &bytes)),
                InvokeResponseBody::Json(text) => {
                    let value = serde_json::from_str(&text).map_err(|e| Error(e.to_string()))?;
                    sink(Message::Channel(self.id, &value));
                }
            }
            Ok(())
        }
    }
}

/// One command call: its arguments, and the app that supplies the rest.
pub struct Call {
    pub app: AppHandle,
    args: Value,
}
impl Call {
    pub fn new(app: AppHandle, args: Value) -> Self {
        Self { app, args }
    }
    pub fn arg<T: DeserializeOwned>(&self, key: &str) -> std::result::Result<T, Value> {
        let value = self.args.get(key).cloned().unwrap_or(Value::Null);
        serde_json::from_value(value).map_err(|e| format!("invalid argument {key}: {e}").into())
    }
    pub fn channel<T>(&self, key: &str) -> std::result::Result<ipc::Channel<T>, Value> {
        Ok(ipc::Channel::new(self.app.clone(), self.arg(key)?))
    }
}
pub fn reply<T: Serialize>(value: T) -> std::result::Result<Value, Value> {
    serde_json::to_value(value).map_err(|e| e.to_string().into())
}

pub mod async_runtime {
    use std::{future::Future, sync::OnceLock};
    use tokio::{runtime::Runtime, task::JoinHandle};
    fn runtime() -> &'static Runtime {
        static RUNTIME: OnceLock<Runtime> = OnceLock::new();
        RUNTIME.get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .expect("async runtime")
        })
    }
    pub fn spawn<F>(task: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        runtime().spawn(task)
    }
    pub fn spawn_blocking<F, R>(task: F) -> JoinHandle<R>
    where
        F: FnOnce() -> R + Send + 'static,
        R: Send + 'static,
    {
        runtime().spawn_blocking(task)
    }
    pub fn block_on<F: Future>(task: F) -> F::Output {
        runtime().block_on(task)
    }
}
