use std::io::{ Stdout, Write, stdout };
use crossterm::cursor::{ Hide, MoveTo, Show };
use crossterm::queue;
use crossterm::terminal::{ BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate };
use crossterm::style::{ Color, ResetColor, SetBackgroundColor, SetForegroundColor };

use crate::CursorPos;
use crate::PopupMode;
use crate::popup::draw_popup;
use crate::terminal::TerminalPane;
use crate::utils::fit_width;

type DrawResult = Result<(), Box<dyn std::error::Error>>;

/// Qué partes de la pantalla hay que redibujar.
/// Si hay un popup abierto se redibuja siempre al final, para que quede encima.
#[derive(Clone, Copy, Default)]
pub struct Redraw {
  /// Borra la pantalla y redibuja todo (header, divisor y todas las regiones).
  /// Para cambios de layout: abrir/cerrar la terminal, cerrar un popup, redimensionar.
  pub full: bool,
  pub editor: bool,
  pub terminal: bool,
  pub status: bool,
}

impl Redraw {
  pub const ALL: Redraw = Redraw { full: true, editor: true, terminal: true, status: true };
  /// Texto, cursor, selección o scroll del editor (+ status, que muestra línea y columna).
  pub const EDITOR: Redraw = Redraw { full: false, editor: true, terminal: false, status: true };
  /// Output nuevo, input o foco de la terminal.
  pub const TERMINAL: Redraw = Redraw { full: false, editor: false, terminal: true, status: false };
  /// Solo la barra de estado (por ejemplo, para mostrar u ocultar un mensaje).
  pub const STATUS: Redraw = Redraw { full: false, editor: false, terminal: false, status: true };
  /// Navegación dentro de un popup (+ status, que muestra el directorio actual).
  pub const POPUP: Redraw = Redraw::STATUS;

  /// Combina dos pedidos de redibujado.
  pub fn merge(self, other: Redraw) -> Redraw {
    Redraw {
      full: self.full || other.full,
      editor: self.editor || other.editor,
      terminal: self.terminal || other.terminal,
      status: self.status || other.status,
    }
  }
}

/// Posiciones y tamaños de cada región, calculados una vez por frame.
struct Layout {
  width: usize,
  height: usize,
  /// Filas de texto visibles en el editor
  visible: usize,
  editor_width: usize,
  /// Ancho del editor sin los márgenes < y >
  editor_usable: usize,
  /// Columna donde empieza el panel de la terminal
  panel_x: usize,
  panel_width: usize,
}

impl Layout {
  fn new(has_terminal: bool, ui_lines: usize) -> std::io::Result<Self> {
    let (w, h) = crossterm::terminal::size()?;
    let (width, height) = (w as usize, h as usize);

    // Si hay terminal abierta: editor en la mitad izquierda, terminal en la derecha.
    // Si no: el editor ocupa todo el ancho.
    let (editor_width, panel_x) = if has_terminal {
      let half = width / 2;
      (half.saturating_sub(1), half + 1) // -1 para dejar espacio al divisor
    } else {
      (width, 0)
    };

    Ok(Layout {
      width,
      height,
      visible: height.saturating_sub(ui_lines + 1),
      editor_width,
      editor_usable: editor_width.saturating_sub(2),
      panel_x,
      panel_width: width.saturating_sub(panel_x),
    })
  }
}

