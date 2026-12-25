//! Pictures in memory of the GPU, which are used where they are: `dmabuf`s.
//!
//! Such memory has no name that could be opened, so its descriptor is taken from the process
//! that has it. How pixels are arranged in it is up to the driver, which says so with a
//! number: the modifier.
//!
//! wgpu can only import what consists of a single piece and has no notion of memory that
//! belongs to someone else at times, so a part of this is done with Vulkan directly.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::sync::Arc;

use ash::vk;
use bevy::math::UVec2;
use bevy::render::render_resource::{TextureFormat, TextureView};
use bevy::render::renderer::{RenderAdapter, RenderDevice};
use bevy::utils::default;
use wgpu::CommandBuffer;
use wgpu::hal;
use wgpu::hal::api::Vulkan;

use super::format::Format;

/// A descriptor of another process: `/proc/<pid>/fd/<n>`.
///
/// It has to allow this if the system is strict (Yama), with `prctl(PR_SET_PTRACER)`.
fn take_descriptor(path: &str) -> io::Result<OwnedFd> {
    let parts: Option<(libc::pid_t, libc::c_int)> = path
        .strip_prefix("/proc/")
        .and_then(|p| p.split_once("/fd/"))
        .and_then(|(pid, fd)| Some((pid.parse().ok()?, fd.parse().ok()?)));
    let Some((pid, fd)) = parts else {
        return Err(io::Error::other("the path has to be /proc/<pid>/fd/<n>"));
    };
    let check = |result: libc::c_long| match result {
        0.. => Ok(result as libc::c_int),
        _ => Err(io::Error::last_os_error()),
    };
    // SAFETY: These only take numbers. The new descriptors belong to us alone.
    unsafe {
        let process = check(libc::syscall(libc::SYS_pidfd_open, pid, 0))?;
        let process = OwnedFd::from_raw_fd(process);
        let fd = check(libc::syscall(
            libc::SYS_pidfd_getfd,
            process.as_raw_fd(),
            fd,
            0,
        ))?;
        Ok(OwnedFd::from_raw_fd(fd))
    }
}

/// A part of the memory. There can be more of them than the format has planes, as some
/// drivers keep additional data.
#[derive(Debug, Clone)]
struct Piece {
    memory: Arc<OwnedFd>,
    /// The same number means the same memory.
    inode: u64,
    offset: u64,
    stride: u64,
}

#[derive(Debug, Clone)]
pub struct GpuMemory {
    pieces: Vec<Piece>,
    modifier: u64,
}

/// What makes two of them the same picture, if the size and format are, too.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    pieces: Vec<(u64, u64, u64)>,
    modifier: u64,
}

