//! Rasterizador 3D por software: mallas, z-buffer, culling e iluminación.
//!
//! Es la base del render 3D de Rustball sobre el mismo framebuffer 2D que ya
//! usa el juego. Cada triángulo se recorta contra el plano cercano en espacio
//! de cámara, se proyecta con la [`Camera`] de perspectiva existente, se
//! descartan las caras traseras y se escribe por píxel sólo si pasa el test de
//! profundidad del [`DepthBuffer`].
//!
//! El recorte (Sutherland-Hodgman) convierte un triángulo que cruza el plano
//! cercano en un polígono convexo que después se rasteriza como abanico de
//! triángulos: una cara parcialmente detrás de la cámara ya no desaparece.
//!
//! El sombreado usa normales por vértice suavizadas (con preservación de
//! aristas vivas) e interpolación de color perspectiva-correcta: una esfera se
//! ve redondeada en vez de facetada, mientras que un cubo conserva sus caras
//! planas. Además del ambiente + luz direccional hay un brillo especular suave
//! (Blinn-Phong) que da volumen a balón, cabezas y camisetas.

use crate::color::Color;
use crate::framebuffer::Framebuffer;
use crate::pitch::{Camera, Vec3};

// ---------------------------------------------------------------------------
// Utilidades vectoriales locales
// ---------------------------------------------------------------------------

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(a.x - b.x, a.y - b.y, a.z - b.z)
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    Vec3::new(
        a.y * b.z - a.z * b.y,
        a.z * b.x - a.x * b.z,
        a.x * b.y - a.y * b.x,
    )
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a.x * b.x + a.y * b.y + a.z * b.z
}

fn normalize(v: Vec3) -> Vec3 {
    let len = dot(v, v).sqrt();
    if len > 1e-6 {
        Vec3::new(v.x / len, v.y / len, v.z / len)
    } else {
        Vec3::new(0.0, 0.0, 1.0)
    }
}

fn finite(v: Vec3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

/// Coseno del ángulo de pliegue a partir del cual se abandona el sombreado
/// suave: si la normal promedio de un vértice se aleja más de ~40° de la
/// normal de la cara, esa esquina conserva el sombreado plano. Es lo que
/// mantiene las aristas vivas de un cubo y las tapas de un cilindro.
const CREASE_COS: f32 = 0.766;

/// Fuerza del brillo especular suave (0 = sin brillo).
const SPECULAR_STRENGTH: f32 = 0.20;

/// Exponente del brillo especular: más alto = más concentrado.
const SPECULAR_SHININESS: f32 = 22.0;

/// Fuerza del aro de luz en el borde de la silueta (rim light).
const RIM_STRENGTH: f32 = 0.10;

/// Área proyectada (píxeles²) por debajo de la cual el brillo especular y el
/// aro de silueta no se notan: un triángulo de pocos píxeles no paga el
/// `powf`/`powi` por esquina. Es el presupuesto de píxeles del sombreado.
const SPECULAR_MIN_AREA: f32 = 48.0;

/// Área proyectada (píxeles²) por debajo de la cual se usa sombreado plano con
/// la normal de la cara: en triángulos de un par de píxeles el degradado de
/// Gouraud no se distingue y el rasterizador puede tomar su camino rápido.
const FLAT_MIN_AREA: f32 = 10.0;

/// Lo que comparten las tres esquinas de un triángulo para sombrear: luz,
/// vista y semivector ya normalizados una sola vez.
#[derive(Clone, Copy)]
pub(crate) struct ShadingContext {
    pub(crate) light: Vec3,
    pub(crate) view: Vec3,
    pub(crate) half: Vec3,
    /// El triángulo ocupa lo suficiente como para pagar el especular.
    pub(crate) detail: bool,
}

/// Color sombreado de una esquina, con los vectores del contexto ya listos.
///
/// Hace la misma cuenta que [`Lighting::shade_with_specular`] pero sin volver a
/// normalizar en cada esquina: normal de vértice y de cara ya son unitarias y
/// la luz, la vista y el semivector vienen del [`ShadingContext`].
#[inline]
pub(crate) fn shade_corner(
    vertex_normal: Vec3,
    face_normal: Vec3,
    context: &ShadingContext,
    lighting: &Lighting,
    base: Color,
    fog: f32,
) -> [f32; 3] {
    let normal = if dot(vertex_normal, face_normal) >= CREASE_COS {
        vertex_normal
    } else {
        face_normal
    };
    let lambert = dot(normal, context.light).max(0.0);
    let up = (normal.z * 0.5 + 0.5).clamp(0.0, 1.0);
    let ambient = lighting.ambient.clamp(0.0, 1.0) * (0.82 + 0.36 * up);
    let intensity = (ambient + lighting.diffuse.clamp(0.0, 2.0) * lambert).clamp(0.0, 1.6);
    let mut shaded = base.shade(intensity);
    if context.detail {
        let specular =
            dot(normal, context.half).max(0.0).powf(SPECULAR_SHININESS) * SPECULAR_STRENGTH;
        let rim = (1.0 - dot(normal, context.view).abs()).clamp(0.0, 1.0).powi(3) * RIM_STRENGTH;
        let boost = (specular + rim) * 255.0;
        if boost > 0.5 {
            let channel = |v: u8| (v as f32 + boost).clamp(0.0, 255.0) as u8;
            shaded = Color::rgb(channel(shaded.r()), channel(shaded.g()), channel(shaded.b()));
        }
    }
    let shaded = shaded.lerp(lighting.fog_color, fog);
    [shaded.r() as f32, shaded.g() as f32, shaded.b() as f32]
}

/// Interpola un color en coma flotante (canales 0..255).
fn lerp_rgb(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Convierte canales 0..255 a un [`Color`], acotando y neutralizando NaN.
fn color_from_rgb(rgb: [f32; 3]) -> Color {
    let channel = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 255.0) as u8
        } else {
            0
        }
    };
    Color::rgb(channel(rgb[0]), channel(rgb[1]), channel(rgb[2]))
}

/// Normales por vértice: promedio ponderado por área de las caras que tocan
/// cada vértice. La arista viva se decide después, cara por cara, comparando
/// cada normal promediada contra la normal de la cara.
///
/// La comparten el rasterizador por software y el camino GPU para que ambos
/// sombreen igual.
pub(crate) fn smooth_vertex_normals(mesh: &Mesh3) -> Vec<Vec3> {
    let mut accum = vec![Vec3::new(0.0, 0.0, 0.0); mesh.vertices.len()];
    for triangle in &mesh.triangles {
        let (Some(a), Some(b), Some(c)) = (
            mesh.vertices.get(triangle[0] as usize),
            mesh.vertices.get(triangle[1] as usize),
            mesh.vertices.get(triangle[2] as usize),
        ) else {
            continue;
        };
        // Sin normalizar: el largo del producto cruzado es 2·área y las caras
        // grandes pesan más en el promedio.
        let normal = cross(sub(*b, *a), sub(*c, *a));
        if !finite(normal) {
            continue;
        }
        accum[triangle[0] as usize] = accum[triangle[0] as usize] + normal;
        accum[triangle[1] as usize] = accum[triangle[1] as usize] + normal;
        accum[triangle[2] as usize] = accum[triangle[2] as usize] + normal;
    }
    accum.into_iter().map(normalize).collect()
}

/// Rota una normal por el `yaw` de una [`Transform3`] rígida con el seno y
/// coseno del giro ya calculados: el rasterizador lo reusa para todos los
/// vértices de una malla.
pub(crate) fn rotate_normal_with(normal: Vec3, sin: f32, cos: f32) -> Vec3 {
    Vec3::new(
        normal.x * cos - normal.y * sin,
        normal.x * sin + normal.y * cos,
        normal.z,
    )
}

// ---------------------------------------------------------------------------
// Mallas
// ---------------------------------------------------------------------------

/// Malla indexada de triángulos con un color por triángulo.
///
/// Las normales suavizadas por vértice que necesita el sombreado se calculan
/// la primera vez que se dibuja y quedan guardadas junto a la malla, así una
/// malla reutilizada (jugador cacheado, arco, red) no vuelve a pagar ese
/// cálculo. La caché es interna y no participa de la igualdad: dos mallas con
/// la misma geometría y colores son iguales aunque una ya se haya dibujado.
#[derive(Debug, Clone, Default)]
pub struct Mesh3 {
    pub vertices: Vec<Vec3>,
    /// Índices de vértices (en sentido antihorario visto desde afuera).
    pub triangles: Vec<[u32; 3]>,
    /// Color de cada triángulo (mismo largo que `triangles`).
    pub colors: Vec<Color>,
    /// Normales por vértice cacheadas (ver [`Mesh3::vertex_normals`]).
    normals: std::sync::OnceLock<Vec<Vec3>>,
}

impl PartialEq for Mesh3 {
    /// Compara sólo la geometría y los colores: la caché de normales es un
    /// detalle de rendimiento, no parte del valor de la malla.
    fn eq(&self, other: &Self) -> bool {
        self.vertices == other.vertices
            && self.triangles == other.triangles
            && self.colors == other.colors
    }
}

impl Mesh3 {
    pub fn triangle_count(&self) -> usize {
        self.triangles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.triangles.is_empty()
    }

    /// Todos los índices apuntan a vértices existentes y hay color por cara.
    pub fn is_valid(&self) -> bool {
        self.colors.len() == self.triangles.len()
            && self
                .triangles
                .iter()
                .flatten()
                .all(|index| (*index as usize) < self.vertices.len())
            && self.vertices.iter().all(|v| finite(*v))
    }

