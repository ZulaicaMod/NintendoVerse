# NintendoVerse

Emulador universal de Nintendo, **100 % Rust y aplicación nativa** (ventana propia con `eframe`/`egui`,
sin navegador). Cada consola es un crate que implementa `emu_core::Console`; la aplicación solo conoce ese trait.

```
crates/
  emu-core/       trait Console + Button + Variant (contrato común de todas las consolas)
  nes-core/       NES: cartucho + mappers, bus, CPU 6502, PPU, APU, modelos NTSC/PAL/Dendy
  gb-core/        Game Boy / Game Boy Color: cartuchos MBC1/2/3/5, CPU LR35902, PPU, audio de 4 canales
  snes-core/      SNES (beta): cartucho LoROM/HiROM, CPU 65816, bus + DMA/HDMA, PPU, audio SPC700 + DSP
  nintendoverse/  la aplicación: ruleta, mosaico, biblioteca, reproductor, audio, mando, ajustes
```

## Compilar y ejecutar
```bash
./build.sh                          # tests + compilación
./target/release/nintendoverse      # abre la ventana
cargo run --release -p nintendoverse
```
Junto al ejecutable se crean `roms/` (juegos), `covers/` (imágenes) y `config.json` (ajustes).
Opciones: `--roms <carpeta>` y `--covers <carpeta>`.

### Dependencias del sistema (Linux)
`libasound2-dev libudev-dev libgtk-3-dev libxkbcommon-dev libwayland-dev libx11-dev libxcursor-dev libxrandr-dev libxi-dev libgl1-mesa-dev pkg-config`
(en Windows y macOS no hace falta nada más).

### En GitHub Codespaces
El contenedor ya trae un escritorio remoto: abre el puerto **6080** (clave `vscode`) y, en una terminal,
`cargo run --release -p nintendoverse`. No hay tarjeta de sonido, así que el audio queda en silencio ahí.
La pestaña *Actions* («Ejecutables») genera los binarios de Windows, macOS y Linux.

## Cómo se usa
- **Pantalla principal:** ruleta 2D horizontal (abajo), mosaico de juegos (izquierda) e información de la
  consola (derecha). Una consola es **DISPONIBLE** solo si tiene un núcleo registrado; si no, dice **PRÓXIMAMENTE**.
  Gira con ← →, A/D, la rueda, arrastrando, las flechas de pantalla o la cruceta del mando.
- **Agregar juegos:** botón «Agregar ROM / ISO» (selector del sistema) o arrastrar archivos a la ventana.
  Se copian a `roms/<consola>/` y la consola se detecta sola (por extensión y, en los `.iso`, por la cabecera del disco).
  También se detectan los archivos que copies a mano a esa carpeta.
- **Juego:** Esc sale, P pausa, M silencia, F pantalla completa. Los botones se reasignan en *Ajustes*;
  por defecto: flechas, X = A, Z = B, Enter = Start, Retroceso = Select. Un mando conectado funciona solo.
- **Ajustes:** ventana ancha y baja (dos columnas) que siempre cabe en la pantalla: tamaño de imagen, suavizado,
  FPS, volumen, modelo/región (Automático, NTSC, PAL, Dendy) y teclas.
- **Estados guardados (8 espacios por juego):** botón *Estados* en el reproductor. Cada espacio guarda miniatura, fecha
  y la foto completa de la consola. Teclas: `1`–`8` eligen el espacio, `F5` guarda, `F7` carga. Se guardan en
  `saves/<consola>/<juego>/slot1.nvs … slot8.nvs` (carpeta cambiable con `--saves <ruta>`). Funciona en NES, SNES y Game Boy.
- **Título e icono:** la ventana se llama «NintendoVerse 1.8-beta» (constante en `about.rs`; la versión de Cargo es
  `1.8.0-beta` y un test las mantiene iguales). El icono se detecta solo: `--icon <ruta.ico>`, o un `.ico` junto al
  ejecutable o en `covers/` (se prefiere `nintendoverse.ico`, `icon.ico`, `app.ico`, `logo.ico`). Se usa el tamaño más
  grande del `.ico` (reducido a 128 px como máximo) y al iniciar se imprime cuál se eligió.

## Imágenes (carpeta `covers/`)
```
covers/
  nintendoverse.png        logo de la aplicación (reemplaza el texto del encabezado)
  nes.png  gb.png  snes.png  n64.png  gba.png  gamecube.png  nds.png  wii.png    logos de las consolas
  nes/Super Mario Bros.png    portada de cada juego: mismo nombre que la ROM (Super Mario Bros.nes)
```
Formatos: png, webp, jpg o jpeg. Sin imagen se muestra el nombre sobre un color.

## NES
- CPU 6502 con 151 opcodes oficiales y 80 no oficiales; PPU punto por punto (scroll, sprites 8×8 y 8×16, sprite 0,
  énfasis de color); APU completo (2 pulsos, triángulo, ruido, DMC, contador de cuadros, mezclador y filtros).
- Modelos NTSC (60 Hz), PAL (50 Hz) y Dendy: cambian el reloj, la proporción CPU/PPU, el VBlank y las tablas del audio.
  Se detectan por la cabecera de la ROM o por el nombre («(Europe)», «(E)»…).