fn inode(fd: &OwnedFd) -> io::Result<u64> {
    // SAFETY: `fstat` fills in everything if it succeeds.
    unsafe {
        let mut stat: libc::stat = std::mem::zeroed();
        match libc::fstat(fd.as_raw_fd(), &mut stat) {
            0 => Ok(stat.st_ino),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

/// `123` or `0x7b`.
fn parse_modifier(modifier: &str) -> Option<u64> {
    match modifier.strip_prefix("0x") {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => modifier.parse().ok(),
    }
}

impl GpuMemory {
    /// `paths` has one for each piece, or one for all of them.
    pub fn open(
        paths: &str,
        offsets: &[u64],
        strides: &[u64],
        modifier: &str,
    ) -> Result<Self, String> {
        let modifier = parse_modifier(modifier).ok_or("bad modifier")?;
        if strides.is_empty() || (offsets.len() != strides.len() && offsets.len() > 1) {
            return Err("each piece needs an offset and a stride".into());
        }
        let mut memories = Vec::new();
        for path in paths.split(' ').filter(|p| !p.is_empty()) {
            let fd = take_descriptor(path).map_err(|e| format!("can't get {path}: {e}"))?;
            let inode = inode(&fd).map_err(|e| e.to_string())?;
            memories.push((Arc::new(fd), inode));
        }
        let mut pieces = Vec::new();
        for (i, stride) in strides.iter().enumerate() {
            let (memory, inode) = memories.get(i).or(memories.last()).ok_or("no memory")?;
            pieces.push(Piece {
                memory: memory.clone(),
                inode: *inode,
                offset: offsets.get(i).copied().unwrap_or(0),
                stride: *stride,
            });
        }
        Ok(Self { pieces, modifier })
    }

    fn key(&self) -> Key {
        let pieces = self.pieces.iter();
        Key {
            pieces: pieces.map(|p| (p.inode, p.offset, p.stride)).collect(),
            modifier: self.modifier,
        }
    }
}

fn vulkan_format(format: TextureFormat) -> Option<vk::Format> {
    Some(match format {
        TextureFormat::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
        TextureFormat::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
        TextureFormat::Rgb10a2Unorm => vk::Format::A2B10G10R10_UNORM_PACK32,
        TextureFormat::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
        TextureFormat::R8Unorm => vk::Format::R8_UNORM,
        TextureFormat::Rg8Unorm => vk::Format::R8G8_UNORM,
        TextureFormat::R16Unorm => vk::Format::R16_UNORM,
        TextureFormat::Rg16Unorm => vk::Format::R16G16_UNORM,
        _ => return None,
    })
}

/// One plane of a picture as a texture, which is the memory itself.
struct Plane {
    texture: wgpu::Texture,
    image: vk::Image,
}

/// A picture as textures. Nobody may write to it while the GPU reads them.
pub struct Import {
    key: Key,
    size: UVec2,
    format: Format,
    planes: Vec<Plane>,
    pub views: Vec<TextureView>,
}

impl Import {
    pub fn new(
        device: &RenderDevice,
        support: &Support,
        memory: &GpuMemory,
        format: Format,
        size: UVec2,
    ) -> Result<Self, String> {
        // Vulkan wouldn't have to notice.
        if !support.allows(&format, memory) {
            return Err("the GPU can't use this arrangement".into());
        }
        let planes = import(device.wgpu_device(), memory, &format, size)?;
        let views = planes.iter().map(|p| p.texture.create_view(&default()));
        Ok(Self {
            key: memory.key(),
            size,
            format,
            views: views.map(TextureView::from).collect(),
            planes,
        })
    }

    pub fn is_of(&self, memory: &GpuMemory, format: Format, size: UVec2) -> bool {
        self.is_like(format, size) && self.key == memory.key()
    }

    pub fn is_like(&self, format: Format, size: UVec2) -> bool {
        self.size == size && self.format == format
    }
}

fn import(
    device: &wgpu::Device,
    memory: &GpuMemory,
    format: &Format,
    size: UVec2,
) -> Result<Vec<Plane>, String> {
    if !device
        .features()
        .contains(wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF)
    {
        return Err("the driver can't import memory".into());
    }
    let planes = format.planes.iter().enumerate();
    planes
        .map(|(i, plane)| {
            let pieces = match format.planes.len() {
                1 => &memory.pieces[..],
                _ => match memory.pieces.get(i) {
                    Some(piece) if memory.pieces.len() == format.planes.len() => {
                        std::slice::from_ref(piece)
                    }
                    _ => return Err("the wrong number of planes".into()),
                },
            };
            let size = plane.size(size);
            import_plane(device, pieces, memory.modifier, plane.texture, size)
        })
        .collect()
}

fn import_plane(
    device: &wgpu::Device,
    pieces: &[Piece],
    modifier: u64,
    format: TextureFormat,
    size: UVec2,
) -> Result<Plane, String> {
    let [first, others @ ..] = pieces else {
        return Err("no memory".into());
    };
    if others.iter().any(|p| p.inode != first.inode) {
        return Err("planes in different memory aren't supported".into());
    }
    let raw_format = vulkan_format(format).ok_or("unknown format")?;
    // SAFETY: Only used to make something new.
    let hal_device = unsafe { device.as_hal::<Vulkan>() }.ok_or("not Vulkan")?;
    let raw = hal_device.raw_device();
    let fail = |what: &str| {
        let what = what.to_owned();
        move |e: vk::Result| format!("{what}: {e}")
    };

    let layouts: Vec<_> = pieces
        .iter()
        .map(|p| {
            vk::SubresourceLayout::default()
                .offset(p.offset)
                .row_pitch(p.stride)
        })
        .collect();
    let mut arrangement = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(modifier)
        .plane_layouts(&layouts);
    let mut external = vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(raw_format)
        .extent(vk::Extent3D {
            width: size.x,
            height: size.y,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::SAMPLED)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .push_next(&mut external)
        .push_next(&mut arrangement);
    // SAFETY: The arguments are valid for as long as the calls take. What is created is
    // destroyed if a later step fails, and belongs to the texture otherwise.
    let (image, texture) = unsafe {
        let image = raw
            .create_image(&info, None)
            .map_err(fail("can't use that arrangement"))?;
        let memory = match bind_memory(&hal_device, image, &first.memory) {
            Ok(memory) => memory,
            Err(e) => {
                raw.destroy_image(image, None);
                return Err(e);
            }
        };
        let description = hal::TextureDescriptor {
            label: Some("byo_buffer"),
            size: extent(size),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUses::RESOURCE,
            memory_flags: hal::MemoryFlags::empty(),
            view_formats: Vec::new(),
        };
        let memory = hal::vulkan::TextureMemory::Dedicated(memory);
        let texture = hal_device.texture_from_raw(image, &description, None, memory);
        (image, texture)
    };
    let description = wgpu::TextureDescriptor {
        label: Some("byo_buffer"),
        size: extent(size),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    };
    drop(hal_device);
    // SAFETY: It was made for this device just now. `hand_over` brings it into this state.
    let texture = unsafe {
        let state = wgpu::TextureUses::RESOURCE;
        device.create_texture_from_hal::<Vulkan>(texture, &description, state)
    };
    Ok(Plane { texture, image })
}

fn extent(size: UVec2) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: size.x,
        height: size.y,
        depth_or_array_layers: 1,
    }
}

/// # Safety
///
/// `image` has to be a new one of `device`, for memory of others.
unsafe fn bind_memory(
    device: &hal::vulkan::Device,
    image: vk::Image,
    memory: &OwnedFd,
) -> Result<vk::DeviceMemory, String> {
    let (raw, instance) = (device.raw_device(), device.shared_instance().raw_instance());
    let kind = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let functions = ash::khr::external_memory_fd::Device::new(instance, raw);
    // SAFETY: As promised by the caller. The driver owns the descriptor once the memory is
    // imported, and we close it otherwise.
    unsafe {
        let needs = raw.get_image_memory_requirements(image);
        // The client could say that there is more than it has.
        let size = libc::lseek(memory.as_raw_fd(), 0, libc::SEEK_END);
        if size < 0 || (size as u64) < needs.size {
            return Err(format!("the memory has {size} bytes, not {}", needs.size));
        }
        let mut usable = vk::MemoryFdPropertiesKHR::default();
        functions
            .get_memory_fd_properties(kind, memory.as_raw_fd(), &mut usable)
            .map_err(|e| format!("the GPU can't use this memory: {e}"))?;
        let types = needs.memory_type_bits & usable.memory_type_bits;
        if types == 0 {
            return Err("the GPU can't use this kind of memory".into());
        }
        let fd = memory.try_clone().map_err(|e| e.to_string())?.into_raw_fd();
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let mut import = vk::ImportMemoryFdInfoKHR::default()
            .handle_type(kind)
            .fd(fd);
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(types.trailing_zeros())
            .push_next(&mut import)
            .push_next(&mut dedicated);
        let memory = raw.allocate_memory(&info, None).map_err(|e| {
            libc::close(fd);
            format!("can't import the memory: {e}")
        })?;
        if let Err(e) = raw.bind_image_memory(image, memory, 0) {
            raw.free_memory(memory, None);
            return Err(format!("can't use the memory: {e}"));
        }
        Ok(memory)
    }
}

/// Commands that take over planes from other programs, or give them back.
pub fn hand_over(device: &RenderDevice, imports: &[&Import], to_us: bool) -> CommandBuffer {
    let device = device.wgpu_device();
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("byo_buffer"),
    });
    // SAFETY: Only images are used that `imports` keeps, and which nothing else uses in the
    // meantime. Nothing but this goes into the encoder.
    unsafe {
        let hal_device = device.as_hal::<Vulkan>().expect("they were made with it");
        let raw = hal_device.raw_device().clone();
        let us = hal_device.queue_family_index();
        drop(hal_device);
        let barriers: Vec<_> = imports
            .iter()
            .flat_map(|i| &i.planes)
            .map(|plane| {
                let barrier = vk::ImageMemoryBarrier::default()
                    .image(plane.image)
                    .subresource_range(vk::ImageSubresourceRange {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        base_mip_level: 0,
                        level_count: 1,
                        base_array_layer: 0,
                        layer_count: 1,
                    });
                let shown = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
                match to_us {
                    true => barrier
                        .src_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                        .dst_queue_family_index(us)
                        .old_layout(vk::ImageLayout::GENERAL)
                        .new_layout(shown)
                        .dst_access_mask(vk::AccessFlags::SHADER_READ),
                    false => barrier
                        .src_queue_family_index(us)
                        .dst_queue_family_index(vk::QUEUE_FAMILY_EXTERNAL)
                        .old_layout(shown)
                        .new_layout(vk::ImageLayout::GENERAL)
                        .src_access_mask(vk::AccessFlags::SHADER_READ),
                }
            })
            .collect();
        let shader = vk::PipelineStageFlags::FRAGMENT_SHADER;
        let (before, after) = match to_us {
            true => (vk::PipelineStageFlags::TOP_OF_PIPE, shader),
            false => (shader, vk::PipelineStageFlags::BOTTOM_OF_PIPE),
        };
        encoder.as_hal_mut::<Vulkan, _, _>(|encoder| {
            let commands = encoder.expect("it is of the same device").raw_handle();
            let flags = vk::DependencyFlags::empty();
            raw.cmd_pipeline_barrier(commands, before, after, flags, &[], &[], &barriers);
        });
    }
    encoder.finish()
}

