//! Frames of the chart engine as GTK textures: [`dmabuf`] shares GPU memory with GTK, and
//! [`memory`] copies the pixels where that does not work. [`ChartHost`] picks one.

mod dmabuf;
mod fallback;
mod memory;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, ensure};
use candela_chart::Chart;
use gtk::{gdk, gsk, prelude::*};

use dmabuf::DmabufHost;
use fallback::Fallback;
pub use fallback::Frame;
use memory::MemoryHost;

/// Renders the chart offscreen and hands each frame to GTK as a texture.
trait TextureHost {
    /// Draws `chart` at `width` x `height` physical pixels.
    fn render(&mut self, chart: &mut Chart, width: u32, height: u32)
    -> Result<Frame<gdk::Texture>>;

    /// What it runs on, for logs.
    fn describe(&self) -> String;
}

/// Draws a chart for GTK: with shared GPU memory, or by copying frames from the moment that
/// fails, whether at the start or in the middle of the work.
pub struct ChartHost(Fallback<Box<dyn TextureHost>>);

impl ChartHost {
    /// Sets up for a widget on `display`. `renderer` is the one of the widget's window: a test
    /// frame goes through it, because GTK does not report a dmabuf it cannot read.
    ///
    /// `CANDELA_CHART_HOST=memory` copies from the start, for a driver that gets it wrong.
    pub fn new(display: &gdk::Display, renderer: Option<&gsk::Renderer>) -> Result<Self> {
        let memory = || MemoryHost::new().map(|h| Box::new(h) as Box<dyn TextureHost>);
        let shared = || {
            let copy = std::env::var("CANDELA_CHART_HOST").is_ok_and(|v| v == "memory");
            ensure!(!copy, "CANDELA_CHART_HOST=memory");
            let mut host = DmabufHost::new(display)?;
            if let Some(renderer) = renderer {
                host.check(renderer)?;
            }
            Ok(Box::new(host) as Box<dyn TextureHost>)
        };
        Ok(Self(Fallback::new(shared, memory)?))
    }

    /// Draws a frame of `width` x `height` physical pixels.
    pub fn render(
        &mut self,
        chart: &mut Chart,
        width: u32,
        height: u32,
    ) -> Result<Frame<gdk::Texture>> {
        self.0.render(|host| host.render(chart, width, height))
    }

    /// What it runs on, for logs.
    pub fn describe(&self) -> String {
        self.0.host().describe()
    }
}

/// Notices a GPU device that stopped working. wgpu reports that beside the calls, not from
/// them, and its default for errors is to end the app.
struct Health(Arc<AtomicBool>);

impl Health {
    fn watch(device: &wgpu::Device) -> Self {
        let failed = Arc::new(AtomicBool::new(false));
        let flag = failed.clone();
        device.on_uncaptured_error(Arc::new(move |e| {
            eprintln!("chart: {e}");
            flag.store(true, Ordering::Relaxed);
        }));
        let flag = failed.clone();
        device.set_device_lost_callback(move |reason, message| {
            // Dropping the device on purpose is reported as well.
            if reason != wgpu::DeviceLostReason::Destroyed {
                eprintln!("chart: lost the GPU: {message}");
            }
            flag.store(true, Ordering::Relaxed);
        });
        Self(failed)
    }

    fn check(&self) -> Result<()> {
        ensure!(!self.0.load(Ordering::Relaxed), "the GPU device failed");
        Ok(())
    }
}

/// The device limits the engine asks for on every platform.
fn limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits())
}

fn describe(info: &wgpu::AdapterInfo) -> String {
    format!("{:?} on {}", info.backend, info.name)
}

/// The pixels of `texture` after GTK's `renderer` drew it, as tightly packed BGRA.
fn seen_by_gtk(renderer: &gsk::Renderer, texture: &gdk::Texture) -> Vec<u8> {
    let (w, h) = (texture.width(), texture.height());
    let area = gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32);
    let node = gsk::TextureNode::new(texture, &area);
    let drawn = renderer.render_texture(&node, Some(&area));
    let mut download = gdk::TextureDownloader::new(&drawn);
    download.set_format(gdk::MemoryFormat::B8g8r8a8);
    let (bytes, stride) = download.download_bytes();
    bytes
        .chunks(stride)
        .take(h as usize)
        .flat_map(|row| row.iter().take(w as usize * 4).copied())
        .collect()
}
