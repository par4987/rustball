# Gestión de plantel en PES 2017: resistencia, lesiones, transferencias y contratos

> Investigación de ingeniería inversa (leanrea) sobre la instalación de PES 2017, orientada a
> inspirar el modelo de carrera de Rustball.
>
> **Convenciones de rutas**: las rutas de datos de PES son relativas a `E:\Projects\PES\PES 2017\`
> (instalación de solo lectura). Las rutas de Rustball son relativas a `rustball\`.
>
> **Estados de evidencia**
>
> - **VERIFICADA** — observada directamente en el binario/texto: se cita `ruta:offset` o `ruta@offset` del string.
> - **INFERIDA** — interpretación razonable a partir de evidencia verificada, sin confirmación en ejecución.
> - **DESCONOCIDA** — no se pudo determinar con el esfuerzo hecho; se anota qué falta.

---

## 0. Resumen ejecutivo

PES 2017 modela la gestión de plantel en **tres capas** que conviene separar también en Rustball:

1. **Atributos por jugador** (`Player.bin`, registros de 192 B): incluyen *Resistencia* (stamina) y
   *Resist. a lesiones* (máximo 3), más *Forma* (máximo 8) y *Mentalidad* (mitiga el efecto de
   presión/cansancio). Los atributos están empaquetados a nivel de bit; el campo de posición
   registrada se localizó y validó (90,6 % de coincidencia con 7.993 jugadores conocidos).
2. **Simulación del partido** (`dt18_constant_*`): tablas de constantes con objetos con nombre
   (`injury.o`, `motivation.o`, `rating.o`, `gk.o`, …) y fórmulas de valoración post-partido
   embebidas como texto.
3. **Gestión de carrera** (`Master League`, 99 flujos JSON + textos de ayuda en español): dos
   presupuestos (fichajes y salarial), negociación de traspasos/cesiones/renovaciones, opciones
   contractuales (primas por partido/gol/victoria), cláusula de rescisión, ventanas de mercado,
   lesiones con semanas de baja y tipos de lesión (Contusión, Esguince, Rotura de ligamentos,
   Tirón muscular, Fractura ósea).

Rustball ya tiene el esqueleto (`Contract{years,wage}`, `ContractBook`, `Injury`, `InjuryKind`,
estamina en `rb-sim`); lo que falta es sobre todo **conectar atributos con lesiones/fatiga** y
**convertir el presupuesto único en dos presupuestos con primas y cláusulas**.

---

## 1. Método y fuentes

Herramientas: Python 3.14 con `numpy`, `capstone` y `pefile`; lectura directa de binarios y de
`PES2017.exe` (110 MB). No se modificó la instalación de PES.

| Fuente | Qué es | Uso |
|---|---|---|
| `real_db_dec/Player.bin.dec` | 2.367.936 B = 12.333 registros × 192 B | atributos por jugador |
| `real_db_dec/dt18_constant_{match,player,team}.bin.dec` | constantes de simulación con TOC de objetos | lesiones, motivación, valoración |
| `real_db_dec/dt18_selector_{match,player,sub}.bin.dec` | selectores de IA | contexto del formato |
| `strings/spa_all.str.dec` | 912.288 B de textos en español (menús y ayuda) | descripciones de mecánicas |
| `flow_dt16/common/script/flow/ML/**` | 99 flujos JSON de Master League (56 raíz, 9 Accounting, 8 Coach, 26 Negociation) | estructura de menús y procesos |
| `game/app/PES2017.exe` | ejecutable del juego | tablas de tamaños de registro por archivo pesdb |
| `backup-ML00000000` | 12.612.675 B de save de Master League | ver §5.4 |

---

## 2. Resistencia y cansancio

- **RES-01 · VERIFICADA** · *Resistencia* es un atributo numérico de jugador, con descripción de ayuda.
  Evidencia: `strings/spa_all.str.dec` @64279 «Grado de resistencia del jugador.»
  (la misma descripción reaparece @119039).
- **RES-02 · VERIFICADA** · *Mentalidad* es un atributo aparte que modera el efecto del cansancio:
  «Permite a los jugadores rendir mejor en condiciones de presión, cansancio y adversidad.»
  Evidencia: `strings/spa_all.str.dec` @64655.
- **RES-03 · VERIFICADA** · El cansancio se acumula por partidos jugados y **retroalimenta lesiones y forma**:
  «Cuantos más partidos juegue un jugador, mayor será su cansancio. Ten en cuenta que un jugador
  cansado es más propenso a lesionarse, además de que su estado de forma se deteriorará rápidamente.»
  Evidencia: `strings/spa_all.str.dec` @312255.
- **RES-04 · VERIFICADA** · La recuperación es por descanso y dosificación de minutos:
  «Para ayudar a la recuperación de los jugadores cansados, dales descanso y dosifica sus minutos de juego.»
  Evidencia: `strings/spa_all.str.dec` @237006; mención del panel de fatiga en «Dirección plantilla» @237111.
- **RES-05 · VERIFICADA** · En myClub el cansancio escala con los **minutos jugados**:
  «En myClub, el cansancio se acumula en proporción a los minutos jugados.»
  Evidencia: `strings/spa_all.str.dec` @236934.
- **RES-06 · VERIFICADA** · Hay modos sin cansancio acumulado (Copa):
  «* Ten en cuenta también que en el modo Copa no hay cansancio acumulado.»
  Evidencia: `strings/spa_all.str.dec` @209672.
- **RES-07 · VERIFICADA** · Existe un ajuste que decide si el cansancio acumulado afecta el próximo partido:
  «Si eliges "Sí", el cansancio se acumulará y afectará al rendimiento del jugador en el próximo partido.»
  Evidencia: `strings/spa_all.str.dec` @71553.
- **RES-08 · VERIFICADA** · La barra de resistencia del HUD es opcional y va de verde a rojo:
  «Si se activa la barra de resistencia, se mostrará una barra verde que se va volviendo roja a
  medida que avance el partido.» Evidencia: `strings/spa_all.str.dec` @28788; ver también
  «Indicador de resistencia» @164376 y «Cansancio acumulado» @74221.
- **RES-09 · VERIFICADA** · La capitanía reduce el cansancio de los compañeros:
  «El cansancio afecta menos a sus compañeros cuando juega como capitán.»
  Evidencia: `strings/spa_all.str.dec` @433509.
- **RES-10 · VERIFICADA** · La recuperación instantánea existe como objeto consumible en myClub:
  «No obstante, puedes restaurar instantáneamente la resistencia del jugador usando un artículo de
  recuperación de resistencia o gastando Monedas de myClub.» Evidencia: `strings/spa_all.str.dec` @865210;
  el consumo es **uno por jugador**: @653984, @654116 («Restaurarás la resistencia de %d jugador(es)
  fatigado(s) en el Once titular.»), @654193; y puede fallar (@671551 «Imposible activar la
  recuperación de resistencia.»).
- **RES-11 · INFERIDA** · `motivation.o` guarda multiplicadores de motivación/forma: 8 u32
  `[32, 0, 0, 0, 0.95, 1.05, 0, 0]`; los dos floats (0,95 y 1,05) parecen factores de ajuste, no
  atributos. Evidencia: `real_db_dec/dt18_constant_player.bin.dec`, objeto `motivation.o`, datos en
  offset 3360 (32 B).
- **RES-12 · DESCONOCIDA** · La fórmula exacta de drenaje de resistencia durante el partido y el
  peso de *Resistencia*/*Mentalidad* en ella viven en código del EXE y no se aislaron.

