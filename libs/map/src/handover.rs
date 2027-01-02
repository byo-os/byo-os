//! Gives pictures of the GPU to the compositor.
//!
//! If both use the same GPU, only a descriptor goes over (a `dmabuf`, see `system/compositor/BUFFERS.md`). Otherwise, such as
//! on a Mac, the picture is copied into shared memory.

use std::io;

use byo::Prop;
use byo::memory::Shared;
use byo_kit::out::val;
use byo_kit::props::get;
use memmap2::{MmapMut, MmapOptions};

use crate::gpu::{Gpu, extent};

/// One is shown, one waits, and one is drawn.
const PIECES: usize = 3;
/// Rows of what is copied have to be a multiple of this long.
const ROW: usize = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;

/// What the GPU of the compositor can use
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Formats {
    /// The process that takes our descriptors
    pub pid: Option<u32>,
    /// The numbers of its device file
    pub device: Option<(i64, i64)>,
    /// How our pictures may be arranged in memory
    pub modifiers: Vec<u64>,
}

impl Formats {
    /// From the answer to `?buffer-formats`
    pub fn read(props: &[Prop]) -> Self {
        let device = get(props, "device").and_then(|d| d.split_once(':'));
        let device = device.and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
        let formats = get(props, "formats").unwrap_or_default().split(' ');
        let own = formats.filter_map(|f| f.strip_prefix("xrgb8888:")).next();
        let modifiers = own.unwrap_or_default().split(',');
        let number = |m: &str| u64::from_str_radix(m.strip_prefix("0x")?, 16).ok();
        Self {
            pid: get(props, "pid").and_then(|p| p.parse().ok()),
            device,
            modifiers: modifiers.filter_map(number).collect(),
        }
    }

    /// Whether it is the GPU that the compositor uses
    #[cfg(target_os = "linux")]
    pub fn is_same(&self, adapter: &wgpu::Adapter) -> bool {
        self.device.is_some() && self.device == dmabuf::device_file(adapter)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn is_same(&self, _: &wgpu::Adapter) -> bool {
        false
    }
}

enum Memory {
    #[cfg(target_os = "linux")]
    Gpu(dmabuf::Exported),
    Copied {
        shared: Shared,
        pixels: MmapMut,
        buffer: wgpu::Buffer,
        row: usize,
    },
}

/// Memory for a picture, and the last frame that was in it
struct Piece {
    memory: Memory,
    size: (u32, u32),
    frame: u64,
}

pub struct Handover {
    pieces: Vec<Piece>,
    /// Without any, pictures are copied.
    modifiers: Vec<u64>,
    frame: u64,
}

impl Handover {
    pub fn new(gpu: &Gpu, formats: &Formats) -> Self {
        let modifiers = match formats.is_same(&gpu.adapter) {
            true => usable(gpu, formats),
            false => Vec::new(),
        };
        Self {
            pieces: Vec::new(),
            modifiers,
            frame: 0,
        }
    }

    pub fn shares_memory(&self) -> bool {
        !self.modifiers.is_empty()
    }

    /// The compositor can't use our memory after all.
    pub fn copy_from_now_on(&mut self) {
        self.modifiers.clear();
        self.pieces.clear();
    }

    /// Whether there is memory that the compositor doesn't read any more
    pub fn has_space(&self, released: u64) -> bool {
        self.pieces.len() < PIECES || self.pieces.iter().any(|p| p.frame <= released)
    }

    /// Nobody has told us that for a long time.
    pub fn forget_all(&mut self) {
        self.pieces.clear();
    }

    fn piece(&mut self, gpu: &Gpu, size: (u32, u32), released: u64) -> Result<usize, String> {
        let free = self.pieces.iter().position(|p| p.frame <= released);
        if let Some(i) = free
            && self.pieces[i].size == size
        {
            return Ok(i);
        }
        let memory = self.memory(gpu, size)?;
        let new = Piece {
            memory,
            size,
            frame: 0,
        };
        match free {
            Some(i) => {
                self.pieces[i] = new;
                Ok(i)
            }
            None => {
                self.pieces.push(new);
                Ok(self.pieces.len() - 1)
            }
        }
    }

