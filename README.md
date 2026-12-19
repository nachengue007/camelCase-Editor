# camelCase Editor

<img src="assets/icon.png" alt="icono" width="96" align="right">

Editor de texto para la terminal, hecho en Rust. Funciona en **Windows y Linux** y trae una terminal integrada, así que podés editar y correr comandos sin salir del editor.

## Características

- **Edición de texto** con selección (Shift + flechas), copiar, cortar y pegar con el portapapeles del sistema.
- **Deshacer y rehacer** (Ctrl+Z / Ctrl+Y). Deshace por palabras, no letra por letra, y si volvés a lo que está guardado deja de marcar `[modificado]`.
- **Cierre automático** de `{}`, `[]`, `()`, `''` y `""`, con indentación al apretar Enter entre llaves.
- **Selector de archivos** para abrir y guardar: escribís para filtrar, Tab completa y Enter elige. También sirve para elegir la carpeta de trabajo.
- **Terminal integrada** (PowerShell en Windows, tu `$SHELL` en Linux):
  - colores y programas interactivos;
  - Ctrl+C para cortar el programa que está corriendo;
  - historial para ver la salida anterior.
- **Avisos en ventana**: los mensajes (guardado, errores, cambios sin guardar) aparecen en un recuadro en el centro.
- **Protección de cambios**: si tenés algo sin guardar, avisa antes de salir o de abrir otro archivo.

## Descarga

