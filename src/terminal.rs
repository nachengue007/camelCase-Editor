// Terminal integrada usando PTY real (ConPTY en Windows, openpty en Linux/macOS).
// Arquitectura:
// - Cada caracter se envía al PTY inmediatamente al escribirse
// - El PTY corre el shell en modo no-interactivo respecto al echo (lo manejamos nosotros)
// - El output del PTY llega por un thread dedicado y se acumula en `lines`
// - La línea de input la dibujamos nosotros en el panel para control total

use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

const DEFAULT_COLS: u16 = 220;
const DEFAULT_ROWS: u16 = 50;

/// Lo que se manda al PTY para borrar un caracter.
/// En Windows (ConPTY + PSReadLine) funciona BS, espacio, BS.
/// En Linux/macOS la tecla de borrar de la terminal es DEL (0x7f): un BS suelto
/// lo entienden bash/zsh, pero programas como `cat` o `input()` de Python
/// lo reciben como texto.
#[cfg(windows)]
const ERASE: &[u8] = b"\x08 \x08";
#[cfg(not(windows))]
const ERASE: &[u8] = b"\x7f";

/// Bytes para borrar `n` caracteres del input en el PTY.
fn erase_sequence(n: usize) -> Vec<u8> {
  ERASE.repeat(n)
}

/// Nombre corto del shell para el header: "/bin/bash" -> "bash".
fn shell_name(shell: &str) -> String {
  std::path::Path::new(shell)
    .file_name()
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_else(|| shell.to_string())
}

