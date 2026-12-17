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
    draw_ground_contact_shadow, draw_mesh, draw_projected_shadow, Camera, Color, DepthBuffer,
    Framebuffer, Lighting, Mesh3, Transform3, Vec3,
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

    /// Altura y radio de la sombra que proyecta la figura en este cuadro.
    ///
    /// Sale del rig y no de una estatura fija: una barrida o una estirada
    /// dejan una sombra corta y ancha, un cabezazo una larga y angosta, y un
    /// jugador parado la de siempre.
    pub fn shadow_extent(&self) -> (f32, f32) {
        let rig = &self.rig;
        let points = [
            rig.pelvis,
            rig.chest,
            rig.neck,
            rig.head,
            rig.shoulders[0],
            rig.shoulders[1],
            rig.hands[0],
            rig.hands[1],
            rig.hips[0],
            rig.hips[1],
            rig.knees[0],
            rig.knees[1],
            rig.feet[0],
            rig.feet[1],
        ];
        let mut top = 0.0f32;
        let mut spread = 0.0f32;
        for point in points {
            if point.z.is_finite() {
                top = top.max(point.z);
            }
            let reach = (point.x * point.x + point.y * point.y).sqrt();
            if reach.is_finite() {
                spread = spread.max(reach);
            }
        }
        let height = (top + self.lift.max(0.0) * 0.4).clamp(0.15, PLAYER_HEIGHT * 1.6);
        let radius = (0.26 + 0.35 * spread).clamp(0.26, 0.85);
        (height, radius)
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
    /// Rectángulo de pantalla que ocuparon las mallas dibujadas por software:
    /// el anti-aliasing selectivo suaviza sólo esa zona.
    bounds: Option<(i32, i32, i32, i32)>,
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
            bounds: None,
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
        self.mesh_tracked(mesh, transform, true);
    }

    /// Dibuja una malla sin sumarla a la zona de anti-aliasing: para los arcos,
    /// redes y banderines, que son líneas finas y no figuras.
    pub fn mesh_untracked(&mut self, mesh: &Mesh3, transform: &Transform3) {
        self.mesh_tracked(mesh, transform, false);
    }

    fn mesh_tracked(&mut self, mesh: &Mesh3, transform: &Transform3, tracked: bool) {
        match self.gpu.as_deref_mut() {
            Some(out) => out.extend(rb_render::gpu::mesh_to_gpu_vertices(
                mesh,
                transform,
                &self.camera,
                self.viewport,
                &self.lighting,
            )),
            None => {
                let stats = draw_mesh(
                    self.fb,
                    &mut self.depth,
                    &self.camera,
                    mesh,
                    transform,
                    &self.lighting,
                );
                if let (true, Some((x0, y0, x1, y1))) = (tracked, stats.bounds) {
                    self.bounds = Some(match self.bounds {
                        Some(b) => (b.0.min(x0), b.1.min(y0), b.2.max(x1), b.3.max(y1)),
                        None => (x0, y0, x1, y1),
                    });
                }
            }
        }
    }

    /// Rectángulo de pantalla que ocuparon las mallas rasterizadas (None si no
    /// se dibujó nada o si todo fue por GPU).
    pub fn screen_bounds(&self) -> Option<(i32, i32, i32, i32)> {
        self.bounds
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
                let (height, radius) = figure.shadow_extent();
                self.shadow(figure.position, height, radius);
                // Sombra de contacto bajo los botines: corta y oscura cuando el
                // jugador está apoyado, casi ausente cuando salta o se estira.
                draw_ground_contact_shadow(
                    self.fb,
                    &self.camera,
                    figure.position,
                    0.30,
                    figure.lift,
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
        // Contacto del balón: la opacidad cae de forma inversa a su altura.
        draw_ground_contact_shadow(self.fb, &self.camera, position, 0.12, height);
        self.mesh(&mesh, &transform);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player_model::PlayerBuild;
    use crate::player_rig::{rig_for, GaitInput};
    use rb_sim::PlayerPose;

    fn figure(pose: PlayerPose, action: f32) -> Figure3D {
        let gait = GaitInput {
            speed: 5.0,
            action,
            action_weight: 1.0,
            dive_side: 0.8,
            phase: 1.1,
            ..GaitInput::default()
        };
        let rig = rig_for(pose, &gait);
        Figure3D::new(
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Color::RED,
            Color::WHITE,
            PlayerBuild::neutral(),
            rig,
        )
    }

    /// La sombra sale de la pose: un jugador parado proyecta la de siempre, una
    /// barrida corta y ancha, y un cabezazo más larga por la altura del salto.
    #[test]
    fn shadow_extent_follows_the_pose() {
        let standing = figure(PlayerPose::Idle, 0.0).shadow_extent();
        let slide = figure(PlayerPose::Slide, 0.5).shadow_extent();
        let header = figure(PlayerPose::Header, 0.5).shadow_extent();
        assert!(standing.0 > 1.4, "parado demasiado bajo: {standing:?}");
        assert!(
            slide.0 < standing.0 * 0.6,
            "la barrida deja una sombra alta: {slide:?} vs {standing:?}"
        );
        assert!(
            slide.1 > standing.1,
            "la barrida no ensancha la sombra: {slide:?} vs {standing:?}"
        );
        assert!(
            header.0 > standing.0,
            "el cabezazo no alarga la sombra: {header:?} vs {standing:?}"
        );
        // Dentro de lo que usa el dibujo de sombras.
        for (height, radius) in [standing, slide, header] {
            assert!((0.15..=PLAYER_HEIGHT * 1.6).contains(&height), "{height}");
            assert!((0.26..=0.85).contains(&radius), "{radius}");
        }
    }
}
