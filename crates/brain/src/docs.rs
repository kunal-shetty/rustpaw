//! Text extraction for summarize_file: PDF (up to 20 pages), DOCX and plain text.

use std::io::Read;
use std::path::Path;

pub const MAX_PAGES: usize = 20;
pub const MAX_CHARS: usize = 14_000;

pub struct Extracted {
    pub text: String,
    pub pages: usize,
    pub truncated: bool,
}

pub fn extract(path: &Path) -> anyhow::Result<Extracted> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let (text, pages) = match ext.as_str() {
        "pdf" => pdf(path)?,
        "docx" => (docx(path)?, 1),
        "doc" | "pages" | "odt" => anyhow::bail!("I can read PDF, DOCX and text files, but not .{ext} yet"),
        _ => (plain(path)?, 1),
    };
    let text = squeeze(&text);
    let truncated = text.chars().count() > MAX_CHARS;
    let text: String = text.chars().take(MAX_CHARS).collect();
    if text.trim().is_empty() {
        anyhow::bail!("I couldn't find any text in that file (it may be scanned images)");
    }
    Ok(Extracted { text, pages, truncated })
}

fn pdf(path: &Path) -> anyhow::Result<(String, usize)> {
    let bytes = std::fs::read(path)?;
    let pages = pdf_extract::extract_text_from_mem_by_pages(&bytes).map_err(|e| anyhow::anyhow!("couldn't read the PDF: {e}"))?;
    let n = pages.len();
    let mut out = String::new();
    for (i, p) in pages.into_iter().take(MAX_PAGES).enumerate() {
        out.push_str(&format!("\n[page {}]\n", i + 1));
        out.push_str(&p);
        if out.len() > MAX_CHARS * 2 {
            break;
        }
    }
    Ok((out, n.min(MAX_PAGES)))
}

fn docx(path: &Path) -> anyhow::Result<String> {
    let f = std::fs::File::open(path)?;
    let mut z = zip::ZipArchive::new(f)?;
    let mut xml = String::new();
    z.by_name("word/document.xml")?.take(8 * 1024 * 1024).read_to_string(&mut xml)?;
    Ok(docx_xml_to_text(&xml))
}

/// Pull the text runs out of WordprocessingML, one paragraph per line.
pub fn docx_xml_to_text(xml: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    let b = xml.as_bytes();
    while i < b.len() {
        if b[i] == b'<' {
            let end = match xml[i..].find('>') {
                Some(e) => i + e,
                None => break,
            };
            let tag = &xml[i + 1..end];
            if tag.starts_with("w:t") && (tag.len() == 3 || tag.as_bytes()[3] == b' ') && !tag.ends_with('/') {
                let close = xml[end..].find("</w:t>").map(|c| end + c).unwrap_or(b.len());
                out.push_str(&unescape(&xml[end + 1..close]));
                i = close;
                continue;
            } else if tag == "/w:p" || tag.starts_with("w:br") {
                out.push('\n');
            } else if tag.starts_with("w:tab") {
                out.push('\t');
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    out
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn plain(path: &Path) -> anyhow::Result<String> {
    let f = std::fs::File::open(path)?;
    let mut buf = Vec::new();
    f.take((MAX_CHARS * 4) as u64).read_to_end(&mut buf)?;
    if buf.iter().take(4096).filter(|b| **b == 0).count() > 8 {
        anyhow::bail!("that looks like a binary file, not text");
    }
    Ok(String::from_utf8_lossy(&buf).to_string())
}

fn squeeze(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut blank = 0;
    for line in s.lines() {
        let l = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if l.is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        out.push_str(&l);
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn docx_text() {
        let xml = r#"<w:document><w:body><w:p><w:r><w:t>Hello</w:t></w:r><w:r><w:t xml:space="preserve"> world &amp; co</w:t></w:r></w:p><w:p><w:r><w:t>Line 2</w:t></w:r></w:p></w:body></w:document>"#;
        assert_eq!(docx_xml_to_text(xml), "Hello world & co\nLine 2\n");
    }

    #[test]
    fn plain_text_is_capped() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.txt");
        std::fs::write(&p, "word ".repeat(10_000)).unwrap();
        let e = extract(&p).unwrap();
        assert!(e.truncated);
        assert!(e.text.chars().count() <= MAX_CHARS);
    }
}
