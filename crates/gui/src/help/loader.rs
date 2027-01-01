// Copyright Concurrent Technologies Corporation 2026
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

//! Read and decode the local guide on a worker. No GTK objects cross threads.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use gtk::gdk_pixbuf::Pixbuf;
use gtk::prelude::FileExt;
use gtk::{gio, glib};

use super::document::{parse, Document, Piece};
use super::{Source, UNAVAILABLE_HTML};

/// Where a link goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Target {
    Anchor(String),
    Document(PathBuf, Option<String>),
    External(String),
}

fn unescape(value: &str) -> Option<String> {
    let s = glib::Uri::unescape_bytes(value, None).ok()?;
    let decoded = std::str::from_utf8(&s).ok()?;
    (!decoded.contains('\0')).then(|| decoded.to_owned())
}

/// Split off query and fragment before decoding. An encoded '#' or '?' in
/// the path belongs to the filename. Network images must stay offline.
fn local_path(value: &str, base: Option<&Path>) -> Option<PathBuf> {
    let name = value.split(['?', '#']).next()?;
    if name.starts_with("file:") {
        return gio::File::for_uri(name).path();
    }
    if name.is_empty() || name.starts_with("//") || glib::uri_parse_scheme(name).is_some() {
        return None;
    }
    Some(base?.join(unescape(name)?))
}

pub(super) fn resolve_link(href: &str, base: Option<&Path>) -> Option<Target> {
    let href = href.trim();
    if href.is_empty() {
        return None;
    }
    if let Some(anchor) = href.strip_prefix('#') {
        return Some(Target::Anchor(unescape(anchor)?));
    }
    if glib::uri_parse_scheme(href).is_some_and(|scheme| !scheme.eq_ignore_ascii_case("file")) {
        return Some(Target::External(href.to_owned()));
    }
    let local = local_path(href, base)?;
    let is_html = local
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"));
    if is_html {
        let anchor = match href.split_once('#') {
            Some((_, anchor)) => Some(unescape(anchor)?),
            None => None,
        };
        Some(Target::Document(local, anchor))
    } else {
        Some(Target::External(
            gio::File::for_path(local).uri().to_string(),
        ))
    }
}

/// Pixbuf itself is thread-local. Share only the decoded immutable bytes.
pub(super) struct Image {
    bytes: glib::Bytes,
    width: i32,
    height: i32,
    alpha: bool,
    stride: i32,
}

impl Image {
    fn load(path: &Path) -> Option<Self> {
        if !path.is_file() {
            return None;
        }
        let (_, width, _) = Pixbuf::file_info(path)?;
        let pixels = Pixbuf::from_file_at_scale(path, width.min(1000), -1, true)
            .map_err(|e| log::debug!("help image {}: {e}", path.display()))
            .ok()?;
        Some(Self {
            bytes: pixels.read_pixel_bytes(),
            width: pixels.width(),
            height: pixels.height(),
            alpha: pixels.has_alpha(),
            stride: pixels.rowstride(),
        })
    }

    pub(super) fn pixels(&self) -> Pixbuf {
        Pixbuf::from_bytes(
            &self.bytes,
            gtk::gdk_pixbuf::Colorspace::Rgb,
            self.alpha,
            8,
            self.width,
            self.height,
            self.stride,
        )
    }
}

pub(super) struct Page {
    pub(super) document: Document,
    pub(super) base: Option<PathBuf>,
    pub(super) images: HashMap<String, Image>,
}

pub(super) fn load(source: Source) -> Page {
    let mut base = None;
    let mut html = None;
    if let Source::File(path) = source {
        match fs::read_to_string(&path) {
            Ok(text) => {
                base = path.parent().map(Path::to_path_buf);
                html = Some(text);
                log::debug!("Reading help from {}", path.display());
            }
            Err(e) => log::warn!("cannot load {}: {e}", path.display()),
        }
    }
    let document = parse(html.as_deref().unwrap_or(UNAVAILABLE_HTML));
    let mut images = HashMap::new();
    for piece in &document.pieces {
        if let Piece::Image { src, .. } = piece {
            if !images.contains_key(src) {
                if let Some(image) =
                    local_path(src, base.as_deref()).and_then(|path| Image::load(&path))
                {
                    images.insert(src.clone(), image);
                }
            }
        }
    }
    Page {
        document,
        base,
        images,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_media_and_fragments_use_decoded_names() {
        let base = Path::new("/guide");
        assert_eq!(
            resolve_link("#s%C3%A9ance", Some(base)),
            Some(Target::Anchor("séance".into()))
        );
        assert_eq!(
            resolve_link("The%20Guide%23a.HTML?v=2#section%20two", Some(base)),
            Some(Target::Document(
                base.join("The Guide#a.HTML"),
                Some("section two".into())
            ))
        );
        assert_eq!(
            resolve_link("file:///guide/A%20B.htm#two", None),
            Some(Target::Document(base.join("A B.htm"), Some("two".into())))
        );
        assert_eq!(
            local_path("media/a%20b.png?version=1", Some(base)),
            Some(base.join("media/a b.png"))
        );
        for invalid in [
            "https://example.test/x.png",
            "//example.test/x.png",
            "data:image/png;base64,AA",
            "x%00.png",
            "x%ff.png",
        ] {
            assert_eq!(local_path(invalid, Some(base)), None);
        }
    }

    #[test]
    fn unreadable_local_document_falls_back_without_stale_base() {
        let dir = tempfile::tempdir().expect("guide directory");
        let file = dir.path().join("Other.html");
        fs::write(&file, [0xff]).expect("invalid UTF-8");
        let page = load(Source::File(file));
        assert!(page.base.is_none());
        assert_eq!(page.document, parse(UNAVAILABLE_HTML));
        assert!(page.images.is_empty());
    }
}
