use std::path::{Path, PathBuf};

use ignore::{WalkBuilder, overrides::OverrideBuilder};

use crate::model::DocFormat;

#[derive(Debug, Default, Clone)]
pub struct WalkOptions {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
}

pub fn detect_format(path: &Path, bytes: &[u8]) -> Option<DocFormat> {
    if bytes.starts_with(b"%PDF-") {
        return Some(DocFormat::Pdf);
    }
    if bytes.starts_with(b"PK\x03\x04")
        && let Ok(archive) = zip::ZipArchive::new(std::io::Cursor::new(bytes))
    {
        let has_part = |prefix: &[u8]| {
            archive
                .file_names_raw()
                .any(|name| name.starts_with(prefix))
        };
        if has_part(b"word/") {
            return Some(DocFormat::Docx);
        }
        if has_part(b"xl/") {
            return Some(DocFormat::Xlsx);
        }
        if has_part(b"ppt/") {
            return Some(DocFormat::Pptx);
        }
    }
    extension_format(path).or_else(|| text_like(bytes).then_some(DocFormat::Text))
}

pub fn extension_format(path: &Path) -> Option<DocFormat> {
    match path
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("md" | "markdown") => Some(DocFormat::Markdown),
        Some("htm" | "html") => Some(DocFormat::Html),
        Some("txt" | "text") => Some(DocFormat::Text),
        Some("pdf") => Some(DocFormat::Pdf),
        Some("docx") => Some(DocFormat::Docx),
        Some("xlsx") => Some(DocFormat::Xlsx),
        Some("pptx") => Some(DocFormat::Pptx),
        _ => None,
    }
}

// Unknown files are text only when all bytes are UTF-8 and the first 8 KiB is
// mostly printable. This admits extensionless prose without routing a binary
// with a text-like header into a later fatal text decode.
fn text_like(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8 * 1024)];
    std::str::from_utf8(bytes).is_ok()
        && sample
            .iter()
            .filter(|&&byte| byte == 0 || (byte < 0x20 && !matches!(byte, b'\n' | b'\r' | b'\t')))
            .count()
            * 100
            <= sample.len().max(1)
}

pub fn walk(paths: &[PathBuf], options: &WalkOptions) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for path in paths {
        if path.is_file() {
            files.push(path.clone());
            continue;
        }
        let mut overrides = OverrideBuilder::new(path);
        for glob in &options.include {
            overrides.add(glob).map_err(|e| e.to_string())?;
        }
        for glob in &options.exclude {
            overrides
                .add(&format!("!{glob}"))
                .map_err(|e| e.to_string())?;
        }
        let overrides = overrides.build().map_err(|e| e.to_string())?;
        let mut builder = WalkBuilder::new(path);
        // `hidden(false)` would otherwise descend into VCS metadata, whose config
        // and refs hold remote URLs that are not document links.
        builder
            .hidden(false)
            .overrides(overrides)
            .filter_entry(|entry| {
                entry.depth() == 0
                    || !matches!(
                        entry.file_name().to_str(),
                        Some(".git" | ".hg" | ".jj" | ".svn")
                    )
            });
        for entry in builder.build() {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_type().is_some_and(|kind| kind.is_file()) {
                files.push(entry.into_path());
            }
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_bytes_override_extensions_and_extensionless_files() {
        assert_eq!(
            detect_format(Path::new("wrong.txt"), b"%PDF-1.4"),
            Some(DocFormat::Pdf)
        );
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        zip.start_file(
            "word/document.xml",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        let bytes = zip.finish().unwrap().into_inner();
        assert_eq!(
            detect_format(Path::new("no-extension"), &bytes),
            Some(DocFormat::Docx)
        );
    }

    #[test]
    fn directory_walk_skips_vcs_metadata_but_not_other_hidden_files() {
        let root = tempfile::tempdir().unwrap();
        for dir in [".git", ".hg", ".jj", ".svn", "docs"] {
            std::fs::create_dir(root.path().join(dir)).unwrap();
            std::fs::write(
                root.path().join(dir).join("config"),
                "https://example.test/x",
            )
            .unwrap();
        }
        std::fs::write(root.path().join(".notes"), "https://example.test/y").unwrap();
        let files = walk(&[root.path().to_path_buf()], &WalkOptions::default()).unwrap();
        assert_eq!(
            files,
            [
                root.path().join(".notes"),
                root.path().join("docs").join("config")
            ]
        );
    }
}
