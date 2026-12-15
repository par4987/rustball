//! Dibujo 3D compartido por todas las escenas: jugadores, árbitro y balón con
//! el mismo modelo, el mismo z-buffer y el mismo nivel de detalle.
//!
//! Antes cada escena armaba su propio bucle de mallas (el partido en 3D, el
//! festejo y la repetición con sprites 2D). Acá vive un único camino: una
//! [`Figure3D`] junta posición, orientación, kit y rig, y [`Scene3D`] la
//! rasteriza por software o emite sus vértices para el pipeline GPU. Así el
//! cuerpo del jugador es el mismo en partido, repetición, festejo, tanda y
//! entrenamiento, sin figuras deformes al cambiar de escena.

use rb_core::math::Vec2;
use rb_render::gpu::GpuVertex;
use rb_render::model3d::PLAYER_HEIGHT;
use rb_render::{
    draw_mesh, draw_projected_shadow, Camera, Color, DepthBuffer, Framebuffer, Lighting, Mesh3,
    Transform3, Vec3,
};

use crate::player_model::{ball_mesh_radius, player_mesh, PlayerBuild, PlayerDetail};
use crate::player_rig::PlayerRig;

/// Profundidad mínima de cámara (metros) para dibujar una figura.
///
/// Un jugador entre la cámara y la acción queda gigante y cortado por los
/// bordes: al omitirlo la escena se lee como en una transmisión real, donde el
/// camarógrafo no pone a nadie delante del lente.
pub const MIN_FIGURE_DEPTH: f32 = 4.0;

/// Figura de jugador lista para dibujar en 3D.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figure3D {
    /// Posición en la cancha (metros).
    pub position: Vec2,
    /// Dirección de mirada en el plano.
    pub facing: Vec2,
    /// Color de camiseta.
    pub kit: Color,
    /// Tono de piel.
    pub skin: Color,
    /// Contextura y detalles del modelo.
    pub build: PlayerBuild,
    /// Esqueleto del cuadro.
    pub rig: PlayerRig,
    /// Altura ganada (salto, estirada) para agrandar la sombra.
    pub lift: f32,
}

impl Figure3D {
    pub fn new(
        position: Vec2,
        facing: Vec2,
        kit: Color,
        skin: Color,
        build: PlayerBuild,
        rig: PlayerRig,
    ) -> Self {
        Self {
            position,
            facing,
            kit,
            skin,
            build,
            rig,
            lift: rig.lift,
        }
    }

    /// Nivel de detalle según el alto proyectado en pantalla.
    pub fn detail(&self, camera: &Camera, viewport: (u32, u32)) -> PlayerDetail {
        let height = camera
            .project(self.position, viewport)
            .map(|projected| PLAYER_HEIGHT * projected.scale)
            .unwrap_or(0.0);
        PlayerDetail::for_screen_height(height)
    }
}

/// Escena 3D con z-buffer propio: acepta mallas sueltas y figuras de jugador y
/// las dibuja en el mismo espacio de profundidad.
pub struct Scene3D<'a> {
    fb: &'a mut Framebuffer,
    camera: Camera,
    depth: DepthBuffer,
    lighting: Lighting,
    viewport: (u32, u32),
    gpu: Option<&'a mut Vec<GpuVertex>>,
}

impl<'a> Scene3D<'a> {
    /// Prepara la escena sobre `fb`. Con `gpu` presente los triángulos se
    /// emiten como vértices para el pipeline de la ventana; si no, se
    /// rasterizan por software en el framebuffer.
    pub fn new(
        fb: &'a mut Framebuffer,
        camera: Camera,
        gpu: Option<&'a mut Vec<GpuVertex>>,
    ) -> Self {
        let viewport = (fb.width() as u32, fb.height() as u32);
        let depth = DepthBuffer::new(fb.width(), fb.height());
        Self {
            fb,
            camera,
            depth,
            lighting: Lighting::default(),
            viewport,
            gpu,
        }
    }

