/// What a file is, coarsely enough to be useful in a chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Photos,
    Videos,
    Audio,
    Documents,
    Archives,
    /// Disk images, installers and packages.
    Images,
    Other,
}

impl Category {
    pub const ALL: [Self; 7] = [
        Self::Photos,
        Self::Videos,
        Self::Audio,
        Self::Documents,
        Self::Archives,
        Self::Images,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Photos => "Photos",
            Self::Videos => "Videos",
            Self::Audio => "Audio",
            Self::Documents => "Documents",
            Self::Archives => "Archives",
            Self::Images => "Disk images and installers",
            Self::Other => "Other",
        }
    }

    /// The name decides first: many uploads carry a generic media type, and
    /// an installer is usually sent as a plain archive or binary.
    pub fn of(name: &str, media_type: &str) -> Self {
        let extension = name
            .rsplit_once('.')
            .filter(|(stem, _)| !stem.is_empty())
            .map(|(_, extension)| extension.to_ascii_lowercase());
        let by_name =
            match extension.as_deref().unwrap_or_default() {
                "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "heif" | "avif" | "bmp"
                | "tif" | "tiff" | "dng" | "cr2" | "cr3" | "nef" | "arw" | "raf" | "orf"
                | "rw2" | "svg" | "psd" => Some(Self::Photos),
                "mp4" | "mkv" | "mov" | "avi" | "webm" | "m4v" | "wmv" | "mpg" | "mpeg"
                | "m2ts" => Some(Self::Videos),
                "mp3" | "flac" | "wav" | "ogg" | "opus" | "m4a" | "aac" | "aiff" | "wma" => {
                    Some(Self::Audio)
                }
                "pdf" | "doc" | "docx" | "odt" | "rtf" | "txt" | "md" | "xls" | "xlsx" | "ods"
                | "csv" | "ppt" | "pptx" | "odp" | "epub" => Some(Self::Documents),
                "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "txz" | "zst"
                | "lz4" => Some(Self::Archives),
                "iso" | "img" | "dmg" | "vmdk" | "vdi" | "vhd" | "vhdx" | "qcow2" | "ova"
                | "exe" | "msi" | "pkg" | "deb" | "rpm" | "apk" | "ipa" | "appimage"
                | "flatpak" => Some(Self::Images),
                _ => None,
            };
        by_name.unwrap_or_else(|| match media_type.split('/').next().unwrap_or_default() {
            "image" => Self::Photos,
            "video" => Self::Videos,
            "audio" => Self::Audio,
            "text" => Self::Documents,
            _ if media_type.starts_with("application/vnd.proton.doc") => Self::Documents,
            _ if media_type == "application/pdf" => Self::Documents,
            _ => Self::Other,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Category;

    #[test]
    fn the_name_wins_over_a_generic_type_and_the_type_over_no_name() {
        for (name, media, expected) in [
            ("a.JPG", "application/octet-stream", Category::Photos),
            ("ubuntu.iso", "application/octet-stream", Category::Images),
            ("backup.tar.gz", "application/gzip", Category::Archives),
            ("clip", "video/mp4", Category::Videos),
            (".pdf", "", Category::Other),
            ("notes", "application/vnd.proton.doc", Category::Documents),
            ("data.bin", "application/octet-stream", Category::Other),
        ] {
            assert_eq!(Category::of(name, media), expected, "{name}");
        }
    }
}
