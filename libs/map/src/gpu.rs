//! Draws the map with the GPU: the pictures of tiles on the ground, houses from their meshes, and the route.
//!
//! Pictures and meshes only go to the GPU once. While the map moves, a few numbers change for each tile. See
//! `map.wgsl` for what it does with them.

use std::collections::HashMap;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use byo_kit::icons::Picture;
use wgpu::util::{BufferInitDescriptor, DeviceExt as _};

use crate::drawings::Drawing;
use crate::geo::{Camera, Point, SIDE, eye};
use crate::mesh::{self, Mesh};
use crate::mvt::{EXTENT, Shape};
use crate::solid::{self, LINE, SHADOW, SLANT, SMALL};
use crate::style::{self, Ink, SHADOWS, Theme};
use crate::tiles::Tile;

type At = (f64, f64);

/// In memory, it is blue, green, red and alpha, as `buffer` objects want it.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
const DEEP: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const MASK: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
/// Edges are smooth, as each pixel is the average of so many points.
const SAMPLES: u32 = 4;
/// The numbers of each tile start so many bytes after those of the last one, as GPUs want it.
const APART: u64 = 256;
/// What `map.wgsl` reads for all of the map, and for a tile
const VIEW: usize = 128;
const PLACE: usize = 80;
/// A route is counted from its start, in this part of the world, as small numbers are more exact.
const FINE: f64 = (1_u64 << 24) as f64;
/// Finding the triangles of areas with more corners takes too long, so these only have a line.
const MOST_CORNERS: usize = 4000;
/// How much larger tiles are if there could be gaps between them, in pixels
const MORE: f64 = 0.3;

/// Everything that a picture depends on
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub camera: Camera,
    /// How large the window is, and how many pixels of the screen one is
    pub size: At,
    pub scale: f64,
    pub theme: Theme,
    pub accent: [u8; 3],
    /// Whether houses are higher than the ground
    pub has_heights: bool,
    /// All roofs are moved the same way when one looks from above, so that nothing moves by itself.
    pub is_slanted: bool,
    /// The tiles whose pictures are on the ground, with the larger ones first
    pub ground: Vec<Tile>,
    /// Those whose houses can be seen
    pub walls: Vec<Tile>,
    /// It is another one after what is in tiles, or the route, has changed.
    pub version: u64,
}

impl Shot {
    /// How large the picture is
    pub fn pixels(&self) -> (u32, u32) {
        let along = |size: f64| (size * self.scale).round().clamp(1.0, 8192.0) as u32;
        (along(self.size.0), along(self.size.1))
    }

    fn matrix(&self) -> [[f64; 4]; 4] {
        let mut matrix = self.camera.matrix(self.size);
        if self.is_slanted && self.camera.pitch == 0.0 {
            // What is higher is further up, and in front of the rest, but not larger.
            let deep = matrix[2][2];
            let up = f64::from(SLANT) * 2.0 / self.size.1;
            matrix[2] = [0.0, up, deep, 0.0];
        }
        matrix
    }

    /// The numbers for something whose place is counted in units, from a point of the world
    fn place(&self, start: Point, unit: f64, more: f64) -> Vec<u8> {
        let scale = self.camera.scale();
        let mut x = (start.x - self.camera.x) * scale;
        let mut y = (start.y - self.camera.y) * scale;
        if self.camera.is_flat() && self.camera.zoom.fract() == 0.0 {
            // Then pictures can be shown pixel by pixel.
            let exact = |at: f64, place: f64, size: f64| {
                let world = size / 2.0 - place * scale;
                at + (world * self.scale).round() / self.scale - world
            };
            x = exact(x, self.camera.x, self.size.0);
            y = exact(y, self.camera.y, self.size.1);
        }
        let [right, down, up, middle] = self.matrix();
        let columns = [
            right.map(|n| n * unit),
            down.map(|n| n * unit),
            up,
            std::array::from_fn(|i| right[i] * x + down[i] * y + middle[i]),
        ];
        let rest = [unit, more, f64::from(SHADOW), 0.0];
        bytes(columns.into_iter().flatten().chain(rest))
    }

