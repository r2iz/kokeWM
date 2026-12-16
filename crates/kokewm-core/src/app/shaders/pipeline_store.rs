// SPDX-License-Identifier: GPL-3.0-or-later
//! The pipeline-cache blobs kokeWM keeps (m7-plan 4.7 and 4.10, G4): in memory for the
//! renderer generations to build from (a device rebuild builds again from them, without the
//! helper), and in the state directory across starts, each behind kokeWM's header
//! ([`super::pipeline_blob`]), dropped on any mismatch.
//!
//! Caps: one shader's blobs (all its formats and blends, in memory or on disk) at most
//! [`PER_SHADER`]: past it the pipeline is refused as `COMPILE_BUDGET`; the blobs held in
//! memory at most [`PER_GENERATION`] (the least recently used leave memory and stay on
//! disk); the directory at most [`ON_DISK`] (the oldest files go). Files are written whole
//! (a new temporary file of a name of its own, links not followed, then a rename) and read
//! only by kokeWM's pipeline thread, at most a blob's size, links not followed (CX16-1,
//! CX16-2, CX16-8).

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use koke_render::UserPipelineKey;
use sha2::{Digest as _, Sha256};

use super::pipeline_blob::{self, BlobFor};
use super::pipeline_protocol::{
    BLENDS, FORMATS, VERTICES, blend_number, format_number, vertex_number,
};

const MIB: usize = 1 << 20;
/// The most bytes of one shader's blobs.
pub(crate) const PER_SHADER: usize = 16 * MIB;
/// The most bytes of blobs in memory.
pub(crate) const PER_GENERATION: usize = 64 * MIB;
/// The most bytes of blobs in the state directory.
pub(crate) const ON_DISK: u64 = 256 << 20;

/// Where the blobs are in the state directory.
pub(crate) const DIR: &str = "shaders/pipelines";
const SUFFIX: &str = ".kpc";
/// The suffix of a blob file being written.
const TEMPORARY: &str = ".tmp";
/// A temporary file older than this is no write in progress: the pruning removes it.
const STALE_TEMPORARY: Duration = Duration::from_secs(3600);

/// The store's caps.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct Caps {
    pub(crate) per_shader: usize,
    pub(crate) per_generation: usize,
    pub(crate) on_disk: u64,
}

impl Caps {
    /// kokeWM's.
    pub(crate) const PRODUCT: Self = Self {
        per_shader: PER_SHADER,
        per_generation: PER_GENERATION,
        on_disk: ON_DISK,
    };
}

/// A shader's blobs would pass the per-shader cap.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the shader's pipeline blobs would take {bytes} bytes, past the cap of {cap}")]
pub(crate) struct OverShaderCap {
    pub(crate) bytes: usize,
    pub(crate) cap: usize,
}

struct Held {
    data: Arc<[u8]>,
    used: u64,
}

/// The blobs, in memory and in the state directory.
pub(crate) struct PipelineStore {
    dir: Option<PathBuf>,
    identity: koke_gpu::CacheIdentity,
    build: String,
    held: HashMap<UserPipelineKey, Held>,
    bytes: usize,
    clock: u64,
    caps: Caps,
}

impl PipelineStore {
    /// The store of the state directory `state` (none: memory only) for blobs of the driver
    /// `identity` and kokeWM's `build`.
    pub(crate) fn new(
        state: Option<&Path>,
        identity: koke_gpu::CacheIdentity,
        build: &str,
    ) -> Self {
        Self::with_caps(state, identity, build, Caps::PRODUCT)
    }

    /// [`PipelineStore::new`] with `caps`.
    pub(crate) fn with_caps(
        state: Option<&Path>,
        identity: koke_gpu::CacheIdentity,
        build: &str,
        caps: Caps,
    ) -> Self {
        let dir = state.map(|s| s.join(DIR)).filter(|dir| {
            fs::create_dir_all(dir)
                .map_err(|e| tracing::warn!("kokeWM keeps no pipeline blobs on disk: {e}"))
                .is_ok()
        });
        Self {
            dir,
            identity,
            build: build.to_owned(),
            held: HashMap::new(),
            bytes: 0,
            clock: 0,
            caps,
        }
    }

