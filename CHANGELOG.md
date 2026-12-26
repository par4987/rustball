# Changelog · Rustball

Evolución del proyecto a partir de su historial de git: **240 commits** entre el
11 y el 25 de diciembre de 2026. Cada viñeta se puede rastrear a un commit (hash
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
- Arquero: no se mete el balón en su arco y no abandona el arco en córners;
  muestra de 5 semillas en tactics (684a73a).
- Sustituciones: el equipo humano no recibe rotaciones automáticas, contador de
  cupos correcto y cambios sólo con el juego detenido (a97c55f).
- Cancha reducida y reloj: geometría y HalfClock compartidos entre simulación y
  presentación (a23d2d1).
- Lesiones: se retira el parte médico persistente muerto del motor; queda la
  lesión transitoria del partido (118e407).
- El motor reporta el parte médico del partido (equipo, jugador, gravedad y
  minuto) y acepta bajas de entrada (559e6fd).
- Cansancio real en partido: la recuperación ya no anula la fatiga, y la IA rota
  cuando corresponde (dc5417d).
- Realismo: córners por despejes del arquero y puntería del remate según la
  distancia (7c6db7c).
- Penales: una falta en el área ya no se descuenta dos veces (0.03 → 0.33 por
  partido) (ea07aaa).
- Balance: rojas por juego brusco grave de 0.74 a 0.17 por partido (umbrales de
  velocidad realistas y sin doble amonestación en el lateral repetido) y
  penales equilibrados (IA vs IA 79 %, pateador humano 0.79, arquero humano
  0.28 de atajadas) (2c1107b).
- Centros y ataque al área: delanteros y volantes ocupan el área en el tercio
  ofensivo, la posesión se mantiene durante el vuelo del pase y la IA sólo
  centra con un receptor dentro del área; atacantes en el área al centro de 0.03
  a 1.60 (d835e9c).
- Pases: el pasador no retoma su propio pase (antes lo recapturaba a los 0.3 s
  y a ~2 m) y la velocidad base se calibra a la distancia (un pase de 10 m sale
  a 11 m/s en vez de 7); acierto en 8 partidos de 59.9 % a 68.1 % (b871df9).
- Controles PES: el pase propio en vuelo no dispara barrida (la posesión sigue
  siendo del equipo que pasó), el auto-repeat deja de reiniciar la carga del
  pase y mantener el botón carga hasta el máximo; los pases bombeados o
  combinados también salen al soltarlos con su carga (100e08f).
- Pases: la carga al mantener el botón sólo aplica atacando; defendiendo el
  quite se dispara en el acto al presionar (8a137d7).
- Arqueros: sale a buscar un balón suelto fuera del área cuando llega antes que
  el rival (compara tiempo de llegada, no sólo distancia) y, al controlarlo con
  los pies fuera del área, ya no se le cobra mano ni amarilla (Ley 12); el
  defensor más cercano persigue la pelota suelta en defensa aunque el equipo
  esté en rearme, y el control humano pasa a ese jugador al entrar en la
  situación (cccfad7).
- Laterales de la IA: elige un receptor concreto (compañero de campo
  desmarcado, con carril libre y fuera del área propia) o un punto seguro, y el
  receptor sale al encuentro, en vez de lanzar siempre 22,8 m hacia el arco
  rival (cccfad7).
- Cabezazos: la IA decide entre remate (sólo a ≤28 m del arco), pase de cabeza
  a un compañero o al arquero, y despeje, con potencia acotada (14-24 m/s el
  remate, 14-22 m/s el despeje) en vez de sacársela de encima a 30+ m/s
  recorriendo media cancha; el jugador humano sólo cabecea si pide
  remate/despeje o pase (cccfad7).
- Pelota parada de la IA: sin pantalla de espera ni cartel fijo; se toma un
  tiempo aleatorio de decisión (1-3 s) mientras el equipo se acomoda, sin
  correr el reloj de juego. El silbato corta barridas, estiradas y saltos que
  quedaban colgados durante la interrupción (cccfad7).
- Cambios: se pueden pedir en cualquier momento y se ejecutan en la próxima
  interrupción; la escena muestra al que sale caminando a la banda y al que
  entra llegando desde ella a su puesto (cccfad7).
- Pelota parada integrada del parche externo `setpiece_keeper_fix` (base
  2772753): orientación del arquero, penal visible con estirada al palo,
  distancias legales por tipo de reinicio (Leyes 13-17), saque de arco corto
  raso, córner estilo PES con corridas por rol y saque del medio inmediato
  (0354d51).
- Saque del medio humano: sigue en juego vivo, pero el ejecutor no puede
  conducir el balón: espera quieto en el centro hasta que lo juega y el jugador
  no se aleja más de 1,2 m (Ley 8) (8f570f1).
- Bloque defensivo: la línea frena como máximo en el borde del área grande con
  la pelota del rival (antes podía meterse hasta el arco), la trampa del
  offside la empuja hasta la línea del balón o la mitad de cancha, y el bloque
  se compacta por estilo (presión baja: volantes a pocos metros y delanteros
  apenas más adelante; presión alta: bloque corto y adelantado) (5b73df5).
- Remate de pelota parada con altura elegible (Ctrl/Q rasa, Shift colocado,
  stick derecho fino) y mostrada en el panel; el vuelo apunta a la altura
  buscada en la boca del arco (5b73df5).
- Pases: el pase manual apunta al compañero alineado en vez de a un punto fijo
  a 22 m (el balón pasaba de largo por encima) y el botón de pase siempre se
  ejecuta (5b73df5).
- Pases y arquero: el pase sigue la orientación del jugador cuando el stick no
  marca dirección (antes salía recto al frente aunque el cuerpo apuntara al
  costado); un pase apuntado a una dirección sin compañero alineado ya no cae
  al mejor pase de otra dirección; los saques del arquero con stick (mano corta,
  mano al hueco y volea) van hacia donde se apunta, también hacia atrás, con un
  defensor atrasado como respaldo; con el balón a los pies (cesión) la tecla de
  pase juega con el pie; la app usa la dirección vigente del stick al soltar el
  pase cargado y al consumir del buffer (c1deeb8).
- Estadísticas: los córners ya no suman a `cross_box_runners` (el máximo en vuelo
  daba 68,86, imposible); un centro nuevo cierra la cuenta del anterior. Medido:
  máx. en vuelo 2,57 frente a 2,14 atacantes al centrar (c1deeb8).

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
- Faltas humanas sin espera: cartel separado del bloqueo, cierre al primer input
  y reloj con el temporizador de decisión (f9f4d35).
- El mínimo de jugadores de la Ley 3 se escala con el formato: una expulsión ya
  no termina un 4v4 (56948c4).
- Saque inicial (Ley 8): es un golpeo obligatorio, no una conducción. El
  ejecutor patea un pase (con humano en cancha, pelota parada con mira y 3 s)
  y no puede llevarse la pelota (cccfad7).
- Tarjetas: la roja directa por barrida exige más que la velocidad de una
  barrida común (antes casi cualquier plancha con falta era roja): 0,34 → 0,28
  rojas por partido en la muestra del test y 0,13 en 120 partidos (5b73df5).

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
- Formaciones: el motor aplica los contextos Inicio/Con Pelota/Sin Pelota y
  unifica el enum de IA sin balón (ShapeContext) (4bb8365).
- IA: no quema cambios en el minuto 0; la mejora por media sólo cuenta si el
  titular ya está gastado (621d99e).
- Formaciones: la UI lee el contexto aplicado y el 4v4 conserva con pelota/sin
  pelota (6b5b8b7).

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
- Estadio: esquinas curvas continuas entre lateral y fondo, y banco con
  humanoides completos (4b28ec2).
- Raster 3D optimizado: aristas incrementales, franja exacta por scanline, LOD
  por área proyectada y AA acotado (−45 % a −51 % en mallas opacas) (f304d6c).
- Caras close-up: nivel CloseUp con rasgos faciales detallados, sombreado suave y
  capturas QA (2364a0c).
- G1 repeticiones y visual: contacto real en repeticiones, árbitro único 3D,
  tarjeta sólo en cartel, sin cuadros negros, banderines sin duplicar (981c6da).
- G2 rendimiento: perfilado por figura y resolución, AA por zonas, buffers de
  malla reutilizados, post optimizado y escalado de render interno (72e6634).
- HUD: la repetición dibuja el mismo HUD que el partido, con la estela real del
  balón armada desde los cuadros guardados (8630e5c).
- Render por software: dos micro-optimizaciones en el rasterizador con salida
  idéntica píxel a píxel en las 237 capturas del snapshot (2fd1f47).
- Carteles publicitarios: se suman SubQ Savant y DeepSeek Harness a la rotación
  LED, con emblema propio y rótulo en dos líneas cuando el nombre no entra en
  una (cccfad7).
- Entretiempo: los equipos se van a los vestuarios (cancha vacía, sin cursores)
  y el panel de pausa se abre un instante después del silbato (5b73df5).
- Reloj del HUD con minutos y segundos (`40:12`) y el descuento corriendo
  (`46:35`) en vez de mostrar sólo el minuto (5b73df5).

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
- Voz pregrabada por manifest: clips WAV normalizados, fragmentos en secuencia y
  fallback a Piper/SAPI/texto (b568c6b).
- G4 relato y resumen: la precisión de pases del relato es la del resumen y la
  pestaña Cambios detalla las sustituciones (5b1f1e2).
- Relatos: voces alternativas evaluadas con muestras (49e9b24).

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
- Editor: mini cancha vertical con geometría reglamentaria (línea media
  horizontal, áreas simétricas, círculo centrado, penales y esquinas) (c541bbc).
- Equipaciones: rotación manual de las cinco figuras (campo, arquero y árbitro),
  perfil indicado y warnings limpios (f233e28).
- Sustituciones con puesto, OVR, energía, marcas y mini cancha de encaje;
  mercado y carrera ajustados a planteles de 30 (9dd9a72).
- Gamepads: sondeo de las 4 ranuras XInput, sin cachear el negativo, 3 versiones
  de DLL y asignación por jugador (786e92e).
- G5 pelota parada estilo PES: panel compacto, opciones y mira tomadas del
  motor, subtítulos fuera del panel (e15c85c).
- G3 gestión de equipo: mover jugadores en el once inicial, charla de
  entretiempo, zonas de la tarjeta y pausa unificada (26c1c11).
- Controles: remapeo de botones del gamepad con captura y guardado en
  saves/controls.json (1888963).
- Amistoso en ventana: las reglas party (serie, sorteo de equipos, reglas de
  casa y balón) se aplican también al partido jugable, no sólo al simulado
  (b5220f7).
- Configuración: un dueño efectivo por ajuste de pantalla y audio (bb16aa7).
- Pulido: el editor usa `Position::ALL` de rb-data y la etiqueta del botón de pad
  en pelota parada sale del botón efectivo (96ec4a2).
- Guardar / Cargar: ya no lista, borra ni sobrescribe `profile.json`,
  `display.json`, `controls.json`, `draft.json`, `ladder.json`, `local.json` ni
  `competition_*.json`; los nombres de estado quedan reservados (4550515).
- QA visual y pantallas: snapshot hermético, cantera de ejemplo en la captura,
  tarjeta 4v4 coherente con la formación reducida del motor, contador del
  selector de equipos correcto y HUD de entrenamiento separado del fondo
  (7477ecb).
- Controles PES alineados con el Tipo 1 de PES 2018 en PC (S pasa, W hueco,
  A remata, D pase bombeado; B del gamepad pasa bombeado) y pase con carga al
  mantener el botón, con medidor en pantalla (b76a64c).
- UI de carrera: encabezados con jugador/contrato o club/monto, acciones
  cortas sin cortes, contador del selector y ajustes que reflejan su efecto
  real (be1fe11).
- Teclado: el numpad físico (VK_NUMPAD*/Numpad*) se traduce a `Key::Num0..9`
  igual que la fila superior, así funciona el bloque de acciones del segundo
  jugador, los atajos 1-9 y la entrada de dígitos; la pista de ayuda del bloque
  dice las teclas reales (c50228a).
- Entrenamiento con los controles del partido (perfil PES/Clásico, `P` alterna)
  y escena sólo con los jugadores del ejercicio: sin árbitro 2D, banco,
  fotógrafos ni banderines. En PES, sin balón, `S` es presión (quite de pie,
  nunca barrida) y `D`/`B` la barrida (d67e6b6).
- Panel de pausa: chips de resumen (momento por equipo, posesión, tiros),
  barras comparativas por estadística, barras reales en tácticas y la fila
  "Momento" con texto claro en vez del guion ambiguo que parecía otro signo
  (cccfad7).
- Sustituciones en pausa: la pestaña ya no bloquea el pedido con el juego en
  marcha; el cambio queda pedido para la próxima interrupción y el panel
  muestra cuál (cccfad7).
- Pelota parada simplificada: se elimina el panel modal (y el módulo
  `setpiece_ui`), queda una mira mínima del ejecutor en la cancha; se suman los
  perfiles PES Tipo 1 y Tipo 2 y la selección de equipo por ranura en el
  multijugador local (0354d51).
- Pestañas del resumen final como chips y datos de Estrategia como tarjetas con
  etiqueta y valor (166d6a0, 9deb8a1).
- Tabla de posiciones de competición como filas-tarjeta con medalla de puesto y
  resaltado del equipo propio, y líneas de detalle de carrera en tarjetas
  (e4370d3, 116f060).
- Panel de pausa modernizado: chips de resumen y barras comparativas por
  estadística, con la altura del remate en la pelota parada (5b73df5).
- Pase cargado con teclado: la dirección se toma al soltar la tecla, así girar
  mientras se carga manda el pase hacia donde se apunta (7e599a4).

### Datos y contenido

- Estadio por equipo con economía, mejoras y factor de hinchada; atributos y
  habilidades ampliados (3782a97).
- Posiciones secundarias por jugador: afinidad, compatibilidad y generación
  determinista (c7ebbf3).
- Planteles de 30 jugadores por equipo (3 arqueros, 8 defensores, 10 medios, 9
  delanteros) y 22 020 jugadores en el mundo (fbaf34e).
- Unificación (task-153): un solo resolutor de kits y un catálogo de
  entrenamiento compartido en rb-data (1be3e73).
- Seis países nuevos en la pirámide (Bolivia, Venezuela, Suiza, Japón, Marruecos
  y Canadá): mundo de 938 equipos y 88 competiciones (05730a4).

### Modos y carrera

- Academia jugable en ventana: "Empezar sesión" juega el ejercicio con los
  controles del partido y registra medalla y estrellas en el perfil (d4d6a2c).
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
- Lesiones del partido en la carrera: persisten y dejan fuera al jugador de las
  fechas siguientes (a67752c).
- Lesiones persistentes en torneos multi-partido: libro por equipo humano en
  torneo local y competición jugable (43899fe).
- El libro de lesiones se guarda en el estado de torneo local, escalera y draft,
  así sobrevive a guardar y reanudar (10add75).
- Leyenda: `register_injury` conserva la peor lesión y se testea la baja, su
  descuento único y el descanso de la leyenda lesionada (31bfbe2).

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
- Empaquetado Linux: `rustball.desktop` con `Version=1.5` (usa `Keywords`, del
  spec 1.1+, y appimagetool rechazaba `Version=1.0`) y `build.sh` con bit de
  ejecución (PR #5) (ab948fa) (9eb7bba).
- Port a main de los arreglos vigentes del PR #4: gamepad Linux robusto
  (`SYN_DROPPED`, hat+dpad por OR, resta en i64, reescaneo por tiempo),
  C-string en dlopen, `TTS_TIMEOUT_MS` sólo Windows; y en el frontend Shift que
  no queda pegado, equipaciones persistidas al cerrar el overlay, marcador real
  al abandonar un partido y refresco de mandos en la pausa (a6981a6).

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
- Auditoría de consistencia del workspace y sincronización de
  ARQUITECTURA/STATUS (b4c1598).
- Sugerencias de mejora gráfica y su entrada en el índice (5e166de).
- Números verificados de STATUS/README y estado de la auditoría (f00cef7).
- Lesiones persistentes y contadores al día (eed1b47).
- Módulos de rb-data documentados y contadores al día (112a4f4).
- Verificación de la suite completa en release y pendientes de realismo
  anotados (756f4f3).
- Rustdoc sin avisos (5f410f8).
- CHANGELOG con los 47 commits posteriores al 18/12 (aa91f4d).
- Contadores al día: 2890 tests y mundo de 938 equipos (574d102).
- Contadores al día: 2903 tests (c6e0f07).
- CHANGELOG con los últimos commits: HUD, render, leyenda, fuzz y JSON
  (c7d29b8).
- Contadores al día: 2907 tests (5c81383).
- Contadores al día: 2910 tests y CHANGELOG con las reglas party en ventana
  (a0f481c).
- Sincronización con el código actual: Linux ya implementado, módulos reales de
  rb-ui y rb-app, empaquetado y TTS (519944b).
- Contadores (2925 tests) y últimos commits en el CHANGELOG (61dbb47).
- Contadores (2936 tests) y últimos commits en el CHANGELOG (d3c41fb).
- Temporales de tests en target/tmp, port de los arreglos vigentes del PR #4 y
  contadores (2937 tests) (f96f814).
- Numpad físico y contadores (2938 tests) (132e30f).
- Capturas PNG de docs/media regeneradas desde el snapshot actual; los GIF
  siguen siendo clips anteriores (65f3e71).
- Docs: contadores (2941 tests) y CHANGELOG con los arreglos de pase y
  controles PES (e83803e).
- Docs: ajuste de carga del pase en el CHANGELOG y comentario del perfil PES
  (a48f6f9).
- Docs: entrenamiento con los controles del partido y presión/barrida;
  contadores (2944 tests) (09d9978).
- Contadores al día: 2960 tests (2772753).
- CHANGELOG del bloque defensivo, reloj, entretiempo, altura del remate, pases
  y tarjetas; contadores (2969 tests) (edaa914).

### Pruebas y calidad

- Tests robustos ante el mundo ampliado y consolidación de la ola 8 (UI,
  cantera, ligas, arqueros, relato) (996ba01).
- Test de playbook determinista: ambos equipos humanos para observar la ventana
  de córner (e12975e).
- Tests de rb-sim robustos ante planteles de 30 (3372260).
- QA: Ley 10 en tandas de penales, balance de localía en una rueda y presupuesto
  de simulate_to_end (e0db35c).
- Clippy sin errores en todo el workspace (8751300).
- Clippy sin avisos en rb-render y rb-audio (a0cb64d).
- Controles: sin avisos en controls_config (1fa6dd7).
- Clippy sin avisos en rb-data, rb-comp, rb-sim, rb-ui y rb-app (6a1ea09).
- Test de moral independiente de una semilla concreta (87e297b).
- Benchmark GPU vs software por cuadro, parcial y con contexto headless
  (a165d5c).
- Soak de 400 partidos con invariantes: barrera en cancha reducida, balón con el
  sustituido y fase reabierta tras el final (38f74ae).
- Fuzz determinista de los lectores JSON de rb-data y rb-comp: ~33 000
  mutaciones, 0 panics (412b2ea).
- JSON: los números fuera de rango dan error en vez de saturarse en silencio
  (ba40304).
- Soak sin avisos de clippy y docs sin enlaces rotos (e87c51e).
- QA visual del remapeo de botones: capturas `pad_mapping` y
  `pad_mapping_capture` (2057b1e).
- Tests: los temporales van a `target/tmp` vía `rb_core::testing::tmp_root()` en
  vez de depender de `%TEMP%` (41e77e3).
- Contadores al día: 2960 tests (cccfad7).
- Contadores al día: 2969 tests (5b73df5).
- Playbook: los tests arman el córner con `begin_restart` (ahora público) en vez
  de esperar que el partido lo regale (49a842c).
- Contadores tras la integración del parche externo: 2958 tests (e6cf61d).
- Test de ataque al área: el delantero ocupa el área con el balón adelante y
  respeta la línea de offside con la defensa adelantada (14f1d8b).
- Clippy limpio: silencio deliberado en `shoot_aimed_kind` (06ad768).
- Adaptación del árbol a la integración del parche: test de línea media del
  saque inicial reescrito para el saque en juego vivo, teclas del stick derecho
  sin duplicar y tres tests del playbook marcados como pendientes de adaptar
  (0ca083d).
- Tests nuevos de dirección de pase y arquero: stick neutro con cuerpo al
  costado, saque atrasado del arquero (mano, volea y por la entrada real),
  arquero con el balón a los pies y córner que no contamina las métricas de
  centros (c1deeb8).
- Contadores tras la corrección de pases: 2963 tests (docs).

## Estado

- **Juego completo offline**, en Rust y con 8 crates propios (motor, datos,
  competiciones, render, audio, UI y app), sin motor externo. [STATUS.md](STATUS.md)
  reporta 2964 tests, 938 equipos, 28 140 jugadores y 88 competiciones.
- **Windows y Linux**: corre en Windows y, tras el port integrado en tres PRs
  (f50797e, ca38041, 8f650a4), en Linux con ventana, GPU, audio y gamepad; el
  detalle está en [docs/PORT_LINUX.md](docs/PORT_LINUX.md).
- **Instaladores y paquetes** en `packaging/`: `Rustball-0.1.0-Setup.exe`
  (IExpress) y ZIP portable para Windows, más `build.sh` con tar.gz/AppImage para
  Linux; instrucciones en [packaging/README.md](packaging/README.md).
- **Contenido y media propios**: 74 capturas PNG y 7 GIF en `docs/media/`,
  generados desde `cargo run -p rb-app -- snapshot`; los PNG se regeneraron el
  22/12/2026 desde el snapshot actual (muestran los 938 equipos / 88 competiciones),
  mientras que los GIF son clips de una captura anterior. Se regeneran con
  `cargo run -p rb-app --offline -- snapshot target\shots_final` + conversión con
  Pillow. El catálogo está en [docs/media/README.md](docs/media/README.md).
