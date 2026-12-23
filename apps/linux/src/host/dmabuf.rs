//! Zero-copy host: wgpu (Vulkan) renders into images whose memory is exported as dmabufs, and
//! GTK reads them.
//!
//! All `unsafe` of this host is here: Vulkan image export and fences, which wgpu 30 does not
//! wrap, and handing the file descriptors to GTK. **Every major version of wgpu means checking
//! this file**: `ash` has to be the version `wgpu-hal` uses, and the code relies on how wgpu
//! tracks layouts and submissions (see `transition`).
#![allow(unsafe_code)]

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use ash::{ext, khr, vk};
use candela_chart::{Chart, Renderer};
use gtk::{gdk, gsk, prelude::*};
use wgpu::hal;
use wgpu::hal::api::Vulkan;

use super::{Frame, Health, TextureHost};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
const VK_FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
/// `DRM_FORMAT_XRGB8888`: the same bytes as [`FORMAT`], opaque.
const FOURCC: u32 = u32::from_le_bytes(*b"XR24");
/// One frame in GTK, one in the compositor, one being drawn; one more for bad timing.
const MAX_BUFFERS: usize = 4;
/// The test frame of [`DmabufHost::check`]: its size, and a colour nothing fails to.
const TEST_SIZE: u32 = 64;
const TEST_BGR: [u8; 3] = [0xC8, 0x64, 0x32];

/// A dmabuf with a wgpu texture on the same memory.
struct Buffer {
    view: wgpu::TextureView,
    texture: wgpu::Texture,
    fd: OwnedFd,
    width: u32,
    height: u32,
    modifier: u64,
    stride: u32,
    offset: u32,
}

impl Buffer {
    /// Whether the GPU (ours, GTK's or the compositor's) is done with it: a dmabuf polls as
    /// writable when no fence is left on it.
    fn idle(&self) -> bool {
        let mut fd = libc::pollfd {
            fd: self.fd.as_raw_fd(),
            events: libc::POLLOUT,
            revents: 0,
        };
        // SAFETY: one valid pollfd that outlives the call; the timeout of 0 never blocks.
        unsafe { libc::poll(&raw mut fd, 1, 0) == 1 }
    }
}

/// A Vulkan semaphore that can be exported as a sync file.
struct Fence {
    semaphore: vk::Semaphore,
    fns: khr::external_semaphore_fd::Device,
}

/// See the module documentation.
pub struct DmabufHost {
    renderer: Renderer,
    health: Health,
    info: wgpu::AdapterInfo,
    modifiers: Vec<u64>,
    foreign_queue: u32,
    /// A buffer is free when nobody else holds its `Arc`: textures given to GTK do.
    buffers: Vec<Arc<Buffer>>,
    /// Lets GTK wait for the GPU. Without it (`VK_KHR_external_semaphore_fd` or Linux 6.0
    /// missing) the CPU waits.
    fence: Option<Fence>,
}