    fn made_for(&self, key: &UserPipelineKey) -> BlobFor {
        BlobFor {
            identity: self.identity,
            build: self.build.clone(),
            abi: key.abi,
        }
    }

    /// The blob of `key` held in memory (no file is read).
    pub(crate) fn cached(&self, key: &UserPipelineKey) -> Option<Arc<[u8]>> {
        self.held.get(key).map(|h| Arc::clone(&h.data))
    }

    /// The blob of `key`: held, or read from the state directory if its file is whole and
    /// made for this driver, build and ABI (a file that is not is deleted).
    pub(crate) fn get(&mut self, key: &UserPipelineKey) -> Option<Arc<[u8]>> {
        self.clock += 1;
        if let Some(held) = self.held.get_mut(key) {
            held.used = self.clock;
            return Some(Arc::clone(&held.data));
        }
        let path = self.path(key)?;
        let most = self.caps.per_shader + pipeline_blob::MAX_HEADER;
        let wrapped = match read_at_most(&path, most) {
            Ok(Some(wrapped)) => wrapped,
            Ok(None) => {
                tracing::info!("a pipeline blob on disk is dropped: not a file of a blob's size");
                let _ = fs::remove_file(&path);
                return None;
            }
            Err(_) => return None,
        };
        match pipeline_blob::unwrap(&wrapped, &self.made_for(key)) {
            Ok(data) if self.shader_bytes(key) + data.len() <= self.caps.per_shader => {
                let data: Arc<[u8]> = data.into();
                self.hold(*key, Arc::clone(&data));
                Some(data)
            }
            Ok(_) => None,
            Err(why) => {
                tracing::info!("a pipeline blob on disk is dropped: {why}");
                let _ = fs::remove_file(&path);
                None
            }
        }
    }

    /// Keeps `data`, the blob of `key`, in memory and on disk, unless the shader's blobs
    /// would pass the per-shader cap.
    pub(crate) fn put(
        &mut self,
        key: UserPipelineKey,
        data: Vec<u8>,
    ) -> Result<Arc<[u8]>, OverShaderCap> {
        let bytes = self.shader_bytes(&key) + data.len();
        let cap = self.caps.per_shader;
        if bytes > cap {
            return Err(OverShaderCap { bytes, cap });
        }
        if let Some(path) = self.path(&key) {
            let wrapped = pipeline_blob::wrap(&self.made_for(&key), &data);
            if let Err(e) = write_whole(&path, &wrapped) {
                tracing::warn!("cannot keep a pipeline blob on disk: {e}");
            }
            self.prune_disk();
        }
        let data: Arc<[u8]> = data.into();
        self.hold(key, Arc::clone(&data));
        Ok(data)
    }

    /// The bytes of the other blobs of `key`'s shader (its other vertex stages, formats and
    /// blends): each held in memory, or else its file in the state directory (one that left
    /// memory, or another start's), counted with its header.
    fn shader_bytes(&self, key: &UserPipelineKey) -> usize {
        let variants = VERTICES.into_iter().flat_map(|vertex| {
            FORMATS.into_iter().flat_map(move |target| {
                BLENDS.into_iter().map(move |blend| UserPipelineKey {
                    vertex,
                    target,
                    blend,
                    ..*key
                })
            })
        });
        variants
            .filter(|k| k != key)
            .map(|k| match self.held.get(&k) {
                Some(held) => held.data.len(),
                None => self.file_len(&k),
            })
            .sum()
    }

    /// The length of the file of `key`'s blob, 0 if there is none.
    fn file_len(&self, key: &UserPipelineKey) -> usize {
        self.path(key)
            .and_then(|path| fs::symlink_metadata(path).ok())
            .map_or(0, |meta| usize::try_from(meta.len()).unwrap_or(usize::MAX))
    }