En la página de [Releases](https://github.com/nachengue007/camelCase-Editor/releases) está la última versión:

| Archivo | Para |
|---|---|
| `camelCaseEditor-X.Y.Z-setup.exe` | **Windows**: instalador (recomendado) |
| `camelCaseEditor-X.Y.Z-windows.zip` | Windows sin instalar: solo el `.exe` |
| `camelCaseEditor-X.Y.Z-linux.tar.gz` | **Linux**: programa compilado + instalador |

### Windows

Ejecutá el `setup.exe`. No pide permisos de administrador: se instala para tu usuario. Si querés instalarlo para todos los usuarios de la PC, elegilo en la primera pantalla.

El instalador hace esto:
- agrega el programa al menú Inicio (y al escritorio, si lo marcás);
- lo agrega al `PATH`, así podés abrirlo escribiendo `camelCaseEditor` en cualquier terminal;
- lo deja en "Agregar o quitar programas", para desinstalarlo desde ahí.

El programa no está firmado digitalmente, así que la primera vez Windows puede mostrar **"Windows protegió su PC"** (SmartScreen). Tocá **Más información → Ejecutar de todas formas**.

### Linux

```bash
tar -xzf camelCaseEditor-X.Y.Z-linux.tar.gz
cd camelCaseEditor-X.Y.Z-linux
./install.sh
```

Instala para tu usuario, sin `sudo`:
- el programa en `~/.local/bin`;
- el icono y el acceso en el menú de aplicaciones (buscalo como "camelCase Editor").

Para desinstalarlo: `./install.sh --uninstall`.

## Compilarlo uno mismo

Requisitos:
- [Rust](https://rustup.rs) 1.85 o superior (el proyecto usa la edición 2024).
- En Windows, las herramientas de compilación de C++ que pide `rustup` al instalarse (también se usan para meter el icono en el `.exe`).

```bash
git clone https://github.com/nachengue007/camelCase-Editor.git
cd camelCase-Editor
```

**Windows:**

```powershell
cargo build --release
```

El programa queda en `target\release\camelCaseEditor.exe`, con su icono y sin depender de ninguna DLL extra. Podés copiarlo a cualquier carpeta que esté en el `PATH`.

Para armar el instalador hace falta [Inno Setup 6](https://jrsoftware.org/isinfo.php). Queda en `dist\`:

```powershell
iscc installer\camelCaseEditor.iss
```

**Linux:** `./install.sh` compila e instala, igual que con la descarga.

## Publicar una versión

1. Cambiá la versión en `Cargo.toml` y commiteá.
2. Creá y subí el tag con esa versión:
   ```bash
   git tag v1.0.0
   git push origin v1.0.0
   ```

GitHub Actions corre los tests, compila en Windows y Linux, y publica los tres archivos en Releases.

## Uso

```bash
camelCaseEditor            # arranca en tu carpeta de usuario
camelCaseEditor ../proyecto  # arranca en esa carpeta
```

Desde el código fuente: `cargo run` (o `cargo run -- ../proyecto`).

La carpeta de inicio es donde se abre el selector de archivos y donde arranca la terminal. Se puede cambiar después con Ctrl+O, eligiendo "usar esta carpeta".

## Atajos de teclado

Con **Ctrl+H** se ven todos desde el editor.

### Archivos

| Tecla | Acción |
|---|---|
| Ctrl+S | Guardar (pregunta el nombre si el archivo es nuevo) |
| Ctrl+G | Guardar como |
| Ctrl+O | Abrir un archivo o elegir carpeta |
| Ctrl+Q | Salir |

### Edición

| Tecla | Acción |
|---|---|
| Ctrl+C / Ctrl+X / Ctrl+V | Copiar / cortar / pegar |
| Ctrl+Z | Deshacer |
| Ctrl+Y o Ctrl+Shift+Z | Rehacer |
| Shift + flechas | Seleccionar |
| Ctrl + flechas | Moverse por palabra |
| Inicio / Fin | Principio / final de la línea |
| Ctrl+Inicio / Ctrl+Fin | Principio / final del documento |

### Terminal

| Tecla | Acción |
|---|---|
| Ctrl+2 o Alt+2 | Abrir la terminal o pasarle el foco |
| Ctrl+1 o Alt+1 | Volver al editor |
| Ctrl+C | Cortar el programa que está corriendo |
| Ctrl+V | Pegar |
| Ctrl+↑ / Ctrl+↓ | Ver la salida anterior de a una línea |
| RePág / AvPág | Ver la salida anterior de a una pantalla |

En Linux muchas terminales no distinguen Ctrl+1 de un `1` común: por eso existe la alternativa con Alt.

### Selector de archivos (Ctrl+O, Ctrl+G)

| Tecla | Acción |
|---|---|
| Escribir | Filtrar la lista (o el nombre del archivo, al guardar) |
| Tab | Completar el nombre |
| ↑ / ↓, RePág / AvPág | Moverse por la lista |
| Enter | Abrir, guardar, entrar a la carpeta o usar esta carpeta |
| Ctrl+↑ o Backspace (con el campo vacío) | Subir una carpeta |
| Esc | Cerrar |

Los avisos se cierran con Enter o Esc. Cualquier otra tecla también los cierra y hace lo suyo, así podés seguir escribiendo.

## Estructura del proyecto

```
camelCase-Editor/
├── assets/
│   ├── icon.ico                  icono para Windows (va dentro del .exe)
│   ├── icon.png                  icono para Linux
│   └── camelcase-editor.desktop  acceso del menú de aplicaciones en Linux
├── src/
│   ├── main.rs        bucle principal y manejo de teclas
│   ├── draw.rs        dibujo de la pantalla (redibuja solo lo que cambió)
│   ├── popup.rs       ventanas: ayuda, avisos, abrir y guardar
│   ├── picker.rs      lógica del selector de archivos
│   ├── terminal.rs    terminal integrada (PTY + emulador vt100)
│   ├── history.rs     deshacer y rehacer
│   ├── cursor.rs      posición del cursor
│   ├── moves.rs       movimientos del cursor
│   ├── selection.rs   selección, copiar, cortar y pegar
│   ├── file.rs        leer, guardar y listar carpetas
│   └── utils.rs       funciones de ayuda (anchos, rutas, texto)
├── installer/
│   └── camelCaseEditor.iss       script del instalador de Windows (Inno Setup)
├── .cargo/config.toml el .exe de Windows sin depender del runtime de C++
├── .github/workflows/
│   └── release.yml    publica las descargas en Releases al subir un tag
├── build.rs           mete el icono en el .exe en Windows
├── install.sh         instalador para Linux
├── Cargo.toml
└── README.md
```

## Tests

```bash
cargo test
```

Hay además un test que abre una shell real (salida, Ctrl+C e historial). No corre por defecto:

```bash
cargo test -- --ignored
```

## Contribuciones

Las contribuciones son bienvenidas. Abrí un issue o un pull request con tu sugerencia.

## Licencia

[MIT](LICENSE) © 2026 Ignacio Fonseca
