//! Renderizador wgpu da ampulheta: objeto 3D sobre fundo transparente,
//! areia híbrida (superfícies deformáveis + 8192 partículas em compute
//! shader), sombra de contato e overlay 2D (hover e painel).
//!
//! Saída em alfa pré-multiplicado. No Windows a swapchain DX12 comum
//! (DxgiFromHwnd) ignora o alfa e a janela mostra a superfície de
//! redirecionamento branca atrás do objeto; por isso a instância usa
//! DirectComposition (`DxgiFromVisual`), que expõe alfa de verdade, e
//! a janela nasce com `WS_EX_NOREDIRECTIONBITMAP` (ver main.rs).

use crate::geometry::{self, Mesh, Vertex};
use crate::scene::{Panel, Rect, SceneState};
use crate::shaders;
use std::sync::Arc;

const PARTICLE_COUNT: u32 = 8192;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

// ---------------------------------------------------------------------
// Uniformes (layouts espelhados nos shaders).
// ---------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    mvp: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    cam_pos: [f32; 4],
    params: [f32; 4],
    viewport: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SimParams {
    down: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayVertex {
    pos: [f32; 2],
    local: [f32; 2],
    color: [f32; 4],
    params: [f32; 4],
    params2: [f32; 4],
}

// ---------------------------------------------------------------------
// Matrizes mínimas (column-major, como o WGSL espera).
// ---------------------------------------------------------------------

type Mat4 = [[f32; 4]; 4];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for col in 0..4 {
        for row in 0..4 {
            out[col][row] = (0..4).map(|k| a[k][row] * b[col][k]).sum();
        }
    }
    out
}

fn perspective(fov_y_rad: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y_rad / 2.0).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far / (near - far), -1.0],
        [0.0, 0.0, near * far / (near - far), 0.0],
    ]
}

fn model_matrix(theta: f32, lift: f32) -> Mat4 {
    let (s, c) = theta.sin_cos();
    let k = 1.0 + 0.02 * lift.clamp(0.0, 1.0);
    let rot_z: Mat4 = [
        [c * k, s * k, 0.0, 0.0],
        [-s * k, c * k, 0.0, 0.0],
        [0.0, 0.0, k, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    // Leve elevação de câmera, como na foto de referência: vê-se um
    // pouco do topo da placa inferior e a face frontal das placas
    // (onde fica a janelinha do reservatório) lê como placa, não
    // como trapézio solto.
    let elev = -0.14f32;
    let (se, ce) = elev.sin_cos();
    let rot_x: Mat4 = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, ce, se, 0.0],
        [0.0, -se, ce, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ];
    mat_mul(&rot_x, &rot_z)
}

struct Camera {
    mvp: Mat4,
    model: Mat4,
    dist: f32,
    /// Meia-extensão projetada do objeto em NDC (x, y).
    half_ndc: (f32, f32),
}

fn camera(theta: f32, lift: f32, width: u32, height: u32) -> Camera {
    let aspect = width.max(1) as f32 / height.max(1) as f32;
    let (hw, hh) = geometry::rotated_half_extents(theta);
    let k = 1.0 + 0.02 * lift.clamp(0.0, 1.0);
    let (hw, hh) = (hw * k * 1.05, hh * k * 1.06);
    let fov = 30.0f32.to_radians();
    let tan = (fov / 2.0).tan();
    let dist = (hh / tan).max(hw / (tan * aspect)) + 0.35;
    let model = model_matrix(theta, lift);
    let view: Mat4 = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, -dist, 1.0],
    ];
    let proj = perspective(fov, aspect, 0.1, 30.0);
    let mvp = mat_mul(&proj, &mat_mul(&view, &model));
    let f = 1.0 / tan;
    Camera {
        mvp,
        model,
        dist,
        half_ndc: ((hw / 1.05) * f / aspect / dist, (hh / 1.06) * f / dist),
    }
}

// ---------------------------------------------------------------------
// Núcleo GPU compartilhado entre janela e offscreen.
// ---------------------------------------------------------------------

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    encode_srgb: bool,
    sample_count: u32,
    particles_supported: bool,

    pipeline_opaque: wgpu::RenderPipeline,
    pipeline_glass: wgpu::RenderPipeline,
    pipeline_particles: wgpu::RenderPipeline,
    pipeline_overlay: wgpu::RenderPipeline,
    pipeline_compute: wgpu::ComputePipeline,

    bind_3d: wgpu::BindGroup,
    bind_particles: wgpu::BindGroup,
    bind_compute: wgpu::BindGroup,
    bind_overlay: wgpu::BindGroup,

    globals_buf: wgpu::Buffer,
    sim_buf: wgpu::Buffer,
    overlay_globals_buf: wgpu::Buffer,

    static_vb: wgpu::Buffer,
    static_ib: wgpu::Buffer,
    static_count: u32,
    glass_vb: wgpu::Buffer,
    glass_ib: wgpu::Buffer,
    glass_count: u32,

    sand_vb: wgpu::Buffer,
    sand_ib: wgpu::Buffer,
    sand_vcap: usize,
    sand_icap: usize,
    overlay_vb: wgpu::Buffer,
    overlay_vcap: usize,

    last_time: Option<f32>,
    was_flowing: bool,
    particle_reset: bool,

    // Caches por quadro: recriar texturas MSAA/profundidade e regenerar
    // a malha da areia e o overlay a cada quadro custava caro no
    // arrasto (flicker e falta de fluidez no Windows real).
    frame_targets: Option<FrameTargets>,
    sand_cache: Option<(SandKey, geometry::SandGeometry)>,
    overlay_cache: Option<(String, Vec<OverlayVertex>)>,
}

/// Texturas MSAA + profundidade reutilizadas entre quadros do mesmo
/// tamanho; só são recriadas quando a janela muda de tamanho.
struct FrameTargets {
    width: u32,
    height: u32,
    _depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    _msaa_tex: Option<wgpu::Texture>,
    msaa_view: Option<wgpu::TextureView>,
}