- Mappers: 0 NROM, 1 MMC1, 2 UxROM, 3 CNROM, 4 MMC3 (con IRQ por línea), 7 AxROM, 11, 66, 71.

## SNES (beta)
Hecho, con tests (ROMs sintéticas escritas a mano, no hace falta ninguna ROM comercial):
- **Cartucho:** LoROM y HiROM, detección por cabecera/suma de control, cabecera de copiadora (512 bytes), SRAM, NTSC/PAL.
- **CPU 65816:** los 256 opcodes, modo emulación y nativo, registros de 8/16 bits, modo decimal, MVN/MVP, NMI/IRQ.
- **Bus:** WRAM, registros, multiplicación/división por hardware, DMA (8 canales, todos los modos), HDMA (directo,
  indirecto, repetición), temporizadores H/V, lectura automática y manual de mandos, tiempos de acceso rápido/lento.
- **PPU:** VRAM/OAM/CGRAM, modos 0–4 y 7, sprites (todos los tamaños, giros, prioridades), ventanas, mathcolor
  (suma/resta/mitad, subpantalla o color fijo), brillo.
- **Audio (SPC700 + DSP):** CPU completa, ROM de arranque, puertos y temporizadores; DSP con 8 voces BRR, envolventes
  ADSR/GAIN, modulación de tono, ruido, eco con FIR y volúmenes, en estéreo a 32 kHz. Un programa subido por los puertos
  como lo hace un juego real se ejecuta y suena (hay un test de extremo a extremo). La interpolación es una campana
  gaussiana calculada, no la tabla exacta del chip: el timbre es muy parecido pero no idéntico.
- **Estados guardados:** 8 espacios, igual que NES.

Pendiente (en este orden sugerido): afinar el DSP contra la tabla exacta del chip, modos 5/6
(alta resolución), offset-per-tile (modos 2/4/6), mosaico, EXTBG del modo 7, límites de sprites por línea,
guardar la SRAM de batería en disco (`.srm`), chips de cartucho (SA-1, Super FX, DSP-1…) y tiempos exactos de ciclo.
Los mandos usan X, Y, L y R además de A/B/Start/Select (teclas por defecto: S, A, D, C).

**Si el audio del SNES suena raro:** graba lo que emite el emulador sin pasar por la tarjeta de sonido:
`nintendoverse run juego.sfc --frames 1800 --wav audio.wav` (30 s, estéreo a 32 kHz).
Si el WAV suena bien, el problema está en la salida de audio de la app o del sistema; si también suena mal, es del DSP/SPC700.
Los tests del SPC700 comparan cada instrucción y cada modo de direccionamiento contra un modelo de referencia.

## Game Boy / Game Boy Color
- **CPU LR35902** completa (pasa `cpu_instrs` e `instr_timing` de Blargg), temporizador, mando, puerto serie, DMA de OAM.
- **Video:** fondo, ventana y sprites (8×8 y 8×16), STAT/LYC; en Color, paletas, bancos de VRAM/WRAM, HDMA y doble velocidad.
  Dibuja correctamente `dmg-acid2` y `cgb-acid2`.
- **Audio:** 2 pulsos (con barrido), onda y ruido, estéreo a 48 kHz.
- **Cartuchos:** ROM sola, MBC1, MBC2, MBC3 (con reloj) y MBC5. No soportados: MBC6, MBC7, HuC1/HuC3 y Game Boy Camera.
- **Modelos** (Ajustes): Game Boy Color (por defecto en cartuchos con color), Game Boy (verde) y Pocket (gris). Ver `variants()`.
- **Partidas con pila:** la RAM del cartucho se guarda sola en `saves/gb/<juego>/battery.sav` (cada pocos segundos y al salir).
  Los estados guardados (8 espacios) funcionan igual que en NES/SNES.
- Pruebas opcionales con ROMs de Blargg: `GB_TEST_ROMS=/ruta cargo test -p gb-core --release`.
  Captura sin ventana: `cargo run --release -p gb-core --example shot -- juego.gb 120 captura.ppm`.
- Límites conocidos: tiempos por instrucción (no por acceso a memoria), sin bloqueo de VRAM/OAM, DMA de OAM instantánea, sin ROM de arranque.

## Sin ventana (pruebas)
```bash
nintendoverse run juego.nes --frames 600 --screenshot captura.ppm --wav audio.wav --region pal
nintendoverse run juego.sfc --frames 120 --screenshot captura.ppm
nintendoverse run juego.gb --frames 120 --screenshot captura.ppm --wav audio.wav
nintendoverse run juego.sfc --frames 60 --save-state estado.bin      # y luego: --load-state estado.bin
nintendoverse --version                                              # NintendoVerse 1.8-beta
```

## Activar una consola nueva
1. Crear su núcleo (crate) implementando `emu_core::Console` (incluye `variants()` si tiene modelos/regiones).
2. En `crates/nintendoverse/src/consoles.rs`, completar `core_name` y `factory` de esa consola:
   pasa de PRÓXIMAMENTE a DISPONIBLE en la ruleta, el panel de información y la biblioteca.

## Pendiente
Validar la CPU con `nestest`, más mappers (206, 9/10, 5, VRC), audio de expansión del Famicom,
SRAM de batería en disco (NES y SNES; en Game Boy ya está), y los núcleos de N64, GBA, GameCube, DS y Wii.