---

## 3. Lesiones

- **LES-01 · VERIFICADA** · *Resist. a lesiones* es un atributo con **máximo 3**:
  «Nivel de resistencia del jugador a las lesiones. El valor máximo es 3.»
  Evidencia: `strings/spa_all.str.dec` @65637 (repetido @119410).
- **LES-02 · VERIFICADA** · *Forma* tiene **máximo 8**: «Capacidad del jugador para mantener la forma a
  lo largo del tiempo. El valor máximo es 8.» Evidencia: `strings/spa_all.str.dec` @65547.
- **LES-03 · VERIFICADA** · Hay **cinco tipos de lesión** en el informe médico de ML:
  «Contusión», «Esguince», «Rotura de ligamentos», «Tirón muscular», «Fractura ósea».
  Evidencia: `strings/spa_all.str.dec` @496746, @496756, @496765, @496786, @496801
  (bloque contiguo junto a «Informe mensual» @496695, «Presupuesto para fichajes» @496835,
  «Presupuesto salarial» @496861, «Director deportivo» @496906, «Avanzar 1 hora» @496942).
- **LES-04 · VERIFICADA** · Una lesión en partido se anuncia con tipo y **semanas** de recuperación:
  «%1$s| sufrió una lesión en el partido frente al %2$s|. Según los médicos, tardará %4$d| semanas en
  recuperarse de su %3$s|.» Evidencia: `strings/spa_all.str.dec` @373485.
