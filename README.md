![NintendoVerse Logo](assets/nintendoverse.png)

# NintendoVerse

[![Release v2.0.0](https://img.shields.io/badge/Release-v2.0.0-blue)](https://github.com/ZulaicaMod/NintendoVerse/releases)
[![100% con Rust](https://img.shields.io/badge/Rust-100%25-orange)](https://www.rust-lang.org/)
[![Windows 10 | 11 x86 | x64](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-blue)](https://www.microsoft.com/windows)

Emulador universal de Nintendo escrito al 100 % en Rust, aplicación nativa con ventana propia (eframe/egui, sin navegador). Cada consola es un crate independiente que implementa el trait `emu_core::Console`; la aplicación solo conoce ese contrato común.

---

## Características principales

### Consolas soportadas
| Consola | Jugadores | Estado |
|---------|-----------|--------|
| NES | 2 | Disponible |
| SNES | 2 | Disponible |
| Game Boy / Game Boy Color | 1 | Disponible |
| Game Boy Advance | 1 | Disponible |

### Pantalla principal (vista de cuadros)
- Grid de cuadros grandes con imagen de cada consola y su logo debajo
- Panel derecho con logo de la consola como encabezado, nombre, descripción y especificaciones
- Navegación con flechas, WASD y Enter

### Controles
- **Jugador 1 y Jugador 2** (NES y SNES): cada jugador puede asignar sus propias teclas de forma independiente
- **Jugador único** (Game Boy, Game Boy Color, Game Boy Advance)
- Método de control seleccionable por jugador: Teclado o Mando
- Reasignación completa de botones desde Ajustes → Controles

### Batería del cartucho (cartridge battery)
- Importar y exportar archivos `.sav` para juegos con memoria de batería (Game Boy, Game Boy Color, Game Boy Advance, etc.)
- Botones "Importar batería" y "Exportar batería" en Ajustes → General

### Otros controles del juego
- **Esc / Home**: abrir ventana de salir (abre inmediatamente)
- **O**: abrir/cerrar ventana de opciones
- **Enter**: confirmar en diálogos
- Durante el juego: las teclas asignadas para cada jugador funcionan de forma independiente

### Ajustes
- **General:** idioma (Español, Inglés, Alemán, Francés, Portugués, Ruso), tamaño de imagen, suavizado, FPS, volumen, importar/exportar batería
- **Vídeo:** modelo/región (Automático, NTSC, PAL, Dendy)
- **Audio:** volumen y silenciar
- **Controles:** teclado y mando por emulador y jugador
- **Acerca de:** información de NintendoVerse, desarrollador (ZulaicaMod) y enlace a GitHub

### Estados guardados
- 8 espacios por juego con miniatura y fecha
- Funciona en NES, SNES y Game Boy

---

## Compilar y ejecutar

### Windows (x64)
```powershell
cargo build --release -p nintendoverse
.\target\release\nintendoverse.exe
```

### Ejecutar
```bash
cargo run --release -p nintendoverse
```

Junto al ejecutable se crean las carpetas `roms/` (juegos), `assets/covers/` (imágenes y portadas) y `config.json` (ajustes).

Opciones de línea de comandos:
- `--roms <carpeta>`: carpeta de ROMs personalizada
- `--covers <carpeta>`: carpeta de portadas personalizada
- `--saves <carpeta>`: carpeta de guardados personalizada
- `--icon <ruta.ico>`: icono de ventana personalizado

---

## Imágenes (carpeta `assets/`)
- `assets/nintendoverse.png`: logo de la aplicación
- `assets/consoles/`: imágenes grandes de cada consola para el menú principal
- `assets/covers/<id>.png`: logos de consola (nes.png, snes.png, gb.png, gba.png, etc.)
- `assets/covers/<juego>.png`: portadas de juegos (mismo nombre que la ROM)

Formatos soportados: png, webp, jpg, jpeg.

---

## Intro de arranque

Al abrir el programa se reproduce una intro procedimental con letras cayendo y el logo de NintendoVerse sobre el letrero, todo dibujado con egui (sin depender de archivos de vídeo externos).

---

## Estructura del proyecto

```
crates/
  emu-core/       Trait Console + Button + Variant (contrato común)
  nes-core/       NES: CPU 6502, PPU, APU, mappers, modelos NTSC/PAL/Dendy
  snes-core/      SNES: CPU 65816, PPU, audio SPC700, cartuchos LoROM/HiROM
  gb-core/        Game Boy / Game Boy Color: CPU LR35902, PPU, audio 4 canales, MBC1-5
  gba-core/       Game Boy Advance: CPU ARM7TDMI, PPU, audio, SRAM
  nintendoverse/  Aplicación principal: menú, reproductor, audio, ajustes, intro
```

---

## Cómo contribuir

1. Clona el repositorio
2. Crea una rama para tu feature
3. Implementa o mejora un núcleo de consola en `emu_core::Console`
4. Regístralo en `crates/nintendoverse/src/consoles.rs`
5. Envía un Pull Request

---

Desarrollado por **ZulaicaMod**  
Emulador de consolas Nintendo en un solo programa, hecho con Rust.