    fn memory(&mut self, gpu: &Gpu, size: (u32, u32)) -> Result<Memory, String> {
        #[cfg(target_os = "linux")]
        if self.shares_memory() {
            match dmabuf::Exported::new(&gpu.device, size, &self.modifiers) {
                Ok(exported) => return Ok(Memory::Gpu(exported)),
                Err(e) => {
                    tracing::warn!("can't share memory of the GPU: {e}");
                    self.modifiers.clear();
                }
            }
        }
        copied(gpu, size).map_err(|e| e.to_string())
    }

    /// Finish these commands, which draw a picture, and wait for that. Returns the props of the `buffer` for it.
    pub fn send(
        &mut self,
        gpu: &Gpu,
        mut encoder: wgpu::CommandEncoder,
        picture: &wgpu::Texture,
        released: u64,
    ) -> Result<Vec<Prop>, String> {
        let size = (picture.width(), picture.height());
        let i = self.piece(gpu, size, released)?;
        let piece = &mut self.pieces[i];
        let mut props = match &mut piece.memory {
            #[cfg(target_os = "linux")]
            Memory::Gpu(exported) => {
                let take = exported.hand_over(&gpu.device, true)?;
                encoder.copy_texture_to_texture(
                    picture.as_image_copy(),
                    exported.texture.as_image_copy(),
                    extent(size),
                );
                let give = exported.hand_over(&gpu.device, false)?;
                finish(gpu, [take, encoder.finish(), give])?;
                exported.props()
            }
            Memory::Copied {
                shared,
                pixels,
                buffer,
                row,
            } => {
                let layout = wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(*row as u32),
                    rows_per_image: None,
                };
                let to = wgpu::TexelCopyBufferInfo { buffer, layout };
                encoder.copy_texture_to_buffer(picture.as_image_copy(), to, extent(size));
                gpu.queue.submit([encoder.finish()]);
                // If it fails, reading it does, too.
                buffer.map_async(wgpu::MapMode::Read, .., |_| ());
                finish(gpu, [])?;
                let data = buffer.get_mapped_range(..).map_err(|e| e.to_string())?;
                pixels.copy_from_slice(&data);
                drop(data);
                buffer.unmap();
                vec![shared.prop(), val("stride", row.to_string())]
            }
        };
        self.frame += 1;
        piece.frame = self.frame;
        props.extend([
            val("width", size.0.to_string()),
            val("height", size.1.to_string()),
            val("format", "xrgb8888"),
            val("frame", self.frame.to_string()),
        ]);
        Ok(props)
    }
}

/// Have the GPU do this, and wait until it is done with everything.
fn finish<const N: usize>(gpu: &Gpu, commands: [wgpu::CommandBuffer; N]) -> Result<(), String> {
    gpu.queue.submit(commands);
    let done = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    done.map_err(|e| e.to_string())?;
    gpu.check()
}

fn copied(gpu: &Gpu, (width, height): (u32, u32)) -> io::Result<Memory> {
    let row = (width as usize * 4).next_multiple_of(ROW);
    let length = row * height as usize;
    let shared = Shared::new(length as u64)?;
    // SAFETY: Nobody makes it smaller.
    let pixels = unsafe { MmapOptions::new().len(length).map_mut(shared.file())? };
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: length as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    Ok(Memory::Copied {
        shared,
        pixels,
        buffer,
        row,
    })
}

#[cfg(target_os = "linux")]
fn usable(gpu: &Gpu, formats: &Formats) -> Vec<u64> {
    let usable = dmabuf::usable(&gpu.adapter, &gpu.device, &formats.modifiers);
    if let Some(pid) = formats.pid.filter(|_| !usable.is_empty()) {
        // Some systems only let processes take descriptors from their children.
        // SAFETY: It only takes numbers. If the system isn't one of them, it fails.
        unsafe { libc::prctl(libc::PR_SET_PTRACER, libc::c_ulong::from(pid)) };
    }
    usable
}

#[cfg(not(target_os = "linux"))]
fn usable(_: &Gpu, _: &Formats) -> Vec<u64> {
    Vec::new()
}

