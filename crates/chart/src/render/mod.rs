//! wgpu renderer: draws a [`Scene`] into any texture view, and [`ChartSurface`] which owns a
//! window/canvas surface and renders a [`Chart`] on demand.
//!
//! - Rectangles (candles, wicks, volume, grid, crosshair, label backgrounds, histograms) are
//!   one instanced draw per layer with a single pipeline (`rect.wgsl`).
//! - Per layer the order is rects, then triangles, then text.
//! - Triangles (indicator lines, areas, fills, shapes) are one non-indexed draw per layer
//!   (`tri.wgsl`); lines arrive tessellated with per-vertex edge distances for anti-aliasing.
//! - Text goes through `glyphon` with the embedded Inter font (see `font.rs`), shaped with
//!   the OpenType `tnum` feature so digits have tabular widths; the web build does not
//!   depend on system fonts.
//! - Colours come from the scene (i.e. the theme); the shader has none.

use bytemuck::{Pod, Zeroable};
use glyphon::cosmic_text::{FeatureTag, FontFeatures};
use glyphon::{
    Attrs, Buffer, Cache, ColorMode, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, fontdb,
};
use wgpu::util::DeviceExt;

use crate::chart::Chart;
use crate::font::{FONT_DATA, FONT_FAMILY};
use crate::scene::{Scene, TextAlign, Vertex};
use crate::theme::Color;

/// Line height as a multiple of the font size.
const LINE_HEIGHT: f32 = 1.25;

