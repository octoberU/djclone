//! The change from one screen to the next, see `shift.wgsl`.

use crate::SCENE_FORMAT;
use crate::Step;
use wgpu::*;

/// How one screen becomes the next. The numbers match `shift.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Style {
    /// Pixels of each column get sorted by brightness, then sort back into the new screen.
    Sort = 0,
    /// Paint rollers cross the screen and leave the new one behind.
    Roll = 1,
    /// The old screen is torn off like a poster.
    Tear = 2,
    /// The picture turns apart along the grooves of a record.
    Spin = 3,
    /// Sleeves in a crate tip over, the old screen first.
    Crate = 4,
    /// A shock wave runs through the picture as through water, with the new screen inside it.
    Ripple = 5,
    /// A bar of light sweeps across and draws both screens out into streaks.
    Flare = 6,
    /// Ribbed glass bends the old screen until it lets go as the new one.
    Glass = 7,
    /// The picture becomes lines that rise with its brightness.
    Ridges = 8,
}

/// A running change of screens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    /// Different for each change. A new number starts from what was last on the display.
    pub number: u32,
    /// From 0 to 1.
    pub t: f32,
    pub style: Style,
    /// Moves the other way, for going back.
    pub back: bool,
}

/// The entry points of the styles in the shader, in the order of [`Style`].
const STYLES: [&str; 9] = [
    "show_sort",
    "show_roll",
    "show_tear",
    "show_spin",
    "show_crate",
    "show_ripple",
    "show_flare",
    "show_glass",
    "show_ridges",
];

/// Most rows a column can have. The shader sorts a column in workgroup memory of this size.
const MOST: u32 = 2048;

pub struct Pipelines {
    sort_layout: BindGroupLayout,
    blend_layout: BindGroupLayout,
    sort: ComputePipeline,
    /// By style.
    blend: [RenderPipeline; STYLES.len()],
    globals: Buffer,
    sampler: Sampler,
}

/// What a change needs for one output size.
pub struct Targets {
    /// The picture a change starts from and the one being made. Interrupting a change swaps them.
    pub held: [TextureView; 2],
    /// The new screen, finished.
    pub fresh: TextureView,
    /// Indexed by which of `held` is the old screen.
    sort: [BindGroup; 2],
    blend: [BindGroup; 2],
    cells: (u32, u32),
    cell: u32,
}

impl Pipelines {
    /// How often `step` is called.
    pub const STEPS: u32 = STYLES.len() as u32;

