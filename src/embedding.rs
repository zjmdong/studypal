//! On-demand multilingual E5. No student text leaves this process.
use anyhow::{anyhow, ensure, Result};
use ort::{session::Session, value::TensorRef};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use studypal_harness::embedding::{normalize, Embedder, Input, Vector, DIM};
use tauri::Manager;
use tokenizers::{Tokenizer, TruncationParams};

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
async fn install(dir: PathBuf) -> Result<LocalModel> {
    fs::create_dir_all(&dir)?;
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(std::time::Duration::from_secs(600))
        .build()?;
    for (remote, size, hash) in FILES {
        let name = remote.rsplit('/').next().unwrap();
        let path = dir.join(name);
        let existing = path.clone();
        if tokio::task::spawn_blocking(move || verified(&existing, size, hash)).await?? {
            continue;
        }
        let url =
            format!("https://huggingface.co/Xenova/multilingual-e5-small/resolve/{REV}/{remote}");
        let mut response = client.get(url).send().await?.error_for_status()?;
        let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
        let mut written = 0;
        let mut digest = Sha256::new();
        while let Some(chunk) = response.chunk().await? {
            written += chunk.len() as u64;
            ensure!(written <= size, "invalid model length");
            digest.update(&chunk);
            tmp.write_all(&chunk)?;
        }
        ensure!(
            written == size && checksum(digest) == hash,
            "model checksum mismatch"
        );
        tmp.persist(path)?;
    }
    tokio::task::spawn_blocking(move || LocalModel::open(&dir)).await?
}

pub struct LocalModel {
    tokenizer: Tokenizer,
    session: Mutex<Session>,
}
impl LocalModel {
    fn open(dir: &Path) -> Result<Self> {
        #[cfg(target_os = "macos")]
        crate::native::init_ort()?;
        let mut tokenizer =
            Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!(e))?;
        tokenizer
            .with_truncation(Some(TruncationParams {
                max_length: 512,
                ..Default::default()
            }))
            .map_err(|e| anyhow!(e))?;
        let session = Session::builder()?
            .with_intra_threads(2)?
            .with_intra_op_spinning(false)?
            .commit_from_file(dir.join("model_quantized.onnx"))?;
        Ok(Self {
            tokenizer,
            session: Mutex::new(session),
        })
    }
}
impl Embedder for LocalModel {
    fn version(&self) -> &str {
        VERSION
    }
    fn encode(&self, kind: Input, text: &str) -> Result<Vector> {
        let input = kind.prefixed(text);
        let tokens = self.tokenizer.encode(input, true).map_err(|e| anyhow!(e))?;
        let ids: Vec<i64> = tokens.get_ids().iter().map(|&v| i64::from(v)).collect();
        let shape = [1, ids.len()];
        // One sequence per call, so there is no padding to exclude from mean pooling.
        let mask = vec![1_i64; ids.len()];
        let types = vec![0_i64; ids.len()];
        let mut session = self
            .session
            .lock()
            .map_err(|_| anyhow!("model unavailable"))?;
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
pub fn cached(dir: &Path) -> bool {
    let path = dir.join("memory-model").join(REV);
    FILES
        .iter()
        .all(|(f, _, _)| path.join(f.rsplit('/').next().unwrap()).is_file())
}
pub async fn load(dir: PathBuf) -> Result<Arc<LocalModel>, String> {
    MODEL
        .get_or_try_init(|| async {
            install(dir.join("memory-model").join(REV))
                .await
                .map(Arc::new)
        })
        .await
        .cloned()
        .map_err(|_| "记忆模型未能下载或校验，请检查网络后重试。".into())
}

#[tauri::command]
pub async fn prepare_memory_model(app: tauri::AppHandle) -> Result<String, String> {
    let dir = crate::test_mode::data_dir()
        .or_else(|| app.path().app_data_dir().ok())
        .ok_or("无法打开模型目录")?;
    let model = load(dir).await?;
    app.state::<crate::conversations::Database>()
        .refresh(model.clone())
        .await?;
    Ok(model.version().into())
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

    #[tokio::test]
    #[ignore = "requires the pinned local E5 files"]
    async fn chinese_recall() {
        let dir = PathBuf::from(std::env::var_os("STUDYPAL_E5_FIXTURE").unwrap());
        for (remote, size, hash) in FILES {
            assert!(verified(&dir.join(remote.rsplit('/').next().unwrap()), size, hash).unwrap());
        }
        let model = install(dir).await.unwrap();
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