    /// Vacía la malla conservando la memoria reservada, para rearmarla en el
    /// mismo buffer (una figura por cuadro) sin volver a reservar.
    ///
    /// Descarta también la caché de normales: la geometría anterior ya no
    /// existe.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.triangles.clear();
        self.colors.clear();
        self.normals.take();
    }

    /// Normales por vértice (promedio ponderado por área), calculadas una sola
    /// vez por malla y guardadas junto a ella.
    pub fn vertex_normals(&self) -> &[Vec3] {
        self.normals.get_or_init(|| smooth_vertex_normals(self))
    }

    /// Descarta la caché de normales (la geometría cambió).
    fn invalidate_normals(&mut self) {
        self.normals.take();
    }

    fn push_quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, color: Color) {
        let base = self.vertices.len() as u32;
        self.vertices.extend([a, b, c, d]);
        self.triangles.push([base, base + 1, base + 2]);
        self.triangles.push([base, base + 2, base + 3]);
        self.colors.push(color);
        self.colors.push(color);
    }

    fn push_triangle(&mut self, a: Vec3, b: Vec3, c: Vec3, color: Color) {
        let base = self.vertices.len() as u32;
        self.vertices.extend([a, b, c]);
        self.triangles.push([base, base + 1, base + 2]);
        self.colors.push(color);
    }

    /// Caja centrada en el origen.
    pub fn cuboid(size: Vec3, color: Color) -> Mesh3 {
        let (hx, hy, hz) = (size.x * 0.5, size.y * 0.5, size.z * 0.5);
        let mut mesh = Mesh3::default();
        let top = color.shade(1.15);
        let bottom = color.shade(0.7);
        // Caras: +x, -x, +y, -y, +z (arriba), -z (abajo).
        mesh.push_quad(
            Vec3::new(hx, -hy, -hz),
            Vec3::new(hx, hy, -hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(hx, -hy, hz),
            color,
        );
        mesh.push_quad(
            Vec3::new(-hx, -hy, hz),
            Vec3::new(-hx, hy, hz),
            Vec3::new(-hx, hy, -hz),
            Vec3::new(-hx, -hy, -hz),
            color.shade(0.9),
        );
        mesh.push_quad(
            Vec3::new(-hx, hy, -hz),
            Vec3::new(-hx, hy, hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(hx, hy, -hz),
            top,
        );
        mesh.push_quad(
            Vec3::new(-hx, -hy, hz),
            Vec3::new(-hx, -hy, -hz),
            Vec3::new(hx, -hy, -hz),
            Vec3::new(hx, -hy, hz),
            bottom,
        );
        mesh.push_quad(
            Vec3::new(-hx, -hy, hz),
            Vec3::new(hx, -hy, hz),
            Vec3::new(hx, hy, hz),
            Vec3::new(-hx, hy, hz),
            color.shade(1.05),
        );
        mesh.push_quad(
            Vec3::new(hx, -hy, -hz),
            Vec3::new(-hx, -hy, -hz),
            Vec3::new(-hx, hy, -hz),
            Vec3::new(hx, hy, -hz),
            color.shade(0.8),
        );
        mesh
    }

    /// Esfera UV de bajo polígono.
    pub fn sphere(radius: f32, rings: usize, segments: usize, color: Color) -> Mesh3 {
        let rings = rings.max(2);
        let segments = segments.max(3);
        let mut mesh = Mesh3::default();
        for ring in 0..=rings {
            let phi = std::f32::consts::PI * ring as f32 / rings as f32;
            for segment in 0..=segments {
                let theta = std::f32::consts::TAU * segment as f32 / segments as f32;
                mesh.vertices.push(Vec3::new(
                    radius * phi.sin() * theta.cos(),
                    radius * phi.sin() * theta.sin(),
                    radius * phi.cos(),
                ));
            }
        }
        let row = (segments + 1) as u32;
        for ring in 0..rings as u32 {
            for segment in 0..segments as u32 {
                let a = ring * row + segment;
                let b = a + row;
                mesh.triangles.push([a, b, a + 1]);
                mesh.triangles.push([a + 1, b, b + 1]);
                mesh.colors.push(color);
                mesh.colors.push(color.shade(0.95));
            }
        }
        mesh
    }

    /// Cilindro apoyado sobre el eje Z, centrado en el origen.
    pub fn cylinder(radius: f32, height: f32, segments: usize, color: Color) -> Mesh3 {
        let segments = segments.max(3);
        let half = height * 0.5;
        let mut mesh = Mesh3::default();
        for segment in 0..segments {
            let a = std::f32::consts::TAU * segment as f32 / segments as f32;
            let b = std::f32::consts::TAU * (segment + 1) as f32 / segments as f32;
            let (xa, ya) = (radius * a.cos(), radius * a.sin());
            let (xb, yb) = (radius * b.cos(), radius * b.sin());
            // Lado.
            mesh.push_quad(
                Vec3::new(xa, ya, -half),
                Vec3::new(xb, yb, -half),
                Vec3::new(xb, yb, half),
                Vec3::new(xa, ya, half),
                color,
            );
            // Tapas.
            mesh.push_quad(
                Vec3::new(0.0, 0.0, half),
                Vec3::new(xa, ya, half),
                Vec3::new(xb, yb, half),
                Vec3::new(xb, yb, half),
                color.shade(1.15),
            );
            mesh.push_quad(
                Vec3::new(0.0, 0.0, -half),
                Vec3::new(xb, yb, -half),
                Vec3::new(xa, ya, -half),
                Vec3::new(xa, ya, -half),
                color.shade(0.7),
            );
        }
        mesh
    }

    /// Tubo cónico entre dos puntos arbitrarios: cilindro orientado desde
    /// `from` hasta `to` con radio propio en cada extremo y tapas cerradas.
    ///
    /// Es la primitiva de los miembros del jugador (brazos, piernas, cuello):
    /// a diferencia de [`Mesh3::cylinder`], el eje puede ser cualquier
    /// dirección, así que un brazo inclinado se dibuja como un tubo continuo y
    /// no como una cadena de cajas. Los vértices del lado se comparten entre
    /// caras vecinas para que el sombreado suave del rasterizador redondee el
    /// miembro.
    pub fn tube(
        from: Vec3,
        to: Vec3,
        radius_from: f32,
        radius_to: f32,
        segments: usize,
        color: Color,
    ) -> Mesh3 {
        let segments = segments.max(3);
        let axis = to - from;
        let length = axis.length();
        if !length.is_finite() || length < 1e-5 {
            return Mesh3::default();
        }
        let radius_from = radius_from.max(0.0);
        let radius_to = radius_to.max(0.0);
        if radius_from <= 1e-5 && radius_to <= 1e-5 {
            return Mesh3::default();
        }
        let w = axis * (1.0 / length);
        // Base ortonormal del plano de la sección, estable para cualquier eje.
        let helper = if w.z.abs() < 0.9 {
            Vec3::new(0.0, 0.0, 1.0)
        } else {
            Vec3::new(1.0, 0.0, 0.0)
        };
        let u = w.cross(helper).normalized_or(Vec3::new(1.0, 0.0, 0.0));
        let v = w.cross(u).normalized_or(Vec3::new(0.0, 1.0, 0.0));
        let ring_point = |center: Vec3, radius: f32, angle: f32| {
            center + u * (radius * angle.cos()) + v * (radius * angle.sin())
        };

        // Dos anillos de vértices compartidos (extremo inicial y final).
        let mut mesh = Mesh3::default();
        for ring in 0..=1 {
            let (center, radius) = if ring == 0 {
                (from, radius_from)
            } else {
                (to, radius_to)
            };
            for segment in 0..=segments {
                let angle = std::f32::consts::TAU * segment as f32 / segments as f32;
                mesh.vertices.push(ring_point(center, radius, angle));
            }
        }
        let row = (segments + 1) as u32;
        for segment in 0..segments as u32 {
            let a = segment;
            let b = a + row;
            // Orden (inicio, inicio+1, fin+1) / (inicio, fin+1, fin) deja la
            // normal hacia afuera (verificado por los tests de orientación).
            mesh.triangles.push([a, a + 1, b + 1]);
            mesh.triangles.push([a, b + 1, b]);
            mesh.colors.push(color);
            mesh.colors.push(color.shade(0.96));
        }
        // Tapas: abanico desde el centro de cada anillo.
        let cap = color.shade(1.12);
        for segment in 0..segments {
            let top_a = mesh.vertices[row as usize + segment];
            let top_b = mesh.vertices[row as usize + segment + 1];
            mesh.push_triangle(to, top_a, top_b, cap);
            let bottom_a = mesh.vertices[segment];
            let bottom_b = mesh.vertices[segment + 1];
            mesh.push_triangle(from, bottom_b, bottom_a, color.shade(0.72));
        }
        mesh
    }

    /// Junta otra malla, desplazándola.
    pub fn extend_translated(&mut self, other: &Mesh3, offset: Vec3) {
        self.invalidate_normals();
        let base = self.vertices.len() as u32;
        self.vertices.extend(
            other
                .vertices
                .iter()
                .map(|v| Vec3::new(v.x + offset.x, v.y + offset.y, v.z + offset.z)),
        );
        for (index, triangle) in other.triangles.iter().enumerate() {
            self.triangles
                .push([triangle[0] + base, triangle[1] + base, triangle[2] + base]);
            self.colors
                .push(other.colors.get(index).copied().unwrap_or(Color::WHITE));
        }
    }

    /// Junta otra malla tal cual, sin desplazarla.
    pub fn extend(&mut self, other: &Mesh3) {
        self.extend_translated(other, Vec3::new(0.0, 0.0, 0.0));
    }

    /// Devuelve la malla con sus vértices escalados por eje.
    ///
    /// Sirve para reusar primitivas (una esfera achatada es un casco de pelo,
    /// una estirada es un torso más ancho): los índices y colores no cambian.
    pub fn scaled(mut self, scale: Vec3) -> Mesh3 {
        self.invalidate_normals();
        for vertex in &mut self.vertices {
            vertex.x *= scale.x;
            vertex.y *= scale.y;
            vertex.z *= scale.z;
        }
        self
    }
}

// ---------------------------------------------------------------------------
// Z-buffer
// ---------------------------------------------------------------------------

/// Buffer de profundidad: por píxel guarda la distancia de la superficie más
/// cercana ya dibujada.
#[derive(Debug, Clone, PartialEq)]
pub struct DepthBuffer {
    width: usize,
    height: usize,
    data: Vec<f32>,
}

impl DepthBuffer {
    pub fn new(width: usize, height: usize) -> DepthBuffer {
        let width = width.max(1);
        let height = height.max(1);
        DepthBuffer {
            width,
            height,
            data: vec![f32::INFINITY; width * height],
        }
    }

    pub fn clear(&mut self) {
        self.data.fill(f32::INFINITY);
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn resize(&mut self, width: usize, height: usize) {
        let width = width.max(1);
        let height = height.max(1);
        if (width, height) != (self.width, self.height) {
            *self = DepthBuffer::new(width, height);
        }
    }

    pub fn get(&self, x: i32, y: i32) -> Option<f32> {
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return None;
        }
        Some(self.data[y as usize * self.width + x as usize])
    }

    /// Como el test de profundidad clásico pero sin comprobar límites: el
    /// rasterizador ya recortó el píxel contra el tamaño del framebuffer y del
    /// z-buffer. Es la ruta más caliente del render por software.
    #[inline]
    fn test_and_set_unchecked(&mut self, index: usize, depth: f32) -> bool {
        if !depth.is_finite() || depth <= 0.0 {
            return false;
        }
        if depth < self.data[index] {
            self.data[index] = depth;
            true
        } else {
            false
        }
    }

    /// Variante tolerante de [`DepthBuffer::test_and_set_unchecked`].
    #[inline]
    fn test_and_set_tolerant_unchecked(
        &mut self,
        index: usize,
        depth: f32,
        tolerance: f32,
    ) -> bool {
        if !depth.is_finite() || depth <= 0.0 {
            return false;
        }
        let stored = self.data[index];
        if depth <= stored * (1.0 + tolerance) {
            if depth < stored {
                self.data[index] = depth;
            }
            true
        } else {
            false
        }
    }
}

impl Default for DepthBuffer {
    fn default() -> Self {
        DepthBuffer::new(1, 1)
    }
}

// ---------------------------------------------------------------------------
// Transformación e iluminación
// ---------------------------------------------------------------------------

/// Transformación rígida simple: giro en Z, escala y traslación.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform3 {
    pub translation: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

impl Default for Transform3 {
    fn default() -> Self {
        Self::identity()
    }
}

impl Transform3 {
    pub fn identity() -> Transform3 {
        Transform3 {
            translation: Vec3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            scale: 1.0,
        }
    }

    pub fn new(translation: Vec3, yaw: f32, scale: f32) -> Transform3 {
        Transform3 {
            translation,
            yaw,
            scale: if scale.is_finite() { scale } else { 1.0 },
        }
    }

    pub fn at(translation: Vec3) -> Transform3 {
        Transform3::new(translation, 0.0, 1.0)
    }

    pub fn apply(&self, point: Vec3) -> Vec3 {
        let (sin, cos) = self.yaw.sin_cos();
        self.apply_with(point, sin, cos)
    }

    /// Igual que [`Transform3::apply`] con el seno y coseno del giro ya
    /// calculados: transformar cientos de vértices de una malla no necesita
    /// recalcularlos por vértice.
    pub(crate) fn apply_with(&self, point: Vec3, sin: f32, cos: f32) -> Vec3 {
        let scaled = Vec3::new(
            point.x * self.scale,
            point.y * self.scale,
            point.z * self.scale,
        );
        Vec3::new(
            scaled.x * cos - scaled.y * sin + self.translation.x,
            scaled.x * sin + scaled.y * cos + self.translation.y,
            scaled.z + self.translation.z,
        )
    }
}

/// Luz direccional con ambiente hemisférico para el sombreado.
///
/// El ambiente no es plano: las caras que miran al cielo reciben el azul del
/// techo de luces y las que miran al suelo se quedan con el rebote del césped.
/// El especular es Blinn-Phong con un aro de silueta, así las figuras ganan
/// volumen sin brillar como plástico.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lighting {
    /// Dirección desde donde viene la luz (se normaliza).
    pub direction: Vec3,
    pub ambient: f32,
    pub diffuse: f32,
    /// Color de la niebla por distancia (perspectiva aérea).
    pub fog_color: Color,
    /// Distancia a la que empieza a aparecer la niebla.
    pub fog_start: f32,
    /// Distancia a la que la niebla es total.
    pub fog_end: f32,
}

