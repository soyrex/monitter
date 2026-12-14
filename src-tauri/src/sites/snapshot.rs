//! Bounded, descriptor-relative collection of a static site.
//!
//! Only explicit files or a directory with an index.html may be selected. The
//! staged manifest describes the exact bytes copied, not the live source tree.
use sha2::{Digest, Sha256};
use std::path::Path;

const MAX_FILE: u64 = 4 * 1024 * 1024;
const MAX_TOTAL: u64 = 24 * 1024 * 1024;
const MAX_FILES: usize = 256;

fn valid_component(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.ends_with(' ')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b' '))
}

fn sensitive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with('.')
        || matches!(
            n.as_str(),
            "relay.json" | "library.json" | "id_rsa" | "id_ed25519"
        )
        || n.ends_with(".map")
        || n.contains("secret")
        || n.contains("credential")
        || n.contains("password")
        || n.contains("token")
        || [".pem", ".key", ".p12", ".pfx", ".keystore", ".env"]
            .iter()
            .any(|x| n.ends_with(x))
}

fn components(path: &str) -> Result<Vec<&str>, String> {
    if path.len() > 1024 || path.is_empty() || path.starts_with('/') || path.contains('\\') {
        return Err("Invalid relative site path".into());
    }
    let parts: Vec<_> = path.split('/').collect();
    if parts.iter().any(|p| !valid_component(p) || sensitive(p)) {
        return Err("Unsafe or sensitive site path".into());
    }
    Ok(parts)
}

