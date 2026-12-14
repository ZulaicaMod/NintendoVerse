# NintendoVerse

Emulador universal de Nintendo en Rust. Cada consola es un crate que implementa
el trait `emu_core::Console`; los frontends solo hablan con ese trait.

```
crates/
  emu-core/   trait Console + Button (contrato común de todas las consolas)
  nes-core/   NES: cartucho + mappers, bus, CPU 6502, PPU
  emu-app/    el ejecutable: servidor + interfaz web + biblioteca + reproductor
```

## Ejecutable único
```bash
./build.sh                       # o: cargo build --release -p emu-app
./target/release/nintendoverse    # un solo archivo; la interfaz va incrustada
```
Con la pestaña *Actions* de GitHub (workflow «Ejecutables») se generan además los binarios de
Windows, macOS y Linux. Junto al ejecutable se crea la carpeta `roms/`.

## Cómo se ve el juego
El núcleo emula en un hilo a la velocidad real de la consola y manda los cuadros por
`/api/stream`; el navegador los dibuja en un canvas y devuelve los botones por `/api/input`.
Por eso funciona igual en Codespaces (puerto 8080) que en tu PC.
Cada consola nueva solo implementa `emu_core::Console` y el mismo reproductor la muestra.

Prueba sin navegador (guarda un cuadro como imagen): 
`nintendoverse run juego.nes --frames 300 --screenshot captura.ppm`

## Usar
```bash
cargo run --release -p emu-app              # abre http://localhost:8080
cargo run --release -p emu-app -- --port 9000 --roms /ruta/a/mis/juegos
cargo run --release -p emu-app -- run juego.nes --frames 120   # sin interfaz
```
En Codespaces el puerto 8080 se abre solo en el navegador. Los juegos van en
`roms/<consola>/` (por ejemplo `roms/nes/`); se detectan solos, o se agregan desde
el botón «Agregar ROM / ISO» o arrastrándolos a la página. Portadas opcionales:
`covers/nes.png`, `covers/snes.png`...

## Probar
```bash
cargo test            # tests de CPU, bus y cartucho
```

## Hoja de ruta NES
1. [x] Estructura, trait Console, cartucho (mapper 0), CPU 6502 oficial, controles
   - [x] Mappers: 0 NROM, 1 MMC1, 2 UxROM, 3 CNROM, 4 MMC3, 7 AxROM, 11, 66, 71
2. [ ] Validar CPU con nestest.nes + nestest.log
3. [x] PPU (fondo, sprites, scroll, NMI, sprite 0, DMA) + paleta
4. [x] Frontend web: ruleta, biblioteca, reproductor, teclado/gamepad, ajustes
5. [ ] Mappers 1, 2, 3, 4, 7...
6. [ ] APU (audio)
7. [ ] Partidas guardadas (SRAM) y save states

## Mappers
Cada mapper es una `struct` que implementa el trait `Mapper` (`crates/nes-core/src/mapper.rs`).
Para agregar uno: implementarlo, y sumarlo a `name()` y `create()`.
Pendientes más comunes: 206 (DxROM), 9/10 (MMC2/4), 5 (MMC5), 21-25 (VRC), 69 (FME-7).
MMC3 (mapper 4) ya cambia bancos; su IRQ por línea empezará a funcionar cuando la PPU
llame a `Cartridge::clock_scanline()`.

## Audio, modelos y regiones
- **APU completo:** 2 pulsos (con sweep), triángulo, ruido y DMC; contador de cuadros con IRQ;
  mezclador no lineal y filtros como el hardware. El audio sale a 48 kHz por Web Audio.
- **Modelos:** NTSC (2A03, 60 Hz), PAL (2A07, 50 Hz) y Dendy. Cambian el reloj de la CPU, la
  proporción CPU/PPU (3 → 3,2 en PAL), las líneas de VBlank y las tablas del APU. Se detectan
  por la cabecera de la ROM o por el nombre ("(Europe)", "(E)"…) y se pueden forzar en Ajustes.
- **Sincronía:** los accesos a registros de PPU/APU se resuelven en el ciclo exacto de la instrucción.
- **CPU:** 151 opcodes oficiales + 80 no oficiales (LAX, SAX, DCP, ISB, SLO, RLA, SRE, RRA, NOPs).
- **Otras consolas:** cada núcleo declara sus `variants()` (modelos/regiones) en `emu_core::Console`
  y el reproductor los ofrece sin cambios.

Prueba de audio sin navegador: `nintendoverse run juego.nes --frames 600 --wav audio.wav --region pal`

## Pantalla principal y portadas
La pantalla principal tiene tres zonas: la **ruleta 2D horizontal** de consolas (abajo, con paneles que
se salen de la pantalla), el **mosaico de juegos** de la consola elegida (izquierda) y su **información**
(derecha). Una consola es **DISPONIBLE** solo si tiene un núcleo registrado en
`crates/emu-app/src/consoles.rs` (`factory`); si no, se muestra como **PRÓXIMAMENTE**.

Imágenes opcionales (carpeta `covers/`, junto al ejecutable; se crea sola):
```
covers/
  nintendoverse.png        logo de la aplicación (reemplaza el texto del encabezado)
  nes.png  gb.png  snes.png  n64.png  gba.png  gamecube.png  nds.png  wii.png    logos de las consolas
  nes/Super Mario Bros.png    portada de cada juego: mismo nombre que la ROM (Super Mario Bros.nes)
```
Formatos de imagen: png, webp, jpg, jpeg o svg. Sin imagen se muestra el nombre sobre un color.

## Activar una consola nueva
1. Crear su núcleo (crate) implementando `emu_core::Console`.
2. En `consoles.rs`, completar `core_name` y `factory` de esa consola: pasa de PRÓXIMAMENTE a DISPONIBLE
   en la ruleta, el panel de información y la biblioteca, sin tocar el frontend.