    /// Cambia la iluminación de la escena (por ejemplo según el clima).
    pub fn with_lighting(mut self, lighting: Lighting) -> Self {
        self.lighting = lighting;
        self
    }

    /// Si la posición está lo bastante delante de la cámara para dibujarse.
    pub fn visible(&self, position: Vec2) -> bool {
        let camera_space = self.camera.world_to_camera(Vec3::new(position.x, position.y, 0.0));
        camera_space.z >= MIN_FIGURE_DEPTH
    }

    /// Dibuja una malla ya armada con su transformación.
    pub fn mesh(&mut self, mesh: &Mesh3, transform: &Transform3) {
        match self.gpu.as_deref_mut() {
            Some(out) => out.extend(rb_render::gpu::mesh_to_gpu_vertices(
                mesh,
                transform,
                &self.camera,
                self.viewport,
                &self.lighting,
            )),
            None => {
                draw_mesh(
                    self.fb,
                    &mut self.depth,
                    &self.camera,
                    mesh,
                    transform,
                    &self.lighting,
                );
            }
        }
    }

    /// Sombra proyectada de una figura o balón sobre el césped.
    pub fn shadow(&mut self, position: Vec2, height: f32, radius: f32) {
        if !self.visible(position) {
            return;
        }
        draw_projected_shadow(
            self.fb,
            &self.camera,
            position,
            height,
            radius,
            &self.lighting,
        );
    }

    /// Grupo de figuras: primero todas las sombras y después todas las mallas,
    /// así ninguna sombra pinta encima de un cuerpo ya dibujado.
    pub fn figures(&mut self, figures: &[Figure3D]) {
        for figure in figures {
            if self.visible(figure.position) {
                self.shadow(
                    figure.position,
                    PLAYER_HEIGHT * 0.9 * (1.0 + figure.lift.clamp(0.0, 1.0) * 0.8),
                    0.42,
                );
            }
        }
        for figure in figures {
            if !self.visible(figure.position) {
                continue;
            }
            let detail = figure.detail(&self.camera, self.viewport);
            let mesh = player_mesh(
                &figure.rig,
                figure.kit,
                figure.skin,
                &figure.build,
                detail,
            );
            let yaw = figure.facing.y.atan2(figure.facing.x);
            let transform = Transform3::new(
                Vec3::new(figure.position.x, figure.position.y, 0.0),
                yaw,
                1.0,
            );
            self.mesh(&mesh, &transform);
        }
    }

    /// Dibuja el balón como esfera 3D con parches, paneles según el tamaño en
    /// pantalla y su sombra en el césped.
    pub fn ball(&mut self, position: Vec2, height: f32) {
        self.ball_rotated(position, height, 0.0);
    }

    /// Igual que [`Scene3D::ball`] pero girando el patrón de paneles con la
    /// rotación real del balón.
    pub fn ball_rotated(&mut self, position: Vec2, height: f32, rotation: f32) {
        // El balón no se descarta por cercanía como una figura: puede pasar
        // cerca de la cámara en una repetición y sigue siendo el protagonista.
        let camera_space = self
            .camera
            .world_to_camera(Vec3::new(position.x, position.y, 0.0));
        if camera_space.z < self.camera.near.max(0.0) + 0.1 {
            return;
        }
        let Some(projected) = self.camera.project(position, self.viewport) else {
            return;
        };
        let height = if height.is_finite() { height.max(0.0) } else { 0.0 };
        // Reserva mínima en píxeles para que el balón no desaparezca a lo lejos.
        let radius = 0.11f32.max(4.0 / projected.scale.max(1.0));
        let mesh = ball_mesh_radius(radius, projected.scale);
        let yaw = if rotation.is_finite() {
            rotation.rem_euclid(std::f32::consts::TAU)
        } else {
            0.0
        };
        let transform = Transform3::new(
            Vec3::new(position.x, position.y, radius + height),
            yaw,
            1.0,
        );
        draw_projected_shadow(
            self.fb,
            &self.camera,
            position,
            height + radius,
            0.12,
            &self.lighting,
        );
        self.mesh(&mesh, &transform);
    }
}
