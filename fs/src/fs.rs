use async_trait::async_trait;

use config::Config;
use error::AppResult;

use crate::{
    contract::FsProviderContract,
    filename::IntoFilename,
    providers::fs,
    streamer::Streamer,
};

#[cfg(feature = "s3")]
use crate::providers::s3;

/// Enum dispatch for storage providers. Avoids dynamic dispatch overhead
/// and sidesteps object-safety issues with the generic trait methods.
enum StorageProvider<'a> {
    Local(fs::FsProvider<'a>),
    #[cfg(feature = "s3")]
    S3(Box<s3::S3Provider>),
}

/// Macro to reduce boilerplate for delegating trait methods through the enum.
macro_rules! dispatch {
    ($self:expr, $method:ident ( $($arg:expr),* )) => {
        match $self {
            StorageProvider::Local(p) => p.$method($($arg),*).await,
            #[cfg(feature = "s3")]
            StorageProvider::S3(p) => p.$method($($arg),*).await,
        }
    };
}

#[async_trait]
impl FsProviderContract for StorageProvider<'_> {
    async fn available_space(&self) -> AppResult<u64> {
        dispatch!(self, available_space())
    }

    async fn health_check(&self) -> AppResult<()> {
        dispatch!(self, health_check())
    }

    async fn read<T: IntoFilename>(&self, filename: &T) -> AppResult<Vec<u8>> {
        dispatch!(self, read(filename))
    }

    async fn write<T: IntoFilename>(&self, filename: &T, data: &[u8]) -> AppResult<()> {
        dispatch!(self, write(filename, data))
    }

    async fn exists<T: IntoFilename>(&self, filename: &T, chunk: i64) -> AppResult<bool> {
        dispatch!(self, exists(filename, chunk))
    }

    async fn push<T: IntoFilename>(&self, filename: &T, chunk: i64, data: &[u8]) -> AppResult<()> {
        dispatch!(self, push(filename, chunk, data))
    }

    async fn pull<T: IntoFilename>(&self, filename: &T, chunk: i64) -> AppResult<Vec<u8>> {
        dispatch!(self, pull(filename, chunk))
    }

    async fn purge<T: IntoFilename>(&self, filename: &T) -> AppResult<()> {
        dispatch!(self, purge(filename))
    }

    async fn get_uploaded_chunks<T: IntoFilename>(&self, filename: &T) -> AppResult<Vec<i64>> {
        dispatch!(self, get_uploaded_chunks(filename))
    }

    async fn stream<T: IntoFilename>(
        &self,
        filename: &T,
        chunk: Option<i64>,
    ) -> AppResult<Streamer> {
        dispatch!(self, stream(filename, chunk))
    }

    async fn stream_tar<T: IntoFilename>(&self, filename: &T) -> AppResult<Streamer> {
        dispatch!(self, stream_tar(filename))
    }

    async fn tar_content_length<T: IntoFilename>(&self, filename: &T) -> AppResult<u64> {
        dispatch!(self, tar_content_length(filename))
    }

    async fn push_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
        data: &[u8],
    ) -> AppResult<()> {
        dispatch!(self, push_v(filename, version, chunk, data))
    }

    async fn pull_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
    ) -> AppResult<Vec<u8>> {
        dispatch!(self, pull_v(filename, version, chunk))
    }

    async fn exists_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
    ) -> AppResult<bool> {
        dispatch!(self, exists_v(filename, version, chunk))
    }

    async fn get_uploaded_chunks_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<Vec<i64>> {
        dispatch!(self, get_uploaded_chunks_v(filename, version))
    }

    async fn stream_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: Option<i64>,
    ) -> AppResult<Streamer> {
        dispatch!(self, stream_v(filename, version, chunk))
    }

    async fn stream_tar_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<Streamer> {
        dispatch!(self, stream_tar_v(filename, version))
    }

    async fn tar_content_length_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<u64> {
        dispatch!(self, tar_content_length_v(filename, version))
    }

    async fn stored_chunk_bytes<T: IntoFilename>(&self, filename: &T) -> AppResult<Vec<(i64, u64)>> {
        dispatch!(self, stored_chunk_bytes(filename))
    }

    async fn stored_chunk_bytes_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<Vec<(i64, u64)>> {
        dispatch!(self, stored_chunk_bytes_v(filename, version))
    }

    async fn remove_chunk<T: IntoFilename>(&self, filename: &T, chunk: i64) -> AppResult<()> {
        dispatch!(self, remove_chunk(filename, chunk))
    }

    async fn remove_chunk_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
    ) -> AppResult<()> {
        dispatch!(self, remove_chunk_v(filename, version, chunk))
    }

    async fn purge_version<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<()> {
        dispatch!(self, purge_version(filename, version))
    }

    async fn copy_version<S: IntoFilename, D: IntoFilename>(
        &self,
        src: &S,
        src_version: i32,
        dst: &D,
        dst_version: i32,
    ) -> AppResult<()> {
        dispatch!(self, copy_version(src, src_version, dst, dst_version))
    }

    async fn purge_all<T: IntoFilename>(&self, filename: &T) -> AppResult<()> {
        dispatch!(self, purge_all(filename))
    }

    async fn direct_get_urls<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunks: &[i64],
    ) -> AppResult<Option<Vec<String>>> {
        dispatch!(self, direct_get_urls(filename, version, chunks))
    }

    async fn direct_put_urls<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunks: &[(i64, u64)],
    ) -> AppResult<Option<Vec<String>>> {
        dispatch!(self, direct_put_urls(filename, version, chunks))
    }
}