/// What the GPU can import.
#[derive(Debug, Default)]
pub struct Support {
    /// The device file that programs should use, by its major and minor number.
    pub device: Option<(i64, i64)>,
    /// Formats with their modifiers, and how many pieces those need.
    formats: Vec<(&'static str, Vec<(u64, u32)>)>,
}

impl Support {
    pub fn of(device: &RenderDevice, adapter: &RenderAdapter) -> Self {
        let feature = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
        if !device.features().contains(feature) {
            return Self::default();
        }
        // SAFETY: It is only asked about what it can do.
        let Some(adapter) = (unsafe { adapter.as_hal::<Vulkan>() }) else {
            return Self::default();
        };
        let instance = adapter.shared_instance().raw_instance();
        let physical = adapter.raw_physical_device();
        let formats = Format::NAMES.iter().filter_map(|name| {
            let format = Format::parse(name)?;
            if format.is_rare() && !device.features().contains(super::RARE_FORMATS) {
                return None;
            }
            let modifiers = modifiers_of(instance, physical, &format);
            (!modifiers.is_empty()).then_some((*name, modifiers))
        });
        Self {
            device: device_file(instance, physical),
            formats: formats.collect(),
        }
    }

    fn allows(&self, format: &Format, memory: &GpuMemory) -> bool {
        // Each plane of a video is a picture for itself.
        let pieces = match format.planes.len() {
            1 => memory.pieces.len(),
            _ => 1,
        };
        let mut formats = self.formats.iter();
        let known = formats.find(|(name, _)| Format::parse(name).as_ref() == Some(format));
        known.is_some_and(|(_, m)| m.contains(&(memory.modifier, pieces as u32)))
    }