/// Chave quantizada da malha de areia: mudanças abaixo do limiar não
/// regeneram a geometria na CPU.
#[derive(Clone, Copy, PartialEq, Eq)]
struct SandKey {
    theta_milli: i32,
    amount_milli: i32,
    top_milli: i32,
    flowing: bool,
}

fn create_buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage,
        mapped_at_creation: false,
    })
}

fn upload_mesh(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    mesh: &Mesh,
) -> (wgpu::Buffer, wgpu::Buffer, u32) {
    let vb = create_buffer(
        device,
        label,
        (mesh.vertices.len() * std::mem::size_of::<Vertex>()) as u64,
        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
    );
    let ib = create_buffer(
        device,
        label,
        (mesh.indices.len() * 4) as u64,
        wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
    );
    queue.write_buffer(&vb, 0, bytemuck::cast_slice(&mesh.vertices));
    queue.write_buffer(&ib, 0, bytemuck::cast_slice(&mesh.indices));
    (vb, ib, mesh.indices.len() as u32)
}

fn shader(device: &wgpu::Device, label: &str, source: &str) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    })
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn storage_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    read_only: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl Gpu {
    fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        sample_count: u32,
        particles_supported: bool,
    ) -> Self {
        let encode_srgb = !format.has_srgb_suffix();
        let mod_3d = shader(&device, "ampulheta-3d", shaders::SHADER_3D);
        let mod_particles = if particles_supported {
            shader(&device, "particulas", shaders::SHADER_PARTICLE_RENDER)
        } else {
            shader(
                &device,
                "particulas-fallback",
                shaders::SHADER_PARTICLE_FALLBACK,
            )
        };
        let mod_compute = shader(
            &device,
            "particulas-compute",
            shaders::SHADER_PARTICLE_COMPUTE,
        );
        let mod_overlay = shader(&device, "overlay", shaders::SHADER_OVERLAY);

        // Buffers de uniformes e partículas.
        let globals_buf = create_buffer(
            &device,
            "globals",
            std::mem::size_of::<Globals>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let sim_buf = create_buffer(
            &device,
            "sim",
            std::mem::size_of::<SimParams>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let overlay_globals_buf = create_buffer(
            &device,
            "overlay-globals",
            16,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let particle_buf = create_buffer(
            &device,
            "particulas-estado",
            (PARTICLE_COUNT as u64) * 16,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        );
        // Estado inicial distribuído ao longo do filete (em pé).
        let mut initial = Vec::with_capacity(PARTICLE_COUNT as usize);
        for i in 0..PARTICLE_COUNT {
            let seed = ((i as f32) * 0.618_034).fract();
            let t = ((i as f32) * 0.754_878).fract() * 0.45;
            let ang = seed * std::f32::consts::TAU;
            let rad = 0.0045 * ((i as f32) * 0.569_840).fract().sqrt();
            initial.push([ang.cos() * rad, -t, ang.sin() * rad, seed]);
        }
        queue.write_buffer(&particle_buf, 0, bytemuck::cast_slice(&initial));

        // Layouts e bind groups.
        let layout_3d = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layout-3d"),
            entries: &[uniform_entry(
                0,
                wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            )],
        });
        let bind_3d = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bind-3d"),
            layout: &layout_3d,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buf.as_entire_binding(),
            }],
        });

        let layout_particles = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layout-particulas"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT),
                if particles_supported {
                    storage_entry(1, wgpu::ShaderStages::VERTEX, true)
                } else {
                    uniform_entry(1, wgpu::ShaderStages::VERTEX)
                },
            ],
        });
        let bind_particles = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bind-particulas"),
            layout: &layout_particles,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: if particles_supported {
                        particle_buf.as_entire_binding()
                    } else {
                        sim_buf.as_entire_binding()
                    },
                },
            ],
        });

        let layout_compute = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layout-compute"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::COMPUTE),
                storage_entry(1, wgpu::ShaderStages::COMPUTE, false),
            ],
        });
        let bind_compute = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bind-compute"),
            layout: &layout_compute,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sim_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: particle_buf.as_entire_binding(),
                },
            ],
        });

        let layout_overlay = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("layout-overlay"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::FRAGMENT)],
        });
        let bind_overlay = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bind-overlay"),
            layout: &layout_overlay,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: overlay_globals_buf.as_entire_binding(),
            }],
        });

        let pipeline_layout = |label: &str, layout: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            })
        };
        let pl_3d = pipeline_layout("pl-3d", &layout_3d);
        let pl_particles = pipeline_layout("pl-particulas", &layout_particles);
        let pl_compute = pipeline_layout("pl-compute", &layout_compute);
        let pl_overlay = pipeline_layout("pl-overlay", &layout_overlay);

        // Atributos do vértice 3D.
        let vertex_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 24,
                shader_location: 2,
            },
        ];
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &vertex_attrs,
        };

        let color_target = wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let multisample = wgpu::MultisampleState {
            count: sample_count,
            mask: !0,
            alpha_to_coverage_enabled: false,
        };
        let primitive = wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        };

        let make_3d_pipeline = |label: &str, depth_write: bool, cull: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pl_3d),
                vertex: wgpu::VertexState {
                    module: &mod_3d,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(vertex_layout.clone())],
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: if cull { Some(wgpu::Face::Back) } else { None },
                    ..primitive
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample,
                fragment: Some(wgpu::FragmentState {
                    module: &mod_3d,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(color_target.clone())],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline_opaque = make_3d_pipeline("opacos", true, true);
        // Vidro: depois dos opacos, sem escrever profundidade, sem cull
        // (vê-se a parede de trás através da da frente).
        let pipeline_glass = make_3d_pipeline("vidro", false, false);

        let pipeline_particles = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("particulas"),
            layout: Some(&pl_particles),
            vertex: wgpu::VertexState {
                module: &mod_particles,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..primitive
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &mod_particles,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_target.clone())],
            }),
            multiview_mask: None,
            cache: None,
        });

        let overlay_attrs = [
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 0,
                shader_location: 0,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x2,
                offset: 8,
                shader_location: 1,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 16,
                shader_location: 2,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 32,
                shader_location: 3,
            },
            wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 48,
                shader_location: 4,
            },
        ];
        let pipeline_overlay = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay"),
            layout: Some(&pl_overlay),
            vertex: wgpu::VertexState {
                module: &mod_overlay,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<OverlayVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &overlay_attrs,
                })],
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..primitive
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: &mod_overlay,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(color_target)],
            }),
            multiview_mask: None,
            cache: None,
        });

        let pipeline_compute = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("particulas-compute"),
            layout: Some(&pl_compute),
            module: &mod_compute,
            entry_point: Some("cs_main"),
            compilation_options: Default::default(),
            cache: None,
        });

        // Malhas estáticas.
        let static_mesh = geometry::static_opaque_mesh();
        let (static_vb, static_ib, static_count) =
            upload_mesh(&device, &queue, "estatica", &static_mesh);
        let glass_mesh = geometry::glass_mesh();
        let (glass_vb, glass_ib, glass_count) = upload_mesh(&device, &queue, "vidro", &glass_mesh);

        let sand_vcap = 65_536usize;
        let sand_icap = 196_608usize;
        let sand_vb = create_buffer(
            &device,
            "areia-vb",
            (sand_vcap * std::mem::size_of::<Vertex>()) as u64,
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        );
        let sand_ib = create_buffer(
            &device,
            "areia-ib",
            (sand_icap * 4) as u64,
            wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        );
        let overlay_vcap = 131_072usize;
        let overlay_vb = create_buffer(
            &device,
            "overlay-vb",
            (overlay_vcap * std::mem::size_of::<OverlayVertex>()) as u64,
            wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        );

        Self {
            device,
            queue,
            format,
            encode_srgb,
            sample_count,
            particles_supported,
            pipeline_opaque,
            pipeline_glass,
            pipeline_particles,
            pipeline_overlay,
            pipeline_compute,
            bind_3d,
            bind_particles,
            bind_compute,
            bind_overlay,
            globals_buf,
            sim_buf,
            overlay_globals_buf,
            static_vb,
            static_ib,
            static_count,
            glass_vb,
            glass_ib,
            glass_count,
            sand_vb,
            sand_ib,
            sand_vcap,
            sand_icap,
            overlay_vb,
            overlay_vcap,
            last_time: None,
            was_flowing: false,
            particle_reset: true,
            frame_targets: None,
            sand_cache: None,
            overlay_cache: None,
        }
    }

    fn ensure_sand_capacity(&mut self, verts: usize, indices: usize) {
        if verts > self.sand_vcap {
            self.sand_vcap = verts.next_power_of_two();
            self.sand_vb = create_buffer(
                &self.device,
                "areia-vb",
                (self.sand_vcap * std::mem::size_of::<Vertex>()) as u64,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            );
        }
        if indices > self.sand_icap {
            self.sand_icap = indices.next_power_of_two();
            self.sand_ib = create_buffer(
                &self.device,
                "areia-ib",
                (self.sand_icap * 4) as u64,
                wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            );
        }
    }

    fn ensure_overlay_capacity(&mut self, verts: usize) {
        if verts > self.overlay_vcap {
            self.overlay_vcap = verts.next_power_of_two();
            self.overlay_vb = create_buffer(
                &self.device,
                "overlay-vb",
                (self.overlay_vcap * std::mem::size_of::<OverlayVertex>()) as u64,
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            );
        }
    }

    /// Desenha um quadro em `target` (view já resolvida / final).
    /// `warmup_steps` roda a simulação de partículas antes (offscreen).
    fn render_frame(
        &mut self,
        scene: &SceneState,
        width: u32,
        height: u32,
        target: &wgpu::TextureView,
        warmup_steps: u32,
    ) {
        let theta = scene.rotation_rad + scene.tilt_rad + scene.wobble_rad;
        let cam = camera(theta, scene.lift, width, height);
        let dt = match self.last_time {
            Some(prev) => (scene.time_s - prev).clamp(0.0, 0.05),
            None => 1.0 / 60.0,
        };
        self.last_time = Some(scene.time_s);
        if scene.flowing && !self.was_flowing {
            self.particle_reset = true;
        }
        self.was_flowing = scene.flowing;

        let sand_key = SandKey {
            theta_milli: (theta * 400.0).round() as i32,
            amount_milli: (scene.sand_amount * 1000.0).round() as i32,
            top_milli: (scene.sand_top * 1000.0).round() as i32,
            flowing: scene.flowing,
        };
        let sand = match self.sand_cache.take() {
            Some((key, cached)) if key == sand_key => cached,
            _ => geometry::sand_mesh(scene),
        };
        self.ensure_sand_capacity(sand.mesh.vertices.len(), sand.mesh.indices.len());
        if !sand.mesh.vertices.is_empty() {
            self.queue
                .write_buffer(&self.sand_vb, 0, bytemuck::cast_slice(&sand.mesh.vertices));
            self.queue
                .write_buffer(&self.sand_ib, 0, bytemuck::cast_slice(&sand.mesh.indices));
        }

        let overlay_key = format!(
            "{width}x{height}|{}|{}|{:?}|{:?}",
            (scene.lift * 50.0).round() as i32,
            (theta * 200.0).round() as i32,
            scene.hover_lines,
            scene.panel,
        );
        let overlay = match self.overlay_cache.take() {
            Some((key, cached)) if key == overlay_key => cached,
            _ => build_overlay(scene, width, height, &cam),
        };
        self.ensure_overlay_capacity(overlay.len());
        if !overlay.is_empty() {
            self.queue
                .write_buffer(&self.overlay_vb, 0, bytemuck::cast_slice(&overlay));
        }

        let globals = Globals {
            mvp: cam.mvp,
            model: cam.model,
            cam_pos: [0.0, 0.0, cam.dist, 1.0],
            params: [
                scene.time_s,
                // Partículas somem longe da vertical (filete idem).
                if scene.flowing {
                    let c = theta.cos().abs();
                    let t = ((c - 0.55) / 0.37).clamp(0.0, 1.0);
                    t * t * (3.0 - 2.0 * t)
                } else {
                    0.0
                },
                scene.lift,
                if self.encode_srgb { 1.0 } else { 0.0 },
            ],
            viewport: [
                width as f32 / height.max(1) as f32,
                width as f32,
                height as f32,
                0.0,
            ],
        };
        self.queue
            .write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
        self.queue.write_buffer(
            &self.overlay_globals_buf,
            0,
            bytemuck::cast_slice(&[
                width as f32,
                height as f32,
                if self.encode_srgb { 1.0 } else { 0.0 },
                0.0,
            ]),
        );

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("quadro"),
            });

        // Simulação de partículas (compute) antes do desenho.
        if self.particles_supported && scene.flowing {
            let steps = warmup_steps.max(1);
            for step in 0..steps {
                let sim = SimParams {
                    down: [sand.down[0], sand.down[1], sand.down[2], sand.stream_end_t],
                    params: [
                        if warmup_steps > 0 { 1.0 / 60.0 } else { dt },
                        scene.time_s,
                        1.0,
                        if self.particle_reset && step == 0 {
                            1.0
                        } else {
                            0.0
                        },
                    ],
                };
                self.queue
                    .write_buffer(&self.sim_buf, 0, bytemuck::bytes_of(&sim));
                {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("particulas"),
                        timestamp_writes: None,
                    });
                    pass.set_pipeline(&self.pipeline_compute);
                    pass.set_bind_group(0, &self.bind_compute, &[]);
                    pass.dispatch_workgroups(PARTICLE_COUNT.div_ceil(256), 1, 1);
                }
            }
            self.particle_reset = false;
        } else {
            // Fallback lê os parâmetros da simulação como uniforme.
            let sim = SimParams {
                down: [sand.down[0], sand.down[1], sand.down[2], sand.stream_end_t],
                params: [dt, scene.time_s, 0.0, 0.0],
            };
            self.queue
                .write_buffer(&self.sim_buf, 0, bytemuck::bytes_of(&sim));
        }

        // Texturas MSAA + profundidade: reutilizadas entre quadros do
        // mesmo tamanho (recriar por quadro era custo puro no arrasto).
        let targets_ok = self
            .frame_targets
            .as_ref()
            .map(|t| t.width == width && t.height == height)
            .unwrap_or(false);
        if !targets_ok {
            let size = wgpu::Extent3d {
                width: width.max(1),
                height: height.max(1),
                depth_or_array_layers: 1,
            };
            let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("profundidade"),
                size,
                mip_level_count: 1,
                sample_count: self.sample_count,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
            let (msaa_tex, msaa_view) = if self.sample_count > 1 {
                let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("msaa"),
                    size,
                    mip_level_count: 1,
                    sample_count: self.sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format: self.format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                    texture_binding_view_dimension: None,
                });
                let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
                (Some(tex), Some(view))
            } else {
                (None, None)
            };
            self.frame_targets = Some(FrameTargets {
                width,
                height,
                _depth_tex: depth_tex,
                depth_view,
                _msaa_tex: msaa_tex,
                msaa_view,
            });
        }
        let targets = self.frame_targets.as_ref().unwrap();
        let depth_view = &targets.depth_view;
        let msaa_view = &targets.msaa_view;

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("ampulheta"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: msaa_view.as_ref().unwrap_or(target),
                    depth_slice: None,
                    resolve_target: if msaa_view.is_some() {
                        Some(target)
                    } else {
                        None
                    },
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            // Sombra de contato (primeiro item do overlay) fica atrás:
            // desenhamos o overlay em duas partes — sombra antes do 3D
            // e o restante depois. O builder marca a sombra no início.
            let shadow_verts = overlay_shadow_vertex_count(scene);
            pass.set_pipeline(&self.pipeline_overlay);
            pass.set_bind_group(0, &self.bind_overlay, &[]);
            if shadow_verts > 0 && !overlay.is_empty() {
                pass.set_vertex_buffer(0, self.overlay_vb.slice(..));
                pass.draw(0..shadow_verts, 0..1);
            }

            // Opacos: madeira/latão + areia.
            pass.set_pipeline(&self.pipeline_opaque);
            pass.set_bind_group(0, &self.bind_3d, &[]);
            pass.set_vertex_buffer(0, self.static_vb.slice(..));
            pass.set_index_buffer(self.static_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.static_count, 0, 0..1);
            if !sand.mesh.indices.is_empty() {
                pass.set_vertex_buffer(0, self.sand_vb.slice(..));
                pass.set_index_buffer(self.sand_ib.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..sand.mesh.indices.len() as u32, 0, 0..1);
            }

            // Partículas dentro do vidro, antes do vidro.
            if scene.flowing {
                pass.set_pipeline(&self.pipeline_particles);
                pass.set_bind_group(0, &self.bind_particles, &[]);
                pass.draw(0..6, 0..PARTICLE_COUNT);
            }

            // Vidro por último no 3D, sem escrever profundidade.
            pass.set_pipeline(&self.pipeline_glass);
            pass.set_bind_group(0, &self.bind_3d, &[]);
            pass.set_vertex_buffer(0, self.glass_vb.slice(..));
            pass.set_index_buffer(self.glass_ib.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.glass_count, 0, 0..1);

            // Overlay 2D (painel/hover) sobre tudo.
            if overlay.len() as u32 > shadow_verts {
                pass.set_pipeline(&self.pipeline_overlay);
                pass.set_bind_group(0, &self.bind_overlay, &[]);
                pass.set_vertex_buffer(0, self.overlay_vb.slice(..));
                pass.draw(shadow_verts..overlay.len() as u32, 0..1);
            }
        }
        self.queue.submit([encoder.finish()]);
        self.sand_cache = Some((sand_key, sand));
        self.overlay_cache = Some((overlay_key, overlay));
    }
}

