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
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rustball-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
            ..Default::default()
        }))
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
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("test-shader"),
                source: wgpu::ShaderSource::Wgsl(TEST_SHADER.into()),
            });
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        self.present_framebuffer_with_post(source, width, height, GpuPostParams::NEUTRAL)
    }

    /// Igual que [`GpuContext::present_framebuffer`] pero aplicando el
    /// post-proceso en el shader del quad (el mismo que usa el presentador).
    pub fn present_framebuffer_with_post(
        &self,
        source: &[u8],
        width: u32,
        height: u32,
        post: GpuPostParams,
    ) -> Vec<u8> {
        let source_texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("source"),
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
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let source_view = source_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind_group_layout =
            self.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("quad-shader"),
                source: wgpu::ShaderSource::Wgsl(quad_shader().into()),
            });
        let post_layout = post_bind_group_layout(&self.device);
        let (post_buffer, post_bind_group) = create_post_uniforms(&self.device, &post_layout);
        write_post_uniforms(
            &self.queue,
            &post_buffer,
            &PostUniforms::new(&post, (width, height)),
        );
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("quad-pipeline-layout"),
                bind_group_layouts: &[Some(&bind_group_layout), Some(&post_layout)],
                immediate_size: 0,
            });
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present"),
            });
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
            pass.set_bind_group(1, &post_bind_group, &[]);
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

    #[test]
    fn shader_post_grades_the_presented_frame_on_the_gpu() {
        let Some(gpu) = GpuContext::new_headless() else {
            return;
        };
        let source = vec![128u8, 128, 128, 255].repeat(4);
        let neutral = gpu.present_framebuffer(&source, 2, 2);
        for (a, b) in source.iter().zip(neutral.iter()) {
            assert!((*a as i32 - *b as i32).abs() <= 2, "neutro {a} vs {b}");
        }
        // Con tinte cálido el shader sube el rojo y baja el azul.
        let warm = gpu.present_framebuffer_with_post(
            &source,
            2,
            2,
            GpuPostParams::for_scene(
                crate::post::PostStyle::graded(),
                (crate::color::Color::BLACK, 0.0),
                0.0,
                0.0,
            ),
        );
        let (r, g, b) = (warm[0] as i32, warm[1] as i32, warm[2] as i32);
        assert!(
            r > b,
            "el grade cálido debe subir el rojo: r {r} g {g} b {b}"
        );
    }
}

// ---------------------------------------------------------------------------
// Post-proceso en shader
// ---------------------------------------------------------------------------

/// Ajustes de post-proceso que el presentador GPU aplica en el shader.
///
/// Es la versión de una sola pasada de [`crate::post::apply_post`] más el tinte
/// del clima, el velo/fade y la atenuación de las mallas 3D. El camino de
/// software sigue usando `apply_post`/`apply_edge_aa_in` en CPU; el de GPU deja
/// de hacerlo y pasa estos parámetros a los shaders, así el fondo 2D y las
/// mallas 3D reciben el mismo tratamiento y en el orden correcto.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GpuPostParams {
    /// Grade (contraste, saturación, levante, temperatura) y viñeta.
    pub style: crate::post::PostStyle,
    /// Color del tinte de clima (ver [`crate::weather::WeatherMood::tint`]).
    pub weather_tint: crate::color::Color,
    /// Fuerza del tinte de clima (0 = sin tinte).
    pub weather_strength: f32,
    /// Velo a negro (0 = nada, 1 = negro): fundidos y transiciones.
    pub fade: f32,
    /// Atenuación extra de las mallas 3D (pausa): 0 = intactas, 1 = negras.
    pub mesh_attenuation: f32,
    /// Fuerza del bloom del quad de presentación (0 = apagado). El resplandor
    /// sale de las zonas claras del cuadro que ya se presentó: torres de luz,
    /// charcos y reflejos sangran sin una pasada extra de blur.
    pub bloom: f32,
    /// DOF suave y estela de movimiento por toma (ver [`crate::post::CameraFx`]).
    pub camera_fx: crate::post::CameraFx,
}

impl GpuPostParams {
    /// Sin post: el shader deja la imagen como está (comportamiento previo).
    pub const NEUTRAL: GpuPostParams = GpuPostParams {
        style: crate::post::PostStyle::OFF,
        weather_tint: crate::color::Color::BLACK,
        weather_strength: 0.0,
        fade: 0.0,
        mesh_attenuation: 0.0,
        bloom: 0.0,
        camera_fx: crate::post::CameraFx::OFF,
    };

    /// Ajustes para un cuadro de partido a partir del estilo de post y el
    /// tinte del clima.
    pub fn for_scene(
        style: crate::post::PostStyle,
        weather_tint: (crate::color::Color, f32),
        fade: f32,
        mesh_attenuation: f32,
    ) -> GpuPostParams {
        GpuPostParams {
            style,
            weather_tint: weather_tint.0,
            weather_strength: weather_tint.1,
            fade,
            mesh_attenuation,
            bloom: 0.0,
            camera_fx: crate::post::CameraFx::OFF,
        }
    }

