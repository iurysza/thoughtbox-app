//! Safe saving and draft recovery for Thought Box documents.
//!
//! A document is either named (backed by a file) or untitled. Edits that are
//! not yet on disk live as drafts under `<root>/Drafts`, one file per
//! document, so they survive a crash or a refused save.
//!
//! Rules, following the original Write On (`docs/using.md`, `FileStore.swift`):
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
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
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
static CLAIMED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static COUNTER: AtomicU64 = AtomicU64::new(0);

fn claim(file: &Path) -> bool {
    let mut claimed = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    if claimed.iter().any(|f| f == file) {
        return false;
    }
    claimed.push(file.to_path_buf());
    true
}

fn release(file: &Path) {
    let mut claimed = CLAIMED.lock().unwrap_or_else(|e| e.into_inner());
    claimed.retain(|f| f != file);
}

/// File operations for one open document.
#[derive(Debug)]
pub struct Storage {
    drafts: PathBuf,
    draft_file: PathBuf,
    identity: Identity,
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
        match &self.identity {
            Identity::Named { expected, .. } if *expected == Disk::of(Some(text.as_bytes())) => {
                remove_if_exists(&self.draft_file)
            }
            Identity::Untitled if text.trim().is_empty() => remove_if_exists(&self.draft_file),
            _ => self.keep(text),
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
            },
            text,
        ))
    }

    fn open_untitled(drafts: PathBuf) -> io::Result<(Self, Option<String>)> {
        for (file, record) in untitled_drafts(&drafts)? {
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
                    },
                    None,
                ));
            }
        }
    }

    fn save_checked(&mut self, text: &str, guard: bool) -> io::Result<()> {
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
        let (key, base) = match &self.identity {
            Identity::Named { key, expected, .. } => (Some(key.clone()), Some(*expected)),
            Identity::Untitled => (None, None),
        };
        let record = Record {
            key,
            base,
            text: text.to_owned(),
        };
        fs::create_dir_all(&self.drafts)?;
        write_atomic(&self.draft_file, record.encode().as_bytes())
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

/// Untitled drafts, newest first.
fn untitled_drafts(drafts: &Path) -> io::Result<Vec<(PathBuf, Record)>> {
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
        let file = entry.path();
        let Some(record) = read_optional(&file)?.and_then(Record::decode) else {
            continue;
        };
        if record.key.is_some() {
            continue;
        }
        let modified = entry.metadata()?.modified().unwrap_or(UNIX_EPOCH);
        found.push((modified, file, record));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Ok(found
        .into_iter()
        .map(|(_, file, record)| (file, record))
        .collect())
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh directory under this repo's `target/`, removed afterwards.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let base = option_env!("CARGO_MANIFEST_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::current_dir().unwrap());
            let dir = base.join("target").join("storage-tests").join(format!(
                "{name}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.join("docs")).unwrap();
            Scratch(dir)
        }

        fn root(&self) -> PathBuf {
            self.0.join("state")
        }

        fn doc(&self, name: &str) -> PathBuf {
            self.0.join("docs").join(name)
        }

        fn drafts(&self) -> Vec<PathBuf> {
            let mut files: Vec<_> = match fs::read_dir(self.root().join(DRAFTS_DIR)) {
                Ok(entries) => entries.map(|e| e.unwrap().path()).collect(),
                Err(_) => Vec::new(),
            };
            files.sort();
            files
        }

        fn stray_temps(&self) -> Vec<PathBuf> {
            let mut found = Vec::new();
            for dir in [self.0.join("docs"), self.root().join(DRAFTS_DIR)] {
                if let Ok(entries) = fs::read_dir(dir) {
                    for e in entries {
                        let path = e.unwrap().path();
                        if path.to_string_lossy().ends_with(".tmp") {
                            found.push(path);
                        }
                    }
                }
            }
            found
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn open(s: &Scratch, path: Option<PathBuf>) -> (Storage, Option<String>) {
        Storage::open(path, s.root()).unwrap()
    }

    fn refusal(result: io::Result<()>) -> SaveRefusal {
        SaveRefusal::of(&result.unwrap_err()).expect("a save refusal")
    }

    #[test]
    fn opens_and_saves_an_existing_file() {
        let s = Scratch::new("existing");
        let doc = s.doc("a.md");
        fs::write(&doc, "# Hello\n").unwrap();
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("# Hello\n"));
        store.save("# Hello\n\nMore.").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "# Hello\n\nMore.");
        store.save("Again").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "Again");
        assert!(s.drafts().is_empty());
        assert!(s.stray_temps().is_empty());
    }

    #[test]
    fn creates_a_new_named_file() {
        let s = Scratch::new("new");
        let doc = s.doc("new.md");
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text, None);
        store.save("fresh").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "fresh");
        assert_eq!(store.path(), Some(doc.as_path()));
    }

    #[test]
    fn recovers_a_named_draft_after_a_crash() {
        let s = Scratch::new("named-recover");
        let doc = s.doc("a.md");
        fs::write(&doc, "saved").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        store.draft("saved plus edits").unwrap();
        assert!(store.draft_path().exists());
        drop(store);

        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("saved plus edits"));
        assert_eq!(fs::read_to_string(&doc).unwrap(), "saved");
        store.save("saved plus edits").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "saved plus edits");
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn discards_a_draft_that_matches_the_disk() {
        let s = Scratch::new("named-match");
        let doc = s.doc("a.md");
        fs::write(&doc, "one").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        store.draft("two").unwrap();
        drop(store);
        fs::write(&doc, "two").unwrap();
        let (_store, text) = open(&s, Some(doc));
        assert_eq!(text.as_deref(), Some("two"));
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn a_draft_equal_to_the_disk_is_removed() {
        let s = Scratch::new("named-undo");
        let doc = s.doc("a.md");
        fs::write(&doc, "base").unwrap();
        let (mut store, _) = open(&s, Some(doc));
        store.draft("edited").unwrap();
        assert_eq!(s.drafts().len(), 1);
        store.draft("base").unwrap();
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn refuses_to_overwrite_an_externally_changed_file() {
        let s = Scratch::new("conflict");
        let doc = s.doc("a.md");
        fs::write(&doc, "mine").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        fs::write(&doc, "theirs").unwrap();

        assert_eq!(refusal(store.save("mine, edited")), SaveRefusal::Changed);
        assert_eq!(fs::read_to_string(&doc).unwrap(), "theirs");
        assert_eq!(s.drafts().len(), 1);
        drop(store);

        // The recovered draft remembers what the disk held when it was kept.
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("mine, edited"));
        assert_eq!(refusal(store.save("mine, edited")), SaveRefusal::Changed);
        assert_eq!(fs::read_to_string(&doc).unwrap(), "theirs");

        store.save_replacing("mine, edited").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "mine, edited");
        assert!(s.drafts().is_empty());
        store.save("later").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "later");
    }

    #[test]
    fn refuses_to_recreate_a_deleted_file() {
        let s = Scratch::new("missing");
        let doc = s.doc("a.md");
        fs::write(&doc, "here").unwrap();
        let (mut store, _) = open(&s, Some(doc.clone()));
        fs::remove_file(&doc).unwrap();
        let error = store.save("edits").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(SaveRefusal::of(&error), Some(SaveRefusal::Missing));
        assert!(!doc.exists());
        drop(store);
        let (_store, text) = open(&s, Some(doc));
        assert_eq!(text.as_deref(), Some("edits"));
    }

    #[test]
    fn refuses_a_file_created_by_someone_else() {
        let s = Scratch::new("appeared");
        let doc = s.doc("a.md");
        let (mut store, _) = open(&s, Some(doc.clone()));
        fs::write(&doc, "theirs").unwrap();
        assert_eq!(refusal(store.save("mine")), SaveRefusal::Changed);
        assert_eq!(fs::read_to_string(&doc).unwrap(), "theirs");
    }

    #[test]
    fn leaves_read_only_files_alone() {
        let s = Scratch::new("readonly");
        let doc = s.doc("a.md");
        fs::write(&doc, "locked").unwrap();
        let mut perms = fs::metadata(&doc).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&doc, perms.clone()).unwrap();

        let (mut store, _) = open(&s, Some(doc.clone()));
        assert_eq!(refusal(store.save("changed")), SaveRefusal::ReadOnly);
        assert_eq!(
            refusal(store.save_replacing("changed")),
            SaveRefusal::ReadOnly
        );
        assert_eq!(fs::read_to_string(&doc).unwrap(), "locked");
        assert_eq!(s.drafts().len(), 1);

        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        fs::set_permissions(&doc, perms).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn keeps_permissions_and_symlinks() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let s = Scratch::new("links");
        let real = s.doc("real.md");
        let link = s.doc("link.md");
        fs::write(&real, "before").unwrap();
        fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&real, &link).unwrap();

        let (mut store, text) = open(&s, Some(link.clone()));
        assert_eq!(text.as_deref(), Some("before"));
        store.save("after").unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "after");
        assert_eq!(
            fs::metadata(&real).unwrap().permissions().mode() & 0o777,
            0o640
        );
        assert!(s.stray_temps().is_empty());
    }

    #[test]
    fn recovers_an_untitled_draft() {
        let s = Scratch::new("untitled");
        let (mut store, text) = open(&s, None);
        assert_eq!(text, None);
        assert_eq!(store.path(), None);
        store.draft("a thought").unwrap();
        drop(store);

        let (_store, text) = open(&s, None);
        assert_eq!(text.as_deref(), Some("a thought"));
    }

    #[test]
    fn untitled_drafts_go_to_one_window_each() {
        let s = Scratch::new("untitled-claim");
        let (mut first, _) = open(&s, None);
        first.draft("first").unwrap();
        let (mut second, _) = open(&s, None);
        second.draft("second").unwrap();
        drop(first);
        drop(second);

        let (_a, a) = open(&s, None);
        let (_b, b) = open(&s, None);
        let (_c, c) = open(&s, None);
        let mut got = [a.unwrap(), b.unwrap()];
        got.sort();
        assert_eq!(got, ["first".to_owned(), "second".to_owned()]);
        assert_eq!(c, None);
    }

    #[test]
    fn blank_untitled_drafts_are_dropped() {
        let s = Scratch::new("untitled-blank");
        let (mut store, _) = open(&s, None);
        store.draft("words").unwrap();
        assert_eq!(s.drafts().len(), 1);
        store.draft("  \n").unwrap();
        assert!(s.drafts().is_empty());
        drop(store);

        let blank = Record {
            key: None,
            base: None,
            text: "\n\t ".to_owned(),
        };
        fs::write(
            s.root().join(DRAFTS_DIR).join("untitled-0.draft"),
            blank.encode(),
        )
        .unwrap();
        let (_store, text) = open(&s, None);
        assert_eq!(text, None);
        assert!(s.drafts().is_empty());
    }

    #[test]
    fn untitled_save_keeps_a_draft_until_save_as() {
        let s = Scratch::new("save-as");
        let (mut store, _) = open(&s, None);
        let error = store.save("draft text").unwrap_err();
        assert_eq!(SaveRefusal::of(&error), Some(SaveRefusal::Untitled));
        assert_eq!(s.drafts().len(), 1);

        let doc = s.doc("chosen.md");
        store.save_as(doc.clone(), "draft text").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "draft text");
        assert!(s.drafts().is_empty());
        assert_eq!(store.path(), Some(doc.as_path()));

        store.save("more").unwrap();
        assert_eq!(fs::read_to_string(&doc).unwrap(), "more");
        drop(store);
        let (_store, text) = open(&s, None);
        assert_eq!(text, None, "the untitled draft no longer exists");
    }

    #[test]
    fn ignores_unreadable_draft_files() {
        let s = Scratch::new("corrupt");
        let drafts = s.root().join(DRAFTS_DIR);
        fs::create_dir_all(&drafts).unwrap();
        fs::write(drafts.join("untitled-bad.draft"), "not a draft").unwrap();
        let doc = s.doc("a.md");
        fs::write(&doc, "disk").unwrap();
        let key = path_key(&std::path::absolute(&doc).unwrap());
        fs::write(
            drafts.join(format!("file-{:016x}.draft", fnv(key.as_bytes()))),
            [0xff, 0xfe],
        )
        .unwrap();

        let (_u, text) = open(&s, None);
        assert_eq!(text, None);
        let (mut store, text) = open(&s, Some(doc.clone()));
        assert_eq!(text.as_deref(), Some("disk"));
        store.draft("edit").unwrap();
        assert_ne!(
            store.draft_path(),
            drafts.join(format!("file-{:016x}.draft", fnv(key.as_bytes())))
        );
        drop(store);
        let (_store, text) = open(&s, Some(doc));
        assert_eq!(text.as_deref(), Some("edit"));
    }

    #[test]
    fn records_round_trip() {
        let named = Record {
            key: Some("2f61".to_owned()),
            base: Some(Disk::Content(7)),
            text: "a\n\nb\n".to_owned(),
        };
        let absent = Record {
            key: Some("2f62".to_owned()),
            base: Some(Disk::Absent),
            text: String::new(),
        };
        let untitled = Record {
            key: None,
            base: None,
            text: "path x\nbase y\n".to_owned(),
        };
        for record in [named, absent, untitled] {
            assert_eq!(Record::decode(record.encode().into_bytes()), Some(record));
        }
    }

    /// Finder's tag list as Finder writes it: a binary property list holding an
    /// array of `name\ncolour` strings (short ASCII only, which is all tests need).
    #[cfg(target_os = "macos")]
    fn finder_tags_plist(tags: &[&str]) -> Vec<u8> {
        assert!(tags.len() < 15 && tags.iter().all(|t| t.is_ascii() && t.len() < 15));
        let mut out = b"bplist00".to_vec();
        let mut offsets = vec![out.len()];
        out.push(0xA0 | tags.len() as u8);
        out.extend((1..=tags.len()).map(|r| r as u8));
        for tag in tags {
            offsets.push(out.len());
            out.push(0x50 | tag.len() as u8);
            out.extend_from_slice(tag.as_bytes());
        }
        let table = out.len();
        out.extend(offsets.iter().map(|&o| u8::try_from(o).unwrap()));
        out.extend_from_slice(&[0, 0, 0, 0, 0, 0, 1, 1]);
        out.extend_from_slice(&(offsets.len() as u64).to_be_bytes());
        out.extend_from_slice(&0u64.to_be_bytes());
        out.extend_from_slice(&(table as u64).to_be_bytes());
        out
    }

    #[cfg(target_os = "macos")]
    fn attribute(path: &Path, name: &str) -> Option<Vec<u8>> {
        extended_attributes(path)
            .unwrap()
            .into_iter()
            .find_map(|(n, v)| (n == name).then_some(v))
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keeps_finder_tags_and_custom_attributes_across_saves() {
        let s = Scratch::new("xattrs");
        let doc = s.doc("tagged.md");
        fs::write(&doc, "before").unwrap();
        let tags = finder_tags_plist(&["Red\n6", "Work"]);
        let big: Vec<u8> = (0..20_000u32).map(|i| (i % 251) as u8).collect();
        set_extended_attribute(&doc, FINDER_TAGS, &tags).unwrap();
        set_extended_attribute(&doc, "com.thoughtbox.test", b"kept").unwrap();
        set_extended_attribute(&doc, "com.thoughtbox.big", &big).unwrap();
        set_extended_attribute(&doc, "com.thoughtbox.empty", b"").unwrap();

        let (mut store, _) = open(&s, Some(doc.clone()));
        store.save("after").unwrap();
        store.save("after again").unwrap();

        assert_eq!(fs::read_to_string(&doc).unwrap(), "after again");
        assert_eq!(attribute(&doc, FINDER_TAGS), Some(tags));
        assert_eq!(
            attribute(&doc, "com.thoughtbox.test").as_deref(),
            Some(&b"kept"[..])
        );
        assert_eq!(attribute(&doc, "com.thoughtbox.big"), Some(big));
        assert_eq!(attribute(&doc, "com.thoughtbox.empty"), Some(Vec::new()));
        assert!(s.stray_temps().is_empty());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn keeps_attributes_through_a_symlink_and_a_confirmed_replace() {
        use std::os::unix::fs::symlink;
        let s = Scratch::new("xattr-links");
        let real = s.doc("real.md");
        let link = s.doc("link.md");
        fs::write(&real, "one").unwrap();
        symlink(&real, &link).unwrap();
        let tags = finder_tags_plist(&["Blue\n4"]);
        set_extended_attribute(&real, FINDER_TAGS, &tags).unwrap();

        let (mut store, _) = open(&s, Some(link.clone()));
        fs::write(&real, "changed elsewhere").unwrap();
        assert_eq!(refusal(store.save("two")), SaveRefusal::Changed);
        assert_eq!(attribute(&real, FINDER_TAGS), Some(tags.clone()));
        store.save_replacing("two").unwrap();

        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&real).unwrap(), "two");
        assert_eq!(attribute(&real, FINDER_TAGS), Some(tags));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn saves_files_without_attributes_and_new_files() {
        let s = Scratch::new("xattr-none");
        let plain = s.doc("plain.md");
        fs::write(&plain, "x").unwrap();
        let (mut store, _) = open(&s, Some(plain.clone()));
        store.save("y").unwrap();
        assert!(attribute(&plain, "com.thoughtbox.test").is_none());

        let fresh = s.doc("fresh.md");
        let (mut store, _) = open(&s, Some(fresh.clone()));
        store.save("new").unwrap();
        assert_eq!(fs::read_to_string(&fresh).unwrap(), "new");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn rejects_names_with_nul_bytes() {
        let s = Scratch::new("xattr-nul");
        let doc = s.doc("a.md");
        fs::write(&doc, "x").unwrap();
        let error = set_extended_attribute(&doc, "bad\0name", b"v").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(extended_attributes(&s.doc("missing.md")).is_err());
    }
}
