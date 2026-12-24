//! Safe saving and draft recovery for Thoughtbox documents.
//!
//! A document is either named (backed by a file) or untitled. Edits that are
//! not yet on disk live as drafts under `<root>/Drafts`, one file per
//! document, so they survive a crash or a refused save.
//!
//! Rules:
//!
//! - Saving writes a temporary file beside the target, syncs it and renames
//!   it into place. Symlinks are followed and the target's permissions kept.
//! - A save never touches a file that changed, appeared or disappeared since
//!   it was opened or last saved, or that is read-only. The text goes to the
//!   draft instead and the error carries a [`SaveRefusal`].
//! - Opening a named file returns its draft when one differs from the disk.
//!   A draft that matches the disk is discarded.
//! - Opening without a path recovers the newest untitled draft that no other
//!   open `Storage` in this process holds. Blank untitled drafts are removed.
//!
//! - On macOS a save keeps the replaced file's extended attributes, Finder
//!   tags (`com.apple.metadata:_kMDItemUserTags`) included, as
//!   `FileManager.replaceItemAt` does in the original. They are copied onto
//!   the temporary file before the rename, so the file never appears without
//!   them. Copying is best effort: an attribute the system refuses to copy
//!   does not stop the text from being saved.

use std::error::Error;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

const DRAFTS_DIR: &str = "Drafts";
const MAGIC: &str = "thoughtbox-draft 1";
const EXTENSION: &str = "draft";

/// Why a save left the file on disk alone. The text is kept as a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveRefusal {
    /// Another program changed or created the file since it was read.
    Changed,
    /// The file was deleted or moved away since it was read.
    Missing,
    /// The file is read-only.
    ReadOnly,
    /// The document has no path yet. Use [`Storage::save_as`].
    Untitled,
}

impl SaveRefusal {
    /// The refusal inside an error returned by [`Storage::save`], if any.
    pub fn of(error: &io::Error) -> Option<SaveRefusal> {
        error.get_ref()?.downcast_ref::<SaveRefusal>().copied()
    }

    fn into_error(self) -> io::Error {
        let kind = match self {
            SaveRefusal::Changed => io::ErrorKind::Other,
            SaveRefusal::Missing => io::ErrorKind::NotFound,
            SaveRefusal::ReadOnly => io::ErrorKind::PermissionDenied,
            SaveRefusal::Untitled => io::ErrorKind::InvalidInput,
        };
        io::Error::new(kind, self)
    }
}

impl fmt::Display for SaveRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SaveRefusal::Changed => "the file changed on disk; edits kept in Drafts",
            SaveRefusal::Missing => "the file is no longer on disk; edits kept in Drafts",
            SaveRefusal::ReadOnly => "the file is read-only; edits kept in Drafts",
            SaveRefusal::Untitled => "the document has no location yet; edits kept in Drafts",
        })
    }
}

impl Error for SaveRefusal {}

/// What a named document expects to find on disk before it writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Disk {
    Absent,
    Content(u64),
}

impl Disk {
    fn of(bytes: Option<&[u8]>) -> Disk {
        bytes.map_or(Disk::Absent, |b| Disk::Content(fnv(b)))
    }

    fn encode(self) -> String {
        match self {
            Disk::Absent => "absent".to_owned(),
            Disk::Content(hash) => format!("{hash:016x}"),
        }
    }