impl Default for Lighting {
    fn default() -> Self {
        Lighting {
            // Luz de estadio: viene de arriba y del lado de la tribuna, con un
            // leve sesgo hacia la cámara para que las figuras no queden a
            // contraluz.
            direction: Vec3::new(-0.30, -0.55, 1.0),
            ambient: 0.50,
            diffuse: 0.66,
            // Niebla azulada de estadio nocturno: separa a los jugadores
            // lejanos de la tribuna sin apagarlos.
            fog_color: Color::rgb(44, 60, 78),
            fog_start: 70.0,
            fog_end: 260.0,
        }
    }
}

impl Lighting {
    /// Intensidad (0..1) según la normal de la cara.
    ///
    /// Suma el ambiente hemisférico (más luz en las caras que miran arriba) y
    /// el difuso Lambert de la direccional.
    pub fn intensity(&self, normal: Vec3) -> f32 {
        let normal = normalize(normal);
        let light = normalize(self.direction);
        let lambert = dot(normal, light).max(0.0);
        // Hemisferio: 0 abajo, 0.5 de costado, 1 arriba. El promedio queda en el
        // ambiente nominal, sólo cambia el reparto.
        let up = (normal.z * 0.5 + 0.5).clamp(0.0, 1.0);
        let ambient = self.ambient.clamp(0.0, 1.0) * (0.82 + 0.36 * up);
        (ambient + self.diffuse.clamp(0.0, 2.0) * lambert).clamp(0.0, 1.6)
    }

    pub fn shade(&self, normal: Vec3, base: Color) -> Color {
        base.shade(self.intensity(normal))
    }

    /// Sombreado con brillo especular suave y aro de silueta.
    ///
    /// `view` es la dirección desde la superficie hacia la cámara. El especular
    /// se suma al color ya difuso en vez de reemplazarlo: un kit oscuro gana un
    /// reflejo tenue sin volverse blanco. Con `view` nulo se comporta como
    /// [`Lighting::shade`].
    pub fn shade_with_specular(&self, normal: Vec3, view: Vec3, base: Color) -> Color {
        let normal = normalize(normal);
        let lit = self.shade(normal, base);
        let view = normalize(view);
        let half = normalize(normalize(self.direction) + view);
        let specular = dot(normal, half).max(0.0).powf(SPECULAR_SHININESS) * SPECULAR_STRENGTH;
        // Aro: máximo donde la normal es perpendicular a la mirada.
        let rim = (1.0 - dot(normal, view).abs()).clamp(0.0, 1.0).powi(3) * RIM_STRENGTH;
        let boost = (specular + rim) * 255.0;
        if boost <= 0.5 {
            return lit;
        }
        let channel = |v: u8| (v as f32 + boost).clamp(0.0, 255.0) as u8;
        Color::rgb(channel(lit.r()), channel(lit.g()), channel(lit.b()))
    }

    /// Factor de niebla (0..1) para una distancia en metros.
    ///
    /// Curva suave (smoothstep) entre `fog_start` y `fog_end`: la niebla entra
    /// sin costura en vez de aparecer como una rampa lineal.
    pub fn fog_factor(&self, distance: f32) -> f32 {
        if !distance.is_finite() {
            return 0.0;
        }
        let start = self.fog_start.max(0.0);
        let end = self.fog_end.max(start + 1.0);
        let t = ((distance - start) / (end - start)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    }

    /// Longitud de la sombra proyectada para un objeto a `altura` sobre el suelo.
    pub fn shadow_length(&self, altura: f32) -> f32 {
        let luz = normalize(self.direction);
        let vertical = luz.z.max(0.001);
        let horizontal = (luz.x * luz.x + luz.y * luz.y).sqrt();
        (horizontal / vertical * altura).clamp(0.1, 40.0)
    }
}

// ---------------------------------------------------------------------------
// Rasterización
// ---------------------------------------------------------------------------

/// Resultado de dibujar una malla.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MeshDrawStats {
    /// Triángulos que llegaron a rasterizarse con algún píxel visible.
    pub drawn: usize,
    /// Triángulos descartados (detrás de cámara, de canto o cara trasera).
    pub culled: usize,
    /// Rectángulo de pantalla que tocó la malla `(x0, y0, x1, y1)` inclusive.
    /// Lo usa el anti-aliasing selectivo para suavizar sólo la zona dibujada.
    pub bounds: Option<(i32, i32, i32, i32)>,
}