- **LES-05 · VERIFICADA** · También hay lesiones en entrenamiento:
  «%1$s| sufrió una lesión en el entrenamiento. Según los médicos, tardará %3$d| semanas en
  recuperarse de su %2$s|.» Evidencia: `strings/spa_all.str.dec` @373609.
- **LES-06 · VERIFICADA** · La lesión se sigue con parte médico y fecha de vuelta:
  «Lesión en el %1$s|: %2$s| no volverá hasta %3$s|» Evidencia: `strings/spa_all.str.dec` @453821;
  también «%s vuelve tras su lesión» @453870.
- **LES-07 · VERIFICADA** · Las lesiones en partido se pueden activar/desactivar en los ajustes:
  «Si está en "Sí", los jugadores podrán sufrir lesiones. Elige activar o no las lesiones durante los
  partidos.» Evidencia: `strings/spa_all.str.dec` @529803.
- **LES-08 · VERIFICADA** · Un portero lesionado obliga a sustituirlo:
  «El portero se retira del campo de juego debido a una lesión. Pon a un jugador en su lugar.»
  Evidencia: `strings/spa_all.str.dec` @81830.
- **LES-09 · VERIFICADA** · Existe un modo/contexto en el que **no aplican** contratos, lesiones ni sanciones:
  «・No tendrán efecto la finalización de los contratos, las lesiones ni las sanciones.»
  Evidencia: `strings/spa_all.str.dec` @277792 (rodeado de reglas de un modo online: «No se podrán usar
  jugadores cedidos» @277712, «No obtendrás premios en forma de GP ni de Ojeador» @277876).
  El modo exacto es DESCONOCIDO.
- **LES-10 · VERIFICADA** · La probabilidad de lesión se agrava con el cansancio acumulado.
  Evidencia: `strings/spa_all.str.dec` @312255 (§2, RES-03).
- **LES-11 · INFERIDA** · `injury.o` es una tabla de 12 enteros de lesión/gravedad:
  `[0, 120, 220, 180, 240, 120, 250, 160, 220, 240, 230, 0]`. Evidencia:
  `real_db_dec/dt18_constant_match.bin.dec`, objeto `injury.o`, offset `0x29F0`, tamaño 48 B.
  No hay floats válidos en el objeto (todos los valores son enteros). La correspondencia
  posición-a-posición con los 5 tipos de lesión (LES-03) o con zonas del cuerpo no está confirmada.
- **LES-12 · INFERIDA** · `contact.o` contiene probabilidades/umbrales de contacto físico que podrían
  gobernar faltas y lesiones: floats `0.45, 0.45, 0.5, 0.25, 0.15, 0.2, 0.6, 0.5, 0.8, 0.8` seguidos de
  enteros `35, 27` y `0.15, 0.04, 0.06, 0.03`. Evidencia:
  `real_db_dec/dt18_constant_player.bin.dec`, objeto `contact.o`, offset 2384, tamaño 80 B.
- **LES-13 · DESCONOCIDA** · La probabilidad base de lesión por contacto/entrada, y cuánto la modula
  *Resist. a lesiones* (0–3), no se aislaron del EXE.

---

## 4. Transferencias y contratos

### 4.1 Reglas de negocio descritas por el juego

- **CON-01 · VERIFICADA** · Hay **dos presupuestos** separados: fichajes y salarial.
  «Dispondrás de dos tipos de presupuesto: el presupuesto para fichajes y el presupuesto salarial.»
  Evidencia: `strings/spa_all.str.dec` @259367; detalle @259464 (los traspasos salen del de fichajes),
  @259582 (se repone vendiendo), @259648 (salarios), @259706 (vigilar ambos) y @259780 (se fijan al
  final de temporada, con premio extra por rendimiento).
- **CON-02 · VERIFICADA** · No se puede exceder el presupuesto salarial:
  «Tu trabajo es asegurarte de que el montante de los salarios de los jugadores no excede el
  presupuesto salarial del club.» Evidencia: `strings/spa_all.str.dec` @212455 (repetido @215850).
- **CON-03 · VERIFICADA** · Un traspaso negociado fija **duración de contrato y salario anual**, y el
  club vendedor recibe cuota de traspaso: «Negociarás la duración del contrato y su salario anual. Si un
  jugador que tienes en nómina es traspasado a otro club, recibirás una cuota de traspaso de parte del
  otro club.» Evidencia: `strings/spa_all.str.dec` @176116.
