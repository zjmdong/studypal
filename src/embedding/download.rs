//! Each source must serve the same pinned artifacts. Never load a partial download.
use super::{checksum, verified, FILES, REV};
use anyhow::{bail, ensure, Result};
use reqwest::Client;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::Duration,
};

const SOURCES: [&str; 2] = ["https://hf-mirror.com", "https://huggingface.co"];

struct Artifact {
    remote: &'static str,
    size: u64,
    hash: &'static str,
}

pub(super) async fn fetch(dir: &Path, progress: impl Fn(u64) + Send + Sync) -> Result<()> {
    fs::create_dir_all(dir)?;
    let client = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(600))
        .build()?;
    let mut complete = 0;
    for (remote, size, hash) in FILES {
        let file = Artifact { remote, size, hash };
        file.fetch(dir, &client, &SOURCES, |bytes| progress(complete + bytes))
            .await?;
        complete += size;
        progress(complete);
    }
    Ok(())
}

impl Artifact {
    async fn fetch(
        &self,
        dir: &Path,
        client: &Client,
        sources: &[&str],
        progress: impl Fn(u64),
    ) -> Result<()> {
        let path = dir.join(self.remote.rsplit('/').next().unwrap());
        let existing = path.clone();
        let (size, hash) = (self.size, self.hash);
        if tokio::task::spawn_blocking(move || verified(&existing, size, hash)).await?? {
            return Ok(());
        }
        if path.is_file() {
            fs::remove_file(&path)?;
        }
        for source in sources {
            progress(0);
            let url = format!(
                "{source}/Xenova/multilingual-e5-small/resolve/{REV}/{}",
                self.remote
            );
            let result = self
                .transfer(client, &url, &path, &progress, fs::File::write_all)
                .await;
            match result {
                Ok(()) => return Ok(()),
                // Changing the mirror cannot fix a local disk failure.
                Err(e) if e.is::<io::Error>() => return Err(e),
                Err(_) => continue,
            }
        }
        bail!("no source supplied a verified model file")
    }

    async fn transfer(
        &self,
        client: &Client,
        url: &str,
        path: &Path,
        progress: &impl Fn(u64),
        write: impl Fn(&mut fs::File, &[u8]) -> io::Result<()>,
    ) -> Result<()> {
        let mut response = client.get(url).send().await?.error_for_status()?;
        // Dropping this future on cancellation also drops and unlinks the staging file.
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
        let mut written = 0;
        let mut next = 1;
        let mut digest = Sha256::new();
        while let Some(chunk) = response.chunk().await? {
            written += chunk.len() as u64;
            ensure!(written <= self.size, "oversized model file");
            write(tmp.as_file_mut(), &chunk)?;
            digest.update(&chunk);
            if written >= next && written < self.size {
                progress(written);
                next = written + 256 * 1024;
            }
        }
        ensure!(written == self.size, "truncated model file");
        ensure!(checksum(digest) == self.hash, "model checksum mismatch");
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
        net::TcpListener,
    };

    const FILE: Artifact = Artifact {
        remote: "onnx/model.bin",
        size: 3,
        hash: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    };
    const GOOD: &str = "200 OK\r\nContent-Length: 3\r\n\r\nabc";
    const OFFLINE: &str = "503 Unavailable\r\nContent-Length: 0\r\n\r\n";

    fn client() -> Client {
        Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap()
    }

    // A single loopback server with two routes. Neither DNS nor an outside proxy is used.
    struct Mock {
        mirror: String,
        upstream: String,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl Mock {
        async fn new(first: &'static str, second: &'static str) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let root = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = requests.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let mut stream = BufReader::new(stream);
                    let mut line = String::new();
                    if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                        continue;
                    }
                    let path = line.split_whitespace().nth(1).unwrap().to_owned();
                    log.lock().unwrap().push(path.clone());
                    loop {
                        line.clear();
                        if stream.read_line(&mut line).await.unwrap_or(0) == 0 || line == "\r\n" {
                            break;
                        }
                    }
                    let reply = if path.starts_with("/mirror") {
                        first
                    } else {
                        second
                    };
                    let response = format!(
                        "HTTP/1.1 {}",
                        reply.replacen("\r\n", "\r\nConnection: close\r\n", 1)
                    );
                    let _ = stream.write_all(response.as_bytes()).await;
                    if reply.ends_with("\r\n\r\na") {
                        // Keep the last two bytes pending until the test cancels the download.
                        let _ = stream.read_line(&mut line).await;
                    }
                }
            });
            Self {
                mirror: format!("{root}/mirror"),
                upstream: format!("{root}/upstream"),
                requests,
            }
        }

        async fn fetch(&self, dir: &Path, progress: impl Fn(u64)) -> Result<()> {
            FILE.fetch(dir, &client(), &[&self.mirror, &self.upstream], progress)
                .await
        }

        fn check(&self, expected: &[&str]) {
            let path = format!("Xenova/multilingual-e5-small/resolve/{REV}/onnx/model.bin");
            let expected: Vec<_> = expected.iter().map(|s| format!("/{s}/{path}")).collect();
            assert_eq!(*self.requests.lock().unwrap(), expected);
        }
    }

    #[tokio::test]
    async fn only_mirror_available_and_valid_cache_reused() {
        let dir = tempfile::tempdir().unwrap();
        let server = Mock::new(GOOD, OFFLINE).await;
        server.fetch(dir.path(), |_| {}).await.unwrap();
        server.fetch(dir.path(), |_| {}).await.unwrap();
        server.check(&["mirror"]);
        assert_eq!(fs::read(dir.path().join("model.bin")).unwrap(), b"abc");
    }

    #[tokio::test]
    async fn only_upstream_available() {
        let dir = tempfile::tempdir().unwrap();
        let server = Mock::new(OFFLINE, GOOD).await;
        server.fetch(dir.path(), |_| {}).await.unwrap();
        server.check(&["mirror", "upstream"]);
        assert_eq!(fs::read(dir.path().join("model.bin")).unwrap(), b"abc");
    }

    #[tokio::test]
    async fn neither_source_available() {
        let dir = tempfile::tempdir().unwrap();
        let server = Mock::new(OFFLINE, OFFLINE).await;
        assert!(server.fetch(dir.path(), |_| {}).await.is_err());
        server.check(&["mirror", "upstream"]);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn truncated_and_wrong_hash_never_published() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("model.bin"), b"old").unwrap();
        let server = Mock::new(
            "200 OK\r\nContent-Length: 2\r\n\r\nab",
            "200 OK\r\nContent-Length: 3\r\n\r\nbad",
        )
        .await;
        assert!(server.fetch(dir.path(), |_| {}).await.is_err());
        server.check(&["mirror", "upstream"]);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn cancellation_removes_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let server = Mock::new("200 OK\r\nContent-Length: 3\r\n\r\na", GOOD).await;
        let started = tokio::sync::Notify::new();
        tokio::select! {
            result = server.fetch(dir.path(), |n| if n == 1 { started.notify_one() }) => {
                panic!("unexpected completion: {result:?}")
            }
            _ = started.notified() => {}
        }
        server.check(&["mirror"]);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn disk_full_removes_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let server = Mock::new(GOOD, OFFLINE).await;
        let path = dir.path().join("model.bin");
        let err = FILE
            .transfer(&client(), &server.mirror, &path, &|_| {}, |f, data| {
                f.write_all(&data[..1])?;
                Err(io::ErrorKind::StorageFull.into())
            })
            .await
            .unwrap_err();
        assert_eq!(
            err.downcast::<io::Error>().unwrap().kind(),
            io::ErrorKind::StorageFull
        );
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
