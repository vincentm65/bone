use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::{Engine, engine::general_purpose::STANDARD};
use bone_proto::types::{ChatMessage, ImageAttachment};

use crate::sha256;

const CACHE_BYTES: usize = 64 << 20;

pub(crate) struct AttachmentStore {
    dir: PathBuf,
    cache: Mutex<HashMap<String, Verified>>,
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

#[derive(Clone)]
struct Verified {
    width: u32,
    height: u32,
    bytes: u64,
    data: String,
}

impl AttachmentStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            dir: data_dir.join("attachments"),
            cache: Mutex::default(),
        }
    }

    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if id.len() != 64
            || !id
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err("invalid attachment id".into());
        }
        Ok(self.dir.join(format!("{id}.png")))
    }

    pub fn upload(&self, data: &str, name: &str) -> Result<ImageAttachment, String> {
        if data.len() > bone_media::MAX_IMAGE_BYTES.div_ceil(3) * 4 {
            return Err("image exceeds the 20 MiB limit".into());
        }
        let bytes = STANDARD
            .decode(data)
            .map_err(|_| "image data must be valid base64")?;
        self.upload_bytes(&bytes, name)
    }

    /// Uploads a local image file by path (absolute or `~/`).
    pub fn upload_file(&self, path: &str, name: &str) -> Result<ImageAttachment, String> {
        let file = match (path.strip_prefix("~/"), bone_lua::sys::home_dir()) {
            (Some(rest), Some(home)) => home.join(rest),
            _ => PathBuf::from(path),
        };
        if !file.is_absolute() {
            return Err(format!("image path must be absolute: {path}"));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&file)
            .and_then(|f| {
                f.take(bone_media::MAX_IMAGE_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)
            })
            .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        if bytes.len() > bone_media::MAX_IMAGE_BYTES {
            return Err("image exceeds the 20 MiB limit".into());
        }
        let name = if name.is_empty() {
            file.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            name.to_owned()
        };
        self.upload_bytes(&bytes, &name)
    }

    pub fn upload_bytes(&self, bytes: &[u8], name: &str) -> Result<ImageAttachment, String> {
        let png = bone_media::normalize(bytes)?;
        let id = sha256::hex(&sha256::digest(&png.bytes));
        std::fs::create_dir_all(&self.dir)
            .map_err(|e| format!("cannot create attachment storage: {e}"))?;
        let path = self.path(&id)?;
        if !path.exists() {
            let tmp = self
                .dir
                .join(format!(".{id}.{}.tmp", uuid::Uuid::now_v7().simple()));
            let saved = write_private(&tmp, &png.bytes).and_then(|()| std::fs::rename(&tmp, &path));
            if let Err(e) = saved {
                let _ = std::fs::remove_file(&tmp);
                if !path.exists() {
                    return Err(format!("cannot save attachment: {e}"));
                }
            }
        }
        let name: String = name.chars().filter(|c| !c.is_control()).take(120).collect();
        Ok(ImageAttachment {
            id,
            name: if name.trim().is_empty() {
                "Screenshot".into()
            } else {
                name
            },
            mime_type: "image/png".into(),
            width: png.width,
            height: png.height,
            bytes: png.bytes.len() as u64,
            data: None,
        })
    }

    fn verified(&self, id: &str) -> Result<Verified, String> {
        if let Some(v) = self.cache.lock().unwrap().get(id) {
            return Ok(v.clone());
        }
        let path = self.path(id)?;
        let file =
            std::fs::File::open(path).map_err(|e| format!("cannot read attachment {id}: {e}"))?;
        let mut bytes = Vec::new();
        file.take(bone_media::MAX_IMAGE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() > bone_media::MAX_IMAGE_BYTES {
            return Err("stored image exceeds the 20 MiB limit".into());
        }
        if sha256::hex(&sha256::digest(&bytes)) != id {
            return Err("stored image is corrupt".into());
        }
        let (width, height) = bone_media::png_dimensions(&bytes)?;
        let v = Verified {
            width,
            height,
            bytes: bytes.len() as u64,
            data: STANDARD.encode(bytes),
        };
        let mut cache = self.cache.lock().unwrap();
        if cache.values().map(|v| v.data.len()).sum::<usize>() > CACHE_BYTES {
            cache.clear();
        }
        cache.insert(id.to_owned(), v.clone());
        Ok(v)
    }

    pub fn read(&self, id: &str) -> Result<String, String> {
        Ok(self.verified(id)?.data)
    }

    pub fn validate(&self, images: &mut [ImageAttachment]) -> Result<(), String> {
        self.resolve(images, false)
    }

    fn resolve(&self, images: &mut [ImageAttachment], hydrate: bool) -> Result<(), String> {
        if images.len() > bone_media::MAX_IMAGES {
            return Err("a message can contain at most 8 images".into());
        }
        let mut total = 0;
        for img in images {
            if !hydrate && img.data.is_some() {
                return Err(
                    "upload image bytes with attachment/upload before referencing them".into(),
                );
            }
            let v = self.verified(&img.id)?;
            img.mime_type = "image/png".into();
            (img.width, img.height, img.bytes) = (v.width, v.height, v.bytes);
            img.name = img
                .name
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect();
            total += img.bytes;
            if hydrate {
                img.data = Some(v.data);
            }
        }
        if total > bone_media::MAX_MESSAGE_IMAGE_BYTES {
            return Err("message images exceed the 40 MiB limit".into());
        }
        Ok(())
    }

    pub fn hydrate(&self, mut messages: Vec<ChatMessage>) -> Result<Vec<ChatMessage>, String> {
        for msg in &mut messages {
            if let Some(images) = msg.images_mut() {
                self.resolve(images, true)?;
            }
        }
        Ok(messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (tempfile::TempDir, AttachmentStore, String) {
        let dir = tempfile::tempdir().unwrap();
        let store = AttachmentStore::new(dir.path());
        let png = bone_media::from_rgba(2, 1, &[255, 0, 0, 255, 0, 255, 0, 0]).unwrap();
        (dir, store, STANDARD.encode(png.bytes))
    }

    #[test]
    fn deduplicates_and_canonicalizes_untrusted_references() {
        let (_dir, store, data) = fixture();
        let mut image = store.upload(&data, "screen\n\u{1b}.png").unwrap();
        assert_eq!(image.name, "screen.png");
        assert_eq!(image.id, store.upload(&data, "again").unwrap().id);
        assert_eq!(std::fs::read_dir(&store.dir).unwrap().count(), 1);
        image.width = u32::MAX;
        image.height = 0;
        image.bytes = 0;
        image.mime_type = "text/plain".into();
        store.validate(std::slice::from_mut(&mut image)).unwrap();
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.mime_type, "image/png");
        assert!(image.bytes > 0);
        let hydrated = store
            .hydrate(vec![ChatMessage::User {
                content: String::new(),
                images: vec![image],
                source: None,
            }])
            .unwrap();
        let ChatMessage::User { images, .. } = &hydrated[0] else {
            panic!()
        };
        assert_eq!(images[0].data.as_deref(), Some(data.as_str()));
    }

    #[test]
    fn uploads_a_file_by_path() {
        let (dir, store, data) = fixture();
        let file = dir.path().join("chart.png");
        std::fs::write(&file, STANDARD.decode(&data).unwrap()).unwrap();
        let image = store.upload_file(file.to_str().unwrap(), "").unwrap();
        assert_eq!(image.name, "chart.png");
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.id, store.upload(&data, "x").unwrap().id);
        assert!(store.upload_file("chart.png", "").is_err());
        assert!(
            store
                .upload_file(dir.path().join("missing.png").to_str().unwrap(), "")
                .is_err()
        );
    }

    #[test]
    fn rejects_invalid_missing_corrupt_and_excessive_attachments() {
        let (_dir, store, data) = fixture();
        assert!(store.upload("not base64!", "screen").is_err());
        assert!(
            store
                .upload(&STANDARD.encode(b"not an image"), "screen")
                .is_err()
        );
        assert!(store.read("../core.lua").is_err());
        assert!(store.read(&"0".repeat(64)).is_err());
        let image = store.upload(&data, "screen").unwrap();
        assert!(
            store
                .validate(&mut vec![image.clone(); bone_media::MAX_IMAGES + 1])
                .is_err()
        );
        let mut inline = image.clone();
        inline.data = Some(data);
        assert!(store.validate(&mut [inline]).is_err());
        std::fs::write(store.path(&image.id).unwrap(), b"corrupt").unwrap();
        assert!(store.read(&image.id).unwrap_err().contains("corrupt"));
        assert!(
            store
                .validate(&mut [image])
                .unwrap_err()
                .contains("corrupt")
        );
    }
}
