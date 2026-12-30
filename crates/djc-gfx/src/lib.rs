//! Draws a [`djc_ui::Canvas`] with wgpu: the 3D street if there is one, every shape with one pipeline, bloom, and
//! the changes between screens.
//!
//! A frame is split into [`Renderer::begin`], which waits until the display can take another image, and
//! [`Renderer::finish`], which draws. The song clock and the controller are read between the two, for low latency.

mod art;
mod buffers;
mod shift;
mod stage;

use anyhow::{Context, Result, ensure};
use buffers::Growable;
use djc_ui::{ATLAS_SIZE, Canvas, Fonts, Vertex};
pub use shift::{Shift, Style};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use wgpu::*;

const SCENE_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
const BLOOM_LEVELS: u32 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sync {
    /// Shows each frame at once. Lowest latency; may tear.
    Off,
    /// Shows the newest finished frame at each refresh: no tearing, close to the lowest latency.
    Fast,
    On,
}

struct Output {
    surface: Surface<'static>,
    config: SurfaceConfiguration,
    modes: Vec<PresentMode>,
}

/// Textures that depend on the output size.
struct Targets {
    size: (u32, u32),
    scene: TextureView,
    bloom: Vec<TextureView>,
    /// What each pass after the scene samples.
    bright: BindGroup,
    down: Vec<BindGroup>,
    up: Vec<BindGroup>,
    present: BindGroup,
    stage: Option<stage::Targets>,
    shift: shift::Targets,
    /// For presenting either of the pictures in `shift.held`.
    show: [BindGroup; 2],
}

pub struct Renderer {
    device: Device,
    queue: Queue,
    output: Option<Output>,
    shapes_pipeline: RenderPipeline,
    bright: RenderPipeline,
    down: RenderPipeline,
    up: RenderPipeline,
    present: RenderPipeline,
    /// Draws the finished picture into a texture, for a change of screens.
    keep: RenderPipeline,
    shift: shift::Pipelines,
    art: art::Art,
    street: stage::Street,
    /// Number of the change drawn last, and which picture it started from.
    shifting: Option<u32>,
    old: usize,
    shape_layout: BindGroupLayout,
    post_layout: BindGroupLayout,
    sampler: Sampler,
    atlas: Texture,
    globals: Buffer,
    vertices: Growable,
    indices: Growable,
    shapes: Growable,
    shape_bind: Option<BindGroup>,
    targets: Targets,
    pub adapter: String,
    lost: Arc<AtomicBool>,
}

pub struct Frame(SurfaceTexture);

/// A frame read back into memory.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

fn instance(backend: Backends) -> Instance {
    let mut desc = InstanceDescriptor::new_without_display_handle();
    desc.backends = backend;
    Instance::new(desc)
}

/// DirectX 12 has the better control over when frames are shown. Vulkan takes a while to look for its drivers, so it
/// is only asked if DirectX does not work. Other systems only have Vulkan.
const BACKENDS: &[Backends] = if cfg!(windows) { &[Backends::DX12, Backends::VULKAN] } else { &[Backends::VULKAN] };

/// The shader of the 2D shapes takes longest, so it counts as several steps.
const SHAPES_STEPS: u32 = 5;

/// Called when a part of the renderer is ready, from any thread.
pub type Step<'a> = &'a (dyn Fn() + std::marker::Sync);

impl Renderer {
    /// How often `step` is called by [`Self::new`].
    pub const STEPS: u32 = 2 + SHAPES_STEPS + shift::Pipelines::STEPS + stage::Shaders::STEPS;

    /// Draws to a window. `chip` is the vendor and device id of the graphics chip to prefer. `art` is the folder with
    /// the artwork, which is painted if it is missing. Takes a second or two, and may run on any thread.
    pub fn new(
        window: impl Into<SurfaceTarget<'static>> + Clone,
        size: (u32, u32),
        sync: Sync,
        chip: Option<(u32, u32)>,
        art: &Path,
        step: Step,
    ) -> Result<Self> {
        let mut last = None;
        for &backend in BACKENDS {
            let instance = instance(backend);
            let found = instance
                .create_surface(window.clone())
                .context("the window cannot be drawn to")
                .and_then(|surface| Ok((adapters(&instance, backend, Some(&surface), chip)?, surface)));
            let (found, mut surface) = match found {
                Ok((found, surface)) => (found, Some(surface)),
                Err(e) => {
                    last.get_or_insert(e);
                    continue;
                }
            };
            for adapter in found {
                let name = adapter.get_info().name;
                match Self::on(adapter, surface.as_ref().expect("kept until it is used"), size, art, step) {
                    Ok((mut r, config, modes)) => {
                        r.output = surface.take().map(|surface| Output { surface, config, modes });
                        r.set_sync(sync);
                        return Ok(r);
                    }
                    Err(e) => {
                        log::warn!("{name}: {e:#}");
                        last = Some(e);
                    }
                }
            }
        }
        Err(last.expect("there is at least one backend"))
    }