- **CON-04 · VERIFICADA** · La cesión (préstamo) **no paga salario** y es más barata que un traspaso:
  «Mientras se encuentre cedido en tu club, no tendrás que pagar el salario del jugador, de modo que en
  términos generales resulta más barato que un traspaso.» Evidencia: `strings/spa_all.str.dec` @176386.
- **CON-05 · VERIFICADA** · La cesión admite **opción de compra**: «Puedes solicitar la opción de compra
  sobre un jugador durante su periodo de cesión.» Evidencia: `strings/spa_all.str.dec` @246107
  (menú @246078), con derecho del club de origen a negarse @246191 y consejo de valorar el desarrollo
  @246275, @246412.
- **CON-06 · VERIFICADA** · La cesión se puede **ampliar una temporada o reducir a seis meses**:
  «Puedes negociar para ampliar los contratos de cesión una temporada más o reducirlos a seis meses.»
  Evidencia: `strings/spa_all.str.dec` @246593 (menú @246565).
- **CON-07 · VERIFICADA** · Intercambio de jugadores en la negociación: «Puedes negociar el intercambio
  de jugadores.» Evidencia: `strings/spa_all.str.dec` @246029 (menú @245999).
- **CON-08 · VERIFICADA** · **Opciones contractuales** durante traspaso/renovación: primas por partidos,
  goles y victoria. Evidencia: `strings/spa_all.str.dec` @222406 («Durante las negociaciones de traspaso
  y renovación, los jugadores pueden solicitar incluir en el contrato ciertas opciones…»),
  @222593 + @222617 (prima por partidos), @222750 + @222771 (prima por goles), y «<Prima por victoria>»
  @222897 + @222921 (prima por victoria); etiquetas sueltas en @511140, @514241, @514260, @515037.
- **CON-09 · VERIFICADA** · Existe **cláusula de rescisión**: «Este jugador tiene una cláusula de
  rescisión en su contrato.» Evidencia: `strings/spa_all.str.dec` @462747. Si el club comprador está bien
  rankeado, la oferta se acepta automáticamente: @462808.
- **CON-10 · VERIFICADA** · El mercado de fichajes tiene **ventanas** y existe el estado «sin contrato»:
  «Tendrás la oportunidad de manifestar tu deseo de marcharte cuando vuelva a abrirse el mercado de
  fichajes.» @135106; «En este momento no tienes contrato con ningún club.» @135335.
- **CON-11 · VERIFICADA** · Hay renovaciones de contrato y consumibles de renovación:
  «Renovación de contratos y tiques de renovación de contrato» @290969;
  «Negociaciones: Opciones de contrato» @291144.
- **CON-12 · VERIFICADA** · En *Ser una Leyenda* el contrato con el club especifica salario anual y
  duración: «En tu contrato con un club vendrá especificado el salario anual y la duración del
  contrato.» Evidencia: `strings/spa_all.str.dec` @218088; el salario indica la valoración del club
  @218180.
- **CON-13 · VERIFICADA** · La valoración post-partido se calcula con fórmulas por rol embebidas en
  `rating.o`: cuatro expresiones con pesos sobre `StatsPlayer*` (p. ej. `80.0 * StatsPlayerGoal()`,
  `-40.0 * StatsPlayerCardRed()`, `40.0 * StatsPlayerAssist()`). Evidencia:
  `real_db_dec/dt18_constant_match.bin.dec`, objeto `rating.o` (offset `0x3620`, 3408 B), strings internas.
  Estas fórmulas alimentan la valoración que después influye en la negociación (INFERIDA por CON-12).

### 4.2 Estructura de los flujos de Master League

- **CON-14 · VERIFICADA** · ML tiene **99 pantallas de flujo** en `flow_dt16`: 56 en la raíz,
  9 en `Accounting`, 8 en `Coach` y **26 en `Negociation`**. Evidencia: conteo propio de
  `flow_dt16/common/script/flow/ML/**/*.json`.
