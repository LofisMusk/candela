//! Journal attachment files on the local data volume.
//!
//! Layout: `$CANDELA_DATA_DIR/attachments/<uuid>` for stored files and
//! `$CANDELA_DATA_DIR/attachments/.tmp/<uuid>.part` for uploads in progress.
//! File names are always server-generated UUIDs; nothing a client sends ever
//! becomes part of a path.
//!
//! Write order (see `attachments::upload`): stream into a temporary file,
//! `fsync`, rename into place, then commit the database row. Delete order:
//! delete the row, then the file. A crash in between leaves at most a file
//! without a row, which [`Store::sweep`] removes once it is older than the
//! grace period (so it never races an upload between rename and commit).

use std::{
    collections::HashSet,
    io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use anyhow::Context;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::{fs, io::AsyncWriteExt};
use uuid::Uuid;

/// How often the background sweep runs.
pub const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);
/// Files younger than this are never swept (an upload may be between rename and commit).
pub const SWEEP_GRACE: Duration = Duration::from_secs(60 * 60);
/// Ids looked up per query during a sweep.
const SWEEP_BATCH: usize = 1_000;

/// Image types accepted as attachments, detected by [`sniff`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageType {
    Png,
    Jpeg,
    Webp,
    Gif,
}

impl ImageType {
    pub const ALL: [Self; 4] = [Self::Png, Self::Jpeg, Self::Webp, Self::Gif];

    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Gif => "gif",
        }
    }
}

/// Bytes [`sniff`] needs to tell every accepted type apart.
pub const SNIFF_LEN: usize = 12;

/// Detects an accepted image type from the first bytes of a file. `None` for
/// anything else, including SVG (scriptable) and too-short input.
pub fn sniff(head: &[u8]) -> Option<ImageType> {
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageType::Png)
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageType::Jpeg)
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some(ImageType::Gif)
    } else if head.len() >= SNIFF_LEN && head.starts_with(b"RIFF") && &head[8..12] == b"WEBP" {
        Some(ImageType::Webp)
    } else {
        None
    }
}

/// The attachments directory.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    tmp: PathBuf,
}

impl Store {
    /// Creates `<data_dir>/attachments` (and its temp directory) and checks
    /// that it is writable, so a misconfigured volume fails at startup.
    pub fn open(data_dir: &Path) -> anyhow::Result<Self> {
        let dir = data_dir.join("attachments");
        let tmp = dir.join(".tmp");
        std::fs::create_dir_all(&tmp).with_context(|| {
            format!("cannot create the attachments directory {}", tmp.display())
        })?;
        let probe = tmp.join(format!("probe-{}", Uuid::new_v4()));
        std::fs::write(&probe, b"")
            .and_then(|()| std::fs::remove_file(&probe))
            .with_context(|| {
                format!(
                    "the attachments directory {} is not writable",
                    tmp.display()
                )
            })?;
        Ok(Self { dir, tmp })
    }

    /// The directory holding stored files.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Path of a stored attachment.
    pub fn path(&self, id: Uuid) -> PathBuf {
        self.dir.join(id.hyphenated().to_string())
    }

    /// Starts writing an upload into a fresh temporary file.
    pub async fn begin(&self) -> io::Result<Upload> {
        let path = self
            .tmp
            .join(format!("{}.part", Uuid::new_v4().hyphenated()));
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .await?;
        Ok(Upload {
            file: Some(file),
            path,
            hasher: Sha256::new(),
            size: 0,
            head: Vec::with_capacity(SNIFF_LEN),
            persisted: false,
        })
    }

    /// Removes a stored file; a file that is already gone is fine.
    pub async fn remove(&self, id: Uuid) {
        match fs::remove_file(self.path(id)).await {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                tracing::warn!(%id, %err, "cannot remove attachment file; the sweep retries")
            }
        }
    }

    /// Removes files older than `grace` that have no database row, and stale
    /// temporary files. Files whose name is not a UUID are left alone.
    pub async fn sweep(&self, db: &PgPool, grace: Duration) -> anyhow::Result<SweepReport> {
        let mut report = SweepReport::default();
        let cutoff = SystemTime::now()
            .checked_sub(grace)
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let old = |meta: &std::fs::Metadata| meta.modified().is_ok_and(|m| m <= cutoff);

        let mut candidates = Vec::new();
        let mut entries = fs::read_dir(&self.dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let Ok(meta) = entry.metadata().await else {
                continue;
            };
            if !meta.is_file() || !old(&meta) {
                continue;
            }
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(|n| {
                Uuid::parse_str(n)
                    .ok()
                    .filter(|id| id.hyphenated().to_string() == n)
            }) else {
                continue;
            };
            candidates.push(id);
        }
        for batch in candidates.chunks(SWEEP_BATCH) {
            let known: HashSet<Uuid> = sqlx::query_scalar!(
                "SELECT id FROM journal_attachments WHERE id = ANY($1)",
                batch
            )
            .fetch_all(db)
            .await?
            .into_iter()
            .collect();
            for &id in batch.iter().filter(|id| !known.contains(id)) {
                match fs::remove_file(self.path(id)).await {
                    Ok(()) => report.orphans += 1,
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => tracing::warn!(%id, %err, "cannot remove orphan attachment"),
                }
            }
        }

        let mut entries = fs::read_dir(&self.tmp).await?;
        while let Some(entry) = entries.next_entry().await? {
            let Ok(meta) = entry.metadata().await else {
                continue;
            };
            if meta.is_file() && old(&meta) && fs::remove_file(entry.path()).await.is_ok() {
                report.temp_files += 1;
            }
        }
        Ok(report)
    }

    /// Runs [`Store::sweep`] now and then every [`SWEEP_INTERVAL`]. Needs a Tokio runtime.
    pub fn start_sweeper(&self, db: PgPool) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let store = self.clone();
        tokio::spawn(async move {
            let mut every = tokio::time::interval(SWEEP_INTERVAL);
            loop {
                every.tick().await;
                match store.sweep(&db, SWEEP_GRACE).await {
                    Ok(r) if r.orphans + r.temp_files > 0 => tracing::info!(
                        orphans = r.orphans,
                        temp_files = r.temp_files,
                        "swept journal attachment files"
                    ),
                    Ok(_) => {}
                    Err(err) => {
                        tracing::warn!(error = %format!("{err:#}"), "attachment sweep failed")
                    }
                }
            }
        });
    }
}

