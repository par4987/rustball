# Sugerencias de mejora gráfica y de presentación para Rustball

**Estado:** documento de diagnóstico y recomendaciones (no se modifica código de `crates/` sin pedido explícito).  
**Fuente de verdad:** estado real del código en `crates/` al momento de esta revisión. `docs/REFERENCIAS_VISUALES.md` queda como referencia histórica desactualizada; este documento se basa en el código fuente actual.  
**Idioma:** español.

---

## 1. Alcance y restricciones de diseño

Cualquier sugerencia aquí debe respetar:

| Restricción | Implicación práctica |
|-------------|----------------------|
| **Offline y determinista** | Todos los efectos nuevos deben salir del tiempo y hashes estables (como `blink_at()` y el público), sin RNG con estado ni dependencias de red. |
| **Sin dependencias de runtime pesadas** | No incrustar LLMs, motores de física externos, ni assets descargados. Reutilizar `rb-sim`, `rb-audio`, `rb-render`. |
| **Capas `rb-data → rb-comp → rb-ui → rb-app`** | La lógica de kits, equipos y mundo vive en `rb-data`/`rb-comp`; `rb-app` solo consume para render. |
| **Paquete de relatos aparte** | `contenido/relatos/` no se mezcla con `crates/`. |
| **Guardados JSON compatibles** | Campos nuevos opcionales con `Default`, para preservar idempotencia y compatibilidad de guardados existentes. |
| **Coherencia software ↔ GPU** | El rasterizador 3D por software (`crates/rb-render/src/raster3d.rs`) y el pipeline wgpu (`crates/rb-render/src/gpu.rs`) deben verse igual; cualquier efecto nuevo se calcula por vértice en CPU o se replica en WGSL. |

---

## 2. Estado actual ya implementado (no repetir como pendiente)

Verificado directamente en el código fuente actual:

### 2.1 Jugadores e indumentaria
- `Figure3D` lleva `wear: PlayerKit` (camiseta, short, medias, cuello, patrón, vivos), no solo `kit: Color`.  
  `crates/rb-app/src/scene3d.rs:34-56`, `:81-85` (`with_wear`).
- `MatchKitColors` resuelve los cuatro kits del partido (local, visitante, arqueros) con indumentaria completa derivada de `rb_data::TeamKits`.  
  `crates/rb-app/src/match_wire.rs:58-76`, `:121-140` (`for_match` / `with_preferences`).
- `player_kit(primary, spec)` construye `PlayerKit` usando `spec.secondary`, `spec.shorts`, `spec.socks`, patrón y trim reales del club.  
  `crates/rb-app/src/match_wire.rs:167-188`.
- `PlayerBuild` trae `hair`, `hair_style` (12 peinados), `beard` (7 barbas), `expression`, `blink`, `glove`, `boot`, `dorsal`.  
  `crates/rb-app/src/player_model.rs:401-443`.
- Parpadeo determinista por jugador: `blink_at(time, seed)` con período y desfase por dorsal.  
  `crates/rb-app/src/player_model.rs:385-397`.
- 3 físicos (`Ectomorph`/`Mesomorph`/`Endomorph`), 4 expresiones (`Neutral`, `Error`, `Goal`, `Tired`), rostro con ojos, párpados, cejas, nariz, labios, orejas, asimetría.  
  `crates/rb-app/src/player_model.rs:282-291`, `:451-552`, `:2492-...` (pelo/barba).
- LOD con fundido cruzado (`HIGH_DETAIL_THRESHOLD = 60.0`, `FADE_BAND = 8.0`).  
  `crates/rb-app/src/scene3d.rs:93-101` (`lod_fade`), `:108-134` (`shadow_extent`).

### 2.2 Estadio y escena 3D
- Escena 3D unificada para partido, repetición, festejo, tanda y entrenamiento.  
  `crates/rb-app/src/scene3d.rs`, `crates/rb-app/src/window_ui.rs` (`render_match`, `render_replay_framed`, `render_celebration`, `render_shootout`).