- **CON-15 · VERIFICADA** · El menú de negociación se compone de: `MLNegoMenu` (entrada),
  `MLNegoAdjust` (ajuste de oferta), `MLNegoAccountingEvent` (limpieza contable), `MLNegoPlayerManagement`,
  `MLNegoCountDown` (cuenta atrás del mercado), `MLNegoDetail`, `MLNegoList`, `MLNegoFavorite`,
  `MLNegoScoutMenu`, `MLNegoPlayerSearchMenu*` (club, concepto, nacionalidad, parámetro, posición, rol,
  skill, play style COM), `MLNegoScoutingList`, `MLNegoScoutingInst`, `MLNegoSearchResultMemberList`,
  `MLNegoTradeMember`, `MLNegoReturn`, `MLNegoOfferAcceptClub`, `MLNegoOfferAcceptNational`,
  `MLNegoContractList`, `MLNegoCoachOfferList`. Evidencia: nombres de archivo bajo
  `flow_dt16/common/script/flow/ML/Negociation/` y rutas `to` dentro de los JSON (p. ej.
  `MLNegoMenu.json` enruta a `ML/Negociation/MLNegoAdjust` y `ML/Negociation/MLNegoAccountingEvent`).
- **CON-16 · VERIFICADA** · El traspaso y la renovación son procesos distintos con flujo propio:
  `MLUpdatePlayerContract.json` encadena con `MLUpdateDayBegin`, y `MLReleasePlayer.json` vuelve a
  `MLMemberTypeSelect` / `MLMainManu`. Evidencia: `flow_dt16/common/script/flow/ML/MLUpdatePlayerContract.json`,
  `.../MLReleasePlayer.json`.
- **CON-17 · VERIFICADA** · La contabilidad de ML se desglosa por origen: salarios, cuotas de
  traspaso, taquilla, patrocinador, premios de copa y penalizaciones. Evidencia: nombres
  `flow_dt16/common/script/flow/ML/Accounting/MLAccounting{SalaryDetail,TransferFeeDetail,TicketDetail,Sponsor,CupPrizeDetail,PenaltyDetail,GoodsDetail,OptionDetail,ClubBS}.json`.
- **CON-18 · VERIFICADA** · El saldo del club y la previsión de caja son pantallas propias:
  `MLCashForecasts.json`, `MLAccountingClubBS.json`, `MLAccountingClearing.json`, `MLAccountingNegoEvent.json`.
  Evidencia: `flow_dt16/common/script/flow/ML/`.
- **CON-19 · VERIFICADA** · Los flujos incluyen ofertas de clubes y de selecciones, equipo filial,
  juveniles, roles de equipo, entrenamiento de habilidades y dorsales. Evidencia: nombres bajo
  `flow_dt16/common/script/flow/ML/` (`MLTeamSelOfferRequest`, `MLOfferCandidateMemberList`,
  `MLYouthMemberList`, `MLTeamRoleList`, `MLSkillTraining`, `MLUniformNumber*`).

### 4.3 Ser una Leyenda

- **CON-20 · VERIFICADA** · El modo se llama *Ser una Leyenda* y permite dos arranques: crear un
  «álter ego» o empezar como jugador real de un equipo.
  Evidencia: `strings/spa_all.str.dec` @133088 («Ser una Leyenda»), @133131 («Empezar la partida
  creando un álter ego.»), @133172 («Empieza la partida como el jugador real de un equipo de Ser una
  Leyenda.»), @133245 («Sobre el modo Ser una Leyenda»).
- **CON-21 · VERIFICADA** · Hay ofertas de otros clubes y renovación propia:
  «Además de las ofertas de otros equipos, tu propio equipo puede hacerte ofertas de renovación.»
  Evidencia: `strings/spa_all.str.dec` @133701; también @134184 («Tienes una oferta del %s.»),
  @134502 («Has recibido una oferta de renovación.»), @134833 («Se ha alcanzando un acuerdo por el
  traspaso al %s.»), @135478 («Solo puede enviarse una solicitud de traspaso a un equipo a la vez.»).
- **CON-22 · VERIFICADA** · Si no renuevas, quedas libre y el siguiente club puede elegirse
  (@135335 «En este momento no tienes contrato con ningún club.», @135387 «Si continúas, se elegirá
  automáticamente un equipo para ti.»).
- **CON-23 · DESCONOCIDA** · La estructura interna del save de carrera (y del de ML) no se pudo leer:
  `backup-ML00000000` está cifrado (§5.4).

---

## 5. Datos y formatos

### 5.1 `Player.bin.dec`

- **DAT-01 · VERIFICADA** · El archivo tiene **12.333 registros de 192 bytes** exactos
  (2.367.936 / 192 = 12.333). Evidencia: autocorrelación de bytes con pico en desplazamiento 192
  (66,7 % de bytes iguales) sobre `real_db_dec/Player.bin.dec`; el tamaño de registro 192 también
  figura en la tabla de tamaños del EXE (§5.3).
