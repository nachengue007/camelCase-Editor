// Terminal integrada usando PTY real (ConPTY en Windows, openpty en Linux/macOS).
// Arquitectura:
// - Las teclas se traducen a los bytes que mandaría una terminal de verdad y van al PTY.
//   El shell hace el eco, la edición de la línea y el historial (↑/↓) como en cualquier consola.
// - La salida del PTY llega por un thread dedicado y la interpreta `vt100`, que mantiene
//   la pantalla (filas x columnas) igual que una terminal: colores, cursor, líneas que se
//   reescriben (barras de progreso), pantalla completa, etc.
// - El PTY y la pantalla tienen el tamaño exacto del panel, así nada se corta.
// - Lo que sale por arriba de la pantalla queda en el historial (RePág/AvPág).

use std::num::NonZeroU16;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use crossterm::event::{ KeyCode, KeyModifiers };
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};

/// Líneas que se guardan de lo que ya salió de la pantalla
const SCROLLBACK: usize = 5000;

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

/// Byte de control para Ctrl+tecla (Ctrl+C = 3, Ctrl+D = 4, ...)
fn ctrl_byte(c: char) -> Option<u8> {
  match c {
    'a'..='z' => Some(c as u8 - b'a' + 1),
    'A'..='Z' => Some(c as u8 - b'A' + 1),
    '@' | ' ' | '2' => Some(0),
    '[' | '3' => Some(0x1b),
    '\\' | '4' => Some(0x1c),
    ']' | '5' => Some(0x1d),
    '^' | '6' => Some(0x1e),
    '_' | '-' | '7' => Some(0x1f),
    '?' | '8' => Some(0x7f),
    _ => None,
  }
}

/// Bytes que manda una terminal (tipo xterm) para una tecla.
/// `app_cursor`: modo "application cursor" que activan programas como vim o less,
/// en el que las flechas se mandan como ESC O A en vez de ESC [ A.
pub fn key_bytes(code: KeyCode, modifiers: KeyModifiers, app_cursor: bool) -> Option<Vec<u8>> {
  let ctrl = modifiers.contains(KeyModifiers::CONTROL);
  let alt = modifiers.contains(KeyModifiers::ALT);
  let shift = modifiers.contains(KeyModifiers::SHIFT);
  // parámetro de modificadores de xterm: 1 + shift + 2*alt + 4*ctrl
  let m = 1 + u8::from(shift) + 2 * u8::from(alt) + 4 * u8::from(ctrl);

  let cursor_key = |c: char| -> Vec<u8> {
    if m > 1 {
      format!("\x1b[1;{}{}", m, c).into_bytes()
    } else if app_cursor {
      format!("\x1bO{}", c).into_bytes()
    } else {
      format!("\x1b[{}", c).into_bytes()
    }
  };
  let tilde_key = |n: u8| -> Vec<u8> {
    if m > 1 { format!("\x1b[{};{}~", n, m) } else { format!("\x1b[{}~", n) }.into_bytes()
  };

  let bytes = match code {
    // en Windows AltGr llega como Ctrl+Alt: el caracter va tal cual (ej. AltGr+Q = '@')
    KeyCode::Char(c) if ctrl && !alt => vec![ctrl_byte(c)?],
    KeyCode::Char(c) if alt && !ctrl => {
      let mut v = vec![0x1b];
      v.extend_from_slice(c.to_string().as_bytes());
      v
    }
    KeyCode::Char(c) => c.to_string().into_bytes(),
    KeyCode::Enter => b"\r".to_vec(),
    // DEL es lo que manda Backspace en las terminales actuales (también Windows Terminal);
    // Ctrl+Backspace manda BS, que los shells usan para borrar una palabra
    KeyCode::Backspace if ctrl => vec![0x08],
    KeyCode::Backspace if alt => vec![0x1b, 0x7f],
    KeyCode::Backspace => vec![0x7f],
    KeyCode::Tab => b"\t".to_vec(),
    KeyCode::BackTab => b"\x1b[Z".to_vec(),
    KeyCode::Esc => vec![0x1b],
    KeyCode::Up => cursor_key('A'),
    KeyCode::Down => cursor_key('B'),
    KeyCode::Right => cursor_key('C'),
    KeyCode::Left => cursor_key('D'),
    KeyCode::Home => cursor_key('H'),
    KeyCode::End => cursor_key('F'),
    KeyCode::Insert => tilde_key(2),
    KeyCode::Delete => tilde_key(3),
    KeyCode::PageUp => tilde_key(5),
    KeyCode::PageDown => tilde_key(6),
    KeyCode::F(n @ 1..=4) => format!("\x1bO{}", (b'P' + n - 1) as char).into_bytes(),
    KeyCode::F(n) => tilde_key(match n {
      5 => 15, 6 => 17, 7 => 18, 8 => 19, 9 => 20, 10 => 21, 11 => 23, 12 => 24,
      _ => return None,
    }),
    _ => return None,
  };
  Some(bytes)
}

