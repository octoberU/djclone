//! The artwork of the menus. `art.wgsl` paints it, but takes many seconds to compile, so the pictures are kept in
//! `assets/art` and only painted again when the shader has changed.

use anyhow::{Context, Result};
use std::path::Path;
use wgpu::util::{DeviceExt, TextureDataOrder};
use wgpu::*;

const FORMAT: TextureFormat = TextureFormat::Rgba8Unorm;
const POSTERS: u32 = djc_ui::POSTERS as u32 * 2;

/// A picture: its file, its number in the shader, its size in pixels and its width in shader units.
struct Picture {
    name: &'static str,
    first: u32,
    layers: u32,
    size: (u32, u32),
    wide: f32,
}

const PICTURES: [Picture; 3] = [
    Picture { name: "mural", first: 100, layers: 1, size: (4096, 1536), wide: 18.0 },
    Picture { name: "logo", first: 101, layers: 1, size: (2048, 1024), wide: 4.0 },
    // All backs, then all fronts.
    Picture { name: "poster", first: 0, layers: POSTERS, size: (720, 1008), wide: 2.0 },
];

pub struct Art {
    pub mural: TextureView,
    pub logo: TextureView,
    pub posters: TextureView,
    pub sampler: Sampler,
    /// A small copy of the mural, as the light it reflects.
    pub paint: ((usize, usize), Vec<[f32; 3]>),
}

const SOURCE: &str = concat!(include_str!("ink.wgsl"), "\n", include_str!("art.wgsl"));

pub fn shader(device: &Device, label: &str, body: &str) -> ShaderModule {
    device.create_shader_module(ShaderModuleDescriptor {
        label: Some(label),
        source: ShaderSource::Wgsl(format!("{}\n{body}", include_str!("ink.wgsl")).into()),
    })
}

/// Hash of the shader code, which marks what the kept pictures were made from. Comments do not count.
fn version() -> String {
    let hash = SOURCE
        .lines()
        .flat_map(|l| l.split("//").next().unwrap_or_default().trim().bytes())
        .fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    format!("{hash:016x}")
}

fn file(dir: &Path, p: &Picture, layer: u32) -> std::path::PathBuf {
    dir.join(if p.layers == 1 { format!("{}.png", p.name) } else { format!("{}-{layer:02}.png", p.name) })
}

/// The kept pictures, if all of them exist and belong to this version.
fn read(dir: &Path) -> Option<Vec<Vec<u8>>> {
    if std::fs::read_to_string(dir.join("version.txt")).ok()?.trim() != version() {
        return None;
    }
    std::thread::scope(|s| {
        let jobs: Vec<_> = PICTURES
            .iter()
            .flat_map(|p| (0..p.layers).map(move |layer| (p, layer)))
            .map(|(p, layer)| {
                s.spawn(move || {
                    let image = image::open(file(dir, p, layer)).ok()?.into_rgba8();
                    (image.dimensions() == p.size).then(|| image.into_raw())
                })
            })
            .collect();
        jobs.into_iter().map(|j| j.join().ok()?).collect()
    })
}

impl Art {
    pub fn new(device: &Device, queue: &Queue, fullscreen: &ShaderModule, dir: &Path) -> Result<Self> {
        let pictures = match read(dir) {
            Some(p) => p,
            None => {
                log::info!("painting the artwork");
                let made = paint(device, queue, fullscreen)?;
                // Not fatal: they are painted again at the next start.
                if let Err(e) = keep(dir, &made) {
                    log::warn!("the artwork could not be kept: {e:#}");
                }
                made
            }
        };
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("art"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        // The fifth mip level.
        let size = PICTURES[0].size;
        let small = (size.0 as usize >> 4, size.1 as usize >> 4);
        let tiny = smaller(pictures[0].clone(), size, 5);
        let paint = tiny[tiny.len() - small.0 * small.1 * 4..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| std::array::from_fn(|c| (p[c] as f32 / 255.0).powf(1.5)))
            .collect();
        let mut pictures = pictures.into_iter();
        let [mural, logo, posters] = PICTURES.each_ref().map(|p| {
            // Mip levels, for when it is far away.
            let levels = p.size.0.max(p.size.1).ilog2() - 2;
            let bytes: Vec<u8> =
                pictures.by_ref().take(p.layers as usize).flat_map(|b| smaller(b, p.size, levels)).collect();
            let desc = TextureDescriptor {
                mip_level_count: levels,
                ..texture(p.name, p.size, p.layers, TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST)
            };
            let t = device.create_texture_with_data(queue, &desc, TextureDataOrder::LayerMajor, &bytes);
            t.create_view(&TextureViewDescriptor {
                dimension: Some(if p.layers > 1 { TextureViewDimension::D2Array } else { TextureViewDimension::D2 }),
                ..Default::default()
            })
        });
        Ok(Self { mural, logo, posters, sampler, paint: (small, paint) })
    }
}

/// A picture followed by its smaller mip levels.
fn smaller(mut picture: Vec<u8>, size: (u32, u32), levels: u32) -> Vec<u8> {
    let (mut from, (mut w, mut h)) = (0, (size.0 as usize, size.1 as usize));
    for _ in 1..levels {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let start = picture.len();
        picture.resize(start + nw * nh * 4, 0);
        let (done, next) = picture.split_at_mut(start);
        let old = &done[from..];
        for (y, row) in next.chunks_exact_mut(nw * 4).enumerate() {
            let (a, b) = (&old[y * 2 * w * 4..], &old[(y * 2 + 1).min(h - 1) * w * 4..]);
            for (x, out) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (l, r) = (x * 8, (x * 2 + 1).min(w - 1) * 4);
                for c in 0..4 {
                    out[c] = ((a[l + c] as u16 + a[r + c] as u16 + b[l + c] as u16 + b[r + c] as u16 + 2) / 4) as u8;
                }
            }
        }
        (from, w, h) = (start, nw, nh);
    }
    picture
}