/// Errors from GPU setup and rendering.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// No adapter compatible with the surface was found.
    #[error("no suitable GPU adapter: {0}")]
    Adapter(String),
    /// The device could not be created.
    #[error("could not create GPU device: {0}")]
    Device(String),
    /// The surface could not be created or has no usable format.
    #[error("could not create surface: {0}")]
    Surface(String),
    /// Text preparation or drawing failed.
    #[error("text rendering failed: {0}")]
    Text(String),
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct RectInstance {
    rect: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct TriVertex {
    pos: [f32; 2],
    color: [f32; 4],
    aa: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Globals {
    size: [f32; 2],
    _pad: [f32; 2],
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Draws scenes with a given device and target format.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    srgb_target: bool,
    pipeline: wgpu::RenderPipeline,
    tri_pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    instances: wgpu::Buffer,
    capacity: usize,
    vertices: wgpu::Buffer,
    vertex_capacity: usize,
    font_system: FontSystem,
    swash_cache: SwashCache,
    viewport: Viewport,
    atlas: TextAtlas,
    text_renderers: Vec<TextRenderer>,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("srgb_target", &self.srgb_target)
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

impl Renderer {
    /// Creates the pipelines for targets of `format`.
    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("candela rect shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("rect.wgsl").into()),
        });
        let globals = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("candela globals"),
            contents: bytemuck::bytes_of(&Globals {
                size: [1.0, 1.0],
                _pad: [0.0; 2],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("candela globals layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("candela globals"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("candela rect layout"),
            bind_group_layouts: &[Some(&layout)],
            ..Default::default()
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("candela rect pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<RectInstance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let tri_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("candela tri shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("tri.wgsl").into()),
        });
        let tri_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("candela tri pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &tri_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<TriVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![
                        0 => Float32x2, 1 => Float32x4, 2 => Float32x2
                    ],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &tri_shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let capacity = 4096;
        let instances = Self::instance_buffer(&device, capacity);
        let vertex_capacity = 16384;
        let vertices = Self::vertex_buffer(&device, vertex_capacity);

        let mut db = fontdb::Database::new();
        db.load_font_data(FONT_DATA.to_vec());
        db.set_sans_serif_family(FONT_FAMILY);
        let font_system = FontSystem::new_with_locale_and_db("en-US".to_string(), db);
        let cache = Cache::new(&device);
        let viewport = Viewport::new(&device, &cache);
        let srgb_target = format.is_srgb();
        let color_mode = if srgb_target {
            ColorMode::Accurate
        } else {
            ColorMode::Web
        };
        let atlas = TextAtlas::with_color_mode(&device, &queue, &cache, format, color_mode);

        Self {
            device,
            queue,
            srgb_target,
            pipeline,
            tri_pipeline,
            globals,
            bind_group,
            instances,
            capacity,
            vertices,
            vertex_capacity,
            font_system,
            swash_cache: SwashCache::new(),
            viewport,
            atlas,
            text_renderers: Vec::new(),
        }
    }

    fn instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("candela rect instances"),
            size: (capacity * std::mem::size_of::<RectInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn vertex_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("candela tri vertices"),
            size: (capacity * std::mem::size_of::<TriVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn tri_vertex(&self, v: &Vertex) -> TriVertex {
        TriVertex {
            pos: [v.x, v.y],
            color: self.gpu_color(v.color),
            aa: [v.dist, v.half_width],
        }
    }

    /// The device used by this renderer.
    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    /// The queue used by this renderer.
    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    fn gpu_color(&self, c: Color) -> [f32; 4] {
        if self.srgb_target {
            [
                srgb_to_linear(c.r),
                srgb_to_linear(c.g),
                srgb_to_linear(c.b),
                c.a,
            ]
        } else {
            [c.r, c.g, c.b, c.a]
        }
    }

    /// Draws `scene` into `view` (which must have the format given to [`Renderer::new`]).
    pub fn render(&mut self, view: &wgpu::TextureView, scene: &Scene) -> Result<(), RenderError> {
        let (w, h) = (scene.width.max(1), scene.height.max(1));
        self.queue.write_buffer(
            &self.globals,
            0,
            bytemuck::bytes_of(&Globals {
                size: [w as f32, h as f32],
                _pad: [0.0; 2],
            }),
        );

        // Rectangles of all layers in one buffer; remember each layer's range.
        let mut data: Vec<RectInstance> = Vec::new();
        let mut ranges = Vec::with_capacity(scene.layers.len());
        for layer in &scene.layers {
            let start = data.len() as u32;
            data.extend(layer.rects.iter().map(|r| RectInstance {
                rect: [r.x, r.y, r.w, r.h],
                color: self.gpu_color(r.color),
            }));
            ranges.push(start..data.len() as u32);
        }
        if data.len() > self.capacity {
            self.capacity = data.len().next_power_of_two();
            self.instances = Self::instance_buffer(&self.device, self.capacity);
        }
        if !data.is_empty() {
            self.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&data));
        }

        // Triangles of all layers in one vertex buffer, same scheme.
        let mut verts: Vec<TriVertex> = Vec::new();
        let mut tri_ranges = Vec::with_capacity(scene.layers.len());
        for layer in &scene.layers {
            let start = verts.len() as u32;
            let whole = layer.tris.len() - layer.tris.len() % 3;
            verts.extend(layer.tris[..whole].iter().map(|v| self.tri_vertex(v)));
            tri_ranges.push(start..verts.len() as u32);
        }
        if verts.len() > self.vertex_capacity {
            self.vertex_capacity = verts.len().next_power_of_two();
            self.vertices = Self::vertex_buffer(&self.device, self.vertex_capacity);
        }
        if !verts.is_empty() {
            self.queue
                .write_buffer(&self.vertices, 0, bytemuck::cast_slice(&verts));
        }

        // Text, one glyphon renderer per layer so layers stack correctly.
        self.viewport.update(
            &self.queue,
            Resolution {
                width: w,
                height: h,
            },
        );
        while self.text_renderers.len() < scene.layers.len() {
            self.text_renderers.push(TextRenderer::new(
                &mut self.atlas,
                &self.device,
                wgpu::MultisampleState::default(),
                None,
            ));
        }
        for (layer, renderer) in scene.layers.iter().zip(&mut self.text_renderers) {
            let buffers: Vec<(Buffer, f32, f32, glyphon::Color, TextBounds)> = layer
                .texts
                .iter()
                .map(|t| {
                    let mut buffer = Buffer::new(
                        &mut self.font_system,
                        Metrics::new(t.size, t.size * LINE_HEIGHT),
                    );
                    buffer.set_size(None, None);
                    buffer.set_text(&t.text, &text_attrs(), Shaping::Advanced, None);
                    buffer.shape_until_scroll(&mut self.font_system, false);
                    let width = buffer
                        .layout_runs()
                        .map(|run| run.line_w)
                        .fold(0.0f32, f32::max);
                    let left = match t.align {
                        TextAlign::Left => t.x,
                        TextAlign::Center => t.x - width / 2.0,
                        TextAlign::Right => t.x - width,
                    };
                    let top = t.y - t.size * LINE_HEIGHT / 2.0;
                    let [r, g, b, a] = t.color.to_rgba8();
                    let bounds = match t.clip {
                        Some([x0, y0, x1, y1]) => TextBounds {
                            left: x0.floor() as i32,
                            top: y0.floor() as i32,
                            right: x1.ceil() as i32,
                            bottom: y1.ceil() as i32,
                        },
                        None => TextBounds {
                            left: 0,
                            top: 0,
                            right: w as i32,
                            bottom: h as i32,
                        },
                    };
                    (
                        buffer,
                        left.round(),
                        top.round(),
                        glyphon::Color::rgba(r, g, b, a),
                        bounds,
                    )
                })
                .collect();
            let areas = buffers
                .iter()
                .map(|(buffer, left, top, color, bounds)| TextArea {
                    buffer,
                    left: *left,
                    top: *top,
                    scale: 1.0,
                    bounds: *bounds,
                    default_color: *color,
                    custom_glyphs: &[],
                });
            renderer
                .prepare(
                    &self.device,
                    &self.queue,
                    &mut self.font_system,
                    &mut self.atlas,
                    &self.viewport,
                    areas,
                    &mut self.swash_cache,
                )
                .map_err(|e| RenderError::Text(e.to_string()))?;
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("candela frame"),
            });
        {
            let bg = self.gpu_color(scene.background);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("candela chart pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(bg[0]),
                            g: f64::from(bg[1]),
                            b: f64::from(bg[2]),
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            for ((range, tris), text) in
                ranges.into_iter().zip(tri_ranges).zip(&self.text_renderers)
            {
                if !range.is_empty() {
                    pass.set_pipeline(&self.pipeline);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_vertex_buffer(0, self.instances.slice(..));
                    pass.draw(0..6, range);
                }
                if !tris.is_empty() {
                    pass.set_pipeline(&self.tri_pipeline);
                    pass.set_bind_group(0, &self.bind_group, &[]);
                    pass.set_vertex_buffer(0, self.vertices.slice(..));
                    pass.draw(tris, 0..1);
                }
                text.render(&self.atlas, &self.viewport, &mut pass)
                    .map_err(|e| RenderError::Text(e.to_string()))?;
            }
        }
        self.queue.submit([encoder.finish()]);
        self.atlas.trim();
        Ok(())
    }

    /// Draws `chart` into `view`, the whole of a texture of `width` x `height` physical
    /// pixels, and marks it clean. For hosts that own the texture themselves (a toolkit that
    /// takes textures instead of a window handle); it draws even when nothing changed.
    pub fn render_chart(
        &mut self,
        view: &wgpu::TextureView,
        width: u32,
        height: u32,
        chart: &mut Chart,
    ) -> Result<(), RenderError> {
        let mut scene = chart.scene();
        // The target's size is authoritative; the scene was built for the chart's size.
        scene.width = width;
        scene.height = height;
        self.render(view, &scene)?;
        chart.mark_clean();
        Ok(())
    }
}

/// A chart drawn into a window or canvas surface.
///
/// The host owns the native view and calls [`ChartSurface::resize`] when it changes size and
/// [`ChartSurface::render`] when the chart may need a redraw (e.g. after input or new data);
/// `render` only draws when the chart is dirty.
pub struct ChartSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    adapter_info: wgpu::AdapterInfo,
}

impl std::fmt::Debug for ChartSurface {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChartSurface")
            .field("format", &self.config.format)
            .field("size", &(self.config.width, self.config.height))
            .field("backend", &self.adapter_info.backend)
            .finish_non_exhaustive()
    }
}