impl DmabufHost {
    /// Fails when Vulkan, the dmabuf extensions or a format shared with GTK is missing.
    pub fn new(display: &gdk::Display) -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::VULKAN;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            ..Default::default()
        }))?;
        let feature = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
        ensure!(
            adapter.features().contains(feature),
            "the Vulkan driver cannot share dmabufs"
        );
        let device_desc = wgpu::DeviceDescriptor {
            label: Some("candela chart device"),
            required_features: feature,
            required_limits: super::limits(&adapter),
            ..Default::default()
        };
        let mut has_fence = false;
        let mut has_foreign = false;
        let (open, modifiers) = {
            // SAFETY: the handles taken from the adapter are only used for queries and to
            // create the device below; nothing is destroyed.
            let hal_adapter =
                unsafe { adapter.as_hal::<Vulkan>() }.context("not a Vulkan adapter")?;
            let caps = hal_adapter.physical_device_capabilities();
            let mut extra = Vec::new();
            if caps.supports_extension(khr::external_semaphore_fd::NAME) {
                extra.push(khr::external_semaphore_fd::NAME);
                has_fence = true;
            }
            if caps.supports_extension(ext::queue_family_foreign::NAME) {
                extra.push(ext::queue_family_foreign::NAME);
                has_foreign = true;
            }
            // SAFETY: the callback only adds extensions the device was just seen to support.
            let open = unsafe {
                hal_adapter.open_with_callback(
                    feature,
                    &device_desc.required_limits,
                    &device_desc.memory_hints,
                    Some(Box::new(move |args| {
                        for name in extra {
                            if !args.extensions.contains(&name) {
                                args.extensions.push(name);
                            }
                        }
                    })),
                )
            }?;
            // SAFETY: the physical device belongs to this instance and both are alive.
            let modifiers = unsafe {
                renderable_modifiers(
                    hal_adapter.shared_instance().raw_instance(),
                    hal_adapter.raw_physical_device(),
                )
            };
            (open, modifiers)
        };
        // Only layouts GTK can read as well.
        let formats = display.dmabuf_formats();
        let modifiers: Vec<u64> = modifiers
            .into_iter()
            .filter(|&m| formats.contains(FOURCC, m))
            .collect();
        ensure!(!modifiers.is_empty(), "GTK shares no dmabuf format with us");
        // SAFETY: `open` comes from this adapter, with the features and limits of the descriptor.
        let (device, queue) =
            unsafe { adapter.create_device_from_hal::<Vulkan>(open, &device_desc) }?;
        let fence = if has_fence {
            // SAFETY: the device is alive and has VK_KHR_external_semaphore_fd enabled.
            Some(unsafe { Fence::new(&device) }?)
        } else {
            None
        };
        Ok(Self {
            health: Health::watch(&device),
            renderer: Renderer::new(device, queue, FORMAT),
            info: adapter.get_info(),
            modifiers,
            foreign_queue: if has_foreign {
                vk::QUEUE_FAMILY_FOREIGN_EXT
            } else {
                vk::QUEUE_FAMILY_EXTERNAL
            },
            buffers: Vec::new(),
            fence,
        })
    }

    /// Sends a test frame through GTK's renderer and compares what comes out. GTK only logs a
    /// dmabuf it cannot import, e.g. from another GPU, and draws something else.
    pub fn check(&mut self, gtk: &gsk::Renderer) -> Result<()> {
        let buffer = self.acquire(TEST_SIZE, TEST_SIZE)?.context("no buffer")?;
        self.transition(&buffer, false);
        let mut encoder = self
            .renderer
            .device()
            .create_command_encoder(&Default::default());
        let [b, g, r] = TEST_BGR.map(|v| f64::from(v) / 255.0);
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("candela dmabuf test"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &buffer.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        self.renderer.queue().submit([encoder.finish()]);
        self.release(&buffer)?;
        self.health.check()?;
        let pixels = super::seen_by_gtk(gtk, &texture(buffer)?);
        let same = |p: &[u8]| p.iter().zip(TEST_BGR).all(|(a, b)| a.abs_diff(b) <= 2);
        ensure!(
            !pixels.is_empty() && pixels.chunks(4).all(same),
            "GTK cannot read our dmabufs"
        );
        Ok(())
    }

    /// A buffer nobody uses, allocated if there is none; `None` while all of them are in use.
    fn acquire(&mut self, width: u32, height: u32) -> Result<Option<Arc<Buffer>>> {
        // Buffers of another size go; the ones GTK still shows live until it drops them.
        self.buffers
            .retain(|b| (b.width, b.height) == (width, height));
        if let Some(b) = self
            .buffers
            .iter()
            .find(|b| Arc::strong_count(b) == 1 && b.idle())
        {
            return Ok(Some(b.clone()));
        }
        if self.buffers.len() >= MAX_BUFFERS {
            return Ok(None);
        }
        let buffer = Arc::new(allocate(
            self.renderer.device(),
            &self.modifiers,
            width,
            height,
        )?);
        self.buffers.push(buffer.clone());
        Ok(Some(buffer))
    }

    /// Submits a layout transition of the buffer's image. wgpu tracks the image as a colour
    /// target all the time; these barriers wrap its use outside of wgpu.
    fn transition(&self, buffer: &Buffer, release: bool) {
        let mut encoder = self
            .renderer
            .device()
            .create_command_encoder(&Default::default());
        // SAFETY: recorded into an open command buffer outside of a render pass, for an image
        // of the same device. Acquiring discards the old contents (the pass clears them), so
        // no matching release by GTK is needed.
        unsafe {
            let Some(texture) = buffer.texture.as_hal::<Vulkan>() else {
                return;
            };
            let device = self.renderer.device().as_hal::<Vulkan>();
            let Some(device) = device else { return };
            let family = device.queue_family_index();
            let attachment = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
            let write = vk::AccessFlags::COLOR_ATTACHMENT_WRITE;
            let output = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
            let barrier = vk::ImageMemoryBarrier::default()
                .image(texture.raw_handle())
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                });
            let (barrier, from, to) = if release {
                (
                    barrier
                        .src_access_mask(write)
                        .old_layout(attachment)
                        .new_layout(vk::ImageLayout::GENERAL)
                        .src_queue_family_index(family)
                        .dst_queue_family_index(self.foreign_queue),
                    output,
                    vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                )
            } else {
                (
                    barrier
                        .dst_access_mask(write)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(attachment)
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED),
                    vk::PipelineStageFlags::TOP_OF_PIPE,
                    output,
                )
            };
            encoder.as_hal_mut::<Vulkan, _, _>(|encoder| {
                if let Some(encoder) = encoder {
                    device.raw_device().cmd_pipeline_barrier(
                        encoder.raw_handle(),
                        from,
                        to,
                        vk::DependencyFlags::empty(),
                        &[],
                        &[],
                        &[barrier],
                    );
                }
            });
        }
        self.renderer.queue().submit([encoder.finish()]);
    }

    /// Hands the frame over to GTK's side: with a fence on the buffer, or after waiting.
    fn release(&self, buffer: &Buffer) -> Result<()> {
        let Some(fence) = &self.fence else {
            self.transition(buffer, true);
            self.renderer
                .device()
                .poll(wgpu::PollType::wait_indefinitely())?;
            return Ok(());
        };
        let with_queue = |f: &dyn Fn(&hal::vulkan::Queue) -> bool| {
            // SAFETY: the queue is only used to change the semaphores of the next submission,
            // and the guard does not outlive the call.
            let queue = unsafe { self.renderer.queue().as_hal::<Vulkan>() };
            queue.map(|q| f(&q)).context("not a Vulkan queue")
        };
        with_queue(&|queue| {
            queue.add_signal_semaphore(fence.semaphore, None);
            true
        })?;
        self.transition(buffer, true);
        self.renderer.device().poll(wgpu::PollType::Poll)?;
        self.health.check()?;
        // wgpu does not say when it refused a submission, and exporting a semaphore that
        // nothing will signal waits forever.
        let refused = with_queue(&|queue| queue.remove_signal_semaphore(fence.semaphore))?;
        ensure!(!refused, "the GPU takes no more work");
        let info = vk::SemaphoreGetFdInfoKHR::default()
            .semaphore(fence.semaphore)
            .handle_type(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
        // SAFETY: the submission above signals the semaphore; exporting takes its payload, so
        // the next frame can use it again. The returned fd is ours (-1: already signalled).
        let raw = unsafe { fence.fns.get_semaphore_fd(&info) }?;
        if raw >= 0 {
            // SAFETY: a fresh fd from the driver that nobody else owns.
            let sync = unsafe { OwnedFd::from_raw_fd(raw) };
            if let Err(e) = attach_fence(buffer.fd.as_raw_fd(), sync.as_raw_fd()) {
                // Linux before 6.0.
                eprintln!("no fences on dmabufs ({e}), waiting instead");
                self.renderer
                    .device()
                    .poll(wgpu::PollType::wait_indefinitely())?;
            }
        }
        Ok(())
    }
}

