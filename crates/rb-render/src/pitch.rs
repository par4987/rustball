//! Cancha, cámara con perspectiva simple, jugadores, balón y HUD.
//!
//! Coordenadas del mundo: la cancha reglamentaria mide [`PITCH_LENGTH`] x
//! [`PITCH_WIDTH`] metros, con `x` a lo largo de la cancha (0 = arco izquierdo)
//! e `y` a lo ancho (0 = lateral superior). La cámara mira desde un costado con
//! una altura y un campo de visión configurables, proyectando el plano del
//! césped a píxeles.
//!
//! Las medidas no se definen acá: vienen de [`rb_core::geometry`], el mismo
//! módulo que usa la simulación. La cancha EFECTIVA de un partido (reducida,
//! por ejemplo 4v4) viaja como dato en [`PitchGeometry`]: la [`Camera`] la
//! lleva y todo el dibujo que proyecta con ella la consulta en vez de asumir la
//! reglamentaria.

use std::f32::consts::{PI, TAU};

use rb_core::math::Vec2;

pub use rb_core::geometry::{
    CENTER, CENTER_CIRCLE_RADIUS, CORNER_ARC_RADIUS, GOAL_AREA_DEPTH, GOAL_AREA_WIDTH, GOAL_HEIGHT,
    GOAL_WIDTH, PENALTY_AREA_DEPTH, PENALTY_AREA_WIDTH, PENALTY_SPOT_DISTANCE, PITCH_LENGTH,
    PITCH_WIDTH, PitchGeometry,
};
pub use rb_core::time::HalfClock;

use crate::color::Color;
use crate::crest::{self, CrestStyle};
use crate::framebuffer::Framebuffer;
use crate::fx::{self, SurfaceStyle};
use crate::hud::{CardTally, ControlledPlayer, HudEvent};
use crate::sprite;

/// Vector 3D mínimo usado por la cámara.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn dot(self, other: Vec3) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    /// Normaliza; si el vector es nulo devuelve `fallback`.
    pub fn normalized_or(self, fallback: Vec3) -> Vec3 {
        let len = self.length();
        if len > 1e-6 {
            self * (1.0 / len)
        } else {
            fallback
        }
    }

    /// Si las tres componentes son números finitos.
    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    fn lerp(self, other: Vec3, t: f32) -> Vec3 {
        self + (other - self) * t
    }
}

impl std::ops::Add for Vec3 {
    type Output = Vec3;
    fn add(self, rhs: Vec3) -> Vec3 {
        Vec3::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl std::ops::Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, rhs: Vec3) -> Vec3 {
        Vec3::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl std::ops::Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, rhs: f32) -> Vec3 {
        Vec3::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

/// Punto del mundo ya proyectado a píxeles de pantalla.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Projected {
    /// Coordenada horizontal en píxeles.
    pub x: f32,
    /// Coordenada vertical en píxeles (0 = arriba).
    pub y: f32,
    /// Distancia en metros sobre el eje de visión de la cámara.
    pub depth: f32,
    /// Píxeles por metro a esa profundidad (para escalar sprites).
    pub scale: f32,
}

/// Cámara de perspectiva simple (look-at + proyección en perspectiva).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// Posición de la cámara en el mundo (metros, `z` = altura).
    pub eye: Vec3,
    /// Punto al que mira.
    pub target: Vec3,
    /// Campo de visión vertical en radianes.
    pub fov_y: f32,
    /// Plano cercano; lo que queda detrás se recorta.
    pub near: f32,
    /// Cancha efectiva del partido que esta cámara encuadra.
    ///
    /// Es el dato que cruza la frontera simulación → presentación: un partido
    /// 4v4 simula en una cancha escalada y la cámara, las líneas, los arcos y
    /// el HUD dibujan esa misma cancha en vez de la reglamentaria. Las cámaras
    /// armadas a mano (`Camera::new`) usan [`PitchGeometry::STANDARD`].
    pub pitch: PitchGeometry,
}

/// Base ortonormal de una cámara ya calculada (ver [`Camera::frame`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraFrame {
    /// Eje horizontal de la cámara.
    pub right: Vec3,
    /// Eje vertical de la cámara.
    pub up: Vec3,
    /// Eje de visión.
    pub forward: Vec3,
}

impl Camera {
    /// Cámara base con parámetros explícitos (cancha reglamentaria).
    pub fn new(eye: Vec3, target: Vec3, fov_y: f32) -> Self {
        Self::in_pitch(PitchGeometry::STANDARD, eye, target, fov_y)
    }

    /// Cámara base sobre una cancha efectiva dada.
    pub fn in_pitch(pitch: PitchGeometry, eye: Vec3, target: Vec3, fov_y: f32) -> Self {
        Self {
            eye,
            target,
            fov_y: fov_y.clamp(0.05, 3.0),
            near: 0.5,
            pitch,
        }
    }

    /// Cámara de transmisión: sigue el foco desde un costado, elevada.
    ///
    /// La altura y la distancia están elegidas para que el ancho completo de la
    /// cancha entre en una ventana 16:9 y los arcos queden cerca de los bordes.
    /// Con una cancha reducida el ojo se acerca en la misma proporción para
    /// conservar el encuadre.
    pub fn broadcast(focus: Vec2) -> Self {
        Self::broadcast_in(focus, PitchGeometry::STANDARD)
    }

    /// Igual que [`Camera::broadcast`] pero encuadrando la cancha efectiva
    /// `pitch` (la de la simulación de ese partido).
    pub fn broadcast_in(focus: Vec2, pitch: PitchGeometry) -> Self {
        let fx = focus.x.clamp(0.0, pitch.length);
        let fy = focus.y.clamp(0.0, pitch.width);
        let scale = pitch.scale();
        let eye = Vec3::new(fx, -35.0 * scale, 20.0 * scale.max(0.5));
        let target = Vec3::new(fx, fy.max(pitch.width * 0.35), 0.0);
        let mut camera = Self::in_pitch(pitch, eye, target, 45f32.to_radians());
        camera.near = 0.5 * scale.max(0.5);
        camera
    }

    /// Base ortonormal `(derecha, arriba, adelante)` de la cámara.
    fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let forward = (self.target - self.eye).normalized_or(Vec3::new(0.0, 1.0, 0.0));
        let world_up = Vec3::new(0.0, 0.0, 1.0);
        let right = forward
            .cross(world_up)
            .normalized_or(Vec3::new(1.0, 0.0, 0.0));
        let up = right.cross(forward);
        (right, up, forward)
    }

    /// Base ortonormal de la cámara lista para reutilizar al proyectar muchos
    /// puntos: evita recalcular los productos vectoriales por cada vértice.
    pub fn frame(&self) -> CameraFrame {
        let (right, up, forward) = self.basis();
        CameraFrame { right, up, forward }
    }

    fn camera_space(&self, point: Vec3, basis: (Vec3, Vec3, Vec3)) -> Vec3 {
        let rel = point - self.eye;
        let (right, up, forward) = basis;
        Vec3::new(rel.dot(right), rel.dot(up), rel.dot(forward))
    }

    /// Lleva un punto del mundo al espacio de cámara de esta cámara.
    ///
    /// El espacio de cámara tiene `x` a la derecha, `y` hacia arriba y `z`
    /// hacia adelante: `z` es la profundidad positiva delante del ojo. Sirve
    /// para recortar geometría contra el plano cercano antes de proyectarla.
    pub fn world_to_camera(&self, point: Vec3) -> Vec3 {
        self.camera_space(point, self.basis())
    }

    /// Igual que [`Camera::world_to_camera`] pero con la base ya calculada con
    /// [`Camera::frame`]: mismo resultado, mucho menos costo en lotes.
    pub fn world_to_camera_with(&self, point: Vec3, frame: &CameraFrame) -> Vec3 {
        let rel = point - self.eye;
        Vec3::new(
            rel.dot(frame.right),
            rel.dot(frame.up),
            rel.dot(frame.forward),
        )
    }

    fn focal(&self, viewport: (u32, u32)) -> Option<f32> {
        let (_, h) = viewport;
        if h == 0 {
            return None;
        }
        Some((h as f32 * 0.5) / (self.fov_y * 0.5).tan())
    }

    /// Proyecta un punto ya expresado en espacio de cámara (ver
    /// [`Self::world_to_camera`]).
    ///
    /// Devuelve `None` si el punto está sobre el plano cercano o detrás de la
    /// cámara.
    pub fn project_camera_space(&self, point: Vec3, viewport: (u32, u32)) -> Option<Projected> {
        self.project_camera_space_with_focal(point, viewport, self.focal(viewport)?)
    }

    /// Igual que [`Camera::project_camera_space`] pero con la distancia focal
    /// ya calculada: al proyectar un lote de puntos se paga una sola vez.
    pub fn project_camera_space_with_focal(
        &self,
        point: Vec3,
        viewport: (u32, u32),
        focal: f32,
    ) -> Option<Projected> {
        if point.z <= self.near {
            return None;
        }
        let (w, h) = viewport;
        let scale = focal / point.z;
        Some(Projected {
            x: w as f32 * 0.5 + point.x * scale,
            y: h as f32 * 0.5 - point.y * scale,
            depth: point.z,
            scale,
        })
    }

    /// Distancia focal en píxeles para un viewport (o `None` si tiene alto 0).
    pub fn focal_length(&self, viewport: (u32, u32)) -> Option<f32> {
        self.focal(viewport)
    }

    /// Proyecta un punto del plano del césped (`z = 0`).
    pub fn project(&self, world: Vec2, viewport: (u32, u32)) -> Option<Projected> {
        self.project_point(Vec3::new(world.x, world.y, 0.0), viewport)
    }

    /// Proyecta un punto 3D del mundo.
    pub fn project_point(&self, point: Vec3, viewport: (u32, u32)) -> Option<Projected> {
        let basis = self.basis();
        let cam = self.camera_space(point, basis);
        self.project_camera_space(cam, viewport)
    }

    /// Proyecta un polígono convexo 3D recortándolo contra el plano cercano.
    ///
    /// A diferencia de proyectar vértice por vértice, un polígono que cruza el
    /// plano cercano no se descarta: se recorta (Sutherland-Hodgman) y se
    /// devuelve la parte visible. Es lo que permite que la cancha se siga
    /// dibujando con cámaras pegadas al césped (tiros libres, córners).
    /// Devuelve `None` si todo el polígono queda detrás de la cámara.
    pub fn project_polygon(
        &self,
        points: &[Vec3],
        viewport: (u32, u32),
    ) -> Option<Vec<(f32, f32)>> {
        if points.len() < 3 {
            return None;
        }
        let basis = self.basis();
        let cam: Vec<Vec3> = points
            .iter()
            .map(|point| self.camera_space(*point, basis))
            .collect();
        let clip_z = self.near + 1e-3;
        // Recorte contra z >= clip_z.
        let mut clipped: Vec<Vec3> = Vec::with_capacity(cam.len() + 2);
        for i in 0..cam.len() {
            let current = cam[i];
            let next = cam[(i + 1) % cam.len()];
            let current_in = current.z >= clip_z;
            let next_in = next.z >= clip_z;
            if current_in {
                clipped.push(current);
            }
            if current_in != next_in {
                let denom = next.z - current.z;
                if denom.abs() > f32::EPSILON {
                    let t = ((clip_z - current.z) / denom).clamp(0.0, 1.0);
                    clipped.push(current + (next - current) * t);
                }
            }
        }
        if clipped.len() < 3 {
            return None;
        }
        let mut out = Vec::with_capacity(clipped.len());
        for point in clipped {
            let p = self.project_camera_space(point, viewport)?;
            if !p.x.is_finite() || !p.y.is_finite() {
                return None;
            }
            out.push((p.x, p.y));
        }
        Some(out)
    }

    /// Proyecta un segmento del césped, recortándolo contra el plano cercano.
    pub fn project_segment(
        &self,
        a: Vec2,
        b: Vec2,
        viewport: (u32, u32),
    ) -> Option<((f32, f32), (f32, f32))> {
        self.project_segment3(Vec3::new(a.x, a.y, 0.0), Vec3::new(b.x, b.y, 0.0), viewport)
    }

    /// Proyecta un segmento 3D, recortándolo contra el plano cercano.
    pub fn project_segment3(
        &self,
        a: Vec3,
        b: Vec3,
        viewport: (u32, u32),
    ) -> Option<((f32, f32), (f32, f32))> {
        let basis = self.basis();
        let mut ca = self.camera_space(a, basis);
        let mut cb = self.camera_space(b, basis);
        if ca.z <= self.near && cb.z <= self.near {
            return None;
        }
        let near = self.near;
        // Se recorta un poco más allá del plano cercano para que el punto
        // resultante pase el chequeo estricto de `project_camera_space`.
        let clip_z = near + 1e-3;
        if ca.z <= near {
            let denom = cb.z - ca.z;
            if denom.abs() < f32::EPSILON {
                return None;
            }
            ca = ca.lerp(cb, ((clip_z - ca.z) / denom).clamp(0.0, 1.0));
        } else if cb.z <= near {
            let denom = ca.z - cb.z;
            if denom.abs() < f32::EPSILON {
                return None;
            }
            cb = cb.lerp(ca, ((clip_z - cb.z) / denom).clamp(0.0, 1.0));
        }
        let pa = self.project_camera_space(ca, viewport)?;
        let pb = self.project_camera_space(cb, viewport)?;
        Some(((pa.x, pa.y), (pb.x, pb.y)))
    }

    /// Interpola entre dos cámaras: útil para transiciones de presentación
    /// (por ejemplo de la cámara de transmisión a la de un tiro libre).
    ///
    /// `t = 0` devuelve exactamente `self`; `t = 1` devuelve exactamente
    /// `other`. Un `t` no finito se trata como `0`.
    pub fn lerp(&self, other: &Camera, t: f32) -> Camera {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Los extremos son exactos: una transición terminada es la cámara
        // destino (sin el error de redondeo de sumar y restar).
        if t <= 0.0 {
            return *self;
        }
        if t >= 1.0 {
            return *other;
        }
        Camera {
            eye: self.eye.lerp(other.eye, t),
            target: self.target.lerp(other.target, t),
            fov_y: self.fov_y + (other.fov_y - self.fov_y) * t,
            near: self.near + (other.near - self.near) * t,
            // Una transición entre cámaras del mismo partido comparte cancha;
            // si no, manda la de origen.
            pitch: self.pitch,
        }
    }

    /// Versión con zoom de la cámara: `factor > 1` acerca (menos FOV) y
    /// `factor < 1` aleja. La posición y la orientación no cambian.
    pub fn zoomed(&self, factor: f32) -> Camera {
        let factor = if factor.is_finite() {
            factor.clamp(0.1, 10.0)
        } else {
            1.0
        };
        Camera {
            fov_y: (self.fov_y / factor).clamp(0.05, 3.0),
            ..*self
        }
    }

    /// Cámara equivalente que ve la cancha efectiva como si fuera la
    /// reglamentaria: la escena del estadio se dibuja con sus medidas de 11v11
    /// y esta cámara la escala al tamaño del partido.
    ///
    /// Es una transformación exacta para canchas escaladas de forma uniforme:
    /// proyectar un punto `p` de la escena reglamentaria con la cámara
    /// devuelta da el mismo píxel que proyectar `p * escala` con la original.
    /// Así el estadio, sus tribunas y sus carteles acompañan al campo reducido
    /// sin repetir la maquetación entera para cada formato.
    pub fn scaled_to_standard(self) -> Camera {
        let scale = self.pitch.scale();
        if !scale.is_finite() || (scale - 1.0).abs() < 1e-4 {
            return self;
        }
        let inverse = 1.0 / scale;
        Camera {
            eye: self.eye * inverse,
            target: self.target * inverse,
            near: (self.near * inverse).max(0.05),
            ..self
        }
    }

    /// Cámara de presentación dedicada a una jugada a pelota parada.
    ///
    /// Se ubica cerca del foco con un encuadre propio de cada jugada y elige el
    /// arco que se ataca según el lado de la cancha. El foco se acota a la
    /// cancha.
    pub fn set_piece(focus: Vec2, kind: SetPieceKind) -> Camera {
        Self::set_piece_in(focus, kind, PitchGeometry::STANDARD)
    }

    /// Igual que [`Camera::set_piece`] sobre la cancha efectiva `pitch`.
    pub fn set_piece_in(focus: Vec2, kind: SetPieceKind, pitch: PitchGeometry) -> Camera {
        let focus = Vec2::new(
            focus.x.clamp(0.0, pitch.length),
            focus.y.clamp(0.0, pitch.width),
        );
        let goal = Vec2::new(
            if focus.x < pitch.length * 0.5 {
                0.0
            } else {
                pitch.length
            },
            pitch.width * 0.5,
        );
        Camera::set_piece_action_in(focus, kind, goal, &[], pitch)
    }

    /// Cámara de pelota parada que garantiza ver lo que importa de la jugada.
    ///
    /// `focus` es el balón, `goal` el arco que se ataca y `targets` los destinos
    /// de pase/centro que el panel muestra. El ojo se ubica según la jugada
    /// (detrás del balón, afuera de la esquina, detrás del arco propio) y el
    /// lente se abre lo justo para que balón, arco y destinos entren en cuadro
    /// con margen: ni se pierde la pelota ni queda el arco cortado.
    pub fn set_piece_action(
        focus: Vec2,
        kind: SetPieceKind,
        goal: Vec2,
        targets: &[Vec2],
    ) -> Camera {
        Self::set_piece_action_in(focus, kind, goal, targets, PitchGeometry::STANDARD)
    }

    /// Igual que [`Camera::set_piece_action`] sobre la cancha efectiva `pitch`:
    /// los márgenes y las distancias se escalan con el campo para que la jugada
    /// ocupe el mismo encuadre relativo en 4v4 que en 11v11.
    pub fn set_piece_action_in(
        focus: Vec2,
        kind: SetPieceKind,
        goal: Vec2,
        targets: &[Vec2],
        pitch: PitchGeometry,
    ) -> Camera {
        let scale = pitch.scale();
        let focus = Vec2::new(
            focus.x.clamp(0.0, pitch.length),
            focus.y.clamp(0.0, pitch.width),
        );
        let goal = Vec2::new(
            goal.x.clamp(0.0, pitch.length),
            goal.y.clamp(0.0, pitch.width),
        );
        let toward_goal = (goal - focus).normalized_or(Vec2::new(
            if focus.x < pitch.length * 0.5 {
                1.0
            } else {
                -1.0
            },
            0.0,
        ));
        let offset = kind.eye_offset(focus, toward_goal, pitch);
        let eye = Vec3::new(focus.x + offset.x, focus.y + offset.y, offset.z);

        // Punto de la cancha a `distance` del balón, hacia el arco.
        let ahead = |distance: f32| {
            let point = focus + toward_goal * distance * scale;
            Vec3::new(
                point.x.clamp(0.0, pitch.length),
                point.y.clamp(0.0, pitch.width),
                0.0,
            )
        };
        let mut must_see = vec![Vec3::new(focus.x, focus.y, 0.0)];
        match kind {
            // Jugadas de arco: entra la boca completa (postes y travesaño).
            SetPieceKind::FreeKick | SetPieceKind::Corner | SetPieceKind::Penalty => {
                must_see.extend(goal_mouth_points(goal, pitch));
            }
            // Lateral: si el arco está a tiro entra completo; si no, el campo
            // hacia donde se saca.
            SetPieceKind::ThrowIn => {
                if focus.distance(goal) < 50.0 * scale {
                    must_see.extend(goal_mouth_points(goal, pitch));
                } else {
                    must_see.push(ahead(20.0));
                }
            }
            // Saque de arco: el balón, el área propia y el campo que se busca.
            SetPieceKind::GoalKick => {
                must_see.push(ahead(40.0));
                must_see.push(Vec3::new(
                    (focus.x + ahead(18.0).x) * 0.5,
                    (focus.y + pitch.width * 0.5) * 0.5,
                    0.0,
                ));
            }
            // Saque inicial: el círculo central y las dos mitades cercanas.
            SetPieceKind::Kickoff => {
                must_see.push(Vec3::new(
                    (focus.x - 18.0 * scale).clamp(0.0, pitch.length),
                    focus.y,
                    0.0,
                ));
                must_see.push(Vec3::new(
                    (focus.x + 18.0 * scale).clamp(0.0, pitch.length),
                    focus.y,
                    0.0,
                ));
            }
            // Festejo: el grupo alrededor del balón.
            SetPieceKind::GoalCelebration => {
                must_see.push(ahead(14.0));
                must_see.push(Vec3::new(
                    (focus.x - toward_goal.x * 14.0 * scale).clamp(0.0, pitch.length),
                    (focus.y - toward_goal.y * 14.0 * scale).clamp(0.0, pitch.width),
                    0.0,
                ));
            }
        }
        // Destinos del panel: si no entran, no sirven de nada.
        for target in targets {
            if !target.is_finite() {
                continue;
            }
            must_see.push(Vec3::new(
                target.x.clamp(0.0, pitch.length),
                target.y.clamp(0.0, pitch.width),
                0.0,
            ));
        }
        // El panel de la pelota parada ocupa el pie de la pantalla: todo lo que
        // se apunta tiene que entrar por encima de él.
        Camera::fitting_in(pitch, eye, &must_see, 16.0 / 9.0, 0.72)
    }

    /// Cámara que mira al centro de `must_see` con el menor campo de visión que
    /// deja todos los puntos en cuadro (aspecto `aspect`, 12% de margen).
    ///
    /// `bottom_safe` es la fracción de la altura que puede usarse: `1.0` usa la
    /// pantalla entera y `0.72` deja libre el pie (panel de UI). Así lo que se
    /// apunta no queda detrás del panel.
    ///
    /// Los puntos detrás del plano cercano se ignoran: lo que no puede verse
    /// no agranda el plano. El FOV queda acotado (12°..70°) para que un destino
    /// lejano no convierta la cámara en un gran angular inútil; si ni siquiera
    /// con 70° entran todos, el ojo se aleja del objetivo hasta que entren.
    pub fn fitting(eye: Vec3, must_see: &[Vec3], aspect: f32, bottom_safe: f32) -> Camera {
        Self::fitting_in(PitchGeometry::STANDARD, eye, must_see, aspect, bottom_safe)
    }

    /// Igual que [`Camera::fitting`] sobre la cancha efectiva `pitch`.
    pub fn fitting_in(
        pitch: PitchGeometry,
        eye: Vec3,
        must_see: &[Vec3],
        aspect: f32,
        bottom_safe: f32,
    ) -> Camera {
        let aspect = if aspect.is_finite() && aspect > 0.2 {
            aspect
        } else {
            16.0 / 9.0
        };
        let bottom_safe = if bottom_safe.is_finite() {
            bottom_safe.clamp(0.3, 1.0)
        } else {
            1.0
        };
        let points: Vec<Vec3> = must_see
            .iter()
            .copied()
            .filter(|point| point.is_finite())
            .collect();
        let mut sum = Vec3::default();
        for point in &points {
            sum = sum + *point;
        }
        let target = if points.is_empty() {
            eye + Vec3::new(0.0, 1.0, 0.0)
        } else {
            sum * (1.0 / points.len() as f32)
        };
        let margin = 1.12;
        let max_fov = 70f32.to_radians();
        let max_tan = (max_fov * 0.5).tan();
        // Márgenes de pantalla: 4% arriba y a los costados; el pie queda para
        // `bottom_safe`.
        let top = 0.04f32;
        let side = 0.04f32;
        let bottom = bottom_safe;
        let mut eye = eye;
        let mut camera = Camera::in_pitch(pitch, eye, target, 45f32.to_radians());
        for _ in 0..6 {
            let basis = camera.basis();
            let mut tan_needed: f32 = 0.0;
            for point in &points {
                let cam = camera.camera_space(*point, basis);
                if cam.z <= camera.near {
                    continue;
                }
                // La cámara tiene que verlo: arriba del borde superior,
                // encima del panel y dentro de los costados.
                let tan = (cam.y / cam.z).abs();
                let half = if cam.y >= 0.0 {
                    2.0 * (0.5 - top)
                } else {
                    2.0 * (bottom - 0.5).max(0.05)
                };
                tan_needed = tan_needed.max(tan / half);
                tan_needed = tan_needed.max((cam.x / cam.z).abs() / (2.0 * (0.5 - side) * aspect));
            }
            if tan_needed <= 1e-4 {
                break;
            }
            let fov = (2.0 * (tan_needed * margin).atan()).clamp(12f32.to_radians(), max_fov);
            camera.fov_y = fov;
            let required = tan_needed * margin;
            if required <= max_tan {
                break;
            }
            // No entra ni con el gran angular máximo: se aleja el ojo del
            // objetivo (manteniendo la dirección) lo justo para que entre.
            let separation = (eye - target).length().max(0.5);
            if separation >= 150.0 {
                break;
            }
            let factor = (required / max_tan).clamp(1.05, 2.0);
            eye = target
                + (eye - target).normalized_or(Vec3::new(0.0, 1.0, 0.0))
                    * (separation * factor).min(150.0);
            camera = Camera::in_pitch(pitch, eye, target, fov);
        }
        camera
    }

    /// Transición de la cámara de transmisión a la de set piece: `t = 0` es
    /// transmisión pura y `t = 1` el encuadre cerrado.
    pub fn set_piece_blend(focus: Vec2, kind: SetPieceKind, t: f32) -> Camera {
        Self::set_piece_blend_in(focus, kind, t, PitchGeometry::STANDARD)
    }

    /// Igual que [`Camera::set_piece_blend`] sobre la cancha efectiva `pitch`.
    pub fn set_piece_blend_in(
        focus: Vec2,
        kind: SetPieceKind,
        t: f32,
        pitch: PitchGeometry,
    ) -> Camera {
        let base = Camera::broadcast_in(focus, pitch);
        let close = Camera::set_piece_in(focus, kind, pitch);
        base.lerp(&close, t)
    }
}

