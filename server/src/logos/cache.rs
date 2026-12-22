//! Fetched logos and remembered misses on the local data volume.
//!
//! `$CANDELA_DATA_DIR/logos/<asset key>`: one JSON line ([`Record`]), then the
//! image bytes (none for a miss). Files are written to a temporary name and
//! renamed, so a crash leaves no half image. Everything here can be fetched
//! again: deleting the directory is safe, and it needs no backup.
//!
//! The index lives in memory (one server process per data directory) and is
//! read back at startup. When the total passes the limit, the logos unused for
//! longest go first.

use std::{
    collections::HashMap,
    fs, io,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use axum::body::Bytes;
use serde::{Deserialize, Serialize};

use super::Asset;
use crate::journal::storage::{ImageType, sniff};

/// Entries kept at most, whatever their size: misses are tiny but not free.
const MAX_ENTRIES: usize = 20_000;
/// Longest header line accepted when reading files back.
const MAX_HEADER: u64 = 512;
const TMP_PREFIX: &str = ".tmp-";

/// What is known about one asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// When the services answered, UTC ms.
    pub fetched_at: i64,
    /// Whether there is an image.
    pub found: bool,
    /// Whether the metered service was asked. A miss without it is asked again
    /// once an operator adds the key, or by a request that may spend.
    pub metered: bool,
}

/// A logo's bytes and their type, detected from the content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub kind: ImageType,
    pub bytes: Bytes,
}

#[derive(Debug)]
struct Entry {
    record: Record,
    size: u64,
    /// Position in the use order; larger = more recent.
    used: u64,
}

#[derive(Debug, Default)]
struct Index {
    entries: HashMap<String, Entry>,
    total: u64,
    clock: u64,
}

impl Index {
    fn insert(&mut self, key: String, record: Record, size: u64) {
        self.clock += 1;
        let entry = Entry {
            record,
            size,
            used: self.clock,
        };
        self.total += size;
        if let Some(old) = self.entries.insert(key, entry) {
            self.total -= old.size;
        }
    }

    fn remove(&mut self, key: &str) {
        if let Some(old) = self.entries.remove(key) {
            self.total -= old.size;
        }
    }

    /// Keys to delete until the cache fits, least recently used first. The
    /// newest entry stays even when it alone is over the limit.
    fn evict(&mut self, max_bytes: u64, max_entries: usize) -> Vec<String> {
        if self.total <= max_bytes && self.entries.len() <= max_entries {
            return Vec::new();
        }
        let mut order: Vec<(u64, String)> = self
            .entries
            .iter()
            .map(|(k, e)| (e.used, k.clone()))
            .collect();
        order.sort_unstable();
        order.pop();
        let mut gone = Vec::new();
        for (_, key) in order {
            if self.total <= max_bytes && self.entries.len() <= max_entries {
                break;
            }
            self.remove(&key);
            gone.push(key);
        }
        gone
    }
}

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
    max_bytes: u64,
    index: Mutex<Index>,
}

/// The logo directory and its index; cheap to clone.
#[derive(Debug, Clone)]
pub struct Cache(Arc<Inner>);

impl Cache {
    /// Creates `<data_dir>/logos` and reads back what an earlier run stored.
    /// Unreadable files are dropped.
    pub fn open(data_dir: &Path, max_bytes: u64) -> io::Result<Self> {
        let dir = data_dir.join("logos");
        fs::create_dir_all(&dir)?;
        let mut stored = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if !entry.file_type()?.is_file() {
                continue;
            }
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_ours = name.starts_with("crypto-") || name.starts_with("stock-");
            match read_header(&path) {
                Ok(record) if is_ours => stored.push((name, record, entry.metadata()?.len())),
                _ if is_ours || name.starts_with(TMP_PREFIX) => fs::remove_file(&path)?,
                _ => {} // not a file of this cache
            }
        }
        // The last use is not stored; the time of fetching stands in for it.
        stored.sort_by_key(|(_, record, _)| record.fetched_at);
        let mut index = Index::default();
        for (name, record, size) in stored {
            index.insert(name, record, size);
        }
        let cache = Self(Arc::new(Inner {
            dir,
            max_bytes,
            index: Mutex::new(index),
        }));
        cache.0.trim(&mut cache.0.lock());
        Ok(cache)
    }

    /// What is known about `asset`; counts as a use.
    pub fn record(&self, asset: &Asset) -> Option<Record> {
        let mut index = self.0.lock();
        index.clock += 1;
        let clock = index.clock;
        let entry = index.entries.get_mut(&asset.key())?;
        entry.used = clock;
        Some(entry.record)
    }

    /// The stored image. `None` for a miss, and when the file disappeared or
    /// is damaged; it is then forgotten, so the next request fetches it again.
    pub async fn image(&self, asset: &Asset) -> Option<Image> {
        let key = asset.key();
        if !self.0.lock().entries.get(&key)?.record.found {
            return None;
        }
        let image = tokio::fs::read(self.0.dir.join(&key))
            .await
            .ok()
            .and_then(|file| {
                let start = file.iter().position(|b| *b == b'\n')? + 1;
                let bytes = Bytes::from(file).slice(start..);
                Some(Image {
                    kind: sniff(&bytes)?,
                    bytes,
                })
            });
        if image.is_none() {
            self.0.lock().remove(&key);
        }
        image
    }

    /// Stores an answer, replacing the previous one, and evicts what no longer fits.
    pub async fn put(&self, asset: &Asset, record: Record, image: Option<Bytes>) -> io::Result<()> {
        let inner = self.0.clone();
        let key = asset.key();
        tokio::task::spawn_blocking(move || inner.put(key, record, image.as_deref()))
            .await
            .map_err(io::Error::other)?
    }

    #[cfg(test)]
    fn usage(&self) -> (usize, u64) {
        let index = self.0.lock();
        (index.entries.len(), index.total)
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn put(&self, key: String, record: Record, image: Option<&[u8]>) -> io::Result<()> {
        let mut file = serde_json::to_vec(&record)?;
        file.push(b'\n');
        file.extend_from_slice(image.unwrap_or_default());
        let tmp = self.dir.join(format!("{TMP_PREFIX}{key}"));
        fs::write(&tmp, &file)?;
        // Rename and index under one lock, so an eviction never deletes the
        // file of an entry that was just written.
        let mut index = self.lock();
        fs::rename(&tmp, self.dir.join(&key))?;
        index.insert(key, record, file.len() as u64);
        self.trim(&mut index);
        Ok(())
    }

    fn trim(&self, index: &mut Index) {
        for key in index.evict(self.max_bytes, MAX_ENTRIES) {
            if let Err(err) = fs::remove_file(self.dir.join(&key)) {
                tracing::warn!(%key, %err, "cannot remove a cached logo");
            }
        }
    }
}