    fn tile(&self, tile: Tile) -> Vec<u8> {
        let count = f64::from(tile.z).exp2();
        let start = Point {
            x: tile.x as f64 / count,
            y: tile.y as f64 / count,
        };
        let side = self.camera.scale() / count;
        // At this size, each pixel of a tile is one of the screen.
        let is_exact = self.camera.is_flat() && side == SIDE;
        let more = if is_exact { 0.0 } else { MORE / side };
        self.place(start, side / EXTENT, more)
    }

    fn view(&self) -> Vec<u8> {
        let theme = self.theme;
        let color = |[r, g, b]: [u8; 3]| [r, g, b, 255].map(|c| f64::from(c) / 255.0);
        let share = style::at(style::HOUSES, self.camera.zoom as f32);
        let colors = [
            theme.mix(Ink::Ground, Ink::House, share),
            theme.mix(Ink::Ground, Ink::HouseEdge, share),
            theme.color(Ink::LitWall),
            theme.color(Ink::DarkWall),
            theme.color(Ink::Ground),
            self.accent,
        ];
        let eye = eye(self.size);
        let growth = match self.has_heights {
            true => solid::growth(self.camera.zoom),
            false => 0.0,
        };
        let meter = growth / self.camera.meters() / eye;
        let start = [self.size.0 / 2.0, self.size.1 / 2.0, eye, meter];
        let shade = f64::from(SHADOWS[usize::from(theme.is_dark)]);
        let end = [shade, 1.0 / self.scale, LINE, SMALL];
        let colors = colors.into_iter().flat_map(color);
        bytes(start.into_iter().chain(colors).chain(end))
    }
}

fn bytes(numbers: impl Iterator<Item = f64>) -> Vec<u8> {
    numbers.flat_map(|n| (n as f32).to_le_bytes()).collect()
}

/// What waits in wgpu is there at once, except on the web.
fn wait<T>(future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    loop {
        match future.as_mut().poll(&mut context) {
            Poll::Ready(result) => return result,
            Poll::Pending => std::thread::yield_now(),
        }
    }
}

/// The first error that wgpu has told us about
type Wrong = Arc<Mutex<Option<String>>>;

struct Houses {
    corners: wgpu::Buffer,
    triangles: wgpu::Buffer,
    sides: wgpu::Buffer,
    /// How many numbers and walls there are
    count: u32,
    walls: u32,
}

/// A line or an area of an app
struct Drawn {
    start: Point,
    /// What is filled, and the line around it or only a line, with how many points and parts there are
    fill: Option<(wgpu::Buffer, u32)>,
    line: Option<(wgpu::Buffer, u32)>,
}

struct Route {
    start: Point,
    parts: wgpu::Buffer,
    count: u32,
}

/// What it draws into, which is as large as the window
struct Targets {
    size: (u32, u32),
    /// With several points for each pixel, and what those become
    colors: wgpu::TextureView,
    deep: wgpu::TextureView,
    picture: wgpu::Texture,
    picture_view: wgpu::TextureView,
    /// Where shadows are
    mask: wgpu::TextureView,
    mask_group: wgpu::BindGroup,
}

#[derive(Clone)]
struct Pipelines {
    ground: wgpu::RenderPipeline,
    shadows: wgpu::RenderPipeline,
    roofs: wgpu::RenderPipeline,
    walls: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    route: wgpu::RenderPipeline,
    fills: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    roof_shadows: wgpu::RenderPipeline,
    wall_shadows: wgpu::RenderPipeline,
}

/// The numbers of all tiles in a picture
struct Places {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    count: u64,
}

/// The GPU, and how it draws maps. All maps of a program have the same one.
#[derive(Clone)]
pub struct Device {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    wrong: Wrong,
    numbers: wgpu::BindGroupLayout,
    pictures: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    pipelines: Pipelines,
}

/// Where the maps of a program have it from. It is prepared as soon as the first one needs it.
#[derive(Clone, Default)]
pub struct Devices(Arc<Mutex<Option<Device>>>);