#[allow(clippy::too_many_arguments)]
pub fn draw(
  lines: &[String],
  cursor: &CursorPos,
  selection_start: Option<CursorPos>,
  scroll_x: usize,
  scroll_y: usize,
  ui_lines: usize,
  popup: &Option<PopupMode>,
  popup_input: &str,
  file_label: &str,
  terminal: &Option<TerminalPane>,
  terminal_focus: bool,
  message: Option<&str>,
  what: Redraw,
) -> DrawResult {
  let layout = Layout::new(terminal.is_some(), ui_lines)?;
  let mut out = stdout();

  // queue! solo encola los comandos; recién se mandan a la consola en el flush() del final.
  // El synchronized update hace que las terminales que lo soportan muestren el frame
  // completo de una vez (las que no lo soportan lo ignoran).
  queue!(out, BeginSynchronizedUpdate, Hide)?;

  if what.full {
    queue!(out, Clear(ClearType::All))?;
    draw_header(&mut out, &layout)?;
    if terminal.is_some() {
      draw_divider(&mut out, &layout, ui_lines)?;
    }
  }

  if what.full || what.editor {
    draw_editor(&mut out, &layout, ui_lines, lines, cursor, selection_start, scroll_x, scroll_y)?;
  }

  if let Some(term) = terminal
    && (what.full || what.terminal)
  {
    draw_terminal(&mut out, &layout, ui_lines, term, terminal_focus)?;
  }

  if what.full || what.status {
    draw_status(&mut out, &layout, cursor, scroll_x, scroll_y, file_label, message)?;
  }

  // El popup va último para que quede por encima de lo que se haya redibujado
  if let Some(mode) = popup {
    let popup_data = mode.to_popup(popup_input);
    draw_popup(&popup_data, layout.width, layout.height)?;
  } else {
    place_cursor(&mut out, &layout, ui_lines, cursor, scroll_x, scroll_y, terminal, terminal_focus)?;
    queue!(out, Show)?;
  }

  queue!(out, EndSynchronizedUpdate)?;
  out.flush()?;
  Ok(())
}

fn draw_header(out: &mut Stdout, layout: &Layout) -> DrawResult {
  let text = format!("camelCase Editor v{}  -  ctrl + H ayuda", env!("CARGO_PKG_VERSION"));
  let left_padding = layout.width.saturating_sub(text.chars().count()) / 2;
  let centered = format!("{}{}", " ".repeat(left_padding), text);

  queue!(out, MoveTo(0, 0), SetForegroundColor(Color::Black), SetBackgroundColor(Color::Red))?;
  write!(out, "{}", fit_width(&centered, layout.width))?;
  queue!(out, ResetColor)?;
  Ok(())
}

fn draw_divider(out: &mut Stdout, layout: &Layout, ui_lines: usize) -> DrawResult {
  let div_x = layout.editor_width as u16;
  queue!(out, SetForegroundColor(Color::Red))?;
  for y in ui_lines..layout.height.saturating_sub(1) {
    queue!(out, MoveTo(div_x, y as u16))?;
    write!(out, "│")?;
  }
  queue!(out, ResetColor)?;
  Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_editor(
  out: &mut Stdout,
  layout: &Layout,
  ui_lines: usize,
  lines: &[String],
  cursor: &CursorPos,
  selection_start: Option<CursorPos>,
  scroll_x: usize,
  scroll_y: usize,
) -> DrawResult {
  // Cada fila escribe exactamente editor_width columnas (rellena con espacios),
  // así pisa lo que había antes sin necesidad de borrar la pantalla.
  for screen_y in 0..layout.visible {
    let line_idx = scroll_y + screen_y;
    let draw_y = ui_lines + screen_y;

    queue!(out, MoveTo(0, draw_y as u16))?;

    let Some(line) = lines.get(line_idx) else {
      write!(out, "{}", " ".repeat(layout.editor_width))?;
      continue;
    };

    let chars: Vec<char> = line.chars().collect();
    let total_chars = chars.len();

    let left_hidden = scroll_x > 0;
    let right_hidden = scroll_x + layout.editor_usable < total_chars;

    if left_hidden {
      queue!(out, SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkRed))?;
      write!(out, "<")?;
      queue!(out, ResetColor)?;
    } else {
      write!(out, " ")?;
    }

    for i in 0..layout.editor_usable {
      let char_idx = scroll_x + i;
      let Some(&c) = chars.get(char_idx) else {
        write!(out, " ")?;
        continue;
      };

      let pos = CursorPos { x: char_idx, y: line_idx };
      let selected = selection_start
        .is_some_and(|start| crate::selection::is_selected(pos, start, *cursor));

      if selected {
        queue!(out, SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkGrey))?;
        write!(out, "{}", c)?;
        queue!(out, ResetColor)?;
      } else {
        write!(out, "{}", c)?;
      }
    }

    if right_hidden {
      queue!(out, SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkRed))?;
      write!(out, ">")?;
      queue!(out, ResetColor)?;
    } else {
      write!(out, " ")?;
    }
  }
  Ok(())
}