/// Une dos rectángulos de pantalla opcionales.
fn union_bounds(
    a: Option<(i32, i32, i32, i32)>,
    b: Option<(i32, i32, i32, i32)>,
) -> Option<(i32, i32, i32, i32)> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        (Some(a), None) => Some(a),
        (None, b) => b,
    }
}

fn edge(a: (f32, f32), b: (f32, f32), p: (f32, f32)) -> f32 {
    (p.0 - a.0) * (b.1 - a.1) - (p.1 - a.1) * (b.0 - a.0)
}

/// Margen con el que se recorta delante del plano cercano.
///
/// [`Camera::project_camera_space`] rechaza los puntos que están sobre el plano
/// (`z <= near`), así que el polígono se corta un poco más adelante y todos sus
/// vértices quedan estrictamente delante.
const NEAR_CLIP_EPSILON: f32 = 1e-3;

/// Vértice en espacio de cámara con su color ya sombreado (canales 0..255).
///
/// El color viaja junto a la posición por el recorte del plano cercano: los
/// puntos de corte interpolan ambos con el mismo parámetro.
#[derive(Debug, Clone, Copy)]
struct ShadedPoint {
    position: Vec3,
    color: [f32; 3],
}

impl ShadedPoint {
    /// Punto neutro para inicializar el arreglo del recorte.
    const EMPTY: ShadedPoint = ShadedPoint {
        position: Vec3::new(0.0, 0.0, 0.0),
        color: [0.0; 3],
    };

    fn lerp(self, other: ShadedPoint, t: f32) -> ShadedPoint {
        ShadedPoint {
            position: self.position + (other.position - self.position) * t,
            color: lerp_rgb(self.color, other.color, t),
        }
    }
}

/// Polígono convexo ya recortado: un triángulo contra un plano deja 3 o 4
/// vértices como máximo, así que el resultado vive en el stack.
struct ClippedPolygon {
    points: [ShadedPoint; 4],
    len: usize,
}

impl ClippedPolygon {
    fn empty() -> ClippedPolygon {
        ClippedPolygon {
            points: [ShadedPoint::EMPTY; 4],
            len: 0,
        }
    }

    fn push(&mut self, point: ShadedPoint) {
        if self.len < self.points.len() {
            self.points[self.len] = point;
            self.len += 1;
        }
    }
}

/// Recorta un polígono convexo en espacio de cámara contra el plano cercano
/// `z >= clip_z` (Sutherland-Hodgman), interpolando también el color.
///
/// Conserva el orden y la orientación de los vértices. Los puntos de corte se
/// interpolan linealmente sobre la arista, que en espacio de cámara es exacto
/// (la arista es un segmento recto y `z` varía linealmente con el parámetro).
/// Devuelve menos de 3 vértices si todo el polígono queda detrás.
///
/// Escribe en un arreglo fijo (sin reservar memoria por triángulo): es una de
/// las rutas más calientes del render por software.
fn clip_near(points: &[ShadedPoint; 3], clip_z: f32) -> ClippedPolygon {
    let mut out = ClippedPolygon::empty();
    for i in 0..points.len() {
        let current = points[i];
        let next = points[(i + 1) % points.len()];
        let current_in = current.position.z >= clip_z;
        let next_in = next.position.z >= clip_z;
        if current_in {
            out.push(current);
        }
        if current_in != next_in {
            let denom = next.position.z - current.position.z;
            if denom.abs() > f32::EPSILON {
                let t = (clip_z - current.position.z) / denom;
                // El cruce está en el plano: `z` se fija exacto para no arrastrar
                // error de redondeo, `x`/`y` y el color se interpolan.
                let mut crossing = current.lerp(next, t);
                crossing.position.z = clip_z;
                out.push(crossing);
            }
        }
    }
    out
}

/// Rasteriza un triángulo ya proyectado a píxeles.
///
/// `points` son las esquinas en pantalla con su profundidad de cámara
/// `(x, y, z)` y `colors` el color sombreado de cada esquina. La perspectiva se
/// resuelve con el atributo dividido por `z` (interpolación perspectiva-
/// correcta), igual que la profundidad. Con las tres esquinas del mismo color
/// se toma el camino rápido plano, que da exactamente el mismo píxel que el
/// sombreado plano clásico.
///
/// El recorrido se limita a la franja que el triángulo puede cubrir en cada
/// fila y las funciones de arista avanzan de forma incremental (una suma por
/// píxel): sin multiplicaciones ni divisiones por píxel salvo un único
/// recíproco en los que ganan el z-test.
///
/// Escribe sin comprobar límites (ya se recortó contra framebuffer y z-buffer),
/// que es lo que hace que esta ruta sea la más caliente del render.
///
/// Devuelve el rectángulo que ocupó en pantalla si al menos un píxel pasó el
/// test del z-buffer.
fn raster_triangle(
    fb: &mut Framebuffer,
    depth: &mut DepthBuffer,
    points: [(f32, f32, f32); 3],
    colors: [[f32; 3]; 3],
    alpha: f32,
) -> Option<(i32, i32, i32, i32)> {
    let [(ax, ay, az), (bx, by, bz), (cx, cy, cz)] = points;
    if !(az > 0.0 && bz > 0.0 && cz > 0.0) {
        return None;
    }
    let a = (ax, ay);
    let b = (bx, by);
    let c = (cx, cy);
    let area = edge(a, b, c);
    if !area.is_finite() || area.abs() < 1e-4 {
        return None;
    }

    // Límites efectivos: lo que se ve y lo que el z-buffer puede escribir
    // (podría ser más chico si no coinciden sus tamaños).
    let x_limit = fb.width().min(depth.width()) as i32 - 1;
    let y_limit = fb.height().min(depth.height()) as i32 - 1;
    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(x_limit as f32) as i32;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(y_limit as f32) as i32;
    if min_x > max_x || min_y > max_y {
        return None;
    }

    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    // Cada arista como función lineal del píxel (centro en +0.5):
    // `e(x, y) = m·x + n·y + k`. `m` es el paso por columna.
    let planes = [(b, c), (c, a), (a, b)].map(|(from, to)| {
        let m = to.1 - from.1;
        let n = from.0 - to.0;
        let k = from.1 * to.0 - from.0 * to.1 + 0.5 * (m + n);
        (m, n, k)
    });

    let inv_depth = [1.0 / az, 1.0 / bz, 1.0 / cz];
    // Atributos por esquina ya multiplicados por 1/z: el color por píxel queda
    // en una suma y un producto por el recíproco común.
    let attributes = [
        [
            colors[0][0] * inv_depth[0],
            colors[0][1] * inv_depth[0],
            colors[0][2] * inv_depth[0],
        ],
        [
            colors[1][0] * inv_depth[1],
            colors[1][1] * inv_depth[1],
            colors[1][2] * inv_depth[1],
        ],
        [
            colors[2][0] * inv_depth[2],
            colors[2][1] * inv_depth[2],
            colors[2][2] * inv_depth[2],
        ],
    ];
    let flat = colors[0] == colors[1] && colors[1] == colors[2];
    let flat_color = if flat {
        color_from_rgb(colors[0])
    } else {
        Color::BLACK
    };
    let mut painted = false;

    for y in min_y..=max_y {
        // Inicio de la fila en el framebuffer: el píxel opaco se escribe directo,
        // sin repetir la comprobación de límites que ya garantiza el recorte.
        let fb_row = y as usize * fb.width();
        // Franja de la fila: intersección de las tres semiplanos del triángulo.
        let mut lo = min_x;
        let mut hi = max_x;
        let mut empty = false;
        for (m, n, k) in planes {
            let q = n * y as f32 + k; // e(x, y) = m·x + q
            let signed = sign * m;
            if signed > 0.0 {
                lo = lo.max((-q / m).floor() as i32);
            } else if signed < 0.0 {
                hi = hi.min((-q / m).ceil() as i32);
            } else if sign * q < 0.0 {
                empty = true;
                break;
            }
        }
        if empty || lo > hi {
            continue;
        }
        let mut w0 = planes[0].0 * lo as f32 + planes[0].1 * y as f32 + planes[0].2;
        let mut w1 = planes[1].0 * lo as f32 + planes[1].1 * y as f32 + planes[1].2;
        let mut w2 = planes[2].0 * lo as f32 + planes[2].1 * y as f32 + planes[2].2;
        for x in lo..=hi {
            if sign * w0 >= 0.0 && sign * w1 >= 0.0 && sign * w2 >= 0.0 {
                let wsum = w0 * inv_depth[0] + w1 * inv_depth[1] + w2 * inv_depth[2];
                // `wsum / area` es la profundidad inversa: > 0 delante.
                if wsum * area > 0.0 {
                    let index = y as usize * depth.width + x as usize;
                    let recip = 1.0 / wsum;
                    let z = area * recip;
                    // Una malla semitransparente (fundido de LOD) tolera
                    // coincidir con la superficie ya dibujada y se mezcla en
                    // vez de reemplazarla.
                    let won = if alpha >= 1.0 {
                        depth.test_and_set_unchecked(index, z)
                    } else {
                        depth.test_and_set_tolerant_unchecked(index, z, 0.0012)
                    };
                    if won {
                        let color = if flat {
                            flat_color
                        } else {
                            // Atributo perspectiva-correcto:
                            // (Σ λᵢ·aᵢ/zᵢ) / (Σ λᵢ/zᵢ).
                            color_from_rgb([
                                (w0 * attributes[0][0]
                                    + w1 * attributes[1][0]
                                    + w2 * attributes[2][0])
                                    * recip,
                                (w0 * attributes[0][1]
                                    + w1 * attributes[1][1]
                                    + w2 * attributes[2][1])
                                    * recip,
                                (w0 * attributes[0][2]
                                    + w1 * attributes[1][2]
                                    + w2 * attributes[2][2])
                                    * recip,
                            ])
                        };
                        if alpha >= 1.0 {
                            fb.pixels_mut()[fb_row + x as usize] = color.0;
                        } else {
                            fb.blend_pixel(x, y, color, alpha);
                        }
                        painted = true;
                    }
                }
            }
            w0 += planes[0].0;
            w1 += planes[1].0;
            w2 += planes[2].0;
        }
    }
    if painted {
        Some((min_x, min_y, max_x, max_y))
    } else {
        None
    }
}