fn mime(path: &str) -> &'static str {
    match path
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        "txt" | "md" => "text/plain; charset=utf-8",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "xml" => "application/xml",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn page(title: &str, body: &str) -> Vec<u8> {
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>{}</title></head><body>{}</body></html>", escape(title), body).into_bytes()
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::{
        collections::HashSet,
        ffi::{CStr, CString},
        fs::File,
        io::{Read, Write},
        os::{
            fd::{AsRawFd, FromRawFd, RawFd},
            unix::fs::MetadataExt,
        },
    };

    fn c(s: &str) -> Result<CString, String> {
        CString::new(s).map_err(|_| "Invalid path".into())
    }
    fn error(what: &str) -> String {
        format!("{}: {}", what, std::io::Error::last_os_error())
    }
    fn open_root(path: &Path) -> Result<File, String> {
        use std::os::unix::ffi::OsStrExt;
        let p = CString::new(path.as_os_str().as_bytes()).map_err(|_| "Invalid directory path")?;
        let fd = unsafe {
            libc::open(
                p.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            )
        };
        if fd < 0 {
            Err(error("Cannot open site directory"))
        } else {
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    }
    fn open_at(dir: RawFd, name: &str, directory: bool) -> Result<File, String> {
        let name = c(name)?;
        let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
        if unsafe {
            libc::fstatat(
                dir,
                name.as_ptr(),
                info.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        } < 0
        {
            return Err(error("Cannot inspect site entry"));
        }
        let mode = unsafe { info.assume_init() }.st_mode & libc::S_IFMT;
        if mode != libc::S_IFREG && mode != libc::S_IFDIR {
            return Err("Site entry is a symlink or special file".into());
        }
        let flags = libc::O_RDONLY
            | libc::O_CLOEXEC
            | libc::O_NOFOLLOW
            | libc::O_NONBLOCK
            | if directory { libc::O_DIRECTORY } else { 0 };
        let fd = unsafe { libc::openat(dir, name.as_ptr(), flags) };
        if fd < 0 {
            Err(error("Cannot safely open site entry"))
        } else {
            Ok(unsafe { File::from_raw_fd(fd) })
        }
    }
    fn names(dir: &File) -> Result<Vec<String>, String> {
        // A separate descriptor prevents fdopendir from taking ownership of dir.
        let fd = unsafe { libc::dup(dir.as_raw_fd()) };
        if fd < 0 {
            return Err(error("Cannot enumerate site"));
        }
        let stream = unsafe { libc::fdopendir(fd) };
        if stream.is_null() {
            unsafe { libc::close(fd) };
            return Err(error("Cannot enumerate site"));
        }
        let result = (|| {
            let mut entries = Vec::new();
            loop {
                // errno must be reset to distinguish EOF from a failed readdir.
                #[cfg(any(target_os = "linux", target_os = "android"))]
                unsafe {
                    *libc::__errno_location() = 0;
                }
                #[cfg(any(target_os = "macos", target_os = "ios", target_os = "freebsd"))]
                unsafe {
                    *libc::__error() = 0;
                }
                let entry = unsafe { libc::readdir(stream) };
                if entry.is_null() {
                    let e = std::io::Error::last_os_error();
                    if e.raw_os_error().unwrap_or(0) != 0 {
                        return Err(format!("Cannot enumerate site: {e}"));
                    }
                    break;
                }
                let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) }
                    .to_str()
                    .map_err(|_| "Non-UTF-8 site name")?;
                if name == "." || name == ".." {
                    continue;
                }
                entries.push(name.to_owned());
                // Bound enumeration as well as output, including empty directories.
                if entries.len() > MAX_FILES {
                    return Err("Too many site entries".into());
                }
            }
            entries.sort();
            Ok(entries)
        })();
        unsafe { libc::closedir(stream) };
        result
    }
    // A guard against common accidental disclosures. The owner still reviews
    // the manifest and content, including assets the page never links to.
    fn looks_private(data: &[u8]) -> bool {
        static PATTERN: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
        PATTERN.get_or_init(|| regex::bytes::Regex::new(
            r#"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----|(?:gh[pousr]_|github_pat_|sk-(?:proj-)?)[a-zA-Z0-9_-]{20,}|AKIA[A-Z0-9]{16}|(?i:bearer [a-z0-9._-]{24,}|"(?:api_key|access_token|private_key|client_secret|password)"[ ]*:[ ]*"[^"]{8,})"#
        ).expect("valid Sites credential pattern")).is_match(data)
    }

    fn bytes(mut file: File) -> Result<Vec<u8>, String> {
        let before = file.metadata().map_err(|e| e.to_string())?;
        if before.nlink() != 1 {
            return Err("Linked files cannot be published".into());
        }
        if !before.is_file() || before.len() > MAX_FILE {
            return Err("Site entry is not a regular file or is too large".into());
        }
        let mut data = Vec::new();
        (&mut file)
            .take(MAX_FILE + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
        let after = file.metadata().map_err(|e| e.to_string())?;
        if data.len() as u64 > MAX_FILE
            || before.len() != data.len() as u64
            || before.len() != after.len()
            || before.dev() != after.dev()
            || before.ino() != after.ino()
            || before.mtime() != after.mtime()
            || before.mtime_nsec() != after.mtime_nsec()
            || before.ctime() != after.ctime()
            || before.ctime_nsec() != after.ctime_nsec()
        {
            return Err("Site file changed while being copied".into());
        }
        Ok(data)
    }
    fn write_at(root: &File, path: &str, data: &[u8]) -> Result<(), String> {
        let parts = components(path)?;
        let mut dir = root.try_clone().map_err(|e| e.to_string())?;
        for part in &parts[..parts.len() - 1] {
            let n = c(part)?;
            let rc = unsafe { libc::mkdirat(dir.as_raw_fd(), n.as_ptr(), 0o700) };
            if rc < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::AlreadyExists
            {
                return Err(error("Cannot create snapshot directory"));
            }
            dir = open_at(dir.as_raw_fd(), part, true)?;
        }
        let name = c(parts[parts.len() - 1])?;
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC,
                0o600,
            )
        };
        if fd < 0 {
            return Err(error("Cannot create snapshot file"));
        }
        let mut file = unsafe { File::from_raw_fd(fd) };
        file.write_all(data)
            .map_err(|e| format!("Cannot write snapshot: {e}"))
    }
    struct Collector {
        dest: File,
        files: Vec<super::super::SiteFile>,
        names: HashSet<String>,
        entry_names: HashSet<String>,
        total: u64,
        entries: usize,
    }
    impl Collector {
        fn add(&mut self, path: &str, data: Vec<u8>) -> Result<(), String> {
            components(path)?;
            if data.len() as u64 > MAX_FILE
                || self.files.len() >= MAX_FILES
                || self.total + data.len() as u64 > MAX_TOTAL
            {
                return Err("Site exceeds snapshot limits".into());
            }
            if !self.names.insert(path.to_ascii_lowercase()) {
                return Err("Ambiguous site names".into());
            }
            if mime(path) == "application/octet-stream" {
                return Err(format!("Unsupported site file type: {path}"));
            }
            if looks_private(&data) {
                return Err(format!(
                    "Possible credential in {path}. Remove it before staging."
                ));
            }
            write_at(&self.dest, path, &data)?;
            self.total += data.len() as u64;
            self.files.push(super::super::SiteFile {
                path: path.into(),
                bytes: data.len() as u64,
                mime: mime(path).into(),
                sha256: format!("{:x}", Sha256::digest(&data)),
            });
            Ok(())
        }
        fn walk(&mut self, dir: &File, prefix: &str, depth: usize) -> Result<(), String> {
            if depth > 32 {
                return Err("Site nesting is too deep".into());
            }
            for name in names(dir)? {
                if sensitive(&name) {
                    continue;
                }
                if !valid_component(&name) {
                    return Err(format!("Ambiguous or unsupported site name: {name}"));
                }
                self.entries += 1;
                if self.entries > MAX_FILES {
                    return Err("Too many site entries".into());
                }
                let path = if prefix.is_empty() {
                    name.clone()
                } else {
                    format!("{prefix}/{name}")
                };
                components(&path)?;
                if !self.entry_names.insert(path.to_ascii_lowercase()) {
                    return Err("Ambiguous site names".into());
                }
                let child = open_at(dir.as_raw_fd(), &name, false)?;
                let meta = child.metadata().map_err(|e| e.to_string())?;
                if meta.is_dir() {
                    self.walk(&child, &path, depth + 1)?;
                } else if meta.is_file() {
                    self.add(&path, bytes(child)?)?;
                } else {
                    return Err(format!("Unsupported site entry: {path}"));
                }
            }
            Ok(())
        }
    }
    pub(in super::super) fn stage(
        root: &Path,
        relative: &str,
        dest: &Path,
    ) -> Result<Vec<super::super::SiteFile>, String> {
        let parts = components(relative)?;
        let mut selected = open_root(root)?;
        for (i, part) in parts.iter().enumerate() {
            selected = open_at(selected.as_raw_fd(), part, i + 1 < parts.len())?;
        }
        let dest = open_root(dest)?;
        if !names(&dest)?.is_empty() {
            return Err("Snapshot destination is not empty".into());
        }
        let mut out = Collector {
            dest,
            files: Vec::new(),
            names: HashSet::new(),
            entry_names: HashSet::new(),
            total: 0,
            entries: 0,
        };
        let metadata = selected.metadata().map_err(|e| e.to_string())?;
        if metadata.is_dir() {
            out.walk(&selected, "", 0)?;
            if !out.files.iter().any(|f| f.path == "index.html") {
                return Err("Site directory must contain index.html".into());
            }
        } else if metadata.is_file() {
            let name = parts[parts.len() - 1];
            let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            let data = bytes(selected)?;
            if ext == "html" || ext == "htm" {
                out.add("index.html", data)?;
            } else if ext == "md" || ext == "markdown" {
                let text = std::str::from_utf8(&data).map_err(|_| "Markdown must be UTF-8")?;
                // A deliberately small Markdown subset: headings and paragraphs.
                // Raw HTML and links remain escaped text.
                let mut body = String::new();
                for line in text.lines() {
                    let hashes = line.bytes().take_while(|b| *b == b'#').count();
                    if (1..=6).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
                        body.push_str(&format!(
                            "<h{hashes}>{}</h{hashes}>",
                            escape(&line[hashes + 1..])
                        ));
                    } else if !line.is_empty() {
                        body.push_str(&format!("<p>{}</p>", escape(line)));
                    }
                }
                out.add("index.html", page(name, &body))?;
            } else {
                out.add(name, data)?;
                let escaped = escape(name);
                let body = if mime(name).starts_with("image/") {
                    format!("<img alt=\"{escaped}\" src=\"{escaped}\">")
                } else if ext == "pdf" {
                    format!("<a href=\"{escaped}\">Open {escaped}</a>")
                } else {
                    format!("<a href=\"{escaped}\">{escaped}</a>")
                };
                out.add("index.html", page(name, &body))?;
            }
        } else {
            return Err("Selected site is not a regular file or directory".into());
        }
        Ok(out.files)
    }
    pub(in super::super) fn read(
        dir: &Path,
        file: &super::super::SiteFile,
    ) -> Result<Vec<u8>, String> {
        let parts = components(&file.path)?;
        let mut current = open_root(dir)?;
        for (i, part) in parts.iter().enumerate() {
            current = open_at(current.as_raw_fd(), part, i + 1 < parts.len())?;
        }
        let data = bytes(current)?;
        if data.len() as u64 != file.bytes || format!("{:x}", Sha256::digest(&data)) != file.sha256
        {
            return Err("Snapshot file failed integrity check".into());
        }
        Ok(data)
    }
}

