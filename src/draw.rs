use std::io::{ Stdout, Write, stdout };
use crossterm::cursor::{ Hide, MoveTo, Show };
use crossterm::queue;
use crossterm::terminal::{ BeginSynchronizedUpdate, Clear, ClearType, EndSynchronizedUpdate };
use crossterm::style::{ Attribute, Color, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor };

use crate::CursorPos;
use crate::PopupMode;
use crate::popup::{ draw_popup, message_popup };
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

/// Filas y columnas del panel de la terminal (el tamaño que tiene que tener el PTY).
pub fn terminal_size(ui_lines: usize) -> std::io::Result<(u16, u16)> {
  let layout = Layout::new(true, ui_lines)?;
  let rows = terminal_rows(&layout).max(1);
  let cols = layout.panel_width.max(1);
  Ok((rows.min(u16::MAX as usize) as u16, cols.min(u16::MAX as usize) as u16))
}

/// Filas de salida de la terminal: desde abajo del header del panel hasta arriba del status.
fn terminal_rows(layout: &Layout) -> usize {
  layout.visible.saturating_sub(1)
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
    draw_status(&mut out, &layout, cursor, scroll_x, scroll_y, file_label)?;
  }

  // El popup va último para que quede por encima de lo que se haya redibujado
  // Los avisos van en un popup: adentro del popup abierto si hay uno (guardar/abrir),
  // si no en un recuadro propio que se cierra con la próxima tecla
  if let Some(mode) = popup {
    let popup_data = mode.to_popup(message);
    draw_popup(&popup_data, layout.width, layout.height)?;
  } else if let Some(msg) = message {
    // el cursor queda escondido para que no aparezca encima del recuadro
    draw_popup(&message_popup(msg), layout.width, layout.height)?;
  } else {
    if place_cursor(&mut out, &layout, ui_lines, cursor, scroll_x, scroll_y, terminal, terminal_focus)? {
      queue!(out, Show)?;
    }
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

  // Header del panel
  queue!(out, MoveTo(panel_x, ui_lines as u16), SetForegroundColor(Color::Black), SetBackgroundColor(Color::Red))?;
  let mut marks = String::new();
  if terminal_focus { marks.push_str(" [foco]"); }
  if term.is_scrolled() { marks.push_str(" [historial: Ctrl+↓/AvPág para volver]"); }
  if term.exited { marks.push_str(" [terminada: Ctrl+2 para cerrar]"); }
  let header = format!(" {}{}  {}", term.shell, marks, term.cwd);
  write!(out, "{}", fit_width(&header, panel_width))?;
  queue!(out, ResetColor)?;

  // Pantalla emulada, celda por celda; las celdas seguidas con el mismo estilo
  // se escriben juntas para no mandar un cambio de color por cada letra
  let screen = term.screen();
  let start_y = ui_lines + 1;
  for row in 0..terminal_rows(layout) {
    queue!(out, MoveTo(panel_x, (start_y + row) as u16))?;
    let mut run = String::new();
    let mut run_style = CellStyle::default();
    let mut col = 0;
    while col < panel_width {
      let (text, style) = match screen.cell(row as u16, col as u16) {
        // la segunda mitad de un caracter ancho (ej. un emoji) ya se dibujó con la primera
        Some(cell) if cell.is_wide_continuation() => { col += 1; continue; }
        Some(cell) if cell.has_contents() => (cell.contents(), CellStyle::of(cell)),
        Some(cell) => (" ", CellStyle::of(cell)),
        None => (" ", CellStyle::default()),
      };
      if style != run_style && !run.is_empty() {
        write_run(out, &run, run_style)?;
        run.clear();
      }
      run_style = style;
      run.push_str(text);
      col += 1;
    }
    write_run(out, &run, run_style)?;
  }
  Ok(())
}

/// Colores y atributos de una celda de la terminal
#[derive(Clone, Copy, PartialEq, Default)]
struct CellStyle {
  fg: vt100::Color,
  bg: vt100::Color,
  bold: bool,
  underline: bool,
  inverse: bool,
}

impl CellStyle {
  fn of(cell: &vt100::Cell) -> Self {
    CellStyle {
      fg: cell.fgcolor(),
      bg: cell.bgcolor(),
      bold: cell.bold(),
      underline: cell.underline(),
      inverse: cell.inverse(),
    }
  }
}

fn vt_color(c: vt100::Color) -> Color {
  match c {
    vt100::Color::Default => Color::Reset,
    vt100::Color::Idx(i) => Color::AnsiValue(i),
    vt100::Color::Rgb(r, g, b) => Color::Rgb { r, g, b },
  }
}

fn write_run(out: &mut Stdout, text: &str, style: CellStyle) -> DrawResult {
  if text.is_empty() {
    return Ok(());
  }
  queue!(out, SetForegroundColor(vt_color(style.fg)), SetBackgroundColor(vt_color(style.bg)))?;
  if style.bold { queue!(out, SetAttribute(Attribute::Bold))?; }
  if style.underline { queue!(out, SetAttribute(Attribute::Underlined))?; }
  if style.inverse { queue!(out, SetAttribute(Attribute::Reverse))?; }
  write!(out, "{}", text)?;
  queue!(out, SetAttribute(Attribute::Reset), ResetColor)?;
  Ok(())
}

fn draw_status(
  out: &mut Stdout,
  layout: &Layout,
  cursor: &CursorPos,
  scroll_x: usize,
  scroll_y: usize,
  file_label: &str,
) -> DrawResult {
  let status = format!(
    " Linea {} | Columna {} | Scroll X:{} Y:{} | {}",
    cursor.y + 1, cursor.x + 1, scroll_x, scroll_y, file_label
  );
  let status_y = layout.height.saturating_sub(1) as u16;
  queue!(out, MoveTo(0, status_y), SetForegroundColor(Color::Black), SetBackgroundColor(Color::Red))?;
  // fit_width: si el path es largo se corta en vez de pasarse de línea
  write!(out, "{}", fit_width(&status, layout.width))?;
  queue!(out, ResetColor)?;
  Ok(())
}

#[allow(clippy::too_many_arguments)]
/// Pone el cursor donde corresponde. Retorna false si no hay que mostrarlo.
fn place_cursor(
  out: &mut Stdout,
  layout: &Layout,
  ui_lines: usize,
  cursor: &CursorPos,
  scroll_x: usize,
  scroll_y: usize,
  terminal: &Option<TerminalPane>,
  terminal_focus: bool,
) -> std::io::Result<bool> {
  if terminal_focus {
    // el cursor de la terminal está donde lo dejó el programa que corre en ella
    let Some(term) = terminal else { return Ok(false) };
    let screen = term.screen();
    if term.exited || term.is_scrolled() || screen.hide_cursor() {
      return Ok(false);
    }
    let (row, col) = screen.cursor_position();
    let x = (layout.panel_x + col as usize).min(layout.panel_x + layout.panel_width.saturating_sub(1));
    let y = ui_lines + 1 + row as usize;
    queue!(out, MoveTo(x as u16, y as u16))?;
  } else {
    let screen_y = cursor.y.saturating_sub(scroll_y) + ui_lines;
    let screen_x = cursor
      .x
      .saturating_sub(scroll_x)
      .saturating_add(1)
      .min(layout.editor_width.saturating_sub(1));
    queue!(out, MoveTo(screen_x as u16, screen_y as u16))?;
  }
  Ok(true)
}

pub fn is_separator(c: char) -> bool {
  c == ' ' || c == '.' || c == '?' || c == '<' || c == '>' || c == '|'
    || c == '/' || c == '\\' || c == '"' || c == '\'' || c == ';' || c == '@'
}
