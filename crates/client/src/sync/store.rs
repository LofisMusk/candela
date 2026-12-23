//! Copies of documents on the device: one JSON file each, in a folder per server,
//! user and kind. A copy that cannot be read or written costs only itself.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

use crate::ServerUrl;

pub(super) struct Folder(PathBuf);

/// A file name for any text.
fn name(text: &str) -> String {
    let hash = Sha256::digest(text.as_bytes());
    hash.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

fn create(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        // Scripts and drawings are nobody else's business.
        builder.mode(0o700);
    }
    builder.create(path)
}

impl Folder {
    /// The folder of one user's documents of one kind. `None` when it cannot be
    /// made: then there are no copies.
    pub(super) fn open(
        data_dir: &Path,
        server: &ServerUrl,
        user: &str,
        kind: &str,
    ) -> Option<Self> {
        let owner = name(&format!("{}\n{user}", server.as_str()));
        let path = data_dir.join("documents").join(owner).join(kind);
        match create(&path) {
            Ok(()) => Some(Self(path)),
            Err(err) => {
                tracing::warn!(error = %err, "no folder for offline copies");
                None
            }
        }
    }

    fn file(&self, key: &str) -> PathBuf {
        self.0.join(format!("{}.json", name(key)))
    }

    /// Everything that is stored and readable.
    pub(super) fn load<T: DeserializeOwned>(&self) -> Vec<T> {
        let files = match fs::read_dir(&self.0) {
            Ok(files) => files,
            Err(err) => {
                tracing::warn!(error = %err, "cannot read the offline copies");
                return Vec::new();
            }
        };
        files
            .flatten()
            .map(|file| file.path())
            .filter(|path| path.extension().is_some_and(|e| e == "json"))
            .filter_map(|path| {
                let read = fs::read(&path)
                    .and_then(|bytes| serde_json::from_slice(&bytes).map_err(io::Error::from));
                read.inspect_err(|err| tracing::warn!(error = %err, "unreadable offline copy"))
                    .ok()
            })
            .collect()
    }

    /// Replaces the copy of `key`, or removes it. After a crash there is the old
    /// one or the new one.
    pub(super) fn write(&self, key: &str, content: Option<&[u8]>) {
        let path = self.file(key);
        let result = match content {
            Some(content) => {
                let new = path.with_extension("tmp");
                fs::File::create(&new)
                    .and_then(|mut file| {
                        file.write_all(content)?;
                        file.sync_all()
                    })
                    .and_then(|()| fs::rename(&new, &path))
            }
            None => match fs::remove_file(&path) {
                Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
                other => other,
            },
        };
        if let Err(err) = result {
            tracing::warn!(error = %err, "cannot write an offline copy");
        }
    }
}