fn overlay_shadow_vertex_count(_scene: &SceneState) -> u32 {
    // A sombra é sempre o primeiro quad do overlay (6 vértices).
    6
}

// ---------------------------------------------------------------------
// Overlay 2D.
// ---------------------------------------------------------------------

fn lin_color(r: f32, g: f32, b: f32, a: f32) -> [f32; 4] {
    [
        (r / 255.0).powf(2.2),
        (g / 255.0).powf(2.2),
        (b / 255.0).powf(2.2),
        a,
    ]
}

struct OverlayBuilder {
    verts: Vec<OverlayVertex>,
    w: f32,
    h: f32,
}

impl OverlayBuilder {
    fn quad(
        &mut self,
        cx: f32,
        cy: f32,
        hw: f32,
        hh: f32,
        kind: f32,
        color: [f32; 4],
        radius: f32,
        border_w: f32,
        border_rgb: [f32; 3],
    ) {
        let corners = [
            (-hw, -hh),
            (hw, -hh),
            (hw, hh),
            (-hw, -hh),
            (hw, hh),
            (-hw, hh),
        ];
        for (lx, ly) in corners {
            self.verts.push(OverlayVertex {
                pos: [(cx + lx) / self.w, (cy + ly) / self.h],
                local: [lx, ly],
                color,
                params: [kind, hw, hh, radius],
                params2: [border_w, border_rgb[0], border_rgb[1], border_rgb[2]],
            });
        }
    }

