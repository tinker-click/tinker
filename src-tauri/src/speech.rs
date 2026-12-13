//! Speech to text for apps (`speechRecognition`, `tk.speech`): Whisper models
//! downloaded on demand. The catalog, the models kept in a folder, the check
//! of a download and the engine are `tinker_core::speech`, shared with the
//! iOS and Android apps; this is the desktop's part: where the folder is, and
//! downloading (with resume). Nothing ships in TenKts: the files live in
//! `data_dir()/speech`, and the chosen model is `speech_model` in `config.toml`.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use tinker_core::speech::{Models, Plan, CANCELLED, CHANGED, MAX_BYTES, TOO_LARGE};

pub fn models() -> Models {
    Models::new(dir())
}

pub fn dir() -> PathBuf {
    crate::state::data_dir().join("speech")
}

/// The voice models apps speak with (`tinker_core::voices`), chosen as `voice_model`.
pub fn voice_models() -> Models {
    Models::voices(crate::state::data_dir().join("voices"))
}

/// Download `entry`, resuming what an earlier try left (`Range`). `progress(done,
/// total)` is called now and then; setting `cancel` stops it, keeping the
/// partial file. A model the person added from a link has no size yet (0): it
/// is what the server says, and at most `MAX_BYTES`.
pub async fn download(
    http: &reqwest::Client,
    models: &Models,
    entry: &tinker_core::speech::Entry,
    cancel: &AtomicBool,
    progress: impl Fn(u64, u64),
) -> Result<(), String> {
    use futures_util::StreamExt;
    use std::io::Write;
    let mut offset = models.resume_offset(entry);
    let mut restarted = false;
    loop {
        let mut req = http.get(&entry.url);
        if let Some(range) = Models::range_header(offset) {
            req = req.header(reqwest::header::RANGE, range);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("Could not download the speech model: {e}"))?;
        let range = resp
            .headers()
            .get(reqwest::header::CONTENT_RANGE)
            .and_then(|v| v.to_str().ok());
        let plan = Models::plan(entry, offset, resp.status().as_u16(), range)?;
        let append = match plan {
            Plan::Complete => return finish(models, entry).await,
            Plan::Restart if restarted || offset == 0 => return Err(CHANGED.into()),
            Plan::Restart => {
                models.discard_part(&entry.id);
                (offset, restarted) = (0, true);
                continue;
            }
            Plan::Fresh => {
                offset = 0;
                false
            }
            Plan::Append => true,
        };
        let total = match entry.size {
            0 => resp.content_length().unwrap_or(0),
            n => n,
        };
        if entry.size == 0 && total > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        let limit = if entry.size > 0 {
            entry.size
        } else {
            MAX_BYTES
        };
        let mut out = models.open_part(&entry.id, append)?;
        let (mut done, mut told) = (offset, offset);
        let mut stream = resp.bytes_stream();
        progress(done, total);
        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let chunk = chunk.map_err(|e| format!("Could not download the speech model: {e}"))?;
            done += chunk.len() as u64;
            if done > limit {
                drop(out);
                models.discard_part(&entry.id);
                return Err(if entry.size == 0 { TOO_LARGE } else { CHANGED }.into());
            }
            out.write_all(&chunk)
                .map_err(|e| format!("Could not save: {e}"))?;
            if done - told >= 256 * 1024 {
                told = done;
                progress(done, total);
            }
        }
        out.flush().map_err(|e| format!("Could not save: {e}"))?;
        drop(out);
        progress(done, total);
        if total > 0 && done != total {
            // kept: the next try resumes from here
            return Err(format!(
                "Could not download the speech model: the connection ended after {done} of {total} bytes"
            ));
        }
        return finish(models, entry).await;
    }
}

