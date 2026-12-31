//! On-demand multilingual E5. No student text leaves this process.
use anyhow::{anyhow, ensure, Result};
use ort::{session::Session, value::TensorRef};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use studypal_harness::embedding::{normalize, Embedder, Input, Vector, DIM};
use tauri::{Emitter, Manager};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use tokenizers::{Tokenizer, TruncationParams};

mod download;
#[cfg(test)]
#[path = "../crates/harness/tests/memory_eval_real/deepseek.rs"]
mod memory_live;
#[cfg(test)]
#[path = "../crates/harness/tests/memory_eval_real/retrieval.rs"]
mod real_retrieval;

pub const VERSION: &str = "multilingual-e5-small:int8:761b726d";
const REV: &str = "761b726dd34fb83930e26aab4e9ac3899aa1fa78";
const FILES: [(&str, u64, &str); 2] = [
    (
        "tokenizer.json",
        17082730,
        "0b44a9d7b51c3c62626640cda0e2c2f70fdacdc25bbbd68038369d14ebdf4c39",
    ),
    (
        "onnx/model_quantized.onnx",
        118308185,
        "f80102d3f2a1229f387d3c81909990d8945513e347b0eab049f7de3c6f98c193",
    ),
];
fn checksum(hash: Sha256) -> String {
    use std::fmt::Write;
    let mut hex = String::with_capacity(64);
    for byte in hash.finalize() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}
fn verified(path: &Path, size: u64, hash: &str) -> Result<bool> {
    if !path.is_file() || fs::metadata(path)?.len() != size {
        return Ok(false);
    }
    let mut src = fs::File::open(path)?;
    let mut buf = vec![0; 65536];
    let mut digest = Sha256::new();
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(checksum(digest) == hash)
}
async fn install(dir: PathBuf, progress: impl Fn(u64) + Send + Sync) -> Result<LocalModel> {
    download::fetch(&dir, progress).await?;
    Ok(LocalModel::new(dir))
}

/// How long the model stays in memory after its last use.
const KEEP: Duration = Duration::from_secs(120);

/// Takes several hundred megabytes while it is loaded, so that happens at its first use
/// and is undone when nobody needs it for a while.
pub struct LocalModel {
    dir: PathBuf,
    loaded: Arc<Mutex<Option<Loaded>>>,
}
struct Loaded {
    tokenizer: Tokenizer,
    session: Session,
    used: Instant,
}
impl LocalModel {
    fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            loaded: Default::default(),
        }
    }
    /// Frees the model `KEEP` after its last use.
    fn watch(&self) -> Result<()> {
        let loaded = Arc::downgrade(&self.loaded);
        std::thread::Builder::new()
            .name("memory model".into())
            .spawn(move || {
                let mut wait = KEEP;
                loop {
                    std::thread::sleep(wait);
                    let Some(loaded) = loaded.upgrade() else {
                        return;
                    };
                    let mut slot = loaded.lock().unwrap_or_else(|p| p.into_inner());
                    let Some(model) = slot.as_ref() else {
                        return;
                    };
                    wait = KEEP.saturating_sub(model.used.elapsed());
                    if wait.is_zero() {
                        *slot = None;
                        #[cfg(target_os = "macos")]
                        crate::native::return_memory();
                        return;
                    }
                }
            })?;
        Ok(())
    }
}
impl Loaded {
    fn open(dir: &Path) -> Result<Self> {
        #[cfg(target_os = "macos")]
        crate::native::init_ort()?;
        let (tokenizer, session) = std::thread::scope(|s| {
            let tokenizer = s.spawn(|| Self::tokenizer(dir));
            let session = Self::session(dir);
            (tokenizer.join(), session)
        });
        let tokenizer = tokenizer.map_err(|_| anyhow!("tokenizer unavailable"))??;
        #[cfg(target_os = "macos")]
        crate::native::return_memory();
        Ok(Self {
            tokenizer,
            session: session?,
            used: Instant::now(),
        })
    }
    fn tokenizer(dir: &Path) -> Result<Tokenizer> {
        let mut tokenizer =
            Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!(e))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: 512,
                ..Default::default()
            }))
            .map_err(|e| anyhow!(e))?;
        Ok(tokenizer)
    }
    fn session(dir: &Path) -> Result<Session> {
        Ok(Session::builder()?
            .with_intra_threads(2)?
            .with_intra_op_spinning(false)?
            .commit_from_file(dir.join("model_quantized.onnx"))?)
    }
}
impl Embedder for LocalModel {
    fn version(&self) -> &str {
        VERSION
    }
    fn encode(&self, kind: Input, text: &str) -> Result<Vector> {
        let input = kind.prefixed(text);
        let mut slot = self
            .loaded
            .lock()
            .map_err(|_| anyhow!("model unavailable"))?;
        if slot.is_none() {
            let model = Loaded::open(&self.dir)?;
            self.watch()?;
            *slot = Some(model);
        }
        let model = slot.as_mut().unwrap();
        model.used = Instant::now();
        let tokens = model
            .tokenizer
            .encode(input, true)
            .map_err(|e| anyhow!(e))?;
        let ids: Vec<i64> = tokens.get_ids().iter().map(|&v| i64::from(v)).collect();
        let shape = [1, ids.len()];
        // One sequence per call, so there is no padding to exclude from mean pooling.
        let mask = vec![1_i64; ids.len()];
        let types = vec![0_i64; ids.len()];
        let session = &mut model.session;
        let mut inputs = vec![];
        for entry in &session.inputs {
            let data = match entry.name.as_str() {
                "input_ids" => &ids,
                "attention_mask" => &mask,
                "token_type_ids" => &types,
                _ => return Err(anyhow!("unknown model input")),
            };
            inputs.push(TensorRef::from_array_view((shape, data.as_slice()))?.into());
        }
        let outputs = session.run(inputs.as_slice())?;
        let (shape, values) = outputs[0].try_extract_tensor::<f32>()?;
        ensure!(
            **shape == [1, ids.len() as i64, DIM as i64],
            "unexpected hidden size"
        );
        let mut pooled = [0.; DIM];
        for row in values.as_chunks::<DIM>().0 {
            for (sum, x) in pooled.iter_mut().zip(row) {
                *sum += *x;
            }
        }
        normalize(&mut pooled)?;
        Ok(pooled)
    }
}
static MODEL: tokio::sync::OnceCell<Arc<LocalModel>> = tokio::sync::OnceCell::const_new();

