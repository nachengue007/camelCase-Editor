use std::io::{ stdout };
use crossterm::execute;
use crossterm::cursor::Show;
use crossterm::event::{ Event, KeyCode, KeyEventKind, KeyModifiers, poll, read };
use std::time::Duration;
use crossterm::terminal::{ EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, size };

mod cursor;
use cursor::CursorPos;

mod draw;
use draw::{ draw, Redraw };

mod selection;
use selection::{ start_selection_if_needed, has_selection, delete_selection, get_selected_text, paste_text };

mod moves;
use moves::{ move_word_left, move_word_right };

mod utils;
use utils::{ char_to_byte_idx, line_len_chars, set_windows_clipboard, get_windows_clipboard, strip_unc };

mod file;
use file::{ save_file, open_file, list_directory };
use std::path::Path;

mod popup;
use popup::PopupMode;

mod terminal;
use terminal::TerminalPane;

/// Devuelve la consola a su estado normal: sale de la pantalla alternativa,
/// muestra el cursor y desactiva el raw mode. Se puede llamar más de una vez.
fn restore_terminal() {
  let _ = execute!(stdout(), LeaveAlternateScreen, Show);
  let _ = disable_raw_mode();
}

/// Restaura la consola cuando se destruye, así también se restaura si main()
/// sale antes de tiempo por un error (con `?`).
struct TerminalGuard;

impl Drop for TerminalGuard {
  fn drop(&mut self) {
    restore_terminal();
  }
}

/// Texto de la barra de estado para el archivo: su ruta (o "[sin nombre]" y la carpeta
/// actual si todavía no se guardó) y una marca si tiene cambios sin guardar.
fn file_label(current_file: &Option<String>, dirty: bool, current_dir: &str) -> String {
  let mark = if dirty { " [modificado]" } else { "" };
  match current_file {
    Some(file) => format!("{}{}", file, mark),
    None => format!("[sin nombre]{} | {}", mark, current_dir),
  }
}