/// Detecta el mejor shell disponible dependiendo el sistema operativo.
fn detect_shell() -> String {
  #[cfg(windows)]
  {
    for shell in &["pwsh", "powershell"] {
      let ok = std::process::Command::new(shell)
        .args(["-NoLogo", "-Command", "exit 0"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
      if ok { return shell.to_string(); }
    }
    "cmd".to_string()
  }
  #[cfg(not(windows))]
  {
    std::env::var("SHELL").unwrap_or_else(|_|
      if std::path::Path::new("/bin/bash").exists() { "/bin/bash".into() }
      else { "/bin/sh".into() }
    )
  }
}

/// Elimina secuencias de escape ANSI/VT100 del texto para el buffer de display.
fn strip_ansi(s: &str) -> String {
  let mut out = String::with_capacity(s.len());
  let mut chars = s.chars().peekable();
  while let Some(c) = chars.next() {
    if c == '\x1b' {
      match chars.peek().copied() {
        Some('[') => {
          chars.next();
          // CSI: consume hasta letra final
          for ch in chars.by_ref() {
            if ch.is_ascii_alphabetic() || ch == '~' { break; }
          }
        }
        Some(']') => {
          chars.next();
          // OSC: consume hasta BEL o ST (ESC \ o 0x9C).
          // Una '\' sola NO termina: el titulo suele ser una ruta como C:\Windows\...
          while let Some(ch) = chars.next() {
            if ch == '\x07' || ch == '\u{9C}' { break; }
            if ch == '\x1b' && chars.peek() == Some(&'\\') {
              chars.next();
              break;
            }
          }
        }
        Some('(') | Some(')') => { chars.next(); chars.next(); }
        _ => { chars.next(); }
      }
    } else if c == '\x07' {
      // ignoro BEL
    } else if c == '\x08' {
      // quita el ultimo char del buffer
      out.pop();
    } else if c == '\r' {
      // CR sin LF — ignorar (se maneja con el split por \n)
    } else {
      out.push(c);
    }
  }
  out
}

pub struct TerminalPane {
  /// Mantiene vivo el proceso hijo del shell
  _child: Box<dyn portable_pty::Child + Send>,
  /// Mantiene vivo el par PTY
  _master: Box<dyn portable_pty::MasterPty + Send>,
  /// Envia bytes al stdin del PTY
  stdin_tx: Sender<Vec<u8>>,
  /// Recibe lineas del stdout del PTY
  stdout_rx: Receiver<String>,

  /// Buffer de lineas para mostrar
  pub lines: Vec<String>,
  /// Scroll vertical en el buffer
  pub scroll_y: usize,
  /// Input actual del usuario (lo dibujamos nosotros)
  pub input: String,
  /// Directorio de trabajo (mostrado en el header)
  pub cwd: String,
  /// Nombre del shell en uso (solo para mostrar, ej. "bash")
  pub shell: String,
  /// Historial de comandos
  history: Vec<String>,
  /// Posición en el historial (None = no navegando)
  history_idx: Option<usize>,
  /// Backup del input antes de entrar al historial
  input_backup: String,
  /// true mientras el usuario escribe — descartamos el echo del PTY
  suppress_echo: bool,
}

impl TerminalPane {
  pub fn new(start_dir: &str) -> std::io::Result<Self> {
    let shell = detect_shell();

    // canonicalize() en Windows produce rutas \\?\C:\... que Node.js rechaza.
    // Stripear ese prefijo para que todos los programas reciban rutas normales.
    use crate::utils::strip_unc;

    let cwd = if !start_dir.is_empty() && std::path::Path::new(start_dir).exists() {
      strip_unc(start_dir.to_string())
    } else {
      strip_unc(std::env::current_dir()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| ".".to_string()))
    };

    // Crear PTY
    let pty_system = native_pty_system();
    let pair = pty_system.openpty(PtySize {
      rows: DEFAULT_ROWS,
      cols: DEFAULT_COLS,
      pixel_width: 0,
      pixel_height: 0,
    }).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    // Construir comando del shell
    let mut cmd = CommandBuilder::new(&shell);
    #[cfg(windows)]
    match shell.as_str() {
      "pwsh" => {
        // NoLogo, sin perfil para arrancar rápido, UTF-8
        cmd.args(["-NoLogo", "-NoProfile"]);
        cmd.env("PYTHONIOENCODING", "utf-8");
      }
      "powershell" => {
        cmd.args(["-NoLogo", "-NoProfile"]);
      }
      _ => {}
    }
    cmd.cwd(&cwd);

    // Spawnear dentro del PTY (usa el slave end)
    let child = pair.slave.spawn_command(cmd)
      .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    // Thread stdin: channel → PTY master writer
    let (stdin_tx, stdin_rx) = mpsc::channel::<Vec<u8>>();
    let mut writer = pair.master.take_writer()
      .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    thread::Builder::new().name("pty-stdin".into()).spawn(move || {
      use std::io::Write;
      while let Ok(data) = stdin_rx.recv() {
        if writer.write_all(&data).is_err() { break; }
        let _ = writer.flush();
      }
    }).ok();

    // Thread stdout: PTY master reader → channel
    let (stdout_tx, stdout_rx) = mpsc::channel::<String>();
    let mut reader = pair.master.try_clone_reader()
      .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
    thread::Builder::new().name("pty-stdout".into()).spawn(move || {
      use std::io::Read;
      let mut buf = [0u8; 4096];
      loop {
        match reader.read(&mut buf) {
          Ok(0) | Err(_) => break,
          Ok(n) => {
            let raw = String::from_utf8_lossy(&buf[..n]).to_string();
            for chunk in raw.split('\n') {
              let _ = stdout_tx.send(chunk.to_string());
            }
          }
        }
      }
    }).ok();

    Ok(TerminalPane {
      _child:  child,
      _master: pair.master,
      stdin_tx,
      stdout_rx,
      lines:        vec![format!("  {} — {}", shell_name(&shell), cwd)],
      scroll_y:     0,
      input:        String::new(),
      cwd,
      shell:        shell_name(&shell),
      history:     Vec::new(),
      history_idx:   None,
      input_backup:  String::new(),
      suppress_echo: false,
    })
  }

  // Output

  /// Drena output pendiente del PTY. Retorna true si hubo lineas nuevas.
  pub fn poll(&mut self) -> bool {
    let mut got = false;
    while let Ok(chunk) = self.stdout_rx.try_recv() {
      // Mientras el usuario escribe, el PTY hace echo de cada carácter.
      // Lo descartamos porque ya mostramos el input en la barra inferior.
      // Cuando se presiona Enter (suppress_echo = false) volvemos a mostrar.
      if self.suppress_echo {
        continue;
      }
      let clean = strip_ansi(&chunk);
      self.lines.push(clean);
      self.scroll_y = self.lines.len().saturating_sub(1);
      got = true;
    }
    got
  }

  // Input 

  /// Envia bytes crudos al PTY.
  fn write_raw(&self, data: &[u8]) {
    let _ = self.stdin_tx.send(data.to_vec());
  }

  /// Registra un caracter en el input local Y lo envía al PTY inmediatamente.
  /// Esto evita el beep: el PTY recibe cada tecla en tiempo real.
  pub fn push_char(&mut self, c: char) {
    self.input.push(c);
    self.suppress_echo = true; // ignorar echo del PTY mientras se escribe
    let mut buf = [0u8; 4];
    let s = c.encode_utf8(&mut buf);
    self.write_raw(s.as_bytes());
  }

  /// Backspace: borra el ultimo carácter local y envía BS al PTY.
  pub fn backspace(&mut self) {
    if self.input.pop().is_some() {
      self.suppress_echo = true;
      self.write_raw(ERASE);
    }
  }

  /// Enter: agrega al historial y envía \r al PTY.
  /// Solo \r — el PTY en modo canónico convierte a \r\n según el shell.
  pub fn submit_input(&mut self) {
    let cmd = self.input.trim().to_string();

    if cmd == "clear" || cmd == "cls" {
      self.lines.clear();
      self.scroll_y = 0;
    }

    if !cmd.is_empty() {
      if self.history.last().map(|l| l != &cmd).unwrap_or(true) {
        self.history.push(cmd);
      }
    }
    self.history_idx  = None;
    self.input_backup.clear();
    self.input.clear();
    self.suppress_echo = false; // a partir de aca queremos ver el output

    // Enviar solo \r — es lo que una terminal real manda al presionar Enter
    self.write_raw(b"\r");
  }

  // Historial

  pub fn history_prev(&mut self) {
    if self.history.is_empty() { return; }
    let new_idx = match self.history_idx {
      None    => { self.input_backup = self.input.clone(); self.history.len() - 1 }
      Some(0) => return,
      Some(i) => i - 1,
    };
    self.history_idx = Some(new_idx);
    self.set_input_from_history(new_idx);
  }

  pub fn history_next(&mut self) {
    let Some(i) = self.history_idx else { return };
    if i + 1 >= self.history.len() {
      self.history_idx = None;
      let backup = self.input_backup.clone();
      self.replace_input(&backup);
    } else {
      self.history_idx = Some(i + 1);
      self.set_input_from_history(i + 1);
    }
  }

  fn set_input_from_history(&mut self, idx: usize) {
    let entry = self.history[idx].clone();
    self.replace_input(&entry);
  }

  /// Reemplaza el input actual enviando backspaces al PTY para borrar
  /// lo que ya se escribio, y luego los nuevos caracteres.
  fn replace_input(&mut self, new: &str) {
    // Borrar lo que hay: un borrado por caracter, no por byte
    // (con len() una 'ñ' contaba como 2 y se comia parte del prompt)
    let n = self.input.chars().count();
    if n > 0 {
      self.write_raw(&erase_sequence(n));
    }
    // Escribir el nuevo
    self.input = new.to_string();
    if !new.is_empty() {
      self.write_raw(new.as_bytes());
    }
  }

  // Scroll

  pub fn scroll_up(&mut self) {
    if self.scroll_y > 0 { self.scroll_y -= 1; }
  }

  pub fn scroll_down(&mut self, visible: usize) {
    if self.scroll_y + visible < self.lines.len() { self.scroll_y += 1; }
  }
}

#[cfg(test)]
mod tests {
  use super::{erase_sequence, shell_name, strip_ansi, ERASE};

  #[test]
  fn quita_colores_csi() {
    assert_eq!(strip_ansi("\x1b[31mhola\x1b[0m"), "hola");
    assert_eq!(strip_ansi("\x1b[1;32mok\x1b[K"), "ok");
  }

  #[test]
  fn quita_titulo_osc() {
    assert_eq!(strip_ansi("\x1b]0;titulo\x07texto"), "texto");
  }

  #[test]
  fn titulo_osc_con_ruta_de_windows() {
    // ConPTY manda el titulo de la ventana al arrancar: la '\' de la ruta no corta el OSC
    let t = "\x1b]0;C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.EXE\x07PS C:\\>";
    assert_eq!(strip_ansi(t), "PS C:\\>");
    // terminado con ST (ESC \)
    assert_eq!(strip_ansi("\x1b]0;C:\\x\x1b\\listo"), "listo");
  }

  #[test]
  fn nombre_corto_del_shell() {
    assert_eq!(shell_name("/bin/bash"), "bash");
    assert_eq!(shell_name("/usr/bin/zsh"), "zsh");
    assert_eq!(shell_name("pwsh"), "pwsh");
  }

  #[test]
  fn borrado_por_caracter_no_por_byte() {
    // "ñandú" son 5 caracteres pero 7 bytes: tienen que ser 5 borrados
    let n = "ñandú".chars().count();
    assert_eq!(erase_sequence(n), ERASE.repeat(5));
    assert!(erase_sequence(0).is_empty());
  }

  #[test]
  fn ignora_bel_y_cr() {
    assert_eq!(strip_ansi("a\x07b\r"), "ab");
  }

  #[test]
  fn backspace_borra_el_anterior() {
    assert_eq!(strip_ansi("ab\x08c"), "ac");
  }

  #[test]
  fn texto_normal_no_cambia() {
    assert_eq!(strip_ansi("PS C:\\Users> ñandú"), "PS C:\\Users> ñandú");
  }
}
