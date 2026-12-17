//! Contexto GPU basado en wgpu: inicialización headless y render de prueba.
//!
//! Si no hay adaptador disponible, [`GpuContext::new_headless`] devuelve
//! `None` y el juego puede seguir usando el rasterizador por software.

/// Contexto GPU con dispositivo y cola listos.
pub struct GpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: wgpu::AdapterInfo,
}

impl GpuContext {
    /// Crea el contexto sin ventana. Devuelve None si no hay adaptador.
    pub fn new_headless() -> Option<GpuContext> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(
            instance.request_adapter(&wgpu::RequestAdapterOptions::default()),
        )
        .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("rustball-device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                ..Default::default()
            },
        ))
        .ok()?;
        let adapter_info = adapter.get_info();
        Some(GpuContext {
            device,
            queue,
            adapter_info,
        })
    }

    /// Nombre del adaptador (GPU o software) elegido.
    pub fn adapter_name(&self) -> &str {
        &self.adapter_info.name
    }

    /// Backend de wgpu en uso (DX12, Vulkan, GL...).
    pub fn backend(&self) -> wgpu::Backend {
        self.adapter_info.backend
    }


    /// Renderiza un triángulo a una textura y devuelve los píxeles RGBA.
    pub fn render_test_triangle(&self, width: u32, height: u32) -> Vec<u8> {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("test-target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("test-shader"),
            source: wgpu::ShaderSource::Wgsl(TEST_SHADER.into()),
        });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("test-pipeline"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            cache: None,
            multiview_mask: None,
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("test-encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("test-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.draw(0..3, 0..1);
        }
        let bytes_per_row = width * 4;
        let padded_row = bytes_per_row.div_ceil(256) * 256;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: (padded_row * height) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(data) = slice.get_mapped_range() else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            let start = row * padded_row as usize;
            out.extend_from_slice(&data[start..start + bytes_per_row as usize]);
        }
        drop(data);
        readback.unmap();
        out
    }
    /// Sube un framebuffer RGBA y lo presenta como quad a pantalla completa.
    /// Devuelve los píxeles leídos de vuelta (para testear el camino).
    pub fn present_framebuffer(&self, source: &[u8], width: u32, height: u32) -> Vec<u8> {
        let source_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("source"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &source_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            source,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let source_view = source_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("quad-bind-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("quad-bind-group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("quad-shader"),
            source: wgpu::ShaderSource::Wgsl(QUAD_SHADER.into()),
        });
        let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("quad-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("quad-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            cache: None,
            multiview_mask: None,
        });
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("target"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("present") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..6, 0..1);
        }
        let bytes_per_row = width * 4;
        let padded_row = bytes_per_row.div_ceil(256) * 256;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("present-readback"),
            size: (padded_row * height) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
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
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        self.queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(data) = slice.get_mapped_range() else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            let start = row * padded_row as usize;
            out.extend_from_slice(&data[start..start + bytes_per_row as usize]);
        }
        drop(data);
        readback.unmap();
        out
    }
}

/// Shader WGSL del triángulo de prueba.
const TEST_SHADER: &str = r#"
@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 0.6),
        vec2<f32>(-0.6, -0.6),
        vec2<f32>(0.6, -0.6),
    );
    return vec4<f32>(positions[index], 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.3, 0.2, 1.0);
}
"#;


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_context_renders_a_triangle() {
        let Some(gpu) = GpuContext::new_headless() else {
            // Sin adaptador (sin GPU ni backend software): no es un fallo.
            return;
        };
        let pixels = gpu.render_test_triangle(32, 32);
        assert_eq!(pixels.len(), 32 * 32 * 4);
        // El centro cae dentro del triángulo: debe estar pintado.
        let center = ((16 * 32 + 16) * 4) as usize;
        assert!(
            pixels[center] > 0 || pixels[center + 1] > 0 || pixels[center + 2] > 0,
            "el centro del triángulo debe tener color",
        );
    }

    #[test]
    fn present_framebuffer_roundtrips_pixels() {
        let Some(gpu) = GpuContext::new_headless() else {
            return;
        };
        // Framebuffer 2x2 de un color uniforme (no depende de la orientación).
        let source = vec![128u8, 64, 32, 255].repeat(4);
        let out = gpu.present_framebuffer(&source, 2, 2);
        assert_eq!(out.len(), 16, "debe devolver el mismo tamaño");
        for (a, b) in source.iter().zip(out.iter()) {
            assert!((*a as i32 - *b as i32).abs() <= 2, "color {a} vs {b}");
        }
    }
}