    fn rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: [f32; 4],
        border_w: f32,
        border: [f32; 4],
    ) {
        self.quad(
            x + w / 2.0,
            y + h / 2.0,
            w / 2.0,
            h / 2.0,
            0.0,
            color,
            radius.min(w / 2.0).min(h / 2.0),
            border_w,
            [border[0], border[1], border[2]],
        );
    }

    fn text_width(&self, text: &str, s: f32) -> f32 {
        let n = text.chars().count() as f32;
        if n == 0.0 {
            0.0
        } else {
            n * 6.0 * s - s
        }
    }

    /// Desenha texto com canto superior esquerdo em (x, y); `s` é o
    /// tamanho de cada pixel do glifo 5x7.
    fn text(&mut self, x: f32, y: f32, s: f32, color: [f32; 4], text: &str) {
        let mut cx = x;
        for c in text.chars() {
            if let Some(rows) = shaders::glyph(c) {
                for (ry, row) in rows.iter().enumerate() {
                    for (rx, px) in row.chars().enumerate() {
                        if px == '#' {
                            let px_cx = cx + (rx as f32 + 0.5) * s;
                            let px_cy = y + (ry as f32 + 0.5) * s;
                            self.quad(
                                px_cx,
                                px_cy,
                                s * 0.52,
                                s * 0.52,
                                2.0,
                                color,
                                s * 0.30,
                                0.0,
                                [0.0; 3],
                            );
                        }
                    }
                }
            }
            cx += 6.0 * s;
        }
    }

    /// Escala reduzida se o texto não couber em `max_w`.
    fn fit_scale(&self, text: &str, s: f32, max_w: f32) -> f32 {
        let w = self.text_width(text, s);
        if w > max_w && w > 0.0 {
            s * max_w / w
        } else {
            s
        }
    }

    fn text_centered(&mut self, cx: f32, y: f32, s: f32, color: [f32; 4], text: &str) {
        let w = self.text_width(text, s);
        self.text(cx - w / 2.0, y, s, color, text);
    }

    fn text_right(&mut self, right: f32, y: f32, s: f32, color: [f32; 4], text: &str) {
        let w = self.text_width(text, s);
        self.text(right - w, y, s, color, text);
    }
}

