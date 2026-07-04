#[cfg(windows)]
//use std::io::Write;
#[cfg(windows)]
use std::process::{Command, Stdio};
#[cfg(windows)]
use std::sync::mpsc::{self, Receiver, Sender};
#[cfg(windows)]
use std::thread;

pub struct TerminalPane {
  #[cfg(windows)]
  tx_cmd:   Sender<String>,
  #[cfg(windows)]
  rx:       Receiver<String>,
  pub lines:    Vec<String>,
  pub scroll_y: usize,
  pub input:    String,
  pub cwd:      String,
}

impl TerminalPane {
  pub fn new(start_dir: &str) -> std::io::Result<Self> {
    #[cfg(windows)]
    {
      let (tx_cmd, rx_cmd) = mpsc::channel::<String>(); // main -> worker
      let (tx_out, rx_out) = mpsc::channel::<String>(); // worker -> main

      // directorio inicial: usar el del editor, o el actual si está vacío
      let cwd = if start_dir.is_empty() {
        std::env::current_dir()
          .map(|p| p.to_string_lossy().to_string())
          .unwrap_or_else(|_| ".".to_string())
      } else {
        start_dir.to_string()
      };

      let cwd_clone = cwd.clone();

      // thread worker: recibe comandos y los ejecuta uno a uno
      thread::spawn(move || {
        let mut current_dir = cwd_clone;

        loop {
          let cmd: String = match rx_cmd.recv() {
            Ok(c) => c,
            Err(_) => break,
          };

          let trimmed = cmd.trim();
          if trimmed.is_empty() { continue; }

          // manejar 'cd' manualmente para que persista entre comandos
          if trimmed.starts_with("cd ") || trimmed == "cd" {
            let target = trimmed.strip_prefix("cd").unwrap().trim();
            let new_path = if target.is_empty() {
              std::env::var("USERPROFILE").unwrap_or_else(|_| current_dir.clone())
            } else {
              let p = std::path::Path::new(&current_dir).join(target);
              match std::fs::canonicalize(&p) {
                Ok(abs) => abs.to_string_lossy().to_string(),
                Err(_)  => {
                  let _ = tx_out.send(format!("cd: directorio no encontrado: {}", target));
                  continue;
                }
              }
            };
            current_dir = new_path.clone();
            let _ = tx_out.send(format!("__CWD__{}", current_dir));
            continue;
          }

          // todos los demás comandos: ejecutar con cmd /c en el directorio actual
          let output = Command::new("cmd")
            .args(["/c", trimmed])
            .current_dir(&current_dir)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .output();

          match output {
            Ok(out) => {
              // stdout
              let stdout = String::from_utf8_lossy(&out.stdout);
              for line in stdout.lines() {
                let _ = tx_out.send(line.to_string());
              }
              // stderr
              let stderr = String::from_utf8_lossy(&out.stderr);
              for line in stderr.lines() {
                if !line.trim().is_empty() {
                  let _ = tx_out.send(format!("ERR: {}", line));
                }
              }
            }
            Err(e) => {
              let _ = tx_out.send(format!("ERR: {}", e));
            }
          }

          // señal de que el comando terminó
          let _ = tx_out.send("__DONE__".to_string());
        }
      });

      Ok(TerminalPane {
        tx_cmd,
        rx: rx_out,
        lines: vec!["Terminal lista".to_string()],
        scroll_y: 0,
        input: String::new(),
        cwd,
      })
    }

    #[cfg(not(windows))]
    {
      Ok(TerminalPane {
        lines: vec!["Terminal solo disponible en Windows por ahora".to_string()],
        scroll_y: 0,
        input: String::new(),
        cwd: start_dir.to_string(),
      })
    }
  }

  // drena los mensajes pendientes del channel
  pub fn poll(&mut self) {
    #[cfg(windows)]
    {
      while let Ok(line) = self.rx.try_recv() {
        if line.starts_with("__CWD__") {
          self.cwd = line.strip_prefix("__CWD__").unwrap().to_string();
        } else if line == "__DONE__" {
          // nada, marca interna
        } else {
          self.lines.push(line);
          self.scroll_y = self.lines.len().saturating_sub(1);
        }
      }
    }
  }

  pub fn send_command(&mut self, cmd: &str) {
    let trimmed = cmd.trim();

    // comandos manejados localmente
    match trimmed {
      "clear" | "cls" => {
        self.lines.clear();
        self.scroll_y = 0;
        return;
      }
      _ => {}
    }

    #[cfg(windows)]
    {
      let _ = self.tx_cmd.send(trimmed.to_string());
    }
    self.lines.push(format!("> {}", trimmed));
    self.scroll_y = self.lines.len().saturating_sub(1);
  }

  pub fn scroll_up(&mut self) {
    if self.scroll_y > 0 {
      self.scroll_y -= 1;
    }
  }

  pub fn scroll_down(&mut self, visible_lines: usize) {
    if self.scroll_y + visible_lines < self.lines.len() {
      self.scroll_y += 1;
    }
  }
}

#[cfg(windows)]
use std::os::windows::process::CommandExt;