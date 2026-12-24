use crate::error::TranslationError;
use crate::runtime::{Engine, Runtime};
#[cfg(feature = "download")]
use crate::{
    DownloadProgress,
    model::{Callback, download_model},
};

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Translator {
    translator: Arc<Engine>,
    pub model_path: PathBuf,
}

impl Translator {
    pub fn new(model_path: &Path) -> Result<Self, TranslationError> {
        Self::from_runtime(model_path, Runtime::cached()?)
    }

    pub unsafe fn new_with_runtime(
        model_path: &Path,
        runtime_path: &Path,
    ) -> Result<Self, TranslationError> {
        Self::from_runtime(model_path, unsafe { Runtime::load_trusted(runtime_path) }?)
    }

    fn from_runtime(
        model_path: &Path,
        runtime: &'static Runtime,
    ) -> Result<Self, TranslationError> {
        let translator = Arc::new(runtime.create(model_path)?);
        Ok(Self { translator, model_path: model_path.to_path_buf() })
    }

    pub fn model_path(&self) -> &Path {
        &self.model_path
    }

    pub fn translate_sync(
        &self,
        text: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> Result<String, TranslationError> {
        self.translator.translate(text, source_lang, target_lang)
    }

    #[cfg(feature = "async")]
    pub async fn translate(
        &self,
        text: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> Result<String, TranslationError> {
        let translator = self.translator.clone();
        let (text, source, target) =
            (text.to_owned(), source_lang.to_owned(), target_lang.to_owned());
        tokio::task::spawn_blocking(move || translator.translate(&text, &source, &target))
            .await
            .map_err(|e| TranslationError::TranslationFailed(e.to_string()))?
    }

    #[cfg(feature = "download")]
    fn setup_inner(
        cache_dir: Option<PathBuf>,
        callback: Option<Callback>,
    ) -> Result<Self, TranslationError> {
        let runtime = Runtime::setup(callback.as_ref())?;
        let model_path = download_model(cache_dir, callback.as_ref())?;
        Self::from_runtime(&model_path, runtime)
    }

    #[cfg(feature = "download")]
    pub fn setup_sync(cache_dir: Option<PathBuf>) -> Result<Self, TranslationError> {
        Self::setup_inner(cache_dir, None)
    }

    #[cfg(feature = "download")]
    pub fn setup_with_progress_sync<F>(
        cache_dir: Option<PathBuf>,
        callback: F,
    ) -> Result<Self, TranslationError>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        Self::setup_inner(cache_dir, Some(Arc::new(callback)))
    }

    #[cfg(all(feature = "download", feature = "async"))]
    pub async fn setup(cache_dir: Option<PathBuf>) -> Result<Self, TranslationError> {
        tokio::task::spawn_blocking(move || Self::setup_sync(cache_dir))
            .await
            .map_err(|e| TranslationError::InitError(e.to_string()))?
    }

    #[cfg(all(feature = "download", feature = "async"))]
    pub async fn setup_with_progress<F>(
        cache_dir: Option<PathBuf>,
        callback: F,
    ) -> Result<Self, TranslationError>
    where
        F: Fn(DownloadProgress) + Send + Sync + 'static,
    {
        tokio::task::spawn_blocking(move || Self::setup_with_progress_sync(cache_dir, callback))
            .await
            .map_err(|e| TranslationError::InitError(e.to_string()))?
    }
}
