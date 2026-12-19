use std::io::{ Write, stdout };
use crossterm::cursor::{ MoveTo };
use crossterm::execute;
use crossterm::terminal::{ Clear, ClearType };
use crossterm::style::{ Color, ResetColor, SetBackgroundColor, SetForegroundColor };

use crate::CursorPos;
use crate::PopupMode;
use crate::popup::draw_popup;
use crate::terminal::TerminalPane;
use crate::utils::fit_width;

pub fn draw(
  lines: &Vec<String>,
  cursor: &CursorPos,
  selection_start: Option<CursorPos>,
  scroll_x: usize,
  scroll_y: usize,
  ui_lines: usize,
  popup: &Option<PopupMode>,
  popup_input: &str,
  path: &str,
  terminal: &Option<TerminalPane>,
  terminal_focus: bool,
) -> Result<(), Box<dyn std::error::Error>> {
  let (term_width, term_height) = crossterm::terminal::size()?;
  let term_width = term_width as usize;
  let term_height = term_height as usize;

  execute!(stdout(), Clear(ClearType::All))?;

  // Header
  execute!(stdout(), MoveTo(0, 0))?;

  let text = format!("camelCase Editor v{}  -  ctrl + H ayuda", env!("CARGO_PKG_VERSION"));
  let left_padding  = (term_width.saturating_sub(text.len())) / 2;
  let right_padding = term_width.saturating_sub(text.len()).saturating_sub(left_padding);

  execute!(stdout(), SetForegroundColor(Color::Black), SetBackgroundColor(Color::Red))?;
  print!("{}{}{}", " ".repeat(left_padding), text, " ".repeat(right_padding));
  execute!(stdout(), ResetColor)?;

  // linea vacia debajo
  execute!(stdout(), MoveTo(0, 1))?;
  print!("");

  let visible = term_height.saturating_sub(ui_lines + 1);

  // Layout
  // Si hay terminal abierta: editor ocupa mitad izquierda, terminal mitad derecha
  // Si no: editor ocupa todo el ancho
  let (editor_width, term_panel_x) = if terminal.is_some() {
    let half = term_width / 2;
    (half.saturating_sub(1), half + 1) // -1 para dejar espacio al divisor
  } else {
    (term_width, 0)
  };

  let editor_usable = editor_width.saturating_sub(2); // margen < y >

  // Divisor
  if terminal.is_some() {
    let div_x = editor_width as u16;
    execute!(stdout(), SetForegroundColor(Color::Red))?;
    for y in ui_lines..term_height.saturating_sub(1) {
      execute!(stdout(), MoveTo(div_x, y as u16))?;
      print!("│");
    }
    execute!(stdout(), ResetColor)?;
  }

  // Editor
  for screen_y in 0..visible {
    let line_idx = scroll_y + screen_y;
    let draw_y = ui_lines + screen_y;

    execute!(stdout(), MoveTo(0, draw_y as u16))?;

    if line_idx >= lines.len() {
      print!("{}", " ".repeat(editor_width));
      continue;
    }

    let line = &lines[line_idx];
    let chars: Vec<char> = line.chars().collect();
    let total_chars = chars.len();

    let left_hidden = scroll_x > 0;
    let right_hidden = scroll_x + editor_usable < total_chars;

    if left_hidden {
      execute!(stdout(), SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkRed))?;
      print!("<");
      execute!(stdout(), ResetColor)?;
    } else {
      print!(" ");
    }

    for i in 0..editor_usable {
      let char_idx = scroll_x + i;
      if char_idx >= total_chars {
        print!(" ");
        continue;
      }
      let c = chars[char_idx];
      let pos = CursorPos { x: char_idx, y: line_idx };

      if let Some(start) = selection_start.as_ref() {
        if crate::selection::is_selected(pos, *start, *cursor) {
          execute!(stdout(), SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkGrey))?;
          print!("{}", c);
          execute!(stdout(), ResetColor)?;
        } else {
          print!("{}", c);
        }
      } else {
        print!("{}", c);
      }
    }

    if right_hidden {
      execute!(stdout(), SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkRed))?;
      print!(">");
      execute!(stdout(), ResetColor)?;
    } else {
      print!(" ");
    }
  }

  // Terminal
  if let Some(term) = terminal {
    let panel_width   = term_width.saturating_sub(term_panel_x);
    let input_area_y  = term_height.saturating_sub(2); // fila encima del status
    let output_lines  = visible.saturating_sub(1);     // -1 para el input

    // Header del panel
    execute!(stdout(), MoveTo(term_panel_x as u16, ui_lines as u16))?;
    execute!(stdout(), SetForegroundColor(Color::Black), SetBackgroundColor(Color::Red))?;
    let focus_marker = if terminal_focus { " [foco]" } else { "" };
    let header = format!(" {}{}  {}", term.shell, focus_marker, term.cwd);
    print!("{}", fit_width(&header, panel_width));
    execute!(stdout(), ResetColor)?;

    // Output del terminal
    let output_start_y = ui_lines + 1;
    for row in 0..output_lines.saturating_sub(1) {
      let line_idx = term.scroll_y.saturating_sub(output_lines.saturating_sub(2)) + row;
      let draw_y   = output_start_y + row;

      execute!(stdout(), MoveTo(term_panel_x as u16, draw_y as u16))?;

      let content = match term.lines.get(line_idx) {
        Some(l) => fit_width(l, panel_width),
        None => " ".repeat(panel_width),
      };
      print!("{}", content);
    }

    // input del terminal
    execute!(stdout(), MoveTo(term_panel_x as u16, input_area_y as u16))?;
    execute!(stdout(), SetForegroundColor(Color::Black), SetBackgroundColor(Color::DarkGrey))?;
    let input_display = format!("> {}", term.input);
    print!("{}", fit_width(&input_display, panel_width));
    execute!(stdout(), ResetColor)?;
  }

  // Status
  let status_y = term_height - 1;
  execute!(stdout(), MoveTo(0, status_y as u16))?;
  print!("{}", " ".repeat(term_width));
  execute!(stdout(), MoveTo(0, status_y as u16))?;

  execute!(stdout(), SetForegroundColor(Color::Black), SetBackgroundColor(Color::Red))?;
  let status = format!(
    " Linea {} | Columna {} | Scroll X:{} Y:{} | Path {}",
    cursor.y + 1, cursor.x + 1, scroll_x, scroll_y, path
  );
  print!("{:<width$}", status, width = term_width);
  execute!(stdout(), ResetColor)?;

  // Popups
  if let Some(mode) = popup {
    let popup_data = mode.to_popup(popup_input);
    let _ = draw_popup(&popup_data, term_width, term_height);
  }

  // Pos cursor
  if popup.is_none() {
    if terminal_focus {
      // cursor al final del input del terminal
      if let Some(term) = terminal {
        let input_area_y = term_height.saturating_sub(2) as u16;
        let panel_width  = term_width.saturating_sub(term_panel_x);
        // contar caracteres (no bytes) para que el cursor no se corra con 'ñ' o acentos
        let input_chars = term.input.chars().count();
        let cx = (term_panel_x + 2 + input_chars)
          .min(term_panel_x + panel_width.saturating_sub(1)) as u16;
        execute!(stdout(), MoveTo(cx, input_area_y))?;
      }
    } else {
      let screen_y = cursor.y.saturating_sub(scroll_y) + ui_lines;
      let screen_x = cursor
        .x
        .saturating_sub(scroll_x)
        .saturating_add(1)
        .min(editor_width.saturating_sub(1));
      execute!(stdout(), MoveTo(screen_x as u16, screen_y as u16))?;
    }
  }

  stdout().flush()?;
  Ok(())
}

pub fn is_separator(c: char) -> bool {
  c == ' ' || c == '.' || c == '?' || c == '<' || c == '>' || c == '|'
    || c == '/' || c == '\\' || c == '"' || c == '\'' || c == ';' || c == '@'
}