/// What a voice the person added needs besides itself: espeak-ng's data, which
/// Piper voices share (fetched once, unless a voice archive brought it), and,
/// for a plain Piper voice (a link to its `.onnx`), the `.onnx.json` beside it.
pub async fn prepare_voice(
    http: &reqwest::Client,
    models: &Models,
    entry: Option<&tinker_core::speech::Entry>,
    cancel: &AtomicBool,
) -> Result<(), String> {
    use tinker_core::voices;
    if !voices::has_phoneme_data(models.dir()) {
        let data = voices::phoneme_data();
        let _ = std::fs::remove_dir_all(models.file(&data.id));
        download(http, models, &data, cancel, |_, _| {}).await?;
    }
    let Some(entry) = entry else { return Ok(()) };
    let Some(url) = voices::piper_config_url(&entry.url) else {
        return Ok(());
    };
    let path = models.voice_config(&entry.id);
    if path.is_file() {
        return Ok(());
    }
    let failed = |e: reqwest::Error| format!("Could not download the speech model: {e}");
    let resp = http.get(&url).send().await.map_err(failed)?;
    if !resp.status().is_success() {
        return Err(tinker_core::speech::NO_VOICE_CONFIG.into());
    }
    let bytes = resp.bytes().await.map_err(failed)?;
    if bytes.len() > 4 << 20 {
        return Err(tinker_core::speech::NO_VOICE_CONFIG.into());
    }
    std::fs::create_dir_all(models.dir()).map_err(|e| format!("Could not save: {e}"))?;
    std::fs::write(&path, &bytes).map_err(|e| format!("Could not save: {e}"))
}

/// Hashing a large file takes a moment: not on the async threads.
async fn finish(models: &Models, entry: &tinker_core::speech::Entry) -> Result<(), String> {
    let (models, entry) = (models.clone(), entry.clone());
    tauri::async_runtime::spawn_blocking(move || models.finish(&entry))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::sync::{Arc, Mutex};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    /// A server of `bytes` that honors `Range: bytes=N-`, and notes each N.
    async fn serve(bytes: Vec<u8>, asked: Arc<Mutex<Vec<u64>>>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/model.bin", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let (bytes, asked) = (bytes.clone(), asked.clone());
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                    let from = head
                        .lines()
                        .find_map(|l| l.strip_prefix("range: bytes="))
                        .and_then(|r| r.trim_end_matches('-').parse::<u64>().ok())
                        .unwrap_or(0);
                    asked.lock().unwrap().push(from);
                    let total = bytes.len() as u64;
                    let (status, extra) = if from > 0 {
                        (
                            "206 Partial Content",
                            format!("Content-Range: bytes {from}-{}/{total}\r\n", total - 1),
                        )
                    } else {
                        ("200 OK", String::new())
                    };
                    let body = &bytes[from as usize..];
                    let head = format!(
                        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(head.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                });
            }
        });
        url
    }

    #[tokio::test]
    async fn downloads_over_http_and_resumes_a_partial_file() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let models = Models::new(&dir);
        let bytes: Vec<u8> = (0..700_000usize).map(|i| (i * 31 % 253) as u8).collect();
        let asked = Arc::new(Mutex::new(vec![]));
        let entry = tinker_core::speech::Entry {
            id: "fake".into(),
            name: "Fake".into(),
            size: bytes.len() as u64,
            url: serve(bytes.clone(), asked.clone()).await,
            sha256: format!("{:x}", Sha256::digest(&bytes)),
            license: "MIT".into(),
            languages: "en".into(),
            ..Default::default()
        };
        let http = reqwest::Client::new();

        // stopped by the person part-way through
        let cancel = AtomicBool::new(false);
        let r = download(&http, &models, &entry, &cancel, |done, _| {
            if done >= 300_000 {
                cancel.store(true, Ordering::Relaxed);
            }
        })
        .await;
        assert_eq!(r, Err(CANCELLED.into()));
        let kept = models.partial("fake");
        assert!((300_000..700_000).contains(&kept), "{kept}");

        // the next try asks for the rest and ends with the whole, checked file
        download(&http, &models, &entry, &AtomicBool::new(false), |_, _| {})
            .await
            .unwrap();
        assert_eq!(*asked.lock().unwrap(), [0, kept]);
        assert_eq!(std::fs::read(models.file("fake")).unwrap(), bytes);
        assert!(!models.part("fake").exists());
    }
}