/// Shader WGSL del quad de presentación.
const QUAD_SHADER: &str = r#"
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, 1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 0.0),
    );
    var out: VertexOutput;
    out.position = vec4<f32>(positions[index], 0.0, 1.0);
    out.uv = uvs[index];
    return out;
}

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(source, source_sampler, in.uv);
}
"#;

impl GpuContext {
    /// Crea el contexto para una ventana Win32 existente (HWND).
    pub fn new_for_hwnd(
        hwnd: isize,
        width: u32,
        height: u32,
    ) -> Option<(GpuContext, wgpu::Surface<'static>, wgpu::SurfaceConfiguration)> {
        let instance = wgpu::Instance::default();
        let display = wgpu::rwh::RawDisplayHandle::Windows(wgpu::rwh::WindowsDisplayHandle::new());
        let window = wgpu::rwh::RawWindowHandle::Win32(wgpu::rwh::Win32WindowHandle::new(
            std::num::NonZeroIsize::new(hwnd)?,
        ));
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(display),
                raw_window_handle: window,
            })
        }
        .ok()?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("rustball-window"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults(),
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                ..Default::default()
            },
        ))
        .ok()?;
        let adapter_info = adapter.get_info();
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb))
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            color_space: wgpu::SurfaceColorSpace::Auto,
            view_formats: vec![],
        };
        surface.configure(&device, &config);
        Some((
            GpuContext {
                device,
                queue,
                adapter_info,
            },
            surface,
            config,
        ))
    }
}

impl GpuContext {
    /// Presenta el framebuffer en la surface de la ventana.
    pub fn present_to_surface(
        &self,
        surface: &wgpu::Surface<'static>,
        config: &wgpu::SurfaceConfiguration,
        source: &[u8],
        width: u32,
        height: u32,
    ) -> bool {
        let source_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("frame-source"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &source_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            source,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        );
        let source_view = source_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind_group_layout = self.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("surface-bind-layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("surface-bind-group"),
            layout: &bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&source_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("surface-shader"),
            source: wgpu::ShaderSource::Wgsl(QUAD_SHADER.into()),
        });
        let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("surface-pipeline-layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("surface-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            cache: None,
            multiview_mask: None,
        });
        let frame = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return false,
        };
        let frame_view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let viewport = crate::scale::fit_rect(
            (width, height),
            (config.width.max(1), config.height.max(1)),
        );
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("surface") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("surface-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &frame_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(
                viewport.x as f32,
                viewport.y as f32,
                viewport.width as f32,
                viewport.height as f32,
                0.0,
                1.0,
            );
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..6, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(frame);
        true
    }
}

/// Presentador GPU atado a una ventana: surface configurada y recursos
/// cacheados entre frames (pipeline, bind group y textura fuente).
pub struct GpuPresenter {
    context: GpuContext,
    rgba: Vec<u8>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    source: Option<(wgpu::Texture, wgpu::BindGroup)>,
    source_size: (u32, u32),
    mesh_pipeline: wgpu::RenderPipeline,
    depth: Option<(wgpu::Texture, wgpu::TextureView, u32, u32)>,
    vertex_buffer: Option<(wgpu::Buffer, u64)>,
}