#[cfg(unix)]
pub(super) use unix::{read, stage};
#[cfg(not(unix))]
pub(super) fn stage(_: &Path, _: &str, _: &Path) -> Result<Vec<super::SiteFile>, String> {
    Err("Secure site snapshots are not supported on this platform".into())
}
#[cfg(not(unix))]
pub(super) fn read(_: &Path, _: &super::SiteFile) -> Result<Vec<u8>, String> {
    Err("Secure site snapshots are not supported on this platform".into())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink, path::PathBuf};

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("monitter-site-test-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn dir(&self, name: &str) -> PathBuf {
            let p = self.0.join(name);
            fs::create_dir(&p).unwrap();
            p
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn refuses_private_content_hardlinks_and_unsupported_files() {
        let t = Temp::new();
        let source = t.dir("source");
        let dest = t.dir("dest");
        for (name, value) in [
            ("report.html", "-----BEGIN OPENSSH PRIVATE KEY-----"),
            ("data.json", r#"{"client_secret": "fixture-value"}"#),
            (
                "demo.js",
                "const value = 'sk-proj-012345678901234567890123';",
            ),
            ("profile.sqlite", "data"),
            ("relay.json", "data"),
            ("main.js.map", "data"),
        ] {
            fs::write(source.join(name), value).unwrap();
            assert!(stage(&source, name, &dest).is_err(), "{name}");
        }
        fs::write(source.join("private"), "data").unwrap();
        fs::hard_link(source.join("private"), source.join("linked.html")).unwrap();
        assert!(stage(&source, "linked.html", &dest).is_err());
    }

    #[test]
    fn copies_nested_assets_and_verifies_bytes() {
        let t = Temp::new();
        let source = t.dir("source");
        let dest = t.dir("dest");
        fs::create_dir(source.join("site")).unwrap();
        fs::create_dir(source.join("site/assets")).unwrap();
        fs::write(source.join("site/index.html"), b"<link href=assets/a.css>").unwrap();
        fs::write(source.join("site/assets/a.css"), b"body{} ").unwrap();
        fs::write(source.join("site/.env"), b"secret").unwrap();
        let files = stage(&source, "site", &dest).unwrap();
        assert_eq!(files.len(), 2);
        let css = files.iter().find(|f| f.path == "assets/a.css").unwrap();
        assert_eq!(read(&dest, css).unwrap(), b"body{} ");
        fs::write(dest.join("assets/a.css"), b"modified").unwrap();
        assert!(read(&dest, css).is_err());
    }
    #[test]
    fn blocks_traversal_symlinks_and_ambiguous_names() {
        let t = Temp::new();
        let source = t.dir("source");
        let dest = t.dir("dest");
        fs::create_dir(source.join("site")).unwrap();
        fs::write(source.join("site/index.html"), b"ok").unwrap();
        assert!(stage(&source, "../site", &dest).is_err());
        symlink("index.html", source.join("site/link.html")).unwrap();
        assert!(stage(&source, "site", &dest).is_err());
        fs::remove_file(source.join("site/link.html")).unwrap();
        fs::write(source.join("site/INDEX.HTML"), b"ambiguous").unwrap();
        let dest2 = t.dir("dest2");
        assert!(stage(&source, "site", &dest2).is_err());
    }
    #[test]
    fn markdown_is_escaped_and_single_file_is_wrapped() {
        let t = Temp::new();
        let source = t.dir("source");
        let dest = t.dir("dest");
        fs::write(source.join("note.md"), "# Hello\n<script>alert(1)</script>").unwrap();
        let files = stage(&source, "note.md", &dest).unwrap();
        let html = String::from_utf8(read(&dest, &files[0]).unwrap()).unwrap();
        assert!(html.contains("<h1>Hello</h1>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>"));
    }
    #[test]
    fn rejects_large_files_and_nonempty_destination() {
        let t = Temp::new();
        let source = t.dir("source");
        let dest = t.dir("dest");
        let large = fs::File::create(source.join("large.html")).unwrap();
        large.set_len(MAX_FILE + 1).unwrap();
        assert!(stage(&source, "large.html", &dest).is_err());
        fs::write(source.join("small.html"), b"ok").unwrap();
        fs::write(dest.join(".hidden"), b"existing").unwrap();
        assert!(stage(&source, "small.html", &dest).is_err());
    }
}