impl Devices {
    /// Whether it is the usual one or not, some systems only have software for this, which is slower than what we do
    /// ourselves.
    pub fn get(
        &self,
        allows_software: bool,
        is_wanted: impl Fn(&wgpu::Adapter) -> bool,
    ) -> Result<Device, String> {
        // A driver may have panicked with it.
        let mut known = self.0.lock().unwrap_or_else(|e| e.into_inner());
        // One that has failed stays like that, but the next one may work.
        if let Some(device) = known.as_ref().filter(|d| d.check().is_ok()) {
            return Ok(device.clone());
        }
        *known = None;
        let device = Device::new(allows_software, is_wanted)?;
        *known = Some(device.clone());
        Ok(device)
    }
}

/// What one map has on it
pub struct Gpu {
    shared: Device,
    view: wgpu::Buffer,
    places: Places,
    targets: Option<Targets>,
    ground: HashMap<Tile, wgpu::BindGroup>,
    houses: HashMap<Tile, Houses>,
    route: Option<Route>,
    drawings: Vec<Drawn>,
}

impl std::ops::Deref for Gpu {
    type Target = Device;

    fn deref(&self) -> &Device {
        &self.shared
    }
}

fn is_software(adapter: &wgpu::Adapter) -> bool {
    adapter.get_info().device_type == wgpu::DeviceType::Cpu
}

/// `is_wanted` says whether it is the one that the compositor has, as only then can they share pictures.
fn choose(
    allows_software: bool,
    is_wanted: impl Fn(&wgpu::Adapter) -> bool,
) -> Result<wgpu::Adapter, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN | wgpu::Backends::METAL,
        flags: wgpu::InstanceFlags::empty(),
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let mut adapters = wait(instance.enumerate_adapters(wgpu::Backends::all()));
    adapters.retain(|a| allows_software || !is_software(a));
    // Otherwise, one that needs less power is good enough for a map.
    adapters.sort_by_key(|adapter| {
        let kind = match adapter.get_info().device_type {
            wgpu::DeviceType::IntegratedGpu => 0,
            wgpu::DeviceType::DiscreteGpu => 1,
            wgpu::DeviceType::Cpu => 3,
            _ => 2,
        };
        (!is_wanted(adapter), kind)
    });
    let found = adapters.into_iter().next();
    found.ok_or_else(|| "there is no GPU that can be used".into())
}