impl GpuPresenter {
    /// Crea el presentador para una ventana nativa. None si no hay GPU.
    pub fn new(hwnd: isize, width: u32, height: u32) -> Option<GpuPresenter> {
        let (context, surface, config) = GpuContext::new_for_hwnd(hwnd, width, height)?;
        let shader = context
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("presenter-shader"),
                source: wgpu::ShaderSource::Wgsl(QUAD_SHADER.into()),
            });
        let bind_group_layout =
            context
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("presenter-bind-layout"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                    ],
                });
        let sampler = context.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("presenter-sampler"),
            // Filtrado lineal: al escalar la imagen se ve suave, no pixelada.
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let pipeline_layout =
            context
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("presenter-pipeline-layout"),
                    bind_group_layouts: &[Some(&bind_group_layout)],
                    immediate_size: 0,
                });
        let pipeline = context
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("presenter-pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: config.format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                cache: None,
                multiview_mask: None,
            });
        let mesh_shader =
            context
                .device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("presenter-mesh-shader"),
                    source: wgpu::ShaderSource::Wgsl(MESH_SHADER.into()),
                });
        let mesh_layout =
            context
                .device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("presenter-mesh-layout"),
                    bind_group_layouts: &[],
                    immediate_size: 0,
                });
        let mesh_pipeline =
            context
                .device
                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("presenter-mesh-pipeline"),
                    layout: Some(&mesh_layout),
                    vertex: wgpu::VertexState {
                        module: &mesh_shader,
                        entry_point: Some("vs_main"),
                        compilation_options: Default::default(),
                        buffers: &[Some(GpuVertex::layout())],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &mesh_shader,
                        entry_point: Some("fs_main"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: config.format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    cache: None,
                    multiview_mask: None,
                });
        Some(GpuPresenter {
            context,
            rgba: Vec::new(),
            surface,
            config,
            pipeline,
            bind_group_layout,
            sampler,
            source: None,
            source_size: (0, 0),
            mesh_pipeline,
            depth: None,
            vertex_buffer: None,
        })
    }

    /// Reconfigura la surface (al cambiar el tamaño de la ventana).
    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.context.device, &self.config);
    }

    /// Reconfigura solo si el tamaño cambió: `WM_SIZE` llega en ráfaga
    /// mientras se arrastra el borde de la ventana.
    pub fn resize_if_needed(&mut self, width: u32, height: u32) {
        if surface_needs_resize((self.config.width, self.config.height), (width, height)) {
            self.resize(width, height);
        }
    }

    /// Tamaño actual de la surface (área de cliente).
    pub fn surface_size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Nombre del adaptador GPU en uso.
    pub fn adapter_name(&self) -> &str {
        self.context.adapter_name()
    }

    /// Prepara (o reutiliza) la textura fuente del tamaño pedido.
    fn ensure_source(&mut self, width: u32, height: u32) {
        if self.source.is_some() && self.source_size == (width, height) {
            return;
        }
        let texture = self
            .context
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("presenter-source"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
            });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self
            .context
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("presenter-bind-group"),
                layout: &self.bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
        self.source = Some((texture, bind_group));
        self.source_size = (width, height);
    }

    /// Presenta el framebuffer por GPU. `false` si hay que caer a software.
    pub fn present(&mut self, fb: &crate::framebuffer::Framebuffer) -> bool {
        let width = fb.width() as u32;
        let height = fb.height() as u32;
        self.rgba.resize((width * height * 4) as usize, 0);
        for (chunk, pixel) in self.rgba.chunks_exact_mut(4).zip(fb.pixels()) {
            let value = *pixel;
            chunk[0] = (value >> 16) as u8;
            chunk[1] = (value >> 8) as u8;
            chunk[2] = value as u8;
            chunk[3] = 255;
        }
        self.ensure_source(width, height);
        let Some((texture, bind_group)) = &self.source else {
            return false;
        };
        self.context.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &self.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let viewport = crate::scale::fit_rect(
            (width, height),
            (self.config.width.max(1), self.config.height.max(1)),
        );
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return false,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("presenter-encoder"),
                });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("presenter-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // La imagen ocupa solo el rectángulo con aspecto preservado: el
            // resto de la surface queda negro (letterbox/pillarbox).
            pass.set_viewport(
                viewport.x as f32,
                viewport.y as f32,
                viewport.width as f32,
                viewport.height as f32,
                0.0,
                1.0,
            );
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, bind_group, &[]);
            pass.draw(0..6, 0..1);
        }
        self.context.queue.submit(Some(encoder.finish()));
        self.context.queue.present(frame);
        true
    }

    /// Prepara (o reutiliza) la textura de profundidad del tamaño de la surface.
    fn ensure_depth(&mut self, width: u32, height: u32) {
        if let Some((_, _, w, h)) = &self.depth {
            if *w == width && *h == height {
                return;
            }
        }
        let texture = self
            .context
            .device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("presenter-depth"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth32Float,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
            });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.depth = Some((texture, view, width, height));
    }

    /// Sube el lote de mallas al vertex buffer, recreándolo solo si no cabe.
    fn ensure_vertices(&mut self, vertices: &[GpuVertex]) {
        let bytes = (vertices.len() * std::mem::size_of::<GpuVertex>()) as u64;
        let capacity = match &self.vertex_buffer {
            Some((_, capacity)) if *capacity >= bytes => *capacity,
            _ => bytes.next_power_of_two().max(4096),
        };
        let recreate = match &self.vertex_buffer {
            Some((_, current)) => *current != capacity,
            None => true,
        };
        if recreate {
            let buffer = self.context.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("presenter-vertices"),
                size: capacity,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.vertex_buffer = Some((buffer, capacity));
        }
        let Some((buffer, _)) = &self.vertex_buffer else {
            return;
        };
        if bytes > 0 {
            self.context.queue.write_buffer(buffer, 0, unsafe {
                std::slice::from_raw_parts(vertices.as_ptr() as *const u8, bytes as usize)
            });
        }
    }

    /// Presenta en un solo frame el framebuffer 2D (HUD y escena por software)
    /// y un lote de mallas 3D: una adquisición de surface, dos pasadas y un
    /// `present`. `false` si hay que caer al rasterizador por software.
    pub fn present_scene(
        &mut self,
        fb: &crate::framebuffer::Framebuffer,
        vertices: &[GpuVertex],
    ) -> bool {
        self.present_scene_with_overlays(fb, vertices, &[])
    }

    /// Igual que [`GpuPresenter::present_scene`] pero recortando las mallas 3D
    /// fuera de los paneles de UI: `overlays` son rectángulos opacos (en
    /// coordenadas del framebuffer lógico, `(x, y, ancho, alto)`) dibujados
    /// encima de la escena. Las mallas se rasterizan sólo en el resto de la
    /// pantalla, así un jugador 3D nunca tapa el menú de pausa, la estrategia
    /// ni el panel de pelota parada.
    pub fn present_scene_with_overlays(
        &mut self,
        fb: &crate::framebuffer::Framebuffer,
        vertices: &[GpuVertex],
        overlays: &[OverlayRect],
    ) -> bool {
        if vertices.is_empty() {
            return self.present(fb);
        }
        let width = fb.width() as u32;
        let height = fb.height() as u32;
        self.rgba.resize((width * height * 4) as usize, 0);
        for (chunk, pixel) in self.rgba.chunks_exact_mut(4).zip(fb.pixels()) {
            let value = *pixel;
            chunk[0] = (value >> 16) as u8;
            chunk[1] = (value >> 8) as u8;
            chunk[2] = value as u8;
            chunk[3] = 255;
        }
        self.ensure_source(width, height);
        self.ensure_depth(self.config.width, self.config.height);
        self.ensure_vertices(vertices);
        let (
            Some((texture, hud_bind_group)),
            Some((_, depth_view, _, _)),
            Some((vertex_buffer, _)),
        ) = (&self.source, &self.depth, &self.vertex_buffer)
        else {
            return false;
        };
        self.context.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &self.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let viewport = crate::scale::fit_rect(
            (width, height),
            (self.config.width.max(1), self.config.height.max(1)),
        );
        // Regiones de la ventana que quedan libres de paneles de UI. Las
        // mallas 3D se dibujan una vez por región con el scissor puesto: el
        // z-buffer es el mismo, así que la escena no cambia fuera del recorte.
        let holes: Vec<OverlayRect> = overlays
            .iter()
            .map(|overlay| overlay_to_target(*overlay, (width, height), viewport))
            .collect();
        let area = (
            viewport.x,
            viewport.y,
            viewport.width as i32,
            viewport.height as i32,
        );
        let regions = visible_regions(area, &holes);
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            _ => return false,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder =
            self.context
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("scene-encoder"),
                });
        // Pasada 1: el framebuffer 2D a pantalla completa.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene-hud-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(
                viewport.x as f32,
                viewport.y as f32,
                viewport.width as f32,
                viewport.height as f32,
                0.0,
                1.0,
            );
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, hud_bind_group, &[]);
            pass.draw(0..6, 0..1);
        }
        // Pasada 2: mallas 3D con z-buffer encima de la escena 2D, recortadas
        // a las regiones que no tapan los paneles de UI.
        if !regions.is_empty() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene-mesh-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // Mismo rectángulo que el HUD: las mallas se proyectan sobre el
            // framebuffer lógico y quedan alineadas con la escena 2D.
            pass.set_viewport(
                viewport.x as f32,
                viewport.y as f32,
                viewport.width as f32,
                viewport.height as f32,
                0.0,
                1.0,
            );
            pass.set_pipeline(&self.mesh_pipeline);
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            for region in regions {
                pass.set_scissor_rect(
                    region.0 as u32,
                    region.1 as u32,
                    region.2 as u32,
                    region.3 as u32,
                );
                pass.draw(0..vertices.len() as u32, 0..1);
            }
        }
        self.context.queue.submit(Some(encoder.finish()));
        self.context.queue.present(frame);
        true
    }
}