pub struct Fs<'ctx> {
    config: &'ctx Config,
}

impl<'ctx> Fs<'ctx> {
    pub fn new(config: &'ctx Config) -> Self {
        Self { config }
    }

    /// Local filesystem for app files such as `settings.json`.
    /// Uses `config_dir`, which is `data_dir` unless `CONFIG_DIR` is set.
    /// Encrypted blobs stay on `data_dir` via the storage provider.
    pub fn local<'provider>(&self) -> impl FsProviderContract + 'provider
    where
        'ctx: 'provider,
    {
        self.local_in(&self.config.app.config_dir)
    }

    /// Local file system provider with provided data_dir
    pub fn local_in<'provider>(
        &self,
        data_dir: &'provider str,
    ) -> impl FsProviderContract + 'provider
    where
        'ctx: 'provider,
    {
        fs::FsProvider::<'provider>::new(data_dir)
    }

    /// Default storage provider based on application configuration.
    fn provider(&self) -> StorageProvider<'_> {
        match self.config.app.storage_provider.as_str() {
            #[cfg(feature = "s3")]
            "s3" => {
                let s3_config = self
                    .config
                    .s3
                    .as_ref()
                    .expect("S3 config is required when STORAGE_PROVIDER=s3");
                StorageProvider::S3(Box::new(s3::S3Provider::new(s3_config)))
            }
            #[cfg(not(feature = "s3"))]
            "s3" => {
                panic!(
                    "STORAGE_PROVIDER=s3 is set but the 's3' feature is not enabled. \
                     Rebuild with: cargo build --features fs/s3"
                );
            }
            _ => StorageProvider::Local(fs::FsProvider::new(&self.config.app.data_dir)),
        }
    }
}