/// Wraps `buffer` for GTK, which gives it back by dropping the texture.
fn texture(buffer: Arc<Buffer>) -> Result<gdk::Texture> {
    let builder = gdk::DmabufTextureBuilder::new()
        .set_width(buffer.width)
        .set_height(buffer.height)
        .set_fourcc(FOURCC)
        .set_modifier(buffer.modifier)
        .set_n_planes(1)
        .set_stride(0, buffer.stride)
        .set_offset(0, buffer.offset);
    // SAFETY: the release function owns an `Arc` of the buffer, so the fd stays open and
    // the image is not drawn to again before GTK is done with the texture.
    let texture = unsafe {
        builder
            .set_fd(0, buffer.fd.as_raw_fd())
            .build_with_release_func(move || drop(buffer))
    }?;
    Ok(texture)
}

impl TextureHost for DmabufHost {
    fn render(
        &mut self,
        chart: &mut Chart,
        width: u32,
        height: u32,
    ) -> Result<Frame<gdk::Texture>> {
        self.health.check()?;
        let Some(buffer) = self.acquire(width, height)? else {
            return Ok(Frame::Busy);
        };
        self.transition(&buffer, false);
        self.renderer
            .render_chart(&buffer.view, width, height, chart)?;
        self.release(&buffer)?;
        self.health.check()?;
        Ok(Frame::New(texture(buffer)?))
    }