/// Rectángulo en píxeles: `(x, y, ancho, alto)`.
pub type OverlayRect = (i32, i32, i32, i32);

/// Lleva un rectángulo del framebuffer lógico al espacio de la ventana.
///
/// Usa el mismo [`crate::scale::FitRect`] que el viewport, así el recorte de
/// las mallas coincide exactamente con lo que se ve en pantalla. Se expande un
/// píxel por lado para no dejar restos del panel por redondeo.
pub fn overlay_to_target(
    overlay: OverlayRect,
    source: (u32, u32),
    target: crate::scale::FitRect,
) -> OverlayRect {
    let sx = target.width as f32 / source.0.max(1) as f32;
    let sy = target.height as f32 / source.1.max(1) as f32;
    let x0 = target.x as f32 + overlay.0 as f32 * sx;
    let y0 = target.y as f32 + overlay.1 as f32 * sy;
    let x1 = target.x as f32 + (overlay.0 + overlay.2.max(0)) as f32 * sx;
    let y1 = target.y as f32 + (overlay.1 + overlay.3.max(0)) as f32 * sy;
    let left = x0.floor() as i32 - 1;
    let top = y0.floor() as i32 - 1;
    let right = x1.ceil() as i32 + 1;
    let bottom = y1.ceil() as i32 + 1;
    (left, top, right - left, bottom - top)
}