    /// `argb8888:0x0,0x100000000000001 nv12:0x0`
    pub fn list(&self) -> String {
        let formats = self.formats.iter().map(|(name, modifiers)| {
            let modifiers: Vec<_> = modifiers.iter().map(|(m, _)| format!("{m:#x}")).collect();
            format!("{name}:{}", modifiers.join(","))
        });
        formats.collect::<Vec<_>>().join(" ")
    }
}

fn device_file(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Option<(i64, i64)> {
    // SAFETY: The device is one of the instance. The structure is only used if the
    // extension that it is from is there.
    unsafe {
        let extensions = instance.enumerate_device_extension_properties(physical);
        let name = ash::ext::physical_device_drm::NAME;
        let mut extensions = extensions.ok()?.into_iter();
        if !extensions.any(|e| e.extension_name_as_c_str() == Ok(name)) {
            return None;
        }
        let mut files = vk::PhysicalDeviceDrmPropertiesEXT::default();
        let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut files);
        instance.get_physical_device_properties2(physical, &mut properties);
        if files.has_render != 0 {
            Some((files.render_major, files.render_minor))
        } else {
            (files.has_primary != 0).then_some((files.primary_major, files.primary_minor))
        }
    }
}

fn modifiers_of(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: &Format,
) -> Vec<(u64, u32)> {
    let mut common: Option<Vec<(u64, u32)>> = None;
    for plane in format.planes {
        let Some(plane_format) = vulkan_format(plane.texture) else {
            return Vec::new();
        };
        // Each plane of a video is a picture for itself, which only works if that needs
        // nothing else.
        let is_single = format.planes.len() > 1;
        let modifiers = plane_modifiers(instance, physical, plane_format, is_single);
        common = Some(match common {
            Some(mut common) => {
                common.retain(|m| modifiers.contains(m));
                common
            }
            None => modifiers,
        });
    }
    common.unwrap_or_default()
}

fn plane_modifiers(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: vk::Format,
    is_single: bool,
) -> Vec<(u64, u32)> {
    let list = |modifiers: Option<&mut [vk::DrmFormatModifierPropertiesEXT]>| {
        let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
        if let Some(modifiers) = modifiers {
            list = list.drm_format_modifier_properties(modifiers);
        }
        let mut properties = vk::FormatProperties2::default().push_next(&mut list);
        // SAFETY: Everything that it points to is there until it returns.
        unsafe {
            instance.get_physical_device_format_properties2(physical, format, &mut properties)
        };
        list.drm_format_modifier_count as usize
    };
    let mut modifiers = vec![vk::DrmFormatModifierPropertiesEXT::default(); list(None)];
    let count = list(Some(&mut modifiers));
    modifiers.truncate(count);
    let needed =
        vk::FormatFeatureFlags::SAMPLED_IMAGE | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR;
    modifiers
        .iter()
        .filter(|m| m.drm_format_modifier_tiling_features.contains(needed))
        .filter(|m| !is_single || m.drm_format_modifier_plane_count == 1)
        .map(|m| (m.drm_format_modifier, m.drm_format_modifier_plane_count))
        .filter(|(m, _)| can_import(instance, physical, format, *m))
        .collect()
}

fn can_import(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: vk::Format,
    modifier: u64,
) -> bool {
    let mut arrangement = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
        .drm_format_modifier(modifier)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(format)
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::SAMPLED)
        .push_next(&mut external)
        .push_next(&mut arrangement);
    let mut answer = vk::ExternalImageFormatProperties::default();
    let mut properties = vk::ImageFormatProperties2::default().push_next(&mut answer);
    // SAFETY: Everything that they point to is there until it returns.
    let result = unsafe {
        instance.get_physical_device_image_format_properties2(physical, &info, &mut properties)
    };
    let features = answer.external_memory_properties.external_memory_features;
    result.is_ok() && features.contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn descriptors_of_others() {
        let mut file = std::fs::File::from(memory(b""));
        file.write_all(b"hello").unwrap();
        let path = format!("/proc/{}/fd/{}", std::process::id(), file.as_raw_fd());
        let open = |modifier| GpuMemory::open(&path, &[0, 640], &[64, 32], modifier);
        let memory = open("0x10").unwrap();
        assert_eq!(memory.modifier, 16);
        assert_eq!(memory.pieces[1].offset, 640);
        assert_eq!(memory.key(), open("16").unwrap().key());
        assert!(open("tiled").is_err());
        assert!(GpuMemory::open("/etc/passwd", &[0], &[64], "0").is_err());
    }

    fn memory(content: &[u8]) -> OwnedFd {
        // SAFETY: The name is a valid string, and nobody else has the descriptor.
        let fd = unsafe {
            let fd = libc::memfd_create(c"test".as_ptr(), 0);
            assert!(fd >= 0);
            OwnedFd::from_raw_fd(fd)
        };
        let mut file = std::fs::File::from(fd);
        file.write_all(content).unwrap();
        file.into()
    }
}