/// Zoom dinámico leve de la cámara de transmisión en el último tercio.
///
/// Cuando la jugada se mete en el tercio de ataque el plano se cierra apenas
/// (hasta un 8%): la acción gana presencia sin marear ni perder el contexto
/// del resto de la cancha. `attack_direction` es el sentido de ataque del
/// equipo que se sigue: `1` hacia la derecha (`x` creciente) y `-1` al revés.
/// Fuera del último tercio devuelve exactamente `1.0` (sin zoom).
pub fn final_third_zoom(focus: Vec2, attack_direction: i8) -> f32 {
    final_third_zoom_in(focus, attack_direction, PitchGeometry::STANDARD)
}

/// Igual que [`final_third_zoom`] sobre la cancha efectiva `pitch`.
pub fn final_third_zoom_in(
    focus: Vec2,
    attack_direction: i8,
    pitch: PitchGeometry,
) -> f32 {
    if !focus.is_finite() {
        return 1.0;
    }
    let attack_x = if attack_direction < 0 {
        pitch.length - focus.x.clamp(0.0, pitch.length)
    } else {
        focus.x.clamp(0.0, pitch.length)
    };
    let third_start = pitch.length * 2.0 / 3.0;
    let span = (pitch.length - third_start).max(1e-3);
    let t = ((attack_x - third_start) / span).clamp(0.0, 1.0);
    // Curva cuadrática: casi nada al entrar y el máximo junto a la línea de fondo.
    1.0 + 0.08 * t * t
}

/// Jugada a pelota parada que se quiere presentar con una cámara dedicada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetPieceKind {
    Kickoff,
    ThrowIn,
    Corner,
    GoalKick,
    FreeKick,
    Penalty,
    GoalCelebration,
}

impl SetPieceKind {
    /// Todas las variantes, para recorrerlas en tests o menús.
    pub const ALL: [SetPieceKind; 7] = [
        SetPieceKind::Kickoff,
        SetPieceKind::ThrowIn,
        SetPieceKind::Corner,
        SetPieceKind::GoalKick,
        SetPieceKind::FreeKick,
        SetPieceKind::Penalty,
        SetPieceKind::GoalCelebration,
    ];

    /// Nombre legible (para la UI o el HUD).
    pub fn label(self) -> &'static str {
        match self {
            SetPieceKind::Kickoff => "Saque inicial",
            SetPieceKind::ThrowIn => "Saque de banda",
            SetPieceKind::Corner => "Córner",
            SetPieceKind::GoalKick => "Saque de arco",
            SetPieceKind::FreeKick => "Tiro libre",
            SetPieceKind::Penalty => "Penal",
            SetPieceKind::GoalCelebration => "Festejo",
        }
    }

    /// Desplazamiento del ojo de cámara respecto del balón, en metros.
    ///
    /// Cada jugada elige su punto de vista: detrás del balón (alejándose del
    /// arco que se ataca) en tiros libres, laterales, saques de arco y penales;
    /// afuera de la esquina en córners. Así la cámara nunca queda del lado
    /// equivocado de la jugada.
    fn eye_offset(self, focus: Vec2, toward_goal: Vec2, pitch: PitchGeometry) -> Vec3 {
        // Desde el balón hacia atrás de la jugada (el arco queda delante).
        let back = toward_goal * -1.0;
        // Perpendicular a la dirección de ataque, para el ángulo de transmisión.
        let side = Vec2::new(-toward_goal.y, toward_goal.x);
        // Hacia adentro de la cancha desde una esquina.
        let inward = Vec2::new(
            if focus.x < pitch.length * 0.5 {
                1.0
            } else {
                -1.0
            },
            if focus.y < pitch.width * 0.5 {
                1.0
            } else {
                -1.0
            },
        );
        // Las distancias se escalan con la cancha: el plano de una jugada en
        // 4v4 no queda desproporcionadamente lejos del campo chico.
        let raw = match self {
            // Alturas moderadas: un ojo muy alto sobre un balón cercano obliga
            // a un gran angular para que entre todo y la jugada se achica.
            SetPieceKind::Kickoff => Vec3::new(0.0, -18.0, 8.5),
            SetPieceKind::ThrowIn => Vec3::new(back.x * 11.0, back.y * 11.0, 4.8),
            // Afuera de la esquina, mirando hacia adentro: el balón queda
            // delante y el arco atacado al fondo.
            SetPieceKind::Corner => Vec3::new(
                back.x * 10.0 + inward.x * 1.5,
                back.y * 10.0 + inward.y * 1.5,
                5.2,
            ),
            SetPieceKind::GoalKick => Vec3::new(back.x * 12.0, back.y * 12.0, 5.8),
            SetPieceKind::FreeKick => Vec3::new(back.x * 13.0, back.y * 13.0, 6.0),
            SetPieceKind::Penalty => Vec3::new(
                back.x * 12.0 + side.x * 5.0,
                back.y * 12.0 + side.y * 5.0,
                4.8,
            ),
            SetPieceKind::GoalCelebration => Vec3::new(0.0, -20.0, 14.0),
        };
        let scale = pitch.scale();
        Vec3::new(
            raw.x * scale,
            raw.y * scale,
            (raw.z * scale).max(2.4),
        )
    }
}

/// Postes y travesaño de un arco (cuatro esquinas de la boca), para encuadrar.
fn goal_mouth_points(goal: Vec2, pitch: PitchGeometry) -> [Vec3; 4] {
    let half_width = pitch.goal_width * 0.5;
    let height = pitch.goal_height;
    [
        Vec3::new(goal.x, goal.y - half_width, 0.0),
        Vec3::new(goal.x, goal.y + half_width, 0.0),
        Vec3::new(goal.x, goal.y - half_width, height),
        Vec3::new(goal.x, goal.y + half_width, height),
    ]
}

fn viewport(fb: &Framebuffer) -> (u32, u32) {
    (fb.width() as u32, fb.height() as u32)
}

/// Segmentos de las marcas de la cancha reglamentaria (en metros).
pub fn pitch_markings() -> Vec<(Vec2, Vec2)> {
    pitch_markings_in(PitchGeometry::STANDARD)
}

/// Segmentos de las marcas de la cancha `pitch` (en metros).
///
/// Todas las medidas salen de la geometría efectiva: en un 4v4 el círculo
/// central, las áreas y los arcos de córner se achican con el campo.
pub fn pitch_markings_in(pitch: PitchGeometry) -> Vec<(Vec2, Vec2)> {
    let mut lines: Vec<(Vec2, Vec2)> = Vec::new();
    let lw = pitch.length;
    let lh = pitch.width;

    // Perímetro.
    lines.push((Vec2::new(0.0, 0.0), Vec2::new(lw, 0.0)));
    lines.push((Vec2::new(lw, 0.0), Vec2::new(lw, lh)));
    lines.push((Vec2::new(lw, lh), Vec2::new(0.0, lh)));
    lines.push((Vec2::new(0.0, lh), Vec2::new(0.0, 0.0)));

    // Línea de medio campo y círculo central.
    lines.push((Vec2::new(lw * 0.5, 0.0), Vec2::new(lw * 0.5, lh)));
    lines.extend(circle_segments(
        Vec2::new(lw * 0.5, lh * 0.5),
        pitch.center_circle_radius,
        0.0,
        TAU,
        64,
    ));

    let penalty_y0 = (lh - pitch.penalty_area_width) * 0.5;
    let penalty_y1 = (lh + pitch.penalty_area_width) * 0.5;
    let goal_area_y0 = (lh - pitch.goal_area_width) * 0.5;
    let goal_area_y1 = (lh + pitch.goal_area_width) * 0.5;

    for (line_x, inward) in [(0.0f32, 1.0f32), (lw, -1.0f32)] {
        let penalty_x = line_x + inward * pitch.penalty_area_depth;
        let goal_area_x = line_x + inward * pitch.goal_area_depth;
        // Área grande.
        lines.push((
            Vec2::new(line_x, penalty_y0),
            Vec2::new(penalty_x, penalty_y0),
        ));
        lines.push((
            Vec2::new(penalty_x, penalty_y0),
            Vec2::new(penalty_x, penalty_y1),
        ));
        lines.push((
            Vec2::new(penalty_x, penalty_y1),
            Vec2::new(line_x, penalty_y1),
        ));
        // Área chica.
        lines.push((
            Vec2::new(line_x, goal_area_y0),
            Vec2::new(goal_area_x, goal_area_y0),
        ));
        lines.push((
            Vec2::new(goal_area_x, goal_area_y0),
            Vec2::new(goal_area_x, goal_area_y1),
        ));
        lines.push((
            Vec2::new(goal_area_x, goal_area_y1),
            Vec2::new(line_x, goal_area_y1),
        ));
    }

    // Semicírculos del área grande: el radio del círculo desde el punto penal.
    let radius = pitch.center_circle_radius;
    let half_angle = if radius > pitch.goal_area_depth {
        (pitch.goal_area_depth / radius).acos()
    } else {
        0.0
    };
    lines.extend(circle_segments(
        Vec2::new(pitch.penalty_spot_distance, lh * 0.5),
        radius,
        -half_angle,
        half_angle,
        16,
    ));
    lines.extend(circle_segments(
        Vec2::new(lw - pitch.penalty_spot_distance, lh * 0.5),
        radius,
        PI - half_angle,
        PI + half_angle,
        16,
    ));

    // Arcos de córner.
    let corner = pitch.corner_arc_radius;
    lines.extend(circle_segments(Vec2::new(0.0, 0.0), corner, 0.0, PI * 0.5, 8));
    lines.extend(circle_segments(
        Vec2::new(lw, 0.0),
        corner,
        PI * 0.5,
        PI,
        8,
    ));
    lines.extend(circle_segments(
        Vec2::new(0.0, lh),
        corner,
        -PI * 0.5,
        0.0,
        8,
    ));
    lines.extend(circle_segments(
        Vec2::new(lw, lh),
        corner,
        PI,
        PI * 1.5,
        8,
    ));

    lines
}

fn circle_segments(
    center: Vec2,
    radius: f32,
    from: f32,
    to: f32,
    steps: usize,
) -> Vec<(Vec2, Vec2)> {
    let steps = steps.max(1);
    let mut out = Vec::with_capacity(steps);
    let mut prev = center + Vec2::from_angle(from) * radius;
    for i in 1..=steps {
        let angle = from + (to - from) * (i as f32 / steps as f32);
        let point = center + Vec2::from_angle(angle) * radius;
        out.push((prev, point));
        prev = point;
    }
    out
}

/// Cuadrilátero del césped proyectado a enteros, recortado contra la cámara.
fn project_quad(camera: &Camera, quad: &[Vec2; 4], vp: (u32, u32)) -> Option<Vec<(i32, i32)>> {
    let points: Vec<Vec3> = quad.iter().map(|p| Vec3::new(p.x, p.y, 0.0)).collect();
    let poly = camera.project_polygon(&points, vp)?;
    Some(
        poly.into_iter()
            .map(|(x, y)| (x.round() as i32, y.round() as i32))
            .collect(),
    )
}

/// Dibuja una línea del plano del césped.
pub fn draw_world_line(
    fb: &mut Framebuffer,
    camera: &Camera,
    a: Vec2,
    b: Vec2,
    color: Color,
    thickness: i32,
) {
    if let Some(((x0, y0), (x1, y1))) = camera.project_segment(a, b, viewport(fb)) {
        fb.draw_line_thick_aa(x0, y0, x1, y1, thickness, color);
    }
}

/// Línea de marca con borde suavizado: núcleo nítido y cobertura fraccional.
///
/// El núcleo conserva el color exacto de la línea (nítido en capturas y tests),
/// mientras que los píxeles vecinos se mezclan con su cobertura real: la marca
/// deja de verse escalonada cuando la cancha está en perspectiva, sin engordar
/// como un halo de offset entero.
fn draw_marking_soft(
    fb: &mut Framebuffer,
    camera: &Camera,
    a: Vec2,
    b: Vec2,
    color: Color,
    thickness: i32,
) {
    let Some(((x0, y0), (x1, y1))) = camera.project_segment(a, b, viewport(fb)) else {
        return;
    };
    // Halo apenas visible: separa la línea del césped sin cambiar su color.
    fb.blend_line_aa(x0, y0, x1, y1, color, 0.12);
    fb.draw_line_thick_aa(x0, y0, x1, y1, thickness, color);
}

/// Dibuja una línea 3D (por ejemplo los postes del arco).
pub fn draw_world_line3(
    fb: &mut Framebuffer,
    camera: &Camera,
    a: Vec3,
    b: Vec3,
    color: Color,
    thickness: i32,
) {
    if let Some(((x0, y0), (x1, y1))) = camera.project_segment3(a, b, viewport(fb)) {
        fb.draw_line_thick_aa(x0, y0, x1, y1, thickness, color);
    }
}

/// Como [`draw_world_line3`] pero mezclando con el fondo: detalles finos
/// (malla de la red, cables, banderines) que no deben tapar la escena.
pub fn draw_world_line3_soft(
    fb: &mut Framebuffer,
    camera: &Camera,
    a: Vec3,
    b: Vec3,
    color: Color,
    alpha: f32,
) {
    if let Some(((x0, y0), (x1, y1))) = camera.project_segment3(a, b, viewport(fb)) {
        fb.blend_line_aa(x0, y0, x1, y1, color, alpha);
    }
}

/// Proyecta y rellena un polígono 3D del mundo (triángulo o cuadrilátero).
///
/// El polígono se recorta contra el plano cercano: si cruza la cámara se dibuja
/// la parte visible en vez de descartarlo entero.
pub fn fill_world_polygon3(fb: &mut Framebuffer, camera: &Camera, points: &[Vec3], color: Color) {
    let vp = viewport(fb);
    let Some(poly) = camera.project_polygon(points, vp) else {
        return;
    };
    let poly: Vec<(i32, i32)> = poly
        .into_iter()
        .map(|(x, y)| (x.round() as i32, y.round() as i32))
        .collect();
    fb.fill_polygon(&poly, color);
}

// ---------------------------------------------------------------------------
// Oclusión: qué estructuras quedan entre la cámara y la cancha
// ---------------------------------------------------------------------------

/// Silueta del campo (rectángulo del césped) proyectada a pantalla.
///
/// Se recorta contra el plano cercano igual que cualquier geometría: con
/// cámaras pegadas al césped el campo puede cruzar la cámara y el polígono
/// devuelto es la parte visible (a veces enorme). Es la referencia contra la
/// que se decide si una estructura de banda taparía la cancha.
pub fn pitch_screen_polygon(camera: &Camera, viewport: (u32, u32)) -> Option<Vec<(f32, f32)>> {
    let pitch = camera.pitch;
    let corners = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(pitch.length, 0.0, 0.0),
        Vec3::new(pitch.length, pitch.width, 0.0),
        Vec3::new(0.0, pitch.width, 0.0),
    ];
    camera.project_polygon(&corners, viewport)
}

/// Rango de una proyección sobre un eje (para el test de ejes separadores).
fn projected_range(poly: &[(f32, f32)], axis: (f32, f32)) -> (f32, f32) {
    let mut min = f32::INFINITY;
    let mut max = f32::NEG_INFINITY;
    for (x, y) in poly {
        let value = x * axis.0 + y * axis.1;
        min = min.min(value);
        max = max.max(value);
    }
    (min, max)
}

/// Si dos polígonos convexos en pantalla comparten algún píxel.
///
/// Ejes separadores: alcanza con encontrar un eje (la normal de cada arista de
/// ambos polígonos) en el que las proyecciones no se toquen. Los polígonos de
/// [`Camera::project_polygon`] son convexos (un cuadrilátero recortado contra un
/// plano sigue siéndolo), así que el test es exacto y barato.
fn convex_polygons_overlap(a: &[(f32, f32)], b: &[(f32, f32)]) -> bool {
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    for poly in [a, b] {
        for i in 0..poly.len() {
            let (x0, y0) = poly[i];
            let (x1, y1) = poly[(i + 1) % poly.len()];
            let axis = (-(y1 - y0), x1 - x0);
            if axis.0 == 0.0 && axis.1 == 0.0 {
                continue;
            }
            let (a_min, a_max) = projected_range(a, axis);
            let (b_min, b_max) = projected_range(b, axis);
            if a_max < b_min || b_max < a_min {
                return false;
            }
        }
    }
    true
}

/// Punto dentro de un polígono (ray casting: vale para cualquier orientación).
fn point_in_polygon(point: (f32, f32), poly: &[(f32, f32)]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    let (x, y) = point;
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (xi, yi) = poly[i];
        let (xj, yj) = poly[j];
        if ((yi > y) != (yj > y)) && (x < (xj - xi) * (y - yi) / (yj - yi) + xi) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// Si dos segmentos se cruzan en un punto interior.
fn segments_intersect(a: (f32, f32), b: (f32, f32), c: (f32, f32), d: (f32, f32)) -> bool {
    let cross = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let d1 = cross(c, d, a);
    let d2 = cross(c, d, b);
    let d3 = cross(a, b, c);
    let d4 = cross(a, b, d);
    ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0))
        && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0))
}

/// Si un segmento en pantalla se cruza con la silueta de la cancha.
fn segment_overlaps_polygon(a: (f32, f32), b: (f32, f32), poly: &[(f32, f32)]) -> bool {
    if poly.len() < 3 {
        return false;
    }
    if point_in_polygon(a, poly) || point_in_polygon(b, poly) {
        return true;
    }
    for i in 0..poly.len() {
        let c = poly[i];
        let d = poly[(i + 1) % poly.len()];
        if segments_intersect(a, b, c, d) {
            return true;
        }
    }
    false
}

/// Si dibujar el polígono 3D encima de la cancha la taparía.
///
/// Se proyectan el polígono y el campo; si sus siluetas se cruzan, el objeto
/// queda entre la cámara y el césped (o directamente encima) y no debe
/// dibujarse después de la cancha. Es el guard de las estructuras de banda
/// (banco, vallas, carteles, túnel) y de cualquier objeto del estadio.
pub fn polygon_covers_pitch(
    camera: &Camera,
    viewport: (u32, u32),
    pitch: &[(f32, f32)],
    points: &[Vec3],
) -> bool {
    let Some(poly) = camera.project_polygon(points, viewport) else {
        return false;
    };
    convex_polygons_overlap(&poly, pitch)
}

/// Si el segmento 3D proyectado se cruza con la silueta de la cancha.
pub fn segment_covers_pitch(
    camera: &Camera,
    viewport: (u32, u32),
    pitch: &[(f32, f32)],
    a: Vec3,
    b: Vec3,
) -> bool {
    let Some((pa, pb)) = camera.project_segment3(a, b, viewport) else {
        return false;
    };
    segment_overlaps_polygon(pa, pb, pitch)
}

/// Entorno de la cancha: fondo, terreno y tribunas del lado lejano.
fn draw_pitch_environment(fb: &mut Framebuffer, camera: &Camera) {
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let s = pitch.scale();

    // Entorno: tribuna oscura arriba y terreno alrededor del campo.
    const STAND: Color = Color::rgb(22, 24, 30);
    const SURROUND: Color = Color::rgb(20, 58, 28);
    fb.clear(STAND);
    if let Some(poly) = project_quad(
        camera,
        &[
            Vec2::new(-60.0 * s, -30.0 * s),
            Vec2::new(pitch.length + 60.0 * s, -30.0 * s),
            Vec2::new(pitch.length + 60.0 * s, pitch.width),
            Vec2::new(-60.0 * s, pitch.width),
        ],
        vp,
    ) {
        fb.fill_polygon(&poly, SURROUND);
    }
    if let Some(poly) = project_quad(
        camera,
        &[
            Vec2::new(-120.0 * s, pitch.width),
            Vec2::new(pitch.length + 120.0 * s, pitch.width),
            Vec2::new(pitch.length + 120.0 * s, pitch.width + 172.0 * s),
            Vec2::new(-120.0 * s, pitch.width + 172.0 * s),
        ],
        vp,
    ) {
        fb.fill_polygon(&poly, STAND);
    }
    // Filas de tribuna para dar profundidad.
    for row in [8.0, 16.0, 26.0, 38.0, 52.0, 70.0, 92.0, 122.0] {
        draw_world_line(
            fb,
            camera,
            Vec2::new(-120.0 * s, pitch.width + row * s),
            Vec2::new(pitch.length + 120.0 * s, pitch.width + row * s),
            Color::rgb(30, 33, 41),
            1,
        );
    }
}

/// Dibuja la cancha completa: entorno, césped, marcas, arcos, detalles y puntos.
pub fn draw_pitch(fb: &mut Framebuffer, camera: &Camera) {
    draw_pitch_styled(fb, camera, &SurfaceStyle::default());
}

/// Igual que [`draw_pitch`] pero con una superficie configurable: mojada,
/// con charcos y brillo, o seca.
pub fn draw_pitch_styled(fb: &mut Framebuffer, camera: &Camera, surface: &SurfaceStyle) {
    draw_pitch_environment(fb, camera);
    draw_pitch_field_styled(fb, camera, surface);
    draw_pitch_details(fb, camera);
}

/// Dibuja sólo el césped, las franjas y las marcas, sin limpiar el fondo ni
/// pintar el entorno.
///
/// Pensado para componer la cancha encima de una presentación ya dibujada
/// (por ejemplo [`crate::stadium::draw_stadium`]).
pub fn draw_pitch_field(fb: &mut Framebuffer, camera: &Camera) {
    draw_pitch_field_styled(fb, camera, &SurfaceStyle::default());
}

/// Mezclador entero determinista (finalizador tipo MurmurHash3) para la
/// textura del césped: sin RNG con estado, el mismo cuadro siempre.
fn mix32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2_AE35);
    x ^= x >> 16;
    x
}

/// Tablas de ruido del césped precalculadas una vez por hilo.
///
/// La textura de pasto recorre la pantalla celda por celda y antes hacía cuatro
/// `mix32` por celda (dos de ellos dependían sólo de la fila o sólo de la
/// columna). Esos valores se guardan en tablas de 1024 entradas: el mismo
/// patrón de siempre, la mitad del trabajo por celda. El índice se repite cada
/// 1024 celdas (6144 px de ancho), muy por encima de 4K.
struct GrassNoise {
    x_mix: Vec<u32>,
    x_patch: Vec<u32>,
    y_mix: Vec<u32>,
    y_patch: Vec<u32>,
}

/// Cantidad de entradas de las tablas de ruido del césped.
const GRASS_NOISE_LEN: u32 = 1024;

impl GrassNoise {
    fn new() -> GrassNoise {
        let range: Vec<u32> = (0..GRASS_NOISE_LEN).collect();
        GrassNoise {
            x_mix: range.iter().map(|x| mix32(*x)).collect(),
            x_patch: range.iter().map(|x| mix32(*x / 8)).collect(),
            y_mix: range.iter().map(|y| mix32(y.rotate_left(11))).collect(),
            y_patch: range
                .iter()
                .map(|y| mix32((*y / 6).rotate_left(11)))
                .collect(),
        }
    }
}

thread_local! {
    /// Tablas de ruido del césped, compartidas por todos los cuadros del hilo.
    static GRASS_NOISE: GrassNoise = GrassNoise::new();
}

/// Gradiente de profundidad sobre el césped: la luz de los reflectores pega
/// más cerca de la tribuna lejana y el campo se apaga hacia el espectador.
///
/// Es puramente aditivo sobre lo ya pintado y arranca con alpha 0 a un cuarto
/// de la cancha, así las franjas conservan su color exacto en la zona lejana.
fn draw_pitch_depth_gradient(fb: &mut Framebuffer, camera: &Camera) {
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let Some(far) = camera.project(Vec2::new(pitch.length * 0.5, pitch.width), vp) else {
        return;
    };
    let Some(near) = camera.project(Vec2::new(pitch.length * 0.5, 0.0), vp) else {
        return;
    };
    let y0 = far.y.round() as i32;
    let y1 = near.y.round() as i32;
    if y1 <= y0 {
        return;
    }
    let h = fb.height() as i32;
    // Verde profundo: oscurece sin cambiar el tono del pasto.
    let tint = Color::rgb(10, 46, 22);
    for y in y0..h {
        let t = ((y - y0) as f32 / (y1 - y0) as f32).clamp(0.0, 1.0);
        let ramp = ((t - 0.30) / 0.70).max(0.0);
        let alpha = 0.14 * ramp.powf(1.4);
        if alpha < 0.004 {
            continue;
        }
        // Alpha dithered 4x4: el degradado de profundidad es muy tenue y sin
        // dithering se ven bandas horizontales sobre el césped.
        fb.blend_row_dithered(y, tint, alpha);
    }
}