fn texture(
    device: &wgpu::Device,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
    samples: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent((width, height)),
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub fn extent((width, height): (u32, u32)) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn whole(texture: &wgpu::Texture) -> wgpu::TextureView {
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

fn picture_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// Half as large, for tiles that are far away
fn smaller(rgba: &[u8], (width, height): (u32, u32)) -> (Vec<u8>, (u32, u32)) {
    let (wide, high) = ((width / 2).max(1), (height / 2).max(1));
    let mut half = Vec::with_capacity((wide * high * 4) as usize);
    let row = |y: u32| &rgba[(y.min(height - 1) * width * 4) as usize..][..(width * 4) as usize];
    for y in 0..high {
        let rows = [row(y * 2), row(y * 2 + 1)];
        for x in 0..wide {
            let columns = [x * 2, (x * 2 + 1).min(width - 1)].map(|x| (x * 4) as usize);
            for part in 0..4 {
                let all = rows.iter().flat_map(|row| columns.map(|x| row[x + part]));
                let sum: u32 = all.map(u32::from).sum();
                half.push(((sum + 2) / 4) as u8);
            }
        }
    }
    (half, (wide, high))
}

/// How a pipeline is different from the others
struct Kind<'a> {
    vertex: &'static str,
    fragment: &'static str,
    layout: &'a wgpu::PipelineLayout,
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    topology: wgpu::PrimitiveTopology,
    format: wgpu::TextureFormat,
    /// What is behind something else isn't drawn. The rest is only on top of what is there.
    is_solid: bool,
    is_blended: bool,
}

fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    kind: &Kind,
) -> wgpu::RenderPipeline {
    // Shadows are drawn without depth, into a picture with one point for each pixel.
    let is_mask = kind.format == MASK;
    let compare = match kind.is_solid {
        true => wgpu::CompareFunction::LessEqual,
        false => wgpu::CompareFunction::Always,
    };
    let depth = wgpu::DepthStencilState {
        format: DEEP,
        depth_write_enabled: Some(kind.is_solid),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    };
    let blend = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(kind.vertex),
        layout: Some(kind.layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(kind.vertex),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: kind.buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology: kind.topology,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: (!is_mask).then_some(depth),
        multisample: wgpu::MultisampleState {
            count: if is_mask { 1 } else { SAMPLES },
            ..wgpu::MultisampleState::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(kind.fragment),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: kind.format,
                blend: kind.is_blended.then_some(blend),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        numbers: &wgpu::BindGroupLayout,
        pictures: &wgpu::BindGroupLayout,
    ) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("map"),
            source: wgpu::ShaderSource::Wgsl(include_str!("map.wgsl").into()),
        });
        let layout = |groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let with_picture = layout(&[Some(numbers), Some(pictures)]);
        let without = layout(&[Some(numbers)]);
        let corner = wgpu::vertex_attr_array![0 => Sint16x4];
        let corners = [Some(wgpu::VertexBufferLayout {
            array_stride: mesh::CORNER,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &corner,
        })];
        let side = wgpu::vertex_attr_array![0 => Sint16x4, 1 => Sint16x4];
        let sides = [Some(wgpu::VertexBufferLayout {
            array_stride: mesh::SIDE,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &side,
        })];
        let part = wgpu::vertex_attr_array![0 => Float32x4];
        let parts = [Some(wgpu::VertexBufferLayout {
            array_stride: 16,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &part,
        })];
        let filled = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4];
        let filled = [Some(wgpu::VertexBufferLayout {
            array_stride: 24,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &filled,
        })];
        let drawn = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4];
        let drawn = [Some(wgpu::VertexBufferLayout {
            array_stride: 48,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &drawn,
        })];
        let strip = wgpu::PrimitiveTopology::TriangleStrip;
        let base = |vertex, fragment| Kind {
            vertex,
            fragment,
            layout: &without,
            buffers: &sides,
            topology: strip,
            format: FORMAT,
            is_solid: false,
            is_blended: false,
        };
        let new = |kind: Kind| pipeline(device, &module, &kind);
        let list = wgpu::PrimitiveTopology::TriangleList;
        Self {
            ground: new(Kind {
                layout: &with_picture,
                buffers: &[],
                ..base("ground", "paint_ground")
            }),
            shadows: new(Kind {
                layout: &with_picture,
                buffers: &[],
                topology: list,
                is_blended: true,
                ..base("screen", "paint_shadows")
            }),
            roofs: new(Kind {
                buffers: &corners,
                topology: list,
                is_solid: true,
                ..base("roof", "paint_solid")
            }),
            walls: new(Kind {
                is_solid: true,
                ..base("wall", "paint_solid")
            }),
            edges: new(Kind {
                is_solid: true,
                ..base("edge", "paint_solid")
            }),
            route: new(Kind {
                buffers: &parts,
                is_blended: true,
                ..base("route", "paint_route")
            }),
            fills: new(Kind {
                buffers: &filled,
                topology: list,
                is_blended: true,
                ..base("fill", "paint_fill")
            }),
            lines: new(Kind {
                buffers: &drawn,
                is_blended: true,
                ..base("line", "paint_line")
            }),
            roof_shadows: new(Kind {
                buffers: &corners,
                topology: list,
                format: MASK,
                ..base("roof_shadow", "paint_shadow")
            }),
            wall_shadows: new(Kind {
                format: MASK,
                ..base("wall_shadow", "paint_shadow")
            }),
        }
    }
}

impl Places {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        view: &wgpu::Buffer,
        count: u64,
    ) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: count * APART,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: view.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(PLACE as u64),
                    }),
                },
            ],
        });
        Self {
            buffer,
            group,
            count,
        }
    }
}