    /// Enciende el bloom del quad de presentación con la fuerza dada (0..1).
    ///
    /// Es una sola pasada de 8 muestras sobre la textura ya presentada, así el
    /// costo es bajo; se apaga por defecto para que el camino de CPU y los
    /// tests de paridad sigan idénticos.
    pub fn with_bloom(mut self, bloom: f32) -> GpuPostParams {
        self.bloom = if bloom.is_finite() {
            bloom.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// Ajusta el DOF y la estela de movimiento del cuadro (0 = apagados).
    pub fn with_camera_fx(mut self, fx: crate::post::CameraFx) -> GpuPostParams {
        self.camera_fx = fx.sane();
        self
    }

    /// Referencia en CPU del cálculo del shader, con la misma matemática en
    /// coma flotante. Sirve para verificar sin GPU que el shader reproduce a
    /// [`crate::post::apply_post`] (con bloom apagado: el resplandor necesita
    /// los píxeles vecinos) y que la malla recibe el mismo grade que el fondo.
    pub fn apply_pixel(
        &self,
        rgb: [u8; 3],
        uv: (f32, f32),
        viewport: (u32, u32),
        attenuation: f32,
    ) -> [u8; 3] {
        let style = self.style.sane();
        let mut color = [
            rgb[0] as f32 / 255.0,
            rgb[1] as f32 / 255.0,
            rgb[2] as f32 / 255.0,
        ];
        // Grade: mismo pivote, escala y ganancias por canal que apply_post.
        let scale = style.contrast * style.saturation;
        let gains = [
            1.0 + style.warmth * 0.16,
            1.0 + style.warmth * 0.03,
            1.0 - style.warmth * 0.15,
        ];
        for (channel, value) in color.iter_mut().enumerate() {
            *value = (*value - 0.40) * scale + 0.40 + style.lift;
            *value *= gains[channel];
        }
        // Tinte de clima.
        let strength = if self.weather_strength.is_finite() {
            self.weather_strength.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let tint = [
            self.weather_tint.r() as f32 / 255.0,
            self.weather_tint.g() as f32 / 255.0,
            self.weather_tint.b() as f32 / 255.0,
        ];
        for (channel, value) in color.iter_mut().enumerate() {
            let tinted = *value * tint[channel] + tint[channel] * 0.08;
            *value += (tinted - *value) * strength;
        }
        // Viñeta normalizada por la esquina, igual que el camino software.
        let (width, height) = (viewport.0.max(1) as f32, viewport.1.max(1) as f32);
        let dx = (uv.0 - 0.5) * width;
        let dy = (uv.1 - 0.5) * height;
        let (cx, cy) = (width * 0.5, height * 0.5);
        let distance = (dx * dx + dy * dy) / (cx * cx + cy * cy).max(1.0);
        let mask = (1.0 - style.vignette * distance.min(1.0)).clamp(0.0, 1.0);
        let fade = if self.fade.is_finite() {
            self.fade.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let attenuation = if attenuation.is_finite() {
            attenuation.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let factor = mask * (1.0 - fade) * (1.0 - attenuation);
        color.map(|value| (value.clamp(0.0, 1.0) * factor * 255.0 + 0.5) as u8)
    }
}

/// Uniformes del shader de post: mismo layout que `PostUniforms` en WGSL.
///
/// `repr(C)` con el relleno explícito para que `weather_tint` (vec4 en WGSL)
/// caiga en el offset 48 que exige la alineación de 16 bytes.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct PostUniforms {
    viewport: [f32; 2],
    contrast: f32,
    saturation: f32,
    lift: f32,
    warmth: f32,
    vignette: f32,
    fade: f32,
    mesh_attenuation: f32,
    bloom: f32,
    dof: f32,
    focus: f32,
    band: f32,
    motion: f32,
    motion_dir: [f32; 2],
    weather_tint: [f32; 4],
}

impl PostUniforms {
    /// Empaqueta los parámetros para el shader de un cuadro del tamaño dado.
    fn new(params: &GpuPostParams, viewport: (u32, u32)) -> PostUniforms {
        let style = params.style.sane();
        let unit = |value: f32| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        PostUniforms {
            viewport: [viewport.0.max(1) as f32, viewport.1.max(1) as f32],
            contrast: style.contrast,
            saturation: style.saturation,
            lift: style.lift,
            warmth: style.warmth,
            vignette: style.vignette,
            fade: unit(params.fade),
            mesh_attenuation: unit(params.mesh_attenuation),
            bloom: unit(params.bloom),
            dof: params.camera_fx.sane().dof,
            focus: params.camera_fx.sane().focus_y,
            band: params.camera_fx.sane().focus_band,
            motion: params.camera_fx.sane().motion,
            motion_dir: params.camera_fx.sane().motion_dir,
            weather_tint: [
                params.weather_tint.r() as f32 / 255.0,
                params.weather_tint.g() as f32 / 255.0,
                params.weather_tint.b() as f32 / 255.0,
                unit(params.weather_strength),
            ],
        }
    }
}

/// Layout del bind group 1: los uniformes de post compartidos por los shaders.
fn post_bind_group_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("post-bind-layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}

/// Crea el buffer de uniformes de post y su bind group.
fn create_post_uniforms(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("post-uniforms"),
        size: std::mem::size_of::<PostUniforms>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("post-bind-group"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &buffer,
                offset: 0,
                size: None,
            }),
        }],
    });
    (buffer, bind_group)
}