    fn hold(&mut self, key: UserPipelineKey, data: Arc<[u8]>) {
        self.clock += 1;
        self.bytes += data.len();
        if let Some(old) = self.held.insert(
            key,
            Held {
                data,
                used: self.clock,
            },
        ) {
            self.bytes -= old.data.len();
        }
        while self.bytes > self.caps.per_generation {
            let Some(oldest) = self
                .held
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, h)| h.used)
                .map(|(k, _)| *k)
            else {
                break;
            };
            if let Some(gone) = self.held.remove(&oldest) {
                self.bytes -= gone.data.len();
            }
        }
    }

    fn path(&self, key: &UserPipelineKey) -> Option<PathBuf> {
        let mut hash = Sha256::new();
        for n in [
            key.abi,
            vertex_number(key.vertex),
            format_number(key.target),
            blend_number(key.blend),
        ] {
            hash.update(n.to_le_bytes());
        }
        hash.update(key.words);
        let name: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        Some(self.dir.as_ref()?.join(format!("{name}{SUFFIX}")))
    }

    /// Deletes the oldest blob files while the directory holds more than [`ON_DISK`], and the
    /// temporary files older than [`STALE_TEMPORARY`] (a write another start did not finish).
    #[expect(
        clippy::disallowed_methods,
        reason = "a file's age is read against the file system's wall clock, which its \
                  modification time is in; there is no compositor time to inject"
    )]
    fn prune_disk(&self) {
        let Some(dir) = &self.dir else { return };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        let now = std::time::SystemTime::now();
        let mut files: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            let Some((modified, len)) = entry
                .metadata()
                .ok()
                .and_then(|meta| Some((meta.modified().ok()?, meta.len())))
            else {
                continue;
            };
            if name.ends_with(SUFFIX) {
                files.push((modified, len, entry.path()));
            } else if name.ends_with(TEMPORARY)
                && now
                    .duration_since(modified)
                    .is_ok_and(|age| age > STALE_TEMPORARY)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
        let mut total: u64 = files.iter().map(|(_, len, _)| len).sum();
        files.sort();
        for (_, len, path) in files {
            if total <= self.caps.on_disk {
                break;
            }
            if fs::remove_file(&path).is_ok() {
                total -= len;
            }
        }
    }
}

/// The file at `path` whole, if it is a regular file of at most `most` bytes (`None`: it is
/// not). A link is not followed and a FIFO not waited on (CX16-2).
fn read_at_most(path: &Path, most: usize) -> io::Result<Option<Vec<u8>>> {
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(path)?;
    let meta = file.metadata()?;
    let most_u64 = u64::try_from(most).unwrap_or(u64::MAX);
    if !meta.is_file() || meta.len() > most_u64 {
        return Ok(None);
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(most));
    file.take(most_u64.saturating_add(1))
        .read_to_end(&mut bytes)?;
    Ok((bytes.len() <= most).then_some(bytes))
}