/// Memory of the GPU that others can use, too. wgpu can't make that, so it is done with Vulkan directly.
#[cfg(target_os = "linux")]
mod dmabuf {
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};

    use ash::vk;
    use byo::Prop;
    use byo_kit::out::val;
    use wgpu::hal;
    use wgpu::hal::api::Vulkan;

    use crate::gpu::{FORMAT, extent};

    /// The same as [`FORMAT`]
    const RAW: vk::Format = vk::Format::B8G8R8A8_UNORM;
    const KIND: vk::ExternalMemoryHandleTypeFlags = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;

    /// The device file that belongs to it, by its major and minor number
    pub fn device_file(adapter: &wgpu::Adapter) -> Option<(i64, i64)> {
        // SAFETY: It is only asked about what it is. The structure is only used if the extension that it is
        // from is there.
        unsafe {
            let adapter = adapter.as_hal::<Vulkan>()?;
            let instance = adapter.shared_instance().raw_instance();
            let physical = adapter.raw_physical_device();
            let extensions = instance.enumerate_device_extension_properties(physical);
            let name = ash::ext::physical_device_drm::NAME;
            let mut extensions = extensions.ok()?.into_iter();
            if !extensions.any(|e| e.extension_name_as_c_str() == Ok(name)) {
                return None;
            }
            let mut files = vk::PhysicalDeviceDrmPropertiesEXT::default();
            let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut files);
            instance.get_physical_device_properties2(physical, &mut properties);
            match files.has_render != 0 {
                true => Some((files.render_major, files.render_minor)),
                false => {
                    (files.has_primary != 0).then_some((files.primary_major, files.primary_minor))
                }
            }
        }
    }

    /// Those that our GPU can draw to and give to others
    pub fn usable(adapter: &wgpu::Adapter, device: &wgpu::Device, wanted: &[u64]) -> Vec<u64> {
        let feature = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
        if !device.features().contains(feature) {
            return Vec::new();
        }
        // SAFETY: It is only asked about what it can do.
        let Some(adapter) = (unsafe { adapter.as_hal::<Vulkan>() }) else {
            return Vec::new();
        };
        let instance = adapter.shared_instance().raw_instance();
        let physical = adapter.raw_physical_device();
        let all = arrangements(instance, physical);
        let can_write = |modifier: &u64| {
            all.iter().any(|a| {
                let features = a.drm_format_modifier_tiling_features;
                a.drm_format_modifier == *modifier
                    && features.contains(vk::FormatFeatureFlags::TRANSFER_DST)
            })
        };
        let usable = wanted.iter().copied().filter(can_write);
        usable
            .filter(|modifier| can_export(instance, physical, *modifier))
            .collect()
    }

    /// How the driver can arrange pixels
    fn arrangements(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
    ) -> Vec<vk::DrmFormatModifierPropertiesEXT> {
        let list = |all: Option<&mut [vk::DrmFormatModifierPropertiesEXT]>| {
            let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
            if let Some(all) = all {
                list = list.drm_format_modifier_properties(all);
            }
            let mut properties = vk::FormatProperties2::default().push_next(&mut list);
            // SAFETY: Everything that it points to is there until it returns.
            unsafe {
                instance.get_physical_device_format_properties2(physical, RAW, &mut properties)
            };
            list.drm_format_modifier_count as usize
        };
        let mut all = vec![vk::DrmFormatModifierPropertiesEXT::default(); list(None)];
        let count = list(Some(&mut all));
        all.truncate(count);
        all
    }

    fn can_export(instance: &ash::Instance, physical: vk::PhysicalDevice, modifier: u64) -> bool {
        let mut arrangement = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
            .drm_format_modifier(modifier)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(KIND);
        let info = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(RAW)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::TRANSFER_DST)
            .push_next(&mut external)
            .push_next(&mut arrangement);
        let mut answer = vk::ExternalImageFormatProperties::default();
        let mut properties = vk::ImageFormatProperties2::default().push_next(&mut answer);
        // SAFETY: Everything that they point to is there until it returns.
        let result = unsafe {
            instance.get_physical_device_image_format_properties2(physical, &info, &mut properties)
        };
        let features = answer.external_memory_properties.external_memory_features;
        result.is_ok() && features.contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
    }

    /// A picture that the compositor can use where it is
    pub struct Exported {
        pub texture: wgpu::Texture,
        image: vk::Image,
        descriptor: OwnedFd,
        modifier: u64,
        /// Where each piece begins, and how long its rows are
        pieces: Vec<(u64, u64)>,
    }

    /// An image with its memory, which are destroyed unless something else takes them
    struct Raw<'a> {
        device: &'a ash::Device,
        image: vk::Image,
        memory: vk::DeviceMemory,
    }

    impl Drop for Raw<'_> {
        fn drop(&mut self) {
            // SAFETY: Nobody else has them. Vulkan ignores what is null.
            unsafe {
                self.device.destroy_image(self.image, None);
                self.device.free_memory(self.memory, None);
            }
        }
    }

    fn fail(what: &'static str) -> impl Fn(vk::Result) -> String {
        move |e| format!("{what}: {e}")
    }

    impl Exported {
        /// The driver chooses one of the arrangements.
        pub fn new(
            device: &wgpu::Device,
            size: (u32, u32),
            modifiers: &[u64],
        ) -> Result<Self, String> {
            // SAFETY: Only used to make something new.
            let own = unsafe { device.as_hal::<Vulkan>() }.ok_or("not Vulkan")?;
            let raw = own.raw_device();
            let instance = own.shared_instance().raw_instance();
            let mut list = vk::ImageDrmFormatModifierListCreateInfoEXT::default()
                .drm_format_modifiers(modifiers);
            let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(KIND);
            let info = vk::ImageCreateInfo::default()
                .image_type(vk::ImageType::TYPE_2D)
                .format(RAW)
                .extent(vk::Extent3D {
                    width: size.0,
                    height: size.1,
                    depth: 1,
                })
                .mip_levels(1)
                .array_layers(1)
                .samples(vk::SampleCountFlags::TYPE_1)
                .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
                .usage(vk::ImageUsageFlags::TRANSFER_DST)
                .sharing_mode(vk::SharingMode::EXCLUSIVE)
                .initial_layout(vk::ImageLayout::UNDEFINED)
                .push_next(&mut external)
                .push_next(&mut list);
            // SAFETY: The arguments are valid for as long as the calls take. What is made is destroyed if a later
            // step fails, and belongs to the texture otherwise.
            let (image, descriptor, modifier, pieces, texture) = unsafe {
                let image = raw
                    .create_image(&info, None)
                    .map_err(fail("can't make a picture"))?;
                let mut made = Raw {
                    device: raw,
                    image,
                    memory: vk::DeviceMemory::null(),
                };
                let needs = raw.get_image_memory_requirements(image);
                let physical = own.raw_physical_device();
                let kinds = instance.get_physical_device_memory_properties(physical);
                let kinds = kinds.memory_types_as_slice().iter().enumerate();
                let mut kinds: Vec<_> = kinds
                    .filter(|(i, _)| needs.memory_type_bits & (1 << i) != 0)
                    .collect();
                // That of the GPU is the fastest.
                let local = vk::MemoryPropertyFlags::DEVICE_LOCAL;
                kinds.sort_by_key(|(_, kind)| !kind.property_flags.contains(local));
                let (kind, _) = kinds.first().ok_or("no memory for a picture")?;
                let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
                let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(KIND);
                let info = vk::MemoryAllocateInfo::default()
                    .allocation_size(needs.size)
                    .memory_type_index(*kind as u32)
                    .push_next(&mut export)
                    .push_next(&mut dedicated);
                made.memory = raw
                    .allocate_memory(&info, None)
                    .map_err(fail("no memory for a picture"))?;
                raw.bind_image_memory(image, made.memory, 0)
                    .map_err(fail("can't use the memory"))?;

                let functions = ash::khr::external_memory_fd::Device::new(instance, raw);
                let info = vk::MemoryGetFdInfoKHR::default()
                    .memory(made.memory)
                    .handle_type(KIND);
                let descriptor = functions
                    .get_memory_fd(&info)
                    .map_err(fail("can't share the memory"))?;
                let descriptor = OwnedFd::from_raw_fd(descriptor);
                let functions = ash::ext::image_drm_format_modifier::Device::new(instance, raw);
                let mut chosen = vk::ImageDrmFormatModifierPropertiesEXT::default();
                functions
                    .get_image_drm_format_modifier_properties(image, &mut chosen)
                    .map_err(fail("can't say how it is arranged"))?;
                let modifier = chosen.drm_format_modifier;
                let all = arrangements(instance, physical);
                let found = all.iter().find(|a| a.drm_format_modifier == modifier);
                let count = found.map_or(1, |a| a.drm_format_modifier_plane_count);
                let pieces = (0..count).map(|i| {
                    let aspect = vk::ImageAspectFlags::MEMORY_PLANE_0_EXT.as_raw() << i;
                    let part = vk::ImageSubresource::default()
                        .aspect_mask(vk::ImageAspectFlags::from_raw(aspect));
                    let layout = raw.get_image_subresource_layout(image, part);
                    (layout.offset, layout.row_pitch)
                });
                let pieces: Vec<_> = pieces.collect();

                let description = hal::TextureDescriptor {
                    label: Some("map"),
                    size: extent(size),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: FORMAT,
                    usage: wgpu::TextureUses::COPY_DST,
                    memory_flags: hal::MemoryFlags::empty(),
                    view_formats: Vec::new(),
                };
                let memory = hal::vulkan::TextureMemory::Dedicated(made.memory);
                std::mem::forget(made);
                let texture = own.texture_from_raw(image, &description, None, memory);
                (image, descriptor, modifier, pieces, texture)
            };
            drop(own);
            let description = wgpu::TextureDescriptor {
                label: Some("map"),
                size: extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            };
            // SAFETY: It was made for this device just now. `hand_over` brings it into this state.
            let texture = unsafe {
                let state = wgpu::TextureUses::COPY_DST;
                device.create_texture_from_hal::<Vulkan>(texture, &description, state)
            };
            Ok(Self {
                texture,
                image,
                descriptor,
                modifier,
                pieces,
            })
        }

        pub fn props(&self) -> Vec<Prop> {
            let list = |of: fn(&(u64, u64)) -> u64| {
                let numbers = self.pieces.iter().map(|p| of(p).to_string());
                numbers.collect::<Vec<_>>().join(" ")
            };
            let (pid, fd) = (std::process::id(), self.descriptor.as_raw_fd());
            vec![
                val("path", format!("/proc/{pid}/fd/{fd}")),
                val("modifier", format!("{:#x}", self.modifier)),
                val("offset", list(|p| p.0)),
                val("stride", list(|p| p.1)),
            ]
        }

        /// Commands that take it back from the compositor, without what is in it, or give it away
        pub fn hand_over(
            &self,
            device: &wgpu::Device,
            to_us: bool,
        ) -> Result<wgpu::CommandBuffer, String> {
            let info = wgpu::CommandEncoderDescriptor::default();
            let mut encoder = device.create_command_encoder(&info);
            // SAFETY: The image is there as long as the texture is, and nothing else uses it in the meantime. Nothing
            // but this goes into the encoder.
            unsafe {
                let own = device.as_hal::<Vulkan>().ok_or("not Vulkan")?;
                let raw = own.raw_device().clone();
                let us = own.queue_family_index();
                drop(own);
                let whole = vk::ImageSubresourceRange {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                };
                let barrier = vk::ImageMemoryBarrier::default()
                    .image(self.image)
                    .subresource_range(whole);
                let written = vk::ImageLayout::TRANSFER_DST_OPTIMAL;
                let write = vk::AccessFlags::TRANSFER_WRITE;
                let barrier = match to_us {
                    true => barrier
                        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(written)
                        .dst_access_mask(write),
                    false => barrier
                        .src_queue_family_index(us)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                        .old_layout(written)
                        .new_layout(vk::ImageLayout::GENERAL)
                        .src_access_mask(write),
                };
                let copy = vk::PipelineStageFlags::TRANSFER;
                let (before, after) = match to_us {
                    true => (vk::PipelineStageFlags::TOP_OF_PIPE, copy),
                    false => (copy, vk::PipelineStageFlags::BOTTOM_OF_PIPE),
                };
                encoder.as_hal_mut::<Vulkan, _, _>(|encoder| {
                    let commands = encoder.ok_or("not Vulkan")?.raw_handle();
                    let flags = vk::DependencyFlags::empty();
                    raw.cmd_pipeline_barrier(commands, before, after, flags, &[], &[], &[barrier]);
                    Ok::<_, String>(())
                })?;
            }
            Ok(encoder.finish())
        }
    }
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;
    use byo::protocol::Command;
    use byo_kit::icons::Picture;

    use super::*;
    use crate::drawings::Drawing;
    use crate::geo::{Camera, Point};
    use crate::gpu::{Devices, Shot};
    use crate::mesh::Mesh;
    use crate::mvt::Shape;
    use crate::paint::{self, Part};
    use crate::shapes::House;
    use crate::shapes::tests::{TILE, shapes};
    use crate::style::{Ink, Theme};
    use crate::tiles;

    const SIZE: (f64, f64) = (512.0, 256.0);

    fn shot(camera: Camera, size: (f64, f64)) -> Shot {
        Shot {
            camera,
            size,
            scale: 1.0,
            theme: Theme::default(),
            accent: [1, 2, 200],
            has_heights: true,
            is_slanted: false,
            ground: vec![TILE],
            walls: vec![TILE],
            version: 0,
        }
    }

    /// In the tile, as a part of it
    fn camera(x: f64, y: f64, zoom: f64) -> Camera {
        let count = f64::from(TILE.z).exp2();
        Camera {
            x: (TILE.x as f64 + x) / count,
            y: (TILE.y as f64 + y) / count,
            zoom,
            ..Camera::default()
        }
    }

    /// Nothing if this computer can't do it. Tests also take what is only software.
    fn gpu() -> Option<(Gpu, Handover)> {
        let device = Devices::default().get(true, |_| false);
        match device.and_then(Gpu::new) {
            Ok(gpu) => {
                let handover = Handover::new(&gpu, &Formats::default());
                Some((gpu, handover))
            }
            Err(e) => {
                println!("not tested: {e}");
                None
            }
        }
    }

    fn draw(gpu: &mut Gpu, handover: &mut Handover, shot: &Shot) -> Picture {
        let (commands, picture) = gpu.draw(shot);
        let props = handover.send(gpu, commands, &picture, u64::MAX).unwrap();
        assert_eq!(get(&props, "frame"), Some(&*handover.frame.to_string()));
        let (width, height) = shot.pixels();
        let last = handover.pieces.iter().max_by_key(|p| p.frame).unwrap();
        #[cfg_attr(not(target_os = "linux"), expect(irrefutable_let_patterns))]
        let Memory::Copied { pixels, row, .. } = &last.memory else {
            panic!("nobody has said that it can use anything else");
        };
        let rows = pixels.chunks(*row).map(|r| &r[..width as usize * 4]);
        let rgba = rows.flat_map(|r| r.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
        Picture {
            width,
            height,
            rgba: rgba.collect(),
        }
    }

    fn is_like(picture: &Picture, (x, y): (u32, u32), color: [u8; 3]) -> bool {
        let at = ((y * picture.width + x) * 4) as usize;
        let pixel = &picture.rgba[at..at + 3];
        pixel.iter().zip(color).all(|(a, b)| a.abs_diff(b) <= 2)
    }

    #[test]
    fn a_house_and_a_route() {
        let Some((mut gpu, mut handover)) = gpu() else {
            return;
        };
        let (low, high) = (1848, 2248);
        let ring: &[[i16; 2]] = &[[low, low], [high, low], [high, high], [low, high]];
        let house = House {
            piece: Shape::of(&[ring]).into(),
            top: 10.0,
            base: 0.0,
            is_outline: false,
        };
        gpu.put_houses(TILE, &Mesh::new(&[house]));
        let green = Picture {
            width: 1,
            height: 1,
            rgba: vec![10, 200, 30, 255],
        };
        gpu.put_picture(TILE, &green);
        let mut shot = shot(camera(0.5, 0.5, 17.0), SIZE);
        let picture = draw(&mut gpu, &mut handover, &shot);
        let roof = Theme::default().color(Ink::House);
        assert!(is_like(&picture, (256, 128), roof));
        assert!(is_like(&picture, (4, 4), [10, 200, 30]));

        let Camera { x, y, .. } = shot.camera;
        gpu.put_route(&[Point { x: x - 1e-4, y }, Point { x: x + 1e-4, y }]);
        shot.camera.pitch = 60.0;
        shot.camera.bearing = 30.0;
        let picture = draw(&mut gpu, &mut handover, &shot);
        assert!(is_like(&picture, (256, 128), shot.accent), "it is in front");
        assert!(gpu.check().is_ok());
    }

    #[test]
    fn drawings_of_an_app() {
        let Some((mut gpu, mut handover)) = gpu() else {
            return;
        };
        let white = Picture {
            width: 1,
            height: 1,
            rgba: vec![255; 4],
        };
        gpu.put_picture(TILE, &white);
        let shot = shot(camera(0.5, 0.5, 17.0), SIZE);
        // So many pixels from the middle
        let at = |x: f64, y: f64| Point {
            x: shot.camera.x + x / shot.camera.scale(),
            y: shot.camera.y + y / shot.camera.scale(),
        };
        let area = Drawing {
            points: vec![
                at(0.0, -50.0),
                at(50.0, -50.0),
                at(50.0, 50.0),
                at(0.0, 50.0),
            ],
            fill: Some(0.5),
            color: [200, 0, 0],
            width: 4.0,
            is_dashed: false,
        };
        let line = Drawing {
            points: vec![at(-200.0, 0.0), at(-100.0, 0.0)],
            fill: None,
            color: [0, 0, 200],
            width: 8.0,
            is_dashed: true,
        };
        gpu.put_drawings(&[area, line]);
        let picture = draw(&mut gpu, &mut handover, &shot);
        assert!(is_like(&picture, (281, 128), [228, 128, 128]), "half");
        assert!(is_like(&picture, (306, 128), [200, 0, 0]), "its edge");
        assert!(is_like(&picture, (240, 128), [255; 3]));
        // A dash of 12 pixels with its round ends, and then 12 without anything
        assert!(is_like(&picture, (62, 128), [0, 0, 200]));
        assert!(is_like(&picture, (78, 128), [255; 3]));
        assert!(is_like(&picture, (94, 128), [0, 0, 200]));
        assert!(gpu.check().is_ok());
    }

    /// `BYO_MAPS_PICTURES=/tmp/maps cargo test -p byo-map on_the_gpu -- --nocapture`
    #[test]
    fn how_fast_on_the_gpu() {
        let Some((mut gpu, mut handover)) = gpu() else {
            return;
        };
        let folder = std::env::var_os("BYO_MAPS_PICTURES").map(std::path::PathBuf::from);
        let shapes = shapes();
        gpu.put_houses(TILE, &Mesh::new(&shapes.houses));
        let size = (1000.0, 680.0);
        for (pitch, bearing, is_dark) in
            [(0.0, 0.0, false), (50.0, 30.0, false), (60.0, 200.0, true)]
        {
            let mut shot = shot(camera(0.11, 0.23, 17.0), size);
            (shot.camera.pitch, shot.camera.bearing) = (pitch, bearing);
            shot.theme.is_dark = is_dark;
            let look = paint::Look {
                theme: shot.theme,
                scale: 1.0,
            };
            let seen = tiles::seen(&shot.camera, size, 0.0, 20).into_iter();
            shot.ground = seen.filter(|t| t.z > 14 && t.source() == TILE).collect();
            shot.ground.sort();
            for tile in &shot.ground {
                if let Some(picture) = paint::draw(Part::Ground, &shapes, *tile, look) {
                    gpu.put_picture(*tile, &picture);
                }
            }
            let start = std::time::Instant::now();
            let picture = draw(&mut gpu, &mut handover, &shot);
            println!("the village, tilted by {pitch}: {:?}", start.elapsed());
            if let Some(folder) = &folder {
                std::fs::create_dir_all(folder).unwrap();
                let file = folder.join(format!("village-gpu-{pitch}.png"));
                std::fs::write(file, picture.to_png().unwrap()).unwrap();
            }
        }
    }

    #[test]
    fn what_the_compositor_can_use() {
        let read = |text: &str| {
            let mut commands = parse(text).unwrap().into_iter();
            let Some(Command::Response { props, .. }) = commands.next() else {
                panic!("it is an answer");
            };
            Formats::read(&props)
        };
        let formats = read(
            ".buffer-formats 0 pid=88 device=226:128 \
             formats=\"argb8888:0x1 xrgb8888:0x0,0x100000000000002 nv12:0x0\"",
        );
        assert_eq!(formats.pid, Some(88));
        assert_eq!(formats.device, Some((226, 128)));
        assert_eq!(formats.modifiers, [0, 0x100_0000_0000_0002]);
        assert_eq!(read(".buffer-formats 0 formats=\"\""), Formats::default());
        assert_eq!(
            read(".buffer-formats 0 error=unhandled"),
            Formats::default()
        );
    }
}