/// Textura fina de césped: briznas cortas deterministas sobre la franja de la
/// cancha, con variación en dos escalas.
///
/// La escala gruesa (parches) decide si el tramo está más claro o más oscuro y
/// qué densidad de briznas tiene; la fina (celda de 6x4 píxeles) dibuja la
/// brizna. Es una sola pasada por celda: el moteado no cuesta más que antes y
/// el césped deja de ser un color plano.
fn draw_grass_texture(fb: &mut Framebuffer, camera: &Camera) {
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let Some(far) = camera.project(Vec2::new(pitch.length * 0.5, pitch.width), vp) else {
        return;
    };
    let Some(near) = camera.project(Vec2::new(pitch.length * 0.5, 0.0), vp) else {
        return;
    };
    let y0 = far.y.round().max(0.0) as usize;
    let y1 = ((near.y.round() as usize) + fb.height() / 8).min(fb.height());
    let light = Color::rgb(118, 188, 108);
    let dark = Color::rgb(12, 54, 26);
    let dry = Color::rgb(150, 158, 88);
    let seed = 0x5EED_2017u32;
    GRASS_NOISE.with(|noise| {
        let mut cell_y = 0u32;
        let mut y = y0;
        while y < y1 {
            let index_y = (cell_y % GRASS_NOISE_LEN) as usize;
            let y_mix = noise.y_mix[index_y];
            let y_patch = noise.y_patch[index_y];
            let mut cell_x = 0u32;
            let mut x = 0usize;
            while x < fb.width() {
                let index_x = (cell_x % GRASS_NOISE_LEN) as usize;
                // Parche de escala gruesa (8x6 celdas finas): un gradiente suave
                // entre zonas más iluminadas y más sombreadas del césped.
                let patch_hash = mix32(seed ^ noise.x_patch[index_x] ^ y_patch);
                let patch = (patch_hash >> 8 & 0xFF) as f32 / 255.0;
                let hash = mix32(patch_hash ^ noise.x_mix[index_x] ^ y_mix);
                let pick = hash % 100;
                // Densidad variable: los parches claros tienen más briznas.
                let threshold = 22 + (patch * 34.0) as u32;
                if pick < threshold {
                    let (color, alpha) = if patch > 0.55 {
                        (light, 0.03 + (hash >> 8 & 0x7) as f32 * 0.009)
                    } else if patch < 0.28 {
                        (dark, 0.05 + (hash >> 8 & 0x7) as f32 * 0.011)
                    } else if hash >> 5 & 0x3 == 0 {
                        // Manchones secos dispersos: rompen el verde uniforme.
                        (dry, 0.03 + (hash >> 8 & 0x3) as f32 * 0.008)
                    } else {
                        (dark, 0.04 + (hash >> 8 & 0x7) as f32 * 0.010)
                    };
                    let len = 1 + (hash >> 12 & 0x3) as usize;
                    for dx in 0..len {
                        fb.blend_pixel((x + dx) as i32, y as i32, color, alpha);
                    }
                }
                cell_x += 1;
                x += 6;
            }
            cell_y += 1;
            y += 4;
        }
    });
}

/// Desgaste del césped: zonas donde el pasto está más pisado y pelado.
///
/// Cada zona es una elipse del mundo que se proyecta y se rellena por anillos
/// concéntricos de baja opacidad: el borde se desvanece en vez de cortar en
/// seco. Son pocas y chicas, así el costo es marginal.
fn draw_pitch_wear(fb: &mut Framebuffer, camera: &Camera, wetness: f32) {
    // (centro x, centro y, radio largo, radio corto, intensidad, color)
    // Las zonas están escritas para la cancha reglamentaria y se escalan con
    // la cancha efectiva del partido.
    let pitch = camera.pitch;
    let s = pitch.scale();
    let goal_y = pitch.width * 0.5;
    let dry = Color::rgb(122, 116, 74);
    let mud = Color::rgb(96, 84, 58);
    let zones: [(f32, f32, f32, f32, f32, Color); 16] = [
        // Boca de cada arco y área chica: el arquero y los delanteros la pisan.
        (4.0, goal_y, 9.0, 12.0, 0.20, dry),
        (PITCH_LENGTH - 4.0, goal_y, 9.0, 12.0, 0.20, dry),
        // Área chica, donde se mueve el arquero.
        (5.5, goal_y, 4.5, 5.5, 0.14, mud),
        (PITCH_LENGTH - 5.5, goal_y, 4.5, 5.5, 0.14, mud),
        // Punto penal de cada lado.
        (11.0, goal_y, 5.5, 4.5, 0.12, Color::rgb(132, 128, 86)),
        (
            PITCH_LENGTH - 11.0,
            goal_y,
            5.5,
            4.5,
            0.12,
            Color::rgb(132, 128, 86),
        ),
        // Frente del área grande: el ida y vuelta de los mediocampistas.
        (16.5, goal_y, 9.0, 16.0, 0.09, Color::rgb(104, 118, 70)),
        (
            PITCH_LENGTH - 16.5,
            goal_y,
            9.0,
            16.0,
            0.09,
            Color::rgb(104, 118, 70),
        ),
        // Círculo central.
        (
            PITCH_LENGTH * 0.5,
            PITCH_WIDTH * 0.5,
            11.0,
            8.0,
            0.11,
            Color::rgb(104, 122, 70),
        ),
        // Punto central: se patea y se defiende el círculo.
        (PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5, 3.2, 2.6, 0.10, mud),
        // Corredor de la línea de banda cercana (donde corre el árbitro).
        (
            PITCH_LENGTH * 0.5,
            1.5,
            30.0,
            2.4,
            0.08,
            Color::rgb(96, 116, 72),
        ),
        // Y el de la banda lejana, menos pisado.
        (
            PITCH_LENGTH * 0.5,
            PITCH_WIDTH - 1.5,
            30.0,
            2.2,
            0.06,
            Color::rgb(96, 116, 72),
        ),
        // Cuatro córners: el área de saque de esquina se pela.
        (0.8, 0.8, 2.6, 2.0, 0.10, dry),
        (PITCH_LENGTH - 0.8, 0.8, 2.6, 2.0, 0.10, dry),
        (0.8, PITCH_WIDTH - 0.8, 2.6, 2.0, 0.09, dry),
        (PITCH_LENGTH - 0.8, PITCH_WIDTH - 0.8, 2.6, 2.0, 0.09, dry),
    ];
    let wet = if wetness.is_finite() {
        wetness.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let vp = viewport(fb);
    const STEPS: usize = 20;
    // Dos anillos por zona: un borde tenue y un núcleo más marcado. Con más
    // anillos el degradado es más suave pero el relleno cuesta píxeles.
    const RINGS: usize = 2;
    for (cx, cy, rx, ry, strength, color) in zones {
        // Coordenadas reglamentarias → cancha efectiva del partido.
        let (cx, cy, rx, ry) = (cx * s, cy * s, rx * s, ry * s);
        // Con la cancha mojada el desgaste se lee como barro: más oscuro y un
        // poco más marcado, sobre todo en las zonas de más tránsito.
        let color = color.lerp(Color::rgb(64, 56, 40), wet * 0.45);
        let strength = strength * (1.0 + wet * 0.25);
        for ring in 0..RINGS {
            // De afuera hacia adentro: cada anillo más chico y más opaco.
            let scale = 1.0 - ring as f32 * 0.32;
            let alpha = strength * (0.30 + ring as f32 * 0.55);
            let mut poly = Vec::with_capacity(STEPS);
            let mut visible = true;
            for i in 0..STEPS {
                let angle = TAU * i as f32 / STEPS as f32;
                // Contorno irregular y estable: dos armónicos suaves.
                let wobble =
                    1.0 + 0.12 * (angle * 3.0 + cx).sin() + 0.06 * (angle * 5.0 - cy).sin();
                let world = Vec2::new(
                    cx + angle.cos() * rx * scale * wobble,
                    cy + angle.sin() * ry * scale * wobble,
                );
                match camera.project(world, vp) {
                    Some(p) if p.x.is_finite() && p.y.is_finite() => {
                        poly.push((p.x.round() as i32, p.y.round() as i32));
                    }
                    _ => {
                        visible = false;
                        break;
                    }
                }
            }
            if visible && poly.len() >= 3 {
                fb.blend_polygon(&poly, color, alpha);
            }
        }
    }
}

/// Igual que [`draw_pitch_field`] con superficie configurable.
///
/// La humedad oscurece el césped y agrega reflejos, charcos deterministas y
/// destellos; con humedad 0 el resultado es el césped seco de siempre.
pub fn draw_pitch_field_styled(fb: &mut Framebuffer, camera: &Camera, surface: &SurfaceStyle) {
    draw_pitch_field_styled_with(fb, camera, surface, &MowingStyle::default());
}

/// Estilo del patrón de corte del césped.
///
/// Las franjas alternadas no son sólo dos colores: cada una tiene su **albedo**
/// (cuánto aclara u oscurece el pasto) y su **rugosidad** (cuánto refleja la
/// luz). Las franjas cortadas en un sentido quedan más lisas y brillan apenas;
/// las del otro, más ásperas y mate. Es lo que hace legible el damero de un
/// estadio sin agregar texturas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MowingStyle {
    /// Cantidad de franjas a lo largo de la cancha.
    pub stripes: u32,
    /// Contraste de albedo entre franjas (0..1).
    pub albedo: f32,
    /// Contraste de rugosidad entre franjas (0..1).
    pub roughness: f32,
    /// Semilla de la variación fina determinista.
    pub seed: u32,
}

impl Default for MowingStyle {
    fn default() -> Self {
        Self {
            stripes: 20,
            albedo: 0.10,
            roughness: 0.45,
            seed: 0x5EED_2017,
        }
    }
}

/// Albedo y rugosidad de una franja de corte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripeShading {
    /// Ajuste de albedo en `-1..1`: positivo aclara, negativo oscurece.
    pub albedo: f32,
    /// Rugosidad en `0..1`: 0 = lisa y brillante, 1 = áspera y mate.
    pub roughness: f32,
}

impl MowingStyle {
    /// Cantidad efectiva de franjas (acotada y nunca cero).
    pub fn stripe_count(&self) -> u32 {
        self.stripes.clamp(2, 48)
    }

    /// Albedo y rugosidad de la franja `stripe` (se repite cada `stripe_count`).
    pub fn shading(&self, stripe: u32) -> StripeShading {
        let count = self.stripe_count();
        let index = stripe % count;
        let alternating = if index.is_multiple_of(2) { 1.0f32 } else { -1.0 };
        // Variación fina estable: la misma franja siempre da el mismo valor.
        let noise = (mix32(self.seed ^ mix32(index)) >> 8 & 0xFF) as f32 / 255.0 - 0.5;
        let albedo = (alternating * 0.75 + noise * 0.5) * self.albedo.clamp(0.0, 1.0);
        let contrast = self.roughness.clamp(0.0, 1.0);
        let roughness = (0.5 + (-alternating * 0.5 + noise * 0.12) * contrast).clamp(0.0, 1.0);
        StripeShading { albedo, roughness }
    }
}

/// Pinta las franjas base del césped. Devuelve cuántas franjas dibujó.
///
/// Los dos colores históricos se mantienen exactos (el primer plano no cambió
/// de tono): el estilo sólo decide cuántas franjas hay.
pub fn draw_mowing_stripes(
    fb: &mut Framebuffer,
    camera: &Camera,
    surface: &SurfaceStyle,
    style: &MowingStyle,
) -> u32 {
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let stripes = style.stripe_count();
    let mut drawn = 0;
    // Color base de cada franja (antes de la humedad y el albedo del corte).
    let stripe_base = |index: u32| {
        if index.is_multiple_of(2) {
            Color::rgb(46, 132, 60)
        } else {
            Color::rgb(38, 118, 52)
        }
    };
    for i in 0..stripes {
        let x0 = i as f32 * pitch.length / stripes as f32;
        let x1 = (i + 1) as f32 * pitch.length / stripes as f32;
        let quad = [
            Vec2::new(x0, 0.0),
            Vec2::new(x1, 0.0),
            Vec2::new(x1, pitch.width),
            Vec2::new(x0, pitch.width),
        ];
        if let Some(poly) = project_quad(camera, &quad, vp) {
            let base = stripe_base(i);
            // Albedo de la franja aplicado al color de relleno: modular acá es
            // gratis (se pinta una sola vez), no una pasada extra por píxel.
            let shading = style.shading(i);
            let mut color = surface.grass_color(base);
            if shading.albedo.abs() > 0.004 {
                let tint = if shading.albedo > 0.0 {
                    Color::rgb(196, 226, 150)
                } else {
                    Color::rgb(8, 40, 20)
                };
                color = color.lerp(tint, shading.albedo.abs() * 0.35);
            }
            fb.fill_polygon(&poly, color);
            drawn += 1;
        }
    }
    // Transición suave: el borde entre franjas es un escalón de color duro.
    // Se mezcla una banda angosta con el promedio de las dos franjas y se
    // remata con una línea AA tenue; el degradado resultante evita el banding
    // sin repintar la cancha entera.
    for i in 1..stripes {
        let x = i as f32 * pitch.length / stripes as f32;
        let half = 0.20;
        let quad = [
            Vec2::new(x - half, 0.0),
            Vec2::new(x + half, 0.0),
            Vec2::new(x + half, pitch.width),
            Vec2::new(x - half, pitch.width),
        ];
        let Some(poly) = project_quad(camera, &quad, vp) else {
            continue;
        };
        let mid = surface
            .grass_color(stripe_base(i - 1))
            .lerp(surface.grass_color(stripe_base(i)), 0.5);
        fb.blend_polygon(&poly, mid, 0.55);
        if let Some(((x0, y0), (x1, y1))) =
            camera.project_segment(Vec2::new(x, 0.0), Vec2::new(x, pitch.width), vp)
        {
            fb.blend_line_aa(x0, y0, x1, y1, mid.shade(1.08), 0.35);
        }
    }
    drawn
}

/// Reflejos verticales del estadio sobre el césped mojado.
///
/// Son vetas largas y finas que bajan desde la tribuna lejana hacia el
/// espectador, en el color frío de las luces. Se mezclan muy por debajo de las
/// marcas: con la cancha seca no se dibuja nada y con lluvia apenas se insinúan.
fn draw_wet_light_streaks(fb: &mut Framebuffer, camera: &Camera, wetness: f32) {
    let wet = if wetness.is_finite() {
        wetness.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if wet <= 0.2 {
        return;
    }
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let streaks = 9u32;
    for i in 0..streaks {
        let jitter = (mix32(i ^ 0x51ED) >> 8 & 0xFF) as f32 / 255.0 - 0.5;
        let x = pitch.length * (i as f32 + 0.5) / streaks as f32 + jitter * 4.0;
        let far = Vec2::new(x, pitch.width * 0.94);
        let near = Vec2::new(x + jitter * 2.0, pitch.width * 0.22);
        let Some(((x0, y0), (x1, y1))) = camera.project_segment(far, near, vp) else {
            continue;
        };
        let tint = (mix32(i.wrapping_mul(7)) >> 8 & 0xFF) as f32 / 255.0;
        let alpha = wet * (0.030 + 0.035 * tint);
        let color = Color::rgb(168, 196, 214);
        fb.blend_line_aa(x0, y0, x1, y1, color, alpha);
        fb.blend_line_aa(x0 - 1.0, y0, x1 - 1.0, y1, color.shade(0.82), alpha * 0.55);
        fb.blend_line_aa(x0 + 1.0, y0, x1 + 1.0, y1, color.shade(0.82), alpha * 0.55);
    }
}

/// Marca la rugosidad de cada franja de corte con un brillo tenue en el borde.
///
/// El albedo ya se aplicó en el relleno de [`draw_mowing_stripes`]; acá sólo se
/// dibuja el filo donde una franja lisa (rugosidad baja) corta contra una áspera:
/// una línea por límite, no un polígono entero. El costo es
/// `O(franjas × alto de pantalla)`, despreciable frente a repintar la cancha.
pub fn draw_mowing_modulation(fb: &mut Framebuffer, camera: &Camera, style: &MowingStyle) -> u32 {
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let stripes = style.stripe_count();
    let mut drawn = 0;
    for i in 0..stripes {
        let x = i as f32 * pitch.length / stripes as f32;
        let previous = style.shading((i + stripes - 1) % stripes);
        let current = style.shading(i);
        // El borde entre una franja lisa y una áspera refleja la luz del estadio.
        let sheen = ((previous.roughness - current.roughness).abs() * 0.08).clamp(0.0, 0.08);
        if sheen <= 0.002 {
            continue;
        }
        let Some(((x0, y0), (x1, y1))) =
            camera.project_segment(Vec2::new(x, 0.0), Vec2::new(x, pitch.width), vp)
        else {
            continue;
        };
        fb.blend_line(
            x0.round() as i32,
            y0.round() as i32,
            x1.round() as i32,
            y1.round() as i32,
            Color::rgb(206, 232, 214),
            sheen,
        );
        drawn += 1;
    }
    drawn
}

/// Igual que [`draw_pitch_field_styled`] pero con el patrón de corte elegido.
pub fn draw_pitch_field_styled_with(
    fb: &mut Framebuffer,
    camera: &Camera,
    surface: &SurfaceStyle,
    mowing: &MowingStyle,
) {
    let vp = viewport(fb);
    let pitch = camera.pitch;

    // Franjas de corte con su albedo base.
    draw_mowing_stripes(fb, camera, surface, mowing);

    // Profundidad, textura y brillo de superficie mojada, debajo de las marcas
    // para que las líneas blancas sigan nítidas.
    draw_pitch_depth_gradient(fb, camera);
    fx::draw_aerial_haze(fb, camera, 0.16);
    draw_grass_texture(fb, camera);
    draw_mowing_modulation(fb, camera, mowing);
    draw_pitch_wear(fb, camera, surface.wetness());
    fx::draw_wet_sheen(fb, camera, surface);
    draw_wet_light_streaks(fb, camera, surface.wetness());

    // Marcas: núcleo nítido con borde suavizado. A 720p el núcleo es de 1 px,
    // así la cancha se lee fina y no como una red de cintas blancas.
    let thickness = ((fb.height() as i32) / 480).clamp(1, 3);
    let line_color = Color::rgb(228, 240, 228);
    for (a, b) in pitch_markings_in(pitch) {
        draw_marking_soft(fb, camera, a, b, line_color, thickness);
    }

    // Puntos penales y central.
    for spot in [
        Vec2::new(pitch.length * 0.5, pitch.width * 0.5),
        Vec2::new(pitch.penalty_spot_distance, pitch.width * 0.5),
        Vec2::new(pitch.length - pitch.penalty_spot_distance, pitch.width * 0.5),
    ] {
        if let Some(p) = camera.project(spot, vp) {
            let r = spot_radius(p.scale);
            fb.fill_circle(p.x.round() as i32, p.y.round() as i32, r, line_color);
        }
    }

    draw_goal(fb, camera, 0.0, 1.0, line_color, thickness);
    draw_goal(fb, camera, pitch.length, -1.0, line_color, thickness);
}

/// Radio en píxeles de los puntos de la cancha (central y penales).
///
/// Crece con la escala proyectada pero con techo: en un plano muy cercano la
/// escala llega a cientos de píxeles por metro y el punto se convertía en un
/// disco blanco gigante sobre el césped.
fn spot_radius(scale: f32) -> i32 {
    if scale.is_finite() {
        (0.25 * scale).clamp(1.0, 3.5) as i32
    } else {
        1
    }
}

/// Altura de los postes (metros).
pub const GOAL_POST_HEIGHT: f32 = GOAL_HEIGHT;
/// Profundidad de la red detrás de la línea de gol (metros).
pub const GOAL_NET_DEPTH: f32 = 2.0;
/// Altura del fondo de la red (metros): algo menos que el travesaño para que
/// el techo de la malla quede en pendiente.
const GOAL_NET_BACK_HEIGHT: f32 = 2.0;
/// Color de la malla de la red (más apagado que las líneas de la cancha).
const GOAL_NET_COLOR: Color = Color::rgb(196, 208, 200);

/// Boca del arco sobre el eje `y` para una cancha dada.
pub fn goal_mouth_y_in(pitch: PitchGeometry) -> (f32, f32) {
    (
        (pitch.width - pitch.goal_width) * 0.5,
        (pitch.width + pitch.goal_width) * 0.5,
    )
}

fn goal_y0(pitch: PitchGeometry) -> f32 {
    goal_mouth_y_in(pitch).0
}

fn goal_y1(pitch: PitchGeometry) -> f32 {
    goal_mouth_y_in(pitch).1
}

/// Segmentos 3D de la malla de una red de arco.
///
/// La red tiene tres paneles (fondo, laterales y techo) apoyados en el marco:
/// los postes sobre `line_x` y el fondo [`GOAL_NET_DEPTH`] metros detrás.
/// `inward` es `1` para el arco izquierdo y `-1` para el derecho.
pub fn goal_net_segments(pitch: PitchGeometry, line_x: f32, inward: f32) -> Vec<(Vec3, Vec3)> {
    let back_x = line_x - inward * GOAL_NET_DEPTH;
    let y0 = goal_y0(pitch);
    let y1 = goal_y1(pitch);
    let front_top = GOAL_POST_HEIGHT;
    let back_top = GOAL_NET_BACK_HEIGHT;
    let mut lines = Vec::with_capacity(96);

    // Fondo: parrilla vertical y horizontal. La malla se hunde apenas en el
    // centro (la red cuelga entre los postes) para que no se vea como un vidrio.
    const BACK_COLS: usize = 24;
    const BACK_ROWS: usize = 12;
    let sag = |t: usize, total: usize| -> f32 {
        let x = t as f32 / total as f32;
        (x * PI).sin() * 0.05
    };
    for i in 0..=BACK_COLS {
        let y = y0 + (y1 - y0) * i as f32 / BACK_COLS as f32;
        let droop = sag(i, BACK_COLS);
        lines.push((
            Vec3::new(back_x + inward * droop, y, 0.0),
            Vec3::new(back_x + inward * droop, y, back_top - droop),
        ));
    }
    for i in 0..=BACK_ROWS {
        let z = back_top * i as f32 / BACK_ROWS as f32;
        // Las cuerdas horizontales bajas cuelgan más: la red se abre abajo.
        let droop = sag(i, BACK_ROWS) * (1.2 - 0.4 * z / back_top);
        lines.push((
            Vec3::new(back_x, y0, z),
            Vec3::new(back_x, y1, (z - droop).max(0.0)),
        ));
    }

    // Laterales: la malla baja desde los postes hasta el fondo.
    const SIDE_STEPS: usize = 12;
    for y_side in [y0, y1] {
        for i in 0..=SIDE_STEPS {
            let t = i as f32 / SIDE_STEPS as f32;
            let x = line_x + (back_x - line_x) * t;
            let z_top = front_top + (back_top - front_top) * t;
            lines.push((Vec3::new(x, y_side, 0.0), Vec3::new(x, y_side, z_top)));
        }
        for i in 0..=SIDE_STEPS {
            let t = i as f32 / SIDE_STEPS as f32;
            lines.push((
                Vec3::new(line_x, y_side, front_top * t),
                Vec3::new(back_x, y_side, back_top * t),
            ));
        }
    }

    // Techo en pendiente desde el travesaño hasta el fondo.
    const TOP_COLS: usize = 24;
    for i in 0..=TOP_COLS {
        let y = y0 + (y1 - y0) * i as f32 / TOP_COLS as f32;
        lines.push((
            Vec3::new(line_x, y, front_top),
            Vec3::new(back_x, y, back_top),
        ));
    }
    const TOP_ROWS: usize = 9;
    for i in 0..=TOP_ROWS {
        let t = i as f32 / TOP_ROWS as f32;
        let x = line_x + (back_x - line_x) * t;
        let z = front_top + (back_top - front_top) * t;
        lines.push((Vec3::new(x, y0, z), Vec3::new(x, y1, z)));
    }

    lines
}

/// Reacción elástica de la red cuando entra un gol.
///
/// La malla se comporta como una membrana: el remate la empuja hacia atrás y
/// después oscila y se apaga. Es un modelo puramente determinista (sin estado):
/// el desplazamiento sale del impulso y de la edad en segundos.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NetReaction {
    /// Impulso del remate: 0 = red quieta, 1 = golpe fuerte.
    pub impulse: f32,
    /// Tiempo transcurrido desde el golpe, en segundos.
    pub age: f32,
}

impl NetReaction {
    /// Red en reposo (sin gol): el dibujo es idéntico al arco normal.
    pub const REST: NetReaction = NetReaction {
        impulse: 0.0,
        age: 0.0,
    };

    /// Reacción de un remate; los valores se acotan y los no finitos caen a 0.
    pub fn new(impulse: f32, age: f32) -> Self {
        Self {
            impulse: if impulse.is_finite() {
                impulse.clamp(0.0, 1.0)
            } else {
                0.0
            },
            age: if age.is_finite() { age.max(0.0) } else { 0.0 },
        }
    }