- **DAT-02 · VERIFICADA** · El **id de jugador** es un u16 LE en el offset **0x08** del registro.
  Evidencia: para 400 ids de `base_players.json` aparece siempre un acierto en `posición % 192 == 8`;
  el registro 0 tiene id 450 y nombre «EMERSON SHEIK».
- **DAT-03 · VERIFICADA** · Los nombres están en el propio registro y son campos fijos:
  japonés en **0x34–0x5F** (44 B, UTF-8), nombre corto/inglés en **0x62–0x8F** (46 B),
  nombre completo en **0x90–0xBF** (48 B). Evidencia: `real_db_dec/Player.bin.dec`, registro 0:
  `エメルソン` en 0x34, `EMERSON` en 0x62, `EMERSON SHEIK` en 0x90.
- **DAT-04 · VERIFICADA** · La **posición registrada** es un campo de 4 bits en el byte **0x25**,
  `pos = (byte >> 1) & 0xF`. Evidencia: coincide con `base_players.json:pos` en **90,6 %** de los
  7.993 jugadores conocidos por id; el resto son ediciones/discrepancias de fuente. Distribución
  observada por código (0–12): 1→2142, 12→1640, 5→1520, 0→1489, 4→962, 3→942, 8→892, 2→816,
  7→458, 11→391, 10→374, 6→359, 9→348. La correspondencia código→etiqueta (0 GK, 1 CB, 2 LB, 3 RB,
  4 DMF, 5 CMF, 6 LMF, 7 RMF, 8 AMF, 9 LWF, 10 RWF, 11 SS, 12 CF) es la convención habitual de PES
  y aquí es INFERIDA: lo verificado es que los códigos coinciden con `base_players.json:pos`.
- **DAT-05 · INFERIDA** · Los atributos están **empaquetados a nivel de bit** en 0x0C–0x2F
  (36 B = 288 bits; 0x30–0x33 son 4 B con un u8 de 0–26). Al decodificar como campos de 7 bits,
  aparecen campos exclusivos de porteros (p. ej. con `start=1`: campo 17 media 80,5 en GK vs 0,0 en
  jugadores de campo; campo 14 media 88,3 en GK vs 52,8) y campos con el patrón inverso
  (ofensivos/defensivos). Evidencia: decodificación propia sobre `real_db_dec/Player.bin.dec`
  agrupando por DAT-04. El alineamiento exacto de bits (qué `start`) no está confirmado.
- **DAT-06 · DESCONOCIDA** · Los offsets exactos de *Resistencia* y *Resist. a lesiones* dentro del
  registro. Se sabe que existen como atributos (RES-01, LES-01) pero no se puede etiquetar el campo.
  Falta una fuente de verdad externa (dump de atributos de PESDB, save descifrado o traza en ejecución).

### 5.2 `dt18_constant_*` y `dt18_selector_*`

- **DAT-07 · VERIFICADA** · El formato es un TOC: `u32 count`, `u32 = 8`, `count` entradas de 12 B
  `{u32 data_off, u32 size, u32 name_off}` y a continuación la tabla de nombres con strings
  NUL-terminados. Evidencia: parseado propio de
  `real_db_dec/dt18_constant_team.bin.dec` (16 objetos, primer nombre «basePosition.o»), 
  `dt18_constant_player.bin.dec` (34 objetos, «avoid.o», «ballplayer.o», «motivation.o», «gk.o», …) y
  `dt18_constant_match.bin.dec` (23 objetos, «injury.o», «rating.o», «teamEmotion.o», «throwin.o», …).
- **DAT-08 · VERIFICADA** · Los datos son mezcla de enums/enteros y floats (no hay un tipo único):
  p. ej. `gk.o` de player son 128 B con floats `0.8, 1.2, …` y enteros; `shoot.o` tiene secuencias
  `80, 80, 82, 84, 90, 98` (progresiones de precisión).
  Evidencia: `real_db_dec/dt18_constant_player.bin.dec`.
- **DAT-09 · VERIFICADA** · `rating.o` embebe las 4 fórmulas de valoración (portero, defensa,
  mediocampo, delantero) como texto dentro de los datos.
  Evidencia: `real_db_dec/dt18_constant_match.bin.dec` `@0x3620` (strings internas, §CON-13).