/// Dibuja una malla 3D con test de profundidad.
///
/// Los triángulos que cruzan el plano cercano se recortan en espacio de cámara y
/// se rasterizan como abanico de triángulos; sólo se descartan los que quedan
/// enteros detrás de la cámara, los de canto y las caras traseras. Las
/// estadísticas se cuentan por triángulo de la malla original: uno recortado en
/// varios suma una sola vez.
///
/// El `DepthBuffer` debe tener el tamaño del framebuffer (se recorta igual).
#[allow(clippy::too_many_arguments)]
pub fn draw_mesh(
    fb: &mut Framebuffer,
    depth: &mut DepthBuffer,
    camera: &Camera,
    mesh: &Mesh3,
    transform: &Transform3,
    lighting: &Lighting,
) -> MeshDrawStats {
    draw_mesh_with_alpha(fb, depth, camera, mesh, transform, lighting, 1.0)
}

/// Dibuja una malla semitransparente encima de lo ya rasterizado.
///
/// Cada píxel que gana el test de profundidad se mezcla con el color previo en
/// vez de reemplazarlo. Es la segunda pasada del fundido de LOD: primero se
/// dibuja la malla completa y encima la liviana con opacidad decreciente.
/// `alpha` se acota a `0..=1`; con `alpha <= 0` no se toca nada.
#[allow(clippy::too_many_arguments)]
pub fn draw_mesh_blended(
    fb: &mut Framebuffer,
    depth: &mut DepthBuffer,
    camera: &Camera,
    mesh: &Mesh3,
    transform: &Transform3,
    lighting: &Lighting,
    alpha: f32,
) -> MeshDrawStats {
    let alpha = if alpha.is_finite() {
        alpha.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if alpha <= 0.0 {
        return MeshDrawStats::default();
    }
    draw_mesh_with_alpha(fb, depth, camera, mesh, transform, lighting, alpha)
}

#[allow(clippy::too_many_arguments)]
fn draw_mesh_with_alpha(
    fb: &mut Framebuffer,
    depth: &mut DepthBuffer,
    camera: &Camera,
    mesh: &Mesh3,
    transform: &Transform3,
    lighting: &Lighting,
    alpha: f32,
) -> MeshDrawStats {
    let mut stats = MeshDrawStats::default();
    let viewport = (fb.width() as u32, fb.height() as u32);
    if mesh.triangles.len() != mesh.colors.len() {
        return stats;
    }
    // Plano de recorte: un poco delante del cercano de la cámara para que los
    // vértices recortados pasen el chequeo estricto de proyección. `max(0.0)`
    // también neutraliza un `near` negativo o NaN.
    let clip_z = camera.near.max(0.0) + NEAR_CLIP_EPSILON;
    // Normales suavizadas por vértice, calculadas una sola vez por malla.
    let vertex_normals = mesh.vertex_normals();
    // Base de la cámara una sola vez por malla: proyectar cientos de vértices
    // no necesita recalcularla en cada punto.
    let frame = camera.frame();
    let Some(focal) = camera.focal_length(viewport) else {
        return stats;
    };
    let forward = normalize(sub(camera.target, camera.eye));
    // Dirección de luz normalizada una sola vez por malla.
    let light = normalize(lighting.direction);
    // Giro de la transformación una sola vez por malla: aplicarlo a cada
    // vértice no necesita recalcular seno y coseno.
    let (sin_yaw, cos_yaw) = transform.yaw.sin_cos();
    let width = fb.width() as f32;
    let height = fb.height() as f32;

    // Vértices en un arreglo fijo reusado entre triángulos: sin reservar un Vec
    // por triángulo.
    let mut points = [Vec3::new(0.0, 0.0, 0.0); 3];
    for (triangle, color) in mesh.triangles.iter().zip(mesh.colors.iter()) {
        let Some(&i0) = triangle.first() else {
            continue;
        };
        let indices = [i0, triangle[1], triangle[2]];
        let mut valid = true;
        for (slot, index) in points.iter_mut().zip(indices.iter()) {
            match mesh.vertices.get(*index as usize) {
                Some(vertex) if finite(*vertex) => *slot = *vertex,
                _ => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            continue;
        }
        let world = points.map(|point| transform.apply_with(point, sin_yaw, cos_yaw));

        // Culling de caras traseras con la normal sin normalizar: el signo del
        // producto punto es el mismo y se ahorra la raíz.
        let normal_raw = cross(sub(world[1], world[0]), sub(world[2], world[0]));
        let centroid = Vec3::new(
            (world[0].x + world[1].x + world[2].x) / 3.0,
            (world[0].y + world[1].y + world[2].y) / 3.0,
            (world[0].z + world[1].z + world[2].z) / 3.0,
        );
        let to_camera = sub(camera.eye, centroid);
        if dot(normal_raw, to_camera) <= 0.0 {
            stats.culled += 1;
            continue;
        }
        let normal = normalize(normal_raw);

        // Espacio de cámara y proyección de las tres esquinas.
        let camera_points = [
            camera.world_to_camera_with(world[0], &frame),
            camera.world_to_camera_with(world[1], &frame),
            camera.world_to_camera_with(world[2], &frame),
        ];
        let projected = camera_points
            .map(|point| camera.project_camera_space_with_focal(point, viewport, focal));

        // Descarte temprano fuera de pantalla: si las tres esquinas proyectan
        // y el rectángulo no toca el framebuffer, no se sombrea nada.
        if let [Some(pa), Some(pb), Some(pc)] = projected {
            let min_x = pa.x.min(pb.x).min(pc.x);
            let max_x = pa.x.max(pb.x).max(pc.x);
            let min_y = pa.y.min(pb.y).min(pc.y);
            let max_y = pa.y.max(pb.y).max(pc.y);
            if max_x < 0.0 || max_y < 0.0 || min_x >= width || min_y >= height {
                stats.culled += 1;
                continue;
            }
        }

        // Color por esquina: normal suavizada si no hay arista viva, más
        // especular suave y niebla por profundidad.
        let view_depth = dot(sub(centroid, camera.eye), forward);
        let fog = lighting.fog_factor(view_depth);
        // Presupuesto de píxeles: el área del rectángulo proyectado decide si
        // el especular se nota y si el degradado por esquina aporta algo.
        let area_budget = match projected {
            [Some(pa), Some(pb), Some(pc)] => {
                let w = pa.x.max(pb.x).max(pc.x) - pa.x.min(pb.x).min(pc.x);
                let h = pa.y.max(pb.y).max(pc.y) - pa.y.min(pb.y).min(pc.y);
                (w.max(0.0)) * (h.max(0.0))
            }
            _ => f32::INFINITY,
        };
        // La vista y el semivector sólo los usa el especular/aro de silueta: en
        // triángulos por debajo del presupuesto de píxeles no se normalizan
        // (dos raíces y dos divisiones que nadie lee).
        let detail = area_budget >= SPECULAR_MIN_AREA;
        let (view, half) = if detail {
            let view = normalize(to_camera);
            (view, normalize(light + view))
        } else {
            (Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 0.0))
        };
        let context = ShadingContext {
            light,
            view,
            half,
            detail,
        };
        let mut colors = [[0.0f32; 3]; 3];
        if area_budget < FLAT_MIN_AREA {
            // Un par de píxeles: una sola esquina sombreada y camino plano.
            let flat = shade_corner(
                normal,
                normal,
                &ShadingContext {
                    detail: false,
                    ..context
                },
                lighting,
                *color,
                fog,
            );
            colors = [flat; 3];
        } else {
            for (corner, slot) in colors.iter_mut().enumerate() {
                let vertex_normal = vertex_normals
                    .get(indices[corner] as usize)
                    .copied()
                    .map(|n| rotate_normal_with(n, sin_yaw, cos_yaw))
                    .unwrap_or(normal);
                *slot = shade_corner(vertex_normal, normal, &context, lighting, *color, fog);
            }
        }

        // Sin cruzar el plano cercano, el triángulo ya proyectado va directo
        // al rasterizador.
        if let [Some(pa), Some(pb), Some(pc)] = projected {
            let bounds = raster_triangle(
                fb,
                depth,
                [(pa.x, pa.y, pa.depth), (pb.x, pb.y, pb.depth), (pc.x, pc.y, pc.depth)],
                colors,
                alpha,
            );
            if let Some(rect) = bounds {
                stats.drawn += 1;
                stats.bounds = union_bounds(stats.bounds, Some(rect));
            } else {
                stats.culled += 1;
            }
            continue;
        }

        // Recorte contra el plano cercano y rasterizado del abanico.
        let polygon = clip_near(
            &[
                ShadedPoint {
                    position: camera_points[0],
                    color: colors[0],
                },
                ShadedPoint {
                    position: camera_points[1],
                    color: colors[1],
                },
                ShadedPoint {
                    position: camera_points[2],
                    color: colors[2],
                },
            ],
            clip_z,
        );
        if polygon.len < 3 {
            // Todo el triángulo quedó detrás de la cámara.
            stats.culled += 1;
            continue;
        }

        let mut triangle_bounds = None;
        // Abanico: un polígono convexo de n vértices son n-2 triángulos.
        for i in 1..polygon.len - 1 {
            let corners = [
                polygon.points[0],
                polygon.points[i],
                polygon.points[i + 1],
            ];
            let fan = corners.map(|corner| {
                camera.project_camera_space_with_focal(corner.position, viewport, focal)
            });
            let (Some(pa), Some(pb), Some(pc)) = (fan[0], fan[1], fan[2]) else {
                continue;
            };
            let bounds = raster_triangle(
                fb,
                depth,
                [(pa.x, pa.y, pa.depth), (pb.x, pb.y, pb.depth), (pc.x, pc.y, pc.depth)],
                corners.map(|corner| corner.color),
                alpha,
            );
            triangle_bounds = union_bounds(triangle_bounds, bounds);
        }
        if triangle_bounds.is_some() {
            stats.drawn += 1;
            stats.bounds = union_bounds(stats.bounds, triangle_bounds);
        } else {
            stats.culled += 1;
        }
    }
    stats
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::model3d::PlayerPose;

    fn camera() -> Camera {
        Camera::broadcast(Vec2::new(52.5, 34.0))
    }

    use rb_core::math::Vec2;

    fn render(mesh: &Mesh3, transform: Transform3) -> (Framebuffer, DepthBuffer, MeshDrawStats) {
        let mut fb = Framebuffer::new(320, 180);
        let mut depth = DepthBuffer::new(320, 180);
        let stats = draw_mesh(
            &mut fb,
            &mut depth,
            &camera(),
            mesh,
            &transform,
            &Lighting::default(),
        );
        (fb, depth, stats)
    }

    #[test]
    fn blended_mesh_mixes_with_what_is_already_drawn() {
        let camera = camera();
        let transform = Transform3::at(Vec3::new(52.5, 34.0, 0.8));
        let mut fb = Framebuffer::new(320, 180);
        let mut depth = DepthBuffer::new(320, 180);
        let red = Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.6), Color::RED);
        let opaque = draw_mesh(
            &mut fb,
            &mut depth,
            &camera,
            &red,
            &transform,
            &Lighting::default(),
        );
        assert!(opaque.drawn > 0 && opaque.bounds.is_some());
        let before = fb.pixels().to_vec();
        // La misma malla azul al 50% se mezcla con lo dibujado: ninguna cara
        // reemplaza el píxel previo (sin opacidad plena no hay corte).
        let blue = Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.6), Color::BLUE);
        let blended = draw_mesh_blended(
            &mut fb,
            &mut depth,
            &camera,
            &blue,
            &transform,
            &Lighting::default(),
            0.5,
        );
        assert!(blended.drawn > 0, "el fundido no dibujó nada");
        assert!(fb.pixels().iter().zip(&before).any(|(a, b)| a != b));
        // Opacidad nula: no toca nada.
        let snapshot = fb.pixels().to_vec();
        let none = draw_mesh_blended(
            &mut fb,
            &mut depth,
            &camera,
            &blue,
            &transform,
            &Lighting::default(),
            0.0,
        );
        assert_eq!(none.drawn, 0);
        assert_eq!(fb.pixels(), snapshot);
    }

    #[test]
    fn primitives_are_valid() {
        let meshes = [
            Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.8), Color::RED),
            Mesh3::sphere(1.0, 6, 8, Color::WHITE),
            Mesh3::cylinder(0.3, 1.2, 6, Color::BLUE),
        ];
        for mesh in meshes {
            assert!(!mesh.is_empty());
            assert!(mesh.is_valid());
        }
        assert_eq!(
            Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.0), Color::RED).triangle_count(),
            12
        );
    }

    #[test]
    fn vertex_normals_are_cached_and_invalidated_by_geometry_changes() {
        let mut mesh = Mesh3::cuboid(Vec3::new(2.0, 2.0, 2.0), Color::RED);
        let first = mesh.vertex_normals().to_vec();
        let second = mesh.vertex_normals().to_vec();
        assert_eq!(first, second, "la segunda lectura sale de la caché");
        assert_eq!(first.len(), mesh.vertices.len());
        // La igualdad no depende de la caché: una malla dibujada es igual a una
        // recién construida con la misma geometría.
        let fresh = Mesh3::cuboid(Vec3::new(2.0, 2.0, 2.0), Color::RED);
        assert_eq!(mesh, fresh);
        // Al concatenar geometría la caché se descarta y se recalcula completa.
        mesh.extend(&Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.0), Color::BLUE));
        assert_eq!(mesh.vertex_normals().len(), mesh.vertices.len());
    }

    #[test]
    fn tube_spans_its_endpoints_with_outward_faces() {
        // Eje arbitrario (no alineado a ningún plano): un brazo inclinado.
        let from = Vec3::new(-0.2, 0.1, 0.5);
        let to = Vec3::new(0.6, -0.4, 1.3);
        let mesh = Mesh3::tube(from, to, 0.08, 0.05, 6, Color::RED);
        assert!(!mesh.is_empty());
        assert!(mesh.is_valid());
        let axis = to - from;
        let length = axis.length();
        let w = axis * (1.0 / length);
        for vertex in &mesh.vertices {
            let t = (*vertex - from).dot(w);
            assert!(t > -0.3 && t < length + 0.3, "vértice fuera del tubo: {t}");
        }
        // Cada cara mira hacia afuera: los lados se alejan del eje y las tapas
        // apuntan en el sentido del eje (inicio hacia atrás, fin hacia adelante).
        let mut sides = 0;
        let mut caps = 0;
        for triangle in &mesh.triangles {
            let [a, b, c] = (*triangle).map(|index| mesh.vertices[index as usize]);
            let normal = (b - a).cross(c - a);
            let centroid = (a + b + c) * (1.0 / 3.0);
            let is_cap = triangle.iter().any(|index| {
                mesh.vertices[*index as usize] == from || mesh.vertices[*index as usize] == to
            });
            if is_cap {
                caps += 1;
                let at_start = triangle
                    .iter()
                    .any(|index| mesh.vertices[*index as usize] == from);
                let expected = if at_start { -1.0 } else { 1.0 };
                assert!(
                    normal.dot(w) * expected > 0.0,
                    "tapa invertida: normal {normal:?}"
                );
            } else {
                sides += 1;
                let along = (centroid - from).dot(w);
                let radial = centroid - (from + w * along);
                assert!(
                    normal.dot(radial) > 0.0,
                    "lado invertido: normal {normal:?} radial {radial:?}"
                );
            }
        }
        assert_eq!(sides, 12);
        assert_eq!(caps, 12);
    }

    #[test]
    fn tube_is_drawn_without_culling() {
        // Un tubo grueso apoyado en la cancha, con la cámara de transmisión:
        // las caras del lado visible se dibujan y ninguna queda recortada.
        let mesh = Mesh3::tube(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 4.0),
            1.2,
            0.8,
            8,
            Color::GREEN,
        );
        let (fb, _depth, stats) = render(&mesh, Transform3::at(Vec3::new(52.5, 34.0, 0.0)));
        assert!(stats.drawn > 0, "{stats:?}");
        assert!(stats.culled < 32, "todo recortado: {stats:?}");
        assert!(fb.pixels().iter().any(|p| *p != 0));
    }

    #[test]
    fn degenerate_tube_is_empty_instead_of_invalid() {
        let same = Vec3::new(1.0, 2.0, 3.0);
        assert!(Mesh3::tube(same, same, 0.1, 0.1, 6, Color::RED).is_empty());
        assert!(Mesh3::tube(same, Vec3::new(1.0, 2.0, 4.0), 0.0, 0.0, 6, Color::RED).is_empty());
        let pipe = Mesh3::tube(same, Vec3::new(1.0, 2.0, 4.0), 0.0, 0.1, 3, Color::RED);
        assert!(!pipe.is_empty() && pipe.is_valid());
    }

    #[test]
    fn box_is_drawn_on_screen() {
        let mesh = Mesh3::cuboid(Vec3::new(2.0, 2.0, 2.0), Color::RED);
        let (fb, _depth, stats) = render(&mesh, Transform3::at(Vec3::new(52.5, 34.0, 1.0)));
        assert!(stats.drawn > 0, "{stats:?}");
        assert!(fb.pixels().iter().any(|p| *p != 0));
    }

    #[test]
    fn z_buffer_keeps_the_nearest_color() {
        // Blanco para el cercano: satura igual con o sin brillo especular, así
        // el test sigue midiendo profundidad y no matices de sombreado.
        let near = Mesh3::cuboid(Vec3::new(4.0, 4.0, 4.0), Color::WHITE);
        let far = Mesh3::cuboid(Vec3::new(4.0, 4.0, 4.0), Color::BLUE);
        let mut fb = Framebuffer::new(320, 180);
        let mut depth = DepthBuffer::new(320, 180);
        let light = Lighting::default();
        // El lejano primero, el cercano después: el blanco debe taparlo.
        draw_mesh(
            &mut fb,
            &mut depth,
            &camera(),
            &near,
            &Transform3::at(Vec3::new(52.5, 34.0, 1.0)),
            &light,
        );
        draw_mesh(
            &mut fb,
            &mut depth,
            &camera(),
            &far,
            &Transform3::at(Vec3::new(52.5, 34.0, 1.0)),
            &light,
        );
        let whites = fb.pixels().iter().filter(|p| **p == Color::WHITE.0).count();
        let blues = fb.pixels().iter().filter(|p| **p == Color::BLUE.0).count();
        assert!(whites > 0, "el cercano debe verse");
        assert_eq!(blues, 0, "el lejano debe quedar tapado");
    }

    #[test]
    fn back_faces_are_culled() {
        // Un único triángulo mirando hacia atrás respecto de la cámara.
        let mesh = Mesh3 {
            vertices: vec![
                Vec3::new(-2.0, 0.0, 0.0),
                Vec3::new(0.0, 2.0, 0.0),
                Vec3::new(2.0, 0.0, 0.0),
            ],
            triangles: vec![[0, 1, 2]],
            colors: vec![Color::GREEN],
            ..Default::default()
        };
        // La cámara mira desde y negativa: el triángulo en el plano z=1 con
        // normal -z queda de espaldas.
        let (_fb, _depth, stats) = render(&mesh, Transform3::at(Vec3::new(52.5, 34.0, 1.0)));
        assert_eq!(stats.drawn, 0);
        assert_eq!(stats.culled, 1);
    }

    #[test]
    fn lighting_brightens_lit_faces() {
        let light = Lighting::default();
        let towards = normalize(light.direction);
        let facing = light.intensity(towards);
        let away = light.intensity(Vec3::new(-towards.x, -towards.y, -towards.z));
        assert!(facing > away, "{facing} vs {away}");
        // El ambiente ya no es plano: una cara que mira al piso recibe menos
        // que una que mira al cielo, pero nunca queda a oscuras.
        assert!(away > 0.0);
        assert!(away < light.ambient);
        let up = light.intensity(Vec3::new(0.0, 0.0, 1.0));
        let down = light.intensity(Vec3::new(0.0, 0.0, -1.0));
        assert!(up > down, "hemisferio: arriba {up} vs abajo {down}");
    }

    /// Tonos distintos (colores únicos) que quedaron pintados en el framebuffer.
    fn distinct_tones(fb: &Framebuffer) -> usize {
        let mut tones: Vec<u32> = fb.pixels().iter().copied().filter(|p| *p != 0).collect();
        tones.sort_unstable();
        tones.dedup();
        tones.len()
    }

    #[test]
    fn sphere_is_smooth_shaded_not_faceted() {
        // Cámara cercana: la esfera ocupa buena parte de la pantalla y cada
        // triángulo cubre muchos píxeles.
        let camera = Camera::new(
            Vec3::new(52.5, 30.0, 8.0),
            Vec3::new(52.5, 34.0, 3.0),
            45f32.to_radians(),
        );
        let mesh = Mesh3::sphere(3.0, 10, 16, Color::rgb(180, 180, 180));
        let mut fb = Framebuffer::new(320, 180);
        let mut depth = DepthBuffer::new(320, 180);
        let stats = draw_mesh(
            &mut fb,
            &mut depth,
            &camera,
            &mesh,
            &Transform3::at(Vec3::new(52.5, 34.0, 3.0)),
            &Lighting::default(),
        );
        assert!(stats.drawn > 0, "{stats:?}");
        // Con sombreado plano cada triángulo aporta un solo color: el total de
        // tonos nunca podría superar la cantidad de triángulos dibujados. Con
        // Gouraud, el degradado por píxel produce muchos más.
        let tones = distinct_tones(&fb);
        assert!(
            tones > stats.drawn,
            "tonos {tones} vs triángulos dibujados {}",
            stats.drawn
        );
    }

    #[test]
    fn cube_keeps_flat_faces_at_creases() {
        // Las aristas del cubo son vivas: el sombreado suave no debe redondearlas.
        let mesh = Mesh3::cuboid(Vec3::new(2.0, 2.0, 2.0), Color::rgb(200, 200, 200));
        let (fb, _depth, stats) = render(&mesh, Transform3::at(Vec3::new(52.5, 34.0, 1.0)));
        assert!(stats.drawn > 0, "{stats:?}");
        // A lo sumo una cara visible por tono (más el especular de cada una).
        assert!(distinct_tones(&fb) <= 6, "tonos: {}", distinct_tones(&fb));
    }

    #[test]
    fn specular_adds_a_highlight() {
        let light = Lighting::default();
        let normal = normalize(light.direction);
        let view = normalize(light.direction);
        let base = Color::rgb(90, 90, 90);
        let diffuse = light.shade(normal, base);
        let glossy = light.shade_with_specular(normal, view, base);
        assert!(glossy.r() > diffuse.r(), "{glossy:?} vs {diffuse:?}");
        // Mirando en contra de la luz no hay brillo especular.
        let away = light.shade_with_specular(normal, Vec3::new(0.0, 0.0, -1.0), base);
        assert!(away.r() <= glossy.r());
    }

    #[test]
    fn tiny_triangles_take_the_flat_lod_path() {
        // Figura muy lejana: cada triángulo ocupa un par de píxeles, así que el
        // presupuesto de píxeles apaga el especular y el degradado por esquina.
        // Con sombreado plano cada triángulo aporta un solo tono: el total de
        // tonos nunca puede superar los triángulos dibujados (con Gouraud cada
        // triángulo produce varios).
        let camera = camera();
        let mesh = Mesh3::sphere(1.0, 8, 12, Color::rgb(180, 180, 180));
        let mut fb = Framebuffer::new(320, 180);
        let mut depth = DepthBuffer::new(320, 180);
        let stats = draw_mesh(
            &mut fb,
            &mut depth,
            &camera,
            &mesh,
            &Transform3::at(Vec3::new(52.5, 5.0, 0.5)),
            &Lighting::default(),
        );
        assert!(stats.drawn > 0, "{stats:?}");
        let tones = distinct_tones(&fb);
        assert!(
            tones <= stats.drawn,
            "el LOD por píxeles no se aplicó: {tones} tonos para {} triángulos",
            stats.drawn
        );
    }

    /// Test de costo, a demanda: `cargo test -p rb-render --offline
    /// figure_raster_cost_report -- --ignored --nocapture`.
    ///
    /// Mide el rasterizado de 1/11/22/40 mallas de jugador a 720p y 1080p (el
    /// mínimo de varias pasadas, para que un pico de la máquina no lo arruine)
    /// y lo imprime como tabla: es el control de que el costo por figura y la
    /// pendiente por píxel no se disparen.
    #[test]
    #[ignore]
    fn figure_raster_cost_report() {
        let poses = [
            PlayerPose::IDLE,
            PlayerPose::running(1.0),
            PlayerPose {
                kick: 1.0,
                ..PlayerPose::IDLE
            },
            PlayerPose {
                dive: 1.0,
                ..PlayerPose::IDLE
            },
        ];
        let lighting = Lighting::default();
        for (width, height) in [(1280usize, 720usize), (1920, 1080)] {
            let camera = Camera::broadcast(rb_core::math::Vec2::new(52.5, 34.0));
            let mut fb = Framebuffer::new(width, height);
            let mut depth = DepthBuffer::new(width, height);
            let meshes: Vec<_> = (0..40)
                .map(|index| {
                    crate::model3d::player_mesh(
                        &poses[index % poses.len()],
                        Color::rgb(200, 48, 48),
                        Color::rgb(214, 164, 124),
                    )
                })
                .collect();
            let transforms: Vec<_> = (0..40)
                .map(|index| {
                    Transform3::new(
                        Vec3::new(
                            30.0 + (index % 8) as f32 * 6.0,
                            18.0 + (index / 8) as f32 * 8.0,
                            0.0,
                        ),
                        index as f32 * 0.7,
                        1.0,
                    )
                })
                .collect();
            println!("{width}x{height}");
            for count in [1usize, 11, 22, 40] {
                let mut best = f64::INFINITY;
                for _ in 0..7 {
                    depth.clear();
                    let start = std::time::Instant::now();
                    for (mesh, transform) in meshes.iter().take(count).zip(&transforms) {
                        draw_mesh(&mut fb, &mut depth, &camera, mesh, transform, &lighting);
                    }
                    best = best.min(start.elapsed().as_secs_f64() * 1000.0);
                }
                println!(
                    "  {count:>2} figuras: {best:7.3} ms  ({:6.1} µs/figura)",
                    best * 1000.0 / count as f64
                );
            }
        }
    }

    #[test]
    fn degenerate_and_offscreen_geometry_does_not_panic() {
        let mesh = Mesh3 {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(5000.0, 5000.0, 0.0),
            ],
            triangles: vec![[0, 1, 2], [0, 1, 3]],
            colors: vec![Color::WHITE, Color::WHITE],
            ..Default::default()
        };
        let mut fb = Framebuffer::new(8, 8);
        let mut depth = DepthBuffer::new(8, 8);
        let stats = draw_mesh(
            &mut fb,
            &mut depth,
            &camera(),
            &mesh,
            &Transform3::default(),
            &Lighting::default(),
        );
        assert_eq!(stats.drawn, 0);
        // Fuera de la cancha no rompe nada.
        let _ = draw_mesh(
            &mut fb,
            &mut depth,
            &camera(),
            &Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.0), Color::RED),
            &Transform3::at(Vec3::new(-500.0, -500.0, -500.0)),
            &Lighting::default(),
        );
    }

    #[test]
    fn rasterization_is_deterministic() {
        let mesh = Mesh3::sphere(1.0, 5, 7, Color::GREEN);
        let a = render(&mesh, Transform3::at(Vec3::new(50.0, 30.0, 1.0)));
        let b = render(&mesh, Transform3::at(Vec3::new(50.0, 30.0, 1.0)));
        assert_eq!(a.0.pixels(), b.0.pixels());
        assert_eq!(a.2, b.2);
    }

    #[test]
    fn transform_rotates_and_translates() {
        let transform = Transform3::new(Vec3::new(1.0, 2.0, 3.0), std::f32::consts::FRAC_PI_2, 2.0);
        let result = transform.apply(Vec3::new(1.0, 0.0, 0.0));
        // Giro 90°: (2,0,0) -> (0,2,0), más la traslación.
        assert!((result.x - 1.0).abs() < 1e-5);
        assert!((result.y - 4.0).abs() < 1e-5);
        assert!((result.z - 3.0).abs() < 1e-5);
    }

    #[test]
    fn extend_translated_offsets_vertices() {
        let mut base = Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.0), Color::RED);
        let before = base.vertices.len();
        base.extend_translated(
            &Mesh3::cuboid(Vec3::new(1.0, 1.0, 1.0), Color::BLUE),
            Vec3::new(0.0, 0.0, 2.0),
        );
        assert_eq!(base.vertices.len(), before * 2);
        assert!(base.is_valid());
        assert!(base.vertices.iter().any(|v| (v.z - 2.5).abs() < 1e-5));
    }

    // -----------------------------------------------------------------------
    // Recorte del plano cercano
    // -----------------------------------------------------------------------

    /// Cámara de prueba en el origen mirando hacia +y con `z` arriba: el espacio
    /// de cámara queda `(x derecha, z arriba, y adelante)`.
    fn forward_camera() -> Camera {
        Camera::new(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            45f32.to_radians(),
        )
    }

    fn triangle_mesh(a: Vec3, b: Vec3, c: Vec3, color: Color) -> Mesh3 {
        Mesh3 {
            vertices: vec![a, b, c],
            triangles: vec![[0, 1, 2]],
            colors: vec![color],
            ..Mesh3::default()
        }
    }

    fn render_with(camera: &Camera, mesh: &Mesh3) -> (Framebuffer, DepthBuffer, MeshDrawStats) {
        let mut fb = Framebuffer::new(320, 180);
        let mut depth = DepthBuffer::new(320, 180);
        let stats = draw_mesh(
            &mut fb,
            &mut depth,
            camera,
            mesh,
            &Transform3::default(),
            &Lighting::default(),
        );
        (fb, depth, stats)
    }

    /// Triángulo con dos vértices delante de la cámara y uno detrás del plano
    /// cercano, orientado para pasar el culling de caras traseras.
    fn crossing_triangle() -> Mesh3 {
        triangle_mesh(
            Vec3::new(-0.4, 1.0, -0.3),
            Vec3::new(0.4, 1.0, -0.3),
            Vec3::new(0.0, 0.2, 0.3),
            Color::RED,
        )
    }

    fn painted_pixels(fb: &Framebuffer) -> usize {
        fb.pixels().iter().filter(|p| **p != 0).count()
    }

    #[test]
    fn triangle_crossing_near_plane_is_clipped_instead_of_dropped() {
        let camera = forward_camera();
        let mesh = crossing_triangle();
        // El vértice de atrás es justamente lo que antes descartaba el triángulo.
        assert!(
            camera.project_point(mesh.vertices[2], (320, 180)).is_none(),
            "el tercer vértice debe quedar detrás del plano cercano"
        );
        let (fb, _depth, stats) = render_with(&camera, &mesh);
        assert_eq!(stats.drawn, 1, "{stats:?}");
        assert_eq!(stats.culled, 0, "{stats:?}");
        assert!(
            painted_pixels(&fb) > 0,
            "el triángulo recortado debe pintar"
        );
    }

    #[test]
    fn near_clipping_covers_more_pixels_than_discarding() {
        let camera = forward_camera();
        let mesh = crossing_triangle();
        // Cobertura de la versión anterior: si algún vértice no proyectaba, el
        // triángulo entero se descartaba y no pintaba ni un píxel.
        let all_vertices_project = mesh
            .vertices
            .iter()
            .all(|v| camera.project_point(*v, (320, 180)).is_some());
        assert!(
            !all_vertices_project,
            "el caso de prueba debe cruzar el plano"
        );
        let discarded_coverage = if all_vertices_project { 1 } else { 0 };

        let (fb, _depth, stats) = render_with(&camera, &mesh);
        let clipped_coverage = painted_pixels(&fb);
        assert!(
            clipped_coverage > discarded_coverage,
            "recortado {clipped_coverage} vs descartado {discarded_coverage}"
        );
        assert_eq!(stats.drawn, 1, "{stats:?}");
    }

    #[test]
    fn geometry_fully_behind_camera_is_still_discarded() {
        let camera = forward_camera();
        // Todo detrás del plano cercano, orientado hacia la cámara para pasar
        // el culling y llegar hasta el recorte.
        let mesh = triangle_mesh(
            Vec3::new(-0.4, -1.0, -0.3),
            Vec3::new(0.4, -1.0, -0.3),
            Vec3::new(0.0, -0.2, 0.3),
            Color::GREEN,
        );
        for vertex in &mesh.vertices {
            assert!(camera.world_to_camera(*vertex).z < camera.near);
        }
        let (fb, _depth, stats) = render_with(&camera, &mesh);
        assert_eq!(stats.drawn, 0, "{stats:?}");
        assert_eq!(stats.culled, 1, "{stats:?}");
        assert_eq!(painted_pixels(&fb), 0);
    }

    #[test]
    fn vertices_exactly_on_near_plane_do_not_panic() {
        let camera = forward_camera();
        let near = camera.near;
        // Casos límite: triángulo entero sobre el plano, arista entera sobre el
        // plano y un único vértice exactamente en el plano.
        let meshes = [
            triangle_mesh(
                Vec3::new(-0.4, near, -0.3),
                Vec3::new(0.4, near, -0.3),
                Vec3::new(0.0, near, 0.3),
                Color::RED,
            ),
            triangle_mesh(
                Vec3::new(-0.4, near, -0.3),
                Vec3::new(0.4, near, -0.3),
                Vec3::new(0.0, 2.0, 0.3),
                Color::GREEN,
            ),
            triangle_mesh(
                Vec3::new(-0.4, near, -0.3),
                Vec3::new(0.4, 1.0, -0.3),
                Vec3::new(0.0, 0.2, 0.3),
                Color::BLUE,
            ),
        ];
        for mesh in meshes {
            let (_fb, _depth, stats) = render_with(&camera, &mesh);
            assert_eq!(stats.drawn + stats.culled, 1, "{stats:?}");
        }
    }

    #[test]
    fn near_clipping_is_deterministic() {
        let camera = forward_camera();
        let mesh = crossing_triangle();
        let a = render_with(&camera, &mesh);
        let b = render_with(&camera, &mesh);
        assert_eq!(a.0.pixels(), b.0.pixels());
        assert_eq!(a.1, b.1);
        assert_eq!(a.2, b.2);
    }

    #[test]
    fn clipped_fragments_keep_perspective_correct_depth() {
        let camera = forward_camera();
        let mesh = crossing_triangle();
        let (_fb, depth, stats) = render_with(&camera, &mesh);
        assert_eq!(stats.drawn, 1, "{stats:?}");

        // Plano del triángulo en espacio de cámara: n·p = n·p0.
        let cam = [0, 1, 2].map(|i| camera.world_to_camera(mesh.vertices[i]));
        let normal = cross(sub(cam[1], cam[0]), sub(cam[2], cam[0]));
        let (w, h) = (320.0f32, 180.0f32);
        let focal = (h * 0.5) / (camera.fov_y * 0.5).tan();

        let mut checked = 0;
        for y in 0..180 {
            for x in 0..320 {
                let Some(stored) = depth.get(x, y) else {
                    continue;
                };
                if !stored.is_finite() {
                    continue;
                }
                // Rayo desde el ojo por el centro del píxel, en espacio de cámara.
                let dir = Vec3::new(
                    (x as f32 + 0.5 - w * 0.5) / focal,
                    -(y as f32 + 0.5 - h * 0.5) / focal,
                    1.0,
                );
                let denom = dot(normal, dir);
                if denom.abs() < 1e-6 {
                    continue;
                }
                let expected = dot(normal, cam[0]) / denom;
                if !expected.is_finite() || expected <= 0.0 {
                    continue;
                }
                let relative = (stored - expected).abs() / expected;
                assert!(
                    relative < 0.02,
                    "píxel ({x},{y}): z-buffer {stored}, analítico {expected}"
                );
                checked += 1;
            }
        }
        assert!(
            checked > 1000,
            "se esperaban muchos fragmentos, hubo {checked}"
        );
    }
}
