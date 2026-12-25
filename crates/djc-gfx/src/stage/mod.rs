//! Draws the street behind the menus: models with a shadow map, lamps, wet ground, TAA and motion blur.

mod bake;
mod models;

use crate::SCENE_FORMAT;
use crate::Step;
use crate::art::Art;
use djc_ui::{Stage, Vec3, vec3};
use glam::{Mat4, vec2};
use models::{ARM_PLAY, ARM_POST, ARM_REST, LAMPS, SPECIAL, Vertex};
use std::cell::Cell;
use std::ops::Range;
use std::path::Path;
use wgpu::util::{BufferInitDescriptor, DeviceExt, TextureDataOrder};
use wgpu::*;

const DEPTH: TextureFormat = TextureFormat::Depth32Float;
const SAMPLES: u32 = 4;
const SHADE: u32 = 2048;
/// Number of vec4 rows in the shader's `Globals`.
const ROWS: usize = 30;

pub struct Street {
    /// Pipeline and index range of each special skin, and last of all the others.
    groups: Vec<(RenderPipeline, Range<u32>)>,
    cast: RenderPipeline,
    develop: RenderPipeline,
    bind: BindGroup,
    cast_bind: BindGroup,
    globals: Buffer,
    vertices: Buffer,
    indices: Buffer,
    shade: TextureView,
    lights: Buffer,
    settle: RenderPipeline,
    settle_layout: BindGroupLayout,
    linear: Sampler,
    /// Frames drawn, and the last view matrix, eye and time. The latter is `None` after a pause.
    frame: Cell<u32>,
    before: Cell<Option<(Mat4, Vec3, f32)>>,
}

/// Textures for one output size. Created when first needed, since a song may do without the street.
pub struct Targets {
    many: TextureView,
    depth: TextureView,
    one: TextureView,
    /// TAA history, alternating, and what each frame makes from the other.
    settled: [TextureView; 2],
    settle: [BindGroup; 2],
    bind: [BindGroup; 2],
}

type Mat = [[f32; 4]; 4];

fn times(a: Mat, b: Mat) -> Mat {
    std::array::from_fn(|c| std::array::from_fn(|r| (0..4).map(|k| a[k][r] * b[c][k]).sum()))
}

/// View matrix for looking from a point along an axis, multiplied by a projection.
fn looking(eye: Vec3, forward: Vec3, roll: f32, lens: Mat) -> Mat {
    let f = forward.normalize();
    let side = f.cross(Vec3::Y).normalize();
    let up = side.cross(f);
    let (s, c) = roll.sin_cos();
    let (side, up) = (side * c + up * s, up * c - side * s);
    let turn = [
        [side.x, up.x, f.x, 0.0],
        [side.y, up.y, f.y, 0.0],
        [side.z, up.z, f.z, 0.0],
        [-side.dot(eye), -up.dot(eye), -f.dot(eye), 1.0],
    ];
    times(lens, turn)
}