- **DAT-10 · VERIFICADA** · Los selectores de IA también usan el TOC con nombres legibles:
  `defenceGkAI.o`, `defenceGkAuto.o`, `defenceGkAutoPk.o`, `offenceGk.o`,
  `Fcb0IsBallHolderVolante.o`, `Fcb0IsBallInRect.o`, `IsChanceCounter.o`, `IsCheckedTight.o`, `IsCounter.o`.
  Evidencia: `real_db_dec/dt18_selector_player.bin.dec`, `..._sub.bin.dec`, `..._match.bin.dec`.
- **DAT-11 · DESCONOCIDA** · El significado campo a campo de los datos de cada objeto (los valores
  parecen un grafo serializado de nodos de expresión de IA) no está documentado.

### 5.3 EXE

- **DAT-12 · VERIFICADA** · `PES2017.exe` contiene una tabla de **tamaños de registro por archivo
  pesdb** (139 entradas) en VA `0x020D43F0` y un array de punteros a nombres en VA `0x024F7520`.
  Evidencia: lectura propia con `pefile` de `game/app/PES2017.exe` (fo `0x1CD23F0`): `0x8C` = 140
  (Ball), `0xC0` = 192 (Player), `0x578` = 1400 (Team); y el array de punteros apunta a strings
  «Ball.bin», «Ball3.bin», …, «Player.bin», … `pesdb_dump.py` usa las mismas direcciones.

### 5.4 Save de Master League

- **DAT-13 · VERIFICADA** · `backup-ML00000000` (12.612.675 B) está **cifrado**: sus primeros 64 B
  son de alta entropía (p. ej. `0b 39 8b 3f cc ab f1 9b b6 7d 88 1e …`) y no muestran estructura.
  Evidencia: lectura de cabecera propia.
- **DAT-14 · DESCONOCIDA** · El contenido del save de ML (squad, contratos, salarios, lesiones,
  finanzas). Haría falta el esquema de cifrado del juego (el mismo problema que resolvió
  `decrypter17.exe` para `EDIT00000000`, que en el workspace existe descifrado como
  `edit-dec/data.dat`).

---

## 6. Tabla accionable: PES → Rustball → prioridad

Prioridades: **P0** imprescindible/ya soportado, **P1** alto, **P2** medio, **P3** bajo.

