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
    draw_ground_contact_shadow, draw_ground_reflection, draw_mesh, draw_mesh_blended,
    draw_projected_shadow, Camera, Color, DepthBuffer, Framebuffer, Lighting, Mesh3, Transform3,
    Vec3,
};

use crate::player_model::{
    ball_mesh_radius, player_mesh_with_kit, referee_mesh, LodFade, PlayerBuild, PlayerDetail,
    PlayerKit,
};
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
    /// Indumentaria completa (camiseta, short, medias, cuello, patrón y
    /// vivos): el color de `kit` es sólo la camiseta, esto es lo que se dibuja.
    pub wear: PlayerKit,
    /// Tono de piel.
    pub skin: Color,
    /// Contextura y detalles del modelo.
    pub build: PlayerBuild,
    /// Esqueleto del cuadro.
    pub rig: PlayerRig,
    /// Altura ganada (salto, estirada) para agrandar la sombra.
    pub lift: f32,
    /// Es el árbitro: usa su malla propia (silbato, brazalete, bolsillo) en vez
    /// de la de un jugador de campo.
    pub referee: bool,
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
            wear: PlayerKit::for_team(kit),
            skin,
            build,
            rig,
            lift: rig.lift,
            referee: false,
        }
    }

    /// Reemplaza la indumentaria derivada del color por la del equipo real.
    pub fn with_wear(mut self, wear: PlayerKit) -> Self {
        self.kit = wear.shirt;
        self.wear = wear;
        self
    }

    /// Marca la figura como árbitro (malla e indumentaria propias).
    pub fn with_referee(mut self, referee: bool) -> Self {
        self.referee = referee;
        self
    }

    /// Alto proyectado de la figura en píxeles (0 si no se proyecta): es lo que
    /// decide el nivel de detalle.
    pub fn screen_height(&self, camera: &Camera, viewport: (u32, u32)) -> f32 {
        camera
            .project(self.position, viewport)
            .map(|projected| PLAYER_HEIGHT * projected.scale)
            .unwrap_or(0.0)
    }

    /// Mezcla de niveles de detalle para el fundido cruzado: los pesos cambian
    /// suavemente en una banda de 8 px alrededor del umbral.
    pub fn lod_fade(&self, camera: &Camera, viewport: (u32, u32)) -> LodFade {
        LodFade::for_screen_height(self.screen_height(camera, viewport))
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
    /// Z-buffer del camino software. Con GPU activa no existe: las mallas se
    /// emiten como vértices y la profundidad la resuelve el pipeline.
    depth: Option<DepthBuffer>,
    lighting: Lighting,
    viewport: (u32, u32),
    gpu: Option<&'a mut Vec<GpuVertex>>,
    /// Humedad del césped 0..1: con cancha mojada las figuras dejan un reflejo
    /// tenue además de la sombra.
    wetness: f32,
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
        // El z-buffer por software sólo hace falta si no hay GPU: crearlo
        // igual sería reservar y limpiar un buffer que nadie usa.
        let depth = if gpu.is_some() {
            None
        } else {
            Some(DepthBuffer::new(fb.width(), fb.height()))
        };
        Self {
            fb,
            camera,
            depth,
            lighting: Lighting::default(),
            viewport,
            gpu,
            wetness: 0.0,
            bounds: None,
        }
    }

    /// Cambia la iluminación de la escena (por ejemplo según el clima).
    pub fn with_lighting(mut self, lighting: Lighting) -> Self {
        self.lighting = lighting;
        self
    }

    /// Humedad del césped 0..1: activa el reflejo tenue de las figuras.
    pub fn with_surface_wetness(mut self, wetness: f32) -> Self {
        self.wetness = if wetness.is_finite() {
            wetness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// Si la posición está lo bastante delante de la cámara para dibujarse.
    pub fn visible(&self, position: Vec2) -> bool {
        let camera_space = self
            .camera
            .world_to_camera(Vec3::new(position.x, position.y, 0.0));
        camera_space.z >= MIN_FIGURE_DEPTH
    }

    /// Cancha efectiva del partido que encuadra la escena (la que lleva la
    /// cámara): las mallas estáticas de arcos y banderines se ubican con ella.
    pub fn pitch(&self) -> rb_core::geometry::PitchGeometry {
        self.camera.pitch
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
                let Some(depth) = self.depth.as_mut() else {
                    return;
                };
                let stats = draw_mesh(
                    self.fb,
                    depth,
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

    /// Dibuja una malla semitransparente sobre lo ya dibujado: es la segunda
    /// pasada del fundido cruzado de LOD (la liviana encima de la completa).
    fn mesh_blended(&mut self, mesh: &Mesh3, transform: &Transform3, alpha: f32) {
        if alpha <= 0.0 {
            return;
        }
        if let Some(out) = self.gpu.as_deref_mut() {
            out.extend(rb_render::gpu::mesh_to_gpu_vertices_with_alpha(
                mesh,
                transform,
                &self.camera,
                self.viewport,
                &self.lighting,
                alpha,
            ));
            return;
        }
        let Some(depth) = self.depth.as_mut() else {
            return;
        };
        let stats = draw_mesh_blended(
            self.fb,
            depth,
            &self.camera,
            mesh,
            transform,
            &self.lighting,
            alpha,
        );
        if let Some((x0, y0, x1, y1)) = stats.bounds {
            self.bounds = Some(match self.bounds {
                Some(b) => (b.0.min(x0), b.1.min(y0), b.2.max(x1), b.3.max(y1)),
                None => (x0, y0, x1, y1),
            });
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

    /// Grupo de figuras: primero todas las sombras (y reflejos) y después todas
    /// las mallas, así ninguna sombra pinta encima de un cuerpo ya dibujado.
    pub fn figures(&mut self, figures: &[Figure3D]) {
        for figure in figures {
            if self.visible(figure.position) {
                let (height, radius) = figure.shadow_extent();
                // Sobre césped húmedo la figura también se refleja: el reflejo
                // va primero para que la sombra lo apague en los pies.
                draw_ground_reflection(
                    self.fb,
                    &self.camera,
                    figure.position,
                    radius,
                    figure.kit,
                    self.wetness,
                );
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
            let yaw = figure.facing.y.atan2(figure.facing.x);
            let transform = Transform3::new(
                Vec3::new(figure.position.x, figure.position.y, 0.0),
                yaw,
                1.0,
            );
            let fade = figure.lod_fade(&self.camera, self.viewport);
            // Close-up: a partir de ~200 px la cabeza se mira de cerca y se
            // justifica el nivel facial fino. Es un superconjunto del alto y
            // se elige fuera de la banda de fundido (56..64 px), así que nunca
            // compite con la transición.
            let height = figure.screen_height(&self.camera, self.viewport);
            let detail = if PlayerDetail::closeup_for_screen_height(height) {
                PlayerDetail::CloseUp
            } else {
                fade.dominant()
            };
            let build = |detail| {
                if figure.referee {
                    referee_mesh(&figure.rig, figure.kit, detail)
                } else {
                    player_mesh_with_kit(&figure.rig, &figure.wear, figure.skin, &figure.build, detail)
                }
            };
            if fade.is_transition() {
                // Fundido cruzado: la malla completa primero y encima la
                // liviana con opacidad decreciente. En los extremos de la banda
                // uno de los dos pesos es 1 y se dibuja una sola malla.
                let high = build(PlayerDetail::High);
                self.mesh(&high, &transform);
                let low = build(PlayerDetail::Low);
                self.mesh_blended(&low, &transform, fade.low);
            } else {
                let mesh = build(detail);
                self.mesh(&mesh, &transform);
            }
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
        let height = if height.is_finite() {
            height.max(0.0)
        } else {
            0.0
        };
        // Reserva mínima en píxeles para que el balón no desaparezca a lo lejos.
        let radius = 0.11f32.max(4.0 / projected.scale.max(1.0));
        let mesh = ball_mesh_radius(radius, projected.scale);
        let yaw = if rotation.is_finite() {
            rotation.rem_euclid(std::f32::consts::TAU)
        } else {
            0.0
        };
        let transform =
            Transform3::new(Vec3::new(position.x, position.y, radius + height), yaw, 1.0);
        draw_projected_shadow(
            self.fb,
            &self.camera,
            position,
            height + radius,
            0.12,
            &self.lighting,
        );
        // Reflejo del balón en el césped mojado.
        draw_ground_reflection(
            self.fb,
            &self.camera,
            position,
            radius,
            Color::WHITE,
            self.wetness,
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

    /// La figura lejana usa el nivel liviano y la cercana el completo, con la
    /// mezcla del fundido en el medio.
    #[test]
    fn figure_lod_fades_with_distance() {
        let camera = Camera::broadcast(Vec2::new(52.5, 34.0));
        let viewport = (1280u32, 720u32);
        let figure_at = |position: Vec2| {
            Figure3D::new(
                position,
                Vec2::new(1.0, 0.0),
                Color::RED,
                Color::WHITE,
                PlayerBuild::neutral(),
                rig_for(PlayerPose::Idle, &GaitInput::default()),
            )
        };
        let near = figure_at(Vec2::new(52.5, -30.0)).lod_fade(&camera, viewport);
        let far = figure_at(Vec2::new(52.5, 90.0)).lod_fade(&camera, viewport);
        assert!(near.high > far.high, "el de adelante debe pesar más alto");
        assert_eq!(near.dominant(), PlayerDetail::High);
        assert_eq!(far.dominant(), PlayerDetail::Low);
        // Alejarse es monótono: el peso del nivel alto nunca sube al aumentar
        // la distancia, y en algún punto se cruza la banda de transición.
        let mut previous = f32::INFINITY;
        let mut saw_transition = false;
        for step in 0..=120 {
            let position = Vec2::new(52.5, -30.0 + step as f32);
            let fade = figure_at(position).lod_fade(&camera, viewport);
            assert!((fade.low + fade.high - 1.0).abs() < 1e-6);
            assert!(fade.high <= previous + 1e-6, "el fade no es monótono");
            previous = fade.high;
            saw_transition |= fade.is_transition();
            assert_eq!(
                fade.dominant(),
                if fade.high >= fade.low {
                    PlayerDetail::High
                } else {
                    PlayerDetail::Low
                }
            );
        }
        assert!(saw_transition, "nunca pasa por la banda de transición");
    }

    /// Con GPU no se reserva el z-buffer por software: la profundidad la
    /// resuelve el pipeline de la ventana.
    #[test]
    fn gpu_scene_does_not_allocate_a_software_depth_buffer() {
        let camera = Camera::broadcast(Vec2::new(52.5, 34.0));
        let mut fb = Framebuffer::new(64, 36);
        let mut vertices = Vec::new();
        let scene = Scene3D::new(&mut fb, camera, Some(&mut vertices));
        assert!(scene.depth.is_none());
        let mut fb2 = Framebuffer::new(64, 36);
        let scene = Scene3D::new(&mut fb2, camera, None);
        assert!(scene.depth.is_some());
    }

    /// Una figura muy cerca de la cámara pide el nivel de close-up (la cabeza
    /// se mira de cerca); la misma figura lejos se queda en los niveles del
    /// partido.
    #[test]
    fn close_figures_get_the_closeup_detail() {
        let viewport = (1280u32, 720u32);
        let rig = rig_for(PlayerPose::Idle, &GaitInput::default());
        let figure_at = |position: Vec2| {
            Figure3D::new(
                position,
                Vec2::new(1.0, 0.0),
                Color::RED,
                Color::WHITE,
                PlayerBuild::neutral(),
                rig,
            )
        };
        let camera = Camera::new(
            Vec3::new(0.0, 0.0, 1.6),
            Vec3::new(1.0, 0.0, 1.2),
            32f32.to_radians(),
        );
        let near = figure_at(Vec2::new(5.0, 0.0));
        let near_height = near.screen_height(&camera, viewport);
        assert!(
            near_height > PlayerDetail::CLOSEUP_THRESHOLD,
            "la figura cercana mide {near_height} px"
        );
        assert!(PlayerDetail::closeup_for_screen_height(near_height));
        let far = figure_at(Vec2::new(80.0, 0.0));
        let far_height = far.screen_height(&camera, viewport);
        assert!(
            !PlayerDetail::closeup_for_screen_height(far_height),
            "la figura lejana mide {far_height} px"
        );
    }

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
