//! Pasting into a Markdown file. Copied web or document text keeps its links and formatting
//! as Markdown; a screenshot or copied image is saved in an `assets` folder next to the file
//! and linked; files copied in Explorer or Finder become links.

use std::path::{Path, PathBuf};

pub enum Rich {
    /// Nothing better than the plain text: paste that.
    Plain,
    /// Markdown to insert as it is.
    Markdown(String),
    /// An image to save (slow for a big screenshot, so done off the UI thread).
    Image(ImageJob),
}

pub struct ImageJob {
    bytes: Vec<u8>,
    ext: &'static str,
    doc: Option<PathBuf>,
}

/// Decide what a paste into the Markdown file at `doc` should insert. With `formatted` false
/// (a plain untitled tab) copied text stays plain; only images and files are taken.
pub fn read(doc: Option<&Path>, formatted: bool) -> Rich {
    let clip = gpui::peekmd_clipboard::read();
    if let Some(html) = clip.html.as_ref().filter(|_| formatted) {
        let (frag, url) = crate::html_md::split_cf_html(html);
        let c = crate::html_md::convert(&frag, url.as_deref());
        // "Copy image" in a browser puts both an <img> and the picture: keep the picture
        if c.only_image.is_some() {
            if let Some((bytes, ext)) = clip.image {
                return Rich::Image(ImageJob { bytes, ext, doc: doc.map(Path::to_path_buf) });
            }
        }
        if c.formatted && !c.markdown.trim().is_empty() {
            return Rich::Markdown(c.markdown);
        }
    }
    if clip.has_text {
        return Rich::Plain;
    }
    if let Some((bytes, ext)) = clip.image {
        return Rich::Image(ImageJob { bytes, ext, doc: doc.map(Path::to_path_buf) });
    }
    if !clip.files.is_empty() {
        return match file_links(&clip.files, doc) {
            Ok(md) if !md.is_empty() => Rich::Markdown(md),
            _ => Rich::Plain,
        };
    }
    Rich::Plain
}

impl ImageJob {
    /// Write the image and return the Markdown that shows it.
    pub fn run(self) -> Result<String, String> {
        let (bytes, ext) = match self.ext {
            "png" | "jpg" | "gif" => (self.bytes, self.ext),
            "dib" => (to_png(&dib_to_bmp(&self.bytes).ok_or("The copied image is empty")?)?, "png"),
            _ => (to_png(&self.bytes)?, "png"),
        };
        let dir = assets_dir(self.doc.as_deref());
        let name = format!("image-{:08x}.{ext}", (fnv1a(&bytes) >> 32) as u32);
        let path = dir.join(&name);
        // the same picture pasted twice is one file
        if !path.exists() {
            std::fs::create_dir_all(&dir).map_err(|e| format!("Couldn't create {}: {e}", dir.display()))?;
            std::fs::write(&path, &bytes).map_err(|e| format!("Couldn't save the image: {e}"))?;
        }
        Ok(format!("![]({})", dest(&link_path(&path, self.doc.as_deref()))))
    }
}

/// A Windows clipboard bitmap (CF_DIB) with a BMP file header in front, so it decodes.
fn dib_to_bmp(dib: &[u8]) -> Option<Vec<u8>> {
    if dib.len() < 40 {
        return None;
    }
    let u32_at = |o: usize| u32::from_le_bytes(dib[o..o + 4].try_into().unwrap());
    let header = u32_at(0) as usize;
    let bits = u16::from_le_bytes([dib[14], dib[15]]) as u32;
    let compression = u32_at(16);
    let used = u32_at(32);
    let colors = if used > 0 { used as usize } else if bits <= 8 { 1usize << bits } else { 0 };
    // BI_BITFIELDS / BI_ALPHABITFIELDS masks follow a 40-byte header
    let masks = match (header, compression) {
        (40, 3) => 12,
        (40, 6) => 16,
        _ => 0,
    };
    let offset = 14 + header + masks + colors * 4;
    let size = 14 + dib.len();
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(offset as u32).to_le_bytes());
    out.extend_from_slice(dib);
    Some(out)
}

/// Clipboard bitmaps (BMP, TIFF) as PNG. Windows screenshots often carry an all-zero alpha
/// channel; that means opaque, not invisible.
fn to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let img = image::load_from_memory(bytes).map_err(|e| format!("Couldn't read the copied image: {e}"))?;
    let img = if img.color().has_alpha() {
        let mut rgba = img.to_rgba8();
        if rgba.pixels().all(|p| p[3] == 0) {
            rgba.pixels_mut().for_each(|p| p[3] = 255);
        }
        image::DynamicImage::ImageRgba8(rgba)
    } else {
        image::DynamicImage::ImageRgb8(img.to_rgb8())
    };
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| format!("Couldn't encode the image: {e}"))?;
    Ok(out.into_inner())
}