impl Device {
    fn new(
        allows_software: bool,
        is_wanted: impl Fn(&wgpu::Adapter) -> bool,
    ) -> Result<Self, String> {
        let adapter = choose(allows_software, is_wanted)?;
        let info = adapter.get_info();
        tracing::info!("the map is drawn by {} ({:?})", info.name, info.backend);
        let sharing = wgpu::Features::VULKAN_EXTERNAL_MEMORY_DMA_BUF;
        let (device, queue) = wait(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: adapter.features() & sharing,
            required_limits: adapter.limits(),
            ..wgpu::DeviceDescriptor::default()
        }))
        .map_err(|e| e.to_string())?;
        let wrong = Wrong::default();
        let first = |wrong: &Wrong, error: String| {
            let mut wrong = wrong.lock().expect("nobody panics with it");
            wrong.get_or_insert(error);
        };
        let own = wrong.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| first(&own, e.to_string())));
        let own = wrong.clone();
        device.set_device_lost_callback(move |_, reason| first(&own, reason));

        let buffer = |binding, has_dynamic_offset, size| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset,
                min_binding_size: wgpu::BufferSize::new(size as u64),
            },
            count: None,
        };
        let numbers = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[buffer(0, false, VIEW), buffer(1, true, PLACE)],
        });
        let kinds = [
            wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ];
        let mut binding = 0;
        let entries = kinds.map(|ty| {
            binding += 1;
            wgpu::BindGroupLayoutEntry {
                binding: binding - 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty,
                count: None,
            }
        });
        let pictures = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &entries,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // So that a tilted map is sharp, too
            anisotropy_clamp: 8,
            ..wgpu::SamplerDescriptor::default()
        });
        let device = Self {
            pipelines: Pipelines::new(&device, &numbers, &pictures),
            adapter,
            device,
            queue,
            wrong,
            numbers,
            pictures,
            sampler,
        };
        device.check()?;
        Ok(device)
    }

    /// Whether something went wrong until now, for any of the maps
    pub fn check(&self) -> Result<(), String> {
        let wrong = self.wrong.lock().expect("nobody panics with it");
        wrong.clone().map_or(Ok(()), Err)
    }

    fn data(&self, data: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
        self.device.create_buffer_init(&BufferInitDescriptor {
            label: None,
            contents: data,
            usage,
        })
    }
}

impl Gpu {
    pub fn new(shared: Device) -> Result<Self, String> {
        let view = shared.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: VIEW as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let gpu = Self {
            places: Places::new(&shared.device, &shared.numbers, &view, 64),
            shared,
            view,
            targets: None,
            ground: HashMap::new(),
            houses: HashMap::new(),
            route: None,
            drawings: Vec::new(),
        };
        gpu.check()?;
        Ok(gpu)
    }