    fn describe(&self) -> String {
        let modifier = self.buffers.first().map(|b| b.modifier);
        format!(
            "dmabuf ({}), {}, modifier {modifier:#x?} of {}",
            if self.fence.is_some() {
                "fence"
            } else {
                "wait"
            },
            super::describe(&self.info),
            self.modifiers.len(),
        )
    }
}

impl Drop for DmabufHost {
    fn drop(&mut self) {
        let device = self.renderer.device();
        // A lost device has nothing left to wait for.
        let _ = device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(fence) = self.fence.take() {
            // SAFETY: created on this device, which is idle now.
            unsafe {
                if let Some(device) = device.as_hal::<Vulkan>() {
                    device.raw_device().destroy_semaphore(fence.semaphore, None);
                }
            }
        }
    }
}

impl Fence {
    /// # Safety
    /// `VK_KHR_external_semaphore_fd` must be enabled on `device`.
    unsafe fn new(device: &wgpu::Device) -> Result<Self> {
        // SAFETY: the raw handles are only used to create an object on the live device.
        unsafe {
            let device = device.as_hal::<Vulkan>().context("not a Vulkan device")?;
            let mut export = vk::ExportSemaphoreCreateInfo::default()
                .handle_types(vk::ExternalSemaphoreHandleTypeFlags::SYNC_FD);
            let info = vk::SemaphoreCreateInfo::default().push_next(&mut export);
            Ok(Self {
                semaphore: device.raw_device().create_semaphore(&info, None)?,
                fns: khr::external_semaphore_fd::Device::new(
                    device.shared_instance().raw_instance(),
                    device.raw_device(),
                ),
            })
        }
    }
}