    /// Desplazamiento actual de la malla, en metros.
    ///
    /// Arranca en 0 (la red está tensa), crece con el primer rebote y decae
    /// exponencialmente: después de ~2 segundos es prácticamente nulo.
    pub fn displacement(self) -> f32 {
        let impulse = if self.impulse.is_finite() {
            self.impulse.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let age = if self.age.is_finite() {
            self.age.max(0.0)
        } else {
            0.0
        };
        if impulse <= 0.0 {
            return 0.0;
        }
        impulse * (-age * 2.6).exp() * (age * 16.0).sin()
    }

    /// Si la red ya está quieta (no hace falta la versión reactiva).
    pub fn is_resting(self) -> bool {
        self.displacement().abs() < 1e-5
    }

    /// Deformación de un punto de la red a fracción de profundidad `t`
    /// (0 en la línea de gol, 1 en el fondo): empuje hacia atrás, levantamiento
    /// y apertura lateral, en metros.
    ///
    /// Es la única fórmula de la reacción: el dibujo 2D de la red y la malla
    /// 3D del arco la comparten, así el golpe se ve igual en los dos caminos.
    /// El desplazamiento crece desde el frente (donde la red está fija a los
    /// postes) hacia el fondo, con un ripple vertical que viaja y se apaga.
    pub fn deform(self, t: f32) -> (f32, f32, f32) {
        let displacement = self.displacement();
        let t = if t.is_finite() { t.clamp(0.0, 1.0) } else { 0.0 };
        if displacement.abs() < 1e-5 {
            return (0.0, 0.0, 0.0);
        }
        let bulge = t * t;
        let ripple = (t * 3.0 - self.age * 7.0).sin() * 0.22;
        let push = displacement * bulge * (1.0 + ripple);
        let lift = displacement.abs() * 0.18 * bulge * (t * PI).sin();
        let lateral = displacement.abs() * 0.10 * bulge * (t * PI).sin();
        (push, lift, lateral)
    }
}

/// Segmentos de la malla con la deformación de un gol.
///
/// El desplazamiento crece desde el frente del arco (donde la red está fija a
/// los postes) hacia el fondo, con un leve ripple vertical. Con
/// [`NetReaction::REST`] devuelve exactamente [`goal_net_segments`].
pub fn goal_net_segments_reacting(
    pitch: PitchGeometry,
    line_x: f32,
    inward: f32,
    reaction: NetReaction,
) -> Vec<(Vec3, Vec3)> {
    let mut segments = goal_net_segments(pitch, line_x, inward);
    let displacement = reaction.displacement();
    if displacement.abs() < 1e-5 {
        return segments;
    }
    let depth = GOAL_NET_DEPTH.max(1e-3);
    let center_y = (goal_y0(pitch) + goal_y1(pitch)) * 0.5;
    for (a, b) in segments.iter_mut() {
        for point in [a, b] {
            // 0 en la línea de gol, 1 en el fondo de la red.
            let t = ((line_x - point.x) / (inward * depth)).clamp(0.0, 1.0);
            let side = if point.y >= center_y { 1.0 } else { -1.0 };
            let (push, lift, lateral) = reaction.deform(t);
            point.x -= inward * push;
            point.z += lift;
            point.y += side * lateral;
        }
    }
    segments
}

/// Grosor de los postes en píxeles según la escala proyectada del arco: de
/// lejos es una línea fina y de cerca el poste gana volumen.
fn goal_post_thickness(camera: &Camera, vp: (u32, u32), line_x: f32) -> i32 {
    let pitch = camera.pitch;
    camera
        .project(Vec2::new(line_x, pitch.width * 0.5), vp)
        .map(|p| ((0.10 * p.scale).round() as i32).clamp(1, 6))
        .unwrap_or(1)
}

/// Dibuja un arco con la red reaccionando a un gol.
#[allow(clippy::too_many_arguments)]
pub fn draw_goal_reacting(
    fb: &mut Framebuffer,
    camera: &Camera,
    line_x: f32,
    inward: f32,
    color: Color,
    thickness: i32,
    reaction: NetReaction,
) {
    let pitch = camera.pitch;
    let back_x = line_x - inward * GOAL_NET_DEPTH;
    let y0 = goal_y0(pitch);
    let y1 = goal_y1(pitch);

    // Base de la red sobre el césped.
    for (a, b) in [
        (Vec2::new(line_x, y0), Vec2::new(back_x, y0)),
        (Vec2::new(line_x, y1), Vec2::new(back_x, y1)),
        (Vec2::new(back_x, y0), Vec2::new(back_x, y1)),
    ] {
        draw_world_line(fb, camera, a, b, color, thickness);
    }

    // Malla: líneas finas con perspectiva para que se lea la profundidad. Si la
    // red se mueve, se aclara un poco para que se note el golpe.
    let net_color = if reaction.is_resting() {
        GOAL_NET_COLOR
    } else {
        GOAL_NET_COLOR.shade(1.18)
    };
    for (index, (a, b)) in goal_net_segments_reacting(pitch, line_x, inward, reaction)
        .into_iter()
        .enumerate()
    {
        // Perspectiva: la malla del fondo se apaga y la del frente conserva el
        // color base. Alternar el tono de las cuerdas ayuda a leer la trama.
        let depth_t = ((line_x - (a.x + b.x) * 0.5) / (inward * GOAL_NET_DEPTH)).clamp(0.0, 1.0);
        let thread = if depth_t < 0.5 {
            net_color
        } else if index % 2 == 0 {
            net_color.shade(0.88 - 0.16 * (depth_t - 0.5))
        } else {
            net_color.shade(0.80 - 0.12 * (depth_t - 0.5))
        };
        draw_world_line3(fb, camera, a, b, thread, 1);
    }

    // Postes y travesaño, por delante de la malla. El grosor crece con la
    // escala proyectada para que un primer plano no se vea como alambre.
    let vp = viewport(fb);
    let post_thickness = goal_post_thickness(camera, vp, line_x).max(thickness);
    let center_y = (y0 + y1) * 0.5;
    let outline = Color::rgb(12, 14, 16);
    let highlight = color.shade(1.30);

    // Marco trasero de la red: dos parantes finos en las esquinas del fondo.
    for y_side in [y0, y1] {
        draw_world_line3(
            fb,
            camera,
            Vec3::new(back_x, y_side, 0.0),
            Vec3::new(back_x, y_side, GOAL_NET_BACK_HEIGHT),
            GOAL_NET_COLOR.shade(0.8),
            1,
        );
    }

    // Parantes: contorno oscuro, caño claro y filo iluminado del lado de
    // adentro. La base lleva una sombra chata para que el poste se apoye.
    for y_side in [y0, y1] {
        let bottom = Vec3::new(line_x, y_side, 0.0);
        let top = Vec3::new(line_x, y_side, GOAL_POST_HEIGHT);
        draw_world_line3(fb, camera, bottom, top, outline, post_thickness + 2);
        draw_world_line3(fb, camera, bottom, top, color, post_thickness);
        let inward_y = if y_side < center_y { 0.10 } else { -0.10 };
        draw_world_line3(
            fb,
            camera,
            Vec3::new(bottom.x, bottom.y + inward_y, 0.12),
            Vec3::new(top.x, top.y + inward_y, GOAL_POST_HEIGHT - 0.12),
            highlight,
            1,
        );
        if let Some(p) = camera.project(Vec2::new(bottom.x, bottom.y), vp) {
            let px = p.x.round() as i32;
            let py = p.y.round() as i32;
            fb.blend_ellipse(
                px,
                py,
                ((0.22 * p.scale).round() as i32).max(1),
                ((0.08 * p.scale).round() as i32).max(1),
                Color::rgb(18, 36, 22),
                0.45,
            );
        }
    }

    // Travesaño con el mismo tratamiento (el filo va arriba).
    let bar_a = Vec3::new(line_x, y0, GOAL_POST_HEIGHT);
    let bar_b = Vec3::new(line_x, y1, GOAL_POST_HEIGHT);
    draw_world_line3(fb, camera, bar_a, bar_b, outline, post_thickness + 2);
    draw_world_line3(fb, camera, bar_a, bar_b, color, post_thickness);
    draw_world_line3(
        fb,
        camera,
        Vec3::new(bar_a.x, bar_a.y, bar_a.z - 0.07),
        Vec3::new(bar_b.x, bar_b.y, bar_b.z - 0.07),
        highlight,
        1,
    );
}

fn draw_goal(
    fb: &mut Framebuffer,
    camera: &Camera,
    line_x: f32,
    inward: f32,
    color: Color,
    thickness: i32,
) {
    draw_goal_reacting(
        fb,
        camera,
        line_x,
        inward,
        color,
        thickness,
        NetReaction::REST,
    );
}

// ---------------------------------------------------------------------------
// Detalles de presentación: banderines, área técnica y árbitro
// ---------------------------------------------------------------------------

/// Altura del palo del banderín de córner (metros).
pub const CORNER_FLAG_HEIGHT: f32 = 1.5;

const CORNER_FLAG_POLE_COLOR: Color = Color::rgb(238, 238, 232);
const CORNER_FLAG_CLOTH_COLOR: Color = Color::rgb(236, 202, 48);

/// Geometría de un banderín de córner: palo y triángulo de tela.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CornerFlag {
    /// Base del palo sobre el césped.
    pub base: Vec3,
    /// Punta del palo.
    pub pole_top: Vec3,
    /// Vértices del triángulo de tela (el primero unido a la punta del palo).
    pub cloth: [Vec3; 3],
}

/// Geometría del banderín de una esquina; `inward` apunta al centro de la cancha.
pub fn corner_flag(corner: Vec2, inward: Vec2) -> CornerFlag {
    let inward = inward.normalized_or(Vec2::new(1.0, 1.0));
    let base = Vec3::new(corner.x, corner.y, 0.0);
    let pole_top = Vec3::new(corner.x, corner.y, CORNER_FLAG_HEIGHT);
    let cloth = [
        pole_top,
        Vec3::new(
            corner.x + inward.x * 0.62,
            corner.y + inward.y * 0.62,
            CORNER_FLAG_HEIGHT - 0.08,
        ),
        Vec3::new(
            corner.x + inward.x * 0.12,
            corner.y + inward.y * 0.12,
            CORNER_FLAG_HEIGHT - 0.45,
        ),
    ];
    CornerFlag {
        base,
        pole_top,
        cloth,
    }
}

/// Los cuatro banderines, uno por esquina de la cancha.
pub fn corner_flags() -> [CornerFlag; 4] {
    corner_flags_in(PitchGeometry::STANDARD)
}

/// Los cuatro banderines de las esquinas de la cancha `pitch`.
pub fn corner_flags_in(pitch: PitchGeometry) -> [CornerFlag; 4] {
    [
        corner_flag(Vec2::new(0.0, 0.0), Vec2::new(1.0, 1.0)),
        corner_flag(Vec2::new(pitch.length, 0.0), Vec2::new(-1.0, 1.0)),
        corner_flag(Vec2::new(0.0, pitch.width), Vec2::new(1.0, -1.0)),
        corner_flag(Vec2::new(pitch.length, pitch.width), Vec2::new(-1.0, -1.0)),
    ]
}

/// Dibuja los cuatro banderines de córner (palo y banderín).
pub fn draw_corner_flags(fb: &mut Framebuffer, camera: &Camera) {
    let thickness = ((fb.height() as i32) / 360).clamp(1, 2);
    for flag in corner_flags_in(camera.pitch) {
        draw_world_line3(
            fb,
            camera,
            flag.base,
            flag.pole_top,
            CORNER_FLAG_POLE_COLOR,
            thickness,
        );
        fill_world_polygon3(fb, camera, &flag.cloth, CORNER_FLAG_CLOTH_COLOR);
    }
}

/// Colores del área técnica.
const DUGOUT_ROOF: Color = Color::rgb(44, 48, 58);
const DUGOUT_FRAME: Color = Color::rgb(148, 156, 168);
const DUGOUT_BENCH: Color = Color::rgb(96, 76, 52);

/// Tonos de piel del plantel y del cuerpo técnico del banco.
const BENCH_SKINS: [Color; 5] = [
    Color::rgb(240, 202, 166),
    Color::rgb(214, 164, 124),
    Color::rgb(176, 124, 84),
    Color::rgb(128, 84, 56),
    Color::rgb(92, 60, 40),
];
/// Chalecos y camisetas de los suplentes.
const BENCH_SUB_KITS: [Color; 6] = [
    Color::rgb(232, 92, 64),
    Color::rgb(64, 118, 208),
    Color::rgb(236, 196, 64),
    Color::rgb(72, 168, 112),
    Color::rgb(222, 222, 228),
    Color::rgb(160, 84, 176),
];
/// Buzos y camperas del cuerpo técnico.
const BENCH_STAFF_KITS: [Color; 5] = [
    Color::rgb(34, 38, 48),
    Color::rgb(52, 56, 66),
    Color::rgb(24, 28, 36),
    Color::rgb(88, 44, 40),
    Color::rgb(40, 64, 88),
];
/// Color del pelo y de los botines de las figuras del banco.
const BENCH_HAIR: [Color; 4] = [
    Color::rgb(28, 22, 18),
    Color::rgb(56, 40, 28),
    Color::rgb(120, 92, 60),
    Color::rgb(16, 16, 18),
];

/// Si la caja 3D de una figura del banco taparía la cancha al dibujarse.
///
/// Se proyectan las esquinas de la caja y se compara su envolvente de pantalla
/// con la silueta del campo: si se cruzan, la figura se omite entera. Es más
/// conservador que revisar cada trazo, pero garantiza que ningún píxel del
/// banco caiga sobre el césped.
fn box_covers_pitch(
    camera: &Camera,
    vp: (u32, u32),
    pitch: Option<&[(f32, f32)]>,
    corners: &[Vec3],
) -> bool {
    let Some(pitch) = pitch else {
        return false;
    };
    let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
    let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
    for corner in corners {
        let Some(p) = camera.project_point(*corner, vp) else {
            continue;
        };
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    if min_x > max_x {
        return false;
    }
    let corners = [
        (min_x, min_y),
        (max_x, min_y),
        (max_x, max_y),
        (min_x, max_y),
    ];
    for i in 0..4 {
        if segment_overlaps_polygon(corners[i], corners[(i + 1) % 4], pitch) {
            return true;
        }
    }
    // La cancha entera puede quedar dentro de la caja de pantalla sin que
    // ningún borde se cruce: eso también tapa.
    pitch
        .iter()
        .any(|(x, y)| *x >= min_x && *x <= max_x && *y >= min_y && *y <= max_y)
}

/// Figura humanoide del banco: suplente sentado o integrante del cuerpo
/// técnico de pie.
///
/// `base` es el punto del piso bajo la figura y `height` su altura visible en
/// metros; la escala en píxeles sale de la proyección real de esa altura (como
/// la periferia del estadio), así el mismo código sirve para el banco de cerca
/// y para el que se ve desde la tribuna. La forma es la del resto del proyecto:
/// piernas, torso con camiseta, brazos, cabeza con tono de piel y pelo. `pose`
/// elige brazos y postura (determinista) y `time` anima el gesto.
#[allow(clippy::too_many_arguments)]
fn draw_bench_figure(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    base: Vec3,
    height: f32,
    seated: bool,
    shirt: Color,
    skin: Color,
    pose: u32,
    time: f32,
) {
    let Some(p) = camera.project_point(base, vp) else {
        return;
    };
    let Some(top) = camera.project_point(Vec3::new(base.x, base.y, base.z + height), vp) else {
        return;
    };
    if !p.x.is_finite() || !p.y.is_finite() || !top.y.is_finite() {
        return;
    }
    let cx = p.x.round() as i32;
    let foot_y = p.y.round() as i32;
    let head_top = top.y.round() as i32;
    let tall = foot_y - head_top;
    if tall < 5 || cx < -16 || cx > vp.0 as i32 + 16 || foot_y < 0 || head_top >= vp.1 as i32 {
        return;
    }
    let tall_f = tall as f32;
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    // Proporciones en píxeles: todas derivan de la altura proyectada.
    let head_r = ((tall_f * 0.095).round() as i32).clamp(1, 7);
    let head_cy = head_top + head_r;
    let shoulder_y = head_top + (tall_f * 0.24) as i32;
    let hip_y = if seated {
        foot_y - (tall_f * 0.36) as i32
    } else {
        head_top + (tall_f * 0.56) as i32
    };
    let shoulder = ((tall_f * 0.16).round() as i32).clamp(1, 7);
    let hip = ((tall_f * 0.12).round() as i32).clamp(1, 6);
    let limb = ((tall_f * 0.05).round() as i32).clamp(1, 3);
    let arm_len = (hip_y - shoulder_y).max(2);
    let hair = BENCH_HAIR[pose as usize % BENCH_HAIR.len()];
    let shorts = shirt.shade(0.45);
    let skin_dark = skin.shade(0.82);
    // Balanceo lento del que está sentado, gesticulación del que está de pie.
    let phase = time * 1.6 + pose as f32 * 1.3;
    let swing = (phase.sin() * 0.5 + 0.5).clamp(0.0, 1.0);

    // Brazo del fondo (primero, queda detrás del torso).
    let back_hand = match pose % 4 {
        0 => (cx - shoulder, hip_y + arm_len / 2),
        1 => (cx - shoulder / 2, shoulder_y + arm_len / 3),
        2 => (cx - shoulder, head_cy),
        _ => (
            cx - shoulder - 1,
            shoulder_y + (arm_len as f32 * (0.3 + 0.4 * swing)) as i32,
        ),
    };
    draw_bench_arm(fb, cx - shoulder, shoulder_y, back_hand, shirt.shade(0.78), skin_dark, limb);

    // Piernas: sentado, el muslo va al frente y la canilla baja al piso; de
    // pie, la pierna se abre en zancada corta.
    for side in [-1i32, 1] {
        let hip_x = cx + side * hip;
        let (knee, foot) = if seated {
            (
                (hip_x + side * 2, hip_y + (tall_f * 0.10) as i32),
                (hip_x + side * 3, foot_y),
            )
        } else {
            (
                (hip_x + side, hip_y + (foot_y - hip_y) / 2),
                (hip_x + side * 2, foot_y),
            )
        };
        // Muslo con el short.
        fb.draw_line_thick(hip_x, hip_y, knee.0, knee.1, limb, shorts);
        // Canilla: media o piel según el kit.
        fb.draw_line_thick(knee.0, knee.1, foot.0, foot.1, limb, skin_dark);
        fb.draw_line_thick(knee.0, knee.1, (knee.0 + foot.0) / 2, (knee.1 + foot.1) / 2, limb, shirt.shade(0.9));
        // Botín.
        fb.fill_circle(foot.0, foot.1, limb.max(1), Color::rgb(22, 22, 26));
    }

    // Torso: camiseta trapezoidal de hombros a cadera, con contorno oscuro.
    let torso = [
        (cx - shoulder, shoulder_y),
        (cx + shoulder, shoulder_y),
        (cx + hip, hip_y),
        (cx - hip, hip_y),
    ];
    fb.fill_polygon(&torso, shirt);
    for i in 0..torso.len() {
        let a = torso[i];
        let b = torso[(i + 1) % torso.len()];
        fb.draw_line(a.0, a.1, b.0, b.1, shirt.shade(0.55));
    }
    // Sombra lateral y cuello: el torso deja de ser una mancha plana.
    fb.fill_rect(cx + hip - 1, shoulder_y + 1, (shoulder - hip).max(1), (hip_y - shoulder_y).max(1), shirt.shade(0.72));
    fb.draw_line(cx, shoulder_y, cx, shoulder_y + 2, skin_dark);

    // Brazo del frente.
    let front_hand = match pose % 4 {
        0 => (cx + shoulder, hip_y + arm_len / 2),
        1 => (cx + shoulder / 2, shoulder_y + arm_len / 3),
        2 => (cx + shoulder, head_cy),
        _ => (
            cx + shoulder + 1,
            shoulder_y + (arm_len as f32 * (0.5 + 0.5 * swing)) as i32,
        ),
    };
    draw_bench_arm(fb, cx + shoulder, shoulder_y, front_hand, shirt, skin, limb);

    // Cabeza: pelo, cara y rasgos mínimos.
    fb.fill_circle(cx, head_cy - head_r / 2, head_r, hair);
    fb.fill_circle(cx, head_cy, head_r, skin);
    if head_r >= 3 {
        fb.fill_circle(cx, head_cy - head_r + (head_r / 2).max(1), head_r - head_r / 3, hair);
        fb.put_pixel(cx - head_r / 2, head_cy, skin_dark);
        fb.put_pixel(cx + head_r / 2, head_cy, skin_dark);
    }
    if head_r >= 2 {
        fb.draw_circle(cx, head_cy, head_r, skin_dark);
    }
}

/// Brazo de una figura del banco: manga del kit, antebrazo de piel y mano.
fn draw_bench_arm(
    fb: &mut Framebuffer,
    sx: i32,
    sy: i32,
    hand: (i32, i32),
    sleeve: Color,
    skin: Color,
    limb: i32,
) {
    let elbow = (sx + (hand.0 - sx) / 2, sy + (hand.1 - sy) / 2);
    fb.draw_line_thick(sx, sy, elbow.0, elbow.1, limb, sleeve);
    fb.draw_line_thick(elbow.0, elbow.1, hand.0, hand.1, limb, skin);
    fb.fill_circle(hand.0, hand.1, limb.max(1), skin.shade(1.05));
}

/// Gente del banco: suplentes sentados en la grada y cuerpo técnico de pie
/// delante de ellos.
///
/// Todo sale de hashes estables y del tiempo: misma entrada, mismo cuadro. Las
/// poses se reparten para que no sea una fila de clones, y los colores de piel
/// y de kit varían por asiento. Cada figura se omite si su caja taparía la
/// cancha (ver [`box_covers_pitch`]).
#[allow(clippy::too_many_arguments)]
fn draw_dugout_people(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    pitch: Option<&[(f32, f32)]>,
    x0: f32,
    x1: f32,
    bench_y: f32,
    time: f32,
) {
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    // Semilla propia de cada refugio: los dos bancos no son un calco.
    let seed = (x0 * 13.0) as u32;
    let width = x1 - x0;
    let figure = |fb: &mut Framebuffer, base: Vec3, height: f32, seated: bool, index: u32, staff: bool| {
        let corners = [
            Vec3::new(base.x - 0.45, base.y - 0.45, 0.0),
            Vec3::new(base.x + 0.45, base.y - 0.45, 0.0),
            Vec3::new(base.x + 0.45, base.y + 0.45, 0.0),
            Vec3::new(base.x - 0.45, base.y + 0.45, 0.0),
            Vec3::new(base.x - 0.45, base.y - 0.45, height),
            Vec3::new(base.x + 0.45, base.y - 0.45, height),
            Vec3::new(base.x + 0.45, base.y + 0.45, height),
            Vec3::new(base.x - 0.45, base.y + 0.45, height),
        ];
        if box_covers_pitch(camera, vp, pitch, &corners) {
            return;
        }
        let pose = (periphery_hash(seed ^ index, if seated { 11 } else { 17 }) * 4.0) as u32 % 4;
        let skin = BENCH_SKINS
            [((periphery_hash(seed ^ index, if seated { 21 } else { 27 }) * BENCH_SKINS.len() as f32)
                as usize)
                % BENCH_SKINS.len()];
        let shirt = if staff {
            BENCH_STAFF_KITS[((periphery_hash(seed ^ index, 31) * BENCH_STAFF_KITS.len() as f32)
                as usize)
                % BENCH_STAFF_KITS.len()]
        } else {
            BENCH_SUB_KITS[((periphery_hash(seed ^ index, 41) * BENCH_SUB_KITS.len() as f32)
                as usize)
                % BENCH_SUB_KITS.len()]
        };
        draw_bench_figure(
            fb,
            camera,
            vp,
            base,
            height,
            seated,
            shirt,
            skin,
            pose,
            time + index as f32 * 0.63,
        );
    };

    // Suplentes sentados: ocupan el banco de punta a punta, con los pies
    // apoyados delante de la grada.
    let seated_count = 8u32;
    for index in 0..seated_count {
        let t = (index as f32 + 0.5) / seated_count as f32;
        let x = x0 + 0.7 + (width - 1.4) * t;
        let base = Vec3::new(x, bench_y + 0.15, 0.0);
        figure(fb, base, 1.30, true, index, false);
    }
    // Cuerpo técnico de pie, delante del banco: el entrenador principal al
    // medio y dos ayudantes a los costados.
    let staff_count = 3u32;
    for index in 0..staff_count {
        let t = (index as f32 + 0.5) / staff_count as f32;
        let x = x0 + 1.6 + (width - 3.2) * t;
        let base = Vec3::new(x, bench_y + 1.05, 0.0);
        figure(fb, base, 1.84, false, 16 + index, true);
    }
}

/// Un refugio del banco: techo sobre postes y banco con cuerpo técnico.
///
/// `y_front` es el borde más cercano a la cancha y `y_back` el más lejano
/// (detrás de la línea de banda).
///
/// Cada pieza se descarta si su silueta se cruza con la de la cancha: el banco
/// está entre la cámara de banda y el campo, así que con cámaras bajas o muy
/// cercanas taparía media pantalla. Cuando queda detrás de la jugada se dibuja
/// completo y el estadio conserva su aspecto.
// Firma de dibujo con geometría explícita; se mantiene tal cual para no tocar
// a sus llamadores dentro del mismo pipeline de la cancha.
#[allow(clippy::too_many_arguments)]
fn draw_dugout(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    pitch: Option<&[(f32, f32)]>,
    x0: f32,
    x1: f32,
    y_front: f32,
    y_back: f32,
    time: f32,
) {
    const ROOF_Z: f32 = 2.4;
    const BENCH_Z: f32 = 0.45;

    // Polígono del banco: se descarta si taparía la cancha.
    let fill = |fb: &mut Framebuffer, points: &[Vec3], color: Color| {
        if let Some(pitch) = pitch {
            if polygon_covers_pitch(camera, vp, pitch, points) {
                return;
            }
        }
        fill_world_polygon3(fb, camera, points, color);
    };
    // Línea del banco (postes, cuerpo técnico): mismo criterio.
    let line = |fb: &mut Framebuffer, a: Vec3, b: Vec3, color: Color, thickness: i32| {
        if let Some(pitch) = pitch {
            if segment_covers_pitch(camera, vp, pitch, a, b) {
                return;
            }
        }
        draw_world_line3(fb, camera, a, b, color, thickness);
    };
    // Pared del fondo del refugio: da un interior cerrado detrás del banco.
    fill(
        fb,
        &[
            Vec3::new(x0, y_back, 0.0),
            Vec3::new(x1, y_back, 0.0),
            Vec3::new(x1, y_back, ROOF_Z),
            Vec3::new(x0, y_back, ROOF_Z),
        ],
        Color::rgb(18, 20, 26),
    );

    // Banco con respaldo.
    let bench_y0 = y_back + (y_front - y_back) * 0.28;
    let bench_y1 = y_back + (y_front - y_back) * 0.72;
    fill(
        fb,
        &[
            Vec3::new(x0 + 0.4, bench_y0, BENCH_Z),
            Vec3::new(x1 - 0.4, bench_y0, BENCH_Z),
            Vec3::new(x1 - 0.4, bench_y1, BENCH_Z),
            Vec3::new(x0 + 0.4, bench_y1, BENCH_Z),
        ],
        DUGOUT_BENCH,
    );
    fill(
        fb,
        &[
            Vec3::new(x0 + 0.4, y_back + 0.2, BENCH_Z),
            Vec3::new(x1 - 0.4, y_back + 0.2, BENCH_Z),
            Vec3::new(x1 - 0.4, y_back + 0.2, BENCH_Z + 0.5),
            Vec3::new(x0 + 0.4, y_back + 0.2, BENCH_Z + 0.5),
        ],
        DUGOUT_BENCH.shade(0.7),
    );
    // Divisiones de butaca: el banco se lee como asientos separados.
    let seats = 8;
    for seat in 1..seats {
        let x = x0 + (x1 - x0) * seat as f32 / seats as f32;
        line(
            fb,
            Vec3::new(x, bench_y0 + 0.08, BENCH_Z),
            Vec3::new(x, bench_y1 - 0.08, BENCH_Z + 0.34),
            DUGOUT_BENCH.shade(0.5),
            1,
        );
    }
    // Hielera y botellas junto al banco.
    fill(
        fb,
        &[
            Vec3::new(x1 - 2.2, bench_y0, 0.0),
            Vec3::new(x1 - 1.2, bench_y0, 0.0),
            Vec3::new(x1 - 1.2, bench_y0, 0.55),
            Vec3::new(x1 - 2.2, bench_y0, 0.55),
        ],
        Color::rgb(190, 196, 204),
    );
    for bottle in 0..3 {
        line(
            fb,
            Vec3::new(x1 - 2.0 + bottle as f32 * 0.28, bench_y0 + 0.1, 0.55),
            Vec3::new(x1 - 2.0 + bottle as f32 * 0.28, bench_y0 + 0.1, 0.82),
            Color::rgb(80, 170, 210),
            1,
        );
    }

    // Gente del banco: suplentes sentados y cuerpo técnico de pie, dibujados
    // como figuras humanoides legibles (no puntos de color).
    draw_dugout_people(fb, camera, vp, pitch, x0, x1, bench_y1, time);

    // Postes en las esquinas del techo.
    for x in [x0, x1] {
        for y in [y_front, y_back] {
            line(
                fb,
                Vec3::new(x, y, 0.0),
                Vec3::new(x, y, ROOF_Z),
                DUGOUT_FRAME,
                1,
            );
        }
    }

    // Techo: cara superior oscura (se ve desde arriba por la altura de la
    // cámara) con el filo delantero iluminado.
    let roof = [
        Vec3::new(x0, y_front, ROOF_Z),
        Vec3::new(x1, y_front, ROOF_Z),
        Vec3::new(x1, y_back, ROOF_Z),
        Vec3::new(x0, y_back, ROOF_Z),
    ];
    fill(fb, &roof, DUGOUT_ROOF);
    line(fb, roof[0], roof[1], DUGOUT_FRAME.shade(1.1), 2);
    line(fb, roof[1], roof[2], DUGOUT_ROOF.shade(1.4), 1);
    line(fb, roof[2], roof[3], DUGOUT_ROOF.shade(0.8), 1);
    line(fb, roof[3], roof[0], DUGOUT_ROOF.shade(1.2), 1);
    // Cartel de patrocinador en el frente del techo.
    fill(
        fb,
        &[
            Vec3::new(x0 + 1.0, y_front, ROOF_Z + 0.02),
            Vec3::new(x1 - 1.0, y_front, ROOF_Z + 0.02),
            Vec3::new(x1 - 1.0, y_front, ROOF_Z + 0.34),
            Vec3::new(x0 + 1.0, y_front, ROOF_Z + 0.34),
        ],
        Color::rgb(28, 120, 84),
    );
    // Celosía bajo el techo: diagonales entre el borde delantero y el fondo.
    let trusses = 6;
    for truss in 0..=trusses {
        let x = x0 + (x1 - x0) * truss as f32 / trusses as f32;
        line(
            fb,
            Vec3::new(x, y_front, ROOF_Z),
            Vec3::new(x + 1.5, y_back, ROOF_Z - 0.25),
            DUGOUT_ROOF.shade(0.7),
            1,
        );
        if truss < trusses {
            let next = x0 + (x1 - x0) * (truss + 1) as f32 / trusses as f32;
            line(
                fb,
                Vec3::new(x, y_front, ROOF_Z - 0.1),
                Vec3::new(next, y_back, ROOF_Z - 0.1),
                DUGOUT_ROOF.shade(0.85),
                1,
            );
        }
    }
}

/// Área técnica: dos refugios detrás de la línea de banda cercana.
pub fn draw_technical_area(fb: &mut Framebuffer, camera: &Camera) {
    draw_technical_area_at(fb, camera, 0.0);
}

/// Área técnica animada: igual que [`draw_technical_area`] con un tiempo para
/// el movimiento del cuerpo técnico en el banco.
pub fn draw_technical_area_at(fb: &mut Framebuffer, camera: &Camera, time: f32) {
    let vp = viewport(fb);
    // Silueta de la cancha: nada del banco puede dibujarse encima.
    let pitch = pitch_screen_polygon(camera, vp);
    let geometry = camera.pitch;
    let y_front = -2.6 * geometry.scale();
    let y_back = -5.4 * geometry.scale();
    // Los bancos ocupan el tercio central de la banda, uno por lado del medio.
    draw_dugout(
        fb,
        camera,
        vp,
        pitch.as_deref(),
        geometry.length / 3.0,
        geometry.length * 0.42,
        y_front,
        y_back,
        time,
    );
    draw_dugout(
        fb,
        camera,
        vp,
        pitch.as_deref(),
        geometry.length * 0.58,
        geometry.length * 0.67,
        y_front,
        y_back,
        time,
    );
}

/// Camiseta clásica del árbitro 2D: amarillo intenso, bien visible sobre el
/// césped y distinto de cualquier kit de equipo habitual.
///
/// Es sólo el color de presentación (menús y previas sin partido): cuando hay
/// motor, el color sale de [`RefereeLook::shirt`], que la app llena con el que
/// el motor resolvió contra los cuatro kits en cancha.
pub const REFEREE_CLASSIC_SHIRT: Color = Color::rgb(242, 210, 52);

/// Aspecto del árbitro 2D que se dibuja sobre la cancha: dónde está, hacia
/// dónde mira y de qué color es su camiseta.
///
/// La camiseta es la misma que viste la malla 3D del árbitro: el motor del
/// partido elige el quinto color más separado (ΔE00) de los cuatro kits en
/// cancha y la app lo pasa a ambas figuras. Sin partido queda la clásica.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RefereeLook {
    /// Posición en la cancha (metros).
    pub position: Vec2,
    /// Dirección hacia la que mira.
    pub facing: Vec2,
    /// Color de la camiseta.
    pub shirt: Color,
}

