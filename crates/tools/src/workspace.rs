use crate::{LocalTools, MAX_OUTPUT};
use agent_core::ToolResult;
use anyhow::{Context, Result, ensure};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};
use tokio_util::sync::CancellationToken;

pub(crate) const MAX_FILE: usize = 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
const MAX_SCAN: usize = 64 * MAX_FILE;
const MAX_RESULTS: usize = 200;

pub(crate) fn linked(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn allowed_name(name: &str) -> bool {
    if name.is_empty()
        || name.ends_with(['.', ' '])
        || name.contains([':', '/', '\\', '<', '>', '"', '|', '?', '*'])
        || name.chars().any(char::is_control)
    {
        return false;
    }
    let name = name.to_ascii_lowercase();
    let stem = name.split('.').next().unwrap().trim_end();
    if matches!(stem, "nul" | "aux" | "con" | "prn" | "conin$" | "conout$")
        || ((stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.chars().count() == 4
            && stem.ends_with([
                '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³',
            ]))
    {
        return false;
    }
    // Deny aliases as well as the original spelling on case-insensitive volumes.
    if name.contains('~')
        || name.starts_with(".dumbagent-")
        || name.starts_with(".env")
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("id_ecdsa")
        || ["secret", "credential", "private_key", "private-key"]
            .iter()
            .any(|s| name.contains(s))
    {
        return false;
    }
    !matches!(
        name.as_str(),
        ".git"
            | ".svn"
            | ".hg"
            | ".ssh"
            | ".gnupg"
            | ".aws"
            | ".azure"
            | ".config"
            | ".kube"
            | ".docker"
            | ".codex"
            | ".claude"
            | ".dumbagent"
            | ".npmrc"
            | ".netrc"
            | ".pypirc"
            | ".gitconfig"
            | "auth.json"
            | "token.json"
            | "tokens.json"
            | "target"
            | "node_modules"
    ) && !matches!(
        name.rsplit('.').next(),
        Some("pem" | "key" | "p12" | "pfx" | "jks" | "kdbx" | "env" | "keystore")
    )
}

fn unique_file(file: &File, path: &Path) -> Result<bool> {
    #[cfg(windows)]
    {
        use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle, GetFinalPathNameByHandleW,
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: file owns a live handle and info has the API's exact output type.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut name = vec![0u16; 32768];
        // SAFETY: The buffer length is supplied in UTF-16 code units and
        // Windows returns the number of units excluding the terminating NUL.
        let n = unsafe {
            GetFinalPathNameByHandleW(
                file.as_raw_handle(),
                name.as_mut_ptr(),
                name.len() as u32,
                0,
            )
        } as usize;
        ensure!(n > 0 && n < name.len(), "cannot verify open file location");
        Ok(info.nNumberOfLinks == 1
            && path == Path::new(&std::ffi::OsString::from_wide(&name[..n])))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let opened = file.metadata()?;
        let current = path.symlink_metadata()?;
        Ok(opened.nlink() == 1 && opened.dev() == current.dev() && opened.ino() == current.ino())
    }
}

/// Comparing hashes alone cannot identify a deleted and re-created file.
/// Capture the parent as well, in particular for pending create operations.
pub(crate) fn identity(path: &Path) -> Result<String> {
    let meta = path.symlink_metadata()?;
    ensure!(
        !linked(&meta) && path.canonicalize()? == path,
        "path changed"
    );
    #[cfg(windows)]
    {
        use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
            GetFileInformationByHandle,
        };
        let source = File::options()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: source owns a live handle and info is sized for this API.
        if unsafe { GetFileInformationByHandle(source.as_raw_handle(), &mut info) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(format!(
            "{}:{}:{}",
            info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
        ))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("{}:{}", meta.dev(), meta.ino()))
    }
}

pub(crate) fn open_checked(path: &Path) -> Result<File> {
    let meta = path.symlink_metadata()?;
    ensure!(
        !linked(&meta) && meta.is_file(),
        "regular, unlinked files only"
    );
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
        opts.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = opts.open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && !linked(&meta) && unique_file(&file, path)?,
        "linked files are excluded"
    );
    ensure!(path.canonicalize()? == path, "path changed during access");
    Ok(file)
}

pub(crate) fn bounded_bytes(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let file = open_checked(path)?;
    ensure!(
        file.metadata()?.len() <= limit as u64,
        "file exceeds {limit} byte limit"
    );
    let mut data = Vec::new();
    file.take(limit.saturating_add(1) as u64)
        .read_to_end(&mut data)?;
    ensure!(data.len() <= limit, "file exceeds {limit} byte limit");
    Ok(data)
}

pub(crate) fn text(path: &Path) -> Result<String> {
    text_with_limit(path, MAX_FILE)
}