/// The single-plane layouts the device can draw to. Compressed layouts have more planes, and
/// wgpu knows only one.
///
/// # Safety
/// `physical` must belong to `instance`.
unsafe fn renderable_modifiers(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Vec<u64> {
    // SAFETY: per the function's contract; the list is sized by the first call.
    let list = unsafe {
        let mut count = vk::DrmFormatModifierPropertiesListEXT::default();
        instance.get_physical_device_format_properties2(
            physical,
            VK_FORMAT,
            &mut vk::FormatProperties2::default().push_next(&mut count),
        );
        let mut list = vec![
            vk::DrmFormatModifierPropertiesEXT::default();
            count.drm_format_modifier_count as usize
        ];
        let mut fill = vk::DrmFormatModifierPropertiesListEXT::default()
            .drm_format_modifier_properties(&mut list);
        instance.get_physical_device_format_properties2(
            physical,
            VK_FORMAT,
            &mut vk::FormatProperties2::default().push_next(&mut fill),
        );
        list
    };
    list.iter()
        .filter(|m| {
            m.drm_format_modifier_plane_count == 1
                && m.drm_format_modifier_tiling_features
                    .contains(vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND)
        })
        .map(|m| m.drm_format_modifier)
        .collect()
}

/// Creates an image with one of `modifiers` and exports its memory.
fn allocate(device: &wgpu::Device, modifiers: &[u64], width: u32, height: u32) -> Result<Buffer> {
    // SAFETY: the raw handles are used while the device is alive; every object made here is
    // either handed to wgpu or destroyed on the error paths.
    let hal_device = unsafe { device.as_hal::<Vulkan>() }.context("not a Vulkan device")?;
    let raw = hal_device.raw_device();
    let instance = hal_device.shared_instance().raw_instance();

    let mut external = vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut list =
        vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(modifiers);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(VK_FORMAT)
        .extent(vk::Extent3D {
            width,
            height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .push_next(&mut external)
        .push_next(&mut list);
    // SAFETY: the modifiers were reported for this format and usage; the size is within the
    // limits wgpu checked for the chart's surface format.
    let image = unsafe { raw.create_image(&info, None) }?;
    let destroy_image = || {
        // SAFETY: only called on error paths, before the image is given to wgpu.
        unsafe { raw.destroy_image(image, None) }
    };

    // SAFETY: plain queries on live objects.
    let (requirements, memory_types) = unsafe {
        (
            raw.get_image_memory_requirements(image),
            instance.get_physical_device_memory_properties(hal_device.raw_physical_device()),
        )
    };
    let allowed = |i: u32| requirements.memory_type_bits & (1 << i) != 0;
    let on_gpu = |i: u32| {
        memory_types.memory_types[i as usize]
            .property_flags
            .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
    };
    let types = 0..memory_types.memory_type_count;
    let Some(memory_type) = types
        .clone()
        .find(|&i| allowed(i) && on_gpu(i))
        .or_else(|| types.clone().find(|&i| allowed(i)))
    else {
        destroy_image();
        bail!("no memory type for a dmabuf");
    };
    let mut export = vk::ExportMemoryAllocateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
    let info = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(memory_type)
        .push_next(&mut export)
        .push_next(&mut dedicated);
    // SAFETY: the image is unbound and the allocation is dedicated to it.
    let memory = match unsafe { raw.allocate_memory(&info, None) } {
        Ok(memory) => memory,
        Err(e) => {
            destroy_image();
            return Err(e.into());
        }
    };
    // SAFETY: the image was made with a modifier, so its memory plane 0 can be queried after
    // binding; the exported fd belongs to us.
    let exported = unsafe {
        (|| -> Result<_, vk::Result> {
            raw.bind_image_memory(image, memory, 0)?;
            let mut modifier = vk::ImageDrmFormatModifierPropertiesEXT::default();
            ext::image_drm_format_modifier::Device::new(instance, raw)
                .get_image_drm_format_modifier_properties(image, &mut modifier)?;
            let layout = raw.get_image_subresource_layout(
                image,
                vk::ImageSubresource {
                    aspect_mask: vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
                    mip_level: 0,
                    array_layer: 0,
                },
            );
            let fd = khr::external_memory_fd::Device::new(instance, raw).get_memory_fd(
                &vk::MemoryGetFdInfoKHR::default()
                    .memory(memory)
                    .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT),
            )?;
            Ok((
                modifier.drm_format_modifier,
                layout,
                OwnedFd::from_raw_fd(fd),
            ))
        })()
    };
    let (modifier, layout, fd) = match exported {
        Ok(exported) => exported,
        Err(e) => {
            destroy_image();
            // SAFETY: nothing uses the memory after its image is gone.
            unsafe { raw.free_memory(memory, None) };
            return Err(e.into());
        }
    };

    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    // SAFETY: the image matches the descriptor; wgpu takes over the image and its memory.
    let hal_texture = unsafe {
        hal_device.texture_from_raw(
            image,
            &hal::TextureDescriptor {
                label: Some("candela dmabuf"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUses::COLOR_TARGET,
                memory_flags: hal::MemoryFlags::empty(),
                view_formats: Vec::new(),
            },
            None,
            hal::vulkan::TextureMemory::Dedicated(memory),
        )
    };
    drop(hal_device);
    // SAFETY: from this device and matching the descriptor. `transition` puts the image into
    // the colour target layout before wgpu first uses it.
    let texture = unsafe {
        device.create_texture_from_hal::<Vulkan>(
            hal_texture,
            &wgpu::TextureDescriptor {
                label: Some("candela dmabuf"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            },
            wgpu::TextureUses::COLOR_TARGET,
        )
    };
    Ok(Buffer {
        view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
        texture,
        fd,
        width,
        height,
        modifier,
        stride: u32::try_from(layout.row_pitch)?,
        offset: u32::try_from(layout.offset)?,
    })
}

/// `DMA_BUF_IOCTL_IMPORT_SYNC_FILE`: whoever reads the buffer waits for `sync`.
fn attach_fence(dmabuf: RawFd, sync: RawFd) -> std::io::Result<()> {
    #[repr(C)]
    struct ImportSyncFile {
        flags: u32,
        fd: i32,
    }
    const DMA_BUF_SYNC_WRITE: u32 = 2;
    // _IOW('b', 3, struct dma_buf_import_sync_file)
    const IMPORT_SYNC_FILE: libc::c_ulong = 0x4008_6203;
    let mut arg = ImportSyncFile {
        flags: DMA_BUF_SYNC_WRITE,
        fd: sync,
    };
    // SAFETY: both fds are open and the argument has the layout the kernel expects.
    let result = unsafe { libc::ioctl(dmabuf, IMPORT_SYNC_FILE, &raw mut arg) };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}