impl RefereeLook {
    /// Árbitro de presentación: en su posición fija frente a la cancha,
    /// mirando al campo y con la camiseta clásica.
    pub fn presentation() -> Self {
        Self::presentation_in(PitchGeometry::STANDARD)
    }

    /// Igual que [`RefereeLook::presentation`] frente a la cancha `pitch`.
    pub fn presentation_in(pitch: PitchGeometry) -> Self {
        Self {
            position: Vec2::new(pitch.length * 0.5 - 5.0, pitch.width * 0.5 + 6.0),
            facing: Vec2::new(1.0, 0.0),
            shirt: REFEREE_CLASSIC_SHIRT,
        }
    }

    /// Árbitro en una posición y orientación dadas, con la camiseta indicada.
    pub fn new(position: Vec2, facing: Vec2, shirt: Color) -> Self {
        Self {
            position,
            facing,
            shirt,
        }
    }
}

/// Dibuja al árbitro como una persona más de la cancha: misma figura humanoide
/// que los jugadores, con camiseta contrastante, short y medias negros y sin
/// dorsal. Se ubica en su posición real y mira hacia la jugada, con la camiseta
/// clásica de presentación.
pub fn draw_referee(fb: &mut Framebuffer, camera: &Camera, position: Vec2, facing: Vec2) {
    draw_referee_look(
        fb,
        camera,
        RefereeLook::new(position, facing, REFEREE_CLASSIC_SHIRT),
    );
}

/// Igual que [`draw_referee`] pero con la camiseta y la orientación que decida
/// el llamador: es la vía para que el árbitro 2D vista el color del motor.
pub fn draw_referee_look(fb: &mut Framebuffer, camera: &Camera, look: RefereeLook) {
    let vp = viewport(fb);
    let Some(p) = camera.project(look.position, vp) else {
        return;
    };
    if !p.x.is_finite() || !p.y.is_finite() {
        return;
    }
    let cx = p.x.round() as i32;
    let cy = p.y.round() as i32;
    let radius = sprite::sprite_radius(p.scale, 0.72, 3.0, 96.0);
    let referee = PlayerSprite::new(look.position, 0, look.shirt)
        .with_facing(look.facing.normalized_or(Vec2::new(0.0, 1.0)))
        .with_skin(DEFAULT_SKIN_TONE);
    sprite::draw_referee(fb, cx, cy, radius, &referee);
    // Brazalete del color de la camiseta en el brazo: refuerza la lectura de
    // árbitro a lo lejos, cuando la figura mide pocos píxeles.
    fb.fill_circle(
        cx + radius / 2,
        cy - radius / 2,
        (radius / 4).max(1),
        look.shirt,
    );
}

/// Detalles de presentación que se dibujan sobre la cancha: área técnica,
/// banderines de córner y árbitro.
pub fn draw_pitch_details(fb: &mut Framebuffer, camera: &Camera) {
    draw_pitch_details_with(fb, camera, None);
}

/// Detalles de presentación sin árbitro: el llamador lo dibuja por su cuenta
/// (por ejemplo el partido, que lo pone en 3D con la malla del jugador).
pub fn draw_pitch_details_without_referee(fb: &mut Framebuffer, camera: &Camera) {
    draw_pitch_details_at(fb, camera, None, 0.0);
}

/// Igual que [`draw_pitch_details`], pero permite ubicar al árbitro según el
/// partido (`Some(look)`). Con `None` queda en su posición fija de presentación
/// con la camiseta clásica.
pub fn draw_pitch_details_with(
    fb: &mut Framebuffer,
    camera: &Camera,
    referee: Option<RefereeLook>,
) {
    draw_pitch_details_at(
        fb,
        camera,
        Some(referee.unwrap_or_else(|| RefereeLook::presentation_in(camera.pitch))),
        0.0,
    );
}

/// Detalles de presentación sin árbitro, con el tiempo para animar el banco y
/// la periferia (cuarto árbitro, fotógrafos, recogepelotas).
pub fn draw_pitch_details_without_referee_at(
    fb: &mut Framebuffer,
    camera: &Camera,
    time: f32,
) {
    draw_pitch_details_at(fb, camera, None, time);
}

/// Capas comunes de los detalles de presentación. `referee` en `None` deja al
/// árbitro afuera para que lo dibuje el llamador.
fn draw_pitch_details_at(
    fb: &mut Framebuffer,
    camera: &Camera,
    referee: Option<RefereeLook>,
    time: f32,
) {
    draw_pitch_details_scene_at(fb, camera, referee, time, true);
}

/// Detalles de presentación sin árbitro ni banderines 2D: el llamador dibuja
/// ambos en 3D (partido y repetición ponen la malla del jugador y la del
/// banderín de córner, así no se duplican).
pub fn draw_pitch_details_without_referee_or_flags_at(
    fb: &mut Framebuffer,
    camera: &Camera,
    time: f32,
) {
    draw_pitch_details_scene_at(fb, camera, None, time, false);
}

/// Capas de presentación; `corner_flags` decide si se dibujan los banderines 2D.
fn draw_pitch_details_scene_at(
    fb: &mut Framebuffer,
    camera: &Camera,
    referee: Option<RefereeLook>,
    time: f32,
    corner_flags: bool,
) {
    draw_technical_area_at(fb, camera, time);
    if corner_flags {
        draw_corner_flags(fb, camera);
    }
    draw_stadium_periphery(fb, camera, time);
    if let Some(look) = referee {
        draw_referee_look(fb, camera, look);
    }
}

/// Hash estable 0..1 para la periferia (mismo criterio que el público).
fn periphery_hash(a: u32, b: u32) -> f32 {
    (mix32(a.wrapping_mul(0x9E37_79B9) ^ mix32(b)) >> 8) as f32 / 16_777_216.0
}

/// Figura humana mínima en el mundo: piernas, torso y cabeza proyectados.
///
/// Se dimensiona con la proyección real de la altura (no con un radio fijo),
/// así el mismo código sirve para un fotógrafo agachado junto al arco y para
/// el cuarto árbitro de la banda.
#[allow(clippy::too_many_arguments)]
fn draw_peripheral_figure(
    fb: &mut Framebuffer,
    camera: &Camera,
    vp: (u32, u32),
    base: Vec3,
    height: f32,
    shirt: Color,
    skin: Color,
    stride: f32,
) {
    let Some(p) = camera.project_point(base, vp) else {
        return;
    };
    let Some(top) = camera.project_point(Vec3::new(base.x, base.y, base.z + height), vp) else {
        return;
    };
    if !p.x.is_finite() || !p.y.is_finite() || !top.y.is_finite() {
        return;
    }
    let px = p.x.round() as i32;
    let py = p.y.round() as i32;
    let ty = top.y.round() as i32;
    let tall = (py - ty).max(1);
    if px < -4 || px > vp.0 as i32 + 4 || py < 0 || py >= vp.1 as i32 {
        return;
    }
    let hip = py - (tall as f32 * 0.45).round() as i32;
    let shoulder = ty + (tall as f32 * 0.16).round() as i32;
    let leg = (tall as f32 * 0.18).round() as i32;
    let step = (stride * leg as f32) as i32;
    // Piernas en zancada (o quietas).
    fb.draw_line(px - 1, hip, px - 1 - step, py, shirt.shade(0.45));
    fb.draw_line(px + 1, hip, px + 1 + step, py, shirt.shade(0.45));
    // Torso.
    fb.draw_line_thick(px, hip, px, shoulder, (tall / 6).clamp(1, 3), shirt);
    // Cabeza.
    let radius = (tall / 7).clamp(1, 3);
    fb.fill_circle(px, ty + radius, radius, skin);
}

/// Periferia del estadio: cuarto árbitro con tablero, fotógrafos detrás de los
/// arcos y recogepelotas junto a las esquinas y las bandas.
///
/// Todo es determinista a partir del tiempo: no hay RNG con estado y el costo
/// es de unas decenas de líneas por cuadro.
pub fn draw_stadium_periphery(fb: &mut Framebuffer, camera: &Camera, time: f32) {
    let vp = viewport(fb);
    let pitch = camera.pitch;
    let s = pitch.scale();
    let time = if time.is_finite() { time.max(0.0) } else { 0.0 };
    let tick = (time * 5.0) as u32;
    let referee_shirt = Color::rgb(30, 34, 40);
    let skin = DEFAULT_SKIN_TONE;

    // Cuarto árbitro en la banda lejana, cerca del medio campo: levanta el
    // tablero cada tanto y lo baja enseguida.
    let fourth = Vec3::new(
        pitch.length * 0.5 - 4.0 * s,
        pitch.width + 2.4 * s,
        0.0,
    );
    draw_peripheral_figure(fb, camera, vp, fourth, 1.85, referee_shirt, skin, 0.0);
    let raise = ((time * 0.22).rem_euclid(1.0) - 0.55).max(0.0) * 4.0;
    if raise > 0.08 {
        let z0 = 1.15;
        let corners = [
            Vec3::new(fourth.x + 0.35, fourth.y, z0),
            Vec3::new(fourth.x + 0.97, fourth.y, z0),
            Vec3::new(fourth.x + 0.97, fourth.y, z0 + 0.72),
            Vec3::new(fourth.x + 0.35, fourth.y, z0 + 0.72),
        ];
        let mut screen = [(0i32, 0i32); 4];
        let mut visible = true;
        for (slot, corner) in corners.iter().enumerate() {
            match camera.project_point(*corner, vp) {
                Some(p) if p.x.is_finite() && p.y.is_finite() => {
                    screen[slot] = (p.x.round() as i32, p.y.round() as i32);
                }
                _ => visible = false,
            }
        }
        if visible {
            fb.fill_polygon(&screen, Color::rgb(8, 18, 12));
            // Dígitos LED simplificados: dos bloques de siete segmentos.
            let out = (tick / 3) % 90 + 1;
            for (slot, digit) in [out / 10 % 10, out % 10].into_iter().enumerate() {
                let x = screen[0].0 + 6 + slot as i32 * 12;
                let y = screen[0].1 - 10;
                fb.fill_rect(x, y, 6, 2, Color::rgb(240, 190, 40));
                fb.fill_rect(x, y + 5, 6, 2, Color::rgb(240, 190, 40));
                if digit & 1 != 0 {
                    fb.fill_rect(x, y, 2, 7, Color::rgb(240, 190, 40));
                }
                if digit & 2 != 0 {
                    fb.fill_rect(x + 4, y, 2, 7, Color::rgb(240, 190, 40));
                }
            }
        }
    }

    // Fotógrafos detrás de cada arco: agachados, con el flash disparando por
    // hash del índice y del tick (ráfagas cortas, no un parpadeo uniforme).
    for side in 0..2u32 {
        let x = if side == 0 {
            -2.2 * s
        } else {
            pitch.length + 2.2 * s
        };
        for i in 0..7u32 {
            let y = (18.0 + i as f32 * 5.2 + periphery_hash(i, side) * 2.4) * s
                + pitch.width * 0.5 * (1.0 - s);
            let base = Vec3::new(x, y, 0.0);
            draw_peripheral_figure(
                fb,
                camera,
                vp,
                base,
                1.05,
                Color::rgb(56, 58, 66),
                skin,
                0.0,
            );
            // Cámara con lente y flash ocasional a la altura de la cabeza.
            if let Some(head) = camera.project_point(Vec3::new(x, y, 1.0), vp) {
                let hx = head.x.round() as i32;
                let hy = head.y.round() as i32;
                let size = ((head.scale * 0.02) as i32).clamp(1, 3);
                fb.fill_rect(hx, hy, size * 2, size, Color::rgb(20, 22, 26));
                let flash = mix32(i ^ side.wrapping_mul(13) ^ tick.wrapping_mul(0x9E37_79B9));
                if flash & 0x1F == 0 {
                    fb.fill_rect(hx - 2, hy - 2, 5, 2, Color::rgb(255, 252, 232));
                    fb.fill_rect(hx - 1, hy, 3, 1, Color::rgb(220, 228, 240));
                }
            }
        }
    }

    // Recogepelotas: chicos sentados sobre el balón junto a las esquinas y las
    // bandas.
    let spots = [
        Vec3::new(2.0 * s, -2.0 * s, 0.0),
        Vec3::new(pitch.length - 2.0 * s, -2.0 * s, 0.0),
        Vec3::new(2.0 * s, pitch.width + 2.0 * s, 0.0),
        Vec3::new(pitch.length - 2.0 * s, pitch.width + 2.0 * s, 0.0),
        Vec3::new(pitch.length * 0.5, pitch.width + 2.6 * s, 0.0),
        Vec3::new(pitch.length * 0.5, -2.6 * s, 0.0),
    ];
    for (index, spot) in spots.iter().enumerate() {
        let Some(p) = camera.project_point(*spot, vp) else {
            continue;
        };
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        let px = p.x.round() as i32;
        let py = p.y.round() as i32;
        let radius = ((p.scale * 0.012) as i32).clamp(1, 3);
        // Balón y chico sentado encima, con el torso derecho.
        fb.fill_circle(px, py, radius, Color::rgb(228, 228, 220));
        let shirt = if index % 2 == 0 {
            Color::rgb(240, 196, 52)
        } else {
            Color::rgb(220, 90, 64)
        };
        fb.fill_rect(px - radius, py - radius * 4, radius * 2 + 1, radius * 3, shirt);
        fb.fill_circle(px, py - radius * 4, radius.max(1), skin);
    }
}

/// Tono de piel por defecto de los jugadores.
pub const DEFAULT_SKIN_TONE: Color = Color::rgb(214, 164, 124);

/// Jugador a dibujar: figura orientada con sombra, piernas animadas, brazos,
/// cabeza y dorsal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlayerSprite {
    /// Posición en la cancha (metros).
    pub position: Vec2,
    /// Dorsal (1..=99).
    pub number: u8,
    /// Color de la camiseta.
    pub kit: Color,
    /// Dirección hacia la que mira.
    pub facing: Vec2,
    /// Intensidad de zancada 0..1 (0 = quieto).
    pub stride: f32,
    /// Tono de piel de cabeza, brazos y piernas.
    pub skin: Color,
    /// Intensidad de la patada 0..1 (0 = sin remate).
    pub kick: f32,
    /// Altura del salto 0..1 (0 = en el suelo).
    pub lift: f32,
    /// Estirada del arquero 0..1 (0 = parado), con signo lateral (-1..1).
    pub dive: f32,
    /// Brazos levantados 0..1 (0 = brazos abajo, 1 = manos sobre la cabeza).
    /// Lo usan las animaciones de festejo.
    pub arm_raise: f32,
    /// Inclinación lateral del tren superior -1..1 (0 = erguido). Se usa al
    /// girar o frenar de golpe; las piernas quedan plantadas.
    pub lean: f32,
}

impl PlayerSprite {
    pub fn new(position: Vec2, number: u8, kit: Color) -> Self {
        Self {
            position,
            number,
            kit,
            facing: Vec2::new(0.0, 1.0),
            stride: 0.0,
            skin: DEFAULT_SKIN_TONE,
            kick: 0.0,
            lift: 0.0,
            dive: 0.0,
            arm_raise: 0.0,
            lean: 0.0,
        }
    }

    pub fn with_facing(mut self, facing: Vec2) -> Self {
        self.facing = facing.normalized_or(Vec2::new(0.0, 1.0));
        self
    }

    pub fn with_stride(mut self, stride: f32) -> Self {
        self.stride = stride.clamp(0.0, 1.0);
        self
    }

    /// Cambia el tono de piel (cabeza, brazos y piernas).
    pub fn with_skin(mut self, skin: Color) -> Self {
        self.skin = skin;
        self
    }

    /// Intensidad de la patada (0..1) para la animación del remate.
    pub fn with_kick(mut self, kick: f32) -> Self {
        self.kick = kick.clamp(0.0, 1.0);
        self
    }

    /// Altura del salto (0..1) para la animación de cabezazo.
    pub fn with_lift(mut self, lift: f32) -> Self {
        self.lift = lift.clamp(0.0, 1.0);
        self
    }

    /// Estirada del arquero: -1 izquierda, 0 centro, 1 derecha.
    pub fn with_dive(mut self, dive: f32) -> Self {
        self.dive = dive.clamp(-1.0, 1.0);
        self
    }

    /// Brazos levantados (0..1) para el festejo. Un valor no finito cae a 0.
    pub fn with_arm_raise(mut self, arm_raise: f32) -> Self {
        self.arm_raise = if arm_raise.is_finite() {
            arm_raise.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self
    }

    /// Inclinación del torso al cambiar de dirección (-1 izquierda, 1 derecha).
    /// Un valor no finito cae a 0.
    pub fn with_lean(mut self, lean: f32) -> Self {
        self.lean = if lean.is_finite() {
            lean.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        self
    }
}

/// Balón a dibujar; `height` es la altura sobre el césped en metros.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BallSprite {
    pub position: Vec2,
    pub height: f32,
    /// Rotación del patrón de parches en radianes (0..TAU).
    pub rotation: f32,
}

impl BallSprite {
    pub fn new(position: Vec2, height: f32) -> Self {
        Self {
            position,
            height: height.max(0.0),
            rotation: 0.0,
        }
    }

    pub fn ground(position: Vec2) -> Self {
        Self::new(position, 0.0)
    }