/// Windows: hace que los procesos que se lancen desde acá respondan a Ctrl+C.
/// "Ignorar Ctrl+C" se hereda de padre a hijo; si el editor se abrió desde un lugar
/// que lo tiene activado (algunos IDEs o lanzadores), el shell de la terminal también
/// lo heredaría y Ctrl+C no cortaría nada. Al editor no lo afecta: en modo raw las
/// teclas Ctrl+C le llegan como teclas, no como señal.
#[cfg(windows)]
fn enable_ctrl_c_for_children() {
  #[link(name = "kernel32")]
  unsafe extern "system" {
    fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
  }
  // SAFETY: con handler NULL la función solo cambia el flag de "ignorar Ctrl+C" del proceso
  unsafe {
    SetConsoleCtrlHandler(None, 0);
  }
}

fn io_err(e: impl std::fmt::Display) -> std::io::Error {
  std::io::Error::other(e.to_string())
}

fn non_zero(n: u16) -> NonZeroU16 {
  NonZeroU16::new(n).unwrap_or(NonZeroU16::MIN)
}

pub struct TerminalPane {
  /// Proceso del shell (para saber si terminó)
  child: Box<dyn portable_pty::Child + Send>,
  /// Lado "terminal" del PTY: hay que mantenerlo vivo y sirve para cambiarle el tamaño
  master: Box<dyn MasterPty + Send>,
  /// Envía bytes al stdin del PTY
  stdin_tx: Sender<Vec<u8>>,
  /// Recibe la salida cruda del PTY
  stdout_rx: Receiver<Vec<u8>>,
  /// Emulador: interpreta la salida y mantiene la pantalla y el historial
  parser: vt100::Parser,

  /// Directorio de trabajo (mostrado en el header)
  pub cwd: String,
  /// Nombre del shell en uso (solo para mostrar, ej. "bash")
  pub shell: String,
  /// true cuando el shell terminó (por ejemplo con `exit`)
  pub exited: bool,
}

impl TerminalPane {
  /// Abre un shell en un PTY de `rows` x `cols` (el tamaño del panel).
  pub fn new(start_dir: &str, rows: u16, cols: u16) -> std::io::Result<Self> {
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

    let (rows, cols) = (rows.max(1), cols.max(1));

    // Crear PTY
    let pty_system = native_pty_system();
    let pair = pty_system.openpty(PtySize {
      rows,
      cols,
      pixel_width: 0,
      pixel_height: 0,
    }).map_err(io_err)?;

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
    // los programas usan esto para saber qué secuencias (colores, etc.) pueden mandar
    cmd.env("TERM", "xterm-256color");
    cmd.cwd(&cwd);

    #[cfg(windows)]
    enable_ctrl_c_for_children();

    // Spawnear dentro del PTY (usa el slave end)
    let child = pair.slave.spawn_command(cmd).map_err(io_err)?;

    // Thread stdin: channel → PTY master writer
    let (stdin_tx, stdin_rx) = mpsc::channel::<Vec<u8>>();
    let mut writer = pair.master.take_writer().map_err(io_err)?;
    thread::Builder::new().name("pty-stdin".into()).spawn(move || {
      use std::io::Write;
      while let Ok(data) = stdin_rx.recv() {
        if writer.write_all(&data).is_err() { break; }
        let _ = writer.flush();
      }
    }).ok();

    // Thread stdout: PTY master reader → channel (bytes crudos: vt100 se encarga de
    // las secuencias y de los caracteres UTF-8 que quedan partidos entre dos lecturas)
    let (stdout_tx, stdout_rx) = mpsc::channel::<Vec<u8>>();
    let mut reader = pair.master.try_clone_reader().map_err(io_err)?;
    thread::Builder::new().name("pty-stdout".into()).spawn(move || {
      use std::io::Read;
      let mut buf = [0u8; 8192];
      loop {
        match reader.read(&mut buf) {
          Ok(0) | Err(_) => break,
          Ok(n) => {
            if stdout_tx.send(buf[..n].to_vec()).is_err() { break; }
          }
        }
      }
    }).ok();

    Ok(TerminalPane {
      child,
      master: pair.master,
      stdin_tx,
      stdout_rx,
      parser: vt100::Parser::new(non_zero(rows), non_zero(cols), SCROLLBACK),
      cwd,
      shell: shell_name(&shell),
      exited: false,
    })
  }

  // Salida

