use crate::core::image as raster;
use crate::core::{Rectangle, Size};
use crate::graphics;

use rustc_hash::{FxHashMap, FxHashSet};
use std::cell::RefCell;
use std::collections::hash_map;

#[derive(Debug)]
pub struct Pipeline {
    cache: RefCell<Cache>,
}

impl Pipeline {
    pub fn new() -> Self {
        Self {
            cache: RefCell::new(Cache::default()),
        }
    }

    pub fn load(
        &self,
        handle: &raster::Handle,
    ) -> Result<raster::Allocation, raster::Error> {
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle)?;

        #[allow(unsafe_code)]
        Ok(unsafe {
            raster::allocate(handle, Size::new(image.width(), image.height()))
        })
    }

    pub fn dimensions(&self, handle: &raster::Handle) -> Option<Size<u32>> {
        let mut cache = self.cache.borrow_mut();
        let image = cache.allocate(handle).ok()?;

        Some(Size::new(image.width(), image.height()))
    }

    pub fn draw(
        &mut self,
        handle: &raster::Handle,
        filter_method: raster::FilterMethod,
        bounds: Rectangle,
        opacity: f32,
        pixels: &mut tiny_skia::PixmapMut<'_>,
        transform: tiny_skia::Transform,
        clip_mask: Option<&tiny_skia::Mask>,
    ) {
        let mut cache = self.cache.borrow_mut();

        if cache.allocate(handle).is_err() {
            return;
        }
        let is_opaque = cache.is_opaque(handle);
        let Ok(image) = cache.allocate(handle) else {
            return;
        };

        let width_scale = bounds.width / image.width() as f32;
        let height_scale = bounds.height / image.height() as f32;

        let transform = transform.pre_scale(width_scale, height_scale);

        if opacity >= 1.0
            && clip_mask.is_none()
            && is_opaque
            && copy_unscaled(image, pixels, transform, bounds, width_scale, height_scale)
        {
            return;
        }

        let quality = match filter_method {
            raster::FilterMethod::Linear => tiny_skia::FilterQuality::Bilinear,
            raster::FilterMethod::Nearest => tiny_skia::FilterQuality::Nearest,
        };

        pixels.draw_pixmap(
            (bounds.x / width_scale) as i32,
            (bounds.y / height_scale) as i32,
            image,
            &tiny_skia::PixmapPaint {
                quality,
                opacity,
                ..Default::default()
            },
            transform,
            clip_mask,
        );
    }

    pub fn trim_cache(&mut self) {
        self.cache.borrow_mut().trim();
    }
}

/// Copies an opaque `image` row by row when it lands 1:1 on whole pixels.
///
/// Returns `false`, having drawn nothing, when it would need resampling.
fn copy_unscaled(
    image: tiny_skia::PixmapRef<'_>,
    pixels: &mut tiny_skia::PixmapMut<'_>,
    transform: tiny_skia::Transform,
    bounds: Rectangle,
    width_scale: f32,
    height_scale: f32,
) -> bool {
    const TOLERANCE: f32 = 1e-3;
    // Less than half a pixel of drift across the whole image.
    let is_unit = |scale: f32, length: u32| {
        (scale - 1.0).abs() * length as f32 <= 0.5
    };

    let left = bounds.x / width_scale * transform.sx + transform.tx;
    let top = bounds.y / height_scale * transform.sy + transform.ty;

    if transform.kx != 0.0
        || transform.ky != 0.0
        || !is_unit(transform.sx, image.width())
        || !is_unit(transform.sy, image.height())
        || (left - left.round()).abs() > TOLERANCE
        || (top - top.round()).abs() > TOLERANCE
    {
        return false;
    }

    let (left, top) = (left.round() as i64, top.round() as i64);
    let x0 = left.max(0);
    let y0 = top.max(0);
    let x1 = (left + i64::from(image.width())).min(i64::from(pixels.width()));
    let y1 = (top + i64::from(image.height())).min(i64::from(pixels.height()));

    if x0 < x1 && y0 < y1 {
        let row = (x1 - x0) as usize * 4;
        let from_stride = image.width() as usize * 4;
        let to_stride = pixels.width() as usize * 4;
        let to_data = pixels.data_mut();

        for y in y0..y1 {
            let from =
                (y - top) as usize * from_stride + (x0 - left) as usize * 4;
            let to = y as usize * to_stride + x0 as usize * 4;

            to_data[to..to + row]
                .copy_from_slice(&image.data()[from..from + row]);
        }
    }

    true
}

#[derive(Debug, Default)]
struct Cache {
    entries: FxHashMap<raster::Id, Option<Entry>>,
    hits: FxHashSet<raster::Id>,
}

impl Cache {
    pub fn allocate(
        &mut self,
        handle: &raster::Handle,
    ) -> Result<tiny_skia::PixmapRef<'_>, raster::Error> {
        let id = handle.id();

        if let hash_map::Entry::Vacant(entry) = self.entries.entry(id) {
            let image = match graphics::image::load(handle) {
                Ok(image) => image,
                Err(error) => {
                    let _ = entry.insert(None);

                    return Err(error);
                }
            };

            if image.width() == 0 || image.height() == 0 {
                return Err(raster::Error::Empty);
            }

            let mut buffer =
                vec![0u32; image.width() as usize * image.height() as usize];

            for (i, pixel) in image.pixels().enumerate() {
                let [r, g, b, a] = pixel.0;

                buffer[i] = bytemuck::cast(
                    tiny_skia::ColorU8::from_rgba(b, g, r, a).premultiply(),
                );
            }

            let opaque = image.pixels().all(|pixel| pixel.0[3] == 255);

            let _ = entry.insert(Some(Entry {
                opaque,
                width: image.width(),
                height: image.height(),
                pixels: buffer,
            }));
        }

        let _ = self.hits.insert(id);

        Ok(self
            .entries
            .get(&id)
            .unwrap()
            .as_ref()
            .map(|entry| {
                tiny_skia::PixmapRef::from_bytes(
                    bytemuck::cast_slice(&entry.pixels),
                    entry.width,
                    entry.height,
                )
                .expect("Build pixmap from image bytes")
            })
            .expect("Image should be allocated"))
    }

    fn is_opaque(&self, handle: &raster::Handle) -> bool {
        matches!(self.entries.get(&handle.id()), Some(Some(entry)) if entry.opaque)
    }

    fn trim(&mut self) {
        self.entries.retain(|key, _| self.hits.contains(key));
        self.hits.clear();
    }
}

#[derive(Debug)]
struct Entry {
    opaque: bool,
    width: u32,
    height: u32,
    pixels: Vec<u32>,
}
