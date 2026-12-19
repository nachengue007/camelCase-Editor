use std::io::{ stdout };
use crossterm::execute;
use crossterm::cursor::Show;
use crossterm::event::{ Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, poll, read };
use std::time::Duration;
use crossterm::terminal::{ EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode, size };

mod cursor;
use cursor::CursorPos;

mod draw;
use draw::{ draw, terminal_size, Redraw };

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

mod picker;
use picker::{ Picker, PickerEvent };

mod terminal;
use terminal::TerminalPane;

mod history;
use history::{ EditKind, History, Snapshot };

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

/// Arma el popup de "Guardar archivo" para la carpeta `dir`, con el nombre del
/// archivo actual ya escrito (si tiene uno).
fn save_popup(dir: &str, current_file: &Option<String>) -> std::io::Result<PopupMode> {
  let entries = list_directory(dir)?;
  let name = current_file
    .as_deref()
    .and_then(|f| Path::new(f).file_name())
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_default();
  Ok(PopupMode::Save { picker: Picker::new(dir, entries, &name, true), confirm: None })
}

/// Atajos del editor que siguen funcionando con el foco en la terminal.
/// El resto de las teclas (Ctrl+C incluido) van al programa que corre en la terminal.
fn is_editor_shortcut(key: &KeyEvent) -> bool {
  let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
  let alt = key.modifiers.contains(KeyModifiers::ALT);
  // Ctrl+Alt es AltGr en Windows: es un caracter para escribir, no un atajo
  if ctrl && alt {
    return false;
  }
  match key.code {
    KeyCode::Char('1') | KeyCode::Char('2') => ctrl || alt,
    KeyCode::Char('q' | 's' | 'g' | 'o' | 'h') => ctrl,
    _ => false,
  }
}

/// Carpeta con la que arranca el editor.
/// Con argumento: esa carpeta, como ruta absoluta. Sin argumento: la carpeta del usuario
/// (C:\Users\usuario en Windows, /home/usuario en Linux); si no se puede saber cuál es,
/// la carpeta desde donde se ejecutó.
fn start_dir(arg: Option<String>) -> String {
  if let Some(arg) = arg {
    // Convertir a ruta absoluta para evitar confusiones al navegar
    return std::fs::canonicalize(&arg)
      .map(|p| strip_unc(p.to_string_lossy().to_string()))
      .unwrap_or(arg); // Si falla (no existe), usar el arg tal cual
  }
  std::env::home_dir()
    .filter(|home| home.is_dir())
    .or_else(|| std::env::current_dir().ok())
    .map(|p| strip_unc(p.to_string_lossy().to_string()))
    .unwrap_or_else(|| ".".to_string())
}

/// Qué tipo de cambio puede hacer esta tecla en el editor (para deshacer).
/// None si la tecla no modifica el texto (moverse, atajos, etc.).
fn edit_kind(key: &KeyEvent, selecting: bool) -> Option<EditKind> {
  let ctrl_only = key.modifiers.contains(KeyModifiers::CONTROL)
    && !key.modifiers.contains(KeyModifiers::ALT);
  match key.code {
    KeyCode::Char('x' | 'v') if ctrl_only => Some(EditKind::Other),
    KeyCode::Char(_) if ctrl_only => None,
    // escribir sobre una selección la reemplaza: es un paso propio
    KeyCode::Char(_) if selecting => Some(EditKind::Other),
    KeyCode::Char(c) => Some(EditKind::Typing { space: c.is_whitespace() }),
    KeyCode::Backspace if selecting => Some(EditKind::Other),
    KeyCode::Backspace => Some(EditKind::Deleting),
    KeyCode::Enter => Some(EditKind::Other),
    _ => None,
  }
}