/// Sube los uniformes de post al buffer del bind group.
fn write_post_uniforms(queue: &wgpu::Queue, buffer: &wgpu::Buffer, data: &PostUniforms) {
    queue.write_buffer(buffer, 0, unsafe {
        std::slice::from_raw_parts(
            data as *const PostUniforms as *const u8,
            std::mem::size_of::<PostUniforms>(),
        )
    });
}

/// WGSL compartido del post-proceso en shader.
///
/// Repite la matemática de [`crate::post::apply_post`] (grade por contraste,
/// saturación, levante y temperatura; viñeta normalizada por el viewport;
/// tinte de clima) más el velo/fade y la atenuación de las mallas. Lo usan
/// tanto el quad de presentación (fondo 2D) como el pipeline de mallas 3D, así
/// ambos reciben exactamente el mismo tratamiento en un solo pase.
const POST_WGSL: &str = r#"
struct PostUniforms {
    viewport: vec2<f32>,
    contrast: f32,
    saturation: f32,
    lift: f32,
    warmth: f32,
    vignette: f32,
    fade: f32,
    mesh_attenuation: f32,
    bloom: f32,
    dof: f32,
    focus: f32,
    band: f32,
    motion: f32,
    motion_dir: vec2<f32>,
    weather_tint: vec4<f32>,
};

@group(1) @binding(0) var<uniform> post: PostUniforms;

fn post_grade(color: vec3<f32>) -> vec3<f32> {
    let scale = post.contrast * post.saturation;
    var c = (color - vec3<f32>(0.40)) * scale + vec3<f32>(0.40) + vec3<f32>(post.lift);
    c = c * vec3<f32>(
        1.0 + post.warmth * 0.16,
        1.0 + post.warmth * 0.03,
        1.0 - post.warmth * 0.15,
    );
    return c;
}

fn post_apply(color: vec3<f32>, uv: vec2<f32>, attenuation: f32) -> vec3<f32> {
    var c = post_grade(color);
    // Tinte del clima (mismo color y fuerza que WeatherMood::tint en CPU).
    c = mix(c, c * post.weather_tint.rgb + post.weather_tint.rgb * 0.08, post.weather_tint.a);
    // Viñeta: distancia al cuadrado normalizada por la esquina, igual que el
    // camino software.
    let dx = (uv.x - 0.5) * post.viewport.x;
    let dy = (uv.y - 0.5) * post.viewport.y;
    let cx = post.viewport.x * 0.5;
    let cy = post.viewport.y * 0.5;
    let distance = (dx * dx + dy * dy) / max(cx * cx + cy * cy, 1.0);
    let mask = clamp(1.0 - post.vignette * min(distance, 1.0), 0.0, 1.0);
    // Velo/fade global y atenuación (pausa) sólo de las mallas 3D.
    c = c * mask * (1.0 - post.fade) * (1.0 - attenuation);
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}
"#;

/// Cuerpo del shader del quad de presentación.
const QUAD_BODY: &str = r#"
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