    fn decode(raw: &str) -> Option<Disk> {
        match raw {
            "absent" => Some(Disk::Absent),
            _ => u64::from_str_radix(raw, 16).ok().map(Disk::Content),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Identity {
    Named {
        path: PathBuf,
        key: String,
        expected: Disk,
    },
    Untitled,
}

/// One draft file: which document it belongs to and the unsaved text.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Record {
    /// Hex of the absolute document path, or `None` for untitled.
    key: Option<String>,
    /// What the disk held when the draft was written (named only).
    base: Option<Disk>,
    text: String,
}

impl Record {
    fn encode(&self) -> String {
        format!(
            "{MAGIC}\npath {}\nbase {}\n\n{}",
            self.key.as_deref().unwrap_or("-"),
            self.base.map_or_else(|| "-".to_owned(), Disk::encode),
            self.text
        )
    }

    fn decode(bytes: Vec<u8>) -> Option<Record> {
        let raw = String::from_utf8(bytes).ok()?;
        let mut parts = raw.splitn(5, '\n');
        if parts.next()? != MAGIC {
            return None;
        }
        let key = match parts.next()?.strip_prefix("path ")? {
            "-" => None,
            key => Some(key.to_owned()),
        };
        let base = match parts.next()?.strip_prefix("base ")? {
            "-" => None,
            raw => Some(Disk::decode(raw)?),
        };
        if !parts.next()?.is_empty() {
            return None;
        }
        Some(Record {
            key,
            base,
            text: parts.next()?.to_owned(),
        })
    }
}

/// Untitled draft files held by an open `Storage` in this process.
static CLAIMED: Mutex<Vec<(PathBuf, Option<File>)>> = Mutex::new(Vec::new());
static COUNTER: AtomicU64 = AtomicU64::new(0);

fn claim(file: &Path) -> bool {
    let mut claimed = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    if claimed.iter().any(|(f, _)| f == file) {
        return false;
    }
    // macOS runs one app process. Linux starts another per launch, so a draft also needs
    // a lock that other processes see.
    let lock = if crate::platform::MACOS {
        None
    } else {
        match lock_draft(file) {
            Ok(Some(lock)) => Some(lock),
            Ok(None) => return false,
            Err(err) => {
                eprintln!("thoughtbox: could not lock a draft: {err}");
                None
            }
        }
    };
    claimed.push((file.to_path_buf(), lock));
    true
}

/// Takes the lock beside `file`, or `None` while another holder has it. The lock file is
/// left in place: removing it would let two processes lock different files of one name.
fn lock_draft(file: &Path) -> io::Result<Option<File>> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(file.with_extension("lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(err)) => Err(err),
    }
}

fn release(file: &Path) {
    let mut claimed = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    claimed.retain(|(f, _)| f != file);
}

/// Background-safe handle to a document's draft destination.
///
/// Shares a generation counter and I/O lock with its owning [`Storage`] so an
/// explicit save, `save_as`, or newer edit invalidates any in-flight background
/// draft write before it can overwrite newer disk state.
#[derive(Debug, Clone)]
pub struct DraftTarget {
    drafts: PathBuf,
    draft_file: PathBuf,
    identity: Identity,
    lock: Arc<Mutex<()>>,
    generation: Arc<AtomicU64>,
    captured_gen: u64,
}

impl DraftTarget {
    /// Returns `true` if no save or newer edit has superseded this target.
    pub fn is_current(&self) -> bool {
        self.generation.load(Ordering::SeqCst) == self.captured_gen
    }

    /// Writes (or removes) the draft file if this target is still current.
    /// Returns `Ok(true)` if the write ran, or `Ok(false)` if superseded.
    pub fn write_draft_if_current(&self, text: &str) -> io::Result<bool> {
        if !self.is_current() {
            return Ok(false);
        }
        let _guard = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        if !self.is_current() {
            return Ok(false);
        }
        write_draft_record(&self.drafts, &self.draft_file, &self.identity, text)?;
        Ok(true)
    }
}

/// File operations for one open document.
#[derive(Debug)]
pub struct Storage {
    drafts: PathBuf,
    draft_file: PathBuf,
    identity: Identity,
    draft_lock: Arc<Mutex<()>>,
    draft_gen: Arc<AtomicU64>,
}

impl Storage {
    /// Opens a document. `root` holds app state; drafts go in `root/Drafts`.
    ///
    /// Returns the text to show: a recovered draft, else the file's contents,
    /// else `None` for a new document.
    pub fn open(path: Option<PathBuf>, root: PathBuf) -> io::Result<(Self, Option<String>)> {
        let drafts = root.join(DRAFTS_DIR);
        match path {
            Some(path) => Self::open_named(path, drafts),
            None => Self::open_untitled(drafts),
        }
    }

    /// Writes `text` to the document's file atomically and drops its draft.
    ///
    /// When the file changed, vanished or is read-only since it was read, or
    /// the document is untitled, the file is left alone, `text` goes to the
    /// draft and the error carries a [`SaveRefusal`].
    pub fn save(&mut self, text: &str) -> io::Result<()> {
        self.save_checked(text, true)
    }

    /// Like [`Storage::save`] but replaces a file that changed or vanished
    /// on disk, for when the person confirmed it. Read-only files are still
    /// refused.
    pub fn save_replacing(&mut self, text: &str) -> io::Result<()> {
        self.save_checked(text, false)
    }

    /// Writes `text` to `path`, replacing anything there, and makes `path`
    /// this document's file. Any earlier draft is dropped.
    pub fn save_as(&mut self, path: PathBuf, text: &str) -> io::Result<()> {
        self.draft_gen.fetch_add(1, Ordering::SeqCst);
        let _guard = self.draft_lock.lock().unwrap_or_else(|e| e.into_inner());
        let path = std::path::absolute(&path)?;
        refuse_read_only(&path).map_err(SaveRefusal::into_error)?;
        write_atomic(&path, text.as_bytes())?;
        let key = path_key(&path);
        let draft_file = named_draft_file(&self.drafts, &key)?;
        remove_if_exists(&self.draft_file)?;
        remove_if_exists(&draft_file)?;
        self.release_claim();
        self.draft_file = draft_file;
        self.identity = Identity::Named {
            path,
            key,
            expected: Disk::of(Some(text.as_bytes())),
        };
        Ok(())
    }

    /// Keeps `text` as the draft. A named document whose text matches the
    /// disk, or a blank untitled one, has its draft removed instead.
    pub fn draft(&mut self, text: &str) -> io::Result<()> {
        self.draft_gen.fetch_add(1, Ordering::SeqCst);
        let _guard = self.draft_lock.lock().unwrap_or_else(|e| e.into_inner());
        write_draft_record(&self.drafts, &self.draft_file, &self.identity, text)
    }

    /// Invalidates any in-flight background draft write for this document.
    pub fn invalidate_inflight_draft(&self) {
        self.draft_gen.fetch_add(1, Ordering::SeqCst);
    }

    /// Captures a `Send` draft destination for background-thread draft persistence.
    pub fn draft_target(&self) -> DraftTarget {
        DraftTarget {
            drafts: self.drafts.clone(),
            draft_file: self.draft_file.clone(),
            identity: self.identity.clone(),
            lock: Arc::clone(&self.draft_lock),
            generation: Arc::clone(&self.draft_gen),
            captured_gen: self.draft_gen.load(Ordering::SeqCst),
        }
    }

    /// The document's file, or `None` while untitled.
    pub fn path(&self) -> Option<&Path> {
        match &self.identity {
            Identity::Named { path, .. } => Some(path),
            Identity::Untitled => None,
        }
    }

    /// Where this document's draft is kept (it may not exist).
    pub fn draft_path(&self) -> &Path {
        &self.draft_file
    }

    fn open_named(path: PathBuf, drafts: PathBuf) -> io::Result<(Self, Option<String>)> {
        let path = std::path::absolute(&path)?;
        let key = path_key(&path);
        let draft_file = named_draft_file(&drafts, &key)?;
        let disk = read_optional(&path)?;
        let current = Disk::of(disk.as_deref());
        let record = read_optional(&draft_file)?.and_then(Record::decode);
        let (expected, text) = match record {
            Some(record) if disk.as_deref() != Some(record.text.as_bytes()) => {
                (record.base.unwrap_or(current), Some(record.text))
            }
            stale => {
                if stale.is_some() {
                    remove_if_exists(&draft_file)?;
                }
                (current, disk.map(decode_text))
            }
        };
        let identity = Identity::Named {
            path,
            key,
            expected,
        };
        Ok((
            Storage {
                drafts,
                draft_file,
                identity,
                draft_lock: Arc::new(Mutex::new(())),
                draft_gen: Arc::new(AtomicU64::new(0)),
            },
            text,
        ))
    }

    fn open_untitled(drafts: PathBuf) -> io::Result<(Self, Option<String>)> {
        for file in untitled_draft_paths(&drafts)? {
            let Some(record) = read_optional(&file)?.and_then(Record::decode) else {
                continue;
            };
            if record.key.is_some() {
                continue;
            }
            if record.text.trim().is_empty() {
                if claim(&file) {
                    let removed = remove_if_exists(&file);
                    release(&file);
                    removed?;
                }
                continue;
            }
            if claim(&file) {
                let storage = Storage {
                    drafts,
                    draft_file: file,
                    identity: Identity::Untitled,
                    draft_lock: Arc::new(Mutex::new(())),
                    draft_gen: Arc::new(AtomicU64::new(0)),
                };
                return Ok((storage, Some(record.text)));
            }
        }
        loop {
            let file = drafts.join(format!("untitled-{}.{EXTENSION}", fresh_id()));
            if !file.exists() && claim(&file) {
                return Ok((
                    Storage {
                        drafts,
                        draft_file: file,
                        identity: Identity::Untitled,
                        draft_lock: Arc::new(Mutex::new(())),
                        draft_gen: Arc::new(AtomicU64::new(0)),
                    },
                    None,
                ));
            }
        }
    }

    fn save_checked(&mut self, text: &str, guard: bool) -> io::Result<()> {
        self.draft_gen.fetch_add(1, Ordering::SeqCst);
        let _guard = self.draft_lock.lock().unwrap_or_else(|e| e.into_inner());
        let Identity::Named { path, expected, .. } = &self.identity else {
            self.keep(text)?;
            return Err(SaveRefusal::Untitled.into_error());
        };
        let refusal = refuse_read_only(path).err().or_else(|| {
            if !guard {
                return None;
            }
            match read_optional(path) {
                Ok(disk) => refuse_changed(*expected, Disk::of(disk.as_deref())),
                Err(_) => Some(SaveRefusal::Missing),
            }
        });
        if let Some(refusal) = refusal {
            self.keep(text)?;
            return Err(refusal.into_error());
        }
        if let Err(error) = write_atomic(path, text.as_bytes()) {
            self.keep(text)?;
            return Err(error);
        }
        if let Identity::Named { expected, .. } = &mut self.identity {
            *expected = Disk::of(Some(text.as_bytes()));
        }
        remove_if_exists(&self.draft_file)
    }

    fn keep(&self, text: &str) -> io::Result<()> {
        keep_draft(&self.drafts, &self.draft_file, &self.identity, text)
    }

    fn release_claim(&self) {
        if self.identity == Identity::Untitled {
            release(&self.draft_file);
        }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        self.release_claim();
    }
}

fn refuse_changed(expected: Disk, current: Disk) -> Option<SaveRefusal> {
    match (expected, current) {
        (a, b) if a == b => None,
        (Disk::Content(_), Disk::Absent) => Some(SaveRefusal::Missing),
        _ => Some(SaveRefusal::Changed),
    }
}

fn refuse_read_only(path: &Path) -> Result<(), SaveRefusal> {
    match fs::metadata(path) {
        Ok(meta) if meta.permissions().readonly() => Err(SaveRefusal::ReadOnly),
        _ => Ok(()),
    }
}

/// Untitled draft paths, newest first, decoded lazily by `open_untitled`.
fn untitled_draft_paths(drafts: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(drafts) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("untitled-") || !name.ends_with(&format!(".{EXTENSION}")) {
            continue;
        }
        let modified = entry.metadata()?.modified().unwrap_or(UNIX_EPOCH);
        found.push((modified, entry.path()));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(found.into_iter().map(|(_, file)| file).collect())
}

/// The draft file for a named document, stepping past hash collisions.
fn named_draft_file(drafts: &Path, key: &str) -> io::Result<PathBuf> {
    let hash = fnv(key.as_bytes());
    for n in 0u32.. {
        let name = match n {
            0 => format!("file-{hash:016x}.{EXTENSION}"),
            n => format!("file-{hash:016x}-{n}.{EXTENSION}"),
        };
        let file = drafts.join(name);
        match read_optional(&file)?.map(Record::decode) {
            None => return Ok(file),
            Some(Some(record)) if record.key.as_deref() == Some(key) => return Ok(file),
            Some(_) => continue,
        }
    }
    unreachable!("u32 range of draft names exhausted")
}

fn path_key(path: &Path) -> String {
    hex(path.as_os_str().as_encoded_bytes())
}

fn write_draft_record(
    drafts: &Path,
    draft_file: &Path,
    identity: &Identity,
    text: &str,
) -> io::Result<()> {
    match identity {
        Identity::Named { expected, .. } if *expected == Disk::of(Some(text.as_bytes())) => {
            remove_if_exists(draft_file)
        }
        Identity::Untitled if text.trim().is_empty() => remove_if_exists(draft_file),
        _ => keep_draft(drafts, draft_file, identity, text),
    }
}

fn keep_draft(drafts: &Path, draft_file: &Path, identity: &Identity, text: &str) -> io::Result<()> {
    let (key, base) = match identity {
        Identity::Named { key, expected, .. } => (Some(key.clone()), Some(*expected)),
        Identity::Untitled => (None, None),
    };
    let record = Record {
        key,
        base,
        text: text.to_owned(),
    };
    fs::create_dir_all(drafts)?;
    write_atomic_draft(draft_file, record.encode().as_bytes())
}

/// Lightweight atomic writer for internal `.draft` files under `Drafts/`.
/// Skips symlink resolution, permission preservation, and macOS xattr syscalls
/// (all kept on [`write_atomic`] for real user `.md` saves).
fn write_atomic_draft(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let temp = dir.join(format!(
        ".{}.{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err()
        && let Err(err) = fs::remove_file(&temp)
    {
        eprintln!("thoughtbox: temp draft cleanup failed: {err}");
    }
    result
}

/// Writes beside the target and renames into place. Follows symlinks and
/// keeps the replaced file's permissions.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = match fs::canonicalize(path) {
        Ok(target) => target,
        Err(e) if e.kind() == io::ErrorKind::NotFound => path.to_path_buf(),
        Err(e) => return Err(e),
    };
    let name = target
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let dir = match target.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    let permissions = fs::metadata(&target).ok().map(|m| m.permissions());
    // A file we cannot read the attributes of is still saved, without them.
    let attributes = xattr::read_all(&target).unwrap_or_default();
    let temp = dir.join(format!(
        ".{}.{}-{}.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        xattr::write_all(&file, &attributes);
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, &target)?;
        // Makes the rename durable; some file systems refuse, which is harmless.
        let _ = File::open(dir).and_then(|d| d.sync_all());
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// The Finder tags attribute: a binary property list of tag names.
pub const FINDER_TAGS: &str = "com.apple.metadata:_kMDItemUserTags";

/// Every extended attribute of the file at `path` (symlinks followed), by
/// name. Empty where the platform has none.
pub fn extended_attributes(path: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    Ok(xattr::read_all(path)?
        .into_iter()
        .map(|(name, value)| (name.to_string_lossy().into_owned(), value))
        .collect())
}

/// Sets one extended attribute on the file at `path` (symlinks followed).
pub fn set_extended_attribute(path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
    xattr::set(path, name, value)
}

/// Extended attributes through libSystem (`sys/xattr.h`).
#[cfg(target_os = "macos")]
mod xattr {
    use std::ffi::{CString, c_char, c_int, c_void};
    use std::fs::File;
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::io::AsRawFd;
    use std::path::Path;
    use std::ptr;

    /// `errno` when the buffer was too small because the attribute grew.
    const ERANGE: i32 = 34;

    unsafe extern "C" {
        fn listxattr(path: *const c_char, names: *mut c_char, size: usize, options: c_int)
        -> isize;
        fn getxattr(
            path: *const c_char,
            name: *const c_char,
            value: *mut c_void,
            size: usize,
            position: u32,
            options: c_int,
        ) -> isize;
        fn setxattr(
            path: *const c_char,
            name: *const c_char,
            value: *const c_void,
            size: usize,
            position: u32,
            options: c_int,
        ) -> c_int;
        fn fsetxattr(
            fd: c_int,
            name: *const c_char,
            value: *const c_void,
            size: usize,
            position: u32,
            options: c_int,
        ) -> c_int;
    }

    fn c_path(path: &Path) -> io::Result<CString> {
        CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "path holds a NUL byte"))
    }

    fn c_name(name: &str) -> io::Result<CString> {
        CString::new(name)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "name holds a NUL byte"))
    }