#[async_trait]
impl FsProviderContract for Fs<'_> {
    async fn read<T: IntoFilename>(&self, filename: &T) -> AppResult<Vec<u8>> {
        self.provider().read(filename).await
    }

    async fn write<T: IntoFilename>(&self, filename: &T, data: &[u8]) -> AppResult<()> {
        self.provider().write(filename, data).await
    }

    async fn available_space(&self) -> AppResult<u64> {
        self.provider().available_space().await
    }

    async fn health_check(&self) -> AppResult<()> {
        self.provider().health_check().await
    }

    async fn exists<T: IntoFilename>(&self, filename: &T, chunk: i64) -> AppResult<bool> {
        self.provider().exists(filename, chunk).await
    }

    async fn push<T: IntoFilename>(&self, filename: &T, chunk: i64, data: &[u8]) -> AppResult<()> {
        self.provider().push(filename, chunk, data).await
    }

    async fn pull<T: IntoFilename>(&self, filename: &T, chunk: i64) -> AppResult<Vec<u8>> {
        self.provider().pull(filename, chunk).await
    }

    async fn purge<T: IntoFilename>(&self, filename: &T) -> AppResult<()> {
        self.provider().purge(filename).await
    }

    async fn get_uploaded_chunks<T: IntoFilename>(&self, filename: &T) -> AppResult<Vec<i64>> {
        self.provider().get_uploaded_chunks(filename).await
    }

    async fn stream<T: IntoFilename>(
        &self,
        filename: &T,
        chunk: Option<i64>,
    ) -> AppResult<Streamer> {
        self.provider().stream(filename, chunk).await
    }

    async fn stream_tar<T: IntoFilename>(&self, filename: &T) -> AppResult<Streamer> {
        self.provider().stream_tar(filename).await
    }

    async fn tar_content_length<T: IntoFilename>(&self, filename: &T) -> AppResult<u64> {
        self.provider().tar_content_length(filename).await
    }

    async fn push_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
        data: &[u8],
    ) -> AppResult<()> {
        self.provider().push_v(filename, version, chunk, data).await
    }

    async fn pull_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
    ) -> AppResult<Vec<u8>> {
        self.provider().pull_v(filename, version, chunk).await
    }

    async fn exists_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
    ) -> AppResult<bool> {
        self.provider().exists_v(filename, version, chunk).await
    }

    async fn get_uploaded_chunks_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<Vec<i64>> {
        self.provider()
            .get_uploaded_chunks_v(filename, version)
            .await
    }

    async fn stream_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: Option<i64>,
    ) -> AppResult<Streamer> {
        self.provider().stream_v(filename, version, chunk).await
    }

    async fn stream_tar_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<Streamer> {
        self.provider().stream_tar_v(filename, version).await
    }

    async fn tar_content_length_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<u64> {
        self.provider().tar_content_length_v(filename, version).await
    }

    async fn stored_chunk_bytes<T: IntoFilename>(&self, filename: &T) -> AppResult<Vec<(i64, u64)>> {
        self.provider().stored_chunk_bytes(filename).await
    }

    async fn stored_chunk_bytes_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<Vec<(i64, u64)>> {
        self.provider().stored_chunk_bytes_v(filename, version).await
    }

    async fn remove_chunk<T: IntoFilename>(&self, filename: &T, chunk: i64) -> AppResult<()> {
        self.provider().remove_chunk(filename, chunk).await
    }

    async fn remove_chunk_v<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunk: i64,
    ) -> AppResult<()> {
        self.provider().remove_chunk_v(filename, version, chunk).await
    }

    async fn purge_version<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
    ) -> AppResult<()> {
        self.provider().purge_version(filename, version).await
    }

    async fn copy_version<S: IntoFilename, D: IntoFilename>(
        &self,
        src: &S,
        src_version: i32,
        dst: &D,
        dst_version: i32,
    ) -> AppResult<()> {
        self.provider()
            .copy_version(src, src_version, dst, dst_version)
            .await
    }

    async fn purge_all<T: IntoFilename>(&self, filename: &T) -> AppResult<()> {
        self.provider().purge_all(filename).await
    }

    async fn direct_get_urls<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunks: &[i64],
    ) -> AppResult<Option<Vec<String>>> {
        self.provider().direct_get_urls(filename, version, chunks).await
    }

    async fn direct_put_urls<T: IntoFilename>(
        &self,
        filename: &T,
        version: i32,
        chunks: &[(i64, u64)],
    ) -> AppResult<Option<Vec<String>>> {
        self.provider().direct_put_urls(filename, version, chunks).await
    }
}
