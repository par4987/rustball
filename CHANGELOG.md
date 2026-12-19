# Changelog · Rustball

Evolución del proyecto a partir de su historial de git: **116 commits** entre el
11 y el 18 de diciembre de 2026. Cada viñeta se puede rastrear a un commit (hash
corto entre paréntesis); dentro de cada área el orden va de lo más viejo a lo
más nuevo. Los commits que mezclaban varios frentes se citan completos en el
área que más peso tiene, sin agregar nada que el mensaje no diga.

El estado actual, con números verificados, está en [STATUS.md](STATUS.md); el
catálogo de documentos, en [docs/INDEX.md](docs/INDEX.md).

## Historial por área

### Motor de partido

- Base inicial del proyecto: juego de fútbol offline en Rust (9a3085f).
- Goles, cámaras cercanas e IA/dificultad real (e8d1e68).
- Física del balón con altura real, poses y quites menos robóticos (6b92191).
- Acciones de PES llevadas al motor y a los controles: pared, centros, amagues,
  filigranas, supercancelación, arquero y mapeo PES 2018 (efb4e28).
- Pelota parada y penal jugables con panel propio: temporizador, apuntado, palo
  del arquero y ritmo nuevo (0938478).
- Panel único de ejecución de pelota parada: mira, potencia, opciones, destinos
  y controles por dispositivo (6efc961).
- Ola 6 del motor: arquero 1v1, cambios sin reingreso, saque inicial, barridas,
  orientación, Ley 9 y precisión de pases (eaccead).
- Motor espacial con pitch control, sombras de pase y sub-stepping de 240 Hz,
  junto al HUD híbrido moderno y más profundidad de audio (5627809).
- Cansancio por resistencia, lesiones persistentes, repliegue medido
  correctamente y tarjetas calibradas (0b4ffe2).
- Contacto real en barridas, con faltas justificadas y remate directo al arco en
  tiro libre (179508b).
- Playbook de pelota parada: biblioteca, asignación por zona y botón, ejecución
  con señuelos y transición de salida (0629bf9).
- Habilidades de jugador con efecto real: pase incisivo, tiro colocado, trivela,
  anticipación, marcaje, cabezazo, líder, penales y reflejos (ff6a19f).
- Moral de equipo por eventos, con efecto acotado en las decisiones (d8217c4).
- Asistencias configurables (Manual/Semiautomático/Automático), zona muerta y
  preview del receptor con anillo de destino (c5f6ed6).

### Reglas y arbitraje

- Offside y auditoría de reglas, más movimiento con rig de piernas sin patines
  (7c2b145).
- Reglas completas: tiro libre directo e indirecto, tarjetas, tiempo añadido y
  reanudaciones, con HUD de eventos (cb8df3a).
- Reglas finas: modelo de mano, DOGSO, offside de la IA y Ley 14 en el penal
  humano (178daf7).
- Motivos de tarjetas, kit del árbitro, arquero con balón y reinicios por último
  toque (3ccd56c).
- Ola 1 completa: arbitraje, barrida, voz asíncrona y reglamento FIFA
  documentado (ab66389).
- Reglas P0 de FIFA: balón completo, palos reales, mano, arquero de 8 segundos y
  offside por interferencia (534f6bc).
- Ola 3 de reglas e IA: SPA, fuerza excesiva, reinicios, línea de offside por
  cuerpo y arquero (0460870).
- Ola 4 completa: árbitro neutro, control al pasar, mano del arquero, IA
  defensiva, repeticiones de tarjetas, tribuna armónica y relato audible
  (8de393b).
- Reglas completas, kits sin choque, árbitro persona y relato con contexto
  (cfd7e81).
- Ola 5: arquero con pase atrás por cuerpo, línea coordinada, juego aéreo por
  habilidad y árbitro perceptivo (b2c438c).
- Arbitraje criterioso: persistencia (3 jugador / 4 equipo), tarjetas por
  temeridad real y estado disciplinario en el HUD (cb6b10d).
- Reglas de convocatoria y ventanas de cambio: 5 cambios, banco de 12, plantel
  de 40 (hasta 60) y ventana extra en alargue (c560220).

