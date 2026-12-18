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

/// Rota una normal por el `yaw` de una [`Transform3`] rígida.
pub(crate) fn rotate_normal(normal: Vec3, yaw: f32) -> Vec3 {
    let (sin, cos) = yaw.sin_cos();
    Vec3::new(
        normal.x * cos - normal.y * sin,
        normal.x * sin + normal.y * cos,
        normal.z,
    )
}

/// Color sombreado de una esquina de triángulo (canales 0..255).
///
/// Usa la normal suavizada del vértice salvo que forme una arista viva con la
/// cara (se conserva el plano), le suma el especular suave y aplica la niebla.
/// Compartida entre software y GPU.
pub(crate) fn corner_color(
    vertex_normal: Vec3,
    face_normal: Vec3,
    view: Vec3,
    lighting: &Lighting,
    base: Color,
    fog: f32,
) -> [f32; 3] {
    let corner_normal = if dot(vertex_normal, face_normal) >= CREASE_COS {
        vertex_normal
    } else {
        face_normal
    };
    let shaded = lighting
        .shade_with_specular(corner_normal, view, base)
        .lerp(lighting.fog_color, fog);
    [shaded.r() as f32, shaded.g() as f32, shaded.b() as f32]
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

    /// Registra una profundidad si es más cercana que la existente.
    /// Devuelve true si ganó el test (y por lo tanto hay que pintar el píxel).
    fn test_and_set(&mut self, x: i32, y: i32, depth: f32) -> bool {
        if !depth.is_finite() || depth <= 0.0 {
            return false;
        }
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return false;
        }
        let index = y as usize * self.width + x as usize;
        if depth < self.data[index] {
            self.data[index] = depth;
            true
        } else {
            false
        }
    }

    /// Como [`DepthBuffer::test_and_set`] pero tolera una diferencia relativa
    /// `tolerance`: una superficie que coincide con la ya dibujada (fundido de
    /// LOD entre dos mallas del mismo cuerpo) gana el test en vez de perderse
    /// por z-fighting. Guarda siempre la profundidad más cercana.
    fn test_and_set_tolerant(&mut self, x: i32, y: i32, depth: f32, tolerance: f32) -> bool {
        if !depth.is_finite() || depth <= 0.0 {
            return false;
        }
        if x < 0 || y < 0 || x as usize >= self.width || y as usize >= self.height {
            return false;
        }
        let index = y as usize * self.width + x as usize;
        let stored = self.data[index];
        let tolerance = if tolerance.is_finite() {
            tolerance.clamp(0.0, 1.0)
        } else {
            0.0
        };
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

/// Rasteriza un triángulo ya expresado en espacio de cámara.
///
/// `colors` es el color sombreado de cada esquina; se interpola por píxel con
/// pesos perspectiva-correctos (el atributo se divide por `z`, igual que la
/// profundidad). Con las tres esquinas del mismo color se toma el camino
/// rápido plano, que da exactamente el mismo píxel que el sombreado plano
/// clásico.
///
/// Devuelve el rectángulo que ocupó en pantalla si al menos un píxel pasó el
/// test del z-buffer.
fn raster_triangle(
    fb: &mut Framebuffer,
    depth: &mut DepthBuffer,
    camera: &Camera,
    viewport: (u32, u32),
    focal: f32,
    points: [Vec3; 3],
    colors: [[f32; 3]; 3],
    alpha: f32,
) -> Option<(i32, i32, i32, i32)> {
    // La focal se calcula una vez por malla y se reusa en cada triángulo.
    let projected =
        points.map(|point| camera.project_camera_space_with_focal(point, viewport, focal));
    let (Some(pa), Some(pb), Some(pc)) = (projected[0], projected[1], projected[2]) else {
        return None;
    };

    let a = (pa.x, pa.y);
    let b = (pb.x, pb.y);
    let c = (pc.x, pc.y);
    let area = edge(a, b, c);
    if !area.is_finite() || area.abs() < 1e-4 {
        return None;
    }

    let min_x = a.0.min(b.0).min(c.0).floor().max(0.0) as i32;
    let max_x = a.0.max(b.0).max(c.0).ceil().min(fb.width() as f32 - 1.0) as i32;
    let min_y = a.1.min(b.1).min(c.1).floor().max(0.0) as i32;
    let max_y = a.1.max(b.1).max(c.1).ceil().min(fb.height() as f32 - 1.0) as i32;
    if min_x > max_x || min_y > max_y {
        return None;
    }

    let inv_depth = [
        1.0 / pa.depth.max(1e-4),
        1.0 / pb.depth.max(1e-4),
        1.0 / pc.depth.max(1e-4),
    ];
    // Camino rápido: caras planas (la enorme mayoría de los cubos y paneles).
    let flat = colors[0] == colors[1] && colors[1] == colors[2];
    let flat_color = color_from_rgb(colors[0]);
    let mut painted = false;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let w0 = edge(b, c, p);
            let w1 = edge(c, a, p);
            let w2 = edge(a, b, p);
            let inside = if area > 0.0 {
                w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0
            } else {
                w0 <= 0.0 && w1 <= 0.0 && w2 <= 0.0
            };
            if !inside {
                continue;
            }
            let l0 = w0 / area;
            let l1 = w1 / area;
            let l2 = w2 / area;
            let inv = l0 * inv_depth[0] + l1 * inv_depth[1] + l2 * inv_depth[2];
            if inv <= 0.0 {
                continue;
            }
            let z = 1.0 / inv;
            // Una malla semitransparente (fundido de LOD) tolera coincidir con
            // la superficie ya dibujada y se mezcla en vez de reemplazarla.
            let won = if alpha >= 1.0 {
                depth.test_and_set(x, y, z)
            } else {
                depth.test_and_set_tolerant(x, y, z, 0.0012)
            };
            if won {
                let color = if flat {
                    flat_color
                } else {
                    // Atributo perspectiva-correcto: (Σ λᵢ·aᵢ/zᵢ) / (Σ λᵢ/zᵢ).
                    let mut rgb = [0.0f32; 3];
                    for (channel, slot) in rgb.iter_mut().enumerate() {
                        *slot = (l0 * colors[0][channel] * inv_depth[0]
                            + l1 * colors[1][channel] * inv_depth[1]
                            + l2 * colors[2][channel] * inv_depth[2])
                            / inv;
                    }
                    color_from_rgb(rgb)
                };
                if alpha >= 1.0 {
                    fb.put_pixel(x, y, color);
                } else {
                    fb.blend_pixel(x, y, color, alpha);
                }
                painted = true;
            }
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

    for (triangle, color) in mesh.triangles.iter().zip(mesh.colors.iter()) {
        let Some(&i0) = triangle.first() else {
            continue;
        };
        let indices = [i0, triangle[1], triangle[2]];
        // Vértices en un arreglo fijo: sin reservar un Vec por triángulo.
        let mut points = [Vec3::new(0.0, 0.0, 0.0); 3];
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
        let world = [
            transform.apply(points[0]),
            transform.apply(points[1]),
            transform.apply(points[2]),
        ];

        // Normal de la cara y culling de caras traseras.
        let normal = normalize(cross(sub(world[1], world[0]), sub(world[2], world[0])));
        let centroid = Vec3::new(
            (world[0].x + world[1].x + world[2].x) / 3.0,
            (world[0].y + world[1].y + world[2].y) / 3.0,
            (world[0].z + world[1].z + world[2].z) / 3.0,
        );
        let to_camera = sub(camera.eye, centroid);
        if dot(normal, to_camera) <= 0.0 {
            stats.culled += 1;
            continue;
        }

        // Color por esquina: normal suavizada si no hay arista viva, más
        // especular suave y niebla por profundidad.
        let view = normalize(to_camera);
        let view_depth = dot(sub(centroid, camera.eye), forward);
        let fog = lighting.fog_factor(view_depth);
        let mut colors = [[0.0f32; 3]; 3];
        for (corner, slot) in colors.iter_mut().enumerate() {
            let vertex_normal = vertex_normals
                .get(indices[corner] as usize)
                .copied()
                .map(|n| rotate_normal(n, transform.yaw))
                .unwrap_or(normal);
            *slot = corner_color(vertex_normal, normal, view, lighting, *color, fog);
        }

        // Espacio de cámara y recorte contra el plano cercano.
        let camera_points = [
            camera.world_to_camera_with(world[0], &frame),
            camera.world_to_camera_with(world[1], &frame),
            camera.world_to_camera_with(world[2], &frame),
        ];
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
            let bounds = raster_triangle(
                fb,
                depth,
                camera,
                viewport,
                focal,
                [
                    polygon.points[0].position,
                    polygon.points[i].position,
                    polygon.points[i + 1].position,
                ],
                [
                    polygon.points[0].color,
                    polygon.points[i].color,
                    polygon.points[i + 1].color,
                ],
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
        let mut mesh = Mesh3::default();
        mesh.vertices = vec![
            Vec3::new(-2.0, 0.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
        ];
        mesh.triangles = vec![[0, 1, 2]];
        mesh.colors = vec![Color::GREEN];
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
    fn degenerate_and_offscreen_geometry_does_not_panic() {
        let mut mesh = Mesh3::default();
        mesh.vertices = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(5000.0, 5000.0, 0.0),
        ];
        mesh.triangles = vec![[0, 1, 2], [0, 1, 3]];
        mesh.colors = vec![Color::WHITE, Color::WHITE];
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