fn read_header(path: &Path) -> io::Result<Record> {
    let mut line = String::new();
    BufReader::new(fs::File::open(path)?.take(MAX_HEADER)).read_line(&mut line)?;
    Ok(serde_json::from_str(&line)?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use uuid::Uuid;

    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n-not-really\n-an-image";

    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("candela-logos-{}", Uuid::new_v4())))
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn coin(code: &str) -> Asset {
        Asset::Crypto(code.into())
    }

    fn found(fetched_at: i64) -> Record {
        Record {
            fetched_at,
            found: true,
            metered: false,
        }
    }

    async fn put(cache: &Cache, code: &str, at: i64) {
        cache
            .put(&coin(code), found(at), Some(Bytes::from_static(PNG)))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn images_and_misses_survive_a_restart() {
        let dir = Dir::new();
        let cache = Cache::open(&dir.0, 1 << 20).unwrap();
        put(&cache, "BTC", 1).await;
        let miss = Record {
            fetched_at: 2,
            found: false,
            metered: true,
        };
        cache.put(&coin("NOPE"), miss, None).await.unwrap();

        let again = Cache::open(&dir.0, 1 << 20).unwrap();
        assert_eq!(again.usage(), cache.usage());
        let image = again.image(&coin("BTC")).await.unwrap();
        assert_eq!((image.kind, &image.bytes[..]), (ImageType::Png, PNG));
        assert_eq!(again.record(&coin("NOPE")), Some(miss));
        assert_eq!(again.image(&coin("NOPE")).await, None);
        assert_eq!(again.record(&coin("ETH")), None);
        // The same code as a stock is another asset.
        assert_eq!(again.record(&Asset::Stock("BTC".into())), None);
    }

    #[tokio::test]
    async fn the_least_recently_used_logo_goes_first() {
        let dir = Dir::new();
        let one = serde_json::to_vec(&found(1)).unwrap().len() + 1 + PNG.len();
        let cache = Cache::open(&dir.0, 3 * one as u64).unwrap();
        for (i, code) in ["A", "B", "C"].iter().enumerate() {
            put(&cache, code, i as i64).await;
        }
        assert!(cache.record(&coin("A")).is_some()); // used again
        put(&cache, "D", 4).await;
        assert!(cache.record(&coin("B")).is_none());
        assert!(cache.image(&coin("A")).await.is_some());
        assert_eq!(cache.usage(), (3, 3 * one as u64));
        let files = fs::read_dir(dir.0.join("logos")).unwrap().count();
        assert_eq!(files, 3);
        // Replacing a logo does not count it twice.
        put(&cache, "D", 5).await;
        assert_eq!(cache.usage(), (3, 3 * one as u64));
        // A smaller limit applies at the next start.
        let small = Cache::open(&dir.0, one as u64).unwrap();
        assert_eq!(small.usage(), (1, one as u64));
        assert!(small.image(&coin("D")).await.is_some());
    }

    #[test]
    fn the_number_of_misses_is_limited_too() {
        let mut index = Index::default();
        for i in 0..5 {
            index.insert(format!("crypto-{i}"), found(i), 10);
        }
        assert_eq!(index.evict(1_000, 3), ["crypto-0", "crypto-1"]);
        assert_eq!(index.total, 30);
    }

    #[tokio::test]
    async fn damaged_files_are_dropped() {
        let dir = Dir::new();
        let cache = Cache::open(&dir.0, 1 << 20).unwrap();
        put(&cache, "BTC", 1).await;
        put(&cache, "ETH", 1).await;
        let logos = dir.0.join("logos");
        // Not an image behind a valid header, and a file that vanished.
        let mut html = serde_json::to_vec(&found(1)).unwrap();
        html.extend_from_slice(b"\n<svg onload=alert(1)>");
        fs::write(logos.join("crypto-BTC"), html).unwrap();
        fs::remove_file(logos.join("crypto-ETH")).unwrap();
        for code in ["BTC", "ETH"] {
            assert_eq!(cache.image(&coin(code)).await, None);
            assert_eq!(cache.record(&coin(code)), None, "{code} is asked again");
        }

        fs::write(logos.join("crypto-X"), b"garbage").unwrap();
        fs::write(logos.join(".tmp-crypto-Y"), b"half").unwrap();
        fs::write(logos.join("README"), b"someone else's").unwrap();
        let again = Cache::open(&dir.0, 1 << 20).unwrap();
        assert!(!logos.join("crypto-X").exists());
        assert!(!logos.join(".tmp-crypto-Y").exists());
        assert!(logos.join("README").exists());
        assert_eq!(again.record(&coin("X")), None);
    }
}