/// Writes `bytes` to `path` whole (CX16-1, CX16-8): a new temporary file of a name of its
/// own beside it (no link followed, nothing truncated, no other writer's file shared), then
/// a rename and the directory's sync. A failed write leaves no temporary file.
fn write_whole(path: &Path, bytes: &[u8]) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let tmp_path = dir.join(format!(".{name}.{}.{n}{TEMPORARY}", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .mode(0o600)
        .open(&tmp_path)?;
    let mut tmp = Temporary(Some(tmp_path));
    file.write_all(bytes)?;
    file.sync_data()?;
    drop(file);
    if let Some(tmp_path) = &tmp.0 {
        fs::rename(tmp_path, path)?;
    }
    tmp.0 = None;
    // Without it a crash may lose the rename: a blob made again then (warned, not failed).
    if let Err(e) = fs::File::open(dir).and_then(|d| d.sync_all()) {
        tracing::warn!("cannot sync the pipeline blobs' directory: {e}");
    }
    Ok(())
}

/// A temporary file, removed when dropped unless renamed (`None`).
struct Temporary(Option<PathBuf>);

impl Drop for Temporary {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use koke_gpu::{Blend, CacheIdentity, ImageFormat};
    use koke_render::{UserPipelineKey, UserVertex};

    use super::{Caps, DIR, PipelineStore};

    const SMALL: Caps = Caps {
        per_shader: 1000,
        per_generation: 4000,
        on_disk: 6000,
    };
    const PER_SHADER: usize = SMALL.per_shader;
    const PER_GENERATION: usize = SMALL.per_generation;

    fn identity() -> CacheIdentity {
        CacheIdentity {
            vendor_id: 0x8086,
            device_id: 0x56a0,
            driver_version: 1,
            uuid: [5; 16],
        }
    }

    fn key(n: u8, blend: Blend) -> UserPipelineKey {
        UserPipelineKey {
            abi: 1,
            words: [n; 32],
            vertex: UserVertex::Plane,
            target: ImageFormat::Rgba16Float,
            blend,
        }
    }

    #[test]
    fn a_blob_kept_on_disk_is_read_by_the_next_start() {
        let state = tempfile::tempdir().expect("a state directory");
        let mut store = PipelineStore::new(Some(state.path()), identity(), "b1");
        store
            .put(key(1, Blend::Replace), vec![1, 2, 3])
            .expect("kept");
        assert_eq!(
            store.cached(&key(1, Blend::Replace)).as_deref(),
            Some(&[1, 2, 3][..])
        );
        let mut next = PipelineStore::new(Some(state.path()), identity(), "b1");
        assert_eq!(
            next.cached(&key(1, Blend::Replace)),
            None,
            "nothing read yet"
        );
        assert_eq!(
            next.get(&key(1, Blend::Replace)).as_deref(),
            Some(&[1, 2, 3][..])
        );
        assert_eq!(next.get(&key(1, Blend::Add)), None);
        assert_eq!(next.get(&key(2, Blend::Replace)), None);
    }

    #[test]
    fn a_blob_of_another_driver_or_build_or_a_corrupt_one_is_dropped() {
        let state = tempfile::tempdir().expect("a state directory");
        PipelineStore::new(Some(state.path()), identity(), "b1")
            .put(key(1, Blend::Replace), vec![9; 100])
            .expect("kept");
        let other = CacheIdentity {
            driver_version: 2,
            ..identity()
        };
        assert_eq!(
            PipelineStore::new(Some(state.path()), other, "b1").get(&key(1, Blend::Replace)),
            None
        );
        let files = || std::fs::read_dir(state.path().join(DIR)).unwrap().count();
        assert_eq!(files(), 0, "the mismatched file is deleted");

        let mut store = PipelineStore::new(Some(state.path()), identity(), "b1");
        store
            .put(key(1, Blend::Replace), vec![9; 100])
            .expect("kept");
        let file = std::fs::read_dir(state.path().join(DIR))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let mut bytes = std::fs::read(&file).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&file, bytes).unwrap();
        assert_eq!(
            PipelineStore::new(Some(state.path()), identity(), "b1").get(&key(1, Blend::Replace)),
            None,
            "a flipped data byte"
        );
        assert_eq!(
            PipelineStore::new(Some(state.path()), identity(), "b2").get(&key(1, Blend::Replace)),
            None,
            "another build"
        );
    }

    #[test]
    fn one_shaders_blobs_are_capped() {
        let mut store = PipelineStore::with_caps(None, identity(), "b1", SMALL);
        store
            .put(key(1, Blend::Replace), vec![0; PER_SHADER - 10])
            .expect("kept");
        let over = store.put(key(1, Blend::Add), vec![0; 11]);
        assert_eq!(over.map(|_| ()).unwrap_err().bytes, PER_SHADER + 1);
        store
            .put(key(1, Blend::Add), vec![0; 10])
            .expect("exactly the cap");
        store
            .put(key(2, Blend::Add), vec![0; 11])
            .expect("another shader");
        let too_big = store.put(key(3, Blend::Replace), vec![0; PER_SHADER + 1]);
        assert!(too_big.is_err());
    }

    /// The per-shader cap counts the shader's blobs that left memory and those another
    /// start kept on disk, not only those held now.
    #[test]
    fn one_shaders_cap_counts_its_blobs_out_of_memory_and_on_disk() {
        let state = tempfile::tempdir().expect("a state directory");
        let mut store = PipelineStore::with_caps(Some(state.path()), identity(), "b1", SMALL);
        store
            .put(key(1, Blend::Replace), vec![1; 900])
            .expect("kept");
        for n in 2..=5 {
            store
                .put(key(n, Blend::Replace), vec![n; 900])
                .expect("kept");
        }
        assert!(
            store.cached(&key(1, Blend::Replace)).is_none(),
            "out of memory"
        );
        assert!(
            store.put(key(1, Blend::Add), vec![1; 200]).is_err(),
            "900 B on disk and 200 B are past the shader's 1000 B"
        );

        let mut next = PipelineStore::with_caps(Some(state.path()), identity(), "b1", SMALL);
        assert!(
            next.put(key(1, Blend::Screen), vec![1; 200]).is_err(),
            "the next start counts the shader's file on disk"
        );
        next.put(key(1, Blend::Screen), vec![1; 10])
            .expect("within the cap with the file's header");
    }

    #[test]
    fn memory_holds_at_most_the_generations_cap_least_recently_used_out() {
        let state = tempfile::tempdir().expect("a state directory");
        let mut store = PipelineStore::with_caps(Some(state.path()), identity(), "b1", SMALL);
        let blob = PER_GENERATION / 4;
        for n in 0..4 {
            store
                .put(key(n, Blend::Replace), vec![n; blob])
                .expect("kept");
        }
        assert!(store.get(&key(0, Blend::Replace)).is_some(), "used again");
        store
            .put(key(4, Blend::Replace), vec![4; blob])
            .expect("kept");
        assert!(
            store.cached(&key(1, Blend::Replace)).is_none(),
            "the least recently used"
        );
        assert!(store.cached(&key(0, Blend::Replace)).is_some());
        assert!(store.cached(&key(4, Blend::Replace)).is_some());
        assert_eq!(
            store
                .get(&key(1, Blend::Replace))
                .as_deref()
                .map(<[u8]>::len),
            Some(blob),
            "still on disk"
        );
    }

    #[test]
    fn the_directory_keeps_at_most_its_cap_oldest_out() {
        let state = tempfile::tempdir().expect("a state directory");
        let mut store = PipelineStore::with_caps(Some(state.path()), identity(), "b1", SMALL);
        for n in 0..10 {
            store
                .put(key(n, Blend::Replace), vec![n; 900])
                .expect("kept");
        }
        let total: u64 = std::fs::read_dir(state.path().join(DIR))
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(total <= SMALL.on_disk, "{total}");
        let mut next = PipelineStore::with_caps(Some(state.path()), identity(), "b1", SMALL);
        assert!(
            next.get(&key(9, Blend::Replace)).is_some(),
            "the newest stays"
        );
    }

    fn a_key() -> UserPipelineKey {
        key(1, Blend::Replace)
    }

    /// CX16-1: a link planted where the store writes (the old fixed temporary name, or the
    /// blob's own name) is never followed: its target stays as it was.
    #[test]
    fn a_link_where_a_blob_is_written_leaves_its_target_alone() {
        let state = tempfile::tempdir().expect("a state directory");
        let outside = tempfile::tempdir().expect("a directory outside");
        let sentinel = outside.path().join("sentinel");
        std::fs::write(&sentinel, b"keep me").unwrap();
        let mut store = PipelineStore::new(Some(state.path()), identity(), "b1");
        let path = store.path(&a_key()).unwrap();
        std::os::unix::fs::symlink(&sentinel, path.with_extension("tmp")).unwrap();
        store.put(a_key(), vec![1, 2, 3]).expect("kept");
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep me");
        assert!(
            !std::fs::symlink_metadata(&path).unwrap().is_symlink(),
            "the blob is a file of its own"
        );

        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(&sentinel, &path).unwrap();
        let mut next = PipelineStore::new(Some(state.path()), identity(), "b1");
        assert_eq!(next.get(&a_key()), None, "a link is not read");
        next.put(a_key(), vec![4, 5]).expect("kept");
        assert_eq!(std::fs::read(&sentinel).unwrap(), b"keep me");
        assert_eq!(
            PipelineStore::new(Some(state.path()), identity(), "b1")
                .get(&a_key())
                .as_deref(),
            Some(&[4, 5][..])
        );
    }

    /// CX16-8: a write that fails leaves no temporary file, and the pruning removes the stale
    /// temporary files another start left.
    #[test]
    fn a_failed_write_leaves_no_temporary_file_and_stale_ones_are_pruned() {
        let state = tempfile::tempdir().expect("a state directory");
        let mut store = PipelineStore::new(Some(state.path()), identity(), "b1");
        let dir = state.path().join(DIR);
        let path = store.path(&a_key()).unwrap();
        // The rename fails: a directory that is not empty is where the blob goes.
        std::fs::create_dir_all(path.join("in the way")).unwrap();
        store.put(a_key(), vec![1, 2, 3]).expect("kept in memory");
        let names = |dir: &std::path::Path| -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        assert_eq!(names(&dir).len(), 1, "no temporary file: {:?}", names(&dir));
        std::fs::remove_dir_all(&path).unwrap();

        let stale = dir.join(".0123.77.0.tmp");
        let fresh = dir.join(".4567.78.0.tmp");
        for file in [&stale, &fresh] {
            std::fs::write(file, b"half").unwrap();
        }
        let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(7200);
        std::fs::File::options()
            .write(true)
            .open(&stale)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        store.put(key(2, Blend::Replace), vec![9]).expect("kept");
        assert!(!stale.exists(), "a stale temporary file is pruned");
        assert!(
            fresh.exists(),
            "one another process may still write is kept"
        );
    }

    /// CX16-2: a blob file past what a blob may be is not read whole: `get` gives none and
    /// deletes it.
    #[test]
    fn a_blob_file_past_the_cap_is_not_read() {
        let state = tempfile::tempdir().expect("a state directory");
        let mut store = PipelineStore::with_caps(Some(state.path()), identity(), "b1", SMALL);
        let path = store.path(&a_key()).unwrap();
        let sparse = std::fs::File::create(&path).unwrap();
        sparse.set_len(1 << 40).unwrap();
        drop(sparse);
        assert_eq!(store.get(&a_key()), None);
        assert!(!path.exists(), "the oversized file is deleted");
    }

    /// CX16-2: a FIFO where a blob file goes is not waited on.
    #[test]
    fn a_fifo_at_a_blobs_path_is_not_waited_on() {
        let state = tempfile::tempdir().expect("a state directory");
        let mut store = PipelineStore::with_caps(Some(state.path()), identity(), "b1", SMALL);
        let path = store.path(&a_key()).unwrap();
        rustix::fs::mknodat(
            rustix::fs::CWD,
            &path,
            rustix::fs::FileType::Fifo,
            rustix::fs::Mode::from_raw_mode(0o600),
            0,
        )
        .expect("a FIFO");
        let (done, got) = std::sync::mpsc::channel();
        let key = a_key();
        std::thread::spawn(move || {
            let _ = done.send(store.get(&key).is_none());
        });
        assert_eq!(
            got.recv_timeout(std::time::Duration::from_secs(2)),
            Ok(true),
            "a FIFO gives none at once"
        );
    }

    #[test]
    fn without_a_state_directory_blobs_are_kept_in_memory_only() {
        let mut store = PipelineStore::new(None, identity(), "b1");
        store.put(key(1, Blend::Replace), vec![1]).expect("kept");
        assert!(store.get(&key(1, Blend::Replace)).is_some());
    }
}