    /// Asks for the size, then the bytes, again if they grew in between.
    fn sized(mut call: impl FnMut(*mut u8, usize) -> isize) -> io::Result<Vec<u8>> {
        for _ in 0..8 {
            let size = call(ptr::null_mut(), 0);
            if size < 0 {
                return Err(io::Error::last_os_error());
            }
            let mut buffer = vec![0u8; size as usize];
            if buffer.is_empty() {
                return Ok(buffer);
            }
            let got = call(buffer.as_mut_ptr(), buffer.len());
            if got >= 0 {
                buffer.truncate(got as usize);
                return Ok(buffer);
            }
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(ERANGE) {
                return Err(error);
            }
        }
        Err(io::Error::other(
            "extended attributes kept changing while read",
        ))
    }

    pub fn read_all(path: &Path) -> io::Result<Vec<(CString, Vec<u8>)>> {
        let path = c_path(path)?;
        // SAFETY: `path` is NUL-terminated; the buffer is `size` bytes or null with 0.
        let names = sized(|buf, size| unsafe { listxattr(path.as_ptr(), buf.cast(), size, 0) })?;
        let mut found = Vec::new();
        for name in names.split(|&b| b == 0).filter(|n| !n.is_empty()) {
            let name = CString::new(name).expect("split at NUL");
            // SAFETY: as above, with a NUL-terminated `name`.
            let value = sized(|buf, size| unsafe {
                getxattr(path.as_ptr(), name.as_ptr(), buf.cast(), size, 0, 0)
            });
            // An attribute removed since the list was read is simply gone.
            if let Ok(value) = value {
                found.push((name, value));
            }
        }
        Ok(found)
    }