fn build_overlay(scene: &SceneState, width: u32, height: u32, cam: &Camera) -> Vec<OverlayVertex> {
    let (w, h) = (width.max(1) as f32, height.max(1) as f32);
    let mut b = OverlayBuilder {
        verts: Vec::new(),
        w,
        h,
    };
    let u = (w / 220.0).min(h / 440.0).clamp(0.65, 3.0);

    // --- sombra de contato (primeiro quad, desenhado atrás do 3D) ---
    let lift = scene.lift.clamp(0.0, 1.0);
    let half_w_px = cam.half_ndc.0 * w / 2.0;
    let half_h_px = cam.half_ndc.1 * h / 2.0;
    let shadow_cy = h / 2.0 + half_h_px * 0.99 + lift * 16.0 * u;
    b.quad(
        w / 2.0,
        shadow_cy,
        half_w_px * 0.86 * (1.0 + lift * 0.14),
        (half_h_px * 0.085).max(9.0 * u) * (1.0 + lift * 0.55),
        1.0,
        [0.0, 0.0, 0.0, 0.36 * (1.0 - lift * 0.45)],
        0.0,
        0.0,
        [0.0; 3],
    );

    if let Some(panel) = &scene.panel {
        draw_panel(&mut b, panel, u);
    }

    if let Some(lines) = &scene.hover_lines {
        if !lines.is_empty() {
            let s = 2.05 * u;
            let line_h = 16.5 * u;
            let pad_x = 13.0 * u;
            let pad_y = 9.0 * u;
            let text_w = lines
                .iter()
                .map(|l| b.text_width(l, s))
                .fold(0.0f32, f32::max);
            let pw = text_w + pad_x * 2.0;
            let ph = lines.len() as f32 * line_h + pad_y * 2.0 - (line_h - 7.0 * s);
            let px = (w - pw) / 2.0;
            let py = h - ph - 10.0 * u;
            b.rounded_rect(
                px,
                py,
                pw,
                ph,
                11.0 * u,
                lin_color(18.0, 15.0, 20.0, 0.82),
                1.2 * u,
                lin_color(196.0, 158.0, 96.0, 1.0),
            );
            for (i, line) in lines.iter().enumerate() {
                let color = if i == 0 {
                    lin_color(245.0, 222.0, 180.0, 1.0)
                } else {
                    lin_color(232.0, 228.0, 220.0, 0.92)
                };
                b.text_centered(w / 2.0, py + pad_y + i as f32 * line_h, s, color, line);
            }
        }
    }

    b.verts
}