pub fn current() -> Option<&'static dyn Embedder> {
    MODEL.get().map(|m| m.as_ref() as &dyn Embedder)
}

const TOTAL: u64 = FILES[0].1 + FILES[1].1;
const UNAVAILABLE: &str = "记忆模型未能下载或校验，请检查网络和磁盘空间后重试。";

#[derive(Clone, Copy, serde::Serialize, Debug, PartialEq)]
pub struct Progress {
    state: &'static str,
    received: u64,
    total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<&'static str>,
}

impl Progress {
    fn new(state: &'static str, received: u64) -> Self {
        Self {
            state,
            received,
            total: TOTAL,
            error: (state == "failed").then_some(UNAVAILABLE),
        }
    }
}

pub struct Downloads {
    // Order setting reads, cancellation and completion. Never hold this lock during I/O
    // to the model host or while opening the ONNX session.
    active: tokio::sync::Mutex<Option<CancellationToken>>,
    status: watch::Sender<Progress>,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            active: Default::default(),
            status: watch::channel(Progress::new("missing", 0)).0,
        }
    }
}

fn publish(app: &tauri::AppHandle, next: Progress) {
    app.state::<Downloads>().status.send_replace(next);
    let _ = app.emit("memory_model", next);
}

async fn run(app: tauri::AppHandle, token: CancellationToken) {
    let load = async {
        let root = crate::test_mode::data_dir()
            .or_else(|| app.path().app_data_dir().ok())
            .ok_or_else(|| anyhow!(UNAVAILABLE))?;
        MODEL
            .get_or_try_init(|| async {
                let model = install(root.join("memory-model").join(REV), |bytes| {
                    let state = app.state::<Downloads>();
                    state.status.send_if_modified(|value| {
                        if token.is_cancelled() {
                            return false;
                        }
                        *value = Progress::new("downloading", bytes);
                        let _ = app.emit("memory_model", *value);
                        true
                    });
                })
                .await?;
                Ok::<_, anyhow::Error>(Arc::new(model))
            })
            .await
    };
    let result = tokio::select! {
        biased;
        _ = token.cancelled() => return,
        value = load => value,
    };
    let downloads = app.state::<Downloads>();
    let mut active = downloads.active.lock().await;
    if token.is_cancelled() {
        return;
    }
    *active = None;
    match result {
        Ok(model) => {
            publish(&app, Progress::new("ready", TOTAL));
            let db = app.state::<crate::conversations::Database>();
            let _ = db.refresh(model.clone()).await;
        }
        Err(_) => {
            let received = downloads.status.borrow().received;
            publish(&app, Progress::new("failed", received));
        }
    }
}

