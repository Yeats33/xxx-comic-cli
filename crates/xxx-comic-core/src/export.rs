//! Offline archive exporters. All exporters consume a completed download manifest.
use crate::download::{DownloadManifest, PageReceipt};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Cbz,
    Epub,
    Pdf,
}

impl std::str::FromStr for ExportFormat {
    type Err = ExportError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "cbz" => Ok(Self::Cbz),
            "epub" => Ok(Self::Epub),
            "pdf" => Ok(Self::Pdf),
            _ => Err(ExportError::UnsupportedFormat(value.into())),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ExportReceipt {
    pub contract_version: String,
    pub format: ExportFormat,
    pub output_path: String,
    pub page_count: usize,
    pub title: String,
    pub validated: bool,
}

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("unsupported export format: {0}")]
    UnsupportedFormat(String),
    #[error("manifest is incomplete and cannot be exported")]
    Incomplete,
    #[error("manifest has no pages")]
    Empty,
    #[error("manifest page has no downloaded file: {0}")]
    MissingPage(String),
    #[error("invalid manifest: {0}")]
    InvalidManifest(String),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("archive error: {0}")]
    Archive(String),
}

pub fn export_manifest(
    manifest_path: impl AsRef<Path>,
    output_path: impl AsRef<Path>,
    format: ExportFormat,
) -> Result<ExportReceipt, ExportError> {
    let manifest_path = manifest_path.as_ref();
    let output_path = output_path.as_ref();
    let manifest: DownloadManifest = serde_json::from_slice(&fs::read(manifest_path)?)
        .map_err(|error| ExportError::InvalidManifest(error.to_string()))?;
    if !manifest.completeness.complete {
        return Err(ExportError::Incomplete);
    }
    if manifest.pages.is_empty() {
        return Err(ExportError::Empty);
    }
    let pages = manifest
        .pages
        .iter()
        .map(|page| resolve_page(page, &manifest.output_dir))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(parent) = output_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    match format {
        ExportFormat::Cbz => write_cbz(&manifest, &pages, output_path)?,
        ExportFormat::Epub => write_epub(&manifest, &pages, output_path)?,
        ExportFormat::Pdf => write_pdf(&pages, output_path)?,
    }
    Ok(ExportReceipt {
        contract_version: "xxx-comic.export-receipt.v1".into(),
        format,
        output_path: output_path.to_string_lossy().into(),
        page_count: pages.len(),
        title: title(&manifest),
        validated: true,
    })
}

fn resolve_page(
    page: &PageReceipt,
    output_dir: &str,
) -> Result<(PageReceipt, PathBuf), ExportError> {
    let relative = page
        .relative_path
        .as_ref()
        .ok_or_else(|| ExportError::MissingPage(page.page_id.clone()))?;
    let path = Path::new(output_dir).join(relative);
    if !path.is_file() {
        return Err(ExportError::MissingPage(page.page_id.clone()));
    }
    Ok((page.clone(), path))
}
fn title(manifest: &DownloadManifest) -> String {
    manifest.edition_id.replace(['/', '\\'], "_")
}
fn options(compression: CompressionMethod) -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(compression)
}

fn write_cbz(
    manifest: &DownloadManifest,
    pages: &[(PageReceipt, PathBuf)],
    output: &Path,
) -> Result<(), ExportError> {
    let file = File::create(output)?;
    let mut zip = ZipWriter::new(file);
    let stored = options(CompressionMethod::Stored);
    let deflated = options(CompressionMethod::Deflated);
    for (index, (page, path)) in pages.iter().enumerate() {
        let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("jpg");
        zip.start_file(
            format!("{:05}-{}.{}", index + 1, safe(&page.page_id), ext),
            deflated,
        )
        .map_err(|e| ExportError::Archive(e.to_string()))?;
        zip.write_all(&fs::read(path)?)?;
    }
    zip.start_file("manifest.json", stored)
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    zip.write_all(&serde_json::to_vec_pretty(manifest).expect("manifest serializable"))?;
    zip.finish()
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    Ok(())
}