fn text_with_limit(path: &Path, limit: usize) -> Result<String> {
    let data = bounded_bytes(path, limit)?;
    ensure!(!data.contains(&0), "binary file");
    String::from_utf8(data).context("only UTF-8 text files are supported")
}

// The same ignore checks apply to explicit reads, writes and discovery. Loading
// rules through open_checked also prevents a symlinked ignore file reading data.
fn rules(dir: &Path) -> Result<Gitignore> {
    let mut builder = GitignoreBuilder::new(dir);
    for name in [".gitignore", ".ignore"] {
        let file = dir.join(name);
        if file.try_exists()? {
            for line in text(&file)?.trim_start_matches('\u{feff}').lines() {
                builder.add_line(None, line)?;
            }
        }
    }
    Ok(builder.build()?)
}

pub(crate) fn relative(raw: &str) -> Result<PathBuf> {
    ensure!(raw.len() <= 4096, "path too long");
    let mut path = PathBuf::new();
    for (depth, part) in raw.split(['/', '\\']).enumerate() {
        ensure!(depth < 48, "path too deep");
        ensure!(allowed_name(part), "unsafe or excluded path");
        path.push(part);
    }
    Ok(path)
}

pub(crate) fn valid_read_path(raw: &str) -> Result<()> {
    if let Some(relative) = raw.strip_prefix("~/") {
        ensure!(
            !relative.is_empty(),
            "expected a file below the home directory"
        );
        relative_path(relative)?;
        return Ok(());
    }
    relative(raw).map(|_| ())
}

fn relative_path(raw: &str) -> Result<PathBuf> {
    relative(raw)
}

impl LocalTools {
    /// One level of the project tree for lazy UI expansion. The returned names
    /// are still untrusted. Resolve them again on every subsequent read.
    pub fn list_directory(&self, raw: &str) -> Result<Vec<String>> {
        let (dir, stack) = self.directory(raw)?;
        let mut items = Vec::new();
        for (count, entry) in fs::read_dir(&dir)?.enumerate() {
            ensure!(count < MAX_ENTRIES, "directory too large to enumerate");
            let entry = entry?;
            if !entry.file_name().to_str().is_some_and(allowed_name) {
                continue;
            }
            let path = entry.path();
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if linked(&meta)
                || path.starts_with(self.checkpoints.parent().unwrap())
                || ignored(&stack, &path, meta.is_dir())
                || path.canonicalize().ok().as_ref() != Some(&path)
            {
                continue;
            }
            let rel = path
                .strip_prefix(&self.root)?
                .to_string_lossy()
                .replace('\\', "/");
            if meta.is_dir() {
                items.push(format!("{rel}/"));
            } else if meta.is_file() && open_checked(&path).is_ok() {
                items.push(rel);
            }
        }
        items.sort_by(|a, b| b.ends_with('/').cmp(&a.ends_with('/')).then(a.cmp(b)));
        Ok(items)
    }

    fn directory(&self, raw: &str) -> Result<(PathBuf, Vec<Gitignore>)> {
        let mut dir = self.root.clone();
        ensure!(dir.canonicalize()? == dir, "workspace changed");
        let mut stack = vec![rules(&dir)?];
        if !raw.is_empty() {
            for part in &relative(raw.strip_suffix('/').unwrap_or(raw))? {
                dir.push(part);
                let meta = dir.symlink_metadata()?;
                ensure!(
                    !dir.starts_with(self.checkpoints.parent().unwrap())
                        && !ignored(&stack, &dir, true)
                        && meta.is_dir()
                        && !linked(&meta)
                        && dir.canonicalize()? == dir,
                    "directory inaccessible"
                );
                stack.push(rules(&dir)?);
            }
        }
        Ok((dir, stack))
    }

    /// Read media and project instructions with the same path and link policy as text files.
    pub fn read_attachment(&self, relative: &str, max_bytes: usize) -> Result<Vec<u8>> {
        bounded_bytes(&self.resolve(relative)?, max_bytes)
    }

    /// User-selected external file for desktop import only. Never expose this
    /// method to the model. Windows may let us traverse an ancestor without
    /// granting access to open a handle to that directory. Check each component
    /// by metadata and apply ignore rules from the drive root. Verify the exact
    /// canonical path again on the opened file handle in bounded_bytes.
    pub fn read_external_attachment(&self, canonical: &Path, max_bytes: usize) -> Result<Vec<u8>> {
        ensure!(
            canonical.is_absolute()
                && canonical.canonicalize()? == canonical
                && !canonical.starts_with(self.checkpoints.parent().unwrap()),
            "invalid attachment path"
        );
        let root = canonical.ancestors().last().context("invalid drive")?;
        let names = relative(
            canonical
                .strip_prefix(root)?
                .to_str()
                .context("invalid path")?,
        )?;
        let mut path = root.to_owned();
        let mut stack = Vec::new();
        for name in &names {
            stack.push(rules(&path)?);
            path.push(name);
            let meta = path.symlink_metadata()?;
            ensure!(
                !linked(&meta)
                    && (path == canonical || meta.is_dir())
                    && !ignored(&stack, &path, meta.is_dir()),
                "linked or excluded attachment"
            );
        }
        ensure!(path == canonical, "attachment path changed");
        bounded_bytes(canonical, max_bytes)
    }