- `StadiumStyle` con `tiers`, `crowd_density`, `crowd_colors`, `ad_colors`, `floodlights`, `light_towers`, `upper_deck`, `tunnel`, `banners`, `end_stands`, `end_tiers`, `end_tier_rise`.  
  `crates/rb-render/src/stadium.rs:33-76`.
- Cielo con estrellas, nubes, luna, Vía Láctea, halo de torres de luz, tifo por sector, ola, banderas, carteles publicitarios.  
  `crates/rb-render/src/stadium.rs:288-...`, `:634-...` (`draw_crowd_face`).
- Césped con franjas de corte, desgaste, humedad, charcos, brillo.  
  `crates/rb-render/src/pitch.rs:1413-...` (`MowingStyle`, `draw_pitch_field_styled`).
- Arcos y banderines en 3D estáticos; red 3D reactiva al gol (`goal_net_mesh_reacting`) conectada a `NetReaction` del 2D.  
  `crates/rb-app/src/window_ui.rs:15184-15209`, `crates/rb-render/src/model3d.rs:327`, `:346`, `:448`, `:459`.
- Balón con LOD (`ball_mesh_lod`).  
  `crates/rb-render/src/model3d.rs:509`.
- Sombras proyectadas (6 elipses), de contacto (3 elipses) y reflejo en suelo (3 elipses del color del kit).  
  `crates/rb-render/src/fx.rs:493`, `:599`, `:678`.
- Estela del balón y polvillo de hierba.  
  `crates/rb-render/src/fx.rs:758`, `draw_grass_dust_styled`.

### 2.3 Clima y post-proceso
- Lluvia diagonal con salpicadura y nieve con vaivén en espacio de pantalla.  
  `crates/rb-render/src/weather.rs`.
- `PostStyle` con contraste, saturación, levante, calidez, viñeta, bloom, umbral de bloom. Estilos `cinematic()` y `graded()`.  
  `crates/rb-render/src/post.rs:20-75`.
- `PostUniforms` en WGSL con bloom, fade, atenuación de malla y tinte de clima; `GpuPostParams::with_bloom()`.  
  `crates/rb-render/src/gpu.rs:506`, `:543`, `:623-718`, `:722-836`.
- `gpu_post_for_match()` aplica bloom suave (0.35) en el camino GPU.  
  `crates/rb-app/src/window_ui.rs:15227-15234`.
- Expresiones reales en flujo de partido: `reaction_expression()` asigna `Expression::Error` (gol en contra, penal errado, tarjeta, etc.) y `Expression::Goal`.  
  `crates/rb-app/src/match_wire.rs:197-...`.

---

## 3. Brechas y sugerencias por categoría

### A. Calidad gráfica general

| # | Sugerencia | Por qué importa | Esfuerzo estimado | Archivos clave |
|---|------------|-----------------|-------------------|----------------|
| A1 | **Profundidad de campo (DOF) suave en tomas de celebración y primer plano** | Acerca el lenguaje cinematográfico a PES 2017/eFootball; enfoca al goleador y difumina el fondo. | Medio | `crates/rb-render/src/gpu.rs` (`PostUniforms`, `POST_WGSL`), `crates/rb-app/src/window_ui.rs` (`gpu_post_for_match`) |
| A2 | **Motion blur ligero en cámaras rápidas y repeticiones** | Da fluidez visual en transiciones de cámara y festejos. | Medio | `crates/rb-render/src/gpu.rs` (WGSL), `crates/rb-render/src/presentation.rs` (`celebration_camera`) |
| A3 | **Bloom HDR con downsample/upsample en vez de pasada simple de 8 muestras** | Los brillos de torres, charcos y reflectores sangran de forma más natural y no recortada. | Medio-Alto | `crates/rb-app/src/window_ui.rs:15229-15233`, `crates/rb-render/src/gpu.rs` |
| A4 | **Shadow mapping o shadow volumes para objetos 3D** (jugadores, arco, banderines, balón) | Las elipsas planas se ven bien a distancia, pero en cámaras cercanas los objetos "flotan" sin sombra real. | Alto | `crates/rb-render/src/fx.rs` (`draw_projected_shadow`, `draw_ground_contact_shadow`), `crates/rb-render/src/raster3d.rs` |
| A5 | **Reflejos en superficies brillantes** (arco, red, charcos evolucionados, césped húmedo) | El césped mojado y el arco reflejan el entorno; hoy solo hay reflejo de elipsas de color del kit en el suelo. | Medio | `crates/rb-render/src/fx.rs` (`draw_wet_sheen`, `draw_ground_reflection`), `crates/rb-render/src/pitch.rs` |