    pub fn new(device: &Device, fullscreen: &ShaderModule, step: Step) -> Self {
        let module = device.create_shader_module(include_wgsl!("shift.wgsl"));
        let entry = |binding, visibility, ty| BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let texture = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        };
        let buffer = |ty| BindingType::Buffer { ty, has_dynamic_offset: false, min_binding_size: None };
        let layout = |label, stage, binding, read_only| {
            let mut entries = vec![
                entry(0, stage, texture),
                entry(1, stage, texture),
                entry(2, stage, buffer(BufferBindingType::Uniform)),
                entry(binding, stage, buffer(BufferBindingType::Storage { read_only })),
            ];
            if stage == ShaderStages::FRAGMENT {
                entries.push(entry(5, stage, BindingType::Sampler(SamplerBindingType::Filtering)));
            }
            device.create_bind_group_layout(&BindGroupLayoutDescriptor { label: Some(label), entries: &entries })
        };
        let sort_layout = layout("sort", ShaderStages::COMPUTE, 3, false);
        let blend_layout = layout("blend", ShaderStages::FRAGMENT, 4, true);
        let pipeline_layout = |l: &BindGroupLayout| {
            device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("shift"),
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            })
        };
        let sort_with = pipeline_layout(&sort_layout);
        let blend_with = pipeline_layout(&blend_layout);
        let picture = &|entry| {
            let made = device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&blend_with),
                vertex: VertexState {
                    module: fullscreen,
                    entry_point: Some("fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: PrimitiveState::default(),
                depth_stencil: None,
                multisample: MultisampleState::default(),
                fragment: Some(FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(SCENE_FORMAT.into())],
                }),
                multiview_mask: None,
                cache: None,
            });
            step();
            made
        };
        let (sort, blend) = std::thread::scope(|s| {
            let blend = STYLES.map(|entry| s.spawn(move || picture(entry)));
            let sort = device.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some("sort"),
                layout: Some(&sort_with),
                module: &module,
                entry_point: Some("sort"),
                compilation_options: Default::default(),
                cache: None,
            });
            (sort, blend.map(|j| j.join().expect("a shader could not be compiled")))
        });
        let globals = device.create_buffer(&BufferDescriptor {
            label: Some("shift"),
            size: 32,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("shift"),
            address_mode_u: AddressMode::MirrorRepeat,
            address_mode_v: AddressMode::MirrorRepeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        Self { sort_layout, blend_layout, sort, blend, globals, sampler }
    }

    /// Makes `held[1 - old]` from `held[old]` and the new screen.
    pub fn draw(&self, queue: &Queue, enc: &mut CommandEncoder, targets: &Targets, old: usize, shift: Shift) {
        let (columns, rows) = targets.cells;
        let globals = [
            shift.t.clamp(0.0, 1.0).to_bits(),
            if shift.back { 0.0f32 } else { 1.0 }.to_bits(),
            columns,
            rows,
            rows.next_power_of_two(),
            targets.cell,
            shift.style as u32,
            shift.number % 256,
        ];
        queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&globals));
        if shift.style == Style::Sort {
            let mut pass =
                enc.begin_compute_pass(&ComputePassDescriptor { label: Some("sort"), timestamp_writes: None });
            pass.set_pipeline(&self.sort);
            pass.set_bind_group(0, &targets.sort[old], &[]);
            pass.dispatch_workgroups(columns, 1, 1);
        }
        let mut pass = crate::begin_pass(enc, "blend", &targets.held[1 - old], LoadOp::Clear(Color::BLACK));
        pass.set_pipeline(&self.blend[shift.style as usize]);
        pass.set_bind_group(0, &targets.blend[old], &[]);
        pass.draw(0..3, 0..1);
    }
}

impl Targets {
    pub fn new(
        device: &Device,
        pipelines: &Pipelines,
        size: (u32, u32),
        texture: impl Fn(&'static str) -> TextureView,
    ) -> Self {
        // Cells of two pixels look less noisy, and are a quarter of the work.
        let cell = 2.max(size.1.div_ceil(MOST));
        let cells = ((size.0 / cell).max(1), (size.1 / cell).max(1));
        let order = device.create_buffer(&BufferDescriptor {
            label: Some("order"),
            size: cells.0 as u64 * cells.1 as u64 * 4,
            usage: BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let (held, fresh) = ([texture("held"), texture("held too")], texture("fresh"));
        let bind = |layout, old: &TextureView, binding| {
            let mut entries = vec![
                BindGroupEntry { binding: 0, resource: BindingResource::TextureView(old) },
                BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&fresh) },
                BindGroupEntry { binding: 2, resource: pipelines.globals.as_entire_binding() },
                BindGroupEntry { binding, resource: order.as_entire_binding() },
            ];
            if binding == 4 {
                entries.push(BindGroupEntry { binding: 5, resource: BindingResource::Sampler(&pipelines.sampler) });
            }
            device.create_bind_group(&BindGroupDescriptor { label: Some("shift"), layout, entries: &entries })
        };
        let sort = held.each_ref().map(|old| bind(&pipelines.sort_layout, old, 3));
        let blend = held.each_ref().map(|old| bind(&pipelines.blend_layout, old, 4));
        Self { held, fresh, sort, blend, cells, cell }
    }
}