| # | Concepto en PES 2017 | Cómo implementarlo en Rustball | Prioridad |
|---|---|---|---|
| 1 | Resistencia como atributo (`Attributes.stamina`) | Ya existe en `rb-data/src/model.rs:174`; usarlo como entrada del drenaje en `rb-sim/src/engine.rs:7517,7531,7573` (hoy el drenaje es constante) | **P0** |
| 2 | Barra de stamina en HUD (verde→rojo) | Ya existe `StaminaWidget` en `rb-render/src/hud.rs:577`; agregar gradiente de color por fracción como en RES-08 | **P0** |
| 3 | Cansancio acumulado entre partidos | Sumar `fatigue: u8` persistente al estado de carrera (`rb-ui/src/career.rs`) y aplicarlo a `Player::stamina` inicial (`rb-sim/src/player.rs:117`) | **P1** |
| 4 | Cansancio ↑ propensión a lesión | Pasar la fatiga como `risk` a `Injury::roll` (`rb-ui/src/contracts.rs:244`) y a `injure_player` (`rb-sim/src/engine.rs:6722`) | **P1** |
| 5 | Recuperación por descanso y minutos | En el tick semanal (`career.rs:906`), recuperar fatiga según minutos jugados y descanso (RES-04, RES-05) | **P1** |
| 6 | Modos sin cansancio (Copa) | Flag `fatigue_enabled` en las reglas de competición (`rb-comp`) para desactivar la acumulación (RES-06) | **P2** |
| 7 | Resist. a lesiones (0–3) | Agregar `injury_resistance: u8` a `Attributes` (`rb-data/src/model.rs`) y restar riesgo en `Injury::roll` (LES-01) | **P1** |
| 8 | Forma (máx. 8) | `Attributes.form: i8` ya existe (`model.rs:300`); acotar a −8..8 y usarlo en `overall()` y en recuperación | **P2** |
| 9 | Mentalidad (presión/cansancio) | Nuevo atributo `mentality` que reduzca la penalización de fatiga y el riesgo de lesión (RES-02) | **P2** |
| 10 | Cinco tipos de lesión | `InjuryKind` ya tiene `Knock, Muscle, Ligament, Fracture` (`contracts.rs:197`); agregar `Sprain` para igualar Contusión/Esguince/Rotura/Tirón/Fractura (LES-03) | **P2** |
| 11 | Baja en semanas (no solo partidos) | Extender `Injury.matches_out` con `weeks_out` o una unidad configurable y mostrarla en el parte médico (LES-04, LES-06) | **P1** |
| 12 | Lesión en entrenamiento | Evento en el tick semanal de la carrera, no solo en partido (LES-05) | **P2** |
| 13 | Portero lesionado → sustitución forzada | Ya hay sustitución forzada por lesión en el motor (`engine.rs`, `forced` en 9097); verificar que el GK no pueda quedarse en cancha (LES-08) | **P1** |
| 14 | Toggle de lesiones por partido | Campo `injuries_enabled` en la configuración de partido (LES-07) | **P2** |
| 15 | Dos presupuestos (fichajes + salarial) | `Team.budget` es único (`career.rs:174,1036`); separar `transfer_budget` y `salary_budget` con `wage_bill` (`career.rs:196`) | **P1** |
| 16 | Primas por partido/gol/victoria | Extender `Contract{years,wage}` (`contracts.rs:41`) con `bonus_appearance`, `bonus_goal`, `bonus_win` (CON-08) | **P2** |
| 17 | Cláusula de rescisión | `release_clause: u32` en `Contract`; una oferta ≥ cláusula de un club mejor rankeado se acepta automática (CON-09) | **P1** |
| 18 | Cesiones con opción de compra y extensión | Nuevo `LoanBook` (club origen, meses, opción de compra, salario pagado por el club); PES no paga salario del cedido (CON-04..06) | **P2** |
| 19 | Ventanas de mercado | Calendario de ventanas en la carrera; `MLNegoCountDown` muestra la cuenta atrás (CON-10, CON-15) | **P1** |
| 20 | Negociación multi-ronda (ajuste, favorito, cuenta atrás, ofertas) | Ampliar la renovación actual (`career.rs:1104`) a un proceso con estados `Adjust/CountDown/OfferAccept`, como `MLNego*` (CON-15) | **P2** |
| 21 | Búsqueda de fichajes con filtros (posición, rol, skill, nacionalidad, concepto) | Filtros sobre el mundo en `rb-data`/`rb-ui` (CON-15) | **P2** |
| 22 | Contabilidad desglosada (salarios, traspasos, taquilla, premios, penalizaciones) | Informe financiero por temporada reutilizando `BoardReview`/`budget_award` (`career.rs:193,219`) | **P2** |
| 23 | Valoración post-partido por rol | Ya hay `rb-sim` stats; agregar rating con pesos por posición inspirado en `rating.o` (CON-13) | **P2** |
| 24 | Rol en el equipo y entrenamiento de habilidades/espíritu | `rb-ui` tiene roles y entrenamiento de leyenda (`legend.rs`); agregar bonificaciones al rol | **P3** |
| 25 | Objetos de recuperación de resistencia | Sistema de items de carrera (recuperar stamina una vez por jugador) (RES-10) | **P3** |
| 26 | Capitán reduce cansancio del equipo | Modificador de capitanía en el cálculo de fatiga del plantel (RES-09) | **P3** |
| 27 | Intercambio de jugadores en negociación | Añadir contrapartida de jugador a la oferta de traspaso (CON-07) | **P3** |
| 28 | Equipo filial y juveniles | Ya hay base en `career.rs`/`legend.rs`; modelar filial como equipo reserva (CON-19) | **P3** |

---

## 7. Desconocidas y próximos pasos

1. **Mapa completo de atributos de `Player.bin`** (DAT-05, DAT-06): falta una tabla de verdad externa
   (dump PESDB, save descifrado o traza en ejecución) para etiquetar cada campo empaquetado.
2. **Fórmula de drenaje de estamina** (RES-12) y peso de *Resistencia*/*Mentalidad*: requiere
   trazar el código del partido en el EXE o grabar valores en memoria durante un partido.
3. **Probabilidad base de lesión y efecto de *Resist. a lesiones*** (LES-13): ídem.
4. **Semántica de `injury.o`** (LES-11): 12 enteros sin etiquetas; se podría correlacionar con el
   número de semanas de baja observado en partidos.
5. **Save de Master League** (DAT-13, DAT-14, CON-23): hay que reproducir el esquema de cifrado del
   juego (el mismo que ya se resolvió para `EDIT00000000` en el workspace).
6. **Contexto exacto del modo que ignora contratos/lesiones/sanciones** (LES-09).

---

*Documento generado en la investigación `task-94` del workspace Rustball. Solo se modificó
`docs/`; la instalación de PES no se tocó.*
