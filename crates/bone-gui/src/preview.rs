use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use base64::Engine;
use std::sync::Arc;

use bone_proto::methods::{AttachmentRead, AttachmentReadParams};

use crate::Gui;
use crate::backend::Picture;
use crate::node::ImageSource;

const MAX_SIDE: u32 = 2048;
const BUDGET: usize = 256 << 20;
const FAIL_RETRY: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct Previews {
    textures: RefCell<HashMap<String, Preview>>,
}

enum Preview {
    Loading,
    Ready {
        tex: Arc<Picture>,
        bytes: usize,
        last_used: Instant,
    },
    Failed {
        error: String,
        at: Instant,
    },
}

pub(crate) enum Pixels {
    Loading,
    Ready(Arc<Picture>),
    Failed(String),
}

impl Gui {
    pub fn image_shown(&self, id: &str) -> bool {
        matches!(
            self.previews.textures.borrow().get(id),
            Some(Preview::Ready { .. })
        )
    }

    pub(crate) fn pixels(&self, source: &ImageSource) -> Pixels {
        let key = source.key();
        let now = Instant::now();
        let known = {
            let mut map = self.previews.textures.borrow_mut();
            match map.get_mut(&key) {
                Some(Preview::Ready { tex, last_used, .. }) => {
                    *last_used = now;
                    Some(Pixels::Ready(tex.clone()))
                }
                Some(Preview::Failed { error, at }) if now.duration_since(*at) < FAIL_RETRY => {
                    Some(Pixels::Failed(error.clone()))
                }
                Some(Preview::Failed { .. }) => None,
                Some(Preview::Loading) => Some(Pixels::Loading),
                None => None,
            }
        };
        if let Some(known) = known {
            return known;
        }
        self.previews
            .textures
            .borrow_mut()
            .insert(key.clone(), Preview::Loading);
        self.load_pixels(key, source.clone());
        Pixels::Loading
    }

    pub(crate) fn sweep_previews(&self) {
        let mut map = self.previews.textures.borrow_mut();
        let mut total = 0usize;
        let mut ready = Vec::new();
        for (key, preview) in map.iter() {
            if let Preview::Ready {
                bytes, last_used, ..
            } = preview
            {
                total += bytes;
                ready.push((key.clone(), *last_used, *bytes));
            }
        }
        if total <= BUDGET {
            return;
        }
        ready.sort_by_key(|(_, at, _)| *at);
        for (key, _, bytes) in ready {
            if total <= BUDGET {
                break;
            }
            map.remove(&key);
            total = total.saturating_sub(bytes);
        }
    }

    fn load_pixels(&self, key: String, source: ImageSource) {
        let decode = move |png: Vec<u8>, _key: String| {
            let (w, h, pixels) = bone_media::to_rgba(&png, MAX_SIDE)?;
            Ok::<_, String>(Arc::new(Picture::new(w, h, pixels)))
        };
        let finish = |gui: &mut Gui, key: String, r: Result<Arc<Picture>, String>| {
            let preview = match r {
                Ok(tex) => {
                    let (w, h) = (tex.width as usize, tex.height as usize);
                    Preview::Ready {
                        bytes: w.saturating_mul(h).saturating_mul(4),
                        last_used: Instant::now(),
                        tex,
                    }
                }
                Err(e) => Preview::Failed {
                    error: format!("cannot show the image: {e}"),
                    at: Instant::now(),
                },
            };
            gui.previews.textures.borrow_mut().insert(key, preview);
        };
        match source {
            ImageSource::Attachment(id) => {
                let params = AttachmentReadParams { id };
                self.request::<AttachmentRead>(params, move |gui, r| {
                    let k = key.clone();
                    let work = move || {
                        let png = base64::engine::general_purpose::STANDARD
                            .decode(r?.data)
                            .map_err(|e| e.to_string())?;
                        decode(png, k)
                    };
                    let decoded = async move {
                        (tokio::task::spawn_blocking(work).await)
                            .unwrap_or_else(|e| Err(e.to_string()))
                    };
                    bone_ui::lua::Host::spawn(gui, decoded, move |gui, r| finish(gui, key, r));
                });
            }
            ImageSource::Path(path) => {
                let k = key.clone();
                let work = move || {
                    let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
                    let png = bone_media::normalize(&bytes)?;
                    decode(png.bytes, k)
                };
                let decoded = async move {
                    (tokio::task::spawn_blocking(work).await).unwrap_or_else(|e| Err(e.to_string()))
                };
                let (tx, repaint) = (self.tx.clone(), self.repaint.clone());
                self.rt.spawn(async move {
                    let r = decoded.await;
                    let _ = tx.send(crate::Msg::Apply(Box::new(move |gui| finish(gui, key, r))));
                    crate::wake(&repaint);
                });
            }
        }
    }
}