    fn on(
        adapter: Adapter,
        surface: &Surface<'_>,
        size: (u32, u32),
        art: &Path,
        step: Step,
    ) -> Result<(Self, SurfaceConfiguration, Vec<PresentMode>)> {
        let caps = surface.get_capabilities(&adapter);
        // Colors are authored in display space, so the output must not convert them.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, TextureFormat::Bgra8Unorm | TextureFormat::Rgba8Unorm))
            .context("no 8-bit output format")?;
        let mut config = surface
            .get_default_config(&adapter, size.0.max(1), size.1.max(1))
            .context("the graphics card cannot drive this window")?;
        config.format = format;
        config.desired_maximum_frame_latency = 1;
        Ok((Self::build(adapter, format, size, art, step)?, config, caps.present_modes))
    }

    /// Draws to memory only.
    pub fn headless(size: (u32, u32), art: &Path) -> Result<Self> {
        let mut found = BACKENDS.iter().map(|&b| adapters(&instance(b), b, None, None));
        let last = found.next_back().expect("every system has one");
        let adapter = found.find_map(Result::ok).map_or(last, Ok)?.swap_remove(0);
        Self::build(adapter, TextureFormat::Rgba8Unorm, size, art, &|| {})
    }

    fn build(adapter: Adapter, format: TextureFormat, size: (u32, u32), art: &Path, step: Step) -> Result<Self> {
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            label: Some("djc"),
            // Whatever it can do. The defaults ask for more than older cards have, and more than is used here.
            required_limits: adapter.limits(),
            ..Default::default()
        }))
        .context("the graphics card refused a device")?;
        step();
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |reason, message| {
            log::error!("graphics device lost ({reason:?}): {message}");
            flag.store(true, Relaxed);
        });

        let texture = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        };
        let buffer = |binding, visibility, ty| BindGroupLayoutEntry {
            binding,
            visibility,
            ty: BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        };
        let shape_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("shapes"),
            entries: &[
                buffer(0, ShaderStages::VERTEX_FRAGMENT, BufferBindingType::Uniform),
                buffer(1, ShaderStages::FRAGMENT, BufferBindingType::Storage { read_only: true }),
                texture(2),
                sampler_entry(3),
                BindGroupLayoutEntry {
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    ..texture(4)
                },
                texture(5),
                sampler_entry(6),
            ],
        });
        let post_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[texture(0), texture(1), sampler_entry(2)],
        });

        let shapes_module = art::shader(&device, "canvas", include_str!("canvas.wgsl"));
        let post_module = device.create_shader_module(include_wgsl!("post.wgsl"));
        let premultiplied = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::OneMinusSrcAlpha,
            operation: BlendOperation::Add,
        };
        let additive = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let pipeline = |label: &str,
                        module: &ShaderModule,
                        vs: &str,
                        fs: &str,
                        layout: &BindGroupLayout,
                        format,
                        blend: Option<BlendComponent>,
                        buffers: &[VertexBufferLayout]| {
            let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            });
            let buffers: Vec<_> = buffers.iter().cloned().map(Some).collect();
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: VertexState {
                    module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: PrimitiveState::default(),
                depth_stencil: None,
                multisample: MultisampleState::default(),
                fragment: Some(FragmentState {
                    module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(ColorTargetState {
                        format,
                        blend: blend.map(|c| BlendState { color: c, alpha: c }),
                        write_mask: ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let vertex = VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![0 => Float32x3, 1 => Float32x2, 2 => Float32, 3 => Uint32, 4 => Float32x2],
        };
        // Shader compilation takes most of the startup time, so the large ones are compiled in parallel.
        let (shapes_pipeline, shift, street, art) = std::thread::scope(|s| {
            let shift = s.spawn(|| shift::Pipelines::new(&device, &post_module, step));
            let street = s.spawn(|| stage::Shaders::new(&device, &post_module, step));
            let shapes = s.spawn(|| {
                let made = pipeline(
                    "shapes",
                    &shapes_module,
                    "vs",
                    "fs",
                    &shape_layout,
                    SCENE_FORMAT,
                    Some(premultiplied),
                    &[vertex],
                );
                (0..SHAPES_STEPS).for_each(|_| step());
                made
            });
            let dir = art;
            let art = art::Art::new(&device, &queue, &post_module, dir)?;
            step();
            const FAILED: &str = "a shader could not be compiled";
            let street = stage::Street::new(&device, &queue, street.join().expect(FAILED), &art, dir);
            anyhow::Ok((shapes.join().expect(FAILED), shift.join().expect(FAILED), street, art))
        })?;
        let post = |label, fs, format, blend| {
            pipeline(label, &post_module, "fullscreen", fs, &post_layout, format, blend, &[])
        };
        let bright = post("bright", "bright", SCENE_FORMAT, None);
        let down = post("down", "down", SCENE_FORMAT, None);
        let up = post("up", "up", SCENE_FORMAT, Some(additive));
        let present = post("present", "present", format, None);
        let keep = post("keep", "keep", SCENE_FORMAT, None);

        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let atlas = device.create_texture(&TextureDescriptor {
            label: Some("glyphs"),
            size: Extent3d { width: ATLAS_SIZE, height: ATLAS_SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let globals = device.create_buffer(&BufferDescriptor {
            label: Some("globals"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let targets = Targets::new(&device, &post_layout, &sampler, &shift, size);
        Ok(Self {
            vertices: Growable::new(&device, "vertices", BufferUsages::VERTEX),
            indices: Growable::new(&device, "indices", BufferUsages::INDEX),
            shapes: Growable::new(&device, "shape data", BufferUsages::STORAGE),
            shape_bind: None,
            adapter: format!("{} ({:?})", info.name, info.backend),
            output: None,
            device,
            queue,
            shapes_pipeline,
            bright,
            down,
            up,
            present,
            keep,
            shift,
            art,
            street,
            shifting: None,
            old: 0,
            shape_layout,
            post_layout,
            sampler,
            atlas,
            globals,
            targets,
            lost,
        })
    }

    /// After a driver update or a crash of the graphics driver. Nothing can be drawn any more; make a new renderer.
    pub fn lost(&self) -> bool {
        self.lost.load(Relaxed)
    }

    pub fn size(&self) -> (u32, u32) {
        self.targets.size
    }

    pub fn resize(&mut self, w: u32, h: u32) {
        let size = (w.max(1), h.max(1));
        if size != self.targets.size {
            self.targets = Targets::new(&self.device, &self.post_layout, &self.sampler, &self.shift, size);
            self.shifting = None;
            if let Some(o) = &mut self.output {
                (o.config.width, o.config.height) = size;
                o.surface.configure(&self.device, &o.config);
            }
        }
    }

    pub fn set_sync(&mut self, sync: Sync) {
        if let Some(o) = &mut self.output {
            let wanted: &[PresentMode] = match sync {
                Sync::Off => &[PresentMode::Immediate, PresentMode::Mailbox],
                Sync::Fast => &[PresentMode::Mailbox, PresentMode::Immediate],
                Sync::On => &[],
            };
            o.config.present_mode = wanted.iter().copied().find(|m| o.modes.contains(m)).unwrap_or(PresentMode::Fifo);
            o.surface.configure(&self.device, &o.config);
        }
    }

    /// Waits for the display. `None` means there is no image to draw to right now.
    pub fn begin(&mut self) -> Option<Frame> {
        let o = self.output.as_mut()?;
        match o.surface.get_current_texture() {
            CurrentSurfaceTexture::Success(t) | CurrentSurfaceTexture::Suboptimal(t) => Some(Frame(t)),
            CurrentSurfaceTexture::Outdated => {
                o.surface.configure(&self.device, &o.config);
                None
            }
            CurrentSurfaceTexture::Lost | CurrentSurfaceTexture::Validation => {
                self.lost.store(true, Relaxed);
                None
            }
            _ => None,
        }
    }

    pub fn finish(&mut self, frame: Frame, canvas: &Canvas, fonts: &mut Fonts, shift: Option<Shift>) {
        let view = frame.0.texture.create_view(&Default::default());
        self.draw(&view, canvas, fonts, shift);
        self.queue.present(frame.0);
    }

    /// Draws one frame and reads it back. Only for a renderer made with [`Self::headless`].
    pub fn capture(&mut self, canvas: &Canvas, fonts: &mut Fonts, shift: Option<Shift>) -> Result<Image> {
        let (width, height) = self.targets.size;
        let size = Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = self.device.create_texture(&TextureDescriptor {
            label: Some("capture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba8Unorm,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        self.draw(&texture.create_view(&Default::default()), canvas, fonts, shift);
        Ok(Image { width, height, rgba: read_back(&self.device, &self.queue, &texture)? })
    }

    fn draw(&mut self, target: &TextureView, canvas: &Canvas, fonts: &mut Fonts, shift: Option<Shift>) {
        if std::mem::take(&mut fonts.dirty) {
            self.queue.write_texture(
                self.atlas.as_image_copy(),
                &fonts.atlas,
                TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(ATLAS_SIZE), rows_per_image: None },
                self.atlas.size(),
            );
        }
        fonts.recycle();
        let (w, h) = self.targets.size;
        let globals = [canvas.size.x, canvas.size.y, canvas.size.x / w as f32, canvas.size.y / h as f32];
        self.queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&globals));
        self.vertices.write(&self.device, &self.queue, &canvas.vertices);
        self.indices.write(&self.device, &self.queue, &canvas.indices);
        if self.shapes.write(&self.device, &self.queue, &canvas.shapes) || self.shape_bind.is_none() {
            self.shape_bind = Some(self.device.create_bind_group(&BindGroupDescriptor {
                label: Some("shapes"),
                layout: &self.shape_layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: self.globals.as_entire_binding() },
                    BindGroupEntry { binding: 1, resource: self.shapes.buffer.as_entire_binding() },
                    BindGroupEntry {
                        binding: 2,
                        resource: BindingResource::TextureView(&self.atlas.create_view(&Default::default())),
                    },
                    BindGroupEntry { binding: 3, resource: BindingResource::Sampler(&self.sampler) },
                    BindGroupEntry { binding: 4, resource: BindingResource::TextureView(&self.art.posters) },
                    BindGroupEntry { binding: 5, resource: BindingResource::TextureView(&self.art.logo) },
                    BindGroupEntry { binding: 6, resource: BindingResource::Sampler(&self.art.sampler) },
                ],
            }));
        }

        let mut enc = self.device.create_command_encoder(&Default::default());
        let size = self.targets.size;
        if canvas.stage.is_some() && self.targets.stage.is_none() {
            self.targets.stage = Some(self.street.targets(&self.device, &self.sampler, size));
        }
        let t = &self.targets;
        let clear = LoadOp::Clear(Color::BLACK);
        let post = |enc: &mut CommandEncoder,
                    label,
                    target: &TextureView,
                    load,
                    pipeline: &RenderPipeline,
                    bind: &BindGroup| {
            let mut pass = begin_pass(enc, label, target, load);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        };
        if let Some(s) = shift.filter(|s| self.shifting != Some(s.number)) {
            // A new change starts from what is on the display: the unfinished last change, or the last scene.
            if self.shifting.is_some() {
                self.old = 1 - self.old;
            } else {
                post(&mut enc, "keep", &t.shift.held[self.old], clear, &self.keep, &t.present);
            }
            self.shifting = Some(s.number);
        }
        if shift.is_none() {
            self.shifting = None;
        }
        let behind = canvas.stage.as_ref().zip(t.stage.as_ref());
        if let Some((s, on)) = behind {
            self.street.draw(&self.queue, &mut enc, s, on, &t.scene, size, canvas.size.y);
        } else {
            self.street.forget();
        }
        {
            let mut pass = begin_pass(&mut enc, "scene", &t.scene, if behind.is_some() { LoadOp::Load } else { clear });
            if !canvas.indices.is_empty() {
                pass.set_pipeline(&self.shapes_pipeline);
                pass.set_bind_group(0, &self.shape_bind, &[]);
                pass.set_vertex_buffer(0, self.vertices.buffer.slice(..));
                pass.set_index_buffer(self.indices.buffer.slice(..), IndexFormat::Uint32);
                pass.draw_indexed(0..canvas.indices.len() as u32, 0, 0..1);
            }
        }
        post(&mut enc, "bright", &t.bloom[0], clear, &self.bright, &t.bright);
        for (i, bind) in t.down.iter().enumerate() {
            post(&mut enc, "down", &t.bloom[i + 1], clear, &self.down, bind);
        }
        for (i, bind) in t.up.iter().enumerate().rev() {
            post(&mut enc, "up", &t.bloom[i], LoadOp::Load, &self.up, bind);
        }
        match shift {
            None => post(&mut enc, "present", target, clear, &self.present, &t.present),
            Some(s) => {
                post(&mut enc, "keep", &t.shift.fresh, clear, &self.keep, &t.present);
                self.shift.draw(&self.queue, &mut enc, &t.shift, self.old, s);
                post(&mut enc, "present", target, clear, &self.present, &t.show[1 - self.old]);
            }
        }
        self.queue.submit([enc.finish()]);
    }
}

/// The pixels of a texture with four bytes each, without row padding.
fn read_back(device: &Device, queue: &Queue, texture: &Texture) -> Result<Vec<u8>> {
    let size = texture.size();
    let stride = (size.width * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("readback"),
        size: (stride * size.height) as u64,
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        TexelCopyBufferInfo {
            buffer: &buffer,
            layout: TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
        },
        size,
    );
    queue.submit([enc.finish()]);
    buffer.map_async(MapMode::Read, .., |_| {});
    device.poll(PollType::wait_indefinitely()).context("waiting for the graphics card")?;
    let data = buffer.get_mapped_range(..).context("reading the picture back")?;
    let row = size.width as usize * 4;
    let mut pixels = Vec::with_capacity(row * size.height as usize);
    data.chunks_exact(stride as usize).for_each(|r| pixels.extend_from_slice(&r[..row]));
    Ok(pixels)
}

fn begin_pass<'a>(enc: &'a mut CommandEncoder, label: &str, view: &TextureView, load: LoadOp<Color>) -> RenderPass<'a> {
    enc.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: Operations { load, store: StoreOp::Store },
        })],
        ..Default::default()
    })
}

