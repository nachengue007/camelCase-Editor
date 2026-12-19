#!/bin/sh
# Instala camelCase Editor en Linux para el usuario actual (no hace falta sudo):
#   - el programa en ~/.local/bin
#   - el icono y el acceso en el menú de aplicaciones
# Uso:  ./install.sh            instalar
#       ./install.sh --uninstall desinstalar
set -e

BIN_DIR="$HOME/.local/bin"
ICON_DIR="$HOME/.local/share/icons/hicolor/256x256/apps"
APP_DIR="$HOME/.local/share/applications"

refrescar() {
  # que el menú se entere de los cambios (si estas herramientas están instaladas)
  command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APP_DIR" || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$HOME/.local/share/icons/hicolor" || true
}

if [ "$1" = "--uninstall" ]; then
  rm -f "$BIN_DIR/camelCaseEditor" "$ICON_DIR/camelcase-editor.png" "$APP_DIR/camelcase-editor.desktop"
  refrescar
  echo "camelCase Editor desinstalado."
  exit 0
fi

# siempre desde la carpeta del proyecto, aunque se llame desde otro lado
cd "$(dirname "$0")"

cargo build --release
install -Dm755 target/release/camelCaseEditor "$BIN_DIR/camelCaseEditor"
install -Dm644 assets/icon.png "$ICON_DIR/camelcase-editor.png"
install -Dm644 assets/camelcase-editor.desktop "$APP_DIR/camelcase-editor.desktop"
refrescar

echo "camelCase Editor instalado: buscalo en el menú de aplicaciones."
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "Ojo: $BIN_DIR no está en el PATH; agregalo para poder correr 'camelCaseEditor' desde la terminal." ;;
esac