fn texture(label: &'static str, size: (u32, u32), layers: u32, usage: TextureUsages) -> TextureDescriptor<'static> {
    TextureDescriptor {
        label: Some(label),
        size: Extent3d { width: size.0, height: size.1, depth_or_array_layers: layers },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: FORMAT,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

fn keep(dir: &Path, pictures: &[Vec<u8>]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let files: Vec<_> = PICTURES.iter().flat_map(|p| (0..p.layers).map(move |layer| (p, layer))).collect();
    std::thread::scope(|s| {
        let jobs: Vec<_> = files
            .iter()
            .zip(pictures)
            .map(|(&(p, layer), bytes)| {
                s.spawn(move || {
                    image::save_buffer(file(dir, p, layer), bytes, p.size.0, p.size.1, image::ColorType::Rgba8)
                })
            })
            .collect();
        jobs.into_iter().try_for_each(|j| j.join().expect("saving a picture"))
    })?;
    // Written last, so an incomplete set is never taken for a complete one.
    Ok(std::fs::write(dir.join("version.txt"), version())?)
}

fn paint(device: &Device, queue: &Queue, fullscreen: &ShaderModule) -> Result<Vec<Vec<u8>>> {
    let module = device
        .create_shader_module(ShaderModuleDescriptor { label: Some("art"), source: ShaderSource::Wgsl(SOURCE.into()) });
    let ty = BindingType::Buffer { ty: BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None };
    let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("art"),
        entries: &[BindGroupLayoutEntry { binding: 0, visibility: ShaderStages::FRAGMENT, ty, count: None }],
    });
    let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("art"),
        layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some("art"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        })),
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
            entry_point: Some("paint"),
            compilation_options: Default::default(),
            targets: &[Some(FORMAT.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    PICTURES
        .iter()
        .flat_map(|p| (0..p.layers).map(move |layer| (p, layer)))
        .map(|(p, layer)| {
            let target = device.create_texture(&texture(
                "art",
                p.size,
                1,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            ));
            let job = [p.first + layer, (p.wide / p.size.0 as f32 * 1.4).to_bits(), 0, 0];
            let job = device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("job"),
                contents: bytemuck::cast_slice(&job),
                usage: BufferUsages::UNIFORM,
            });
            let bind = device.create_bind_group(&BindGroupDescriptor {
                label: Some("art"),
                layout: &layout,
                entries: &[BindGroupEntry { binding: 0, resource: job.as_entire_binding() }],
            });
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = crate::begin_pass(
                    &mut enc,
                    "art",
                    &target.create_view(&Default::default()),
                    LoadOp::Clear(Color::TRANSPARENT),
                );
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &bind, &[]);
                pass.draw(0..3, 0..1);
            }
            queue.submit([enc.finish()]);
            crate::read_back(device, queue, &target).context("reading the artwork back")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_get_smaller() {
        let all = smaller([[0u8; 4], [200; 4], [100; 4], [100; 4], [8; 4], [8; 4], [8; 4], [8; 4]].concat(), (4, 2), 3);
        assert_eq!(all.len(), (8 + 2 + 1) * 4);
        assert_eq!((all[32], all[36], all[40]), (54, 54, 54));
    }

    /// Reports where a mistake in a shader is, unlike the device.
    #[test]
    fn shaders_are_valid() {
        for (name, body) in [
            ("canvas", include_str!("canvas.wgsl")),
            ("art", include_str!("art.wgsl")),
            ("stage", include_str!("stage/stage.wgsl")),
        ] {
            let source = format!("{}\n{body}", include_str!("ink.wgsl"));
            let module = naga::front::wgsl::parse_str(&source)
                .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
            let mut check =
                naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all());
            check.validate(&module).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&source)));
        }
    }
}