### B. Detalle del estadio

| # | Sugerencia | Por qué importa | Esfuerzo estimado | Archivos clave |
|---|------------|-----------------|-------------------|----------------|
| B1 | **Jumbotrón / marcador 3D en una tribuna de fondo** | Los juegos destacados muestran marcador, tiempo y escudo en el estadio, no solo en el HUD 2D. | Medio | `crates/rb-render/src/model3d.rs` (nueva malla), `crates/rb-render/src/stadium.rs` (`draw_stadium`), `crates/rb-render/src/text.rs` |
| B2 | **Público con siluetas orgánicas en gradas cercanas** | Hoy `draw_crowd_face` pinta asientos/píxeles proyectados; en tomas abiertas se lee como manchas de color. | Medio | `crates/rb-render/src/stadium.rs:672-...` (`draw_crowd_face`) |
| B3 | **Cuarto árbitro, fotógrafos, recogepelotas y mascotas** | Dan vida a la periferia del campo; ausentes del código actual. | Medio-Bajo | `crates/rb-render/src/stadium.rs`, `crates/rb-render/src/pitch.rs` (`draw_dugout`) |
| B4 | **Cuerpo técnico y suplentes animados en el banco** | `draw_dugout` pinta 5 siluetas fijas por banda; sin animación ni calentamiento. | Medio | `crates/rb-render/src/pitch.rs:2096-2300` (`draw_dugout`, `draw_technical_area`) |
| B5 | **Carteles publicitarios LED animados y rotación de anuncios** | Paleta fija de 4 colores (`ad_colors`) sin movimiento; falta vida comercial del estadio. | Medio-Bajo | `crates/rb-render/src/stadium.rs` (`ad_colors`, `ad_boards`) |
| B6 | **Humo / niebla volumétrica ligera en lluvia y noches frías** | Atmosfera de transmisión real; hoy el clima es lluvia/nieve proyectada en pantalla sin bruma. | Medio | `crates/rb-render/src/weather.rs`, `crates/rb-render/src/stadium.rs` (`draw_sky`) |
| B7 | **Confeti, serpentinas y humo de bengalas en festejos y presentación** | Ausentes del código; muy esperados en gol y apertura de partido. | Medio | `crates/rb-render/src/celebration.rs`, `crates/rb-app/src/window_ui.rs` (`render_celebration`) |

### C. Aspecto humano de los jugadores

| # | Sugerencia | Por qué importa | Esfuerzo estimado | Archivos clave |
|---|------------|-----------------|-------------------|----------------|
| C1 | **Nombre en la espalda + dorsal simplificado en LOD bajo** | El dorsal solo se dibuja en `PlayerDetail::High`; en LOD bajo (cámara de transmisión) no se ve número ni nombre. | Bajo-Medio | `crates/rb-app/src/player_model.rs` (`PlayerBuild.dorsal`, `:442`), `crates/rb-app/src/scene3d.rs` (`player_mesh_with_kit`) |
| C2 | **Suciedad y sudor deterministas por minutos, clima y acciones** | Barridas dejan barro; el esfuerzo y la lluvia dejan brillo en piel y kit. Falta totalmente. | Medio | `crates/rb-app/src/player_model.rs` (`PlayerBuild`), `crates/rb-render/src/fx.rs` (`draw_wet_sheen`) |
| C3 | **Accesorios: brazalete de capitán, parches, vendas, tobilleras, muñequeras** | Aportan identidad individual; hoy solo hay guantes y botines por paleta. | Bajo-Medio | `crates/rb-app/src/player_model.rs` (`PlayerBuild`), `crates/rb-render/src/model3d.rs` |
| C4 | **Más expresiones faciales** (frustración, sorpresa, celebración específica, rival recibiendo gol) | Hoy solo 4 expresiones; `Expression::Error` sí se usa en flujo real, pero faltan matices. | Bajo-Medio | `crates/rb-app/src/player_model.rs:282-291` (`Expression`), `crates/rb-app/src/match_wire.rs` (`reaction_expression`) |
| C5 | **Variedad de aspecto ampliada** (calvicie, canas, edades muy diferenciadas, pelo teñido) | 12 peinados × 7 barbas es bueno, pero se puede enriquecer sin romper el estilo low-poly. | Bajo-Medio | `crates/rb-app/src/player_model.rs:421-428` (`hair`, `hair_style`, `beard`) |