    pub(crate) fn resolve(&self, raw: &str) -> Result<PathBuf> {
        let rel = relative(raw)?;
        let mut path = self.root.clone();
        ensure!(path.canonicalize()? == path, "workspace changed");
        let mut parts = rel.iter().peekable();
        let mut stack = Vec::new();
        while let Some(name) = parts.next() {
            let is_dir = parts.peek().is_some();
            stack.push(rules(&path)?);
            path.push(name);
            ensure!(
                !path.starts_with(self.checkpoints.parent().unwrap()),
                "private data directory"
            );
            ensure!(!ignored(&stack, &path, is_dir), "ignored path");
            match path.symlink_metadata() {
                Ok(meta) => {
                    ensure!(
                        !linked(&meta) && path.canonicalize()? == path,
                        "links and aliases are excluded"
                    );
                    ensure!(
                        if is_dir {
                            meta.is_dir()
                        } else {
                            meta.is_file()
                        },
                        "unexpected file type"
                    );
                }
                Err(e) if !is_dir && e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(path)
    }

    fn resolve_read(&self, raw: &str) -> Result<PathBuf> {
        let Some(relative) = raw.strip_prefix("~/") else {
            return self.resolve(raw);
        };
        let home = std::env::var_os("HOME").context("home directory unavailable")?;
        let root = PathBuf::from(home).canonicalize()?;
        let rel = relative_path(relative)?;
        let mut path = root.clone();
        let mut stack = Vec::new();
        let mut parts = rel.iter().peekable();
        while let Some(name) = parts.next() {
            let is_dir = parts.peek().is_some();
            stack.push(rules(&path)?);
            path.push(name);
            ensure!(!ignored(&stack, &path, is_dir), "ignored path");
            let meta = path.symlink_metadata()?;
            ensure!(
                !linked(&meta) && path.canonicalize()? == path,
                "links and aliases are excluded"
            );
            ensure!(
                if is_dir {
                    meta.is_dir()
                } else {
                    meta.is_file()
                },
                "unexpected file type"
            );
        }
        ensure!(path.starts_with(&root), "home path escaped home directory");
        Ok(path)
    }

    pub(crate) fn read(&self, path: &str, start: usize, end: usize) -> Result<ToolResult> {
        ensure!(
            start != 0 && start <= end,
            "line range starts at 1, inclusive"
        );
        let data = text(&self.resolve_read(path)?)?;
        Ok(Self::numbered(path, &data, start, end))
    }

    fn numbered(path: &str, data: &str, start: usize, end: usize) -> ToolResult {
        let mut output = ToolResult::ok("");
        let mut count = 0;
        for (i, line) in data
            .trim_start_matches('\u{feff}')
            .lines()
            .enumerate()
            .take(end)
            .skip(start - 1)
        {
            if !append(
                &mut output,
                &mut count,
                &format!("{path}:{}: {line}", i + 1),
            ) {
                break;
            }
        }
        if output.output.is_empty() {
            output.output = format!("{path}: no lines in requested range");
        }
        output
    }

    /// Stage all rows locally. A failed member must never expose a prefix
    /// through the tool result, the error message or the streaming channel.
    pub(crate) fn read_files(
        &self,
        paths: &[String],
        cancel: &CancellationToken,
    ) -> Result<ToolResult> {
        let mut combined = String::new();
        let mut remaining = MAX_OUTPUT;
        for path in paths {
            ensure!(!cancel.is_cancelled(), "cancelled");
            let data = self
                .resolve_read(path)
                .and_then(|file| text_with_limit(&file, remaining))
                .map_err(|_| {
                    anyhow::anyhow!("cannot read all requested files within policy and size limits")
                })?;
            remaining -= data.len();
            ensure!(
                !data.trim_start_matches('\u{feff}').is_empty() && !agent_core::sensitive(&data),
                "empty or sensitive file in batch"
            );
            let member = Self::numbered(path, &data, 1, usize::MAX);
            ensure!(
                !member.truncated && combined.len() + member.output.len() <= MAX_OUTPUT,
                "complete numbered files exceed the batch limit"
            );
            combined.push_str(&member.output);
        }
        ensure!(!cancel.is_cancelled(), "cancelled");
        ensure!(!agent_core::sensitive(&combined), "sensitive file in batch");
        Ok(ToolResult::ok(combined))
    }

    pub(crate) fn scan(
        &self,
        query: Option<String>,
        cancel: CancellationToken,
    ) -> Result<ToolResult> {
        let mut scan = Scan {
            query,
            sources: None,
            cancel,
            output: ToolResult::ok(""),
            entries: 0,
            bytes: 0,
            results: 0,
            skipped: 0,
        };
        scan.dir(self, &self.root, &mut Vec::new())?;
        if scan.output.output.is_empty() {
            scan.output.output.push_str("No matches.\n");
        }
        if scan.skipped > 0 {
            scan.output.output.push_str(&format!(
                "{} files skipped (unreadable, linked, binary or too large).\n",
                scan.skipped
            ));
        }
        Ok(scan.output)
    }

    pub(crate) fn symbol_paths(
        &self,
        cancel: CancellationToken,
    ) -> Result<(Vec<String>, bool, usize)> {
        let mut scan = Scan {
            query: None,
            sources: Some(Vec::new()),
            cancel,
            output: ToolResult::ok(""),
            entries: 0,
            bytes: 0,
            results: 0,
            skipped: 0,
        };
        scan.dir(self, &self.root, &mut Vec::new())?;
        Ok((
            scan.sources.unwrap_or_default(),
            scan.output.truncated,
            scan.skipped,
        ))
    }
}

fn ignored(stack: &[Gitignore], path: &Path, is_dir: bool) -> bool {
    stack
        .iter()
        .rev()
        .map(|rule| rule.matched(path, is_dir))
        .find(|v| !v.is_none())
        .is_some_and(|v| v.is_ignore())
}

fn append(output: &mut ToolResult, count: &mut usize, line: &str) -> bool {
    if *count >= MAX_RESULTS || output.output.len() + line.len() + 1 > MAX_OUTPUT - 128 {
        if *count == 0 {
            output
                .output
                .push_str(&line[..line.floor_char_boundary(MAX_OUTPUT - 128)]);
        }
        output.truncated = true;
        return false;
    }
    output.output.push_str(line);
    output.output.push('\n');
    *count += 1;
    true
}

struct Scan {
    query: Option<String>,
    sources: Option<Vec<String>>,
    cancel: CancellationToken,
    output: ToolResult,
    entries: usize,
    bytes: usize,
    results: usize,
    skipped: usize,
}

impl Scan {
    fn dir(&mut self, tools: &LocalTools, dir: &Path, stack: &mut Vec<Gitignore>) -> Result<()> {
        ensure!(dir.canonicalize()? == dir, "directory changed");
        stack.push(rules(dir)?);
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir)? {
            ensure!(!self.cancel.is_cancelled(), "cancelled");
            if self.entries >= MAX_ENTRIES {
                self.output.truncated = true;
                break;
            }
            self.entries += 1;
            let entry = entry?;
            if entry.file_name().to_str().is_some_and(allowed_name) {
                paths.push(entry.path());
            }
        }
        paths.sort();
        for path in paths {
            ensure!(!self.cancel.is_cancelled(), "cancelled");
            let Ok(meta) = path.symlink_metadata() else {
                self.skipped += 1;
                continue;
            };
            if linked(&meta)
                || path.starts_with(tools.checkpoints.parent().unwrap())
                || ignored(stack, &path, meta.is_dir())
            {
                continue;
            }
            if meta.is_dir() {
                if stack.len() < 48 && self.entries < MAX_ENTRIES {
                    self.dir(tools, &path, stack)?;
                } else {
                    self.output.truncated = true;
                }
            } else if meta.is_file() {
                let rel = path
                    .strip_prefix(&tools.root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(files) = &mut self.sources {
                    if crate::symbols::language(&rel).is_some() {
                        files.push(rel);
                    }
                } else if let Some(query) = &self.query {
                    if meta.len() > MAX_FILE as u64 {
                        self.skipped += 1;
                        continue;
                    }
                    self.bytes += meta.len() as usize;
                    if self.bytes > MAX_SCAN {
                        self.output.truncated = true;
                        break;
                    }
                    let Ok(data) = text(&path) else {
                        self.skipped += 1;
                        continue;
                    };
                    for (i, line) in data.trim_start_matches('\u{feff}').lines().enumerate() {
                        if line.contains(query)
                            && !append(
                                &mut self.output,
                                &mut self.results,
                                &format!("{rel}:{}: {line}", i + 1),
                            )
                        {
                            break;
                        }
                    }
                } else {
                    append(&mut self.output, &mut self.results, &rel);
                }
            }
            if self.output.truncated {
                break;
            }
        }
        stack.pop();
        Ok(())
    }
}