    /// Best effort: an attribute the system refuses is left off.
    pub fn write_all(file: &File, attributes: &[(CString, Vec<u8>)]) {
        for (name, value) in attributes {
            // SAFETY: `name` is NUL-terminated and `value` is valid for its length.
            unsafe {
                fsetxattr(
                    file.as_raw_fd(),
                    name.as_ptr(),
                    value.as_ptr().cast(),
                    value.len(),
                    0,
                    0,
                );
            }
        }
    }

    pub fn set(path: &Path, name: &str, value: &[u8]) -> io::Result<()> {
        let (path, name) = (c_path(path)?, c_name(name)?);
        // SAFETY: both strings are NUL-terminated and `value` is valid for its length.
        let status = unsafe {
            setxattr(
                path.as_ptr(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
                0,
            )
        };
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

/// Elsewhere attributes are not carried over.
#[cfg(not(target_os = "macos"))]
mod xattr {
    use std::ffi::CString;
    use std::fs::File;
    use std::io;
    use std::path::Path;

    pub fn read_all(_path: &Path) -> io::Result<Vec<(CString, Vec<u8>)>> {
        Ok(Vec::new())
    }

    pub fn write_all(_file: &File, _attributes: &[(CString, Vec<u8>)]) {}

    pub fn set(_path: &Path, _name: &str, _value: &[u8]) -> io::Result<()> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "extended attributes are only kept on macOS",
        ))
    }
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn decode_text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn fresh_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seed = format!(
        "{nanos}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    );
    format!("{:016x}", fnv(seed.as_bytes()))
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Drafts and runtime state (`~/Library/Application Support/Thoughtbox` on macOS).
pub use crate::app_paths::{data_dir as app_support_dir, default_socket_path};

/// `prefs.json`, `keybindings.json` and saved keys. The same directory as
/// [`app_support_dir`] on macOS, `~/.config/thoughtbox` on Linux.
pub fn config_dir() -> PathBuf {
    crate::app_paths::app_dir("XDG_CONFIG_HOME", ".config")
}

/// Legacy Application Support directory from earlier builds (`Thoughtbox RS`).
pub fn legacy_app_support_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    Path::new(&home).join("Library/Application Support/Thoughtbox RS")
}

/// Outcome of one-time legacy Application Support directory migration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationOutcome {
    /// Legacy directory does not exist (fresh install or already cleaned up).
    NoLegacyDir,
    /// Target directory already holds user data (`prefs.json`, `keybindings.json`, or drafts).
    AlreadyPopulated,
    /// Copied legacy files losslessly into target without touching the legacy directory.
    Migrated { files_copied: usize },
}