### D. Animación y rig

| # | Sugerencia | Por qué importa | Esfuerzo estimado | Archivos clave |
|---|------------|-----------------|-------------------|----------------|
| D1 | **Poses de descanso más variadas** (manos en caderas, jadeo, ajustarse medias) | El reposo con respiración ya existe; sumar gestos de cansancio reales da más humanidad. | Medio | `crates/rb-app/src/player_rig.rs`, `crates/rb-app/src/player_layers.rs` (`LocomotionState`) |
| D2 | **Celebraciones por tipo de gol y reacción del rival** | El festejo ya tiene cámara y convergencia, pero el rival sigue con expresión de partido normal. | Medio | `crates/rb-app/src/window_ui.rs:13962-13965` (`build.expression` en festejo), `crates/rb-render/src/celebration.rs` |
| D3 | **Fintas y gestos de técnica individual ampliados** | Ya hay `FeintKind`/`FeintMotion`; se pueden sumar más categorías y transiciones. | Medio | `crates/rb-app/src/player_layers.rs` |

### E. Efectos especiales y clima

| # | Sugerencia | Por qué importa | Esfuerzo estimado | Archivos clave |
|---|------------|-----------------|-------------------|----------------|
| E1 | **Charcos que evolucionan con el partido** | Hoy la humedad es global (`surface_for_weather`); charcos localizados por zona de juego dan realismo. | Medio | `crates/rb-render/src/pitch.rs` (`SurfaceStyle`), `crates/rb-render/src/fx.rs` (`draw_wet_sheen`) |
| E2 | **Viento afectando red, banderas y tifo** | Las banderas y el tifo son estáticos o solo por hash; el viento los animaría orgánicamente. | Medio | `crates/rb-render/src/stadium.rs` (banderas, tifo), `crates/rb-render/src/model3d.rs` (`corner_flag_mesh`) |
| E3 | **Flash de cámaras de tribuna en goles** | Detalle de transmisión que resalta el momento del gol. | Bajo | `crates/rb-render/src/presentation.rs` (`draw_goal_flash`), `crates/rb-render/src/stadium.rs` |

### F. UI y presentación

| # | Sugerencia | Por qué importa | Esfuerzo estimado | Archivos clave |
|---|------------|-----------------|-------------------|----------------|
| F1 | **Cámaras de transmisión tipo broadcast con cortes y primeros planos** | Ya existe `CameraShot`; se pueden definir más planos preestablecidos y transiciones suaves. | Medio | `crates/rb-app/src/window_ui.rs` (`CameraShot`, `render_match`), `crates/rb-render/src/presentation.rs` |
| F2 | **Repeticiones con ángulos múltiples y LOD forzado alto** | La repetición ya usa `Scene3D`; se puede añadir selección de cámara y zoom en el goleador. | Medio | `crates/rb-app/src/window_ui.rs:13740-13905` (`render_replay_framed`) |
| F3 | **Pantalla de equipaciones con vista previa 3D del kit completo** | `kit_setup.rs` ya permite editar kits; una vista previa 3D del jugador con el kit elegido cierra el círculo. | Medio | `crates/rb-app/src/kit_setup.rs`, `crates/rb-app/src/scene3d.rs` |

---

## 4. Roadmap por fases