/// What one [`Store::sweep`] removed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct SweepReport {
    /// Stored files without a database row.
    pub orphans: usize,
    /// Leftover temporary files of interrupted uploads.
    pub temp_files: usize,
}

/// An upload being written to a temporary file. Dropped without
/// [`Upload::persist`], the temporary file is removed.
#[derive(Debug)]
pub struct Upload {
    file: Option<fs::File>,
    path: PathBuf,
    hasher: Sha256,
    size: u64,
    head: Vec<u8>,
    persisted: bool,
}

impl Upload {
    pub async fn write(&mut self, chunk: &[u8]) -> io::Result<()> {
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("upload already finished"))?;
        file.write_all(chunk).await?;
        self.hasher.update(chunk);
        self.size += chunk.len() as u64;
        let missing = SNIFF_LEN.saturating_sub(self.head.len());
        self.head
            .extend_from_slice(&chunk[..missing.min(chunk.len())]);
        Ok(())
    }

    /// Bytes written so far.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The first [`SNIFF_LEN`] bytes (fewer for a shorter file).
    pub fn head(&self) -> &[u8] {
        &self.head
    }

    /// SHA-256 of everything written.
    pub fn sha256(&self) -> [u8; 32] {
        self.hasher.clone().finalize().into()
    }

    /// Flushes the file to disk and renames it to `dest` (atomic on one filesystem).
    pub async fn persist(mut self, dest: &Path) -> io::Result<()> {
        if let Some(mut file) = self.file.take() {
            file.flush().await?;
            file.sync_all().await?;
        }
        fs::rename(&self.path, dest).await?;
        self.persisted = true;
        Ok(())
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if !self.persisted {
            // Blocking, but a single unlink; the file handle closes first.
            self.file.take();
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn sniffs_accepted_images_only() {
        assert_eq!(
            sniff(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"),
            Some(ImageType::Png)
        );
        assert_eq!(
            sniff(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10]),
            Some(ImageType::Jpeg)
        );
        assert_eq!(sniff(b"GIF89a\x01\x00"), Some(ImageType::Gif));
        assert_eq!(sniff(b"GIF87a"), Some(ImageType::Gif));
        assert_eq!(sniff(b"RIFF\x24\0\0\0WEBPVP8 "), Some(ImageType::Webp));
        // RIFF but not WebP (a WAV file).
        assert_eq!(sniff(b"RIFF\x24\0\0\0WAVEfmt "), None);
        assert_eq!(sniff(b"RIFF\x24\0\0"), None);
        assert_eq!(sniff(b"<svg xmlns=\"http://www.w3.org/2000/svg\">"), None);
        assert_eq!(sniff(b"<!DOCTYPE html><script>"), None);
        assert_eq!(sniff(b"\x89PN"), None);
        assert_eq!(sniff(b""), None);
    }

    #[test]
    fn mime_types_match_the_schema_check() {
        let mimes: Vec<_> = ImageType::ALL.iter().map(|t| t.mime()).collect();
        assert_eq!(
            mimes,
            ["image/png", "image/jpeg", "image/webp", "image/gif"]
        );
    }

    #[tokio::test]
    async fn upload_persists_atomically_or_cleans_up() {
        let root = std::env::temp_dir().join(format!("candela-store-{}", Uuid::new_v4()));
        let store = Store::open(&root).unwrap();

        let mut up = store.begin().await.unwrap();
        up.write(b"\x89PNG\r\n").await.unwrap();
        up.write(b"\x1a\n rest of the file").await.unwrap();
        assert_eq!(up.head(), b"\x89PNG\r\n\x1a\n res");
        assert_eq!(up.size(), 25);
        let digest = up.sha256();
        assert_eq!(
            digest,
            <[u8; 32]>::from(Sha256::digest(b"\x89PNG\r\n\x1a\n rest of the file"))
        );
        let id = Uuid::new_v4();
        up.persist(&store.path(id)).await.unwrap();
        assert_eq!(
            std::fs::read(store.path(id)).unwrap(),
            b"\x89PNG\r\n\x1a\n rest of the file"
        );

        let mut dropped = store.begin().await.unwrap();
        dropped.write(b"partial").await.unwrap();
        drop(dropped);
        assert_eq!(
            std::fs::read_dir(root.join("attachments/.tmp"))
                .unwrap()
                .count(),
            0
        );

        std::fs::remove_dir_all(&root).unwrap();
    }
}
