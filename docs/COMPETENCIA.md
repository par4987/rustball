# Rustball en la Contextmaxxing Competition

Notas de preparación para la competición de Subquadratic
(https://subq.ai/contextmax). Deadline: **viernes 18 de diciembre de 2026,
23:59 PT** (extendida; en Argentina, sábado 19 a las 04:59).

## Qué presentamos

**Rustball**: un juego de fútbol completo escrito en Rust, sin motor externo,
con partido jugable (física, IA, reglas, set pieces, tanda de penales),
playbook de pelota parada, competiciones (temporada, draft, series y escalera),
carrera con cantera, desarrollo y retiro, decisiones semanales, cuerpo técnico y
selecciones, ser leyenda, entrenamiento, academia, escenarios, torneo local y
editor completo.
Multijugador local de 1 a 4 humanos y estadios con economía y mejoras.
Render propio por software con ventana Win32 y migración a GPU (wgpu) opcional.
Contenido 100% propio: equipos, jugadores, escudos y ligas generados por código.

- Repo: https://github.com/par4987/rustball
- Crates: `rb-core`, `rb-data`, `rb-comp`, `rb-sim`, `rb-render`, `rb-audio`, `rb-ui`, `rb-app`.
- Capturas: `docs/media/` (partido, ataque, pelota parada, tanda, festejo, resumen, entrenamiento, perfil, playbook, multijugador).
- Demo animada: `docs/media/demo.gif`; clips cortos en `docs/media/social/`.

## Por qué encaja en "uso de contexto largo"

La competencia premia proyectos que necesitan que Savant vea un contexto enorme
en una sola pasada. Rustball es un caso real de eso: el workspace entero (decenas
de miles de líneas en 8 crates, más cientos de tests) se trabajó desde
**DeepSeek Harness usando SubQ Savant**, incluyendo:

- La migración completa del render 3D a un pipeline GPU (wgpu) manteniendo el
  rasterizador por software como fallback.
- La independencia de datos: sacar todo el material derivado de una base
  propietaria, eliminar importadores y quedar con contenido propio.
- La mejora gráfica del render (sombreado suave, modelos nuevos, estadio, cancha).
- La suite completa de tests en verde después de cada cambio.

El punto demostrable: decisiones que cruzan crates y archivos completos
(`window_ui.rs` tiene miles de líneas) sin chunking ni RAG manual.

## Guion de demo (3-5 minutos)

1. `cargo run -p rb-app -- play` → menú principal.
2. Amistoso corto: mostrar HUD, cámara, remate cargado, pausa y tácticas en vivo.
3. Pelota parada y tanda de penales (interactiva).
4. Entrenamiento jugable.
5. Editor: crear un equipo o una competición personalizada.
6. Mostrar `docs/media/` o correr `snapshot` para enseñar las vistas renderizadas.
7. Cierre: repo público + tests (`cargo test --workspace`, 2.636 tests).

## Borrador del post (X)

> We built Rustball: a complete football game in Rust, from scratch, with our
> own engine, renderer, UI, audio and offline career modes.
>
> We used @subquadratic Savant inside DeepSeek Harness to work the entire
> workspace at once: migrating the 3D renderer to wgpu, removing proprietary
> data dependencies and rebuilding the graphics - across 8 crates and
> thousands of lines, without chunking the codebase.
>
> Repo: github.com/par4987/rustball
>
> #BuiltWithSavant #contest

### Versión corta (inglés)

> Rustball: a complete football game in Rust - own engine, renderer, UI, audio,
> offline career modes and editor.
>
> Built with @subquadratic Savant inside DeepSeek Harness, working the whole
> workspace at once: no chunking, no RAG.
>
> Repo: github.com/par4987/rustball
>
> #BuiltWithSavant #contest

### Versión en español

> Rustball: un juego de fútbol completo en Rust, con motor, render, UI, audio y
> modos offline propios.
>
> Lo construimos con Savant de @subquadratic dentro de DeepSeek Harness,
> trabajando el workspace entero de una vez, sin chunking.
>
> Repo: github.com/par4987/rustball
>
> #BuiltWithSavant #contest

## Checklist de entrada

- [x] Proyecto construido con SubQ Savant.
- [x] Repo público: https://github.com/par4987/rustball
- [x] README con el uso de Savant (sección "Cómo se construyó").
- [x] Sin material propietario en el repo (ver `docs/DATOS_REALES.md`).
- [x] Post en X con repo, demo, `#BuiltWithSavant #contest` y tag a `@subquadratic`:
      https://x.com/pired314/status/2132921557769208013
- [x] Formulario de entrada completado (con el link del post).

## Criterios de evaluación (cómo los cubrimos)

| Criterio | Evidencia |
|---|---|
| Uso de contexto largo | Desarrollo del workspace completo en una sola sesión con Savant; cambios que cruzan crates y archivos de miles de líneas. |
| Ejecución técnica | Juego compilable y testeado: `cargo test --workspace` en verde; render por software + GPU; sin dependencias propietarias. |
| Utilidad | Es un juego jugable de fútbol con modos offline completos, no un prototipo. |
| Originalidad | Motor de fútbol propio en Rust con editor de competiciones personalizadas; no hay muchos juegos de fútbol completos en Rust. |

## Riesgos y pendientes

- El criterio más exigente es "long context": la demo y el README deben hacerlo
  evidente (no alcanza con "un juego").
- Elegibilidad: revisar las Official Rules (18+, país de residencia; la lista de
  excluidos menciona Quebec, Italia y Brasil, no Argentina - confirmar).
- Fecha límite muy próxima: priorizar demo + post + formulario.