  /// Procesa la salida pendiente del PTY. Retorna true si cambió algo para dibujar.
  pub fn poll(&mut self) -> bool {
    let mut changed = false;
    while let Ok(bytes) = self.stdout_rx.try_recv() {
      self.parser.process(&bytes);
      changed = true;
    }
    if !self.exited && matches!(self.child.try_wait(), Ok(Some(_))) {
      self.exited = true;
      changed = true;
    }
    changed
  }

  /// La pantalla emulada (con el historial ya aplicado si se está mirando para atrás)
  pub fn screen(&self) -> &vt100::Screen {
    self.parser.screen()
  }

  /// Filas de la pantalla
  pub fn rows(&self) -> usize {
    self.parser.screen().size().0.get() as usize
  }

  /// Cambia el tamaño del PTY y de la pantalla (al redimensionar la ventana).
  pub fn resize(&mut self, rows: u16, cols: u16) {
    let (rows, cols) = (rows.max(1), cols.max(1));
    let (cur_rows, cur_cols) = self.parser.screen().size();
    if (cur_rows.get(), cur_cols.get()) == (rows, cols) {
      return;
    }
    let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
    self.parser.set_size(non_zero(rows), non_zero(cols));
  }

  // Entrada

  fn write_raw(&self, data: &[u8]) {
    let _ = self.stdin_tx.send(data.to_vec());
  }