impl ChartSurface {
    /// Creates a surface for `target` (a winit window, an `HtmlCanvasElement`, ...) of
    /// `width` x `height` physical pixels, picking the backend automatically. On the web this
    /// uses WebGPU when the browser supports it and WebGL2 otherwise.
    pub async fn new(
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let instance = wgpu::util::new_instance_with_webgpu_detection(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        )
        .await;
        Self::with_instance(&instance, target, width, height).await
    }

    /// Like [`ChartSurface::new`], with a caller-provided instance.
    pub async fn with_instance(
        instance: &wgpu::Instance,
        target: impl Into<wgpu::SurfaceTarget<'static>>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let surface = instance
            .create_surface(target)
            .map_err(|e| RenderError::Surface(e.to_string()))?;
        Self::from_surface(instance, surface, width, height).await
    }

    /// Like [`ChartSurface::with_instance`], for a surface the host made itself, e.g. from a
    /// `CAMetalLayer` with `Instance::create_surface_unsafe` (`candela-ffi` does that, so this
    /// crate stays free of `unsafe`).
    pub async fn from_surface(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderError> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| RenderError::Adapter(e.to_string()))?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("candela chart device"),
                required_limits: wgpu::Limits::downlevel_webgl2_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .map_err(|e| RenderError::Device(e.to_string()))?;
        let caps = surface.get_capabilities(&adapter);
        // Prefer a non-sRGB format: colours are blended like in browsers and other GUI
        // toolkits, which is what the design tokens assume.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| RenderError::Surface("no supported surface format".into()))?;
        let alpha_mode = caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: width.max(1),
            height: height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode,
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&device, &config);
        Ok(Self {
            surface,
            config,
            renderer: Renderer::new(device, queue, format),
            adapter_info: adapter.get_info(),
        })
    }

    /// Information about the GPU adapter (backend, name).
    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Resizes the surface (physical pixels).
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (width.max(1), height.max(1));
        if (width, height) != (self.config.width, self.config.height) {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(self.renderer.device(), &self.config);
        }
    }

    /// Draws the chart if it is dirty. Returns `true` if a frame was presented. When the
    /// surface is temporarily unavailable the chart stays dirty and `false` is returned.
    pub fn render(&mut self, chart: &mut Chart) -> Result<bool, RenderError> {
        if !chart.is_dirty() {
            return Ok(false);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                drop(frame);
                self.surface.configure(self.renderer.device(), &self.config);
                return Ok(false);
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(self.renderer.device(), &self.config);
                return Ok(false);
            }
            _ => return Ok(false),
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.renderer
            .render_chart(&view, self.config.width, self.config.height, chart)?;
        self.renderer.queue().present(frame);
        Ok(true)
    }
}

