# Índice de documentos

Todo lo que vive en `docs/`. Las capturas y GIFs están en `media/` (GIFs
cortos para redes en `media/social/`). Estado revisado: 18/12/2026.

## Historial del proyecto

- [CHANGELOG.md](../CHANGELOG.md) — **en la raíz del repositorio**: evolución del proyecto por área a partir del historial de git (motor, reglas, IA, render, audio, UI, datos, modos, selecciones, plataforma y documentación) y estado actual.

## Arquitectura y motor

- [ARQUITECTURA.md](ARQUITECTURA.md) — los 8 crates, dependencias sin ciclos, módulos principales y flujo de datos de un frame y de un partido completo.
- [PARTIDO.md](PARTIDO.md) — el motor de partido paso a paso: estados, reinicios, reglas, IA y métricas.

## Plataforma

- [PORT_LINUX.md](PORT_LINUX.md) — estado verificado del port a Linux, contrato de plataforma entre las ramas Windows/Linux, cambios necesarios archivo por archivo, plan por fases y reglas de coordinación. El error que bloqueaba la compilación ya se corrigió; el backend de ventana/audio/gamepad sigue pendiente.

## Juego y presentación

- [MODOS_Y_PROGRESO.md](MODOS_Y_PROGRESO.md) — amistoso y reglas party, multijugador 1-4, torneo local, competiciones, carrera, leyenda, academia, escenarios y perfil con medallas.
- [COMPETENCIA.md](COMPETENCIA.md) — qué presentamos en la Contextmaxxing Competition (cierre 18/12/2026), pitch y hashtags.
- [PUBLICACION.md](PUBLICACION.md) — checklist de publicación en la competencia.
- [REGLAS_Y_REFERENCIAS.md](REGLAS_Y_REFERENCIAS.md) — reglamento FIFA/IFAB (las 17 leyes) traducido al motor, con checklist priorizado.
- [ESTRATEGIAS.md](ESTRATEGIAS.md) — sistemas tácticos de PES, FIFA y Football Manager, y diseño de la estrategia de Rustball.
- [SUGERENCIAS_MEJORA_GRAFICA.md](SUGERENCIAS_MEJORA_GRAFICA.md) — diagnóstico de lo ya implementado en gráficos y presentación, brechas por categoría con esfuerzo estimado y roadmap por fases. Es análisis y recomendación: no cambia código por sí solo.

## Datos y contenido

- [DATOS_REALES.md](DATOS_REALES.md) — fuentes, licencias y riesgos de usar datos reales de clubes, ligas y planteles.
- [IMPORTADORES.md](IMPORTADORES.md) — qué importadores de datos reales se publican y cómo usarlos con responsabilidad.
- [PROPUESTA_SELECCIONES_Y_LIBRES.md](PROPUESTA_SELECCIONES_Y_LIBRES.md) — **documento histórico**: propuesta de diseño para selecciones, convocatoria estilo PES y agentes libres en la IA, ya implementada. Se conserva como registro del diseño.

## Investigación de referencia (PES 2017)

- [PES_LECTURA_COMPLETA.md](PES_LECTURA_COMPLETA.md) — lectura consolidada de todo el material de PES 2017 disponible en el workspace.
- [PES_INTELIGENCIA.md](PES_INTELIGENCIA.md) — selectores, árboles de IA y estructura de datos del juego de referencia.
- [PES_INTELIGENCIA_2.md](PES_INTELIGENCIA_2.md) — controles, reglas y árbitro, presentación, audio y animación.
- [PES_HABILIDADES_IA.md](PES_HABILIDADES_IA.md) — habilidades del jugador llevadas a la IA sin balón y a la estrategia de equipo.
- [PES_POSICIONAMIENTO.md](PES_POSICIONAMIENTO.md) — posicionamiento de los jugadores por situación de juego.
- [PES_FORMACIONES_TRANSICIONES.md](PES_FORMACIONES_TRANSICIONES.md) — formaciones múltiples por equipo y transiciones entre contextos.
- [PES_GESTION_PLANTEL.md](PES_GESTION_PLANTEL.md) — resistencia, lesiones, transferencias y contratos, para inspirar el modo carrera.
- [PES_MENU_RESEARCH.md](PES_MENU_RESEARCH.md) — estructura de menús y flujos, sin assets ni textos de Konami.
- [PES_BRECHA_OLA4.md](PES_BRECHA_OLA4.md) — **documento histórico** de la ola 4: brechas priorizadas y cómo verificarlas; varias ya se cerraron.
- [PES_BRECHA_OLA5.md](PES_BRECHA_OLA5.md) — **documento histórico** de la ola 5: arquero, juego aéreo, línea defensiva/offside y pelota parada; varias ya se cerraron.
- [REFERENCIAS_VISUALES.md](REFERENCIAS_VISUALES.md) — **documento histórico**: capturas de referencia contra las de Rustball: aspecto y animación de los jugadores; varias mejoras ya se implementaron.

## Media

`media/` guarda las capturas PNG del juego, `demo.gif` (secuencia de partido) y
`social/` con los GIFs cortos de menú, táctica, pelota parada y festejo. Todos se
generan desde `cargo run -p rb-app -- snapshot target\shots_final` y se convierten
a PNG/GIF con Pillow; no hay assets de terceros. El catálogo de archivos y las
limitaciones (las vistas de carrera, cantera, selección y mercado no las emite el
comando `snapshot`) están en [media/README.md](media/README.md).