  /// Manda una tecla al programa que esté corriendo (Ctrl+C incluido: lo interrumpe).
  pub fn send_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
    let app_cursor = self.parser.screen().application_cursor();
    if let Some(bytes) = key_bytes(code, modifiers, app_cursor) {
      self.write_raw(&bytes);
      // al escribir se vuelve a la parte de abajo, como en cualquier terminal
      self.scroll_to_bottom();
    }
  }

  /// Pega texto. Si el programa lo pidió (bracketed paste) se marca como pegado,
  /// así el shell no ejecuta cada línea a medida que llega.
  pub fn paste(&mut self, text: &str) {
    let text = text.replace("\r\n", "\r").replace('\n', "\r");
    if self.parser.screen().bracketed_paste() {
      self.write_raw(format!("\x1b[200~{}\x1b[201~", text).as_bytes());
    } else {
      self.write_raw(text.as_bytes());
    }
    self.scroll_to_bottom();
  }

  // Historial (lo que salió por arriba de la pantalla)

  pub fn scroll_up(&mut self, n: usize) {
    let current = self.parser.screen().scrollback();
    // vt100 lo limita solo al tamaño del historial
    self.parser.screen_mut().set_scrollback(current + n);
  }

  pub fn scroll_down(&mut self, n: usize) {
    let current = self.parser.screen().scrollback();
    self.parser.screen_mut().set_scrollback(current.saturating_sub(n));
  }

  fn scroll_to_bottom(&mut self) {
    self.parser.screen_mut().set_scrollback(0);
  }

  /// true si se está mirando el historial en vez de la pantalla actual
  pub fn is_scrolled(&self) -> bool {
    self.parser.screen().scrollback() > 0
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn keys(code: KeyCode, modifiers: KeyModifiers) -> Vec<u8> {
    key_bytes(code, modifiers, false).unwrap()
  }

  #[test]
  fn ctrl_c_manda_la_interrupcion() {
    assert_eq!(keys(KeyCode::Char('c'), KeyModifiers::CONTROL), vec![3]);
    assert_eq!(keys(KeyCode::Char('d'), KeyModifiers::CONTROL), vec![4]);
    assert_eq!(keys(KeyCode::Char('C'), KeyModifiers::CONTROL | KeyModifiers::SHIFT), vec![3]);
  }

  #[test]
  fn caracteres_comunes_y_altgr() {
    assert_eq!(keys(KeyCode::Char('ñ'), KeyModifiers::NONE), "ñ".as_bytes());
    // AltGr en Windows = Ctrl+Alt: el caracter va tal cual
    assert_eq!(keys(KeyCode::Char('@'), KeyModifiers::CONTROL | KeyModifiers::ALT), b"@");
    // Alt+letra = ESC + letra
    assert_eq!(keys(KeyCode::Char('b'), KeyModifiers::ALT), b"\x1bb");
  }

  #[test]
  fn teclas_especiales() {
    assert_eq!(keys(KeyCode::Enter, KeyModifiers::NONE), b"\r");
    assert_eq!(keys(KeyCode::Backspace, KeyModifiers::NONE), b"\x7f");
    assert_eq!(keys(KeyCode::Up, KeyModifiers::NONE), b"\x1b[A");
    assert_eq!(keys(KeyCode::Left, KeyModifiers::CONTROL), b"\x1b[1;5D");
    assert_eq!(keys(KeyCode::Delete, KeyModifiers::NONE), b"\x1b[3~");
    assert_eq!(keys(KeyCode::F(1), KeyModifiers::NONE), b"\x1bOP");
    assert_eq!(keys(KeyCode::F(5), KeyModifiers::NONE), b"\x1b[15~");
    // modo application cursor (vim, less)
    assert_eq!(key_bytes(KeyCode::Up, KeyModifiers::NONE, true).unwrap(), b"\x1bOA");
  }

  #[test]
  fn nombre_corto_del_shell() {
    assert_eq!(shell_name("/bin/bash"), "bash");
    assert_eq!(shell_name("/usr/bin/zsh"), "zsh");
    assert_eq!(shell_name("pwsh"), "pwsh");
  }

  #[test]
  fn la_barra_de_progreso_se_reescribe_en_la_misma_linea() {
    // Lo que hace pnpm: escribe una línea, vuelve al principio y la reescribe.
    // Antes esto dejaba varias líneas "Progress" con líneas vacías en el medio.
    let mut p = vt100::Parser::new(non_zero(5), non_zero(40), 100);
    p.process(b"Progress: added 1\r\x1b[KProgress: added 2\r\x1b[KProgress: added 3\r\n");
    let rows: Vec<String> = p.screen().rows(0, 40).collect();
    assert_eq!(rows[0], "Progress: added 3");
    assert_eq!(rows[1], "");
  }

  /// Manda texto + Enter y espera hasta que aparezca `expected` en la pantalla.
  fn run(t: &mut TerminalPane, command: &str, expected: &str) -> bool {
    for c in command.chars() {
      t.send_key(KeyCode::Char(c), KeyModifiers::NONE);
    }
    t.send_key(KeyCode::Enter, KeyModifiers::NONE);
    for _ in 0..200 {
      t.poll();
      if t.screen().contents().contains(expected) {
        return true;
      }
      std::thread::sleep(std::time::Duration::from_millis(50));
    }
    false
  }

  #[test]
  #[ignore = "abre un shell de verdad; correr con: cargo test -- --ignored"]
  fn shell_real_muestra_la_salida_y_ctrl_c_corta() {
    let mut t = TerminalPane::new("", 12, 60).unwrap();

    // la cuenta la hace el shell, así el resultado no es el eco de lo que se escribió
    #[cfg(windows)]
    let (calc, sleep) = ("echo (1000+234)", "Start-Sleep 30");
    #[cfg(not(windows))]
    let (calc, sleep) = ("echo $((1000+234))", "sleep 30");
    assert!(run(&mut t, calc, "1234"), "no apareció la salida:\n{}", t.screen().contents());

    // un comando largo, cortado con Ctrl+C: el siguiente tiene que andar mucho antes de 30s
    let started = std::time::Instant::now();
    for c in sleep.chars() {
      t.send_key(KeyCode::Char(c), KeyModifiers::NONE);
    }
    t.send_key(KeyCode::Enter, KeyModifiers::NONE);
    std::thread::sleep(std::time::Duration::from_millis(1500));
    t.send_key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    // en Windows, Ctrl+C también descarta las teclas que todavía no se leyeron:
    // esperar un poco, como haría una persona, antes de escribir lo siguiente
    std::thread::sleep(std::time::Duration::from_millis(1000));
    #[cfg(windows)]
    let calc = "echo (4000+321)";
    #[cfg(not(windows))]
    let calc = "echo $((4000+321))";
    assert!(run(&mut t, calc, "4321"), "Ctrl+C no cortó el comando:\n{}", t.screen().contents());
    assert!(started.elapsed().as_secs() < 30);

    // más líneas que la pantalla (12 filas): Ctrl+↑/↓ se mueven por el historial de a una
    #[cfg(windows)]
    let many = "1..40 | % { \"linea $_\" }";
    #[cfg(not(windows))]
    let many = "for i in $(seq 1 40); do echo linea $i; done";
    assert!(run(&mut t, many, "linea 40"), "no apareció la salida:\n{}", t.screen().contents());
    assert!(!t.is_scrolled());
    t.scroll_up(1);
    t.scroll_up(1);
    assert_eq!(t.screen().scrollback(), 2);
    t.scroll_down(1);
    assert_eq!(t.screen().scrollback(), 1);
    t.scroll_down(1);
    t.scroll_down(1); // no baja más allá de la pantalla actual
    assert!(!t.is_scrolled());
  }

  #[test]
  fn el_titulo_de_la_ventana_no_se_muestra() {
    let mut p = vt100::Parser::new(non_zero(3), non_zero(80), 0);
    p.process(b"\x1b]0;C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.EXE\x07PS C:\\>");
    assert_eq!(p.screen().rows(0, 80).next().unwrap(), "PS C:\\>");
  }
}