### IA, táctica y estrategia

- Tácticas de equipo, presentación de partido y ambiente de estadio estilo PES
  (e159f91).
- Estrategia avanzada: apoyo al ataque, roles de balón parado, fluidez y
  pantalla táctica completa (01d1b0f).
- Ronda profunda: IA entrenador, tácticas en modos, jugabilidad fluida y cuerpos
  pulidos (f705713).
- Posicionamiento por situación inspirado en PES: formas de equipo, saques y
  tiros libres (4797ada).
- IA sin balón: desmarques, coberturas, línea y trampa, usando habilidades y
  estrategia (e81d4e1).

### Render y gráficos

- Segunda pasada gráfica con antialiasing, HUD y estadio; mundo propio ampliado
  (97e3d2e).
- Tercera pasada de realismo: césped, jugadores, luz, estadio y post-proceso
  (eed9978).
- Animación: poses de simulación conectadas al render 3D y demo regenerada
  (652a360).
- Realismo visual: cámaras más cercanas, cuerpos humanos y técnica de movimiento
  (3849b06).
- Barrida en fases, estiradas y poses sin deformaciones, sombras por pose
  (68cc1d5).
- Caras y pelo con volumen, manos con dedos, kit con patrón y antialiasing
  selectivo (42c7518).
- Ola 3 de presentación: HUD por widgets, cámaras, animación en capas, playlist
  de audio y editor de formaciones de 3 contextos (9cc8f18).
- Hinchada: escala de público por capacidad del estadio, con mezcla sin clipping
  (3175a99).
- Gráficos unificados en 3D, voz argentina del relato y posicionamiento por
  situación (d0a459b).
- Kits sin choque, carteles de reglamento y relato en pantalla con datos de
  torneo (8cf540e).
- Banco sin tapar la cancha, panel de set piece claro, cámara de set piece y
  árbitro 3D en repeticiones (1dfa4cf).
- Render: post en shaders, box_blur O(n), caché de mallas y estadio, dithering y
  descarte de sombras (−44 % / −52 % en match_view) (dbabc10).
- Humanos más reales: fade de LOD, arquetipos, 12 peinados × 7 barbas, rostro y
  expresiones, árbitro propio, reflejo y post en GPU (f032815).
- Estadio: tribunas de fondo detrás de ambos arcos con techo, público animado y
  costo medido (f5b47a9).
- Estadio más realista: público denso con tifo y ola, cielo con vía láctea,
  bloom de torres, redes deformables, balón con LOD, césped con desgaste y banco
  detallado (e6aded4).
- Equipaciones por equipo: patrón, secundario, arquero y alternativa, con
  contraste WCAG y compatibilidad de guardados (7714fa5).
- Kits con secundario real, dorsal en LOD bajo, expresión del rival, red 3D
  reactiva, bloom GPU y siluetas de público (fbcb526).
- Festejos realistas: situación por contexto, seis animaciones, compañeros
  cercanos y cámara broadcast con planos alternos (d218ef9).
- Gráficos fase 1: nombre en la espalda, accesorios, suciedad y sudor, confeti y
  bengalas, viento en red y banderines, jumbotron y vista previa 3D de kits
  (d9f8969).
- Gráficos fase 2: DOF y estela en repeticiones, reflejos de estructuras, público
  orgánico, LED animados, niebla volumétrica, planos broadcast y periferia del
  estadio (7756fe7).

### Audio y relato

- Voz del relato conectada al bus de audio y su estado visible en HUD y ajustes
  (7237c27).
- Silbatos por evento, tribuna según marcador y tiempo, canto a cuatro voces y
  pista de victoria (cf0f09a).
- Contenido de relatos: 590 líneas en 3 archivos (eventos, contexto y extendido),
  con validador y muestras de voz (811398c).
- Relatos integrados: pools de 16 a 28 variantes por evento, contexto y eventos
  extendidos con validación (18dc037).
- Licencias: la muestra de voz CC BY-SA deja de versionarse en el repo MIT/Apache
  (369a010).