/// Resplandor barato: anillo de 8 muestras de la textura presentada, con paso
/// de brillo alto, sumado sobre el color base. Una sola pasada, sin blur
/// separable ni textura intermedia.
fn bloom_glow(uv: vec2<f32>) -> vec3<f32> {
    let texel = vec2<f32>(2.0) / max(post.viewport, vec2<f32>(1.0));
    var glow = vec3<f32>(0.0);
    for (var i = 0; i < 8; i = i + 1) {
        let angle = f32(i) * 0.7853982;
        let offset = vec2<f32>(cos(angle), sin(angle)) * texel;
        let sample_rgb = textureSample(source, source_sampler, uv + offset).rgb;
        // Paso de brillo: sólo lo que ya está cerca de saturar aporta.
        glow = glow + max(sample_rgb - vec3<f32>(0.55), vec3<f32>(0.0));
    }
    return glow * 0.125;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let sampled = textureSample(source, source_sampler, in.uv);
    var color = sampled.rgb;
    // DOF suave (fuera de la banda de foco) y estela de movimiento (dentro de
    // la banda de figuras). Sin efecto no se hace ninguna muestra extra: la
    // rama depende sólo de uniformes, no de uv.
    if (post.dof > 0.0 || post.motion > 0.0) {
        let texel = vec2<f32>(1.0) / max(post.viewport, vec2<f32>(1.0));
        let distance = abs(in.uv.y - post.focus);
        // Sólo el fondo por encima de la banda de foco: el césped de adelante
        // es liso y desenfocarlo no aporta.
        let above = post.focus - post.band - in.uv.y;
        let outside = clamp(above / max(post.focus - post.band, 0.01), 0.0, 1.0);
        let dof_weight = post.dof * outside;
        let motion_weight = post.motion * select(0.0, 1.0, distance <= post.band);
        let dof_offset = vec2<f32>(dof_weight * 6.0, 0.0) * texel;
        let motion_offset = post.motion_dir * motion_weight * 4.0 * texel;
        let blur = (
            sampled.rgb * 2.0
            + textureSample(source, source_sampler, in.uv - dof_offset).rgb
            + textureSample(source, source_sampler, in.uv + dof_offset).rgb
            + textureSample(source, source_sampler, in.uv - motion_offset).rgb
            + textureSample(source, source_sampler, in.uv + motion_offset).rgb
        ) / 6.0;
        color = mix(color, blur, max(dof_weight, motion_weight));
    }
    if (post.bloom > 0.0) {
        color = color + bloom_glow(in.uv) * post.bloom;
    }
    // El quad de fondo no es una malla: sin atenuación extra.
    return vec4<f32>(post_apply(color, in.uv, 0.0), sampled.a);
}
"#;

/// Shader WGSL del quad de presentación, con el post-proceso incluido.
fn quad_shader() -> String {
    format!("{POST_WGSL}\n{QUAD_BODY}")
}

impl GpuContext {
    /// Crea el contexto para una ventana Win32 existente (HWND).
    pub fn new_for_hwnd(
        hwnd: isize,
        width: u32,
        height: u32,
    ) -> Option<(
        GpuContext,
        wgpu::Surface<'static>,
        wgpu::SurfaceConfiguration,
    )> {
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
        Self::from_surface(instance, surface, width, height)
    }

    /// Crea el contexto para una surface sobre handles nativos crudos.
    ///
    /// En Linux son los handles de winit (Xlib/Xcb/Wayland); wgpu elige el
    /// backend (Vulkan/GL) según lo disponible en la máquina.
    pub fn new_for_raw_handles(
        raw_display_handle: wgpu::rwh::RawDisplayHandle,
        raw_window_handle: wgpu::rwh::RawWindowHandle,
        width: u32,
        height: u32,
    ) -> Option<(
        GpuContext,
        wgpu::Surface<'static>,
        wgpu::SurfaceConfiguration,
    )> {
        let instance = wgpu::Instance::default();
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_display_handle),
                raw_window_handle,
            })
        }
        .ok()?;
        Self::from_surface(instance, surface, width, height)
    }

    /// Resto de la creación: adapter, device, formato y configuración.
    fn from_surface(
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        width: u32,
        height: u32,
    ) -> Option<(
        GpuContext,
        wgpu::Surface<'static>,
        wgpu::SurfaceConfiguration,
    )> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("rustball-window"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
            ..Default::default()
        }))
        .ok()?;
        let adapter_info = adapter.get_info();
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| {
                matches!(
                    f,
                    wgpu::TextureFormat::Bgra8UnormSrgb | wgpu::TextureFormat::Rgba8UnormSrgb
                )
            })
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
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let source_view = source_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = self.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let bind_group_layout =
            self.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("surface-shader"),
                source: wgpu::ShaderSource::Wgsl(quad_shader().into()),
            });
        let post_layout = post_bind_group_layout(&self.device);
        let (post_buffer, post_bind_group) = create_post_uniforms(&self.device, &post_layout);
        write_post_uniforms(
            &self.queue,
            &post_buffer,
            &PostUniforms::new(&GpuPostParams::NEUTRAL, (width, height)),
        );
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("surface-pipeline-layout"),
                bind_group_layouts: &[Some(&bind_group_layout), Some(&post_layout)],
                immediate_size: 0,
            });
        let pipeline = self
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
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
        let viewport =
            crate::scale::fit_rect((width, height), (config.width.max(1), config.height.max(1)));
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("surface"),
            });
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
            pass.set_bind_group(1, &post_bind_group, &[]);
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
    post_buffer: wgpu::Buffer,
    post_bind_group: wgpu::BindGroup,
    post: GpuPostParams,
}

impl GpuPresenter {
    /// Crea el presentador para una ventana nativa. None si no hay GPU.
    pub fn new(hwnd: isize, width: u32, height: u32) -> Option<GpuPresenter> {
        let (context, surface, config) = GpuContext::new_for_hwnd(hwnd, width, height)?;
        Self::from_context(context, surface, config)
    }