/// Startup, opening the board and an explicit retry all share a single transfer.
pub async fn sync(app: &tauri::AppHandle, setting_changed: bool) -> Result<(), String> {
    let downloads = app.state::<Downloads>();
    let mut active = downloads.active.lock().await;
    let db = app.state::<crate::conversations::Database>();
    if !crate::conversations::board::memory_enabled(db.clone()).await? {
        if let Some(token) = active.take() {
            token.cancel();
        }
        if MODEL.get().is_none() {
            publish(app, Progress::new("missing", 0));
        }
        return Ok(());
    }
    if active.is_some() {
        return Ok(());
    }
    if let Some(model) = MODEL.get() {
        if setting_changed || downloads.status.borrow().state != "ready" {
            publish(app, Progress::new("ready", TOTAL));
            db.refresh(model.clone()).await?;
        }
        return Ok(());
    }
    let token = CancellationToken::new();
    *active = Some(token.clone());
    publish(app, Progress::new("downloading", 0));
    tauri::async_runtime::spawn(run(app.clone(), token));
    Ok(())
}

#[tauri::command]
pub fn memory_model_state(downloads: tauri::State<'_, Downloads>) -> Progress {
    *downloads.status.borrow()
}

#[tauri::command]
pub async fn prepare_memory_model(app: tauri::AppHandle) -> Result<String, String> {
    let mut rx = app.state::<Downloads>().status.subscribe();
    sync(&app, false).await?;
    let result = rx
        .wait_for(|p| p.state != "downloading")
        .await
        .map_err(|_| UNAVAILABLE)?;
    match result.state {
        "ready" => Ok(VERSION.into()),
        "missing" => Err("记忆已关闭".into()),
        _ => Err(UNAVAILABLE.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_corrupt_files() {
        let f = tempfile::NamedTempFile::new().unwrap();
        fs::write(f.path(), "abc").unwrap();
        assert!(!verified(f.path(), 3, FILES[0].2).unwrap());
        assert!(!verified(f.path(), 123, FILES[1].2).unwrap());
    }

    #[test]
    #[ignore = "requires the pinned local E5 files and two minutes"]
    fn leaves_memory_when_idle() {
        let dir = PathBuf::from(std::env::var_os("STUDYPAL_E5_FIXTURE").unwrap());
        let model = LocalModel::new(dir);
        assert!(model.loaded.lock().unwrap().is_none());
        let before = model.encode(Input::Query, "判别式").unwrap();
        assert!(model.loaded.lock().unwrap().is_some());
        std::thread::sleep(KEEP + Duration::from_secs(2));
        assert!(model.loaded.lock().unwrap().is_none());
        assert_eq!(before, model.encode(Input::Query, "判别式").unwrap());
    }

    #[tokio::test]
    #[ignore = "requires the pinned local E5 files"]
    async fn chinese_recall() {
        let dir = PathBuf::from(std::env::var_os("STUDYPAL_E5_FIXTURE").unwrap());
        for (remote, size, hash) in FILES {
            assert!(verified(&dir.join(remote.rsplit('/').next().unwrap()), size, hash).unwrap());
        }
        let model = install(dir, |_| {}).await.unwrap();
        let start = Instant::now();
        model.encode(Input::Query, "预热").unwrap();
        println!("first use: {:?}", start.elapsed());
        let start = Instant::now();
        model.encode(Input::Query, "再来一次").unwrap();
        println!("later use: {:?}", start.elapsed());
        let cases = [
            ("一元二次方程如何求根", "解二次方程时我总忘记判别式"),
            ("怎样分解多项式", "因式分解先提公因式再套公式"),
            ("唐代诗人的代表作", "李白的《静夜思》描绘了思乡之情"),
            ("牛顿定律怎么用", "物理题先分析物体受力与加速度"),
            ("植物怎样制造养分", "叶绿体通过光合作用产生有机物"),
            ("英语动词过去式", "一般过去时中的不规则动词需要背诵"),
            ("三角形面积", "几何题的三角形面积等于底乘高除以二"),
            ("化学反应方程式", "化学方程式配平要保证原子守恒"),
            ("中国古代王朝", "历史课复习秦汉至明清的朝代更替"),
            ("Python循环", "用编程语言写一个for循环遍历数组"),
        ];
        let docs: Vec<_> = cases
            .iter()
            .map(|(_, t)| model.encode(Input::Passage, t).unwrap())
            .collect();
        let mut hits = [0, 0];
        for (expected, (q, _)) in cases.iter().enumerate() {
            let query = model.encode(Input::Query, q).unwrap();
            let mut rank: Vec<_> = docs
                .iter()
                .enumerate()
                .map(|(i, d)| (i, d.iter().zip(query).map(|(x, y)| x * y).sum::<f32>()))
                .collect();
            rank.sort_by(|a, b| b.1.total_cmp(&a.1));
            hits[0] += usize::from(rank[0].0 == expected);
            hits[1] += usize::from(rank[..5].iter().any(|v| v.0 == expected));
        }
        println!("Chinese n={} R@1={} R@5={}", cases.len(), hits[0], hits[1]);
        assert!(hits[1] >= 8);
    }
}