/// Turns about an upright axis through a point, and lifts.
fn about(p: Vec3, angle: f32, lift: f32) -> Mat {
    let (s, c) = angle.sin_cos();
    [
        [c, 0.0, -s, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [s, 0.0, c, 0.0],
        [p.x - c * p.x - s * p.z, lift, p.z + s * p.x - c * p.z, 1.0],
    ]
}

/// The part of [`Street`] that takes long to make and needs no artwork.
pub struct Shaders {
    main_layout: BindGroupLayout,
    cast_layout: BindGroupLayout,
    settle_layout: BindGroupLayout,
    shaded: [RenderPipeline; SPECIAL.len() + 1],
    cast: RenderPipeline,
    develop: RenderPipeline,
    settle: RenderPipeline,
}

impl Shaders {
    /// `step` is called as often as [`Self::STEPS`] says.
    pub fn new(device: &Device, fullscreen: &ShaderModule, step: Step) -> Self {
        let module = crate::art::shader(device, "stage", include_str!("stage.wgsl"));
        let entry = |binding, visibility, ty| BindGroupLayoutEntry { binding, visibility, ty, count: None };
        let uniform = entry(
            0,
            ShaderStages::VERTEX_FRAGMENT,
            BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        );
        let texture = |binding, sample_type| {
            entry(
                binding,
                ShaderStages::FRAGMENT,
                BindingType::Texture { sample_type, view_dimension: TextureViewDimension::D2, multisampled: false },
            )
        };
        let float = TextureSampleType::Float { filterable: true };
        let layout = |label, entries: &[BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&BindGroupLayoutDescriptor { label: Some(label), entries })
        };
        let cast_layout = layout("cast", &[uniform]);
        let main_layout = layout(
            "stage",
            &[
                uniform,
                texture(1, float),
                entry(2, ShaderStages::FRAGMENT, BindingType::Sampler(SamplerBindingType::Filtering)),
                texture(3, TextureSampleType::Depth),
                entry(4, ShaderStages::FRAGMENT, BindingType::Sampler(SamplerBindingType::Comparison)),
                texture(5, float),
                entry(6, ShaderStages::FRAGMENT, BindingType::Sampler(SamplerBindingType::Filtering)),
                texture(7, float),
                texture(8, float),
            ],
        );
        let pipeline_layout = |groups: &[Option<&BindGroupLayout>]| {
            device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("stage"),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let attributes =
            vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x3, 4 => Uint32];
        let lit = vertex_attr_array![5 => Float16x4, 6 => Unorm8x4];
        let buffer = |size, attributes| {
            Some(VertexBufferLayout { array_stride: size as u64, step_mode: VertexStepMode::Vertex, attributes })
        };
        let buffers = [buffer(size_of::<Vertex>(), &attributes[..]), buffer(size_of::<bake::Light>(), &lit[..])];
        let depth = |bias| {
            Some(DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(CompareFunction::Less),
                stencil: Default::default(),
                bias,
            })
        };
        let models = |label, groups: &[Option<&BindGroupLayout>], vs, fragment, depth_stencil, count| {
            device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout(groups)),
                vertex: VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    compilation_options: Default::default(),
                    buffers: &buffers,
                },
                primitive: PrimitiveState::default(),
                depth_stencil,
                multisample: MultisampleState { count, ..Default::default() },
                fragment,
                multiview_mask: None,
                cache: None,
            })
        };
        let targets = [Some(SCENE_FORMAT.into())];
        let shown = |entry| {
            Some(FragmentState {
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &targets,
            })
        };
        let settle_layout = layout(
            "settle",
            &[
                texture(0, float),
                entry(1, ShaderStages::FRAGMENT, BindingType::Sampler(SamplerBindingType::Filtering)),
                texture(2, float),
                entry(
                    3,
                    ShaderStages::FRAGMENT,
                    BindingType::Texture {
                        sample_type: TextureSampleType::Depth,
                        view_dimension: TextureViewDimension::D2,
                        multisampled: true,
                    },
                ),
            ],
        );
        let screen = &|label| {
            let made = device.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout(&[Some(&cast_layout), Some(&settle_layout)])),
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
                    entry_point: Some(label),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            });
            step();
            made
        };
        // Shader compilation takes most of the startup time, so these are compiled in parallel.
        let (shaded, [develop, settle], cast) = std::thread::scope(|s| {
            let jobs = ["fs_wall", "fs_ground", "fs_record", "fs_other"].map(|entry| {
                s.spawn(|| {
                    let made = models(
                        "stage",
                        &[Some(&main_layout)],
                        "vs",
                        shown(entry),
                        depth(DepthBiasState::default()),
                        SAMPLES,
                    );
                    step();
                    made
                })
            });
            let screens = ["develop", "settle"].map(|entry| s.spawn(move || screen(entry)));
            let cast = models(
                "cast",
                &[Some(&cast_layout)],
                "occlude",
                None,
                depth(DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 }),
                1,
            );
            const FAILED: &str = "a shader could not be compiled";
            (jobs.map(|j| j.join().expect(FAILED)), screens.map(|j| j.join().expect(FAILED)), cast)
        });
        Self { main_layout, cast_layout, settle_layout, shaded, cast, develop, settle }
    }

    pub const STEPS: u32 = 6;
}