    pub fn put_picture(&mut self, tile: Tile, picture: &Picture) {
        let size = (picture.width, picture.height);
        let whole_size = u64::from(size.0) * u64::from(size.1) * 4;
        if whole_size == 0 || picture.rgba.len() as u64 != whole_size {
            return;
        }
        let levels = size.0.min(size.1).ilog2() + 1;
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: extent(size),
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let write = |level: u32, rgba: &[u8], size: (u32, u32)| {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size.0 * 4),
                    rows_per_image: None,
                },
                extent(size),
            );
        };
        write(0, &picture.rgba, size);
        let mut last: Option<(Vec<u8>, (u32, u32))> = None;
        for level in 1..levels {
            let next = match &last {
                Some((rgba, size)) => smaller(rgba, *size),
                None => smaller(&picture.rgba, size),
            };
            write(level, &next.0, next.1);
            last = Some(next);
        }
        let view = whole(&texture);
        let group = picture_group(&self.device, &self.pictures, &view, &self.sampler);
        self.ground.insert(tile, group);
    }

    pub fn put_houses(&mut self, tile: Tile, mesh: &Mesh) {
        if mesh.triangles.is_empty() || mesh.sides.is_empty() {
            self.houses.remove(&tile);
            return;
        }
        let small = |numbers: &mut dyn Iterator<Item = i16>| -> Vec<u8> {
            numbers.flat_map(i16::to_le_bytes).collect()
        };
        let corners = small(&mut mesh.corners.iter().flatten().copied());
        let sides = small(&mut mesh.sides.iter().flatten().copied());
        let triangles = mesh.triangles.iter().flatten().copied();
        let triangles: Vec<u8> = triangles.flat_map(u32::to_le_bytes).collect();
        let houses = Houses {
            corners: self.data(&corners, wgpu::BufferUsages::VERTEX),
            triangles: self.data(&triangles, wgpu::BufferUsages::INDEX),
            sides: self.data(&sides, wgpu::BufferUsages::VERTEX),
            count: mesh.triangles.len() as u32 * 3,
            walls: mesh.sides.len() as u32,
        };
        self.houses.insert(tile, houses);
    }

    pub fn put_route(&mut self, line: &[Point]) {
        self.route = line.first().filter(|_| line.len() > 1).map(|start| {
            let at = |p: &Point| [(p.x - start.x) * FINE, (p.y - start.y) * FINE];
            let parts = line.windows(2);
            let parts = parts.flat_map(|p| [at(&p[0]), at(&p[1])]).flatten();
            Route {
                start: *start,
                parts: self.data(&bytes(parts), wgpu::BufferUsages::VERTEX),
                count: line.len() as u32 - 1,
            }
        });
    }

    /// Lines and areas of an app, the first ones below the others
    pub fn put_drawings(&mut self, all: &[Drawing]) {
        let drawn = all.iter().filter_map(|d| self.drawn(d));
        self.drawings = drawn.collect();
    }

    fn drawn(&self, drawing: &Drawing) -> Option<Drawn> {
        let start = *drawing.points.first()?;
        let at = |p: &Point| [(p.x - start.x) * FINE, (p.y - start.y) * FINE];
        let [r, g, b] = drawing.color.map(|c| f64::from(c) / 255.0);
        let fill = drawing.fill.and_then(|share| {
            let share = f64::from(share.clamp(0.0, 1.0));
            let color = [r * share, g * share, b * share, share];
            let corners = filled(&drawing.points);
            let count = corners.len() as u32;
            let numbers = corners.iter().flat_map(|p| at(p).into_iter().chain(color));
            let data = bytes(numbers);
            (count > 0).then(|| (self.data(&data, wgpu::BufferUsages::VERTEX), count))
        });
        let mut points = drawing.points.clone();
        points.extend(drawing.fill.map(|_| start));
        let has_line = drawing.width > 0.0 && points.len() > 1;
        let line = has_line.then(|| {
            let mut way = 0.0;
            let dash = if drawing.is_dashed { 1.0 } else { 0.0 };
            let parts = points.windows(2).flat_map(|p| {
                let (from, to) = (at(&p[0]), at(&p[1]));
                let style = [drawing.width / 2.0, dash, way, 0.0];
                way += (to[0] - from[0]).hypot(to[1] - from[1]);
                let ends = from.into_iter().chain(to);
                ends.chain([r, g, b, 1.0]).chain(style)
            });
            let data = bytes(parts);
            let count = points.len() as u32 - 1;
            (self.data(&data, wgpu::BufferUsages::VERTEX), count)
        });
        Some(Drawn { start, fill, line })
    }

    pub fn forget_picture(&mut self, tile: Tile) {
        self.ground.remove(&tile);
    }

    pub fn forget_houses(&mut self, tile: Tile) {
        self.houses.remove(&tile);
    }

    pub fn clear(&mut self) {
        self.ground.clear();
        self.houses.clear();
    }

    fn make_targets(&mut self, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        use wgpu::TextureUsages as Usage;
        let device = &self.device;
        let target = Usage::RENDER_ATTACHMENT;
        let picture = texture(device, size, FORMAT, 1, target | Usage::COPY_SRC);
        let half = (size.0.div_ceil(2), size.1.div_ceil(2));
        let mask = texture(device, half, MASK, 1, target | Usage::TEXTURE_BINDING);
        let mask = whole(&mask);
        self.targets = Some(Targets {
            size,
            colors: whole(&texture(device, size, FORMAT, SAMPLES, target)),
            deep: whole(&texture(device, size, DEEP, SAMPLES, target)),
            picture_view: whole(&picture),
            picture,
            mask_group: picture_group(device, &self.pictures, &mask, &self.sampler),
            mask,
        });
    }

    /// Returns the commands that draw it, and into what.
    pub fn draw(&mut self, shot: &Shot) -> (wgpu::CommandEncoder, wgpu::Texture) {
        self.make_targets(shot.pixels());
        // First come the numbers of the ground, then those of houses, and at last that of the route.
        let mut numbers = Vec::new();
        let add = |numbers: &mut Vec<u8>, place: Vec<u8>| {
            let at = numbers.len() as u32;
            numbers.extend(place);
            numbers.resize(at as usize + APART as usize, 0);
            at
        };
        let ground = shot.ground.iter().filter_map(|tile| {
            let group = self.ground.get(&tile.wrapped())?;
            Some((add(&mut numbers, shot.tile(*tile)), group))
        });
        let ground: Vec<_> = ground.collect();
        let houses = shot.walls.iter().filter_map(|tile| {
            let houses = self.houses.get(&tile.wrapped())?;
            Some((add(&mut numbers, shot.tile(*tile)), houses))
        });
        let houses: Vec<_> = houses.collect();
        let route = self.route.as_ref().map(|route| {
            // The copy of the world that is the closest
            let x = route.start.x + (shot.camera.x - route.start.x).round();
            let start = Point { x, ..route.start };
            let place = shot.place(start, shot.camera.scale() / FINE, 0.0);
            (add(&mut numbers, place), route)
        });
        let drawings = self.drawings.iter().map(|drawn| {
            let x = drawn.start.x + (shot.camera.x - drawn.start.x).round();
            let start = Point { x, ..drawn.start };
            let place = shot.place(start, shot.camera.scale() / FINE, 0.0);
            (add(&mut numbers, place), drawn)
        });
        let drawings: Vec<_> = drawings.collect();
        let count = numbers.len() as u64 / APART;
        if count > self.places.count {
            let count = count.next_power_of_two();
            self.places = Places::new(&self.device, &self.numbers, &self.view, count);
        }
        self.queue.write_buffer(&self.view, 0, &shot.view());
        if !numbers.is_empty() {
            self.queue.write_buffer(&self.places.buffer, 0, &numbers);
        }

        let targets = self.targets.as_ref().expect("they were just made");
        let places = &self.places.group;
        let pipelines = &self.pipelines;
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let has_shadows = shot.has_heights && !houses.is_empty();
        if has_shadows {
            let mut pass = begin(&mut encoder, &targets.mask, None, wgpu::Color::BLACK);
            draw_roofs(&mut pass, &pipelines.roof_shadows, places, &houses);
            draw_sides(&mut pass, &pipelines.wall_shadows, places, &houses);
        }
        let [r, g, b] = shot.theme.color(Ink::Ground).map(|c| f64::from(c) / 255.0);
        let empty = wgpu::Color { r, g, b, a: 1.0 };
        {
            let mut pass = begin(&mut encoder, &targets.colors, Some(targets), empty);
            pass.set_pipeline(&pipelines.ground);
            for (at, picture) in &ground {
                pass.set_bind_group(0, places, &[*at]);
                pass.set_bind_group(1, *picture, &[]);
                pass.draw(0..4, 0..1);
            }
            if has_shadows {
                pass.set_pipeline(&pipelines.shadows);
                pass.set_bind_group(0, places, &[0]);
                pass.set_bind_group(1, &targets.mask_group, &[]);
                pass.draw(0..3, 0..1);
            }
            // Houses are in front of areas, but not of lines.
            for (at, drawn) in &drawings {
                if let Some((corners, count)) = &drawn.fill {
                    pass.set_pipeline(&pipelines.fills);
                    pass.set_bind_group(0, places, &[*at]);
                    pass.set_vertex_buffer(0, corners.slice(..));
                    pass.draw(0..*count, 0..1);
                }
            }
            draw_roofs(&mut pass, &pipelines.roofs, places, &houses);
            draw_sides(&mut pass, &pipelines.walls, places, &houses);
            draw_sides(&mut pass, &pipelines.edges, places, &houses);
            if let Some((at, route)) = route {
                pass.set_pipeline(&pipelines.route);
                pass.set_bind_group(0, places, &[at]);
                pass.set_vertex_buffer(0, route.parts.slice(..));
                pass.draw(0..4, 0..route.count);
            }
            for (at, drawn) in &drawings {
                if let Some((parts, count)) = &drawn.line {
                    pass.set_pipeline(&pipelines.lines);
                    pass.set_bind_group(0, places, &[*at]);
                    pass.set_vertex_buffer(0, parts.slice(..));
                    pass.draw(0..4, 0..*count);
                }
            }
        }
        (encoder, targets.picture.clone())
    }
}