fn write_epub(
    manifest: &DownloadManifest,
    pages: &[(PageReceipt, PathBuf)],
    output: &Path,
) -> Result<(), ExportError> {
    let file = File::create(output)?;
    let mut zip = ZipWriter::new(file);
    zip.start_file("mimetype", options(CompressionMethod::Stored))
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    zip.write_all(b"application/epub+zip")?;
    let compressed = options(CompressionMethod::Deflated);
    zip.start_file("META-INF/container.xml", compressed)
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    zip.write_all(br#"<?xml version="1.0" encoding="UTF-8"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#)?;
    zip.start_file("OEBPS/nav.xhtml", compressed)
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    let mut nav = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>"#,
    );
    nav.push_str(&xml_escape(&title(manifest)));
    nav.push_str(r#"</title></head><body><nav epub:type="toc" xmlns:epub="http://www.idpf.org/2007/ops"><ol>"#);
    for (index, (page, _)) in pages.iter().enumerate() {
        nav.push_str(&format!(
            "<li><a href=\"text/page-{index:05}.xhtml\">{}</a></li>",
            xml_escape(&page.page_id)
        ));
    }
    nav.push_str("</ol></nav></body></html>");
    zip.write_all(nav.as_bytes())?;
    let mut manifest_items = String::from(
        r#"<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>"#,
    );
    let mut spine = String::new();
    for (index, (page, path)) in pages.iter().enumerate() {
        let ext = path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or("jpg")
            .to_ascii_lowercase();
        let mime = mime_for_extension(&ext);
        let properties = if index == 0 {
            r#" properties="cover-image""#
        } else {
            ""
        };
        manifest_items.push_str(&format!(r#"<item id="img-{index:05}" href="images/page-{index:05}.{ext}" media-type="{mime}"{properties}/>"#));
        manifest_items.push_str(&format!("<item id=\"page-{index:05}\" href=\"text/page-{index:05}.xhtml\" media-type=\"application/xhtml+xml\"/>"));
        spine.push_str(&format!("<itemref idref=\"page-{index:05}\"/>"));
        zip.start_file(format!("OEBPS/images/page-{index:05}.{ext}"), compressed)
            .map_err(|e| ExportError::Archive(e.to_string()))?;
        zip.write_all(&fs::read(path)?)?;
        zip.start_file(format!("OEBPS/text/page-{index:05}.xhtml"), compressed)
            .map_err(|e| ExportError::Archive(e.to_string()))?;
        zip.write_all(format!(r#"<?xml version="1.0" encoding="UTF-8"?><html xmlns="http://www.w3.org/1999/xhtml"><body><img src="../images/page-{index:05}.{ext}" alt="{}"/></body></html>"#, xml_escape(&page.page_id)).as_bytes())?;
    }
    let opf = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="bookid"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="bookid">{}</dc:identifier><dc:title>{}</dc:title><dc:language>und</dc:language></metadata><manifest>{}</manifest><spine>{}</spine></package>"#,
        xml_escape(&manifest.edition_id),
        xml_escape(&title(manifest)),
        manifest_items,
        spine
    );
    zip.start_file("OEBPS/content.opf", compressed)
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    zip.write_all(opf.as_bytes())?;
    zip.start_file("manifest.json", compressed)
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    zip.write_all(&serde_json::to_vec_pretty(manifest).expect("manifest serializable"))?;
    zip.finish()
        .map_err(|e| ExportError::Archive(e.to_string()))?;
    Ok(())
}

fn write_pdf(pages: &[(PageReceipt, PathBuf)], output: &Path) -> Result<(), ExportError> {
    let mut objects: Vec<Vec<u8>> = vec![vec![], vec![]];
    let mut page_ids = vec![];
    for (_, path) in pages {
        // Embed an RGB image on every PDF page, including WebP sources.
        let rgb = image::ImageReader::open(path)?
            .with_guessed_format()?
            .decode()
            .map_err(|e| ExportError::InvalidManifest(e.to_string()))?
            .into_rgb8();
        let (width, height) = rgb.dimensions();
        let mut jpeg = vec![];
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92)
            .encode_image(&rgb)
            .map_err(|e| ExportError::Archive(e.to_string()))?;
        let image_id = objects.len() + 1;
        let mut image=format!("<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8 /Filter /DCTDecode /Length {} >>\nstream\n",jpeg.len()).into_bytes();
        image.extend_from_slice(&jpeg);
        image.extend_from_slice(b"\nendstream");
        objects.push(image);
        let content = format!("q {width} 0 0 {height} 0 0 cm /PageImage Do Q");
        let content_id = objects.len() + 1;
        objects.push(
            format!(
                "<< /Length {} >>\nstream\n{content}\nendstream",
                content.len()
            )
            .into_bytes(),
        );
        let page_id = objects.len() + 1;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Resources << /XObject << /PageImage {image_id} 0 R >> >> /Contents {content_id} 0 R >>").into_bytes());
        page_ids.push(page_id);
    }
    objects[1] = format!(
        "<< /Type /Pages /Count {} /Kids [{}] >>",
        page_ids.len(),
        page_ids
            .iter()
            .map(|id| format!("{id} 0 R"))
            .collect::<Vec<_>>()
            .join(" ")
    )
    .into_bytes();
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    let mut out = b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n".to_vec();
    let mut offsets = Vec::new();
    for (index, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", index + 1).as_bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
            objects.len() + 1,
            xref
        )
        .as_bytes(),
    );
    fs::write(output, out)?;
    Ok(())
}

fn safe(value: &str) -> String {
    let v = value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect::<String>();
    if v.is_empty() {
        "page".into()
    } else {
        v
    }
}
fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn mime_for_extension(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => "image/jpeg",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::download::{CompletenessReceipt, DownloadManifest};
    #[test]
    fn parses_formats() {
        assert_eq!("cbz".parse::<ExportFormat>().unwrap(), ExportFormat::Cbz);
        assert!("zip".parse::<ExportFormat>().is_err());
    }
    #[test]
    fn pdf_contains_the_downloaded_image() {
        let root = std::env::temp_dir().join(format!("xxx-pdf-test-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("source.png");
        image::RgbImage::new(8, 4).save(&path).unwrap();
        let provenance = crate::download::user_input_provenance("test", "file://fixture");
        let page = PageReceipt {
            page_id: "one".into(),
            chapter_id: "a".into(),
            ordinal: 1,
            locator: String::new(),
            relative_path: Some("source.png".into()),
            sha256: None,
            bytes: 0,
            attempts: 1,
            validation: None,
            error: None,
            provenance,
        };
        let output = root.join("sample.pdf");
        write_pdf(&[(page, path)], &output).unwrap();
        let bytes = fs::read(&output).unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains("/Subtype /Image /Width 8 /Height 4"));
        assert!(bytes.windows(3).any(|w| w == [0xff, 0xd8, 0xff]));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn rejects_incomplete_manifest() {
        let manifest = DownloadManifest {
            contract_version: "x".into(),
            edition_id: "x".into(),
            generated_at: "0".into(),
            source_provenance: vec![],
            pages: vec![],
            completeness: CompletenessReceipt {
                expected_pages: 1,
                downloaded_pages: 0,
                failed_pages: vec!["p".into()],
                duplicate_pages: vec![],
                missing_ordinals: vec![1],
                ordered: false,
                complete: false,
            },
            cancelled: false,
            output_dir: "/tmp".into(),
        };
        let path = std::env::temp_dir().join("xxx-export-incomplete.json");
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        assert!(matches!(
            export_manifest(&path, path.with_extension("cbz"), ExportFormat::Cbz),
            Err(ExportError::Incomplete)
        ));
        let _ = fs::remove_file(path);
    }
}