    /// Gira el patrón de parches del balón; se normaliza a `0..TAU`.
    pub fn with_rotation(mut self, radians: f32) -> Self {
        self.rotation = if radians.is_finite() {
            radians.rem_euclid(TAU)
        } else {
            0.0
        };
        self
    }
}

/// Color de texto legible sobre `background` (negro o blanco).
pub fn contrast_color(background: Color) -> Color {
    let lum = 0.299 * background.r() as f32
        + 0.587 * background.g() as f32
        + 0.114 * background.b() as f32;
    if lum > 140.0 {
        Color::BLACK
    } else {
        Color::WHITE
    }
}

/// Sombra proyectada de las figuras sobre el césped.
pub(crate) const SHADOW: Color = Color(0x0018_5028);

/// Dibuja jugadores ordenados de atrás hacia adelante (pintor).
pub fn draw_players(fb: &mut Framebuffer, camera: &Camera, players: &[PlayerSprite]) {
    let vp = viewport(fb);
    let mut visible: Vec<(f32, Projected, &PlayerSprite)> = players
        .iter()
        .filter_map(|player| {
            camera
                .project(player.position, vp)
                .map(|p| (p.depth, p, player))
        })
        .collect();
    visible.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    for (_, p, player) in visible {
        let cx = p.x.round() as i32;
        let cy = p.y.round() as i32;
        // Escala fina por profundidad: satura suave en vez de recortar en seco.
        // El tope alto deja crecer a los jugadores en primeros planos (set
        // pieces) sin que un caso extremo genere un sprite gigante.
        let radius = sprite::sprite_radius(p.scale, 0.72, 3.0, 96.0);
        sprite::draw_player(fb, cx, cy, radius, player);
    }
}

/// Dibuja el balón con su sombra en el césped y sus parches en rotación.
pub fn draw_ball(fb: &mut Framebuffer, camera: &Camera, ball: &BallSprite) {
    let vp = viewport(fb);
    let Some(p) = camera.project(ball.position, vp) else {
        return;
    };
    let cx = p.x.round() as i32;
    let cy = p.y.round() as i32;
    let radius = (0.3 * p.scale).clamp(2.0, 10.0) as i32;
    let lift = (ball.height * p.scale).clamp(0.0, 120.0) as i32;
    sprite::draw_ball(fb, cx, cy - lift, cy, radius, ball.rotation, ball.height);
}

/// Estado del marcador que consume el HUD.
#[derive(Debug, Clone, PartialEq)]
pub struct HudState {
    pub home_name: String,
    pub away_name: String,
    pub home_color: Color,
    pub away_color: Color,
    pub home_score: u8,
    pub away_score: u8,
    /// Segundos jugados de la mitad en curso (sin contar las anteriores).
    ///
    /// El reloj del partido acumula todo el encuentro, con el descuento de cada
    /// mitad: el HUD recibe sólo lo jugado de la mitad actual para que la
    /// etiqueta (`45+`, `90+`, `105+`, `120+`) sea coherente.
    pub clock_seconds: u32,
    /// 1 = primer tiempo, 2 = segundo tiempo, 3 y 4 = partes del alargue.
    pub half: u8,
    /// Duraciones efectivas de las mitades del partido que se está mostrando.
    ///
    /// Lo calcula el motor con las reglas del partido; el HUD lo usa para el
    /// minuto, el descuento y la barra de progreso en vez de suponer 45'.
    pub half_clock: rb_core::time::HalfClock,
    /// Descuento anunciado por el árbitro, en segundos (0 = sin descuento).
    pub stoppage_seconds: u32,
    /// Sentido de ataque del local en el radar: 1 = derecha, -1 = izquierda.
    pub attack_direction: i8,
    /// Cancha efectiva del partido: el radar y sus marcas se dibujan a esta
    /// escala, la misma que simula el motor.
    pub pitch: PitchGeometry,
    /// Jugador controlado: placa de nombre y barra de stamina.
    pub controlled: Option<ControlledPlayer>,
    /// Tarjetas acumuladas de cada equipo (0 = local, 1 = visitante).
    pub cards: [CardTally; 2],
    /// Último evento del partido, con su vida restante.
    pub event: Option<HudEvent>,
    /// Momentum de cada equipo en -1..=1 (0 = 0, 1 = local a tope).
    pub momentum: [f32; 2],
}

impl HudState {
    pub fn new(home: impl Into<String>, away: impl Into<String>) -> Self {
        Self {
            home_name: home.into(),
            away_name: away.into(),
            home_color: Color::rgb(200, 48, 48),
            away_color: Color::rgb(48, 96, 200),
            home_score: 0,
            away_score: 0,
            clock_seconds: 0,
            half: 1,
            half_clock: rb_core::time::HalfClock::STANDARD,
            stoppage_seconds: 0,
            attack_direction: 1,
            pitch: PitchGeometry::STANDARD,
            controlled: None,
            cards: [CardTally::default(); 2],
            event: None,
            momentum: [0.0; 2],
        }
    }
}

impl Default for HudState {
    fn default() -> Self {
        Self::new("LOCAL", "VISITANTE")
    }
}

/// Formatea segundos como `MM:SS` (los minutos no se recortan a 99).
pub fn format_clock(seconds: u32) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// Etiqueta corta de la mitad para el HUD.
///
/// Tiempo reglamentario: `1T` / `2T`. Alargue: `ET1` / `ET2` (extra time), para
/// no confundir la 3.ª y 4.ª mitad con un tercer y cuarto tiempo inexistentes.
pub fn half_label(half: u8) -> &'static str {
    match half.clamp(1, 4) {
        1 => "1T",
        2 => "2T",
        3 => "ET1",
        _ => "ET2",
    }
}

/// Minuto de juego con descuento, estilo transmisión: `67'` o `45+2'`.
///
/// `seconds` son los segundos jugados **de la mitad actual**
/// ([`HudState::clock_seconds`]) y `clock` las duraciones efectivas del
/// partido ([`HudState::half_clock`]): con mitades de 5 minutos el segundo
/// tiempo arranca en `5'`, no en `45'`. Al pasar el final reglamentario de la
/// mitad se muestra el descuento acumulado en lugar de seguir sumando minutos:
/// `45+`, `90+`, `105+`, `120+`.
pub fn format_match_minute(
    seconds: u32,
    half: u8,
    clock: rb_core::time::HalfClock,
) -> String {
    let start = clock.start(half);
    let regulation = clock.regulation(half).max(1.0);
    let seconds = seconds as f32;
    if seconds <= regulation {
        let minute = ((start + seconds) / 60.0).floor() as u32;
        format!("{minute}'")
    } else {
        let base = (clock.end(half) / 60.0).round() as u32;
        let extra = (((seconds - regulation) / 60.0).ceil() as u32).max(1);
        format!("{base}+{extra}'")
    }
}

/// Reloj del partido con minutos y segundos (`40:12`), como el de una
/// transmisión.
///
/// A diferencia de [`format_match_minute`] (que resume en minutos y usa
/// `45+2'` para el descuento), acá el reloj sigue contando segundo a segundo y
/// el descuento se ve como tiempo corrido: `45:30`, `46:12`.
pub fn format_match_clock(seconds: u32, half: u8, clock: rb_core::time::HalfClock) -> String {
    let start = clock.start(half);
    let total = (start + seconds as f32).max(0.0).floor() as u32;
    format!("{}:{:02}", total / 60, total % 60)
}

/// Fracción jugada de la mitad actual (0..1); el descuento cuenta como 1.
pub fn half_progress(seconds: u32, half: u8, clock: rb_core::time::HalfClock) -> f32 {
    let span = clock.regulation(half).max(1.0);
    (seconds as f32 / span).clamp(0.0, 1.0)
}

/// Rectángulo del campo dentro del panel del radar.
///
/// La proporción largo/ancho de la cancha no cambia al escalarla, así que la
/// caja es la misma para cualquier [`PitchGeometry`]: lo que cambia es cómo se
/// mapean las posiciones del mundo adentro (ver [`radar_point`]).
pub fn radar_geometry(rect: (i32, i32, i32, i32)) -> (i32, i32, i32, i32) {
    let (x, y, w, h) = rect;
    let margin = ((w.min(h) as f32) * 0.05).round().max(1.0) as i32;
    let inner_w = (w - 2 * margin).max(1);
    let inner_h = (h - 2 * margin).max(1);
    let scale = (inner_w as f32 / PITCH_LENGTH).min(inner_h as f32 / PITCH_WIDTH);
    let pitch_w = (PITCH_LENGTH * scale).round() as i32;
    let pitch_h = (PITCH_WIDTH * scale).round() as i32;
    let ox = x + margin + (inner_w - pitch_w) / 2;
    let oy = y + margin + (inner_h - pitch_h) / 2;
    (ox, oy, pitch_w.max(1), pitch_h.max(1))
}

/// Mapea una posición de la cancha a un rectángulo de radar `(x, y, ancho, alto)`.
///
/// `pitch` es la cancha efectiva del partido: normalizar por ella hace que un
/// 4v4 ocupe todo el radar en vez de agruparse en la esquina de la cancha
/// reglamentaria.
pub fn radar_point(
    world: Vec2,
    rect: (i32, i32, i32, i32),
    pitch: PitchGeometry,
) -> (i32, i32) {
    let (ox, oy, w, h) = radar_geometry(rect);
    let fx = (world.x / pitch.length).clamp(0.0, 1.0);
    let fy = (world.y / pitch.width).clamp(0.0, 1.0);
    (
        ox + (fx * w as f32).round() as i32,
        oy + (fy * h as f32).round() as i32,
    )
}

/// Como [`radar_point`] pero orientado como la vista del partido: la banda
/// cercana a la cámara (`y = 0`) queda abajo del radar.
pub fn radar_point_oriented(
    world: Vec2,
    rect: (i32, i32, i32, i32),
    pitch: PitchGeometry,
) -> (i32, i32) {
    radar_point(Vec2::new(world.x, pitch.width - world.y), rect, pitch)
}

/// Escudo simplificado de un equipo a partir de su color.
///
/// Se mantiene por compatibilidad: delega en [`crate::crest`] con un estilo
/// genérico (escudo, banda diagonal y borde de contraste). El HUD, que sí
/// conoce el nombre del club, usa [`crest::draw_team_crest`] para un escudo
/// con identidad propia.
pub fn draw_crest(fb: &mut Framebuffer, x: i32, y: i32, size: i32, color: Color) {
    let style = CrestStyle::from_colors(color, contrast_color(color));
    crest::draw_crest_at(fb, x, y, size, &style);
}

/// Rectángulo del mundo dibujado sobre el radar, respetando su orientación.
#[allow(clippy::too_many_arguments)]
fn radar_rect(
    fb: &mut Framebuffer,
    rect: (i32, i32, i32, i32),
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    color: Color,
    pitch: PitchGeometry,
) {
    let corners = [
        radar_point_oriented(Vec2::new(x0, y0), rect, pitch),
        radar_point_oriented(Vec2::new(x1, y0), rect, pitch),
        radar_point_oriented(Vec2::new(x1, y1), rect, pitch),
        radar_point_oriented(Vec2::new(x0, y1), rect, pitch),
    ];
    for i in 0..4 {
        let a = corners[i];
        let b = corners[(i + 1) % 4];
        fb.draw_line_aa(a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32, color);
    }
}

pub(crate) fn draw_radar(
    fb: &mut Framebuffer,
    rect: (i32, i32, i32, i32),
    players: &[PlayerSprite],
    ball: Option<Vec2>,
    attack_direction: i8,
    pitch: PitchGeometry,
) {
    let (x, y, w, h) = rect;
    // Panel: marco oscuro, filo claro y fondo verde profundo.
    fb.fill_rounded_rect(x, y, w, h, 4, Color::rgb(6, 16, 10));
    fb.fill_rounded_rect(x + 1, y + 1, w - 2, h - 2, 3, Color::rgb(10, 30, 16));
    let (ox, oy, pw, ph) = radar_geometry(rect);

    // Césped del radar con franjas de corte: se lee como una cancha en miniatura.
    let stripes = 10;
    for i in 0..stripes {
        let sx = ox + i * pw / stripes;
        let ex = ox + (i + 1) * pw / stripes;
        let base = if i % 2 == 0 {
            Color::rgb(26, 68, 36)
        } else {
            Color::rgb(21, 58, 30)
        };
        fb.fill_rect(sx, oy, (ex - sx).max(1), ph, base);
    }

    let line = Color::rgb(150, 195, 155);
    let faint = Color::rgb(92, 132, 96);
    let perimeter = [
        ((ox, oy), (ox + pw, oy)),
        ((ox + pw, oy), (ox + pw, oy + ph)),
        ((ox + pw, oy + ph), (ox, oy + ph)),
        ((ox, oy + ph), (ox, oy)),
    ];
    for (a, b) in perimeter {
        fb.draw_line_aa(a.0 as f32, a.1 as f32, b.0 as f32, b.1 as f32, line);
    }

    // Línea media, círculo central a escala real y punto del medio.
    fb.draw_line_aa(
        (ox + pw / 2) as f32,
        oy as f32,
        (ox + pw / 2) as f32,
        (oy + ph) as f32,
        faint,
    );
    let scale = pw as f32 / pitch.length;
    let center_r = (pitch.center_circle_radius * scale).round().max(1.0) as i32;
    fb.draw_circle_aa(ox + pw / 2, oy + ph / 2, center_r, faint);
    fb.fill_circle_aa(ox + pw / 2, oy + ph / 2, 1, faint);

    // Áreas y arcos chicos: la silueta de la cancha se reconoce de un vistazo.
    let detail = faint.shade(0.9);
    let penalty_y0 = (pitch.width - pitch.penalty_area_width) * 0.5;
    let penalty_y1 = (pitch.width + pitch.penalty_area_width) * 0.5;
    let goal_y0 = (pitch.width - pitch.goal_area_width) * 0.5;
    let goal_y1 = (pitch.width + pitch.goal_area_width) * 0.5;
    for (pen_x0, pen_x1, goal_x0, goal_x1) in [
        (
            0.0f32,
            pitch.penalty_area_depth,
            0.0f32,
            pitch.goal_area_depth,
        ),
        (
            pitch.length - pitch.penalty_area_depth,
            pitch.length,
            pitch.length - pitch.goal_area_depth,
            pitch.length,
        ),
    ] {
        radar_rect(fb, rect, pen_x0, pen_x1, penalty_y0, penalty_y1, detail, pitch);
        radar_rect(fb, rect, goal_x0, goal_x1, goal_y0, goal_y1, detail, pitch);
    }

    // Puntos penales.
    for spot in [
        Vec2::new(pitch.penalty_spot_distance, pitch.width * 0.5),
        Vec2::new(pitch.length - pitch.penalty_spot_distance, pitch.width * 0.5),
    ] {
        let (px, py) = radar_point_oriented(spot, rect, pitch);
        fb.fill_circle_aa(px, py, 1, faint);
    }

    // Orientación del ataque del local: chevron sobre la línea media.
    let dir = if attack_direction < 0 { -1 } else { 1 };
    let ax = ox + pw / 2;
    let ay = oy + ph / 2 - ((ph as f32) * 0.16) as i32;
    let arm = ((w.min(h) as f32) * 0.03).round().max(2.0) as i32;
    let accent = Color::rgb(240, 210, 90);
    fb.draw_line_aa(
        (ax - dir * arm) as f32,
        (ay - arm) as f32,
        (ax + dir * arm) as f32,
        ay as f32,
        accent,
    );
    fb.draw_line_aa(
        (ax - dir * arm) as f32,
        (ay + arm) as f32,
        (ax + dir * arm) as f32,
        ay as f32,
        accent,
    );

    let dot = ((w.min(h) as f32) * 0.012).round().max(1.0) as i32;
    let halo = Color::rgb(6, 14, 8);
    for player in players {
        let (px, py) = radar_point_oriented(player.position, rect, pitch);
        // Tick de orientación: hacia dónde mira el jugador, con el mismo
        // criterio de pantalla que el radar (y del mundo hacia arriba).
        let facing =
            Vec2::new(player.facing.x, -player.facing.y).normalized_or(Vec2::new(0.0, -1.0));
        let tip = Vec2::new(px as f32, py as f32) + facing * (dot as f32 + 2.0);
        fb.draw_line_aa(px as f32, py as f32, tip.x, tip.y, player.kit.shade(1.5));
        // Halo oscuro + relleno del kit: la viñeta se despega del fondo.
        fb.fill_circle_aa(px, py, dot + 1, halo);
        fb.fill_circle_aa(px, py, dot, player.kit);
    }
    if let Some(ball) = ball {
        let (bx, by) = radar_point_oriented(ball, rect, pitch);
        fb.fill_circle_aa(bx, by, dot + 2, halo);
        fb.draw_circle_aa(bx, by, dot + 1, Color::WHITE);
        fb.fill_circle_aa(bx, by, dot, Color::WHITE);
    }
}

/// Dibuja el HUD de partido por widgets: marcador, reloj con descuento,
/// tarjetas, placa de nombre, stamina, ticker de evento y radar.
/// HUD del partido con el radar clásico.
///
/// El juego (partido en vivo y repetición) dibuja [`draw_hud_modern`], el mismo
/// HUD con el radar moderno. Este camino se conserva para las capturas de QA y
/// los benchmarks que comparan ambos estilos de radar.
pub fn draw_hud(
    fb: &mut Framebuffer,
    hud: &HudState,
    players: &[PlayerSprite],
    ball: Option<Vec2>,
) {
    crate::hud::MatchHud::new(hud, players, ball).draw(fb);
}