fn target_has_user_data(target: &Path) -> bool {
    if target.join("prefs.json").is_file() || target.join("keybindings.json").is_file() {
        return true;
    }
    let drafts = target.join(DRAFTS_DIR);
    fs::read_dir(drafts)
        .ok()
        .is_some_and(|mut entries| entries.any(|entry| entry.is_ok()))
}

fn is_transient_runtime_name(name: &std::ffi::OsStr) -> bool {
    matches!(name.to_str(), Some("control.sock" | "control.sock.lock"))
}

fn copy_file_preserving_metadata(src: &Path, dst: &Path) -> io::Result<()> {
    if dst.exists() {
        return Ok(());
    }
    let bytes = fs::read(src)?;
    let perms = fs::metadata(src)?.permissions();
    let attrs = xattr::read_all(src).unwrap_or_default();
    let name = dst
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "destination has no name"))?;
    let dir = dst.parent().unwrap_or_else(|| Path::new("."));
    let temp = dir.join(format!(
        ".{}.{}-{}.migrate.tmp",
        name.to_string_lossy(),
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.set_permissions(perms)?;
        xattr::write_all(&file, &attrs);
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, dst)?;
        Ok(())
    })();
    if result.is_err()
        && let Err(err) = fs::remove_file(&temp)
        && err.kind() != io::ErrorKind::NotFound
    {
        return Err(err);
    }
    result
}