fn draw_panel(b: &mut OverlayBuilder, panel: &Panel, u: f32) {
    let (w, h) = (b.w, b.h);
    let px = panel.rect.x * w;
    let py = panel.rect.y * h;
    let pw = panel.rect.w * w;
    let ph = panel.rect.h * h;
    if pw < 40.0 || ph < 40.0 {
        return;
    }
    b.rounded_rect(
        px,
        py,
        pw,
        ph,
        14.0 * u,
        lin_color(22.0, 19.0, 26.0, 0.90),
        1.2 * u,
        lin_color(196.0, 158.0, 96.0, 1.0),
    );

    let title_s = 2.25 * u;
    let body_s = 1.85 * u;
    let small_s = 1.55 * u;
    let ink = lin_color(238.0, 233.0, 224.0, 1.0);
    let brass = lin_color(222.0, 184.0, 120.0, 1.0);
    let dim = lin_color(190.0, 184.0, 174.0, 0.85);

    if !panel.title.is_empty() {
        let ts = b.fit_scale(&panel.title, title_s, pw - 24.0 * u);
        b.text_centered(px + pw / 2.0, py + 12.0 * u, ts, brass, &panel.title);
    }
    let rows_top = py + 40.0 * u;
    let footer_h = if panel.footer.is_empty() {
        12.0 * u
    } else {
        30.0 * u
    };
    let rows_bottom = py + ph - footer_h;
    let n = panel.rows.len().max(1);
    let row_h = ((rows_bottom - rows_top) / n as f32).max(18.0 * u);

    let rect_px = |r: &Rect| (r.x * w, r.y * h, r.w * w, r.h * h);

    for (i, row) in panel.rows.iter().enumerate() {
        let (mx, my, mw, mh) = rect_px(&row.minus);
        let (plx, ply, plw, plh) = rect_px(&row.plus);
        let has_buttons = mw > 2.0 && mh > 2.0 && plw > 2.0 && plh > 2.0;
        let cy = if has_buttons {
            my + mh / 2.0
        } else if plh > 2.0 {
            ply + plh / 2.0
        } else {
            rows_top + row_h * (i as f32 + 0.5)
        };

        if panel.hovered_row == Some(i) {
            let hl_h = row_h.min(if mh > 2.0 { mh + 20.0 * u } else { 44.0 * u });
            b.rounded_rect(
                px + 7.0 * u,
                cy - hl_h / 2.0,
                pw - 14.0 * u,
                hl_h,
                8.0 * u,
                lin_color(196.0, 158.0, 96.0, 0.20),
                0.0,
                lin_color(0.0, 0.0, 0.0, 0.0),
            );
        }

        // Rótulo à esquerda (encolhe se não couber).
        let label_max = if row.toggle {
            pw - 14.0 * u
                - 42.0 * u
                - 20.0 * u
                - if row.value.is_empty() {
                    0.0
                } else {
                    b.text_width(&row.value, body_s) + 12.0 * u
                }
        } else if has_buttons {
            mx - px
                - 14.0 * u
                - if row.value.is_empty() {
                    6.0 * u
                } else {
                    b.text_width(&row.value, body_s) + 18.0 * u
                }
        } else {
            pw - 28.0 * u
        };
        let label_s = b.fit_scale(&row.label, body_s, label_max.max(30.0 * u));
        b.text(px + 14.0 * u, cy - 3.5 * label_s, label_s, ink, &row.label);

        if row.toggle {
            // Valor + interruptor liga/desliga.
            let track_w = 42.0 * u;
            let track_h = 21.0 * u;
            let track_x = if plw > 2.0 {
                plx + plw - track_w
            } else {
                px + pw - 14.0 * u - track_w
            };
            let track_y = cy - track_h / 2.0;
            if !row.value.is_empty() {
                b.text_right(
                    track_x - 9.0 * u,
                    cy - 3.5 * body_s,
                    body_s,
                    brass,
                    &row.value,
                );
            }
            let track_color = if row.toggle_on {
                lin_color(166.0, 124.0, 58.0, 0.95)
            } else {
                lin_color(70.0, 66.0, 74.0, 0.95)
            };
            b.rounded_rect(
                track_x,
                track_y,
                track_w,
                track_h,
                track_h / 2.0,
                track_color,
                1.0 * u,
                lin_color(210.0, 190.0, 150.0, 1.0),
            );
            let knob_r = track_h / 2.0 - 2.5 * u;
            let knob_cx = if row.toggle_on {
                track_x + track_w - track_h / 2.0
            } else {
                track_x + track_h / 2.0
            };
            b.quad(
                knob_cx,
                cy,
                knob_r,
                knob_r,
                2.0,
                lin_color(245.0, 238.0, 226.0, 1.0),
                knob_r,
                0.0,
                [0.0; 3],
            );
        } else {
            // Valor antes dos botões; botões - e + nos rects dados.
            let value_right = if has_buttons {
                mx - 9.0 * u
            } else {
                px + pw - 14.0 * u
            };
            if !row.value.is_empty() {
                b.text_right(value_right, cy - 3.5 * body_s, body_s, brass, &row.value);
            }
            if has_buttons {
                for (bx, by, bw, bh, glyph) in [(mx, my, mw, mh, "-"), (plx, ply, plw, plh, "+")] {
                    b.rounded_rect(
                        bx,
                        by,
                        bw,
                        bh,
                        7.0 * u,
                        lin_color(52.0, 44.0, 54.0, 0.95),
                        1.0 * u,
                        lin_color(196.0, 158.0, 96.0, 1.0),
                    );
                    let gs = (bh / 9.0).min(bw / 9.0).max(1.2 * u);
                    b.text_centered(bx + bw / 2.0, by + bh / 2.0 - 3.5 * gs, gs, ink, glyph);
                }
            }
        }
    }

    if !panel.footer.is_empty() {
        let fs = b.fit_scale(&panel.footer, small_s, pw - 20.0 * u);
        b.text_centered(px + pw / 2.0, py + ph - 22.0 * u, fs, dim, &panel.footer);
    }
}

// ---------------------------------------------------------------------
// Inicialização de dispositivo.
// ---------------------------------------------------------------------

fn request_device(adapter: &wgpu::Adapter) -> Result<(wgpu::Device, wgpu::Queue), String> {
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("ampulheta"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        default_queue: Default::default(),
        experimental_features: Default::default(),
        memory_hints: Default::default(),
        trace: Default::default(),
    }))
    .map_err(|e| format!("falha ao criar dispositivo wgpu: {e}"))
}

