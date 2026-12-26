//! Reading files the user chose, and saying plainly why one cannot be used.

use std::path::Path;

pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedFile {
    pub name: String,
    pub bytes: Vec<u8>,
}

pub fn read(path: &Path) -> Result<OpenedFile, String> {
    let name = path
        .file_name()
        .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned());
    let failed = |error: std::io::Error| format!("Could not read {name}: {error}");
    let info = std::fs::metadata(path).map_err(failed)?;
    if info.is_dir() {
        return Err(format!("{name} is a folder"));
    }
    if info.len() > MAX_FILE_BYTES {
        return Err(format!("{name} is over the {} MB limit", MAX_FILE_BYTES / (1024 * 1024)));
    }
    let bytes = std::fs::read(path).map_err(failed)?;
    Ok(OpenedFile { name, bytes })
}

/// A file as text, without its byte-order mark.
pub fn to_text(file: OpenedFile) -> Result<String, String> {
    let OpenedFile { name, bytes } = file;
    if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
        return Err(format!("{name} is UTF-16. Save it as UTF-8 and open it again."));
    }
    let mut text = String::from_utf8(bytes).map_err(|_| format!("{name} is not UTF-8 text"))?;
    if text.contains('\0') {
        return Err(format!("{name} is not plain text. It may be a binary file, or UTF-16."));
    }
    if text.starts_with('\u{feff}') {
        text.drain(..'\u{feff}'.len_utf8());
    }
    Ok(text)
}

pub fn size_label(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    match bytes {
        1 => "1 byte".into(),
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{:.1} KB", bytes as f64 / KB),
        _ => format!("{:.1} MB", bytes as f64 / (KB * KB)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(bytes: &[u8]) -> Result<String, String> {
        to_text(OpenedFile { name: "a.txt".into(), bytes: bytes.to_vec() })
    }

    #[test]
    fn reads_utf8_with_or_without_a_byte_order_mark() {
        assert_eq!(text("é\r\n".as_bytes()).unwrap(), "é\r\n");
        assert_eq!(text(b"\xef\xbb\xbf{}").unwrap(), "{}");
        assert_eq!(text(b"").unwrap(), "");
    }

    #[test]
    fn names_utf16_and_other_binary_files() {
        let utf16 = text(b"\xff\xfe{\0}\0").unwrap_err();
        assert!(utf16.contains("a.txt") && utf16.contains("UTF-16"), "{utf16}");
        let binary = text(b"\x89PNG\r\n\x1a\n").unwrap_err();
        assert!(binary.contains("a.txt") && binary.contains("not UTF-8 text"), "{binary}");
        // Valid UTF-8, but nobody's text: UTF-16 without its mark, or binary.
        let unmarked = text(b"{\0}\0").unwrap_err();
        assert!(unmarked.contains("a.txt") && unmarked.contains("UTF-16"), "{unmarked}");
    }

    #[test]
    fn refuses_a_huge_file_without_reading_it() {
        let path = std::env::temp_dir().join(format!("devtools-huge-{}", std::process::id()));
        // Sparse: it takes no space on disk.
        std::fs::File::create(&path).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
        let error = read(&path);
        std::fs::remove_file(&path).unwrap();
        assert!(error.unwrap_err().contains("100 MB"));
    }

    #[test]
    fn explains_folders_and_missing_files() {
        assert!(read(&std::env::temp_dir()).unwrap_err().contains("folder"));
        assert!(read(Path::new("/no/such/file.json")).unwrap_err().contains("file.json"));
    }

    #[test]
    fn labels_sizes() {
        assert_eq!(size_label(1), "1 byte");
        assert_eq!(size_label(999), "999 bytes");
        assert_eq!(size_label(2_048), "2.0 KB");
        assert_eq!(size_label(5 * 1024 * 1024), "5.0 MB");
    }
}
