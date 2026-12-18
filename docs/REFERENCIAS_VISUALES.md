# Referencias visuales · PES 2017 → Rustball

> **Documento histórico (18/12/2026).** Es un análisis de brechas visuales al
> momento de escribirse; varias propuestas ya se implementaron (patrón y
> secundario de equipación, festejos por situación, expresiones y LOD, red 3D).
> Las capturas propias vigentes se regeneran con
> `cargo run -p rb-app -- snapshot target\shots_final` y se copian a `docs/media/`.

Análisis de las capturas locales de **PES 2017** (`E:\Projects\PES\PES 2017\shots`)
comparadas con las capturas propias de **Rustball** (`docs/media/` y la salida de
`snapshot`) para proponer mejoras concretas de **aspecto y animación de los
jugadores**, implementables en `rb-render` / `rb-app`.

**Regla legal aplicada:** las capturas de PES son referencia local y **no se
incluyen** en el repositorio ni en `docs/media`. Este documento sólo describe
observaciones; no se copian imágenes, modelos, texturas, kits ni escudos de
Konami. Todo lo propuesto se construye con geometría, colores y datos propios de
Rustball (el marco legal completo está en [DATOS_REALES.md](DATOS_REALES.md)).

## Leyenda

| Marca | Significado |
|---|---|
| **[V]** | Verificado: se vio en una imagen local o se leyó en el código citado. |
| **[I]** | Inferido: conclusión razonada a partir de la evidencia, sin confirmación directa. |
| **[NV]** | No verificado: información externa que no se pudo comprobar en esta sesión. |

