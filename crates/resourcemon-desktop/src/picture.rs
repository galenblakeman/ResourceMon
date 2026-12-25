//! The picture behind the window.

use std::{
    fs,
    io::Cursor,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use crate::{lang::tr, tf};
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{
    DynamicImage, ImageDecoder, ImageReader, Limits, codecs::jpeg::JpegEncoder,
    imageops::FilterType,
};

/// WinMon keeps 2,560. This is sharp enough for something so faint and takes half the memory.
const LONGEST: u32 = 1_920;
const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// Stores a smaller copy beside the settings, so that the original can move. Returns the name of the copy.
pub fn import(original: &Path, folder: &Path) -> Result<String, String> {
    let picture =
        decode(original).map_err(|error| tf!("The picture could not be read: {error}.", error))?;
    let picture = if picture.width().max(picture.height()) > LONGEST {
        picture.resize(LONGEST, LONGEST, FilterType::Triangle)
    } else {
        picture
    };
    let mut bytes = Cursor::new(Vec::new());
    let encoder = JpegEncoder::new_with_quality(&mut bytes, 90);
    let written = DynamicImage::from(picture.to_rgb8()).write_with_encoder(encoder);
    written.map_err(|error| tf!("The picture could not be stored: {error}.", error))?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let name = format!(
        "background-{:032x}.jpg",
        now.map_or(0, |now| now.as_nanos())
    );
    let store = || {
        fs::create_dir_all(folder)?;
        fs::write(folder.join(&name), bytes.into_inner())
    };
    store().map_err(|error| tf!("The picture could not be stored: {error}.", error))?;
    Ok(name)
}

fn decode(path: &Path) -> Result<DynamicImage, Box<dyn std::error::Error>> {
    if fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(tr("it is too large").into());
    }
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    // Cameras store pictures lying on their side, with a note about it.
    let orientation = decoder.orientation()?;
    let mut picture = DynamicImage::from_decoder(decoder)?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

/// Whether [`import`] made this name. Settings edited by hand must not reach other files.
pub fn is_stored(name: &str) -> bool {
    let id = name.strip_prefix("background-");
    let id = id.and_then(|name| name.strip_suffix(".jpg"));
    id.is_some_and(|id| id.len() == 32 && id.bytes().all(|digit| digit.is_ascii_hexdigit()))
}

pub fn load(ctx: &Context, folder: &Path, name: &str) -> Option<TextureHandle> {
    if !is_stored(name) {
        return None;
    }
    let picture = match decode(&folder.join(name)) {
        Ok(picture) => picture.to_rgb8(),
        Err(error) => {
            tracing::warn!("background picture not shown: {error}");
            return None;
        }
    };
    let size = [picture.width() as usize, picture.height() as usize];
    let picture = ColorImage::from_rgb(size, &picture);
    Some(ctx.load_texture("background", picture, TextureOptions::LINEAR))
}

/// Removes a copy. If that fails, only an unused file is left.
pub fn delete(folder: &Path, name: &str) {
    if is_stored(name)
        && let Err(error) = fs::remove_file(folder.join(name))
    {
        tracing::warn!("unused background picture not deleted: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_copied_smaller_and_deleted_by_name_only() {
        let folder = tempfile::tempdir().unwrap();
        let original = folder.path().join("wide.png");
        DynamicImage::new_rgba8(4_000, 1_000)
            .save(&original)
            .unwrap();
        let store = folder.path().join("store");
        let name = import(&original, &store).unwrap();
        assert!(is_stored(&name), "{name}");
        let copy = load(&Context::default(), &store, &name).unwrap();
        assert_eq!(copy.resolution(), [1_920, 480]);

        delete(folder.path(), "wide.png");
        assert!(original.exists());
        delete(&store, &name);
        assert!(!store.join(&name).exists());
        assert!(load(&Context::default(), &store, &name).is_none());
    }

    #[test]
    fn other_files_and_names_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let text = folder.path().join("text.jpg");
        fs::write(&text, "not a picture").unwrap();
        assert!(import(&text, folder.path()).is_err());
        for name in [
            "",
            "../settings.toml",
            "background-.jpg",
            "background-xyz.jpg",
        ] {
            assert!(!is_stored(name));
        }
    }
}