/// Regiones de `area` que no caen dentro de ningún rectángulo de `holes`.
///
/// Resta rectángulo por rectángulo: cada agujero parte la región en hasta
/// cuatro pedazos (arriba, abajo, izquierda y derecha). Es lo que usa la
/// pasada de mallas para no dibujar sobre los paneles de UI.
pub fn visible_regions(area: OverlayRect, holes: &[OverlayRect]) -> Vec<OverlayRect> {
    let mut regions = vec![area];
    for hole in holes {
        if hole.2 <= 0 || hole.3 <= 0 {
            continue;
        }
        let mut next = Vec::with_capacity(regions.len());
        for region in regions {
            next.extend(subtract_rect(region, *hole));
        }
        regions = next;
        if regions.is_empty() {
            break;
        }
    }
    regions.retain(|region| region.2 > 0 && region.3 > 0);
    regions
}

/// `region` sin la parte que tapa `hole` (hasta cuatro rectángulos).
fn subtract_rect(region: OverlayRect, hole: OverlayRect) -> Vec<OverlayRect> {
    let (rx, ry, rw, rh) = region;
    let (hx, hy, hw, hh) = hole;
    let left = rx.max(hx);
    let top = ry.max(hy);
    let right = (rx + rw).min(hx + hw);
    let bottom = (ry + rh).min(hy + hh);
    if left >= right || top >= bottom {
        return vec![region];
    }
    let mut out = Vec::with_capacity(4);
    if top > ry {
        out.push((rx, ry, rw, top - ry));
    }
    if bottom < ry + rh {
        out.push((rx, bottom, rw, ry + rh - bottom));
    }
    if left > rx {
        out.push((rx, top, left - rx, bottom - top));
    }
    if right < rx + rw {
        out.push((right, top, rx + rw - right, bottom - top));
    }
    out
}


/// `true` si la surface necesita reconfigurarse para el tamaño pedido.
///
/// Un tamaño cero (ventana minimizada) nunca reconfigura: la surface quedaría
/// inválida y el siguiente cuadro visible volvería a fallar.
fn surface_needs_resize(current: (u32, u32), requested: (u32, u32)) -> bool {
    requested.0 > 0 && requested.1 > 0 && current != requested
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    #[test]
    fn gpu_presenter_rejects_invalid_hwnd() {
        // Sin ventana válida no debe colgar ni romper: devuelve None y el juego cae a software.
        assert!(GpuPresenter::new(0, 640, 480).is_none());
    }

    #[test]
    fn surface_reconfigures_only_on_real_size_changes() {
        assert!(surface_needs_resize((1280, 720), (1920, 1080)));
        assert!(!surface_needs_resize((1920, 1080), (1920, 1080)));
        // Un tamaño 0 (ventana minimizada) no reconfigura.
        assert!(!surface_needs_resize((1280, 720), (0, 0)));
        assert!(!surface_needs_resize((1280, 720), (1280, 0)));
    }
}