Las rutas de código son relativas a `rustball\crates\`; las capturas de PES son
relativas a `E:\Projects\PES\PES 2017\shots\` y las de Rustball a `rustball\`.

---

## 0. Resumen ejecutivo

Se analizaron **más de 30 capturas** de PES 2017 (cinemáticas de intro, menús,
pantallas de configuración y **una sola captura dentro del partido**) y las
**12 capturas de partido de Rustball** de `docs/media/` más las capturas
generadas por `snapshot`. Las cinco mejoras de mayor valor son:

1. **Kit con identidad:** usar el color secundario que ya está en los datos
   (`TeamColors.secondary`) para mangas, medias, short y franjas, y sumar un
   patrón procedural por equipo (rayas verticales, aros, banda). Hoy el jugador
   es de un solo color con variaciones de brillo.
2. **Dorsal legible en 3D:** el número de la espalda es un panel rectangular sin
   dígitos; PES muestra nombre y número grandes en la espalda y el short. Se
   puede dibujar con glifos propios del módulo `text`.
3. **Un solo modelo de jugador en todos los modos:** el partido usa mallas 3D,
   pero el festejo y la repetición vuelven al sprite 2D, con otras proporciones.
   Además el árbitro sigue siendo un disco 2D entre jugadores 3D.
4. **Animación con anticipación, seguimiento y aterrizaje:** el remate arranca
   sin preparación visible, la estirada del arquero termina en el aire y el
   festejo tiene sólo dos estilos aplicados al sprite 2D.
5. **Cabeza y torso que siguen la jugada, y silueta legible a distancia:** la
   cabeza no gira hacia el balón y la mayor parte de los jugadores del plano de
   transmisión cae por debajo del umbral de detalle alto (60 px), quedando como
   palitos.

---

## 1. Material, método y límites

### 1.1 Capturas de PES 2017 analizadas

`shots\` es el material de una sesión de modding y pruebas de input: **casi todo
son cinemáticas de intro, menús y pantallas de configuración**. Las capturas
citadas en este documento:

| Imagen | Qué muestra |
|---|---|
| `b_00_base.png` | **Única captura dentro del partido**: saque de esquina, tres jugadores con el kit del Barcelona cerca del banderín, cámara baja. |
| `sp_01.png` | Cinemática: Messi caminando sobre el césped, estadio nocturno lleno. |
| `sp_02.png` | Cinemática: festejo grupal de Suárez y compañeros, fondo desenfocado. |
| `sp_03.png` | Cinemática: jugador corriendo de espaldas, motion blur en brazos. |
| `sp_04.png` | Cinemática: arquero en el suelo tras la estirada, red del arco en primer plano. |
| `esc_3.png`, `seq_02.png`, `tk_base.png` | Retratos/planos cortos de Messi y Piqué (rostro, pelo, barba, luz). |
| `seq_01.png` | Jugadores corriendo/rematando con blur de movimiento. |
| `menu.png`, `menu2.png`, `menu_crop.png`, `menu2_crop.png`, `t1.png` | Planos de estadio (Camp Nou) de la intro/menú. |
| `probe_01.png` | Pantalla de título PES 2017 (versión 1.01.00). |
| `settings_main.png`, `dropdown.png`, `game2.png` | Configuración de PES y ventana del juego en negro (captura fallida de D3D). |

Las demás capturas de `shots\` son duplicados o pantallas de menú equivalentes
(se agruparon por hash MD5); no aportan información nueva sobre los jugadores.

### 1.2 Capturas de Rustball analizadas

`docs/media/`: `match_play.png`, `match_kickoff.png`, `match_attack.png`,
`match_late.png`, `moments.png`, `celebration.png`, `setpiece.png`,
`shootout.png`, `replay.png`, `training.png` (todas 1280×720).
Además `docs/media/players3d.png` (plano general con jugadores 3D) y
`docs/media/replay.png` (misma vista en 1280×720).

### 1.3 Método

1. Lectura de cada imagen con `read_image`, y en los casos donde el detalle no
   se distinguía, recorte ampliado (NEAREST) de la zona de jugadores para
   inspección visual.
2. Lectura del código de `rb-render`/`rb-app` para confirmar qué produce cada
   rasgo observado.
3. Medición indicativa de paleta con Python 3.14 + Pillow 12.3 + numpy 2.5.3
   (ver anexo A): saturación media, colores únicos y cobertura de césped.
4. Agrupación de duplicados de `shots\` por hash MD5.

### 1.4 Límites de la comparación

- **No hay captura del HUD de partido de PES** en `shots\`: no se puede comparar
  el marcador, el radar ni el menú de pausa in-game. Sólo hay cinemáticas,
  menús y una jugada de esquina.
- **No hay material de FIFA** en el workspace [NV]: este documento se limita a
  PES 2017.
- La comparación es entre un renderizador de software estilizado (Rustball) y un
  AAA fotogramétrico (PES 2017, Fox Engine): el objetivo no es igualar fidelidad,
  sino cerrar brechas concretas de legibilidad, identidad y coherencia de
  animación.
- Las métricas de paleta son indicativas: las imágenes tienen resoluciones
  distintas (640×480 PES, 1280×720 Rustball) y la iluminación nocturna del
  estadio de PES baja la saturación media de cuadro completo.

---

## 2. Observaciones sobre PES 2017

Cada observación cita la imagen donde se vio. Son observaciones de apariencia y
comportamiento; no se extrajo ningún asset.

### O1. Los kits tienen dos o más colores y patrón orientado al club [V]

Evidencia: `menu_crop.png` (jugador del Barcelona con rayas verticales azul/rojo y
mangas azules; jugador del Arsenal con camiseta roja y **mangas blancas**),
`b_00_base.png` (rayas azul/rojo, cuello y detalles amarillos), `sp_02.png`
(rayas + acentos amarillos en nombre y botines). El short y las medias no
reptien el color de la camiseta: cambian de tono y a veces de color.

### O2. Dorsal y nombre son legibles a distancia de juego [V]

Evidencia: `b_00_base.png`, plano de esquina: en la espalda se lee `SUÁREZ` y el
`9` en amarillo, y el short tiene su propio número. En `sp_02.png` se repite el
mismo esquema (`SUÁREZ 9`). El número es grande, contrastante y está orientado
con el cuerpo, no es una mancha.

### O3. Proporciones realistas con volumen muscular y hombros [V]

Evidencia: `menu_crop.png` y `sp_02.png`. La cabeza mide aproximadamente un
octavo de la altura total; se distinguen cuello, trapecio, deltoides, bíceps y
antebrazo; las piernas tienen muslo, rodilla, gemelo y tobillo, con la media
ajustada a la pantorrilla. El torso no es un prisma: la cintura es más angosta
que el pecho.

### O4. La carrera inclina el cuerpo y acompaña con los brazos [V]

Evidencia: `sp_03.png` (jugador corriendo de espaldas: tronco adelantado, codos
flexionados, brazos en contrafase) y `seq_01.png` (arranque/remate con blur). La
inclinación crece con la velocidad y el apoyo del pie se lee claro.

### O5. El reposo y el caminar no son rígidos [V]

Evidencia: `sp_01.png` (Messi caminando: brazos relajados con leve flexión, cabeza
que acompaña el paso, peso cambiando de pierna). No es una pose congelada: el
cuerpo se mueve incluso a baja velocidad.

### O6. Festejo grupal con puesta en escena y desenfoque [V]

Evidencia: `sp_02.png`: varios compañeros se acercan al goleador con los brazos
abiertos; el primer plano (brazo del jugador más cercano) está desenfocado y el
fondo también, dirigiendo la mirada al grupo. En `b_00_base.png` los compañeros
rodean al que festeja.

### O7. La estirada del arquero se lee por la silueta completa [V]

Evidencia: `sp_04.png`: el arquero está en el suelo, extendido, y la red del arco
en primer plano da profundidad. El cuerpo entero (no sólo las manos) acompaña la
estirada.

### O8. Los rostros tienen estructura facial reconocible [V]

Evidencia: `esc_3.png`, `seq_02.png`, `tk_base.png`: cejas, párpados, nariz con
puente y aleta, boca, mentón, orejas, pelo con volumen y barba. La iluminación
marca pómulos y mandíbula; no son caras planas.

### O9. Las sombras son largas, suaves y coherentes con la luz [V]

Evidencia: `b_00_base.png`: las sombras de los jugadores se alargan sobre el
césped hacia el mismo lado, con penumbra; el césped muestra franjas de corte y
zonas iluminadas por los focos. No son óvalos oscuros pegados a los pies.

### O10. El césped tiene textura, desgaste y variación de color [V]

Evidencia: `b_00_base.png` y `sp_01.png`: franjas de corte alternadas, manchas de
desgaste cerca del área, brillo de césped mojado y diferencia de tono entre el
centro y la zona de sombra del estadio.

### O11. La cámara cambia de registro según el momento [V]

Evidencia: las cinemáticas `sp_01`–`sp_04`, `esc_3` y `seq_02` usan planos muy
cercanos, angulares y con profundidad de campo; `b_00_base.png` usa un plano de
juego más amplio y bajo. No hay un único encuadre para todo.

### O12. Motion blur en las acciones rápidas [V]

Evidencia: `sp_03.png` (brazos y piernas con estela) y `seq_01.png` (jugadores y
balón con desenfoque direccional). El blur no tapa la silueta: refuerza la
velocidad.

### O13. La tribuna es densa y está integrada por luz y color [V]

Evidencia: `t1.png`, `menu2.png` y el fondo de `sp_02.png`: tribunas llenas con
mosaico de colores del club, banderas y carteles; en los planos cinematográficos
el fondo se desenfoca en vez de competir con el jugador.

---

## 3. Observaciones sobre Rustball

Cada observación cita la captura y el código que la produce.

### R1. Conviven dos modelos de jugador: malla 3D en el partido y sprite 2D en festejo/repetición [V]

Evidencia: `match_play.png` vs. `replay.png`/`celebration.png` (recorte
ampliado): en el partido los jugadores son mallas 3D con z-buffer
(`window_ui.rs:8332-8416`), mientras que el festejo y la repetición vuelven a
`draw_players` con sprites 2D (`window_ui.rs:7767-7814`,
`pitch.rs:1593-1613`). El sprite 2D tiene cabeza circular grande con casco de
pelo y torso triangular; la malla 3D tiene silueta de hombros y piernas
articuladas. El mismo jugador cambia de aspecto según el modo.

### R2. El kit de campo es de un solo color (más el del arquero) [V]

Evidencia: recorte de `match_play.png`: camiseta, short y medias azules con
distinto brillo, sin segundo color. Código: `window_ui.rs:3853-3864` usa sólo
`colors.primary` o `colors.goalkeeper`; `player_model.rs:408-414` deriva short
(`kit.shade(0.60)`), medias (`kit.shade(1.02)`) y cuello (`kit.lerp(WHITE, 0.72)`)
del único color. Los datos ya tienen `secondary` (`rb-data/src/model.rs:338-345`)
y una paleta de kits por club (`rb-data/src/import.rs:123-146`), pero el
secundario no llega al partido.

### R3. El dorsal 3D no son dígitos: es un panel rectangular [V]

Evidencia: recorte de `players3d.png`/`match_play.png`: en la espalda se ve un
rectángulo claro, sin número reconocible. Código: `player_model.rs:460-467`
agrega un cuboide fino de 0.012 × 0.070 × 0.092 m con color contrastante. El
sprite 2D sí escribe el dorsal con `text::draw_text` (`sprite.rs:310-327`): la
capacidad existe, pero no se usa en la malla 3D.

### R4. La mayoría de los jugadores del plano de transmisión se dibujan en detalle bajo [V]

Evidencia: `players3d.png` (recorte): los jugadores lejanos se ven como palitos
de 1-2 px de ancho, sin piernas ni brazos legibles. Código:
`player_model.rs:174-223`: `PlayerDetail::High` recién a partir de 60 px de alto
proyectado; los segmentos de miembro bajan de 6 a 4 lados y la cabeza de 8 a 6.
En `match_kickoff.png` (1280×720) las figuras de campo medidas por color de kit
dan 42-61 px de alto: casi todas quedan en `Low`.

### R5. La cabeza no sigue el balón [V]

Evidencia: `moments.png`, `match_play.png`: los jugadores miran siempre hacia
adelante del cuerpo. Código: `player_rig.rs:542-547` calcula la cabeza como
`chest + offset` (con `twist * 0.01`), sin objetivo de mirada; la malla de cabeza
se construye con anillos horizontales fijos (`player_model.rs:551-606`).

### R6. El reposo se mueve muy poco [V]

Evidencia: `match_kickoff.png` (los jugadores quietos se ven rígidos, como
maniquíes). Código: `player_rig.rs:522-536`: el micro-balanceo del reposo es de
0.012 m y la respiración de 0.006 m; el resto del rig es estático.

### R7. La estirada del arquero no tiene aterrizaje ni recuperación [V]

Evidencia de código: `player_rig.rs:709-738`: `SimPose::Dive` pone
`contact = [0, 0]`, extiende el cuerpo y suma `lift`, pero no define fase de
caída, contacto con el suelo ni levantada. En las capturas (`shootout.png`,
`match_play.png`) la estirada se ve como cuerpo inclinado y no se observa la
recuperación [I]: el plano general no permite confirmarlo, pero el rig no la
tiene modelada.

### R8. El remate no anticipa: arranca y se extiende [V]

Evidencia: `match_attack.png`/`moments.png` no se distingue el golpe: la pierna
aparece extendida. Código: `player_rig.rs:630-666`: el remate interpola la
extensión con `smoothstep(intensity)` y un factor de recuperación, pero no hay
pose de preparación (pierna atrás, torso girado) antes del impacto.

### R9. El festejo tiene dos estilos y se aplica sólo al sprite 2D [V]

Evidencia: `celebration.png`: un jugador con brazos arriba corriendo; el resto
queda quieto. Código: `presentation.rs:66-166`: `CelebrationStyle` tiene
`ArmsUp` y `RunInCircle`, y `celebrate_player` modifica un `PlayerSprite` 2D
(`arm_raise`, `lift`, `lean`, `stride`). Las mallas 3D del partido no participan
del festejo.

### R10. El árbitro es una figura 2D entre jugadores 3D [V]

Evidencia: serie de `match_play.png`/`players3d.png`: el árbitro se ve como un
disco oscuro con aro amarillo, sin cuerpo. Código: `pitch.rs:1380-1413`:
`draw_referee` usa `fill_circle`, `draw_circle` y un brazalete; se dibuja desde
`draw_pitch_details_with` (`pitch.rs:1424-1436`) antes de las mallas 3D.

### R11. La paleta del partido es muy saturada y plana frente a PES [V]

Medición (anexo A): saturación media del cuadro 0.63-0.65 en las capturas de
partido de Rustball contra 0.28 en `b_00_base.png`; colores únicos (muestreo de
1 de cada 7 píxeles) 5.2k-6.2k contra 16.8k. El césped ocupa 0.58-0.74 del cuadro
en Rustball contra 0.35 en la jugada de PES (la cámara de PES está más baja y
cerca, y el estadio ocupa más cuadro).

### R12. La sombra en escala de partido se lee como un óvalo compacto bajo los pies [V]

Evidencia: recorte de `moments.png`: una elipse oscura pegada a los pies, con
borde relativamente definido, frente a la sombra alargada y suave de PES
(`b_00_base.png`). Código: `fx.rs:432-491`: `draw_projected_shadow` arma cuatro
capas más un núcleo de contacto; a la escala del plano general las capas se
superponen casi en el mismo píxel y pierden la penumbra.

### R13. La cámara del partido ya imita el plano bajo de PES, pero no hay cortes cinematográficos [V]

Evidencia: `match_play.png` (cámara baja de transmisión). Código:
`window_ui.rs:10585-10720`: hay cuatro modos (`Broadcast`, `Close`,
`FollowPlayer`, `Dynamic`) con seguimiento suavizado y lente larga. En cambio, el
festejo mezcla a esa misma cámara con `celebration_camera` sobre sprites 2D
(`window_ui.rs:7780-7785`), sin un corte a un plano cercano del modelo 3D.

### R14. Hay post-proceso, pero no desenfoque de profundidad ni motion blur [V]

Evidencia: `replay.png` y `celebration.png` tienen el fondo tan nítido como el
jugador. Código: `post.rs:152` (`apply_post`) ofrece viñeta, corrección de color
y bloom; no hay DOF ni blur direccional. `fx.rs` sí tiene neblina, rastro de
balón y sombras.

### R15. El estadio y el césped ya tienen una base rica [V]

Evidencia: `match_play.png`, `players3d.png`: cielo nocturno, tribunas con
público, banderas y carteles publicitarios, líneas y franjas del césped.
Código: `stadium.rs:203-1110` (cielo, estrellas, nubes, luna, tribunas, túnel,
banderas, carteles, focos) y `pitch.rs` (cancha). Las brechas frente a PES están
principalmente **en el jugador**, no en el escenario.

---

## 4. Comparación por aspecto

| Aspecto | PES 2017 (referencia) | Rustball hoy | Brecha |
|---|---|---|---|
| Kit | Dos o más colores y patrón de club (O1) | Un color + brillos (R2) | Alta |
| Dorsal | Nombre y número legibles en espalda y short (O2) | Panel sin dígitos en 3D (R3) | Alta |
| Silueta | Volumen muscular, hombros, cuello (O3) | Loft correcto de cerca, palitos de lejos (R4) | Media |
| Coherencia de modelo | Un modelo en juego y cinemáticas | 3D en partido, 2D en festejo/repetición (R1) | Alta |
| Reposo | Peso cambiando, brazos vivos (O5) | Casi rígido (R6) | Media |
| Carrera | Inclinación y brazos en contrafase (O4) | Ya hay zancada con fase de vuelo y contrafase (`player_rig.rs:428-619`) | Baja |
| Remate | Preparación → impacto → seguimiento (O4/O7) | Sin anticipación (R8) | Media |
| Estirada del arquero | Silueta completa y caída (O7) | Sin aterrizaje (R7) | Media |
| Festejo | Grupal, con estilos y cámara (O6) | 2 estilos, sólo 2D (R9) | Media |
| Cabeza/mirada | Los jugadores siguen la jugada (O3) | Cabeza fija al torso (R5) | Media |
| Sombras | Largas, suaves, coherentes (O9) | Óvalo compacto en partido (R12) | Baja-media |
| Iluminación/atmósfera | Luz de estadio + DOF (O11/O13) | Post-proceso sin DOF (R14) | Media |
| Cámara | Registro cinematográfico y de juego (O11) | Cuatro cámaras de juego, sin cortes cinemáticos (R13) | Media-baja |
| Árbitro | Integrado al mundo (O3) | Disco 2D entre mallas 3D (R10) | Alta (barata) |
| Césped/tribuna | Textura y desgaste (O10/O13) | Base rica y estilizada (R15) | Baja |

---

## 5. Lista priorizada de mejoras

Prioridad por **valor visible / esfuerzo**. La columna "Evidencia" remite a las
observaciones de arriba; "Dónde" a los archivos a tocar.

### P0 · Naturaleza del jugador (mayor impacto)

1. **Kit multicolor y patrón procedural por equipo** (O1, R2)
   - Usar `TeamColors.primary` **y** `secondary` para camiseta, mangas, cuello,
     short y medias; paleta por equipo en vez de derivar todo de un color.
   - Patrón elegido por hash del nombre del club: rayas verticales, aros, banda
     diagonal, mangas contrastantes. Se implementa en la closure de color del
     loft del torso (`player_model.rs:444-458`) y en short/medias
     (`player_model.rs:469-520`), pasando un `KitStyle` en `PlayerBuild`.
   - Dónde: `crates/rb-app/src/player_model.rs`, `crates/rb-app/src/window_ui.rs`
     (`kit_color` → `kit_palette`), `crates/rb-data/src/model.rs`.
   - Esfuerzo: M. Verificación: test unitario de que dos equipos con el mismo
     `primary` y distinto `secondary` producen mallas distintas; captura de
     `match_play.png` regenerada.

2. **Dorsal y nombre con dígitos reales en la malla 3D** (O2, R3)
   - Reutilizar los glifos de `rb-render::text` proyectados como quads sobre la
     espalda (o generar los dígitos como geometría de 7 segmentos) en color
     contrastante; repetir el número en el short.
   - Dónde: `crates/rb-app/src/player_model.rs` (sección del número,
     `460-467`), `crates/rb-render/src/text.rs`.
   - Esfuerzo: M. Verificación: test que cuente píxeles contrastantes en la
     espalda y compare dos dorsales distintos; snapshot.

3. **Unificar el modelo: el festejo y la repetición usan la misma malla 3D del partido** (O3, R1)
   - Extraer el dibujado de jugadores 3D de `window_ui.rs:8332-8416` a una función
     reutilizable y llamarla también en `render_celebration` y la repetición, en
     lugar de `draw_players` 2D (`window_ui.rs:7814`).
   - Dónde: `crates/rb-app/src/window_ui.rs`, `crates/rb-app/src/player_anim.rs`.
   - Esfuerzo: M. Verificación: `replay.png` y `celebration.png` muestran la
     misma silueta que `match_play.png`.

4. **Árbitro y jueces de línea con la misma malla de jugador** (O3, R10)
   - Reemplazar el disco de `draw_referee` (`pitch.rs:1380-1413`) por una malla
     3D con kit negro y vivos amarillos (reusar `player_model::player_mesh` con
     `PlayerBuild` de árbitro). Agregar dos jueces de línea opcionales.
   - Dónde: `crates/rb-render/src/pitch.rs`, `crates/rb-app/src/window_ui.rs`.
   - Esfuerzo: S-M. Verificación: `players3d.png` ya no muestra un disco plano;
     test de que el árbitro usa la misma función de malla que los jugadores.

5. **Animación con anticipación, seguimiento y aterrizaje** (O4, O6, O7, R7, R8, R9)
   - Remate: preparación (pierna atrás, torso girado, brazo opuesto) antes del
     `smoothstep` de extensión; el seguimiento ya existe vía `action_weight`.
   - Estirada: tres fases (impulso, vuelo, caída/contacto y levantada) con
     `contact` creciente al aterrizar y una pose de recuperación.
   - Festejo: sumar variantes (arrollillarse, rodillas, abrazo grupal) y aplicar
     la pose al rig 3D, no sólo al sprite 2D.
   - Dónde: `crates/rb-app/src/player_rig.rs` (`action_rig`, `709-738`),
     `crates/rb-render/src/presentation.rs`.
   - Esfuerzo: M-L. Verificación: tests de rig (el primer cuadro del remate no
     salta a la extensión máxima; la estirada termina con `contact > 0` y
     pelvis baja), más capturas.

### P1 · Legibilidad y expresión

6. **Cabeza y hombros que siguen el balón** (O3, R5)
   - Objetivo de mirada: yaw/pitch acotados hacia el balón (o el rival más
     cercano) aplicados al loft de cabeza alrededor del cuello; el torso gira
     escalonado respecto de la pelvis al girar.
   - Dónde: `crates/rb-app/src/player_rig.rs` (`542-547`),
     `crates/rb-app/src/player_model.rs` (`551-606`).
   - Esfuerzo: M. Verificación: test de que la cabeza apunta al balón en dos
     posiciones distintas y no lo hace cuando está de espaldas al límite.

7. **Silueta legible a distancia: subir el umbral de LOD o agregar detalle medio** (O3, R4)
   - Medido: la mayoría de los jugadores del plano general mide 42-61 px, justo
     por debajo de `HIGH_DETAIL_THRESHOLD = 60` (`player_model.rs:182`). Propuesta:
     un nivel `Medium` que mantenga 6 segmentos en miembros y cabeza sin cara, o
     bajar el umbral a ~35 px con presupuesto medido.
   - Dónde: `crates/rb-app/src/player_model.rs`.
   - Esfuerzo: S-M. Verificación: benchmark de `rb-render/examples/render_bench.rs`
     antes/después y captura comparada.

8. **Sombras más largas y suaves en el plano de partido** (O9, R12)
   - Aumentar capas y separación de penumbra, bajar la opacidad del núcleo,
     sumar una elipse de oclusión de contacto y hacer que la longitud dependa del
     ángulo de la luz del estadio; dos luces (focos opuestos) como sombras
     superpuestas tenues.
   - Dónde: `crates/rb-render/src/fx.rs:432-491`,
     `crates/rb-app/src/window_ui.rs` (llamada).
   - Esfuerzo: S. Verificación: test de que la sombra proyectada es más ancha que
     la figura y de opacidad decreciente; captura.

9. **Cortes cinematográficos en gol, repetición y tanda** (O11, O13, R13)
   - Al gol: corte a plano cercano 3D del goleador (usar `celebration_camera`
     pero sobre la malla), cámara lenta y viñeta; en la repetición, cámara lateral
     baja que sigue al balón.
   - Dónde: `crates/rb-app/src/window_ui.rs` (`render_celebration`,
     `10585-10720`), `crates/rb-render/src/presentation.rs`.
   - Esfuerzo: M. Verificación: captura de `celebration.png` y `replay.png`.

10. **Desenfoque de profundidad y motion blur livianos** (O11, O12, R14)
    - DOF aproximado: desenfocar la capa de tribuna (ya se dibuja aparte) con un
      blur radial o por bandas Y antes de componer; en repetición, ghosting de
      posiciones anteriores para jugadores a alta velocidad.
    - Dónde: `crates/rb-render/src/post.rs:152`, `crates/rb-render/src/stadium.rs`,
      `crates/rb-app/src/window_ui.rs`.
    - Esfuerzo: M. Verificación: test de que el fondo tiene menor varianza local
      que el jugador; captura.

### P2 · Pulido

11. **Paleta y atmósfera más cercanas a PES** (R11)
    - Bajar la saturación del césped y de los kits (~10-20 %), subir apenas el
      contraste tonal y reforzar la neblina aérea. Medido: saturación media 0.65
      vs 0.28 en PES.
    - Dónde: `crates/rb-render/src/pitch.rs`, `crates/rb-render/src/stadium.rs`,
      `crates/rb-render/src/post.rs`. Esfuerzo: S.

12. **Manchas de desgaste y textura en el césped** (O10, R15)
    - Ruido determinista de baja frecuencia sobre las franjas de corte, más
      desgaste en áreas y zonas de mucha carrera; ya existen franjas.
    - Dónde: `crates/rb-render/src/pitch.rs`. Esfuerzo: M.

13. **Media y botín con identidad** (O1)
    - Medias con banda y color propio (hoy `kit.shade(1.02)`), botines con paleta
      por equipo (ya hay `boot_palette` por jugador). Dónde:
      `crates/rb-app/src/player_model.rs`. Esfuerzo: S.

14. **Micro-movimientos de reposo y respiración por jugador** (O5, R6)
    - Subir la amplitud del balanceo y la respiración, con fase propia por
      dorsal (ya existe desfase por `key`), y un pequeño cabeceo al mirar el
      balón. Dónde: `crates/rb-app/src/player_rig.rs:522-536`. Esfuerzo: S.

15. **Guantes, cuello y detalles del arquero en todos los LOD** (O7)
    - El arquero es el jugador con más pose distintiva; mantener guantes y
      manga larga visibles incluso en detalle bajo. Dónde:
      `crates/rb-app/src/player_model.rs`. Esfuerzo: S.

### Tabla resumen

| # | Mejora | Prioridad | Esfuerzo | Impacto |
|---|---|---|---|---|
| 1 | Kit multicolor + patrón | P0 | M | Alto |
| 2 | Dorsal con dígitos | P0 | M | Alto |
| 3 | Unificar 3D en festejo/repetición | P0 | M | Alto |
| 4 | Árbitro 3D | P0 | S-M | Alto |
| 5 | Anticipación/seguimiento/aterrizaje | P0 | M-L | Alto |
| 6 | Cabeza y hombros siguen el balón | P1 | M | Medio |
| 7 | LOD / silueta a distancia | P1 | S-M | Medio |
| 8 | Sombras largas y suaves | P1 | S | Medio |
| 9 | Cortes de cámara cinemáticos | P1 | M | Medio |
| 10 | DOF y motion blur | P1 | M | Medio |
| 11 | Paleta y atmósfera | P2 | S | Bajo-medio |
| 12 | Desgaste del césped | P2 | M | Bajo-medio |
| 13 | Medias y botines | P2 | S | Bajo |
| 14 | Reposo con más vida | P2 | S | Bajo-medio |
| 15 | Detalle del arquero en LOD bajo | P2 | S | Bajo |

---

## 6. Qué no se debe copiar

- Las capturas de PES **no** van al repositorio ni a `docs/media`: son
  referencia local de esta máquina.
- No se extraen ni se reutilizan modelos, texturas, kits, escudos, tipografías ni
  audio de Konami. Las propuestas usan geometría procedural de Rustball, colores
  de equipo propios y glifos generados por `rb-render::text`.
- Los patrones de kit se generan por algoritmo (rayas, aros, banda) a partir de
  la paleta del equipo; no se replica el diseño exacto de una camiseta
  licenciada.
- Ver [DATOS_REALES.md](DATOS_REALES.md) e [IMPORTADORES.md](IMPORTADORES.md) para
  el marco legal completo.

---

## 7. Lo no verificado y pendientes

- **[NV] HUD de partido de PES:** no hay captura; no se compararon marcador,
  radar, indicadores de jugador ni menú de pausa.
- **[NV] FIFA:** no hay material local en esta sesión; no se analizó.
- **[NV] Detalles internos del Fox Engine:** el único dato externo verificado es
  que PES 2017 usa Fox Engine con Havok en móviles
  ([Wikipedia: Pro Evolution Soccer 2017](https://en.wikipedia.org/wiki/Pro_Evolution_Soccer_2017)).
  Las afirmaciones sobre cómo anima internamente serían inferencia y no se
  incluyen.
- **[I] Escala relativa de jugadores en pantalla:** en Rustball, figuras de campo
  de 42-61 px (720p); en PES, unos 58 px sobre 480p (~12 % del alto). Las
  cámaras y los momentos no son equivalentes, así que la comparación es sólo
  orientativa.
- **[I] Métricas de paleta:** dependen de la resolución, del clima y de la
  porción de estadio en cuadro; sirven para tendencia, no como valor absoluto.
- Nada de lo propuesto se implementó en este trabajo: el entregable es el
  análisis y la lista priorizada.

---

## Anexo A · Medición de paleta

Método: Python 3.14 + Pillow 12.3 + numpy 2.5.3. Para cada imagen se carga RGB
normalizado, se calcula la saturación HSV media (`(max-min)/max`), la media y
desvío de valor, la fracción de píxeles "verdes" (`g > r·1.08`, `g > b·1.08`,
`g > 0.10`) y la cantidad de colores únicos RGB sobre un submuestreo de 1 de cada
7 píxeles.

| Imagen | Resolución | Sat. media | Colores únicos | Cobertura verde |
|---|---|---|---|---|
| PES `b_00_base.png` (partido) | 640×480 | 0.283 | 16.757 | 0.35 |
| PES `sp_02.png` (festejo) | 640×480 | 0.361 | 16.965 | 0.37 |
| PES `menu_crop.png` (modelos) | 1340×1080 | 0.266 | 48.444 | 0.01 |
| Rustball `match_play.png` | 1280×720 | 0.652 | 5.946 | 0.62 |
| Rustball `match_kickoff.png` | 1280×720 | 0.651 | 5.581 | 0.63 |
| Rustball `moments.png` | 1280×720 | 0.656 | 5.262 | 0.63 |
| Rustball `replay.png` | 1280×720 | 0.762 | 1.549 | 0.74 |
| Rustball `celebration.png` | 1280×720 | 0.776 | 2.026 | 0.54 |
| Rustball `setpiece.png` | 1280×720 | 0.694 | 2.140 | 0.85 |

Lectura: las capturas de Rustball son mucho más saturadas y con menos variedad
de color que las de PES; parte de la diferencia es el estilo (colores planos por
diseño) y parte es que PES reparte el cuadro entre estadio oscuro y césped. La
medición se usa sólo para justificar la mejora 11 (paleta) y para mostrar que la
brecha no está en el escenario sino en el jugador.

## Anexo B · Reproducibilidad

- Capturas de PES: `E:\Projects\PES\PES 2017\shots\` (referencia local, fuera
  del repositorio).
- Capturas de Rustball: `rustball\docs\media\` y `rustball\snapshots\`.
- Código citado: `rustball\crates\rb-render\src\{pitch,sprite,fx,post,stadium,presentation}.rs`
  y `rustball\crates\rb-app\src\{window_ui,player_model,player_rig}.rs`.
- Los recortes ampliados usados para inspección se generaron en el directorio
  temporal de la sesión y no se guardan en el repositorio.