### Fase 1 — Alto impacto, bajo costo (no rompe determinismo ni guardados)
1. **Nombre en la espalda + dorsal en LOD bajo** (`C1`). Campo `name` opcional en `PlayerBuild` con `Default`; en `PlayerDetail::Low` dibujar rectángulo con número grande.
2. **DOF suave en celebraciones y primer plano** (`A1`). Campo opcional en `PostUniforms`/`GpuPostParams`; usar en `gpu_post_for_match` para cámaras cercanas.
3. **Público con siluetas orgánicas en gradas cercanas** (`B2`). En `draw_crowd_face`, cuando un asiento se proyecta grande, dibujar cabeza+trozos con hashes deterministas.
4. **Jumbotrón/marcador 3D sencillo** (`B1`). Nueva malla en `model3d.rs` colocada sobre una tribuna de fondo; render de tiempo y marcador con `text.rs`.

### Fase 2 — Medio impacto
5. **Suciedad y sudor deterministas** (`C2`). Capas de color sobre kit y piel según minutos, lluvia y barridas.
6. **Accesorios y más expresiones** (`C3`, `C4`). Brazalete de capitán, parches, vendas, tobilleras; expresiones de frustración y sorpresa.
7. **Cuerpo técnico y suplentes animados en el banco** (`B4`). `draw_dugout` con figuras en movimiento cíclico.
8. **Cuarto árbitro, fotógrafos, recogepelotas** (`B3`). Figuras simples en zonas correspondientes del estadio.
9. **Carteles LED animados** (`B5`). Variar marca ficticia por sector/tiempo con transiciones LED.
10. **Confeti / humo de bengalas en festejo** (`B7`). Sistema de partículas simple determinista.

### Fase 3 — Mayor esfuerzo (evolución del motor)
11. **Shadow mapping / shadow volumes** (`A4`). Requiere cambios en `raster3d.rs` y coherencia con el pipeline GPU.
12. **Bloom HDR con downsample/upsample** (`A3`). Pasada intermedia de textura.
13. **Motion blur** (`A2`). Vector de velocidad por objeto o por cámara.
14. **Charcos localizados y viento en red/banderas** (`E1`, `E2`).
15. **PBR / texturas externas y modelos de alta poligonalía** — requeriría evolucionar el modelo procedural actual y gestionar assets, rompiendo en parte el diseño "todo generado". Evaluar solo si se acepta salir del alcance actual.

---

## 5. Cómo validar cada cambio

- **Determinismo:** ejecutar `cargo test --offline` y verificar que las pruebas de mallas, redes y público siguen pasando (`goal_net_mesh_reacts_to_the_goal_and_returns`, `floodlight_bloom_is_contained`, `bloom_is_clamped_and_packed_for_the_shader`, etc.).
- **Compatibilidad de guardados:** nuevos campos en `PlayerBuild`, `StadiumStyle`, `PostUniforms` etc. deben ser `Option<T>` o tener `Default` implementado, para que JSON antiguos sigan cargando.
- **Coherencia software ↔ GPU:** cualquier efecto nuevo de iluminación o ropa debe compararse en el rasterizador por software (`raster3d.rs`) y en WGSL (`POST_WGSL` en `gpu.rs`).
- **Renderización:** revisar capturas en `docs/media/` (`match_play.png`, `match_late.png`, `celebration.png`, `training.png`) antes y después para confirmar mejora visual sin regresiones.

---

## 6. Conclusión

Rustball ya tiene una base gráfica sólida y muy por encima de lo que describe `docs/REFERENCIAS_VISUALES.md`: kits con secundario real, indumentaria completa en 3D, red 3D reactiva, bloom en GPU, parpadeo determinista, 12 peinados × 7 barbas, expresiones reales en flujo de partido, tribunas de fondo y público con tifo por sector.

**Se puede seguir mejorando significativamente** hacia el nivel de los juegos destacados del rubro. Las mejoras de mayor valor y menor riesgo son: nombre en la espalda con dorsal en LOD bajo, DOF en tomas cercanas, siluetas de público cercanas y marcador 3D en el estadio. Para alcanzar la fidelidad fotorrealista de PES 2017/FIFA haría falta eventualmente texturas, modelos de alta poligonalía, shadow mapping y PBR, lo que implicaría evolucionar el motor más allá de su diseño procedural y offline actual.

Este documento es solo una revisión y recomendación. No se ha modificado ningún archivo de `crates/`.