/// Vertice para el pipeline de mallas 3D: posicion NDC y color.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuVertex {
    /// Posicion en coordenadas de recorte (x, y en -1..1, z profundidad).
    pub position: [f32; 4],
    /// Color RGBA lineal.
    pub color: [f32; 4],
}

impl GpuVertex {
    pub fn new(position: [f32; 4], color: [f32; 4]) -> GpuVertex {
        GpuVertex { position, color }
    }

    /// Layout del vertex buffer para wgpu.
    pub fn layout() -> wgpu::VertexBufferLayout<'static> {
        wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 1,
                },
            ],
        }
    }
}

/// Shader WGSL del pipeline de mallas.
const MESH_SHADER: &str = r#"
struct VertexInput {
    @location(0) position: vec4<f32>,
    @location(1) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.position = in.position;
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color;
}
"#;


impl GpuContext {
    /// Renderiza un lote de vertices (triangulos) a una textura y devuelve
    /// los pixeles RGBA leidos de vuelta.
    pub fn render_mesh_batch(&self, vertices: &[GpuVertex], width: u32, height: u32) -> Vec<u8> {
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mesh-target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mesh-depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh-vertices"),
            size: (vertices.len() * std::mem::size_of::<GpuVertex>()) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(
            &vertex_buffer,
            0,
            unsafe {
                std::slice::from_raw_parts(
                    vertices.as_ptr() as *const u8,
                    vertices.len() * std::mem::size_of::<GpuVertex>(),
                )
            },
        );
        let shader = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mesh-shader"),
            source: wgpu::ShaderSource::Wgsl(MESH_SHADER.into()),
        });
        let pipeline_layout =
            self.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("mesh-pipeline-layout"),
                    bind_group_layouts: &[],
                    immediate_size: 0,
                });
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("mesh-pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(GpuVertex::layout())],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                cache: None,
                multiview_mask: None,
            });
        let mut encoder =
            self.device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("mesh-encoder"),
                });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("mesh-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_vertex_buffer(0, vertex_buffer.slice(..));
            pass.draw(0..vertices.len() as u32, 0..1);
        }
        let bytes_per_row = width * 4;
        let padded_row = bytes_per_row.div_ceil(256) * 256;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh-readback"),
            size: (padded_row * height) as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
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
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        let Ok(data) = slice.get_mapped_range() else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity((width * height * 4) as usize);
        for row in 0..height as usize {
            let start = row * padded_row as usize;
            out.extend_from_slice(&data[start..start + bytes_per_row as usize]);
        }
        drop(data);
        readback.unmap();
        out
    }
}


use crate::pitch::{Camera, Vec3};
use crate::raster3d::{
    corner_color, rotate_normal, smooth_vertex_normals, Lighting, Mesh3, Transform3,
};

/// Convierte una malla 3D transformada a vértices listos para el pipeline GPU.
pub fn mesh_to_gpu_vertices(
    mesh: &Mesh3,
    transform: &Transform3,
    camera: &Camera,
    viewport: (u32, u32),
    lighting: &Lighting,
) -> Vec<GpuVertex> {
    let (width, height) = (viewport.0 as f32, viewport.1 as f32);
    let mut out = Vec::new();
    // Normales suavizadas una sola vez por malla (mismo criterio que el
    // rasterizador por software).
    let vertex_normals = smooth_vertex_normals(mesh);
    let forward = (camera.target - camera.eye).normalized_or(Vec3::new(0.0, 1.0, 0.0));
    for (triangle, color) in mesh.triangles.iter().zip(mesh.colors.iter()) {
        let points = [triangle[0], triangle[1], triangle[2]]
            .map(|index| transform.apply(mesh.vertices[index as usize]));
        let projected = points.map(|point| camera.project_point(point, viewport));
        let (Some(a), Some(b), Some(c)) = (projected[0], projected[1], projected[2]) else {
            continue;
        };
        let u = Vec3::new(
            points[1].x - points[0].x,
            points[1].y - points[0].y,
            points[1].z - points[0].z,
        );
        let v = Vec3::new(
            points[2].x - points[0].x,
            points[2].y - points[0].y,
            points[2].z - points[0].z,
        );
        let normal = Vec3::new(
            u.y * v.z - u.z * v.y,
            u.z * v.x - u.x * v.z,
            u.x * v.y - u.y * v.x,
        )
        .normalized_or(Vec3::new(0.0, 0.0, 1.0));
        let centroid = Vec3::new(
            (points[0].x + points[1].x + points[2].x) / 3.0,
            (points[0].y + points[1].y + points[2].y) / 3.0,
            (points[0].z + points[1].z + points[2].z) / 3.0,
        );
        let view = (camera.eye - centroid).normalized_or(Vec3::new(0.0, 0.0, 1.0));
        let fog = lighting.fog_factor((centroid - camera.eye).dot(forward));
        for (corner, point) in [a, b, c].into_iter().enumerate() {
            let vertex_normal = vertex_normals
                .get(triangle[corner] as usize)
                .copied()
                .map(|n| rotate_normal(n, transform.yaw))
                .unwrap_or(normal);
            let shaded = corner_color(vertex_normal, normal, view, lighting, *color, fog);
            let rgba = [
                shaded[0] / 255.0,
                shaded[1] / 255.0,
                shaded[2] / 255.0,
                1.0,
            ];
            let ndc_x = (point.x as f32 / width) * 2.0 - 1.0;
            let ndc_y = 1.0 - (point.y as f32 / height) * 2.0;
            let ndc_z = (point.depth / 600.0).clamp(0.0, 1.0);
            out.push(GpuVertex::new([ndc_x, ndc_y, ndc_z, 1.0], rgba));
        }
    }
    out
}