    /// Crea el presentador para handles nativos crudos (Linux X11/Wayland).
    pub fn new_for_raw_handles(
        raw_display_handle: wgpu::rwh::RawDisplayHandle,
        raw_window_handle: wgpu::rwh::RawWindowHandle,
        width: u32,
        height: u32,
    ) -> Option<GpuPresenter> {
        let (context, surface, config) =
            GpuContext::new_for_raw_handles(raw_display_handle, raw_window_handle, width, height)?;
        Self::from_context(context, surface, config)
    }

    /// Recursos del presentador sobre una surface ya configurada.
    fn from_context(
        context: GpuContext,
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
    ) -> Option<GpuPresenter> {
        let post_layout = post_bind_group_layout(&context.device);
        let shader = context
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("presenter-shader"),
                source: wgpu::ShaderSource::Wgsl(quad_shader().into()),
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
                    bind_group_layouts: &[Some(&bind_group_layout), Some(&post_layout)],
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
        let mesh_shader = context
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("presenter-mesh-shader"),
                source: wgpu::ShaderSource::Wgsl(mesh_shader().into()),
            });
        let mesh_layout = context
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("presenter-mesh-layout"),
                bind_group_layouts: &[None, Some(&post_layout)],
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
                            // Mezcla alfa: el fundido de LOD superpone la malla
                            // liviana sobre la completa con opacidad.
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(true),
                        // Menor o igual: dos mallas del mismo cuerpo pueden
                        // compartir profundidad en el cruce de LOD.
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    cache: None,
                    multiview_mask: None,
                });
        let (post_buffer, post_bind_group) = create_post_uniforms(&context.device, &post_layout);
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
            post_buffer,
            post_bind_group,
            post: GpuPostParams::NEUTRAL,
        })
    }

    /// Fija el post-proceso del siguiente cuadro (grade, viñeta, clima, velo y
    /// atenuación de mallas). [`GpuPostParams::NEUTRAL`] deja la imagen igual.
    pub fn set_post(&mut self, params: GpuPostParams) {
        self.post = params;
    }

    /// Post-proceso configurado para el siguiente cuadro.
    pub fn post(&self) -> GpuPostParams {
        self.post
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
        write_post_uniforms(
            &self.context.queue,
            &self.post_buffer,
            &PostUniforms::new(&self.post, (width, height)),
        );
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
            pass.set_bind_group(1, &self.post_bind_group, &[]);
            pass.draw(0..6, 0..1);
        }
        self.context.queue.submit(Some(encoder.finish()));
        self.context.queue.present(frame);
        // El post es por cuadro: la escena siguiente arranca sin ajustes
        // heredados (los menús siguen con su post de CPU).
        self.post = GpuPostParams::NEUTRAL;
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
        // El post viaja por shader: el mismo grade/viñeta/clima para el fondo
        // 2D y para las mallas 3D, más el velo y la atenuación de la malla.
        write_post_uniforms(
            &self.context.queue,
            &self.post_buffer,
            &PostUniforms::new(&self.post, (width, height)),
        );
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
            pass.set_bind_group(1, &self.post_bind_group, &[]);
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
            pass.set_bind_group(1, &self.post_bind_group, &[]);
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
        // El post es por cuadro: no se hereda a la escena siguiente.
        self.post = GpuPostParams::NEUTRAL;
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

/// Cuerpo del shader del pipeline de mallas 3D.
const MESH_BODY: &str = r#"
struct VertexInput {
    @location(0) position: vec4<f32>,
    @location(1) color: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) fb_uv: vec2<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.position = in.position;
    out.color = in.color;
    // Coordenada del framebuffer lógico: las mallas ya vienen en NDC de la
    // escena 2D, así que la viñeta y el resto del post caen en el mismo lugar
    // que en el quad de presentación.
    let ndc = in.position.xy / in.position.w;
    out.fb_uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    // La malla recibe el mismo grade/viñeta/clima que el fondo 2D más su
    // propia atenuación (pausa, fundidos).
    let graded = post_apply(in.color.rgb, in.fb_uv, post.mesh_attenuation);
    return vec4<f32>(graded, in.color.a);
}
"#;

/// Shader WGSL del pipeline de mallas, con el post-proceso incluido.
fn mesh_shader() -> String {
    format!("{POST_WGSL}\n{MESH_BODY}")
}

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
        self.queue.write_buffer(&vertex_buffer, 0, unsafe {
            std::slice::from_raw_parts(
                vertices.as_ptr() as *const u8,
                vertices.len() * std::mem::size_of::<GpuVertex>(),
            )
        });
        let shader = self
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("mesh-shader"),
                source: wgpu::ShaderSource::Wgsl(mesh_shader().into()),
            });
        let post_layout = post_bind_group_layout(&self.device);
        let (post_buffer, post_bind_group) = create_post_uniforms(&self.device, &post_layout);
        write_post_uniforms(
            &self.queue,
            &post_buffer,
            &PostUniforms::new(&GpuPostParams::NEUTRAL, (width, height)),
        );
        let pipeline_layout = self
            .device
            .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("mesh-pipeline-layout"),
                // El grupo 0 no tiene bindings en el pipeline de mallas: el
                // post vive en el grupo 1, igual que en el shader compartido.
                bind_group_layouts: &[None, Some(&post_layout)],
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
        let mut encoder = self
            .device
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
            pass.set_bind_group(1, &post_bind_group, &[]);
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
use crate::raster3d::{rotate_normal_with, shade_corner, Lighting, Mesh3, ShadingContext, Transform3};