### UI y controles

- Controles configurables (perfil PES), ligas propias con divisiones y demo
  actualizada (c9e19f0).
- Selector de equipos agrupado por país/división y formación editable antes del
  partido (7f004a8).
- Menús estilo PES con mouse, gestión de alineación y fichas de equipo
  (162d30a).
- Pantalla completa, escalado con aspecto, selector jerárquico y pelota
  parada/penal jugables (4116f3d).
- Rediseño visual de menús, realismo del motor y carrera jugable (aa7f910).
- Menú principal moderno, estadio por equipo e hinchada por estadio (f32ce97).
- Feel del partido: pacing por deadline, buffer de intención, vibración, panel de
  datos, entretiempo y momentum en el HUD (1f7ddf6).
- Ola 8 de UI: overlays sobre los 3D, layout por equipo, estrategia en partido,
  equipaciones, resumen con pestañas, once inicial unificado y gamepad
  (4531128).
- UI del playbook: biblioteca, asignación por contexto y HUD F1-F4, con cambio de
  ejecutor en pelota parada (0b7daa7).
- Pantallas de academia, escenarios y reglas party conectadas a los nuevos modos
  (340bb3c).
- HUD y estrategia: carteles sin duplicar, abreviaturas únicas, recorte de
  overlays y alineación en partido con cambios (0395a00).
- Modos conectados a la UI: fútbol reducido 4v4, draft, escalera y torneo local,
  con capturas y tests de flujo (77dc309).

### Datos y contenido

- Estadio por equipo con economía, mejoras y factor de hinchada; atributos y
  habilidades ampliados (3782a97).
- Posiciones secundarias por jugador: afinidad, compatibilidad y generación
  determinista (c7ebbf3).

### Modos y carrera

- Entrenador dinámico integrado en amistoso, competición, carrera, leyenda y
  watch (1170673).
- Multijugador local de 4 slots, cuerpos masculinos y correcciones de arquero,
  córner y tiros (be0b010).
- Series al mejor de X y escalera de temporadas con divisiones (5e026ba).
- Draft offline: pool filtrado, picks con IA determinista, torneo posterior y
  persistencia (93f9bcb).
- Modificadores de partido (sin offside/faltas/tarjetas, primero a N, gol de oro,
  presets de balón) y escenarios con estrellas y código (04c1303).
- Torneo local para 2 a 4 humanos con IA de relleno, liga, llaves o grupos, y
  reanudación (a893c1d).
- Carrera: decisiones semanales, charlas, cuerpo técnico, confianza de la
  dirigencia y ofertas de selección (2c24580).
- Academia de entrenamiento: specs con semilla, medallas y estrellas, arena libre
  y drills de penal y presión (e3161ff).
- Entrenamiento individual por jugador en carrera: foco, habilidad, intensidad,
  cupos y pantalla propia (c8fcc06).
- Agentes libres operados por la IA: fichajes por necesidad y presupuesto,
  liberaciones, noticias y tests (420f82d).
- Fútbol reducido 4v4: geometría escalable, sin offside, reinicios rápidos,
  formación e IA propias (8911dff).
- Ola 7: fondo animado del menú, fases del partido, cantera y desarrollo,
  jerarquía de arqueros y relato con voz de relator (dba54d2).

### Selecciones

- Fase 0: estado internacional opcional, convocatoria de 23, match_squad y
  validaciones (c51b539).
- Fase 1: ciclo de 4 años, calendario internacional sin mover índices, ventanas
  sin colisión y reporte de clasificados (7205f15).
- Fase 2: pantalla de convocatoria, convocatorias de IA, partidos
  internacionales en carrera con historial y poda de alineaciones (da2d057).
- Fase 3: cupos por confederación, eliminatorias reales y clasificación a la
  fase final (90c45ef).

### Plataforma, herramientas y empaquetado

- Port a Linux, análisis verificado del PR 1: stub no-Windows con enable_gpu que
  compila en Linux (f50797e).
- Port a Linux integrado (PR 2): ventana winit+softbuffer, surface GPU por
  handles nativos y audio ALSA por dlopen (ca38041).
