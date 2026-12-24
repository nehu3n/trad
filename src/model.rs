#[derive(Debug, Clone)]
pub enum DownloadProgress {
    Started { file: String, total_bytes: usize },
    Progress { file: String, downloaded_bytes: usize, total_bytes: usize },
    Finished { file: String },
}

#[cfg(feature = "download")]
mod download {
    use super::DownloadProgress;
    use crate::error::TranslationError;

    use hf_hub::api::{Progress, sync::ApiBuilder};
    use hf_hub::{Cache, Repo, RepoType};

    use std::fs::{self, OpenOptions};
    use std::path::PathBuf;
    use std::sync::Arc;

    const MODEL_REPOSITORY: &str = "JustFrederik/nllb-200-distilled-600M-ct2-int8";
    const MODEL_REVISION: &str = "302d78f00e6fdb50a1064059df7c392b735e9d05";
    const FILES: &[&str] = &["model.bin", "shared_vocabulary.txt", "tokenizer.json", "config.json"];

    pub(crate) type Callback = Arc<dyn Fn(DownloadProgress) + Send + Sync>;

    struct ProgressWrapper {
        file: String,
        callback: Callback,
        total: usize,
        downloaded: usize,
    }

    impl Progress for ProgressWrapper {
        fn init(&mut self, size: usize, _: &str) {
            self.total = size;
            self.downloaded = 0;
            (self.callback)(DownloadProgress::Started {
                file: self.file.clone(),
                total_bytes: size,
            });
        }
        fn update(&mut self, size: usize) {
            self.downloaded = self.downloaded.saturating_add(size).min(self.total);
            (self.callback)(DownloadProgress::Progress {
                file: self.file.clone(),
                downloaded_bytes: self.downloaded,
                total_bytes: self.total,
            });
        }
        fn finish(&mut self) {
            (self.callback)(DownloadProgress::Finished { file: self.file.clone() });
        }
    }

    pub(crate) fn offline() -> bool {
        std::env::var_os("TRAD_OFFLINE").is_some_and(|v| v == "1")
    }

    pub(crate) fn download_model(
        cache_dir: Option<PathBuf>,
        callback: Option<&Callback>,
    ) -> Result<PathBuf, TranslationError> {
        let cache = cache_dir.map(Cache::new).unwrap_or_else(Cache::from_env);
        let repo =
            Repo::with_revision(MODEL_REPOSITORY.into(), RepoType::Model, MODEL_REVISION.into());
        let root = cache.path().join(repo.folder_name());
        let snapshot = root.join("snapshots").join(MODEL_REVISION);

        let complete = || FILES.iter().all(|name| snapshot.join(name).is_file());

        if complete() {
            return Ok(snapshot);
        }

        if offline() {
            return Err(TranslationError::DownloadError(format!(
                "offline: model not cached at {}",
                snapshot.display()
            )));
        }

        fs::create_dir_all(&root)?;

        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(root.join("trad-download.lock"))?;

        lock.lock()?;

        if complete() {
            return Ok(snapshot);
        }

        let api = ApiBuilder::from_cache(cache)
            .with_progress(false)
            .with_token(None)
            .build()
            .map_err(|e| TranslationError::DownloadError(e.to_string()))?;

        let api = api.repo(repo);

        for &file in FILES {
            if snapshot.join(file).is_file() {
                continue;
            }

            let path = match callback {
                Some(cb) => api.download_with_progress(
                    file,
                    ProgressWrapper {
                        file: file.into(),
                        callback: cb.clone(),
                        total: 0,
                        downloaded: 0,
                    },
                ),
                None => api.download(file),
            }
            .map_err(|e| TranslationError::DownloadError(format!("{file}: {e}")))?;

            if path != snapshot.join(file) || !path.is_file() {
                return Err(TranslationError::DownloadError(format!(
                    "unexpected model snapshot: {}",
                    path.display()
                )));
            }
        }

        if !complete() {
            return Err(TranslationError::DownloadError("incomplete model snapshot".into()));
        }

        Ok(snapshot)
    }
}

#[cfg(feature = "download")]
pub(crate) use download::{Callback, download_model, offline};