#[cfg(test)]
mod projection_tests {
    use super::*;

    #[test]
    fn mesh_projects_to_ndc_vertices() {
        let camera = Camera::broadcast(rb_core::math::Vec2::new(52.5, 34.0));
        let mesh = Mesh3::cuboid(Vec3::new(2.0, 2.0, 2.0), crate::color::Color::RED);
        let transform = Transform3::at(Vec3::new(52.5, 34.0, 1.0));
        let vertices = mesh_to_gpu_vertices(
            &mesh,
            &transform,
            &camera,
            (1280, 720),
            &Lighting::default(),
        );
        assert!(!vertices.is_empty());
        assert_eq!(vertices.len() % 3, 0);
        for vertex in &vertices {
            assert!(vertex.position[0] >= -1.01 && vertex.position[0] <= 1.01);
            assert!(vertex.position[1] >= -1.01 && vertex.position[1] <= 1.01);
            assert!(vertex.position[2] >= 0.0 && vertex.position[2] <= 1.0);
            assert_eq!(vertex.color[3], 1.0);
        }
    }

    #[test]
    fn gpu_vertices_follow_the_shared_lighting_and_fog() {
        // El camino GPU consume la misma `Lighting` que el rasterizador por
        // software: si cambia el ambiente o la niebla, los colores cambian.
        let camera = Camera::broadcast(rb_core::math::Vec2::new(52.5, 34.0));
        let mesh = Mesh3::cuboid(Vec3::new(2.0, 2.0, 2.0), crate::color::Color::rgb(120, 120, 120));
        let transform = Transform3::at(Vec3::new(52.5, 34.0, 1.0));
        let brightness = |vertices: &[GpuVertex]| {
            vertices
                .iter()
                .map(|v| v.color[0] + v.color[1] + v.color[2])
                .sum::<f32>()
        };
        let base = mesh_to_gpu_vertices(
            &mesh,
            &transform,
            &camera,
            (1280, 720),
            &Lighting::default(),
        );
        let brighter = mesh_to_gpu_vertices(
            &mesh,
            &transform,
            &camera,
            (1280, 720),
            &Lighting {
                ambient: 1.0,
                ..Lighting::default()
            },
        );
        assert!(brightness(&brighter) > brightness(&base), "más ambiente debe aclarar");

        let fogged = mesh_to_gpu_vertices(
            &mesh,
            &transform,
            &camera,
            (1280, 720),
            &Lighting {
                fog_start: 0.0,
                fog_end: 1.0,
                ..Lighting::default()
            },
        );
        assert_eq!(fogged.len(), base.len());
        assert!(
            fogged
                .iter()
                .zip(base.iter())
                .any(|(a, b)| a.color != b.color),
            "la niebla debe cambiar los colores del camino GPU"
        );
    }
}


    #[test]
    fn mesh_batch_respects_depth() {
        let Some(gpu) = GpuContext::new_headless() else {
            return;
        };
        let mut vertices = Vec::new();
        // Triángulo lejano (azul, z alto).
        for (p, c) in [
            ([-0.8, -0.8, 0.9, 1.0], [0.0, 0.0, 1.0, 1.0]),
            ([0.8, -0.8, 0.9, 1.0], [0.0, 0.0, 1.0, 1.0]),
            ([0.0, 0.8, 0.9, 1.0], [0.0, 0.0, 1.0, 1.0]),
        ] {
            vertices.push(GpuVertex::new(p, c));
        }
        // Triángulo cercano (rojo, z bajo) encima.
        for (p, c) in [
            ([-0.8, -0.8, 0.1, 1.0], [1.0, 0.0, 0.0, 1.0]),
            ([0.8, -0.8, 0.1, 1.0], [1.0, 0.0, 0.0, 1.0]),
            ([0.0, 0.8, 0.1, 1.0], [1.0, 0.0, 0.0, 1.0]),
        ] {
            vertices.push(GpuVertex::new(p, c));
        }
        let pixels = gpu.render_mesh_batch(&vertices, 32, 32);
        let center = ((16 * 32 + 16) * 4) as usize;
        assert!(pixels[center] > 200, "el rojo cercano debe tapar al azul");
        assert!(pixels[center + 2] < 50, "el azul lejano no debe verse en el centro");
    }