/// The corners of the triangles of an area
fn filled(points: &[Point]) -> Vec<Point> {
    // They are found with small whole numbers, which is exact enough for what is below a line.
    let sides = |of: fn(&Point) -> f64| {
        let all = points.iter().map(of);
        let least = all.clone().fold(f64::MAX, f64::min);
        (least, all.fold(f64::MIN, f64::max) - least)
    };
    let (x, y) = (sides(|p| p.x), sides(|p| p.y));
    let side = x.1.max(y.1);
    if side <= 0.0 || points.len() > MOST_CORNERS {
        return Vec::new();
    }
    let small = |at: f64, least: f64| ((at - least) / side * 30000.0).round() as i16;
    let ring = points.iter().map(|p| [small(p.x, x.0), small(p.y, y.0)]);
    let ring: Vec<[i16; 2]> = ring.collect();
    let triangles = mesh::triangles(&Shape::of(&[&ring]));
    let corners = triangles.into_iter().flatten();
    corners.map(|i| points[i as usize]).collect()
}

/// `targets` has where the depth is, and what the points become, if there are several for each pixel.
fn begin<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    targets: Option<&Targets>,
    empty: wgpu::Color,
) -> wgpu::RenderPass<'a> {
    let store = match targets {
        Some(_) => wgpu::StoreOp::Discard,
        None => wgpu::StoreOp::Store,
    };
    let depth = targets.map(|t| wgpu::RenderPassDepthStencilAttachment {
        view: &t.deep,
        depth_ops: Some(wgpu::Operations {
            load: wgpu::LoadOp::Clear(1.0),
            store: wgpu::StoreOp::Discard,
        }),
        stencil_ops: None,
    });
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: targets.map(|t| &t.picture_view),
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(empty),
                store,
            },
        })],
        depth_stencil_attachment: depth,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn draw_roofs(
    pass: &mut wgpu::RenderPass,
    pipeline: &wgpu::RenderPipeline,
    places: &wgpu::BindGroup,
    all: &[(u32, &Houses)],
) {
    pass.set_pipeline(pipeline);
    for (at, houses) in all {
        pass.set_bind_group(0, places, &[*at]);
        pass.set_vertex_buffer(0, houses.corners.slice(..));
        pass.set_index_buffer(houses.triangles.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..houses.count, 0, 0..1);
    }
}

fn draw_sides(
    pass: &mut wgpu::RenderPass,
    pipeline: &wgpu::RenderPipeline,
    places: &wgpu::BindGroup,
    all: &[(u32, &Houses)],
) {
    pass.set_pipeline(pipeline);
    for (at, houses) in all {
        pass.set_bind_group(0, places, &[*at]);
        pass.set_vertex_buffer(0, houses.sides.slice(..));
        pass.draw(0..4, 0..houses.walls);
    }
}