fn msaa_sample_count(adapter: &wgpu::Adapter, format: wgpu::TextureFormat) -> u32 {
    let flags = adapter.get_texture_format_features(format).flags;
    if flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4) {
        4
    } else {
        1
    }
}

fn particles_supported(adapter: &wgpu::Adapter) -> bool {
    let limits = adapter.limits();
    limits.max_storage_buffers_in_vertex_stage >= 1
        && limits.max_storage_buffers_per_shader_stage >= 1
}

// ---------------------------------------------------------------------
// Renderer de janela.
// ---------------------------------------------------------------------

/// Instância wgpu com DirectComposition no DX12: sem isso a
/// swapchain comum ignora o alfa e aparece o retângulo branco atrás
/// do objeto (a superfície de redirecionamento do GDI).
fn create_instance() -> wgpu::Instance {
    let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle_from_env();
    descriptor.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    wgpu::Instance::new(descriptor)
}

pub struct Renderer {
    window: Arc<winit::window::Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: Gpu,
    width: u32,
    height: u32,
}

impl Renderer {
    pub fn new(window: Arc<winit::window::Window>) -> Result<Self, String> {
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);

        let instance = create_instance();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| format!("falha ao criar superfície wgpu: {e}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("nenhum adaptador gráfico compatível: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        if caps.formats.is_empty() {
            return Err("superfície sem formatos suportados".to_string());
        }
        // Prefere formato sRGB (codificação feita pelo hardware).
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.has_srgb_suffix())
            .unwrap_or(caps.formats[0]);
        // Alfa de verdade, nunca Auto/Inherit (resolvem para Opaque no
        // DX12 e o fundo vira retângulo branco). A saída do shader já
        // é pré-multiplicada, então PreMultiplied é o modo coerente.
        let alpha_mode = [
            wgpu::CompositeAlphaMode::PreMultiplied,
            wgpu::CompositeAlphaMode::PostMultiplied,
        ]
        .into_iter()
        .find(|m| caps.alpha_modes.contains(m))
        .unwrap_or_else(|| {
            eprintln!(
                "superfície sem alfa composto ({:?}); fundo pode ficar opaco",
                caps.alpha_modes
            );
            caps.alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto)
        });
        // Mailbox quando disponível: fila de um quadro, menor latência
        // no arrasto sem tearing; Fifo como reserva.
        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
            wgpu::PresentMode::Mailbox
        } else if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes.first().copied().unwrap_or_default()
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode,
            desired_maximum_frame_latency: 1,
            alpha_mode,
            view_formats: vec![],
        };
        let (device, queue) = request_device(&adapter)?;
        surface.configure(&device, &config);
        let gpu = Gpu::new(
            device,
            queue,
            format,
            msaa_sample_count(&adapter, format),
            particles_supported(&adapter),
        );

        Ok(Self {
            window,
            surface,
            config,
            gpu,
            width,
            height,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        if width == self.width && height == self.height {
            return;
        }
        self.width = width;
        self.height = height;
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.gpu.device, &self.config);
    }

    pub fn render(&mut self, scene: &SceneState) -> Result<(), String> {
        // A janela pode ter nascido em tamanho físico diferente do
        // configurado (DPI/tamanho salvo grande): sincroniza antes de
        // apresentar, senão sobra área sem desenho atrás do objeto.
        let inner = self.window.inner_size();
        if inner.width > 0
            && inner.height > 0
            && (inner.width != self.width || inner.height != self.height)
        {
            self.resize(inner.width, inner.height);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Outdated
            | wgpu::CurrentSurfaceTexture::Lost
            | wgpu::CurrentSurfaceTexture::Validation => {
                self.surface.configure(&self.gpu.device, &self.config);
                return Ok(());
            }
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        self.gpu
            .render_frame(scene, self.width, self.height, &view, 0);
        self.gpu.queue.present(frame);
        let _ = &self.window;
        Ok(())
    }
}

// ---------------------------------------------------------------------
// Renderização offscreen (capturas de avaliação visual).
// ---------------------------------------------------------------------