/// Igual que [`draw_hud`] pero con el radar moderno: triángulos para el local,
/// círculos para el visitante y balón amarillo con estela.
///
/// `home_count` es cuántos de `players` (los primeros) son del equipo local;
/// `trail` son las posiciones previas del balón, de la más vieja a la más nueva.
pub fn draw_hud_modern(
    fb: &mut Framebuffer,
    hud: &HudState,
    players: &[PlayerSprite],
    ball: Option<Vec2>,
    trail: &[Vec2],
    home_count: usize,
) {
    crate::hud::MatchHud::new(hud, players, ball)
        .with_modern_radar(trail, home_count)
        .draw(fb);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vp() -> (u32, u32) {
        (1280, 720)
    }

    /// ¿Hay algún píxel de césped? La franja base se modula con albedo y
    /// rugosidad, así que el color exacto ya no es un contrato: lo que importa
    /// es que domine el verde.
    fn has_grass_green(fb: &Framebuffer) -> bool {
        fb.pixels().iter().any(|pixel| {
            let color = Color(*pixel);
            color.g() > color.r() && color.g() > color.b() && color.g() > 80
        })
    }

    #[test]
    fn center_of_pitch_projects_to_screen_center() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let p = camera
            .project(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5), vp())
            .expect("el centro debe ser visible");
        assert!((p.x - 640.0).abs() < 1.0, "x = {}", p.x);
        assert!((p.y - 360.0).abs() < 1.0, "y = {}", p.y);
        assert!(p.depth > 0.0);
        assert!(p.scale > 0.0);
    }

    #[test]
    fn all_pitch_corners_are_in_front_of_broadcast_camera() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        for corner in [
            Vec2::new(0.0, 0.0),
            Vec2::new(PITCH_LENGTH, 0.0),
            Vec2::new(0.0, PITCH_WIDTH),
            Vec2::new(PITCH_LENGTH, PITCH_WIDTH),
        ] {
            assert!(camera.project(corner, vp()).is_some(), "corner {corner:?}");
        }
    }

    #[test]
    fn scale_decreases_with_depth() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let near = camera
            .project(Vec2::new(PITCH_LENGTH * 0.5, 0.0), vp())
            .unwrap();
        let far = camera
            .project(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH), vp())
            .unwrap();
        assert!(near.depth < far.depth);
        assert!(near.scale > far.scale);
    }

    #[test]
    fn points_behind_camera_are_rejected() {
        let camera = Camera::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, -10.0, 0.0),
            45f32.to_radians(),
        );
        assert!(camera.project(Vec2::new(0.0, 10.0), vp()).is_none());
        assert!(camera.project(Vec2::new(0.0, -10.0), vp()).is_some());
    }

    #[test]
    fn final_third_zoom_only_closes_in_the_attacking_third() {
        // Fuera del último tercio no hay zoom: exactamente 1.0.
        assert_eq!(final_third_zoom(Vec2::new(10.0, 34.0), 1), 1.0);
        assert_eq!(final_third_zoom(Vec2::new(52.5, 34.0), 1), 1.0);
        assert_eq!(final_third_zoom(Vec2::new(95.0, 34.0), -1), 1.0);

        // Dentro crece con la cercanía al arco, con tope leve.
        let edge = final_third_zoom(Vec2::new(70.0, 34.0), 1);
        let deep = final_third_zoom(Vec2::new(100.0, 34.0), 1);
        assert!((1.0..1.01).contains(&edge), "entrada suave: {edge}");
        assert!(deep > edge && deep <= 1.08 + 1e-5, "tope del zoom: {deep}");

        // Simétrico según el sentido de ataque.
        let mirrored = final_third_zoom(Vec2::new(PITCH_LENGTH - 100.0, 34.0), -1);
        assert!((mirrored - deep).abs() < 1e-5, "{mirrored} vs {deep}");

        // Datos raros: sin zoom ni pánico.
        assert_eq!(final_third_zoom(Vec2::new(f32::NAN, 0.0), 1), 1.0);
        assert_eq!(final_third_zoom(Vec2::new(1.0e9, 0.0), 1), 1.08);
    }

    #[test]
    fn segment_is_clipped_against_near_plane() {
        let camera = Camera::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, -10.0, 0.0),
            45f32.to_radians(),
        );
        // Un extremo delante (y negativo) y otro detrás (y positivo).
        let clipped = camera.project_segment(Vec2::new(-2.0, -10.0), Vec2::new(2.0, 10.0), vp());
        assert!(clipped.is_some());
        let ((x0, _), (x1, _)) = clipped.unwrap();
        assert!(x0.is_finite() && x1.is_finite());
        // Ambos extremos detrás: no hay nada que dibujar.
        assert!(camera
            .project_segment(Vec2::new(0.0, 5.0), Vec2::new(1.0, 8.0), vp())
            .is_none());
    }

    #[test]
    fn polygon_is_clipped_against_near_plane() {
        let camera = Camera::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, -10.0, 0.0),
            45f32.to_radians(),
        );
        let vp = (640u32, 480u32);
        // Cuadrado que cruza la cámara: dos vértices delante y dos detrás.
        let crossing = [
            Vec3::new(-5.0, -10.0, 0.0),
            Vec3::new(5.0, -10.0, 0.0),
            Vec3::new(5.0, 5.0, 0.0),
            Vec3::new(-5.0, 5.0, 0.0),
        ];
        let poly = camera
            .project_polygon(&crossing, vp)
            .expect("debe recortarse, no descartarse");
        assert!(poly.len() >= 3);
        for (x, y) in poly {
            assert!(x.is_finite() && y.is_finite());
        }
        // Todo detrás de la cámara: no hay nada que dibujar.
        assert!(camera
            .project_polygon(
                &[
                    Vec3::new(-1.0, 5.0, 0.0),
                    Vec3::new(1.0, 5.0, 0.0),
                    Vec3::new(1.0, 8.0, 0.0),
                ],
                vp,
            )
            .is_none());
        // Todo delante: se conservan los cuatro vértices.
        let front = [
            Vec3::new(-2.0, -10.0, 0.0),
            Vec3::new(2.0, -10.0, 0.0),
            Vec3::new(2.0, -6.0, 0.0),
            Vec3::new(-2.0, -6.0, 0.0),
        ];
        assert_eq!(camera.project_polygon(&front, vp).unwrap().len(), 4);
        // Polígono degenerado.
        assert!(camera.project_polygon(&[Vec3::default(); 2], vp).is_none());
    }

    #[test]
    fn close_camera_still_paints_grass() {
        // Cámara pegada al césped (tiro libre): las franjas cruzan el plano
        // cercano y antes se descartaban enteras.
        let camera = Camera::new(
            Vec3::new(12.0, 18.0, 7.0),
            Vec3::new(0.0, 34.0, 1.4),
            55f32.to_radians(),
        );
        let mut fb = Framebuffer::new(320, 180);
        draw_pitch_field(&mut fb, &camera);
        assert!(has_grass_green(&fb), "no se pintó césped");
    }

    #[test]
    fn mowing_pattern_alternates_albedo_and_roughness() {
        let style = MowingStyle::default();
        let even = style.shading(0);
        let odd = style.shading(1);
        // La franja par es la clara y más lisa; la impar, oscura y áspera.
        assert!(even.albedo > 0.0 && odd.albedo < 0.0);
        assert!(even.roughness < odd.roughness);
        // Determinista y periódico (el patrón se repite cada `stripe_count`).
        assert_eq!(style.shading(0), style.shading(style.stripe_count()));
        assert_eq!(style.shading(3), MowingStyle::default().shading(3));
        // Acotado en todo el rango.
        for i in 0..64 {
            let shading = style.shading(i);
            assert!(shading.albedo.abs() <= style.albedo + 1e-5);
            assert!((0.0..=1.0).contains(&shading.roughness));
        }
        // Sin contraste configurado no hay diferencia entre franjas.
        let flat = MowingStyle {
            albedo: 0.0,
            roughness: 0.0,
            ..Default::default()
        };
        assert_eq!(flat.shading(0), flat.shading(1));
        // Y el estilo se acota solo.
        let absurd = MowingStyle {
            stripes: 0,
            ..Default::default()
        };
        assert!(absurd.stripe_count() >= 2);
    }

    #[test]
    fn mowing_modulation_paints_deterministically() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let surface = SurfaceStyle::default();
        let style = MowingStyle::default();
        let render = || {
            let mut fb = Framebuffer::new(640, 360);
            draw_pitch_field_styled_with(&mut fb, &camera, &surface, &style);
            fb.pixels().to_vec()
        };
        let textured = render();
        let mut flat = Framebuffer::new(640, 360);
        draw_pitch_field_styled_with(
            &mut flat,
            &camera,
            &surface,
            &MowingStyle {
                albedo: 0.0,
                roughness: 0.0,
                ..Default::default()
            },
        );
        assert_ne!(textured, flat.pixels(), "la modulación no cambió nada");
        assert_eq!(textured, render(), "debe ser determinista");

        let mut fb = Framebuffer::new(320, 180);
        assert!(draw_mowing_modulation(&mut fb, &camera, &style) > 0);
        let mut tiny = Framebuffer::new(1, 1);
        draw_mowing_modulation(&mut tiny, &camera, &style);
    }

    #[test]
    fn radar_maps_pitch_corners_inside_rect() {
        let rect = (10, 20, 210, 136);
        let standard = PitchGeometry::STANDARD;
        let center = radar_point(
            Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5),
            rect,
            standard,
        );
        assert!((center.0 - (rect.0 + rect.2 / 2)).abs() <= 1);
        assert!((center.1 - (rect.1 + rect.3 / 2)).abs() <= 1);

        let top_left = radar_point(Vec2::ZERO, rect, standard);
        let bottom_right = radar_point(Vec2::new(PITCH_LENGTH, PITCH_WIDTH), rect, standard);
        assert!(top_left.0 >= rect.0 && top_left.1 >= rect.1);
        assert!(bottom_right.0 <= rect.0 + rect.2 && bottom_right.1 <= rect.1 + rect.3);
        assert!(top_left.0 < bottom_right.0 && top_left.1 < bottom_right.1);

        // Fuera de la cancha se recorta al borde.
        assert_eq!(
            radar_point(Vec2::new(-50.0, -50.0), rect, standard),
            radar_point(Vec2::ZERO, rect, standard)
        );
    }

    #[test]
    fn small_pitch_is_coherent_in_camera_markings_and_radar() {
        let rect = (10, 20, 210, 136);
        let standard = PitchGeometry::STANDARD;
        let small = PitchGeometry::for_players(4);
        assert!(small.length < standard.length);

        // Radar: la esquina del 4v4 cae en la esquina del radar (no al 60%,
        // que es lo que pasaba normalizando por la cancha reglamentaria).
        assert_eq!(
            radar_point(Vec2::new(small.length, small.width), rect, small),
            radar_point(Vec2::new(standard.length, standard.width), rect, standard)
        );
        let center_small = radar_point(small.center(), rect, small);
        assert!((center_small.0 - (rect.0 + rect.2 / 2)).abs() <= 1);
        assert!((center_small.1 - (rect.1 + rect.3 / 2)).abs() <= 1);

        // Marcas: las del 4v4 están dibujadas sobre la cancha chica, no sobre
        // la reglamentaria (perímetro, círculo central y áreas escalados).
        let small_lines = pitch_markings_in(small);
        // Tolerancia de trigonometría: los arcos de córner caen a 1e-8 del borde.
        let inside = |p: Vec2| {
            p.x >= -1e-3 && p.x <= small.length + 1e-3 && p.y >= -1e-3 && p.y <= small.width + 1e-3
        };
        let outside: Vec<_> = small_lines
            .iter()
            .filter(|(a, b)| !inside(*a) || !inside(*b))
            .collect();
        assert!(outside.is_empty(), "marcas fuera de la cancha: {outside:?}");
        assert!(small_lines.contains(&(Vec2::new(0.0, 0.0), Vec2::new(small.length, 0.0))));
        assert!(!small_lines.contains(&(
            Vec2::new(0.0, 0.0),
            Vec2::new(standard.length, 0.0)
        )));
        // El radio del círculo central también se achica.
        let radius = |pitch: PitchGeometry| pitch.center_circle_radius;
        assert!(radius(small) < radius(standard));

        // Cámara: la de la cancha chica encuadra el campo completo en la misma
        // porción de pantalla que la reglamentaria con la cámara estándar.
        let vp = (1280u32, 720u32);
        let span = |camera: &Camera, pitch: PitchGeometry| {
            let left = camera
                .project(Vec2::new(0.0, pitch.width * 0.5), vp)
                .expect("borde izquierdo visible");
            let right = camera
                .project(Vec2::new(pitch.length, pitch.width * 0.5), vp)
                .expect("borde derecho visible");
            right.x - left.x
        };
        let standard_span = span(&Camera::broadcast(standard.center()), standard);
        let small_span = span(&Camera::broadcast_in(small.center(), small), small);
        assert!(
            (standard_span - small_span).abs() < 8.0,
            "la cámara 4v4 no encuadra como la reglamentaria: {small_span} vs {standard_span}"
        );
    }

    /// Costo del césped moderno, a demanda: `cargo test -p rb-render --offline
    /// mowing_cost_report -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn mowing_cost_report() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut fb = Framebuffer::new(1280, 720);
        let style = MowingStyle::default();
        let surface = SurfaceStyle::default();
        let frames = 120;
        fn measure(frames: u32, mut run: impl FnMut()) -> f64 {
            for _ in 0..5 {
                run();
            }
            let start = std::time::Instant::now();
            for _ in 0..frames {
                run();
            }
            start.elapsed().as_secs_f64() * 1e6 / f64::from(frames)
        }
        let stripes = measure(frames, || {
            draw_mowing_stripes(&mut fb, &camera, &surface, &style);
        });
        let edges = measure(frames, || {
            draw_mowing_modulation(&mut fb, &camera, &style);
        });
        let field = measure(frames, || {
            draw_pitch_field_styled_with(&mut fb, &camera, &surface, &style);
        });
        println!("césped 1280x720 · franjas con albedo: {stripes:.2} µs");
        println!("césped 1280x720 · filos de rugosidad: {edges:.2} µs");
        println!("césped 1280x720 · campo completo:     {field:.2} µs");
    }

    #[test]
    fn clock_format_is_mm_ss() {
        assert_eq!(format_clock(0), "00:00");
        assert_eq!(format_clock(65), "01:05");
        assert_eq!(format_clock(90 * 60 + 30), "90:30");
    }

    #[test]
    fn contrast_picks_opposite_luminance() {
        assert_eq!(contrast_color(Color::WHITE), Color::BLACK);
        assert_eq!(contrast_color(Color::BLACK), Color::WHITE);
    }

    #[test]
    fn markings_include_border_and_center() {
        let lines = pitch_markings();
        assert!(lines.len() >= 90, "segmentos: {}", lines.len());
        assert!(lines
            .iter()
            .any(|(a, b)| *a == Vec2::new(0.0, 0.0) && *b == Vec2::new(PITCH_LENGTH, 0.0)));
    }

    #[test]
    fn pitch_spots_stay_small_when_the_camera_is_close() {
        // De cerca la escala proyectada crece mucho: el punto no puede volverse
        // un disco blanco gigante sobre el césped.
        assert_eq!(spot_radius(0.0), 1);
        assert_eq!(spot_radius(4.0), 1);
        assert_eq!(spot_radius(8.0), 2);
        assert_eq!(spot_radius(1_000.0), 3);
        assert_eq!(spot_radius(f32::NAN), 1);
        assert_eq!(spot_radius(f32::INFINITY), 1);
    }

    #[test]
    fn draw_pitch_paints_grass_and_lines() {
        let mut fb = Framebuffer::new(640, 360);
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        draw_pitch(&mut fb, &camera);
        let line_color = Color::rgb(228, 240, 228);
        let lines = fb.pixels().iter().filter(|p| **p == line_color.0).count();
        assert!(lines > 100, "píxeles de línea: {lines}");
        assert!(has_grass_green(&fb), "no se pintó césped");
    }

    #[test]
    fn draw_players_and_ball() {
        let mut fb = Framebuffer::new(640, 360);
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let players = [
            PlayerSprite::new(Vec2::new(52.5, 34.0), 10, Color::RED),
            PlayerSprite::new(Vec2::new(30.0, 20.0), 7, Color::BLUE),
        ];
        draw_players(&mut fb, &camera, &players);
        // El balón va al lado de los jugadores: exactamente encima, la sombra
        // suave del balón mezclaría los píxeles del torso y el test mediría
        // colores exactos que ya no existen (no es un caso de uso real).
        draw_ball(
            &mut fb,
            &camera,
            &BallSprite::new(Vec2::new(60.0, 40.0), 0.5),
        );
        let reds = fb.pixels().iter().filter(|p| **p == Color::RED.0).count();
        let blues = fb.pixels().iter().filter(|p| **p == Color::BLUE.0).count();
        let whites = fb.pixels().iter().filter(|p| **p == Color::WHITE.0).count();
        assert!(
            reds > 0 && blues > 0 && whites > 0,
            "r={reds} b={blues} w={whites}"
        );
    }

    #[test]
    fn draw_hud_paints_team_colors_and_radar_dots() {
        let mut fb = Framebuffer::new(640, 360);
        let mut hud = HudState::new("Boca", "River");
        hud.home_score = 2;
        hud.away_score = 1;
        hud.clock_seconds = 67;
        let dot_color = Color::rgb(1, 2, 3);
        let players = [PlayerSprite::new(Vec2::new(20.0, 20.0), 9, dot_color)];
        draw_hud(&mut fb, &hud, &players, Some(Vec2::new(80.0, 50.0)));
        assert!(fb.pixels().contains(&hud.home_color.0));
        assert!(fb.pixels().contains(&hud.away_color.0));
        assert!(fb.pixels().contains(&dot_color.0));
    }

    #[test]
    fn sprite_builders_are_bounded() {
        let sprite = PlayerSprite::new(Vec2::ZERO, 9, Color::RED)
            .with_facing(Vec2::ZERO)
            .with_stride(5.0);
        assert_eq!(sprite.facing, Vec2::new(0.0, 1.0));
        assert!((sprite.stride - 1.0).abs() < 1e-5);
    }

    #[test]
    fn lean_and_arm_raise_builders_are_bounded() {
        // Valores fuera de rango: se acotan.
        let sprite = PlayerSprite::new(Vec2::ZERO, 9, Color::RED)
            .with_lean(4.0)
            .with_arm_raise(2.0);
        assert!((sprite.lean - 1.0).abs() < 1e-5);
        assert!((sprite.arm_raise - 1.0).abs() < 1e-5);
        assert!((sprite.with_lean(-4.0).lean + 1.0).abs() < 1e-5);

        // Valores no finitos: caen a 0 en vez de propagar NaN.
        let weird = PlayerSprite::new(Vec2::ZERO, 9, Color::RED)
            .with_lean(f32::NAN)
            .with_arm_raise(f32::INFINITY);
        assert_eq!(weird.lean, 0.0);
        assert_eq!(weird.arm_raise, 0.0);

        // El default no cambia la figura existente.
        let base = PlayerSprite::new(Vec2::ZERO, 9, Color::RED);
        assert_eq!(base.lean, 0.0);
        assert_eq!(base.arm_raise, 0.0);
    }

    #[test]
    fn stride_changes_the_drawing() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let base = PlayerSprite::new(Vec2::new(52.5, 34.0), 10, Color::RED);
        let mut plain = Framebuffer::new(320, 180);
        let mut animated = Framebuffer::new(320, 180);
        draw_players(&mut plain, &camera, &[base]);
        draw_players(
            &mut animated,
            &camera,
            &[base.with_stride(1.0).with_facing(Vec2::new(1.0, 0.0))],
        );
        assert_ne!(plain.pixels(), animated.pixels());
    }

    #[test]
    fn goal_net_segments_stay_inside_goal_box() {
        let pitch = PitchGeometry::STANDARD;
        for (line_x, inward) in [(0.0f32, 1.0f32), (PITCH_LENGTH, -1.0)] {
            let back_x = line_x - inward * GOAL_NET_DEPTH;
            let (x_min, x_max) = if back_x < line_x {
                (back_x, line_x)
            } else {
                (line_x, back_x)
            };
            let y0 = goal_y0(pitch);
            let y1 = goal_y1(pitch);
            let segments = goal_net_segments(pitch, line_x, inward);
            assert!(segments.len() >= 40, "segmentos: {}", segments.len());
            for (a, b) in segments {
                for p in [a, b] {
                    assert!(p.x >= x_min - 1e-3 && p.x <= x_max + 1e-3, "x = {}", p.x);
                    assert!(p.y >= y0 - 1e-3 && p.y <= y1 + 1e-3, "y = {}", p.y);
                    assert!(
                        p.z >= -1e-3 && p.z <= GOAL_POST_HEIGHT + 1e-3,
                        "z = {}",
                        p.z
                    );
                }
            }
        }
    }

    /// Caja proyectada del arco: todos los vértices del volumen de la red.
    fn goal_bbox(
        camera: &Camera,
        vp: (u32, u32),
        line_x: f32,
        inward: f32,
    ) -> (f32, f32, f32, f32) {
        let pitch = camera.pitch;
        let back_x = line_x - inward * GOAL_NET_DEPTH;
        let mut min_x = f32::MAX;
        let mut min_y = f32::MAX;
        let mut max_x = f32::MIN;
        let mut max_y = f32::MIN;
        for x in [line_x, back_x] {
            for y in [goal_y0(pitch), goal_y1(pitch)] {
                for z in [0.0, GOAL_POST_HEIGHT] {
                    let p = camera
                        .project_point(Vec3::new(x, y, z), vp)
                        .expect("el arco debe quedar delante de la cámara");
                    min_x = min_x.min(p.x);
                    min_y = min_y.min(p.y);
                    max_x = max_x.max(p.x);
                    max_y = max_y.max(p.y);
                }
            }
        }
        (min_x, min_y, max_x, max_y)
    }

    #[test]
    fn net_mesh_is_fine_enough_for_closeups() {
        // Antes eran 47 segmentos: la malla se veía como una reja enorme.
        let segments = goal_net_segments(PitchGeometry::STANDARD, 0.0, 1.0);
        assert!(segments.len() >= 70, "segmentos: {}", segments.len());
    }

    #[test]
    fn goal_posts_grow_with_projected_scale() {
        let vp = (640u32, 360u32);
        let broadcast = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let close = Camera::set_piece(Vec2::new(11.0, PITCH_WIDTH * 0.5), SetPieceKind::Penalty);
        let far_thickness = goal_post_thickness(&broadcast, vp, 0.0);
        let close_thickness = goal_post_thickness(&close, vp, 0.0);
        assert_eq!(far_thickness, 1);
        assert!(
            close_thickness > far_thickness,
            "{close_thickness} vs {far_thickness}"
        );
        assert!(close_thickness <= 6);
    }

    #[test]
    fn goal_nets_are_drawn_inside_the_goal_boxes() {
        let vp = (640u32, 360u32);
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let margin = 2.0;
        let inside = |b: (f32, f32, f32, f32), x: f32, y: f32| {
            x >= b.0 - margin && x <= b.2 + margin && y >= b.1 - margin && y <= b.3 + margin
        };
        // Se dibuja sólo el arco (red, postes y travesaño) sobre fondo negro:
        // así el test mide geometría y no un color exacto, que cambia con el
        // sombreado por perspectiva de la malla.
        for (line_x, inward) in [(0.0f32, 1.0f32), (PITCH_LENGTH, -1.0)] {
            let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
            draw_goal_reacting(
                &mut fb,
                &camera,
                line_x,
                inward,
                Color::WHITE,
                1,
                NetReaction::REST,
            );
            let bbox = goal_bbox(&camera, vp, line_x, inward);
            let mut net_pixels = 0;
            for y in 0..fb.height() as i32 {
                for x in 0..fb.width() as i32 {
                    if fb.get_pixel(x, y) != Some(Color(0)) {
                        net_pixels += 1;
                        assert!(
                            inside(bbox, x as f32, y as f32),
                            "píxel de arco fuera de su caja: ({x}, {y})"
                        );
                    }
                }
            }
            assert!(net_pixels > 100, "píxeles de arco: {net_pixels}");
        }
    }

    #[test]
    fn corner_flags_sit_on_the_four_corners() {
        let flags = corner_flags();
        let corners = [
            Vec2::new(0.0, 0.0),
            Vec2::new(PITCH_LENGTH, 0.0),
            Vec2::new(0.0, PITCH_WIDTH),
            Vec2::new(PITCH_LENGTH, PITCH_WIDTH),
        ];
        for (flag, corner) in flags.iter().zip(corners) {
            assert_eq!(flag.base, Vec3::new(corner.x, corner.y, 0.0));
            assert_eq!(flag.pole_top.x, corner.x);
            assert_eq!(flag.pole_top.y, corner.y);
            assert!((flag.pole_top.z - CORNER_FLAG_HEIGHT).abs() < 1e-5);
            assert_eq!(flag.cloth[0], flag.pole_top);
            // La tela cuelga por debajo de la punta del palo.
            assert!(flag.cloth[1].z < flag.pole_top.z);
            assert!(flag.cloth[2].z < flag.cloth[1].z);
        }
    }

    #[test]
    fn pitch_details_do_not_panic_on_tiny_framebuffers() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17), (320, 180)] {
            let mut fb = Framebuffer::new(w, h);
            draw_pitch_details(&mut fb, &camera);
            assert_eq!(fb.width(), w.max(1));
            assert_eq!(fb.height(), h.max(1));
        }
        // Cámara rara: no debe entrar en pánico aunque casi nada sea visible.
        let odd = Camera::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 5.0),
            45f32.to_radians(),
        );
        let mut fb = Framebuffer::new(64, 64);
        draw_pitch_details(&mut fb, &odd);
    }

    #[test]
    fn details_paint_flags_bench_and_referee() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut fb = Framebuffer::new(640, 360);
        draw_pitch_details(&mut fb, &camera);
        assert!(fb.pixels().contains(&CORNER_FLAG_POLE_COLOR.0));
        assert!(fb.pixels().contains(&DUGOUT_BENCH.0));
        assert!(fb.pixels().contains(&REFEREE_CLASSIC_SHIRT.0));
    }

    #[test]
    fn periphery_animates_with_time_and_is_deterministic() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let render = |time: f32| {
            let mut fb = Framebuffer::new(640, 360);
            draw_pitch_details_without_referee_at(&mut fb, &camera, time);
            fb.pixels().to_vec()
        };
        let first = render(0.0);
        assert_eq!(first, render(0.0), "mismo tiempo, mismos píxeles");
        assert_ne!(first, render(2.5), "el banco y la periferia deben animarse");
        // La periferia pinta algo (aunque no haya árbitro en esta variante).
        assert!(first.iter().any(|pixel| *pixel != 0));
        // Tiempo no finito: se trata como cero.
        assert_eq!(render(f32::NAN), first);
    }

    /// Pinta sólo el área técnica sobre un fondo centinela y cuenta cuántos
    /// píxeles del banco caen dentro de la silueta de la cancha y cuántos fuera.
    fn bench_pixels_over_pitch(camera: &Camera, vp: (u32, u32)) -> (usize, usize) {
        const SENTINEL: Color = Color::rgb(255, 0, 255);
        let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
        fb.clear(SENTINEL);
        draw_technical_area(&mut fb, camera);
        let pitch = pitch_screen_polygon(camera, vp).unwrap_or_default();
        let mut over = 0;
        let mut outside = 0;
        for y in 0..vp.1 as i32 {
            for x in 0..vp.0 as i32 {
                if fb.get_pixel(x, y) == Some(SENTINEL) {
                    continue;
                }
                if point_in_polygon((x as f32, y as f32), &pitch) {
                    over += 1;
                } else {
                    outside += 1;
                }
            }
        }
        (over, outside)
    }

    #[test]
    fn bench_never_paints_over_the_pitch_in_any_camera() {
        let vp = vp();
        let focus = Vec2::new(39.5, PITCH_WIDTH * 0.5);
        // Cámaras de banda típicas (de la más baja a la aérea), una cámara
        // metida dentro del propio banco y las de pelota parada.
        let mut cameras = vec![
            Camera::new(
                Vec3::new(focus.x, -3.0, 1.5),
                Vec3::new(focus.x, focus.y, 0.0),
                27f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(focus.x, -4.0, 2.2),
                Vec3::new(focus.x, focus.y, 0.0),
                27f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(focus.x, -6.5, 2.7),
                Vec3::new(focus.x, focus.y, 0.0),
                24f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(focus.x, -9.5, 5.9),
                Vec3::new(focus.x, focus.y, 0.0),
                27f32.to_radians(),
            ),
            Camera::new(
                Vec3::new(focus.x, -18.0, 18.9),
                Vec3::new(focus.x, focus.y, 0.0),
                38f32.to_radians(),
            ),
            Camera::broadcast(focus),
        ];
        for kind in SetPieceKind::ALL {
            cameras.push(Camera::set_piece(focus, kind));
        }
        let mut some_visible = false;
        for camera in cameras {
            let (over, outside) = bench_pixels_over_pitch(&camera, vp);
            assert_eq!(
                over, 0,
                "el banco tapó la cancha: {over} píxeles (cámara {camera:?})"
            );
            some_visible |= outside > 0;
        }
        assert!(
            some_visible,
            "el banco nunca se dibujó: el test no probaría nada"
        );
    }

    #[test]
    fn bench_keeps_its_stadium_look_when_behind_the_play() {
        // Cámara alta mirando desde la banda opuesta: el banco queda del otro
        // lado de la cancha y no tapa nada, así que se dibuja completo.
        let camera = Camera::new(
            Vec3::new(PITCH_LENGTH * 0.5, PITCH_WIDTH + 24.0, 22.0),
            Vec3::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5, 0.0),
            40f32.to_radians(),
        );
        let (over, outside) = bench_pixels_over_pitch(&camera, vp());
        assert_eq!(over, 0);
        assert!(outside > 0, "el banco debería verse detrás de la jugada");
    }

    /// Mancha conexa de la captura del banco: caja, área y colores distintos.
    #[derive(Debug)]
    struct BenchBlob {
        min_x: i32,
        max_x: i32,
        min_y: i32,
        max_y: i32,
        area: usize,
        colors: Vec<Color>,
    }

    impl BenchBlob {
        fn width(&self) -> i32 {
            self.max_x - self.min_x + 1
        }

        fn height(&self) -> i32 {
            self.max_y - self.min_y + 1
        }
    }

    /// Figuras del banco aisladas sobre un fondo centinela, sin el refugio.
    fn render_bench_people(camera: &Camera, vp: (u32, u32), time: f32) -> Framebuffer {
        const SENTINEL: Color = Color::rgb(255, 0, 255);
        let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
        fb.clear(SENTINEL);
        // El mismo banco de `draw_technical_area_at`, sin la silueta del campo
        // (aquí se mide la gente, no la oclusión, que tiene su propio test).
        draw_dugout_people(&mut fb, camera, vp, None, 35.0, 44.0, -3.38, time);
        fb
    }

    /// Manchas conexas (4-vecinos) de píxeles pintados, en orden de aparición.
    fn bench_blobs(fb: &Framebuffer) -> Vec<BenchBlob> {
        const SENTINEL: Color = Color::rgb(255, 0, 255);
        let (w, h) = (fb.width() as i32, fb.height() as i32);
        let painted = |x: i32, y: i32| fb.get_pixel(x, y).is_some_and(|px| px != SENTINEL);
        let mut seen = vec![false; (w * h) as usize];
        let mut blobs = Vec::new();
        for y in 0..h {
            for x in 0..w {
                let index = (y * w + x) as usize;
                if seen[index] || !painted(x, y) {
                    continue;
                }
                seen[index] = true;
                let mut stack = vec![(x, y)];
                let mut blob = BenchBlob {
                    min_x: x,
                    max_x: x,
                    min_y: y,
                    max_y: y,
                    area: 0,
                    colors: Vec::new(),
                };
                while let Some((px, py)) = stack.pop() {
                    blob.area += 1;
                    blob.min_x = blob.min_x.min(px);
                    blob.max_x = blob.max_x.max(px);
                    blob.min_y = blob.min_y.min(py);
                    blob.max_y = blob.max_y.max(py);
                    if let Some(color) = fb.get_pixel(px, py) {
                        if !blob.colors.contains(&color) {
                            blob.colors.push(color);
                        }
                    }
                    for (nx, ny) in [(px - 1, py), (px + 1, py), (px, py - 1), (px, py + 1)] {
                        if nx < 0 || ny < 0 || nx >= w || ny >= h {
                            continue;
                        }
                        let next = (ny * w + nx) as usize;
                        if seen[next] || !painted(nx, ny) {
                            continue;
                        }
                        seen[next] = true;
                        stack.push((nx, ny));
                    }
                }
                blobs.push(blob);
            }
        }
        blobs
    }

    #[test]
    fn bench_shows_upright_human_figures_not_dots() {
        let vp = (960u32, 540u32);
        let camera = Camera::new(
            Vec3::new(39.5, 9.0, 3.4),
            Vec3::new(39.5, -4.0, 1.2),
            55f32.to_radians(),
        );
        let first = render_bench_people(&camera, vp, 1.0);
        // Determinista: mismo tiempo, mismos píxeles.
        assert_eq!(
            first.pixels(),
            render_bench_people(&camera, vp, 1.0).pixels(),
            "el banco no es determinista"
        );
        // Y se anima con el tiempo (poses y gestos).
        assert_ne!(
            first.pixels(),
            render_bench_people(&camera, vp, 3.7).pixels(),
            "las figuras del banco deberían animarse"
        );

        let blobs = bench_blobs(&first);
        // Figuras legibles: altas (mucho más que un punto), más altas que
        // anchas y con varios tonos (piel, kit, short, pelo), no una mancha
        // plana de un color.
        let figures: Vec<&BenchBlob> = blobs
            .iter()
            .filter(|blob| blob.height() >= 8 && blob.height() >= blob.width())
            .collect();
        assert!(
            figures.len() >= 8,
            "esperaba suplentes y cuerpo técnico como figuras: {} manchas verticales de {}",
            figures.len(),
            blobs.len()
        );
        for figure in &figures {
            assert!(
                figure.colors.len() >= 3,
                "figura de un solo color (un punto): {figure:?}"
            );
            assert!(
                figure.area >= figure.height() as usize * 2,
                "figura demasiado hueca: {figure:?}"
            );
        }
        // Colores de piel distintos: la fila no es un clon.
        let mut skins = Vec::new();
        for figure in &figures {
            for color in &figure.colors {
                if BENCH_SKINS.contains(color) && !skins.contains(color) {
                    skins.push(*color);
                }
            }
        }
        assert!(
            skins.len() >= 2,
            "las figuras deberían tener tonos de piel variados: {skins:?}"
        );
        // Poses variadas: no todas las figuras miden exactamente lo mismo.
        let heights: Vec<i32> = figures.iter().map(|figure| figure.height()).collect();
        assert!(
            heights.iter().any(|height| *height != heights[0]),
            "todas las figuras salieron iguales: {heights:?}"
        );
    }

    #[test]
    fn bench_people_are_in_the_full_capture_and_cost_stays_bounded() {
        let camera = Camera::new(
            Vec3::new(39.5, 9.0, 3.4),
            Vec3::new(39.5, -4.0, 1.2),
            55f32.to_radians(),
        );
        let vp = (960u32, 540u32);
        // La captura completa del área técnica incluye a la gente: al menos
        // dos tonos de piel exactos de la paleta del banco.
        let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
        draw_technical_area_at(&mut fb, &camera, 2.0);
        let skins = BENCH_SKINS
            .iter()
            .filter(|skin| fb.pixels().contains(&skin.0))
            .count();
        assert!(
            skins >= 2,
            "el banco no muestra figuras humanas: {skins} tonos de piel"
        );
        // Costo acotado: dibujar el banco 40 veces a 960x540 no puede comerse
        // el cuadro de un partido (holgado: compilación de debug en CI lenta).
        let start = std::time::Instant::now();
        for frame in 0..40 {
            let mut fb = Framebuffer::new(vp.0 as usize, vp.1 as usize);
            draw_technical_area_at(&mut fb, &camera, frame as f32 * 0.1);
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 500,
            "el banco se volvió demasiado caro: {elapsed:?}"
        );
    }

    #[test]
    fn pitch_polygon_and_occlusion_helpers_agree() {
        let vp = vp();
        let camera = Camera::new(
            Vec3::new(39.5, -6.5, 2.7),
            Vec3::new(39.5, PITCH_WIDTH * 0.5, 0.0),
            24f32.to_radians(),
        );
        let pitch = pitch_screen_polygon(&camera, vp).expect("la cancha se ve");
        // El techo del banco (2.4 m) está entre esa cámara y el campo.
        let roof = [
            Vec3::new(35.0, -2.6, 2.4),
            Vec3::new(44.0, -2.6, 2.4),
            Vec3::new(44.0, -5.4, 2.4),
            Vec3::new(35.0, -5.4, 2.4),
        ];
        assert!(polygon_covers_pitch(&camera, vp, &pitch, &roof));
        // Una valla lejana (del otro lado de la cancha) no la tapa.
        let far_board = [
            Vec3::new(35.0, PITCH_WIDTH + 3.0, 1.0),
            Vec3::new(44.0, PITCH_WIDTH + 3.0, 1.0),
            Vec3::new(44.0, PITCH_WIDTH + 3.0, 2.0),
            Vec3::new(35.0, PITCH_WIDTH + 3.0, 2.0),
        ];
        assert!(!polygon_covers_pitch(&camera, vp, &pitch, &far_board));
        // Un poste del banco que cruza la silueta del campo se detecta.
        assert!(segment_covers_pitch(
            &camera,
            vp,
            &pitch,
            Vec3::new(39.5, -2.6, 0.0),
            Vec3::new(39.5, -2.6, 2.4),
        ));
        // Una valla publicitaria del lado lejano no tapa la cancha.
        assert!(!segment_covers_pitch(
            &camera,
            vp,
            &pitch,
            Vec3::new(0.0, PITCH_WIDTH + 3.0, 1.0),
            Vec3::new(20.0, PITCH_WIDTH + 3.0, 2.0),
        ));
    }

    #[test]
    fn referee_is_a_dressed_humanoid_figure() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let position = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5 - 5.0);
        let render = |facing: Vec2| {
            let mut fb = Framebuffer::new(640, 360);
            draw_referee(&mut fb, &camera, position, facing);
            fb.pixels().to_vec()
        };
        let forward = render(Vec2::new(1.0, 0.0));
        // Determinista: mismo cuadro, mismos píxeles.
        assert_eq!(forward, render(Vec2::new(1.0, 0.0)));
        // La orientación cambia el dibujo (no es un disco simétrico).
        assert_ne!(forward, render(Vec2::new(0.0, 1.0)));
        // Camiseta de árbitro y prendas oscuras: una figura vestida, no un
        // círculo negro.
        assert!(
            forward.contains(&REFEREE_CLASSIC_SHIRT.0),
            "falta la camiseta"
        );
        let dark = forward
            .iter()
            .filter(|pixel| {
                let color = Color(**pixel);
                color.r() < 60 && color.g() < 60 && color.b() < 60
            })
            .count();
        assert!(dark > 0, "faltan short, medias y botines");
    }

    #[test]
    fn details_without_referee_keep_the_rest_of_the_presentation() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut full = Framebuffer::new(640, 360);
        draw_pitch_details(&mut full, &camera);
        let mut without = Framebuffer::new(640, 360);
        draw_pitch_details_without_referee(&mut without, &camera);
        assert!(full.pixels().contains(&REFEREE_CLASSIC_SHIRT.0));
        assert!(
            !without.pixels().contains(&REFEREE_CLASSIC_SHIRT.0),
            "el árbitro 2D debe quedar fuera cuando lo dibuja el partido en 3D"
        );
        // Banderines y banco siguen presentes.
        assert!(without.pixels().contains(&CORNER_FLAG_POLE_COLOR.0));
        assert!(without.pixels().contains(&DUGOUT_BENCH.0));
    }

    #[test]
    fn details_without_flags_leave_the_corner_flag_to_the_3d_mesh() {
        // Partido y repetición dibujan el banderín como malla 3D: la variante
        // que usan no debe pintar además el banderín 2D (sería doble).
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut with_flags = Framebuffer::new(640, 360);
        draw_pitch_details_without_referee(&mut with_flags, &camera);
        let mut without = Framebuffer::new(640, 360);
        draw_pitch_details_without_referee_or_flags_at(&mut without, &camera, 0.0);
        assert!(with_flags.pixels().contains(&CORNER_FLAG_CLOTH_COLOR.0));
        assert!(
            !without.pixels().contains(&CORNER_FLAG_CLOTH_COLOR.0),
            "el banderín 2D se dibuja además del 3D"
        );
        // El resto de la presentación (banco, periferia) sigue en su lugar.
        assert!(without.pixels().contains(&DUGOUT_BENCH.0));
    }

    #[test]
    fn the_referee_2d_wears_the_shirt_it_is_given() {
        // La figura 2D de respaldo no tiene paleta propia: viste el color que
        // le pasa el llamador (en el partido, el que resolvió el motor).
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let position = Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5 - 5.0);
        let facing = Vec2::new(1.0, 0.0);
        for shirt in [
            Color::rgb(18, 18, 22),    // negro
            Color::rgb(240, 240, 244), // blanco
            Color::rgb(40, 208, 220),  // cian
            Color::rgb(232, 64, 160),  // magenta
        ] {
            let mut fb = Framebuffer::new(640, 360);
            draw_referee_look(&mut fb, &camera, RefereeLook::new(position, facing, shirt));
            assert!(
                fb.pixels().contains(&shirt.0),
                "la camiseta {} no aparece en la figura 2D",
                shirt.to_hex()
            );
        }
        // Y el árbitro de presentación conserva la clásica.
        assert_eq!(RefereeLook::presentation().shirt, REFEREE_CLASSIC_SHIRT);
    }

    #[test]
    fn wet_pitch_style_changes_pixels_and_tiny_framebuffers() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut dry = Framebuffer::new(320, 180);
        let mut wet = Framebuffer::new(320, 180);
        draw_pitch_field(&mut dry, &camera);
        draw_pitch_field_styled(&mut wet, &camera, &SurfaceStyle::wet(1.0));
        assert_ne!(
            dry.pixels(),
            wet.pixels(),
            "la humedad debe cambiar la cancha"
        );
        // Mojado determinista.
        let mut again = Framebuffer::new(320, 180);
        draw_pitch_field_styled(&mut again, &camera, &SurfaceStyle::wet(1.0));
        assert_eq!(wet.pixels(), again.pixels());
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8)] {
            let mut fb = Framebuffer::new(w, h);
            draw_pitch_styled(&mut fb, &camera, &SurfaceStyle::wet(1.0));
        }
    }

    #[test]
    fn set_piece_cameras_frame_the_action() {
        let vp = (1280u32, 720u32);
        let focus = Vec2::new(30.0, 24.0);
        for kind in SetPieceKind::ALL {
            let camera = Camera::set_piece(focus, kind);
            // El objetivo siempre queda en el centro de la pantalla.
            let target = camera.target;
            let p = camera
                .project_point(target, vp)
                .expect("el objetivo debe ser visible");
            assert!((p.x - 640.0).abs() < 1.0, "{kind:?} x = {}", p.x);
            assert!((p.y - 360.0).abs() < 1.0, "{kind:?} y = {}", p.y);
            // El foco está en cuadro y más grande que en la transmisión.
            assert!(camera.project(focus, vp).is_some(), "{kind:?}");
            let broadcast = Camera::broadcast(focus).project(focus, vp).unwrap();
            let close = camera.project(focus, vp).unwrap();
            assert!(close.scale > broadcast.scale, "{kind:?} debería acercar");
            assert!(!kind.label().is_empty());
        }
    }

    #[test]
    fn set_piece_cameras_keep_ball_goal_and_targets_in_frame() {
        let vp = vp();
        let cases = [
            (SetPieceKind::ThrowIn, Vec2::new(85.0, 5.0)),
            (SetPieceKind::ThrowIn, Vec2::new(20.0, 63.0)),
            (SetPieceKind::FreeKick, Vec2::new(72.0, 26.0)),
            (SetPieceKind::FreeKick, Vec2::new(30.0, 40.0)),
            (SetPieceKind::Corner, Vec2::new(105.0, 0.0)),
            (SetPieceKind::Corner, Vec2::new(0.0, 68.0)),
            (SetPieceKind::GoalKick, Vec2::new(5.5, 34.0)),
            (SetPieceKind::Penalty, Vec2::new(94.0, 34.0)),
        ];
        for (kind, focus) in cases {
            let goal = Vec2::new(
                if focus.x < PITCH_LENGTH * 0.5 {
                    0.0
                } else {
                    PITCH_LENGTH
                },
                PITCH_WIDTH * 0.5,
            );
            // Destinos típicos: compañeros en el área.
            let toward_field = if goal.x >= PITCH_LENGTH * 0.5 {
                -1.0
            } else {
                1.0
            };
            let targets = [
                Vec2::new(goal.x + toward_field * 9.0, PITCH_WIDTH * 0.5 - 6.0),
                Vec2::new(goal.x + toward_field * 9.0, PITCH_WIDTH * 0.5 + 6.0),
            ];
            let camera = Camera::set_piece_action(focus, kind, goal, &targets);
            let assert_visible = |label: &str, point: Vec3| {
                let p = camera
                    .project_point(point, vp)
                    .unwrap_or_else(|| panic!("{kind:?}: {label} {point:?} queda fuera de cámara"));
                assert!(
                    p.x >= 0.0 && p.x <= vp.0 as f32 && p.y >= 0.0 && p.y <= vp.1 as f32,
                    "{kind:?}: {label} fuera de la pantalla: {p:?}"
                );
                // El panel de UI ocupa el pie: nada de lo apuntado va ahí.
                assert!(
                    p.y <= vp.1 as f32 * 0.72 + 1.0,
                    "{kind:?}: {label} cae bajo el panel: y = {}",
                    p.y
                );
            };
            assert_visible("balón", Vec3::new(focus.x, focus.y, 0.0));
            for target in targets {
                assert_visible("destino", Vec3::new(target.x, target.y, 0.0));
            }
            // Arco completo en las jugadas que lo atacan de cerca.
            if matches!(
                kind,
                SetPieceKind::FreeKick | SetPieceKind::Corner | SetPieceKind::Penalty
            ) || (kind == SetPieceKind::ThrowIn && focus.distance(goal) < 50.0)
            {
                for point in goal_mouth_points(goal, PitchGeometry::STANDARD) {
                    assert_visible("arco", point);
                }
            }
        }
        // Foco fuera de la cancha y destino no finito: se acota, no rompe.
        let odd = Camera::set_piece_action(
            Vec2::new(-500.0, 900.0),
            SetPieceKind::Corner,
            Vec2::new(0.0, 34.0),
            &[Vec2::new(f32::NAN, 0.0)],
        );
        assert!(odd.fov_y.is_finite() && odd.eye.is_finite());
    }

    #[test]
    fn set_piece_blend_hits_both_ends() {
        let focus = Vec2::new(80.0, 40.0);
        let broadcast = Camera::broadcast(focus);
        for kind in SetPieceKind::ALL {
            assert_eq!(Camera::set_piece_blend(focus, kind, 0.0), broadcast);
            assert_eq!(
                Camera::set_piece_blend(focus, kind, 1.0),
                Camera::set_piece(focus, kind)
            );
            // Un t no finito se trata como 0 y no rompe.
            assert_eq!(Camera::set_piece_blend(focus, kind, f32::NAN), broadcast);
        }
        // Foco fuera de la cancha: se acota, sin pánico.
        let _ = Camera::set_piece(Vec2::new(-500.0, 900.0), SetPieceKind::Corner);
    }

    #[test]
    fn camera_zoom_and_lerp_are_bounded() {
        let focus = Vec2::new(52.5, 34.0);
        let base = Camera::broadcast(focus);
        let vp = (640u32, 360u32);
        let base_scale = base.project(focus, vp).unwrap().scale;
        assert!(base.zoomed(2.0).project(focus, vp).unwrap().scale > base_scale);
        assert!(base.zoomed(0.5).project(focus, vp).unwrap().scale < base_scale);
        for factor in [f32::NAN, f32::INFINITY, -3.0, 1.0e9] {
            let z = base.zoomed(factor);
            assert!(z.fov_y >= 0.05 && z.fov_y <= 3.0);
        }
        assert_eq!(base.lerp(&base.zoomed(2.0), 0.0), base);
        assert_eq!(base.lerp(&base.zoomed(2.0), 1.0), base.zoomed(2.0));
        assert_eq!(base.lerp(&base.zoomed(2.0), f32::NAN), base);
    }

    #[test]
    fn net_reaction_oscillates_and_decays() {
        let rest = NetReaction::REST;
        assert_eq!(rest.displacement(), 0.0);
        assert!(rest.is_resting());
        let hit = NetReaction::new(1.0, 0.1);
        assert!(hit.displacement().abs() > 0.1);
        // Se apaga con el tiempo.
        assert!(NetReaction::new(1.0, 2.0).displacement().abs() < hit.displacement().abs());
        // Clamp y valores no finitos.
        assert_eq!(NetReaction::new(5.0, -3.0).impulse, 1.0);
        assert_eq!(NetReaction::new(5.0, -3.0).age, 0.0);
        assert_eq!(NetReaction::new(f32::NAN, f32::NAN).displacement(), 0.0);
    }

    #[test]
    fn reacting_net_matches_base_at_rest_and_moves_on_goal() {
        let pitch = PitchGeometry::STANDARD;
        for (line_x, inward) in [(0.0f32, 1.0f32), (PITCH_LENGTH, -1.0)] {
            let base = goal_net_segments(pitch, line_x, inward);
            assert_eq!(
                goal_net_segments_reacting(pitch, line_x, inward, NetReaction::REST),
                base
            );
            let moved =
                goal_net_segments_reacting(pitch, line_x, inward, NetReaction::new(1.0, 0.1));
            assert_eq!(moved.len(), base.len());
            assert_ne!(moved, base, "el gol debe mover la malla");
            assert_eq!(
                moved,
                goal_net_segments_reacting(pitch, line_x, inward, NetReaction::new(1.0, 0.1)),
                "debe ser determinista"
            );
        }
    }

    #[test]
    fn draw_goal_reacting_paints_and_handles_tiny_framebuffers() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut fb = Framebuffer::new(640, 360);
        let reaction = NetReaction::new(1.0, 0.12);
        draw_goal_reacting(&mut fb, &camera, 0.0, 1.0, Color::WHITE, 1, reaction);
        let painted = fb.pixels().iter().filter(|pixel| **pixel != 0).count();
        assert!(painted > 100, "el arco reaccionante debe pintar: {painted}");
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17)] {
            let mut fb = Framebuffer::new(w, h);
            draw_goal_reacting(&mut fb, &camera, 0.0, 1.0, Color::WHITE, 1, reaction);
            draw_goal_reacting(
                &mut fb,
                &camera,
                PITCH_LENGTH,
                -1.0,
                Color::WHITE,
                1,
                NetReaction::new(f32::NAN, f32::INFINITY),
            );
        }
    }

    #[test]
    fn match_minute_formats_stoppage() {
        let clock = rb_core::time::HalfClock::STANDARD;
        // El reloj recibe segundos de la mitad actual: la base la pone la mitad.
        assert_eq!(format_match_minute(0, 1, clock), "0'");
        assert_eq!(format_match_minute(22 * 60, 2, clock), "67'");
        assert_eq!(format_match_minute(45 * 60, 1, clock), "45'");
        assert_eq!(format_match_minute(45 * 60 + 30, 1, clock), "45+1'");
        assert_eq!(format_match_minute(46 * 60 + 30, 1, clock), "45+2'");
        assert_eq!(format_match_minute(45 * 60 + 95, 2, clock), "90+2'");
        assert_eq!(format_match_minute(10 * 60, 3, clock), "100'");
        assert_eq!(format_match_minute(15 * 60 + 95, 3, clock), "105+2'");
        assert_eq!(format_match_minute(15 * 60 + 60, 4, clock), "120+1'");
        assert_eq!(clock.start(2), 45.0 * 60.0);
        assert_eq!(clock.end(2), 90.0 * 60.0);
        // El reloj de la transmisión va con minutos y segundos, y el descuento
        // sigue corriendo (45:30, 46:35) en vez de pasar a 45+1'.
        assert_eq!(format_match_clock(0, 1, clock), "0:00");
        assert_eq!(format_match_clock(12, 1, clock), "0:12");
        assert_eq!(format_match_clock(40 * 60 + 12, 1, clock), "40:12");
        assert_eq!(format_match_clock(22 * 60 + 5, 2, clock), "67:05");
        assert_eq!(format_match_clock(45 * 60 + 30, 1, clock), "45:30");
        assert_eq!(format_match_clock(45 * 60 + 95, 1, clock), "46:35");
        assert_eq!(format_match_clock(15 * 60 + 95, 3, clock), "106:35");
        assert!((half_progress(0, 2, clock) - 0.0).abs() < 1e-5);
        assert!((half_progress(22 * 60 + 30, 2, clock) - 0.5).abs() < 1e-3);
        assert_eq!(half_progress(1_000_000, 2, clock), 1.0);

        // Mitades cortas: el segundo tiempo arranca en 5' (o 10'), no en 45', y
        // la barra de progreso se mide contra la mitad efectiva.
        for half_minutes in [5u32, 10] {
            let short = rb_core::time::HalfClock::new(half_minutes as f32 * 60.0, 15.0 * 60.0);
            assert_eq!(format_match_minute(0, 1, short), "0'");
            assert_eq!(format_match_minute(0, 2, short), format!("{half_minutes}'"));
            assert_eq!(
                format_match_minute(half_minutes * 60, 1, short),
                format!("{half_minutes}'")
            );
            assert_eq!(
                format_match_minute(half_minutes * 60 + 30, 1, short),
                format!("{half_minutes}+1'")
            );
            assert_eq!(
                format_match_minute(half_minutes * 60 + 61, 2, short),
                format!("{}+2'", half_minutes * 2)
            );
            assert!((half_progress(half_minutes * 30, 2, short) - 0.5).abs() < 1e-3);
        }
    }

    #[test]
    fn half_labels_and_clock_are_coherent_at_every_boundary() {
        assert_eq!(half_label(1), "1T");
        assert_eq!(half_label(2), "2T");
        assert_eq!(half_label(3), "ET1");
        assert_eq!(half_label(4), "ET2");
        // Valores fuera de rango se recortan en vez de inventar una 5.ª parte.
        assert_eq!(half_label(0), "1T");
        assert_eq!(half_label(9), "ET2");
        // Cada mitad arranca en su base del reloj y el descuento se marca con +.
        let clock = rb_core::time::HalfClock::STANDARD;
        for half in 1..=4u8 {
            let base = (clock.start(half) / 60.0) as u32;
            assert_eq!(
                format_match_minute(0, half, clock),
                format!("{base}'"),
                "inicio de la mitad {half}"
            );
            let regulation = clock.regulation(half) as u32;
            assert_eq!(
                format_match_minute(regulation, half, clock),
                format!("{}'", base + regulation / 60),
                "fin reglamentario de la mitad {half}"
            );
            assert_eq!(
                format_match_minute(regulation + 30, half, clock),
                format!("{}+1'", base + regulation / 60),
                "descuento de la mitad {half}"
            );
            assert_eq!(
                format_match_minute(regulation + 61, half, clock),
                format!("{}+2'", base + regulation / 60),
                "segundo minuto de descuento de la mitad {half}"
            );
        }
    }

    #[test]
    fn crest_and_oriented_radar_paint() {
        let mut fb = Framebuffer::new(64, 64);
        draw_crest(&mut fb, 10, 10, 16, Color::RED);
        assert!(fb.pixels().contains(&Color::RED.0));
        // Tamaño mínimo y fuera de pantalla: sin pánico.
        draw_crest(&mut fb, -20, -20, 1, Color::BLUE);
        draw_crest(&mut fb, 60, 60, 32, Color::GREEN);

        let rect = (0, 0, 210, 136);
        let near = radar_point_oriented(Vec2::new(52.5, 0.0), rect, PitchGeometry::STANDARD);
        let far = radar_point_oriented(
            Vec2::new(52.5, PITCH_WIDTH),
            rect,
            PitchGeometry::STANDARD,
        );
        assert!(near.1 > far.1, "la banda cercana debe quedar abajo");
        assert_eq!(near.0, far.0);

        let players = [PlayerSprite::new(Vec2::new(30.0, 20.0), 8, Color::RED)
            .with_facing(Vec2::new(1.0, 0.0))];
        let mut radar = Framebuffer::new(240, 160);
        draw_radar(
            &mut radar,
            (0, 0, 220, 140),
            &players,
            Some(Vec2::new(80.0, 50.0)),
            -1,
            PitchGeometry::STANDARD,
        );
        assert!(radar.pixels().contains(&Color::RED.0));
        assert!(radar.pixels().contains(&Color::WHITE.0));
    }

    #[test]
    fn hud_handles_tiny_framebuffers_and_all_halves() {
        let players = [PlayerSprite::new(Vec2::new(20.0, 20.0), 9, Color::BLUE)];
        for (w, h) in [(1, 1), (2, 2), (3, 5), (8, 8), (33, 17), (320, 180)] {
            for half in 1..=4u8 {
                let mut hud = HudState::new("Local", "Visitante");
                hud.half = half;
                hud.clock_seconds = 46 * 60;
                hud.stoppage_seconds = 180;
                hud.attack_direction = -1;
                let mut fb = Framebuffer::new(w, h);
                draw_hud(&mut fb, &hud, &players, Some(Vec2::new(10.0, 10.0)));
            }
        }
    }

    #[test]
    fn reacting_net_opens_in_three_axes_and_decays() {
        let pitch = PitchGeometry::STANDARD;
        let base = goal_net_segments(pitch, 0.0, 1.0);
        let hit = goal_net_segments_reacting(pitch, 0.0, 1.0, NetReaction::new(1.0, 0.10));
        assert_eq!(base.len(), hit.len());
        let (mut moved_x, mut moved_y, mut moved_z) = (0, 0, 0);
        for (rest, moved) in base.iter().zip(hit.iter()) {
            for (a, b) in [(rest.0, moved.0), (rest.1, moved.1)] {
                if (a.x - b.x).abs() > 1e-4 {
                    moved_x += 1;
                }
                if (a.y - b.y).abs() > 1e-4 {
                    moved_y += 1;
                }
                if (a.z - b.z).abs() > 1e-4 {
                    moved_z += 1;
                }
            }
        }
        assert!(moved_x > 0, "la red debe empujarse hacia atrás");
        assert!(moved_y > 0, "la red debe abrirse a los costados");
        assert!(moved_z > 0, "la red debe ondular en altura");

        // Determinista y con la deformación apagándose con el tiempo.
        assert_eq!(
            hit,
            goal_net_segments_reacting(pitch, 0.0, 1.0, NetReaction::new(1.0, 0.10))
        );
        let deformation = |segments: &[(Vec3, Vec3)]| {
            segments
                .iter()
                .map(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs())
                .sum::<f32>()
        };
        let later = goal_net_segments_reacting(pitch, 0.0, 1.0, NetReaction::new(1.0, 2.0));
        assert!(
            deformation(&later) < deformation(&hit),
            "la red debe aquietarse con el tiempo"
        );
    }

    #[test]
    fn wet_pitch_is_deterministic_and_bounded() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let render = |surface: &SurfaceStyle| {
            let mut fb = Framebuffer::new(640, 360);
            draw_pitch_field_styled(&mut fb, &camera, surface);
            fb.pixels().to_vec()
        };
        let dry = render(&SurfaceStyle::default());
        let wet = render(&SurfaceStyle::wet(0.9));
        assert_ne!(dry, wet, "la lluvia debe cambiar el cuadro");
        assert_eq!(wet, render(&SurfaceStyle::wet(0.9)), "determinista");
        let changed = dry.iter().zip(&wet).filter(|(a, b)| a != b).count();
        assert!(changed > 100, "la lluvia debe verse: {changed} px");
        assert!(
            changed < dry.len() / 2,
            "la lluvia no puede repintar todo: {changed} px"
        );
    }

    #[test]
    fn pitch_cost_stays_bounded() {
        let camera = Camera::broadcast(Vec2::new(PITCH_LENGTH * 0.5, PITCH_WIDTH * 0.5));
        let mut fb = Framebuffer::new(1280, 720);
        let start = std::time::Instant::now();
        for frame in 0..3 {
            draw_pitch_field_styled(&mut fb, &camera, &SurfaceStyle::wet(frame as f32 * 0.4));
        }
        let elapsed = start.elapsed();
        assert!(
            elapsed.as_millis() < 750,
            "la cancha se volvió demasiado cara: {elapsed:?}"
        );
    }
}