#[cfg(test)]
mod overlay_clip_tests {
    use super::*;

    fn area_of(regions: &[OverlayRect]) -> i32 {
        regions.iter().map(|region| region.2 * region.3).sum()
    }

    #[test]
    fn no_overlays_keeps_the_whole_area() {
        let regions = visible_regions((0, 0, 1280, 720), &[]);
        assert_eq!(regions, vec![(0, 0, 1280, 720)]);
    }

    #[test]
    fn a_centered_panel_is_cut_into_four_regions() {
        let panel = (200, 100, 400, 300);
        let regions = visible_regions((0, 0, 800, 600), &[panel]);
        assert_eq!(regions.len(), 4);
        // Nada de lo que queda dibuja dentro del panel...
        for (x, y, w, h) in &regions {
            let overlaps = *x < panel.0 + panel.2
                && *x + *w > panel.0
                && *y < panel.1 + panel.3
                && *y + *h > panel.1;
            assert!(!overlaps, "la región {x},{y},{w},{h} pisa el panel");
        }
        // ...y el área total es la de la pantalla menos la del panel.
        assert_eq!(area_of(&regions), 800 * 600 - 400 * 300);
    }

    #[test]
    fn a_fullscreen_overlay_leaves_nothing() {
        assert!(visible_regions((0, 0, 1280, 720), &[(0, 0, 1280, 720)]).is_empty());
    }

    #[test]
    fn overlapping_overlays_do_not_duplicate_area() {
        let regions = visible_regions(
            (0, 0, 100, 100),
            &[(10, 10, 30, 30), (25, 25, 30, 30), (0, 0, 5, 5)],
        );
        // Unión de los tres agujeros: 900 + 900 - 225 (solape) + 25.
        assert_eq!(area_of(&regions), 100 * 100 - (900 + 900 - 225 + 25));
        for region in &regions {
            assert!(region.2 > 0 && region.3 > 0);
        }
    }

    #[test]
    fn empty_holes_are_ignored() {
        let regions = visible_regions((0, 0, 10, 10), &[(2, 2, 0, 5), (3, 3, 5, 0)]);
        assert_eq!(regions, vec![(0, 0, 10, 10)]);
    }

    #[test]
    fn overlays_map_through_the_letterbox_viewport() {
        // Framebuffer 1280x720 dentro de una ventana 1024x768: letterbox.
        let viewport = crate::scale::fit_rect((1280, 720), (1024, 768));
        let mapped = overlay_to_target((0, 0, 1280, 720), (1280, 720), viewport);
        // El rectángulo mapeado cubre el viewport (con el margen de un píxel).
        assert!(mapped.0 <= viewport.x);
        assert!(mapped.1 <= viewport.y);
        assert!(mapped.0 + mapped.2 >= viewport.x + viewport.width as i32);
        assert!(mapped.1 + mapped.3 >= viewport.y + viewport.height as i32);
        // Un panel centrado sigue centrado en la ventana.
        let center = overlay_to_target((640, 360, 0, 0), (1280, 720), viewport);
        assert!((center.0 - 512).abs() <= 2);
        assert!((center.1 - 384).abs() <= 2);
    }
}