/// Renderiza a cena fora de tela e devolve RGBA8 (width*height*4),
/// alfa pré-multiplicado sobre transparente.
pub fn render_offscreen(scene: &SceneState, width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 {
        return Err("dimensões inválidas para render_offscreen".to_string());
    }
    let instance = create_instance();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: false,
        compatible_surface: None,
        apply_limit_buckets: false,
    }))
    .map_err(|e| format!("sem adaptador gráfico para render_offscreen: {e}"))?;

    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let sample_count = msaa_sample_count(&adapter, format);
    let supported = particles_supported(&adapter);
    let (device, queue) = request_device(&adapter)?;
    let mut gpu = Gpu::new(device, queue, format, sample_count, supported);

    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    gpu.render_frame(scene, width, height, &view, 24);

    // Leitura de volta com alinhamento de 256 bytes por linha.
    let bytes_per_pixel = 4u32;
    let unpadded = width * bytes_per_pixel;
    let padded = unpadded.div_ceil(256) * 256;
    let readback = create_buffer(
        &gpu.device,
        "readback",
        (padded * height) as u64,
        wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
    );
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("copia"),
        });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &target,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);

    let slice = readback.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = tx.send(result);
    });
    gpu.device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map_err(|e| format!("falha ao aguardar GPU: {e:?}"))?;
    rx.recv()
        .map_err(|_| "canal de leitura fechado".to_string())?
        .map_err(|e| format!("falha ao mapear buffer de leitura: {e}"))?;

    let data = slice
        .get_mapped_range()
        .map_err(|e| format!("falha ao ler buffer mapeado: {e}"))?;
    let mut out = Vec::with_capacity((unpadded * height) as usize);
    for row in 0..height {
        let start = (row * padded) as usize;
        out.extend_from_slice(&data[start..start + unpadded as usize]);
    }
    drop(data);
    readback.unmap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Panel, PanelRow};

    #[test]
    fn overlay_builds_shadow_panel_and_hover() {
        let scene = SceneState {
            hover_lines: Some(vec!["24:59".into(), "Foco".into()]),
            panel: Some(Panel {
                title: "Configuracoes".into(),
                rect: Rect {
                    x: 0.05,
                    y: 0.2,
                    w: 0.9,
                    h: 0.6,
                },
                rows: vec![
                    PanelRow {
                        label: "Foco".into(),
                        value: "25 min".into(),
                        minus: Rect {
                            x: 0.68,
                            y: 0.32,
                            w: 0.1,
                            h: 0.05,
                        },
                        plus: Rect {
                            x: 0.82,
                            y: 0.32,
                            w: 0.1,
                            h: 0.05,
                        },
                        toggle: false,
                        toggle_on: false,
                    },
                    PanelRow {
                        label: "Som".into(),
                        value: "ligado".into(),
                        minus: Rect::default(),
                        plus: Rect {
                            x: 0.82,
                            y: 0.45,
                            w: 0.1,
                            h: 0.05,
                        },
                        toggle: true,
                        toggle_on: true,
                    },
                ],
                hovered_row: Some(0),
                footer: "clique fora para fechar".into(),
            }),
            ..Default::default()
        };
        let cam = camera(0.0, 0.0, 220, 440);
        let verts = build_overlay(&scene, 220, 440, &cam);
        assert!(
            verts.len() > 1000,
            "overlay pequeno demais: {}",
            verts.len()
        );
        assert_eq!(verts.len() % 6, 0);
    }

    /// Capturas de avaliação visual em /tmp (rodar com --ignored).
    /// Compõe sobre fundo xadrez claro para enxergar a transparência.
    #[test]
    #[ignore]
    fn capture_pngs() {
        let scenes: Vec<(&str, SceneState, u32, u32)> = vec![
            (
                "foco-cheio",
                SceneState {
                    sand_amount: 1.0,
                    sand_top: 0.82,
                    flowing: true,
                    time_s: 3.0,
                    hover_lines: Some(vec!["20:31".into(), "Foco".into()]),
                    ..Default::default()
                },
                440,
                880,
            ),
            (
                "pausa-reservatorio",
                SceneState {
                    sand_amount: 0.2,
                    sand_top: 1.0,
                    flowing: false,
                    time_s: 1.0,
                    ..Default::default()
                },
                440,
                880,
            ),
            (
                "deitada",
                SceneState {
                    rotation_rad: std::f32::consts::FRAC_PI_2,
                    sand_amount: 1.0,
                    sand_top: 0.45,
                    flowing: false,
                    time_s: 1.0,
                    ..Default::default()
                },
                880,
                440,
            ),
            (
                "virada",
                SceneState {
                    rotation_rad: std::f32::consts::PI,
                    sand_amount: 1.0,
                    sand_top: 0.9,
                    flowing: true,
                    time_s: 2.0,
                    ..Default::default()
                },
                440,
                880,
            ),
            (
                "painel",
                SceneState {
                    sand_amount: 1.0,
                    sand_top: 0.6,
                    flowing: false,
                    time_s: 1.0,
                    panel: Some(Panel {
                        title: "Configuracoes".into(),
                        rect: Rect {
                            x: 0.04,
                            y: 0.16,
                            w: 0.92,
                            h: 0.68,
                        },
                        rows: vec![
                            PanelRow {
                                label: "Foco".into(),
                                value: "25 min".into(),
                                minus: Rect {
                                    x: 0.66,
                                    y: 0.30,
                                    w: 0.11,
                                    h: 0.055,
                                },
                                plus: Rect {
                                    x: 0.81,
                                    y: 0.30,
                                    w: 0.11,
                                    h: 0.055,
                                },
                                toggle: false,
                                toggle_on: false,
                            },
                            PanelRow {
                                label: "Pausa".into(),
                                value: "5 min".into(),
                                minus: Rect {
                                    x: 0.66,
                                    y: 0.42,
                                    w: 0.11,
                                    h: 0.055,
                                },
                                plus: Rect {
                                    x: 0.81,
                                    y: 0.42,
                                    w: 0.11,
                                    h: 0.055,
                                },
                                toggle: false,
                                toggle_on: false,
                            },
                            PanelRow {
                                label: "Som".into(),
                                value: String::new(),
                                minus: Rect::default(),
                                plus: Rect {
                                    x: 0.81,
                                    y: 0.54,
                                    w: 0.11,
                                    h: 0.055,
                                },
                                toggle: true,
                                toggle_on: true,
                            },
                            PanelRow {
                                label: "Sempre no topo".into(),
                                value: String::new(),
                                minus: Rect::default(),
                                plus: Rect {
                                    x: 0.81,
                                    y: 0.66,
                                    w: 0.11,
                                    h: 0.055,
                                },
                                toggle: true,
                                toggle_on: false,
                            },
                        ],
                        hovered_row: Some(1),
                        footer: "clique fora para fechar".into(),
                    }),
                    ..Default::default()
                },
                440,
                880,
            ),
        ];
        for (name, scene, w, h) in scenes {
            let rgba = render_offscreen(&scene, w, h)
                .unwrap_or_else(|e| panic!("render_offscreen({name}) falhou: {e}"));
            assert_eq!(rgba.len(), (w * h * 4) as usize);
            // Compõe o pré-multiplicado sobre xadrez claro/cinza.
            let mut img = image::RgbaImage::new(w, h);
            for y in 0..h {
                for x in 0..w {
                    let i = ((y * w + x) * 4) as usize;
                    let a = rgba[i + 3] as f32 / 255.0;
                    let bg = if ((x / 24) + (y / 24)) % 2 == 0 {
                        235.0
                    } else {
                        190.0
                    };
                    let comp =
                        |c: u8| -> u8 { (c as f32 + bg * (1.0 - a)).clamp(0.0, 255.0) as u8 };
                    img.put_pixel(
                        x,
                        y,
                        image::Rgba([comp(rgba[i]), comp(rgba[i + 1]), comp(rgba[i + 2]), 255]),
                    );
                }
            }
            let path = format!("/tmp/ampulheta-{name}.png");
            img.save(&path).expect("salvar PNG");
            println!("captura salva: {path}");
        }
    }
}