/// Convierte una malla 3D transformada a vértices listos para el pipeline GPU.
pub fn mesh_to_gpu_vertices(
    mesh: &Mesh3,
    transform: &Transform3,
    camera: &Camera,
    viewport: (u32, u32),
    lighting: &Lighting,
) -> Vec<GpuVertex> {
    mesh_to_gpu_vertices_with_alpha(mesh, transform, camera, viewport, lighting, 1.0)
}

/// Igual que [`mesh_to_gpu_vertices`] pero con opacidad: el canal alfa de cada
/// vértice queda en `alpha` y el pipeline de mallas (con mezcla alfa) lo usa
/// para superponer una malla sobre otra. `alpha` se acota a `0..=1`.
pub fn mesh_to_gpu_vertices_with_alpha(
    mesh: &Mesh3,
    transform: &Transform3,
    camera: &Camera,
    viewport: (u32, u32),
    lighting: &Lighting,
    alpha: f32,
) -> Vec<GpuVertex> {
    // Capacidad exacta: un vértice por esquina de cada triángulo.
    let mut out = Vec::with_capacity(mesh.triangles.len() * 3);
    mesh_to_gpu_vertices_with_alpha_into(
        &mut out, mesh, transform, camera, viewport, lighting, alpha,
    );
    out
}

/// Igual que [`mesh_to_gpu_vertices`] pero agregando los vértices a un buffer
/// existente en vez de reservar uno nuevo: es el camino del cuadro a cuadro,
/// donde la escena reusa el mismo vector para todas las figuras.
pub fn mesh_to_gpu_vertices_into(
    out: &mut Vec<GpuVertex>,
    mesh: &Mesh3,
    transform: &Transform3,
    camera: &Camera,
    viewport: (u32, u32),
    lighting: &Lighting,
) {
    mesh_to_gpu_vertices_with_alpha_into(out, mesh, transform, camera, viewport, lighting, 1.0);
}

