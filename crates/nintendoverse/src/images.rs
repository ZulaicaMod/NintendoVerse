//! Carga de imágenes (logos y portadas) en segundo plano, con caché de texturas.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver, Sender},
    thread,
};

use eframe::egui;

enum Entry {
    Loading,
    Ready(egui::TextureHandle),
    Missing,
}

type Loaded = (PathBuf, Option<egui::ColorImage>);

pub struct ImageCache {
    map: HashMap<PathBuf, Entry>,
    tx: Sender<Loaded>,
    rx: Receiver<Loaded>,
    loading: usize,
}

impl ImageCache {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        Self { map: HashMap::new(), tx, rx, loading: 0 }
    }

    /// Convierte en texturas las imágenes que ya terminaron de cargarse.
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok((path, image)) = self.rx.try_recv() {
            self.loading = self.loading.saturating_sub(1);
            let entry = match image {
                Some(img) => {
                    let name = path.to_string_lossy().into_owned();
                    Entry::Ready(ctx.load_texture(name, img, egui::TextureOptions::LINEAR))
                }
                None => Entry::Missing,
            };
            self.map.insert(path, entry);
        }
    }

    /// Devuelve la textura si ya está lista; si no, empieza a cargarla (máx. 4 a la vez).
    pub fn get(&mut self, ctx: &egui::Context, path: &Path, max_px: u32) -> Option<&egui::TextureHandle> {
        if !self.map.contains_key(path) {
            if self.loading >= 4 {
                return None;
            }
            self.loading += 1;
            self.map.insert(path.to_path_buf(), Entry::Loading);
            let (tx, ctx2, p) = (self.tx.clone(), ctx.clone(), path.to_path_buf());
            thread::spawn(move || {
                let image = image::open(&p).ok().map(|img| {
                    let t = img.thumbnail(max_px, max_px).to_rgba8();
                    let (w, h) = t.dimensions();
                    egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], t.as_raw())
                });
                let _ = tx.send((p, image));
                ctx2.request_repaint();
            });
        }
        match self.map.get(path) {
            Some(Entry::Ready(t)) => Some(t),
            _ => None,
        }
    }
}