impl Street {
    pub fn new(device: &Device, queue: &Queue, shaders: Shaders, art: &Art, dir: &Path) -> Self {
        let Shaders { main_layout, cast_layout, settle_layout, shaded, cast, develop, settle } = shaders;
        let globals = device.create_buffer(&BufferDescriptor {
            label: Some("stage"),
            size: ROWS as u64 * 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shade = target(device, "shade", (SHADE, SHADE), DEPTH, 1);
        let closer = device.create_sampler(&SamplerDescriptor {
            label: Some("closer"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            compare: Some(CompareFunction::LessEqual),
            ..Default::default()
        });
        let (noise, repeating) = noise(device, queue);
        let mut mesh = models::street();
        let baked = bake::load(dir, &mesh, bake::Paint { size: art.paint.0, colors: &art.paint.1 });
        let picture = |label, format, bytes: Vec<u8>| {
            let desc = TextureDescriptor {
                label: Some(label),
                size: Extent3d { width: bake::SIZE.0, height: bake::SIZE.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            };
            device
                .create_texture_with_data(queue, &desc, TextureDataOrder::LayerMajor, &bytes)
                .create_view(&Default::default())
        };
        let bounced = picture(
            "bounced",
            TextureFormat::Rgba16Float,
            baked.picture.iter().flat_map(|l| bytemuck::bytes_of(&l.around)).copied().collect(),
        );
        let lamped = picture("lamps", TextureFormat::Rgba8Unorm, baked.picture.iter().flat_map(|l| l.lamps).collect());
        let bind = device.create_bind_group(&BindGroupDescriptor {
            label: Some("stage"),
            layout: &main_layout,
            entries: &[
                BindGroupEntry { binding: 0, resource: globals.as_entire_binding() },
                BindGroupEntry { binding: 1, resource: BindingResource::TextureView(&art.mural) },
                BindGroupEntry { binding: 2, resource: BindingResource::Sampler(&art.sampler) },
                BindGroupEntry { binding: 3, resource: BindingResource::TextureView(&shade) },
                BindGroupEntry { binding: 4, resource: BindingResource::Sampler(&closer) },
                BindGroupEntry { binding: 5, resource: BindingResource::TextureView(&noise) },
                BindGroupEntry { binding: 6, resource: BindingResource::Sampler(&repeating) },
                BindGroupEntry { binding: 7, resource: BindingResource::TextureView(&bounced) },
                BindGroupEntry { binding: 8, resource: BindingResource::TextureView(&lamped) },
            ],
        });
        let cast_bind = device.create_bind_group(&BindGroupDescriptor {
            label: Some("cast"),
            layout: &cast_layout,
            entries: &[BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        let mut faces: Vec<[u32; 3]> = mesh.indices.as_chunks::<3>().0.to_vec();
        let group = |f: &[u32; 3]| mesh.vertices[f[0] as usize].group();
        faces.sort_by_key(group);
        let mut start = 0;
        let groups = shaded
            .into_iter()
            .enumerate()
            .map(|(i, pipeline)| {
                let first = start;
                start += faces.iter().filter(|f| group(f) == i).count() as u32 * 3;
                (pipeline, first..start)
            })
            .collect();
        mesh.indices = faces.concat();
        let buffer = |label, contents: &[u8], usage| {
            device.create_buffer_init(&BufferInitDescriptor { label: Some(label), contents, usage })
        };
        Self {
            groups,
            cast,
            develop,
            bind,
            cast_bind,
            globals,
            vertices: buffer("models", bytemuck::cast_slice(&mesh.vertices), BufferUsages::VERTEX),
            lights: buffer("model light", bytemuck::cast_slice(&baked.corners), BufferUsages::VERTEX),
            indices: buffer("model faces", bytemuck::cast_slice(&mesh.indices), BufferUsages::INDEX),
            shade,
            settle,
            settle_layout,
            linear: device.create_sampler(&SamplerDescriptor {
                label: Some("settled"),
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                ..Default::default()
            }),
            frame: Cell::new(0),
            before: Cell::new(None),
        }
    }

    /// The street is not drawn now, so the TAA history is not valid for the next frame that has it.
    pub fn forget(&self) {
        self.before.set(None);
    }

    pub fn targets(&self, device: &Device, sampler: &Sampler, size: (u32, u32)) -> Targets {
        let one = target(device, "stage", size, SCENE_FORMAT, 1);
        let depth = target(device, "stage depth", size, DEPTH, SAMPLES);
        let settled = ["settled", "settled too"].map(|label| target(device, label, size, SCENE_FORMAT, 1));
        let view = |binding, view| BindGroupEntry { binding, resource: BindingResource::TextureView(view) };
        let smooth = |sampler| BindGroupEntry { binding: 1, resource: BindingResource::Sampler(sampler) };
        let settle = settled.each_ref().map(|old| {
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("settle"),
                layout: &self.settle_layout,
                entries: &[view(0, &one), smooth(&self.linear), view(2, old), view(3, &depth)],
            })
        });
        let bind = [0, 1].map(|new: usize| {
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("picture"),
                layout: &self.settle_layout,
                entries: &[view(0, &settled[new]), smooth(sampler), view(2, &settled[1 - new]), view(3, &depth)],
            })
        });
        Targets {
            many: target(device, "stage samples", size, SCENE_FORMAT, SAMPLES),
            depth,
            one,
            settled,
            settle,
            bind,
        }
    }

    /// Fills the scene. `tall` is the height of the canvas in its units.
    pub fn draw(
        &self,
        queue: &Queue,
        enc: &mut CommandEncoder,
        s: &Stage,
        t: &Targets,
        scene: &TextureView,
        size: (u32, u32),
        tall: f32,
    ) {
        let fy = 2.0 * s.focal / tall;
        let fx = fy * size.1 as f32 / size.0 as f32;
        let (near, far) = (0.02, 40.0);
        let k = far / (far - near);
        let view = looking(
            s.eye,
            s.look - s.eye,
            s.roll,
            [[fx, 0.0, 0.0, 0.0], [0.0, fy, 0.0, 0.0], [0.0, 0.0, k, 1.0], [0.0, 0.0, -near * k, 0.0]],
        );
        // TAA: jitter each frame by a Halton (2, 3) offset within the pixel.
        let frame = self.frame.get();
        self.frame.set(frame.wrapping_add(1));
        let spread = |base: u32| {
            let (mut i, mut f, mut r) = (frame % 8 + 1, 1.0, 0.0);
            while i > 0 {
                f /= base as f32;
                r += f * (i % base) as f32;
                i /= base;
            }
            r - 0.5
        };
        let steady = Mat4::from_cols_array_2d(&view);
        // A jump cut invalidates the history.
        let before = self.before.replace(Some((steady, s.eye, s.time))).filter(|b| b.1.distance(s.eye) < 0.4);
        let nudge = if before.is_some() {
            vec2(spread(2) * 2.0 / size.0 as f32, spread(3) * 2.0 / size.1 as f32)
        } else {
            glam::Vec2::ZERO
        };
        let view = Mat4::from_translation(nudge.extend(0.0)) * steady;
        // The main light, from the front. Its shadow map is orthographic over the whole street.
        let sun = vec3(0.36, 0.42, 0.83);
        let flat = |w: f32, h: f32, d: f32| {
            [[1.0 / w, 0.0, 0.0, 0.0], [0.0, 1.0 / h, 0.0, 0.0], [0.0, 0.0, 1.0 / d, 0.0], [0.0, 0.0, 0.0, 1.0]]
        };
        let sun = looking(vec3(0.0, 2.4, 0.8) + sun.normalize() * 12.0, -sun, 0.0, flat(9.0, 5.0, 24.0));
        let deck = &s.deck;
        let arm = about(
            ARM_POST,
            ARM_REST + (ARM_PLAY - ARM_REST) * deck.arm.clamp(0.0, 1.0),
            0.012 * (1.0 - deck.arm.clamp(0.0, 1.0)) + 0.028 * (deck.arm.clamp(0.0, 1.0) * std::f32::consts::PI).sin(),
        );
        let mut rows: Vec<[f32; 4]> =
            [view.to_cols_array_2d(), sun, about(djc_ui::RECORD, -deck.turn, 0.0), arm].into_iter().flatten().collect();
        rows.extend([
            s.eye.extend(s.time).to_array(),
            [s.tint.array()[0], s.tint.array()[1], s.tint.array()[2], s.night],
            deck.label.array(),
            [s.light, s.soft, s.beat, deck.turn],
            [LAMPS[0], LAMPS[1], LAMPS[2], (frame % 64) as f32],
        ]);
        rows.extend(view.inverse().to_cols_array_2d());
        rows.extend(before.map_or(steady, |b| b.0).to_cols_array_2d());
        // Same exposure time at any frame rate.
        let shutter = before.map_or(0.0, |b| (0.011 / (s.time - b.2).max(1e-4)).min(4.0));
        rows.push([before.is_some() as u32 as f32, size.0 as f32, size.1 as f32, shutter]);
        debug_assert_eq!(rows.len(), ROWS);
        queue.write_buffer(&self.globals, 0, bytemuck::cast_slice(&rows));

        let depth = |view, store| {
            Some(RenderPassDepthStencilAttachment {
                view,
                depth_ops: Some(Operations { load: LoadOp::Clear(1.0), store }),
                stencil_ops: None,
            })
        };
        for shadow in [true, false] {
            let color = RenderPassColorAttachment {
                view: &t.many,
                depth_slice: None,
                resolve_target: Some(&t.one),
                ops: Operations { load: LoadOp::Clear(Color::BLACK), store: StoreOp::Discard },
            };
            let colors = [Some(color)];
            let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
                label: Some("stage"),
                color_attachments: if shadow { &[] } else { &colors },
                depth_stencil_attachment: if shadow {
                    depth(&self.shade, StoreOp::Store)
                } else {
                    depth(&t.depth, StoreOp::Store)
                },
                ..Default::default()
            });
            pass.set_bind_group(0, if shadow { &self.cast_bind } else { &self.bind }, &[]);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_vertex_buffer(1, self.lights.slice(..));
            pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
            if shadow {
                // Without the wall and the ground, which have nothing behind them.
                pass.set_pipeline(&self.cast);
                pass.draw_indexed(self.groups[SPECIAL.len() - 1].1.start..self.groups[SPECIAL.len()].1.end, 0, 0..1);
                continue;
            }
            for (pipeline, faces) in &self.groups {
                pass.set_pipeline(pipeline);
                pass.draw_indexed(faces.clone(), 0, 0..1);
            }
        }
        let turn = (frame % 2) as usize;
        {
            let mut pass = crate::begin_pass(enc, "settle", &t.settled[turn], LoadOp::Clear(Color::BLACK));
            pass.set_pipeline(&self.settle);
            pass.set_bind_group(0, &self.cast_bind, &[]);
            pass.set_bind_group(1, &t.settle[1 - turn], &[]);
            pass.draw(0..3, 0..1);
        }
        let mut pass = crate::begin_pass(enc, "develop", scene, LoadOp::Clear(Color::BLACK));
        pass.set_pipeline(&self.develop);
        pass.set_bind_group(0, &self.cast_bind, &[]);
        pass.set_bind_group(1, &t.bind[turn], &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Random numbers the shader interpolates between.
fn noise(device: &Device, queue: &Queue) -> (TextureView, Sampler) {
    const N: u32 = 256;
    let mut x = 0x9e3779b9u32;
    let bytes: Vec<u8> = (0..N * N)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 11) as u8
        })
        .collect();
    let desc = TextureDescriptor {
        label: Some("noise"),
        size: Extent3d { width: N, height: N, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::R8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    };
    let t = device.create_texture_with_data(queue, &desc, TextureDataOrder::LayerMajor, &bytes);
    let sampler = device.create_sampler(&SamplerDescriptor {
        label: Some("noise"),
        address_mode_u: AddressMode::Repeat,
        address_mode_v: AddressMode::Repeat,
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        ..Default::default()
    });
    (t.create_view(&Default::default()), sampler)
}

fn target(device: &Device, label: &str, size: (u32, u32), format: TextureFormat, sample_count: u32) -> TextureView {
    device
        .create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
        .create_view(&Default::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_camera_looks_at_is_in_the_middle() {
        let lens = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 1.0], [0.0; 4]];
        let (eye, look) = (vec3(1.0, 2.0, 7.0), vec3(-2.0, 1.0, 0.0));
        let m = looking(eye, look - eye, 0.3, lens);
        let see =
            |p: Vec3| -> [f32; 4] { std::array::from_fn(|r| m[0][r] * p.x + m[1][r] * p.y + m[2][r] * p.z + m[3][r]) };
        let c = see(look);
        assert!(c[0].abs() < 1e-4 && c[1].abs() < 1e-4 && (c[3] - eye.distance(look)).abs() < 1e-4, "{c:?}");
        let m2 = about(ARM_POST, 1.0, 0.0);
        let p = ARM_POST;
        assert!((m2[0][0] * p.x + m2[2][0] * p.z + m2[3][0] - p.x).abs() < 1e-4, "the post itself stays");
    }
}