/// Ctrl+Y o Ctrl+Shift+Z rehacen; Ctrl+Z deshace.
/// Con Bloq Mayús la Z llega como 'Z' pero sin Shift: tiene que seguir deshaciendo.
fn is_redo_key(key: &KeyEvent) -> bool {
  matches!(key.code, KeyCode::Char('y' | 'Y')) || key.modifiers.contains(KeyModifiers::SHIFT)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
  // Argumento opcional: directorio de trabajo inicial
  // Uso: camelCaseEditor.exe [directorio]
  // Ej:  camelCaseEditor.exe C:\Users\nacho\Desktop\proyecto
  // Ej:  camelCaseEditor.exe ../proyecto
  // Sin argumento: la carpeta del usuario (C:\Users\usuario, /home/usuario)
  let mut current_dir = start_dir(std::env::args().nth(1));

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
  // deshacer / rehacer
  let mut history = History::new();
  // Acción peligrosa que se avisó y espera confirmación repitiendo la tecla ('q' u 'o')
  let mut pending_confirm: Option<char> = None;

  draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), Redraw::ALL)?;

  loop {
    // Con la terminal abierta se espera una tecla como máximo 16ms (~60 veces por segundo)
    // para poder mostrar el output nuevo de la terminal mientras no se escribe nada.
    // Sin terminal no hay nada que actualizar solo: se salta el poll y read() se queda
    // bloqueado hasta que llegue un evento, sin gastar CPU.
    if terminal.is_some() && !poll(Duration::from_millis(16))? {
      // si llego output nuevo, redibujar solo el panel de la terminal
      let had_output = terminal.as_mut().is_some_and(|term| term.poll());
      if had_output {
        draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), Redraw::TERMINAL)?;
      }
      continue;
    }

    let event = read()?;

    // al redimensionar la ventana cambia todo el layout
    if let Event::Resize(_, _) = event {
      // el PTY tiene que tener el mismo tamaño que el panel
      if let Some(term) = terminal.as_mut() {
        let (rows, cols) = terminal_size(2)?;
        term.resize(rows, cols);
      }
      draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), Redraw::ALL)?;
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

      // Enter o Esc solo cierran el recuadro de aviso (sin saltar de línea ni nada);
      // cualquier otra tecla lo cierra y además hace lo suyo, para seguir escribiendo
      if had_message && popup.is_none() && matches!(key.code, KeyCode::Enter | KeyCode::Esc) {
        draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, None, Redraw::ALL)?;
        continue;
      }

      if let Some(mode) = popup.as_mut() {
        // Lo que toca el disco se decide adentro del match y se hace después,
        // cuando ya no está prestado `popup`.
        let mut close = false;
        let mut change_dir: Option<String> = None;
        let mut save_path: Option<String> = None;
        let mut open_path: Option<String> = None;

        match mode {
          PopupMode::Help => close = matches!(key.code, KeyCode::Esc | KeyCode::Enter),

          // "¿Reemplazar?": Enter guarda, Esc vuelve al selector
          PopupMode::Save { confirm, .. } if confirm.is_some() => match key.code {
            KeyCode::Enter => save_path = confirm.take(),
            KeyCode::Esc => *confirm = None,
            _ => {}
          },

          PopupMode::Save { picker, confirm } => {
            if key.code == KeyCode::Esc {
              close = true;
            } else {
              match picker.handle_key(key.code, key.modifiers) {
                PickerEvent::Accept(path) => {
                  // si ya existe (y no es el que se está editando) se pregunta antes de pisarlo
                  if Path::new(&path).exists() && current_file.as_deref() != Some(path.as_str()) {
                    *confirm = Some(path);
                  } else {
                    save_path = Some(path);
                  }
                }
                PickerEvent::ChangeDir(dir) => change_dir = Some(dir),
                PickerEvent::Message(m) => message = Some(m.to_string()),
                // solo existe en el popup de abrir
                PickerEvent::ChooseDir(_) | PickerEvent::None => {}
              }
            }
          }

          PopupMode::Open { picker } => {
            if key.code == KeyCode::Esc {
              close = true;
            } else {
              match picker.handle_key(key.code, key.modifiers) {
                PickerEvent::Accept(path) => open_path = Some(path),
                // posicionarse en la carpeta: es desde donde arrancan los popups y la terminal
                PickerEvent::ChooseDir(dir) => {
                  message = Some(format!("Carpeta actual: {}", dir));
                  current_dir = dir;
                  close = true;
                }
                PickerEvent::ChangeDir(dir) => change_dir = Some(dir),
                PickerEvent::Message(m) => message = Some(m.to_string()),
                PickerEvent::None => {}
              }
            }
          }
        }

        if let Some(dir) = change_dir {
          match list_directory(&dir) {
            Ok(entries) => {
              if let Some(PopupMode::Save { picker, .. } | PopupMode::Open { picker }) = popup.as_mut() {
                picker.change_dir(&dir, entries);
              }
            }
            Err(e) => message = Some(format!("No se pudo abrir la carpeta -> {}", e)),
          }
        }

        if let Some(path) = save_path {
          match save_file(&path, &lines) {
            Ok(()) => {
              message = Some(format!("Guardado en {}", path));
              history.mark_saved();
              if let Some(parent) = Path::new(&path).parent() {
                current_dir = parent.to_string_lossy().to_string();
              }
              current_file = Some(path);
              dirty = false;
              close = true;
            }
            // si falla, el popup queda abierto para elegir otro nombre o carpeta
            Err(e) => message = Some(format!("Error al guardar -> {}", e)),
          }
        }

        if let Some(path) = open_path {
          match open_file(&path) {
            Ok(new_lines) => {
              lines = new_lines;
              history = History::new();
              cursor = CursorPos { x: 0, y: 0 };
              scroll_x = 0;
              scroll_y = 0;
              selection_start = None;
              if let Some(parent) = Path::new(&path).parent() {
                current_dir = parent.to_string_lossy().to_string();
              }
              current_file = Some(path);
              dirty = false;
              close = true;
            }
            Err(e) => message = Some(format!("Error al abrir -> {}", e)),
          }
        }

        if close {
          popup = None;
        }

        // si el popup se cerró hay que redibujar todo lo que tapaba;
        // si sigue abierto alcanza con redibujar el popup
        let what = if popup.is_none() { Redraw::ALL } else { Redraw::POPUP };
        draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), what)?;
        continue;
      }

      // por defecto se redibuja la región que tiene el foco;
      // las teclas que afectan a otra región lo cambian más abajo
      let mut what = if terminal_focus { Redraw::TERMINAL } else { Redraw::EDITOR };

      // deshacer: foto del texto antes de una tecla que lo puede cambiar
      let edit = if terminal_focus { None } else { edit_kind(&key, has_selection(&selection_start, &cursor)) };
      let before = edit.map(|_| Snapshot::new(&lines, cursor, selection_start));

      match key.code {
        // Con el foco en la terminal las teclas van al shell, salvo los atajos del editor.
        // Ctrl+C interrumpe el programa que esté corriendo (en el editor sigue siendo copiar).
        _ if terminal_focus && !is_editor_shortcut(&key) => {
          if let Some(term) = terminal.as_mut() {
            let page = term.rows().saturating_sub(1).max(1);
            let ctrl_only = key.modifiers.contains(KeyModifiers::CONTROL)
              && !key.modifiers.contains(KeyModifiers::ALT);
            match key.code {
              // Ctrl+↑/↓ (de a una línea) y RePág/AvPág (de a una pantalla) miran
              // lo que ya salió por arriba; ↑/↓ solas van al shell (historial de comandos)
              KeyCode::Up if ctrl_only => term.scroll_up(1),
              KeyCode::Down if ctrl_only => term.scroll_down(1),
              KeyCode::PageUp => term.scroll_up(page),
              KeyCode::PageDown => term.scroll_down(page),
              // Ctrl+V pega en la terminal
              KeyCode::Char('v') if ctrl_only => {
                if let Some(text) = get_windows_clipboard() {
                  term.paste(&text);
                }
              }
              _ => term.send_key(key.code, key.modifiers),
            }
          }
        }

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
              let (rows, cols) = terminal_size(2)?;
              match TerminalPane::new(&current_dir, rows, cols) {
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
            message = Some("Hay cambios sin guardar.\nCtrl+Q otra vez: salir sin guardar\nCtrl+S: guardar".to_string());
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
                history.mark_saved();
                message = Some(format!("Guardado en {}", path));
              }
              Err(e) => message = Some(format!("Error al guardar -> {}", e)),
            }
          } else {
            match save_popup(&current_dir, &current_file) {
              Ok(p) => {
                popup = Some(p);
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
            Ok(p) => {
              popup = Some(p);
              what = Redraw::POPUP;
            }
            Err(e) => message = Some(format!("Error al listar directorio -> {}", e)),
          }
        }

        // abrir (si hay cambios sin guardar, pide confirmar repitiendo Ctrl+O)
        KeyCode::Char('o')
          if key.modifiers.contains(KeyModifiers::CONTROL) => {
            if dirty && confirmed != Some('o') {
              message = Some("Hay cambios sin guardar.\nCtrl+O otra vez: abrir otro archivo igual\nCtrl+S: guardar".to_string());
              pending_confirm = Some('o');
            } else {
              match list_directory(&current_dir) {
                  Ok(entries) => {
                      popup = Some(PopupMode::Open { picker: Picker::new(&current_dir, entries, "", false) });
                      what = Redraw::POPUP;
                  }
                  Err(e) => message = Some(format!("Error al listar directorio -> {}", e)),
              }
            }
        },
        
        // deshacer (Ctrl+Z) y rehacer (Ctrl+Y o Ctrl+Shift+Z)
        KeyCode::Char('z' | 'Z' | 'y' | 'Y')
          if key.modifiers.contains(KeyModifiers::CONTROL)
            && !key.modifiers.contains(KeyModifiers::ALT) =>
        {
          let is_redo = is_redo_key(&key);
          let now = Snapshot::new(&lines, cursor, selection_start);
          let restored = if is_redo { history.redo(now) } else { history.undo(now) };
          match restored {
            Some(snap) => {
              lines = snap.lines;
              cursor = snap.cursor;
              selection_start = snap.selection;
              dirty = history.is_dirty();
            }
            None if is_redo => message = Some("No hay nada para rehacer".to_string()),
            None => message = Some("No hay nada para deshacer".to_string()),
          }
        }

        // escribir
        KeyCode::Char(c) => {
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
        
        },

        // bajar
        KeyCode::Down => {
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
        
        },

        // backspace
        KeyCode::Backspace => {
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

        },

        _ => {}
      }

      // si la tecla cambió el texto, queda en el historial; si no, se corta el grupo
      // (por ejemplo, moverse entre dos palabras escritas las separa al deshacer)
      match (edit, before) {
        (Some(kind), Some(snap)) if snap.lines != lines => history.push(kind, snap),
        (Some(_), _) => {}
        _ => history.break_group(),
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

      // si se cerró un aviso hay que redibujar todo lo que tapaba su recuadro
      // (si aparece uno nuevo no hace falta: los popups se dibujan siempre al final)
      if had_message {
        what = Redraw::ALL;
      }

      draw(&lines, &cursor, selection_start, scroll_x, scroll_y, 2, &popup, &file_label(&current_file, dirty, &current_dir), &terminal, terminal_focus, message.as_deref(), what)?;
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
  fn sin_argumento_arranca_en_la_carpeta_del_usuario() {
    let home = std::env::home_dir().unwrap();
    assert_eq!(start_dir(None), home.to_string_lossy());
  }

  #[test]
  fn con_argumento_arranca_en_esa_carpeta() {
    let dir = std::env::temp_dir();
    let expected = strip_unc(std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string());
    assert_eq!(start_dir(Some(dir.to_string_lossy().to_string())), expected);
    // una carpeta que no existe queda tal cual
    assert_eq!(start_dir(Some("no/existe".into())), "no/existe");
  }

  #[test]
  fn ctrl_z_deshace_aunque_este_bloq_mayus() {
    let ctrl = KeyModifiers::CONTROL;
    let key = |c, m| KeyEvent::new(KeyCode::Char(c), m);
    assert!(!is_redo_key(&key('z', ctrl)));
    assert!(!is_redo_key(&key('Z', ctrl))); // Bloq Mayús
    assert!(is_redo_key(&key('Z', ctrl | KeyModifiers::SHIFT)));
    assert!(is_redo_key(&key('y', ctrl)));
    assert!(is_redo_key(&key('Y', ctrl))); // Bloq Mayús
  }

  #[test]
  fn edit_kind_clasifica_las_teclas() {
    use crossterm::event::KeyEvent;
    let k = |code, m| edit_kind(&KeyEvent::new(code, m), false);
    let none = KeyModifiers::NONE;
    let ctrl = KeyModifiers::CONTROL;

    assert_eq!(k(KeyCode::Char('a'), none), Some(EditKind::Typing { space: false }));
    assert_eq!(k(KeyCode::Char(' '), none), Some(EditKind::Typing { space: true }));
    assert_eq!(k(KeyCode::Backspace, none), Some(EditKind::Deleting));
    assert_eq!(k(KeyCode::Enter, none), Some(EditKind::Other));
    assert_eq!(k(KeyCode::Char('v'), ctrl), Some(EditKind::Other));
    // atajos y movimientos no cambian el texto
    assert_eq!(k(KeyCode::Char('z'), ctrl), None);
    assert_eq!(k(KeyCode::Char('s'), ctrl), None);
    assert_eq!(k(KeyCode::Left, none), None);
    // AltGr (Ctrl+Alt) escribe un caracter
    assert_eq!(k(KeyCode::Char('@'), ctrl | KeyModifiers::ALT), Some(EditKind::Typing { space: false }));
    // con algo seleccionado, escribir o borrar es un paso propio
    assert_eq!(edit_kind(&KeyEvent::new(KeyCode::Char('a'), none), true), Some(EditKind::Other));
    assert_eq!(edit_kind(&KeyEvent::new(KeyCode::Backspace, none), true), Some(EditKind::Other));
  }

  #[test]
  fn save_popup_completa_el_nombre_actual() {
    let dir = std::env::temp_dir();
    let dir = dir.to_str().unwrap();

    let file = Some(Path::new(dir).join("notas.txt").to_string_lossy().to_string());
    let Ok(PopupMode::Save { picker, confirm: None }) = save_popup(dir, &file) else { panic!() };
    assert_eq!(picker.query, "notas.txt");

    let Ok(PopupMode::Save { picker, .. }) = save_popup(dir, &None) else { panic!() };
    assert_eq!(picker.query, "");
  }
}