/// `assets` beside the document; for a file never saved, PeekMD's own folder.
fn assets_dir(doc: Option<&Path>) -> PathBuf {
    match doc.and_then(Path::parent) {
        Some(dir) => dir.join("assets"),
        None => crate::settings::state_dir().join("pasted"),
    }
}

const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "avif"];

fn file_links(files: &[PathBuf], doc: Option<&Path>) -> Result<String, String> {
    let doc_dir = doc.and_then(Path::parent);
    let mut lines = Vec::new();
    for f in files {
        let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = f.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let is_image = IMAGE_EXTS.contains(&ext.as_str());
        let inside = doc_dir.is_some_and(|d| f.starts_with(d));
        let target = if is_image && !inside && doc_dir.is_some() {
            // an image from elsewhere is copied in, so the document keeps working when moved
            let dir = assets_dir(doc);
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let mut to = dir.join(&name);
            let mut n = 2;
            while to.exists() && std::fs::metadata(&to).map(|m| m.len()).ok() != std::fs::metadata(f).map(|m| m.len()).ok() {
                let stem = f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                to = dir.join(format!("{stem}-{n}.{ext}"));
                n += 1;
            }
            if !to.exists() {
                std::fs::copy(f, &to).map_err(|e| e.to_string())?;
            }
            to
        } else {
            f.clone()
        };
        let link = dest(&link_path(&target, doc));
        if is_image {
            lines.push(format!("![]({link})"));
        } else {
            lines.push(format!("[{}]({link})", name.replace('[', "\\[").replace(']', "\\]")));
        }
    }
    Ok(lines.join("\n"))
}

/// The path as written in the document: relative to it when inside its folder.
fn link_path(target: &Path, doc: Option<&Path>) -> String {
    if let Some(dir) = doc.and_then(Path::parent) {
        if let Ok(rel) = target.strip_prefix(dir) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    target.to_string_lossy().replace('\\', "/")
}

/// A link destination; angle brackets when it has spaces or parentheses.
fn dest(p: &str) -> String {
    if p.contains([' ', '(', ')', '<', '>']) { format!("<{}>", p.replace('<', "%3C").replace('>', "%3E")) } else { p.to_string() }
}

fn fnv1a(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf29ce484222325u64, |h, &x| (h ^ x as u64).wrapping_mul(0x100000001b3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_relative_to_the_document() {
        let doc = Path::new("/notes/today.md");
        assert_eq!(link_path(Path::new("/notes/assets/image-1.png"), Some(doc)), "assets/image-1.png");
        assert_eq!(dest("My Pics/a (1).png"), "<My Pics/a (1).png>");
        assert_eq!(link_path(Path::new("/other/x.pdf"), None), "/other/x.pdf");
    }

    #[test]
    fn screenshot_bitmap_becomes_opaque_png() {
        // a 1x1 32-bit clipboard DIB whose alpha byte is 0, as Windows screenshots come
        let mut dib = Vec::new();
        dib.extend_from_slice(&40u32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1i32.to_le_bytes());
        dib.extend_from_slice(&1u16.to_le_bytes());
        dib.extend_from_slice(&32u16.to_le_bytes());
        dib.extend_from_slice(&[0; 24]);
        dib.extend_from_slice(&[0x30, 0x20, 0x10, 0x00]);
        let png = to_png(&dib_to_bmp(&dib).unwrap()).unwrap();
        let back = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(back.get_pixel(0, 0).0, [0x10, 0x20, 0x30, 255]);
    }

    #[test]
    fn image_job_saves_once_next_to_the_document() {
        let dir = std::env::temp_dir().join(format!("peekmd-paste-{}", std::process::id()));
        let doc = dir.join("note.md");
        let png = {
            let mut c = std::io::Cursor::new(Vec::new());
            image::DynamicImage::new_rgb8(2, 2).write_to(&mut c, image::ImageFormat::Png).unwrap();
            c.into_inner()
        };
        let a = ImageJob { bytes: png.clone(), ext: "png", doc: Some(doc.clone()) }.run().unwrap();
        let b = ImageJob { bytes: png, ext: "png", doc: Some(doc) }.run().unwrap();
        assert_eq!(a, b);
        assert!(a.starts_with("![](assets/image-") && a.ends_with(".png)"));
        assert_eq!(std::fs::read_dir(dir.join("assets")).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }
}
