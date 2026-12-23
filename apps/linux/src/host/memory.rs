//! Fallback host: the frame is read back into memory and GTK uploads it again.

use anyhow::{Context, Result};
use candela_chart::{Chart, Renderer};
use gtk::{gdk, glib, prelude::*};

use super::{Frame, Health, TextureHost};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    width: u32,
    height: u32,
    stride: u32,
}

/// See the module documentation.
pub struct MemoryHost {
    renderer: Renderer,
    health: Health,
    info: wgpu::AdapterInfo,
    target: Option<Target>,
}

impl MemoryHost {
    /// Takes any adapter there is, a software one included.
    pub fn new() -> Result<Self> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            ..Default::default()
        };
        let adapter = pollster::block_on(instance.request_adapter(&options)).or_else(|_| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                force_fallback_adapter: true,
                ..options
            }))
        })?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("candela chart device"),
                required_limits: super::limits(&adapter),
                ..Default::default()
            }))?;
        Ok(Self {
            health: Health::watch(&device),
            renderer: Renderer::new(device, queue, FORMAT),
            info: adapter.get_info(),
            target: None,
        })
    }

    fn target(&mut self, width: u32, height: u32) -> &Target {
        let old = self
            .target
            .take()
            .filter(|t| (t.width, t.height) == (width, height));
        self.target.insert(old.unwrap_or_else(|| {
            let device = self.renderer.device();
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("candela frame"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
            Target {
                view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
                texture,
                readback: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("candela readback"),
                    size: u64::from(stride) * u64::from(height),
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
                width,
                height,
                stride,
            }
        }))
    }
}

impl TextureHost for MemoryHost {
    fn render(
        &mut self,
        chart: &mut Chart,
        width: u32,
        height: u32,
    ) -> Result<Frame<gdk::Texture>> {
        self.health.check()?;
        self.target(width, height);
        let target = self.target.as_ref().context("no render target")?;
        self.renderer
            .render_chart(&target.view, width, height, chart)?;
        let device = self.renderer.device();
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(target.stride),
                    rows_per_image: Some(height),
                },
            },
            target.texture.size(),
        );
        self.renderer.queue().submit([encoder.finish()]);
        let slice = target.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely())?;
        let bytes = glib::Bytes::from(&*slice.get_mapped_range()?);
        target.readback.unmap();
        let texture = gdk::MemoryTexture::new(
            i32::try_from(width)?,
            i32::try_from(height)?,
            gdk::MemoryFormat::B8g8r8x8,
            &bytes,
            target.stride as usize,
        );
        Ok(Frame::New(texture.upcast()))
    }

    fn describe(&self) -> String {
        format!("memory copy, {}", super::describe(&self.info))
    }
}