/// Arma el popup de "Guardar archivo" para la carpeta `dir`. Devuelve también el texto
/// inicial del input: el nombre del archivo actual, si ya tiene uno.
fn save_popup(dir: &str, current_file: &Option<String>) -> std::io::Result<(PopupMode, String)> {
  let entries = list_directory(dir)?;
  let name = current_file
    .as_deref()
    .and_then(|f| Path::new(f).file_name())
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_default();
  Ok((PopupMode::Save { selected: None, entries, scroll_y: 0, dir: dir.to_string() }, name))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
  // Argumento opcional: directorio de trabajo inicial
  // Uso: camelCaseEditor.exe [directorio]
  // Ej:  camelCaseEditor.exe C:\Users\nacho\Desktop\proyecto
  // Ej:  camelCaseEditor.exe ../proyecto
  let mut current_dir = std::env::args()
    .nth(1)
    .map(|arg| {
      let path = Path::new(&arg);
      // Convertir a ruta absoluta para evitar confusiones al navegar
      std::fs::canonicalize(path)
        .map(|p| strip_unc(p.to_string_lossy().to_string()))
        .unwrap_or_else(|_| arg)  // Si falla (no existe), usar el arg tal cual
    })
    // sin argumento: la carpeta actual, como ruta absoluta para mostrarla completa
    .unwrap_or_else(|| {
      std::env::current_dir()
        .map(|p| strip_unc(p.to_string_lossy().to_string()))
        .unwrap_or_else(|_| ".".to_string())
    });

  // Si el programa entra en pánico, primero se restaura la consola y después se
  // imprime el mensaje del pánico; si no, el mensaje queda en la pantalla alternativa
  // (y se borra al salir) y la consola queda en raw mode.
  let default_hook = std::panic::take_hook();
  std::panic::set_hook(Box::new(move |info| {
    restore_terminal();
    default_hook(info);
  }));

  enable_raw_mode()?;
  let _guard = TerminalGuard;

  execute!(stdout(),EnterAlternateScreen)?;

  let mut lines: Vec<String> = vec![String::new()];

  let mut popup: Option<PopupMode> = None;
  let mut popup_input: String = String::new();

  let mut cursor: CursorPos = CursorPos{ x: 0, y: 0 };
  let mut selection_start: Option<CursorPos> = None;

  let mut scroll_x: usize = 0;
  let mut scroll_y: usize = 0;

  let mut terminal: Option<TerminalPane> = None;
  let mut terminal_focus = false;

  // Mensaje (error o aviso) que se muestra en la barra de estado hasta la próxima tecla
  let mut message: Option<String> = None;

  // Archivo abierto (ruta completa); None si todavía no se guardó nunca
  let mut current_file: Option<String> = None;
  // true si hay cambios sin guardar
  let mut dirty = false;
  // Acción peligrosa que se avisó y espera confirmación repitiendo la tecla ('q' u 'o')
  let mut pending_confirm: Option<char> = None;

  draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &popup_input, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), Redraw::ALL)?;

  loop {
    // Con la terminal abierta se espera una tecla como máximo 16ms (~60 veces por segundo)
    // para poder mostrar el output nuevo de la terminal mientras no se escribe nada.
    // Sin terminal no hay nada que actualizar solo: se salta el poll y read() se queda
    // bloqueado hasta que llegue un evento, sin gastar CPU.
    if terminal.is_some() && !poll(Duration::from_millis(16))? {
      // si llego output nuevo, redibujar solo el panel de la terminal
      let had_output = terminal.as_mut().is_some_and(|term| term.poll());
      if had_output {
        draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &popup_input, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), Redraw::TERMINAL)?;
      }
      continue;
    }

    let event = read()?;

    // al redimensionar la ventana cambia todo el layout
    if let Event::Resize(_, _) = event {
      draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &popup_input, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), Redraw::ALL)?;
      continue;
    }

    if let Event::Key(key) = event {
      if key.kind != KeyEventKind::Press {
        continue;
      }

      // el mensaje de la barra de estado dura hasta la próxima tecla
      let had_message = message.take().is_some();
      // la confirmación vale solo si es la tecla inmediatamente siguiente al aviso
      let confirmed = pending_confirm.take();

      if !popup.is_none() {
        match key.code {
          KeyCode::Esc => {
            popup = None;
            popup_input.clear();
          }
      
          KeyCode::Enter => {
            match popup {
              Some(PopupMode::Save { selected, ref entries, .. }) => {
                match selected {
                  // "Guardar como:" está seleccionado: guardar con el nombre del input
                  None => {
                    if popup_input.trim().is_empty() {
                      message = Some("Escribí un nombre para el archivo".to_string());
                    } else {
                      let save_path = Path::new(&current_dir).join(&popup_input).to_string_lossy().to_string();
                      match save_file(&save_path, &lines) {
                        Ok(()) => {
                          message = Some(format!("Guardado en {}", save_path));
                          current_file = Some(save_path);
                          dirty = false;
                          popup = None;
                          popup_input.clear();
                        }
                        // si falla, el popup queda abierto para corregir el nombre o la carpeta
                        Err(e) => message = Some(format!("Error al guardar -> {}", e)),
                      }
                    }
                  }
                  // Una entrada del directorio está seleccionada
                  Some(selected) => {
                    let entry = entries[selected].clone();
                    let full_path = Path::new(&current_dir).join(&entry);
                    let full_path_str = full_path.to_string_lossy().to_string();

                    if full_path.is_dir() || entry.ends_with('/') || entry == ".." {
                        let next_dir = if entry == ".." {
                            let path = Path::new(&current_dir);
                            if let Ok(abs_path) = std::fs::canonicalize(path) {
                                strip_unc(abs_path.parent().unwrap_or(Path::new(".")).to_string_lossy().to_string())
                            } else {
                                path.parent().unwrap_or(Path::new(".")).to_string_lossy().to_string()
                            }
                        } else {
                            full_path_str
                        };

                        match list_directory(&next_dir) {
                            Ok(new_entries) => {
                                current_dir = next_dir;
                                popup = Some(PopupMode::Save { selected: None, entries: new_entries, scroll_y: 0, dir: current_dir.clone() });
                            }
                            Err(e) => message = Some(format!("Error al enlistar -> {}", e)),
                        }
                    } else {
                        // Seleccionó un archivo existente: poner su nombre en el input y subir a "Guardar como:"
                        popup_input = entry.clone();
                        if let Some(PopupMode::Save { selected, .. }) = &mut popup {
                            *selected = None;
                        }
                    }
                  }
                }
              }
          
              Some(PopupMode::Open { selected, ref entries, .. }) => {
                let entry = entries[selected].clone();
                let full_path = Path::new(&current_dir).join(&entry);
                let full_path_str = full_path.to_string_lossy().to_string();

                if full_path.is_dir() || entry.ends_with('/') || entry == ".." {
                    let next_dir = if entry == ".." {
                        let path = Path::new(&current_dir);
                        if let Ok(abs_path) = std::fs::canonicalize(path) {
                            strip_unc(abs_path.parent().unwrap_or(Path::new(".")).to_string_lossy().to_string())
                        } else {
                            path.parent().unwrap_or(Path::new(".")).to_string_lossy().to_string()
                        }
                    } else {
                        full_path_str
                    };

                    match list_directory(&next_dir) {
                        Ok(new_entries) => {
                            current_dir = next_dir;
                            popup = Some(PopupMode::Open { selected: 0, entries: new_entries, scroll_y: 0, dir: current_dir.clone() });
                        }
                        Err(e) => message = Some(format!("Error al enlistar -> {}", e)),
                    }
                } else {
                    match open_file(&full_path_str) {
                        Ok(new_lines) => {
                          lines = new_lines;
                          cursor = CursorPos { x: 0, y: 0 };
                          scroll_x = 0;
                          scroll_y = 0;
                          selection_start = None;
                          popup = None;
                          popup_input.clear();
                          if let Some(parent) = Path::new(&full_path_str).parent() {
                              current_dir = parent.to_string_lossy().to_string();
                          }
                          current_file = Some(full_path_str);
                          dirty = false;
                        }
                        Err(e) => message = Some(format!("Error al abrir -> {}", e)),
                    }
                }
              }
          
              Some(PopupMode::Help) => {
                popup = None;
                popup_input.clear();
              }
          
              None => {}
            }
          }

          KeyCode::Up => {
            if let Some(mode) = &mut popup {
                match mode {
                    PopupMode::Save { selected, entries, scroll_y, .. } => {
                        match *selected {
                            // desde "Guardar como:" salta al último archivo
                            None => {
                                *selected = Some(entries.len().saturating_sub(1));
                                let max_visible = 5;
                                let idx = entries.len().saturating_sub(1);
                                if idx >= *scroll_y + max_visible {
                                    *scroll_y = idx + 1 - max_visible;
                                }
                            }
                            // desde el primer archivo sube a "Guardar como:"
                            Some(0) => { *selected = None; *scroll_y = 0; }
                            Some(ref mut i) => {
                                *i -= 1;
                                //let max_visible = 5;
                                if *i < *scroll_y {
                                    *scroll_y = *i;
                                }
                            }
                        }
                    }
                    PopupMode::Open { selected, entries, scroll_y, .. } => {
                        if *selected > 0 {
                            *selected -= 1;
                        } else {
                            *selected = entries.len().saturating_sub(1);
                        }
                        let max_visible = 6;
                        if *selected < *scroll_y {
                            *scroll_y = *selected;
                        } else if *selected >= *scroll_y + max_visible {
                            *scroll_y = *selected - (max_visible - 1);
                        }
                    }
                    _ => {}
                }
            }
          }

          KeyCode::Down => {
            if let Some(mode) = &mut popup {
                match mode {
                    PopupMode::Save { selected, entries, scroll_y, .. } => {
                        match *selected {
                            // desde "Guardar como:" baja al primer archivo
                            None => {
                                if !entries.is_empty() {
                                    *selected = Some(0);
                                    *scroll_y = 0;
                                }
                            }
                            // desde el último archivo vuelve a "Guardar como:"
                            Some(ref mut i) if *i + 1 >= entries.len() => {
                                *selected = None;
                                *scroll_y = 0;
                            }
                            Some(ref mut i) => {
                                *i += 1;
                                let max_visible = 5;
                                if *i >= *scroll_y + max_visible {
                                    *scroll_y = *i + 1 - max_visible;
                                }
                            }
                        }
                    }
                    PopupMode::Open { selected, entries, scroll_y, .. } => {
                        if *selected + 1 < entries.len() {
                            *selected += 1;
                        } else {
                            *selected = 0;
                        }
                        let max_visible = 6;
                        if *selected < *scroll_y {
                            *scroll_y = *selected;
                        } else if *selected >= *scroll_y + max_visible {
                            *scroll_y = *selected - (max_visible - 1);
                        }
                    }
                    _ => {}
                }
            }
          }
      
          KeyCode::Backspace => {
            popup_input.pop();
          }
      
          KeyCode::Char(c) => {
            // solo el popup de guardar tiene un campo de texto
            if let Some(PopupMode::Save { .. }) = popup {
              popup_input.push(c);
            }
          }
      
          _ => {}
        }
      
        // si el popup se cerró hay que redibujar todo lo que tapaba;
        // si sigue abierto alcanza con redibujar el popup
        let what = if popup.is_none() { Redraw::ALL } else { Redraw::POPUP };
        draw(
          &lines,
          &cursor,
          selection_start,
          scroll_x,
          scroll_y,
          2,
          &popup,
          &popup_input,
          &file_label(&current_file, dirty, &current_dir),
          &terminal,
          terminal_focus,
          message.as_deref(),
          what,
        )?;
        continue;
      }

      // por defecto se redibuja la región que tiene el foco;
      // las teclas que afectan a otra región lo cambian más abajo
      let mut what = if terminal_focus { Redraw::TERMINAL } else { Redraw::EDITOR };

      match key.code {
        // foco al editor.
        // Alt+1 es la alternativa para Linux: la mayoria de las terminales
        // no mandan nada distinto para Ctrl+1 (llega como un '1' comun).
        KeyCode::Char('1')
          if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
            terminal_focus = false;
            what = Redraw::TERMINAL; // el header de la terminal muestra [foco]
          },

        // toggle terminal / foco al terminal (Alt+2 por lo mismo que Alt+1)
        KeyCode::Char('2')
          if key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) => {
            if terminal.is_none() {
              match TerminalPane::new(&current_dir) {
                Ok(t) => { terminal = Some(t); terminal_focus = true; scroll_x = 0; }
                Err(e) => message = Some(format!("Error al abrir terminal -> {}", e)),
              }
            } else if !terminal_focus {
              terminal_focus = true;
            } else {
              // cerrar el panel
              terminal = None;
              terminal_focus = false;
              scroll_x = 0;
            }
            // abrir/cerrar la terminal cambia el layout; el cambio de foco cambia el header
            what = Redraw::ALL;
          },

        // salir
        KeyCode::Char('q') 
          if key.modifiers.contains(KeyModifiers::CONTROL)
          /* && key.modifiers.contains(KeyModifiers::ALT) */ => {
          if dirty && confirmed != Some('q') {
            message = Some("Hay cambios sin guardar: Ctrl+Q otra vez para salir sin guardar, Ctrl+S para guardar".to_string());
            pending_confirm = Some('q');
          } else {
            break;
          }
        },

        // ayuda
        KeyCode::Char('h')
          if key.modifiers.contains(KeyModifiers::CONTROL)
          /* && key.modifiers.contains(KeyModifiers::ALT) */ => {
            // show_help = !show_help;
            popup = Some(PopupMode::Help);
            popup_input.clear();
            what = Redraw::POPUP;
          }
        
        // copiar
        KeyCode::Char('c') 
          if key.modifiers.contains(KeyModifiers::CONTROL)
          /* && key.modifiers.contains(KeyModifiers::ALT) */ =>  {
            if let Some(text) = get_selected_text(&lines, &cursor, &selection_start) {
              set_windows_clipboard(text);
            }
        },
      
        // cortar
        KeyCode::Char('x') 
          if key.modifiers.contains(KeyModifiers::CONTROL)
          /* && key.modifiers.contains(KeyModifiers::ALT) */ => {
            if let Some(text) = get_selected_text(&lines, &cursor, &selection_start) {
              set_windows_clipboard(text);
              delete_selection(&mut lines, &mut cursor, &mut selection_start);
              dirty = true;
            }
            what = Redraw::EDITOR;
        },
      
        // pegar
        KeyCode::Char('v') 
          if key.modifiers.contains(KeyModifiers::CONTROL)
          /* && key.modifiers.contains(KeyModifiers::ALT) */ => {
            if let Some(text) = get_windows_clipboard() {
              paste_text(&mut lines, &mut cursor, &mut selection_start, &text);
              dirty = true;
            }
            what = Redraw::EDITOR;
        },

        // guardar: si el archivo ya tiene nombre se guarda directo; si no, pregunta el nombre
        KeyCode::Char('s')
          if key.modifiers.contains(KeyModifiers::CONTROL) =>
        {
          if let Some(path) = current_file.clone() {
            match save_file(&path, &lines) {
              Ok(()) => {
                dirty = false;
                message = Some(format!("Guardado en {}", path));
              }
              Err(e) => message = Some(format!("Error al guardar -> {}", e)),
            }
          } else {
            match save_popup(&current_dir, &current_file) {
              Ok((p, name)) => {
                popup = Some(p);
                popup_input = name;
                what = Redraw::POPUP;
              }
              Err(e) => message = Some(format!("Error al listar directorio -> {}", e)),
            }
          }
        }

        // guardar como: siempre pregunta el nombre (con el actual ya escrito)
        KeyCode::Char('g')
          if key.modifiers.contains(KeyModifiers::CONTROL) =>
        {
          match save_popup(&current_dir, &current_file) {
            Ok((p, name)) => {
              popup = Some(p);
              popup_input = name;
              what = Redraw::POPUP;
            }
            Err(e) => message = Some(format!("Error al listar directorio -> {}", e)),
          }
        }

        // abrir (si hay cambios sin guardar, pide confirmar repitiendo Ctrl+O)
        KeyCode::Char('o')
          if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if dirty && confirmed != Some('o') {
              message = Some("Hay cambios sin guardar: Ctrl+O otra vez para abrir otro archivo igual, Ctrl+S para guardar".to_string());
              pending_confirm = Some('o');
            } else {
              match list_directory(&current_dir) {
                  Ok(entries) => {
                      popup = Some(PopupMode::Open { selected: 0, entries, scroll_y: 0, dir: current_dir.clone() });
                      popup_input.clear();
                      what = Redraw::POPUP;
                  }
                  Err(e) => message = Some(format!("Error al listar directorio -> {}", e)),
              }
            }
        },
        
        // escribir
        KeyCode::Char(c) => {
          // si el foco esta en la terminal
          if terminal_focus {
            if let Some(ref mut term) = terminal {
              // push_char envía el carácter al PTY inmediatamente
              // evitando el beep que ocurre cuando el PTY no recibe input
              term.push_char(c);
            }
          } else {
            dirty = true;
            if has_selection(&selection_start, &cursor) {
              delete_selection(&mut lines, &mut cursor, &mut selection_start);
            }
  
            // auto-cierre de pares
            let closing = match c {
              '{'  => Some(('{', '}', true)),   // true = insertar espacio entre medio
              '['  => Some(('[', ']', false)),
              '('  => Some(('(', ')', false)),
              '\'' => Some(('\'', '\'', false)),
              '"'  => Some(('"', '"', false)),
              _    => None,
            };
  
            if let Some((open, close, with_space)) = closing {
              let line_chars: Vec<char> = lines[cursor.y].chars().collect();
              // para comillas: no auto-cerrar si el char siguiente ya es el cierre
              // (evita doblar al escribir el cierre manualmente)
              let next_is_close = cursor.x < line_chars.len() && line_chars[cursor.x] == close;
              let is_quote = open == close; // ' o "
  
              if is_quote && next_is_close {
                // simplemente mover el cursor hacia adelante (saltar el cierre existente)
                cursor.x += 1;
              } else {
                let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x);
                if with_space {
                  lines[cursor.y].insert_str(byte_idx, "{ }");
                  cursor.x += 2; // queda sobre el '}'
                } else {
                  let pair = format!("{}{}", open, close);
                  lines[cursor.y].insert_str(byte_idx, &pair);
                  cursor.x += 1; // queda entre los dos chars
                }
              }
            } else {
              // para ) ] }: si el siguiente char ya es ese cierre, solo saltar
              let line_chars: Vec<char> = lines[cursor.y].chars().collect();
              let skip_close = matches!(c, ')' | ']' | '}')
                && cursor.x < line_chars.len()
                && line_chars[cursor.x] == c;
  
              if skip_close {
                cursor.x += 1;
              } else {
                let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x);
                lines[cursor.y].insert(byte_idx, c);
                cursor.x += 1;
              }
            }
          }
        },

        // con el foco en la terminal, izquierda/derecha/inicio/fin no hacen nada:
        // el input de la terminal no tiene cursor propio (siempre se escribe al final)
        // y no deben mover el cursor del editor, que no tiene el foco
        KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End if terminal_focus => {
          what = Redraw::default();
        },

        // izquierda
        KeyCode::Left => {
          let selecting = key.modifiers.contains(KeyModifiers::SHIFT);
          
          if selecting {
            start_selection_if_needed(&mut selection_start, CursorPos { x: cursor.x, y: cursor.y });
          }
          else {
            selection_start = None;
          }

          if cursor.x > 0 {
            cursor.x -= 1;
          }
          else if cursor.y > 0 {
            cursor.y -= 1;
            cursor.x = line_len_chars(&lines[cursor.y]);
          }

          if key.modifiers.contains(KeyModifiers::CONTROL){
            move_word_left(&lines, &mut cursor.x, cursor.y);
          }
        },

        // derecha
        KeyCode::Right => {
          let selecting = key.modifiers.contains(KeyModifiers::SHIFT);

          if selecting {
            start_selection_if_needed(&mut selection_start, CursorPos { x: cursor.x, y: cursor.y });
          }
          else{ 
            selection_start = None;
          }

          if cursor.x < line_len_chars(&lines[cursor.y]) {
            cursor.x += 1;
          }
          else if cursor.y + 1 < lines.len() {
            cursor.y += 1;
            cursor.x = 0;
          }
          if key.modifiers.contains(KeyModifiers::CONTROL){
            move_word_right(&lines, &mut cursor.x, cursor.y);
          }
        },

        // subir
        KeyCode::Up => {
          if terminal_focus {
            if let Some(ref mut term) = terminal {
              if key.modifiers.contains(KeyModifiers::SHIFT) {
                term.scroll_up();
              } else {
                term.history_prev();
              }
            }
          } else {
            let selecting = key.modifiers.contains(KeyModifiers::SHIFT);
            if selecting {
              start_selection_if_needed(&mut selection_start, CursorPos { x: cursor.x, y: cursor.y });
            } else {
              selection_start = None;
            }
            if cursor.y > 0 {
              cursor.y -= 1;
              cursor.x = cursor.x.min(line_len_chars(&lines[cursor.y]));
            }
          }
        },

        // bajar
        KeyCode::Down => {
          if terminal_focus {
            if let Some(ref mut term) = terminal {
              if key.modifiers.contains(KeyModifiers::SHIFT) {
                let visible = (crossterm::terminal::size().map(|(_, h)| h as usize).unwrap_or(24))
                  .saturating_sub(4);
                term.scroll_down(visible);
              } else {
                term.history_next();
              }
            }
          } else {
            let selecting = key.modifiers.contains(KeyModifiers::SHIFT);
            if selecting {
              start_selection_if_needed(&mut selection_start, CursorPos { x: cursor.x, y: cursor.y });
            } else {
              selection_start = None;
            }
            if cursor.y + 1 < lines.len() {
              cursor.y += 1;
              cursor.x = cursor.x.min(line_len_chars(&lines[cursor.y]));
            }
          }
        },

        // inicio
        KeyCode::Home => {
          let selecting = key.modifiers.contains(KeyModifiers::SHIFT);

          if selecting {
            start_selection_if_needed(&mut selection_start, CursorPos { x: cursor.x, y: cursor.y });
          }
          else{ 
            selection_start = None;
          }

          if key.modifiers.contains(KeyModifiers::CONTROL){
            cursor.y = 0;
          }
          cursor.x = 0;
        },

        // final
        KeyCode::End => {
          let selecting = key.modifiers.contains(KeyModifiers::SHIFT);

          if selecting {
            start_selection_if_needed(&mut selection_start, CursorPos { x: cursor.x, y: cursor.y });
          }
          else{ 
            selection_start = None;
          }

          if key.modifiers.contains(KeyModifiers::CONTROL){
            cursor.y = lines.len() - 1;
          }
          cursor.x = line_len_chars(&lines[cursor.y]);
        },

        // enter
        KeyCode::Enter => {
          // ejecutar el comando en la terminal
          if terminal_focus {
            if let Some(ref mut term) = terminal {
              term.submit_input();
            }
          } else {
            dirty = true;
            // detectar el indent actual (espacios/tabs al inicio de la línea)
            let current_indent: String = lines[cursor.y]
              .chars()
              .take_while(|c| *c == ' ' || *c == '\t')
              .collect();
  
            let line_chars: Vec<char> = lines[cursor.y].chars().collect();
  
            // caso 1: cursor justo antes de un cierre → dos saltos: indent + línea del cierre
            let before_close_brace = cursor.x < line_chars.len()
              && matches!(line_chars[cursor.x], '}' | ']' | ')' | '\'' | '"');
   
            // caso 2: cursor justo después de una apertura, sin cierre inmediatamente adelante
            let after_open_brace = !before_close_brace
              && cursor.x >= 1
              && matches!(line_chars[cursor.x - 1], '{' | '[' | '(' | '\'' | '"');
  
            if before_close_brace {
              // partir la línea: el '}' queda en la cola
              let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x);
              let tail = lines[cursor.y].split_off(byte_idx);
  
              // línea intermedia con indent extra (donde queda el cursor)
              let inner_indent = format!("{}  ", current_indent);
              lines.insert(cursor.y + 1, inner_indent.clone());
  
              // línea del '}' con el indent original
              lines.insert(cursor.y + 2, format!("{}{}", current_indent, tail));
  
              cursor.y += 1;
              cursor.x = inner_indent.len();
            } else if after_open_brace {
              // un solo salto con indent extra, lo que haya después del '{'  va a la nueva línea
              let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x);
              let tail = lines[cursor.y].split_off(byte_idx);
  
              let inner_indent = format!("{}  ", current_indent);
              lines.insert(cursor.y + 1, format!("{}{}", inner_indent, tail.trim_start()));
  
              cursor.y += 1;
              cursor.x = inner_indent.len();
            } else {
              let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x);
              let new_line = lines[cursor.y].split_off(byte_idx);
              lines.insert(cursor.y + 1, format!("{}{}", current_indent, new_line));
              cursor.y += 1;
              cursor.x = current_indent.len();
            }
          }
        },

        // backspace
        KeyCode::Backspace => {
          if terminal_focus {
            if let Some(ref mut term) = terminal {
              term.backspace();
            }
          } else {
          if has_selection(&selection_start, &cursor) {
            delete_selection(&mut lines, &mut cursor, &mut selection_start);
            dirty = true;
          } else if cursor.x > 0 {
            let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x - 1);

            lines[cursor.y].remove(byte_idx);
            cursor.x -= 1;
            dirty = true;
          } else if cursor.y > 0 {
            dirty = true;
            let current = lines.remove(cursor.y);
            
            cursor.y -= 1;
            cursor.x = line_len_chars(&lines[cursor.y]);
            lines[cursor.y].push_str(&current);
          }
          }
        },

        _ => {}
      }

      let (term_width, term_height) = size()?;
      let visible_lines = term_height as usize - (2 + 1);

      // si la terminal está abierta el editor ocupa solo la mitad izquierda
      let editor_width = if terminal.is_some() {
        (term_width as usize / 2).saturating_sub(1)
      } else {
        term_width as usize
      };
      let usable_width = editor_width.saturating_sub(2);

      if cursor.x < scroll_x {
        scroll_x = cursor.x;
      }

      if cursor.x >= scroll_x + usable_width {
        scroll_x = cursor.x + 1 - usable_width;
      }

      if cursor.y < scroll_y {
        scroll_y = cursor.y;
      }

      if cursor.y >= scroll_y + visible_lines {
        scroll_y = cursor.y + 1 - visible_lines;
      }

      // drena output pendiente del PTY
      if terminal.as_mut().is_some_and(|term| term.poll()) {
        what = what.merge(Redraw::TERMINAL);
      }

      // si apareció o se fue un mensaje, redibujar la barra de estado
      if had_message || message.is_some() {
        what = what.merge(Redraw::STATUS);
      }

      draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &popup_input, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), what)?;
    }
  }

  // _guard restaura la consola al salir de main()
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn file_label_con_y_sin_archivo() {
    let f = Some("C:\\notas\\a.txt".to_string());
    assert_eq!(file_label(&f, false, "C:\\x"), "C:\\notas\\a.txt");
    assert_eq!(file_label(&f, true, "C:\\x"), "C:\\notas\\a.txt [modificado]");
    assert_eq!(file_label(&None, false, "C:\\x"), "[sin nombre] | C:\\x");
    assert_eq!(file_label(&None, true, "C:\\x"), "[sin nombre] [modificado] | C:\\x");
  }

  #[test]
  fn save_popup_completa_el_nombre_actual() {
    let dir = std::env::temp_dir();
    let dir = dir.to_str().unwrap();

    let file = Some(Path::new(dir).join("notas.txt").to_string_lossy().to_string());
    let (popup, name) = save_popup(dir, &file).unwrap();
    assert_eq!(name, "notas.txt");
    assert!(matches!(popup, PopupMode::Save { selected: None, .. }));

    let (_, name) = save_popup(dir, &None).unwrap();
    assert_eq!(name, "");
  }
}