fn copy_tree_lossless(src_dir: &Path, dst_dir: &Path) -> io::Result<usize> {
    fs::create_dir_all(dst_dir)?;
    let mut copied = 0usize;
    for entry in fs::read_dir(src_dir)? {
        let entry = entry?;
        let name = entry.file_name();
        if is_transient_runtime_name(&name) {
            continue;
        }
        let file_type = entry.file_type()?;
        let src_path = entry.path();
        let dst_path = dst_dir.join(&name);
        if file_type.is_dir() {
            copied += copy_tree_lossless(&src_path, &dst_path)?;
        } else if file_type.is_file() && !dst_path.exists() {
            copy_file_preserving_metadata(&src_path, &dst_path)?;
            copied += 1;
        }
    }
    Ok(copied)
}

/// One-time, idempotent, lossless copy from the legacy Application Support directory
/// (`Thoughtbox RS`) into the canonical `Thoughtbox` directory.
///
/// Leaves `legacy` untouched as a safety net and skips transient Unix socket/lock files.
pub fn migrate_legacy_support_dir(legacy: &Path, target: &Path) -> io::Result<MigrationOutcome> {
    if !legacy.is_dir() {
        return Ok(MigrationOutcome::NoLegacyDir);
    }
    if target_has_user_data(target) {
        return Ok(MigrationOutcome::AlreadyPopulated);
    }
    let files_copied = copy_tree_lossless(legacy, target)?;
    Ok(MigrationOutcome::Migrated { files_copied })
}

#[cfg(test)]
#[path = "storage_tests.rs"]
mod storage_tests;