/// Text attributes for every run: the chart font with tabular figures, so prices keep
/// their width as they change (`font::text_width` measures the same way).
fn text_attrs() -> Attrs<'static> {
    let mut features = FontFeatures::new();
    features.enable(FeatureTag::new(b"tnum"));
    Attrs::new()
        .family(Family::Name(FONT_FAMILY))
        .font_features(features)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart::tests::chart;
    use crate::input::PointerEvent;

    /// Renders offscreen and checks a few pixels. Needs a GPU, so it is ignored by default
    /// (CI has none): `cargo test -p candela-chart -- --ignored`.
    #[test]
    #[ignore = "needs a GPU"]
    fn renders_offscreen() {
        pollster::block_on(async {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor::default())
                .await
                .unwrap();
            let format = wgpu::TextureFormat::Rgba8Unorm;
            let mut c = chart(300);
            for id in ["bb", "rsi", "macd"] {
                let src = candela_pine::builtin_script(id).unwrap().source;
                c.add_indicator(src, Default::default()).unwrap();
            }
            // A solid horizontal plot line through the middle of its own pane.
            c.add_indicator(
                "//@version=6\nindicator(\"Line\")\nplot(50, color = #FF0000, linewidth = 3)\nplot(0, color = na)\nplot(100, color = na)\n",
                Default::default(),
            )
            .unwrap();
            // Pine drawing objects: line, labels (bubble and shape), box with text, linefill
            // and a table with a merged cell.
            c.add_indicator(
                "//@version=6\nindicator(\"Objects\", overlay = true)\nif bar_index == 299\n    a = line.new(bar_index - 40, high, bar_index - 2, high + 4, color = #2962FF, width = 2, style = line.style_arrow_right)\n    b = line.new(bar_index - 40, low, bar_index - 2, low - 4, color = #2962FF, style = line.style_dashed)\n    linefill.new(a, b, color = #2962FF20)\n    label.new(bar_index - 20, high + 6, \"Pivot\\nhigh\", color = #F23645, textcolor = #FFFFFF, tooltip = \"tip\")\n    label.new(bar_index - 10, low, \"B\", yloc = yloc.belowbar, style = label.style_triangleup, color = #089981)\n    box.new(bar_index - 35, high + 2, bar_index - 25, low - 2, border_color = #FF9800, bgcolor = #FF980030, text = \"Range\", text_color = #FF9800)\n    t = table.new(position.top_right, 2, 2, bgcolor = #1E222D, border_color = #434651, border_width = 1)\n    table.cell(t, 0, 0, \"Close\", text_color = #FFFFFF)\n    table.cell(t, 1, 0, str.tostring(close), text_color = #FFFFFF)\n    table.cell(t, 0, 1, \"merged\", text_color = #FFFFFF)\n    table.merge_cells(t, 0, 1, 1, 1)\n",
                Default::default(),
            )
            .unwrap();
            // Drawings: one of each kind, a selected one with handles and a measurement.
            use crate::drawings::{Drawing, DrawingKind as K, DrawingPoint};
            let p = |i: usize, price: f64| DrawingPoint {
                time: c.bars()[i].time,
                price,
            };
            let mut hline = Drawing::new("h", K::HorizontalLine, vec![p(250, 101.0)]);
            hline.style.width = 3.0;
            for d in [
                Drawing::new("t", K::TrendLine, vec![p(240, 93.0), p(275, 108.0)]),
                Drawing::new("r", K::Ray, vec![p(255, 95.0), p(265, 97.0)]),
                Drawing::new("f", K::FibRetracement, vec![p(245, 92.0), p(270, 109.0)]),
                Drawing::new("b", K::Rectangle, vec![p(280, 104.0), p(292, 99.0)]),
                Drawing::new("n", K::Text, vec![p(282, 106.0)]),
                Drawing::new("v", K::VerticalLine, vec![p(260, 100.0)]),
                hline,
            ] {
                c.add_drawing(d).unwrap();
            }
            c.select_drawing(Some("t"));
            // Trading lines (one dragged) and strategy markers with a connecting line.
            use crate::trading::{
                MarkerKind, TradeMarker, TradeSide as S, TradingLine, TradingLineKind as L,
            };
            let tl = |id: &str, kind, side, price| TradingLine {
                id: id.into(),
                kind,
                side,
                price,
                qty: 2.0,
                label: None,
                pnl: (kind == L::Position).then_some(-31.5),
                draggable: true,
                cancellable: true,
                preview: false,
                pnl_from: None,
            };
            c.set_trading_lines(vec![
                tl("pos", L::Position, S::Buy, 100.0),
                tl("ord", L::Order, S::Sell, 106.0),
                tl("sl", L::StopLoss, S::Sell, 94.0),
            ]);
            let mk = |i: usize, side, kind, label: &str| TradeMarker {
                time: c.bars()[i].time,
                price: c.bars()[i].close,
                side,
                kind,
                label: label.into(),
                qty: 1.0,
            };
            c.set_trade_markers(vec![
                mk(284, S::Buy, MarkerKind::Entry, "Long"),
                mk(294, S::Sell, MarkerKind::Exit, "Exit"),
            ]);
            let oy = c.price_to_y(106.0);
            c.pointer_down(PointerEvent {
                x: 500.0,
                y: oy,
                ..PointerEvent::default()
            });
            c.pointer_move(PointerEvent {
                x: 500.0,
                y: oy - 20.0,
                ..PointerEvent::default()
            });
            c.set_crosshair(300.0, 150.0);
            let scene = c.scene();
            let (w, h) = (scene.width, scene.height);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            let mut renderer = Renderer::new(device.clone(), queue.clone(), format);
            renderer.render(&view, &scene).unwrap();

            let row = (w * 4).next_multiple_of(256);
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(row * h),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(row),
                        rows_per_image: Some(h),
                    },
                },
                texture.size(),
            );
            queue.submit([encoder.finish()]);
            readback
                .slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
            let data = readback.slice(..).get_mapped_range().unwrap().to_vec();
            let px = |x: u32, y: u32| {
                let i = (y * row + x * 4) as usize;
                [data[i], data[i + 1], data[i + 2], data[i + 3]]
            };
            // Optional snapshot for eyeballing: CANDELA_CHART_SNAPSHOT=/path/out.ppm
            if let Ok(path) = std::env::var("CANDELA_CHART_SNAPSHOT") {
                let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
                for y in 0..h {
                    for x in 0..w {
                        ppm.extend_from_slice(&px(x, y)[..3]);
                    }
                }
                std::fs::write(path, ppm).unwrap();
            }
            let theme = c.theme();
            // Top-left corner of the pane, between status line and grid: background.
            assert_eq!(px(2, 2), theme.bg_chart.to_rgba8());
            // The latest candle's wick at its high + 1 px.
            let last = *c.bars().last().unwrap();
            let x = c.time_to_x(last.time).unwrap().round() as u32;
            let y = c.price_to_y((last.high + last.low) / 2.0).round() as u32;
            let color = if last.close >= last.open {
                theme.up
            } else {
                theme.down
            };
            assert_eq!(px(x, y), color.to_rgba8());
            // The triangle pipeline: the centre of the 3 px red plot line is fully covered.
            let pane = c.layout().panes[3];
            let ly = pane.rect.y + c.pane_price_scale(3).unwrap().price_to_y(50.0);
            assert_eq!(
                px(pane.rect.x as u32 + 40, ly.round() as u32),
                [255, 0, 0, 255]
            );
            // Some text pixels exist on the price axis.
            let axis_x = c.layout().price_axis.x as u32;
            let text_pixels = (0..h / 2)
                .flat_map(|y| (axis_x + 4..w - 4).map(move |x| (x, y)))
                .filter(|&(x, y)| px(x, y) != theme.bg_chart.to_rgba8())
                .count();
            assert!(text_pixels > 50, "{text_pixels}");
            // The drawings layer: the centre row of the 3 px horizontal line is the accent
            // colour, above the candles.
            let hy = (c.price_to_y(101.0) - 0.5).round() as u32;
            assert_eq!(px(40, hy), theme.accent.to_rgba8());
        });
    }
}