/// Igual que [`mesh_to_gpu_vertices_into`] con opacidad por vértice.
pub fn mesh_to_gpu_vertices_with_alpha_into(
    out: &mut Vec<GpuVertex>,
    mesh: &Mesh3,
    transform: &Transform3,
    camera: &Camera,
    viewport: (u32, u32),
    lighting: &Lighting,
    alpha: f32,
) {
    let alpha = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let (width, height) = (viewport.0 as f32, viewport.1 as f32);
    // Normales suavizadas cacheadas en la malla (mismo criterio que el
    // rasterizador por software).
    let vertex_normals = mesh.vertex_normals();
    let forward = (camera.target - camera.eye).normalized_or(Vec3::new(0.0, 1.0, 0.0));
    // Base de la cámara, focal y giro de la transformación una sola vez por
    // malla: proyectar cada vértice no necesita recalcularlos.
    let frame = camera.frame();
    let Some(focal) = camera.focal_length(viewport) else {
        return;
    };
    let (sin_yaw, cos_yaw) = transform.yaw.sin_cos();
    let light = lighting.direction.normalized_or(Vec3::new(0.0, 0.0, 1.0));
    for (triangle, color) in mesh.triangles.iter().zip(mesh.colors.iter()) {
        let points = [triangle[0], triangle[1], triangle[2]]
            .map(|index| transform.apply_with(mesh.vertices[index as usize], sin_yaw, cos_yaw));
        let camera_points =
            points.map(|point| camera.world_to_camera_with(point, &frame));
        let projected = camera_points.map(|point| {
            camera.project_camera_space_with_focal(point, viewport, focal)
        });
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
        let context = ShadingContext {
            light,
            view,
            half: (light + view).normalized_or(Vec3::new(0.0, 0.0, 1.0)),
            detail: true,
        };
        for (corner, point) in [a, b, c].into_iter().enumerate() {
            let vertex_normal = vertex_normals
                .get(triangle[corner] as usize)
                .copied()
                .map(|n| rotate_normal_with(n, sin_yaw, cos_yaw))
                .unwrap_or(normal);
            let shaded = shade_corner(vertex_normal, normal, &context, lighting, *color, fog);
            let rgba = [
                shaded[0] / 255.0,
                shaded[1] / 255.0,
                shaded[2] / 255.0,
                alpha,
            ];
            let ndc_x = (point.x / width) * 2.0 - 1.0;
            let ndc_y = 1.0 - (point.y / height) * 2.0;
            let ndc_z = (point.depth / 600.0).clamp(0.0, 1.0);
            out.push(GpuVertex::new([ndc_x, ndc_y, ndc_z, 1.0], rgba));
        }
    }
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
    fn gpu_vertices_carry_alpha_for_the_lod_fade() {
        // El fundido de LOD superpone la malla liviana sobre la completa: los
        // vértices de la segunda pasada llevan la opacidad en el canal alfa.
        let camera = Camera::broadcast(rb_core::math::Vec2::new(52.5, 34.0));
        let mesh = Mesh3::cuboid(Vec3::new(2.0, 2.0, 2.0), crate::color::Color::RED);
        let transform = Transform3::at(Vec3::new(52.5, 34.0, 1.0));
        let opaque = mesh_to_gpu_vertices(
            &mesh,
            &transform,
            &camera,
            (1280, 720),
            &Lighting::default(),
        );
        let faded = mesh_to_gpu_vertices_with_alpha(
            &mesh,
            &transform,
            &camera,
            (1280, 720),
            &Lighting::default(),
            0.4,
        );
        assert_eq!(opaque.len(), faded.len());
        assert!(opaque.iter().all(|vertex| vertex.color[3] == 1.0));
        assert!(faded
            .iter()
            .all(|vertex| (vertex.color[3] - 0.4).abs() < 1e-6));
        // Fuera de rango se acota y un valor no finito cae a opaco.
        for (alpha, expected) in [(9.0f32, 1.0f32), (-2.0, 0.0), (f32::NAN, 1.0)] {
            let vertices = mesh_to_gpu_vertices_with_alpha(
                &mesh,
                &transform,
                &camera,
                (1280, 720),
                &Lighting::default(),
                alpha,
            );
            assert!(vertices
                .iter()
                .all(|vertex| (vertex.color[3] - expected).abs() < 1e-6));
        }
    }

    #[test]
    fn gpu_vertices_follow_the_shared_lighting_and_fog() {
        // El camino GPU consume la misma `Lighting` que el rasterizador por
        // software: si cambia el ambiente o la niebla, los colores cambian.
        let camera = Camera::broadcast(rb_core::math::Vec2::new(52.5, 34.0));
        let mesh = Mesh3::cuboid(
            Vec3::new(2.0, 2.0, 2.0),
            crate::color::Color::rgb(120, 120, 120),
        );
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
        assert!(
            brightness(&brighter) > brightness(&base),
            "más ambiente debe aclarar"
        );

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
    assert!(
        pixels[center + 2] < 50,
        "el azul lejano no debe verse en el centro"
    );
}

#[cfg(test)]
mod overlay_clip_tests {
    use super::*;

    #[test]
    fn shader_post_uniform_layout_matches_wgsl() {
        // `repr(C)` + relleno explícito: `weather_tint` (vec4 en WGSL) debe caer
        // en el offset 48 que exige la alineación de 16 bytes.
        let uniforms = PostUniforms::new(&GpuPostParams::NEUTRAL, (1280, 720));
        assert_eq!(std::mem::size_of::<PostUniforms>(), 80);
        let base = &uniforms as *const PostUniforms as usize;
        let tint = &uniforms.weather_tint as *const [f32; 4] as usize;
        assert_eq!(tint - base, 64);
        // El bloom conserva su lugar; el DOF y la estela ocupan el bloque
        // siguiente, alineado a 16 bytes para el vec4 del tinte del clima.
        let bloom = &uniforms.bloom as *const f32 as usize;
        assert_eq!(bloom - base, 36);
        let dof = &uniforms.dof as *const f32 as usize;
        assert_eq!(dof - base, 40);
        assert_eq!(uniforms.viewport, [1280.0, 720.0]);
    }

    #[test]
    fn camera_fx_is_packed_for_the_shader() {
        let fx = crate::post::CameraFx::dof(0.5, 0.4, 0.2).with_motion(0.3, 1.0, 0.0);
        let params = GpuPostParams::NEUTRAL.with_camera_fx(fx);
        assert_eq!(params.camera_fx, fx.sane());
        let uniforms = PostUniforms::new(&params, (640, 360));
        assert_eq!(uniforms.dof, 0.5);
        assert_eq!(uniforms.focus, 0.4);
        assert_eq!(uniforms.band, 0.2);
        assert_eq!(uniforms.motion, 0.3);
        assert_eq!(uniforms.motion_dir, [1.0, 0.0]);
        // Fuera de rango o no finito: se acota en vez de romper el shader.
        let clamped = GpuPostParams::NEUTRAL.with_camera_fx(
            crate::post::CameraFx::dof(9.0, -1.0, 9.0).with_motion(-2.0, f32::NAN, 1.0),
        );
        assert_eq!(clamped.camera_fx.dof, 1.0);
        assert_eq!(clamped.camera_fx.focus_y, 0.0);
        assert_eq!(clamped.camera_fx.focus_band, 0.5);
        assert_eq!(clamped.camera_fx.motion, 0.0);
        // El post neutro no trae efectos de cámara.
        assert!(GpuPostParams::NEUTRAL.camera_fx.is_off());
    }

    #[test]
    fn bloom_is_clamped_and_packed_for_the_shader() {
        let params = GpuPostParams::NEUTRAL.with_bloom(0.4);
        assert_eq!(params.bloom, 0.4);
        let uniforms = PostUniforms::new(&params, (640, 360));
        assert_eq!(uniforms.bloom, 0.4);
        // Fuera de rango o no finito: se acota en vez de romper el shader.
        assert_eq!(GpuPostParams::NEUTRAL.with_bloom(9.0).bloom, 1.0);
        assert_eq!(GpuPostParams::NEUTRAL.with_bloom(-2.0).bloom, 0.0);
        assert_eq!(GpuPostParams::NEUTRAL.with_bloom(f32::NAN).bloom, 0.0);
        // El resplandor es del shader (necesita vecinos): la referencia CPU lo
        // ignora y con bloom apagado el píxel no cambia.
        let viewport = (1280, 720);
        let pixel = [200u8, 120, 40];
        assert_eq!(
            params.apply_pixel(pixel, (0.4, 0.6), viewport, 0.0),
            GpuPostParams::NEUTRAL
                .with_bloom(0.0)
                .apply_pixel(pixel, (0.4, 0.6), viewport, 0.0)
        );
    }

    #[test]
    fn shader_post_matches_cpu_post_without_bloom() {
        use crate::framebuffer::Framebuffer;
        use crate::post::{apply_post, PostStyle};
        // Cuadro de prueba con un degradado y un bloque claro.
        let width = 48usize;
        let height = 27usize;
        let mut frame = Framebuffer::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let color =
                    crate::color::Color::rgb((x * 5) as u8, (y * 9) as u8, ((x + y) * 3) as u8);
                frame.put_pixel(x as i32, y as i32, color);
            }
        }
        frame.fill_rect(20, 10, 8, 6, crate::color::Color::WHITE);
        let viewport = (width as u32, height as u32);
        for style in [PostStyle::default(), PostStyle::graded()] {
            let params =
                GpuPostParams::for_scene(style, (crate::color::Color::BLACK, 0.0), 0.0, 0.0);
            let mut cpu = frame.clone();
            apply_post(&mut cpu, &style);
            // Se compara en los centros de bloque del post de CPU: ahí la
            // viñeta se evalúa exactamente en el mismo punto que en el shader.
            for y in (2..height - 1).step_by(4) {
                for x in (2..width - 1).step_by(4) {
                    let expected = cpu.get_pixel(x as i32, y as i32).unwrap();
                    let source = frame.get_pixel(x as i32, y as i32).unwrap();
                    let uv = (
                        (x as f32 + 0.5) / width as f32,
                        (y as f32 + 0.5) / height as f32,
                    );
                    let got =
                        params.apply_pixel([source.r(), source.g(), source.b()], uv, viewport, 0.0);
                    for (channel, (a, b)) in [
                        (expected.r(), got[0]),
                        (expected.g(), got[1]),
                        (expected.b(), got[2]),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        assert!(
                            (a as i32 - b as i32).abs() <= 2,
                            "canal {channel}: cpu {a} vs shader {b} en ({x},{y})",
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn shader_post_neutral_preserves_and_extremes_black_out() {
        let viewport = (1280u32, 720u32);
        let pixel = [200u8, 120, 40];
        let neutral = GpuPostParams::NEUTRAL.apply_pixel(pixel, (0.4, 0.6), viewport, 0.0);
        assert_eq!(neutral, pixel, "el post neutro no toca el píxel");
        // Velo total: negro.
        let faded = GpuPostParams {
            fade: 1.0,
            ..GpuPostParams::NEUTRAL
        };
        assert_eq!(
            faded.apply_pixel(pixel, (0.4, 0.6), viewport, 0.0),
            [0, 0, 0]
        );
        // Atenuación de malla total: negro.
        let attenuated = GpuPostParams::NEUTRAL.apply_pixel(pixel, (0.4, 0.6), viewport, 1.0);
        assert_eq!(attenuated, [0, 0, 0]);
        // El tinte de clima cambia el color y la viñeta oscurece la esquina.
        let tinted = GpuPostParams::for_scene(
            crate::post::PostStyle::OFF,
            (crate::color::Color::rgb(0, 0, 255), 0.6),
            0.0,
            0.0,
        );
        assert_ne!(tinted.apply_pixel(pixel, (0.4, 0.6), viewport, 0.0), pixel);
        let vignetted = GpuPostParams {
            style: crate::post::PostStyle {
                vignette: 1.0,
                ..crate::post::PostStyle::OFF
            },
            ..GpuPostParams::NEUTRAL
        };
        let corner = vignetted.apply_pixel([255, 255, 255], (0.0, 0.0), viewport, 0.0);
        let center = vignetted.apply_pixel([255, 255, 255], (0.5, 0.5), viewport, 0.0);
        assert!(
            corner[0] < center[0],
            "esquina {corner:?} centro {center:?}"
        );
    }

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