- Port a Linux integrado (PR 3): gamepad por evdev sin crates y documentación del
  port actualizada (8f650a4).
- Empaquetado: scripts de instalador Windows (IExpress), paquete portable,
  AppImage/tar para Linux, icono y README para usuarios (de87136).

El vendor de dependencias y las herramientas locales de reversing no se
versionan (ver `.gitignore`), así que no aparecen en el historial.

### Documentación y media

- Docs: quitar referencias a PES 2017 y actualizar estado (9996a94).
- Presentación para la competencia y capturas con contenido propio (a536201).
- Demo animada del partido y capturas propias en docs (d4a2889).
- Variantes corta e inglesa/española del post para X (9837244).
- Investigación de estrategia (PES/FIFA/FM) y hoja de ruta (00a5a2d).
- Inteligencia de PES 2017 extraída (IA, física, tácticas, valoraciones)
  (e2ff9da).
- Paquete de publicación para la competencia (1788f55).
- Link del post de X en el paquete de publicación (b3414d7).
- Deadline extendido al 18 de diciembre y formulario registrado (d72fb7d).
- Reglamento FIFA/IFAB y checklist priorizado de realismo (7fc0cee).
- README con multijugador local y relato con voz (7543918).
- Hilo de evolución para X y primer GIF de partido (7177638).
- Brechas de PES para la ola 4: habilidades, atributos, estilos COM, condición y
  más (983db26).
- Brechas de PES ola 5: arquero, juego aéreo, línea y set pieces (d56a192).
- Lectura completa de PES 2017: 106 entradas de índice, correcciones de PE y
  tablas (36c679c).
- README, STATUS e índice actualizados al estado real: 1960 tests, 8 crates
  (0495630).
- Arquitectura de los 8 crates y funcionamiento completo de un partido, con 209
  citas verificadas (9e1cb27).
- README, STATUS e índice al estado real: 2316 tests, 734 equipos, 13 212
  jugadores, 70 competiciones (345741c).
- Plan de port a Linux con capas de plataforma a reemplazar (2f7fab0).
- Docs y media al día: 41 capturas, 6 GIF, nuevos modos y 2493 tests
  documentados (d9b928b).
- Snapshot de capturas de carrera (cantera, selección, mercado, contratos) y
  overlay de equipaciones (4006361).
- Media: capturas de carrera y overlay de equipaciones con catálogo actualizado
  (b9f5a14).
- Docs y media finales: 2636 tests, 195 capturas, 58 PNG y 6 GIF con catálogo y
  enlaces verificados (9f9bfc2).
- Media final: 9 capturas de los modos nuevos, 63 actualizadas, demo.gif y
  draft.gif regenerados con enlaces verificados (d2502dc).

### Pruebas y calidad

- Tests robustos ante el mundo ampliado y consolidación de la ola 8 (UI,
  cantera, ligas, arqueros, relato) (996ba01).
- Test de playbook determinista: ambos equipos humanos para observar la ventana
  de córner (e12975e).

## Estado

- **Juego completo offline**, en Rust y con 8 crates propios (motor, datos,
  competiciones, render, audio, UI y app), sin motor externo. [STATUS.md](STATUS.md)
  reporta 2636 tests, 734 equipos, 13 212 jugadores y 70 competiciones.
- **Windows y Linux**: corre en Windows y, tras el port integrado en tres PRs
  (f50797e, ca38041, 8f650a4), en Linux con ventana, GPU, audio y gamepad; el
  detalle está en [docs/PORT_LINUX.md](docs/PORT_LINUX.md).
- **Instaladores y paquetes** en `packaging/`: `Rustball-0.1.0-Setup.exe`
  (IExpress) y ZIP portable para Windows, más `build.sh` con tar.gz/AppImage para
  Linux; instrucciones en [packaging/README.md](packaging/README.md).
- **Contenido y media propios**: 72 capturas PNG y 7 GIF en `docs/media/`,
  generados desde `cargo run -p rb-app -- snapshot`; el catálogo está en
  [docs/media/README.md](docs/media/README.md).
