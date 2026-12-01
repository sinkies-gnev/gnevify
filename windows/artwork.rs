//! Public catalog artwork. Fetch/decode off the UI thread; keep a bounded texture cache.
use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::time::Duration;

const MAX_BYTES: u64 = 3 * 1024 * 1024;
const MAX_ENTRIES: usize = 96;

pub fn public_url(value: &str) -> Option<String> {
    let url = reqwest::Url::parse(value).ok()?;
    let host = url.host_str()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(
            host,
            "i1.sndcdn.com"
                | "i2.sndcdn.com"
                | "i3.sndcdn.com"
                | "i4.sndcdn.com"
                | "images.sndcdn.com"
        )
        || url.path() == "/"
        || url.path().ends_with("/default_avatar_large.png")
    {
        return None;
    }
    // The provider offers size variants. Keep adequate resolution for the playlist hero.
    let value = url.as_str().replace("-large.", "-t300x300.");
    Some(value)
}

pub fn playlist_cover(explicit: Option<&str>, tracks: &[crate::track::Track]) -> Option<String> {
    explicit.and_then(public_url).or_else(|| {
        tracks
            .iter()
            .find_map(|t| t.artwork.as_deref().and_then(public_url))
    })
}

fn download(client: &reqwest::blocking::Client, url: &str) -> Option<egui::ColorImage> {
    let response = client.get(url).send().ok()?.error_for_status().ok()?;
    if response.content_length().is_some_and(|n| n > MAX_BYTES) {
        return None;
    }
    let mut bytes = Vec::new();
    response.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1536);
    limits.max_image_height = Some(1536);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let rgba = decoded.thumbnail(320, 320).to_rgba8();
    Some(egui::ColorImage::from_rgba_unmultiplied(
        [rgba.width() as usize, rgba.height() as usize],
        &rgba,
    ))
}

type Load = (String, Option<egui::ColorImage>);

pub struct Covers {
    requests: SyncSender<String>,
    results: Receiver<Load>,
    entries: HashMap<String, (u64, Option<egui::TextureHandle>)>,
}

impl Covers {
    pub fn new() -> Self {
        let (requests, pending) = mpsc::sync_channel::<String>(16);
        let (ready, results) = mpsc::channel();
        std::thread::spawn(move || {
            let Ok(client) = reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(3))
                .build()
            else {
                return;
            };
            while let Ok(url) = pending.recv() {
                let image = download(&client, &url);
                if ready.send((url, image)).is_err() {
                    break;
                }
            }
        });
        Self {
            requests,
            results,
            entries: HashMap::new(),
        }
    }

    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((url, image)) = self.results.try_recv() {
            if let Some(entry) = self.entries.get_mut(&url) {
                entry.1 =
                    image.map(|image| ctx.load_texture(&url, image, egui::TextureOptions::LINEAR));
            }
        }
    }

    pub fn texture(&mut self, ctx: &egui::Context, url: Option<&str>) -> Option<egui::TextureId> {
        let url = public_url(url?)?;
        let frame = ctx.cumulative_pass_nr();
        if let Some(entry) = self.entries.get_mut(&url) {
            entry.0 = frame;
            return entry.1.as_ref().map(egui::TextureHandle::id);
        }
        match self.requests.try_send(url.clone()) {
            Ok(()) | Err(TrySendError::Disconnected(_)) => {
                if self.entries.len() >= MAX_ENTRIES
                    && let Some(old) = self
                        .entries
                        .iter()
                        .min_by_key(|(_, item)| item.0)
                        .map(|(key, _)| key.clone())
                {
                    self.entries.remove(&old);
                }
                self.entries.insert(url, (frame, None));
            }
            Err(TrySendError::Full(_)) => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn public_artwork_rejects_cross_host_and_signed_urls() {
        assert_eq!(
            public_url("https://i1.sndcdn.com/artworks-test-large.jpg").as_deref(),
            Some("https://i1.sndcdn.com/artworks-test-t300x300.jpg")
        );
        for url in [
            "https://i1.sndcdn.com.evil.example/art.jpg",
            "https://i1.sndcdn.com/art.jpg?key=secret",
            "http://i1.sndcdn.com/art.jpg",
        ] {
            assert!(public_url(url).is_none());
        }
    }
}
