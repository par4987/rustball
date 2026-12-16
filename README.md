# Rustball

Juego de fútbol en Rust, offline y con contenido propio: partido jugable,
competiciones (liga, copa, grupos y torneos personalizados), carrera offline y
un editor completo de equipos, jugadores, competiciones y reglas.

> Estado: **M4 en curso**. Funcionan el modelo de datos editable, el motor de
> competiciones y temporada, el motor de partido detallado, el renderer con
> ventana Win32 y presentación GPU opcional, la UI completa, el audio y los modos
> offline principales (amistoso, competición jugable, carrera multi-temporada,
> entrenamiento y editor). Falta pulir animaciones, IA avanzada y el feel fino
> del partido.

## Modos offline

- **Amistoso**: elegís local y visitante y jugás el partido. Con `F2` se activa
  el modo de 2 jugadores en la misma máquina (P1: WASD + Espacio/J/K/L/Tab;
  P2: flechas + Num0 pasar, Num1 rematar, Num2 filtrado, Num3 quitar,
  Num5 cambiar, Num4 sprint). Con `F3` se bloquea el control a un solo jugador
  (estilo "Ser leyenda") y la cámara pasa a seguirlo.
- **Competición**: elegís un torneo y tu equipo; jugás tus partidos y el resto
  se simula, con tabla, resultados y campeón. El progreso se guarda: podés salir
  y retomar la competición donde la dejaste.
- **Carrera**: multi-temporada sobre el motor de temporada, con mercado de
  pases, presupuesto, objetivos de la dirigencia y ascensos/descensos.
- **Ser leyenda**: carrera de jugador multi-temporada con club, mercado,
  selección nacional, progresión de atributos y retiro. Los partidos de tu club
  se pueden jugar en la ventana y el resultado vuelve a la carrera.
- **Entrenamiento jugable**: remate, pases, gambeta, tiro libre, velocidad y
  práctica de arquero, con puntaje, combos y tiempo límite.
- **Editor** completo de equipos, jugadores, competiciones y reglas.
- **Multijugador local**: de 1 a 4 humanos con hasta 2 teclados y 2 gamepads, en
  modos 1P vs PC, 2P (1v1), co-op contra la PC, 2v1 y 2v2, con controles
  asignables por jugador.

En el partido hay set pieces humanas (tiro libre, córner, penal, saques de banda
y de arco con apuntado y potencia), **tanda de penales interactiva** cuando tu
equipo define desde los once metros, centros y cabezazos, spin del balón,
variantes de remate, modos de cámara, clima (lluvia/nieve) con ambiente sonoro
que afecta la física, pase apuntado hacia donde mirás, barridas, lesiones con
sustitución forzada, animación de jugadores (orientación, zancada, remate,
salto y estirada del arquero), estadio con tribuna animada, redes, banderines,
banco y árbitro, cartel de gol, feed de eventos, repetición del gol, intro de
equipos y resumen final con estadísticas y MVP de cada equipo.

## Controles en el partido

`WASD` mover · `Espacio` pasar · `L` pase filtrado · `J` rematar (mantener para cargar;
`Shift+J` bajo, `Ctrl+J` bombeado) · `I` gambeta · `K` quitar · `Tab` cambiar de jugador ·
`Shift` sprint · `C` cambiar cámara · `Esc` pausa ·
en la pausa: menú de continuar, sustituciones y tácticas en vivo (`W/S` mover,
`Enter` elegir, `A/D` ajustar táctica, `Esc` volver) · `M` mute · `Q` salir.

En los menús: `W/S` mover · `Enter` elegir · números como atajo · `B` volver ·
`H` inicio · `M` mute · `Q` salir · también se puede hacer click con el mouse.

Con gamepad (XInput, hasta 2): en menús `dpad` navega, `A` confirma y `B` vuelve;
en el partido el stick izquierdo mueve, `A` pasa, `B` remata (mantener),
`X` quita, `Y` filtra, `LB` cambia de jugador y `RT` es sprint. En la pausa,
`dpad` navega el menú, `A` confirma y `B`/`Start` vuelven.
En la tanda de penales: `WASD` apunta y `J` carga el remate; si ataja el rival,
`A/D` elige el palo, `W` centra y `J` hace volar al arquero.