/// All that work here, best first: the preferred chip, then the fastest.
fn adapters(
    instance: &Instance,
    backend: Backends,
    surface: Option<&Surface<'_>>,
    chip: Option<(u32, u32)>,
) -> Result<Vec<Adapter>> {
    let mut all = pollster::block_on(instance.enumerate_adapters(backend));
    // For testing on another chip: a part of its name, such as `basic` for Windows' software renderer.
    let wish = std::env::var("DJC_GRAPHICS").map(|w| w.to_lowercase()).unwrap_or_default();
    all.retain(|a| surface.is_none_or(|s| a.is_surface_supported(s)));
    all.sort_by_key(|a| {
        let i = a.get_info();
        let kind = match i.device_type {
            DeviceType::DiscreteGpu => 0,
            DeviceType::IntegratedGpu => 1,
            DeviceType::VirtualGpu => 2,
            _ => 3,
        };
        (!i.name.to_lowercase().contains(&wish), chip != Some((i.vendor, i.device)), kind)
    });
    let needed = if cfg!(windows) { "DirectX 12 or Vulkan" } else { "Vulkan" };
    ensure!(!all.is_empty(), "no graphics card with {needed} was found");
    Ok(all)
}

impl Targets {
    fn new(
        device: &Device,
        layout: &BindGroupLayout,
        sampler: &Sampler,
        shift: &shift::Pipelines,
        size: (u32, u32),
    ) -> Self {
        let size = (size.0.max(1), size.1.max(1));
        let texture = |label, level: u32| {
            let size = Extent3d {
                width: (size.0 >> level).max(1),
                height: (size.1 >> level).max(1),
                depth_or_array_layers: 1,
            };
            let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
            let t = device.create_texture(&TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: SCENE_FORMAT,
                usage,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            t.create_view(&Default::default())
        };
        let scene = texture("scene", 0);
        let bloom: Vec<_> = (1..=BLOOM_LEVELS).map(|i| texture("bloom", i)).collect();
        let bind = |source: &TextureView, second: &TextureView| {
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout,
                entries: &[
                    BindGroupEntry { binding: 0, resource: BindingResource::TextureView(source) },
                    BindGroupEntry { binding: 1, resource: BindingResource::TextureView(second) },
                    BindGroupEntry { binding: 2, resource: BindingResource::Sampler(sampler) },
                ],
            })
        };
        let shift = shift::Targets::new(device, shift, size, |label| texture(label, 0));
        // Stands in for the bloom, which is already in the picture. New textures are black.
        let dark = texture("dark", 16);
        Self {
            size,
            stage: None,
            show: shift.held.each_ref().map(|v| bind(v, &dark)),
            shift,
            bright: bind(&scene, &scene),
            down: bloom[..bloom.len() - 1].iter().map(|v| bind(v, &scene)).collect(),
            up: bloom[1..].iter().map(|v| bind(v, &scene)).collect(),
            present: bind(&scene, &bloom[0]),
            scene,
            bloom,
        }
    }
}