fn draw_terminal(
  out: &mut Stdout,
  layout: &Layout,
  ui_lines: usize,
  term: &TerminalPane,
  terminal_focus: bool,
) -> DrawResult {
  let panel_x = layout.panel_x as u16;
  let panel_width = layout.panel_width;
  let input_area_y = layout.height.saturating_sub(2); // fila encima del status
  let output_lines = layout.visible.saturating_sub(1); // -1 para el input

  // Header del panel
  queue!(out, MoveTo(panel_x, ui_lines as u16), SetForegroundColor(Color::Black), SetBackgroundColor(Color::Red))?;
  let focus_marker = if terminal_focus { " [foco]" } else { "" };
  let header = format!(" {}{}  {}", term.shell, focus_marker, term.cwd);
  write!(out, "{}", fit_width(&header, panel_width))?;
  queue!(out, ResetColor)?;

  // Output de la terminal
  let output_start_y = ui_lines + 1;
  for row in 0..output_lines.saturating_sub(1) {
    let line_idx = term.scroll_y.saturating_sub(output_lines.saturating_sub(2)) + row;
    let draw_y = output_start_y + row;

    queue!(out, MoveTo(panel_x, draw_y as u16))?;
    let content = match term.lines.get(line_idx) {
      Some(l) => fit_width(l, panel_width),
      None => " ".repeat(panel_width),
    };
    write!(out, "{}", content)?;
  }

  // Input de la terminal
  queue!(out, MoveTo(panel_x, input_area_y as u16), SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkGrey))?;
  let input_display = format!("> {}", term.input);
  write!(out, "{}", fit_width(&input_display, panel_width))?;
  queue!(out, ResetColor)?;
  Ok(())
}

fn draw_status(
  out: &mut Stdout,
  layout: &Layout,
  cursor: &CursorPos,
  scroll_x: usize,
  scroll_y: usize,
  file_label: &str,
  message: Option<&str>,
) -> DrawResult {
  // si hay un mensaje (error o aviso) se muestra en lugar del status normal, en otro color
  let (status, bg) = match message {
    Some(msg) => (format!(" {}", msg), Color::Yellow),
    None => (
      format!(
        " Linea {} | Columna {} | Scroll X:{} Y:{} | {}",
        cursor.y + 1, cursor.x + 1, scroll_x, scroll_y, file_label
      ),
      Color::Red,
    ),
  };
  let status_y = layout.height.saturating_sub(1) as u16;
  queue!(out, MoveTo(0, status_y), SetForegroundColor(Color::Black), SetBackgroundColor(bg))?;
  // fit_width: si el path es largo se corta en vez de pasarse de línea
  write!(out, "{}", fit_width(&status, layout.width))?;
  queue!(out, ResetColor)?;
  Ok(())
}

#[allow(clippy::too_many_arguments)]
fn place_cursor(
  out: &mut Stdout,
  layout: &Layout,
  ui_lines: usize,
  cursor: &CursorPos,
  scroll_x: usize,
  scroll_y: usize,
  terminal: &Option<TerminalPane>,
  terminal_focus: bool,
) -> DrawResult {
  if terminal_focus {
    // cursor al final del input de la terminal
    if let Some(term) = terminal {
      let input_area_y = layout.height.saturating_sub(2) as u16;
      // contar caracteres (no bytes) para que el cursor no se corra con 'ñ' o acentos
      let input_chars = term.input.chars().count();
      let cx = (layout.panel_x + 2 + input_chars)
        .min(layout.panel_x + layout.panel_width.saturating_sub(1)) as u16;
      queue!(out, MoveTo(cx, input_area_y))?;
    }
  } else {
    let screen_y = cursor.y.saturating_sub(scroll_y) + ui_lines;
    let screen_x = cursor
      .x
      .saturating_sub(scroll_x)
      .saturating_add(1)
      .min(layout.editor_width.saturating_sub(1));
    queue!(out, MoveTo(screen_x as u16, screen_y as u16))?;
  }
  Ok(())
}

pub fn is_separator(c: char) -> bool {
  c == ' ' || c == '.' || c == '?' || c == '<' || c == '>' || c == '|'
    || c == '/' || c == '\\' || c == '"' || c == '\'' || c == ';' || c == '@'
}