En el modo competición (ventana): elegís tu equipo, `Enter` juega tu próximo
partido, `S` simula el resto de la competición y `Esc` sale. La tabla, tus
últimos resultados y el próximo rival se muestran en pantalla.

## Requisitos

- Rust estable (probado con 1.98).
- Windows para la ventana (Win32 por FFI; el resto es portable).

## Compilar y probar

```powershell
cargo test --workspace
cargo run -p rb-app -- demo
```

Para jugar en ventana:

```powershell
cargo run -p rb-app -- play
```

Otros comandos: `sim [semilla]` (partido detallado en consola), `watch`
(partido IA vs IA en ventana), `snapshot [dir]` (capturas BMP del menú y un
partido para QA visual), `editor`, `career`, `season`.

## Estructura

| crate | qué hace |
|---|---|
| `rb-core` | matemática 2D, RNG determinista, JSON propio, fechas |
| `rb-data` | modelo editable (equipos, jugadores, competiciones, reglas), persistencia, importadores |
| `rb-comp` | fixtures, tablas, llaves eliminatorias, temporada |
| `rb-sim` | simulación de partido (física, IA, reglas, sustituciones) |
| `rb-render` | framebuffer software, primitivas, ventana Win32 y presentación por GPU (wgpu) |
| `rb-audio` | síntesis de sonidos y ambiente, salida por waveOut de Win32 |
| `rb-ui` | pantallas, modos offline, editor y carrera |
| `rb-app` | binario `rustball` |

Más detalle en [DESIGN.md](DESIGN.md).

## Gráficos y rendimiento

La escena 3D del partido, la tanda y el entrenamiento se puede dibujar por
software o enviarse al pipeline GPU (wgpu) según esté disponible, con
composición en un solo frame (escena 2D + mallas 3D con z-buffer). Si no hay GPU,
todo cae automáticamente al rasterizador por software. En builds de desarrollo el
camino GPU todavía puede ser más lento que la presentación por DIB; el detalle
está en [STATUS.md](STATUS.md).

## Relato y voz

El partido tiene relato con contexto (posesión, estilo de cada equipo, calidad
de los pases, dureza, ritmo y evolución del torneo) que se muestra en pantalla y,
si hay una voz TTS disponible, se sintetiza en español. El proyecto incluye
soporte para Piper TTS con una voz argentina (`es_AR-daniela-high`) y cae a las
voces del sistema o al texto si no hay ninguna. El público canta de fondo con
variación, y hay música de menú.

## Contenido y datos

El juego arranca con un mundo de ejemplo generado por código: **262 equipos,
4.716 jugadores y 31 competiciones** (ligas y copas inspiradas en la estructura
de Argentina, Brasil, Inglaterra, España, Italia, Alemania y Francia, con
divisiones y selecciones), todos con nombres, escudos y colores ficticios creados
por el propio proyecto. El mundo completo es JSON legible (`World::save` /
`World::load`) y se puede editar desde el juego o con herramientas externas.

Para usar datos reales de clubes y planteles, las fuentes, licencias y riesgos
están documentados en [docs/DATOS_REALES.md](docs/DATOS_REALES.md): por defecto
sólo se empaqueta contenido propio (más Wikidata CC0 y OpenFootball cuando
corresponda), y cualquier otro dato se carga como importador opcional que aporta
el usuario.

## Licencia

MIT OR Apache-2.0. Ver [LICENSE-MIT](LICENSE-MIT) y [LICENSE-APACHE](LICENSE-APACHE).

## Cómo se construyó

El proyecto se desarrolló desde **DeepSeek Harness** usando **SubQ Savant 1.4**
como agente de código. Savant trabajó sobre el workspace completo en una sola
sesión larga, sin chunking del código: migración del render 3D al pipeline GPU de
wgpu (manteniendo el rasterizador por software como fallback), eliminación de las
dependencias de datos propietarias, reescritura de gráficos y animación, motor de
reglas completo, tácticas, relato del partido, multijugador local y editor, con
verificación continua contra la suite de tests del workspace. También se usó para
extraer inteligencia de una instalación local de PES 2017, documentada en
`docs/PES_INTELIGENCIA.md` y `docs/PES_INTELIGENCIA_2.md`.

![Partido](docs/media/match_play.png)

![Demo animada](docs/media/demo.gif)

## Créditos

Hecho desde **DeepSeek Harness** con **SubQ Savant**.
