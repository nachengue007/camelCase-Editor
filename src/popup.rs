use std::io::stdout;

use crate::picker::{ Picker, Row, VISIBLE };
use crate::utils::{ fit_width, tail_fit, wrap_text };
use crossterm::{cursor::MoveTo, queue, style::{Color, ResetColor, SetForegroundColor, SetBackgroundColor}};

/// Cómo se dibuja una línea del popup
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LineStyle {
  Normal,
  /// Texto secundario (gris)
  Dim,
  /// Carpetas (otro color que los archivos)
  Folder,
  /// Campo de texto: "> texto" con cursor al final
  Input,
  /// Línea horizontal
  Separator,
  /// Aviso (amarillo)
  Warn,
}

#[derive(Clone)]
pub struct PopupLine {
  pub text: String,
  pub style: LineStyle,
}

impl PopupLine {
  fn new(text: impl Into<String>, style: LineStyle) -> Self {
    PopupLine { text: text.into(), style }
  }
}

#[derive(Clone)]
pub struct Popup {
  pub title: String,
  pub lines: Vec<PopupLine>,
  pub footer: String,
  pub width: usize,
  pub height: usize,
  pub selected_line: Option<usize>,
}

#[derive(Clone)]
pub enum PopupMode {
  /// `confirm`: ruta de un archivo que ya existe, esperando "¿reemplazar?"
  Save { picker: Picker, confirm: Option<String> },
  Open { picker: Picker },
  Help,
}

/// Tamaño de los popups de guardar/abrir. Es fijo para que al cambiar de carpeta
/// o mostrar la confirmación el recuadro no cambie y no queden restos dibujados.
const PICKER_WIDTH: usize = 66;
/// carpeta + campo + separador + filas + línea de estado, y 5 de marco/título/pie
const PICKER_HEIGHT: usize = 3 + VISIBLE + 1 + 5;
/// ancho útil para texto (marco y un espacio de cada lado)
const PICKER_TEXT: usize = PICKER_WIDTH - 4;

impl Popup {
  pub fn help() -> Self {
    let help_lines = vec![
      "Ctrl + Q -> Salir",
      "Ctrl + C -> Copiar",
      "Ctrl + X -> Cortar",
      "Ctrl + V -> Pegar",
      "Ctrl + Z -> Deshacer",
      "Ctrl + Y -> Rehacer",
      "Ctrl + S -> Guardar (pregunta el nombre si es nuevo)",
      "Ctrl + G -> Guardar como",
      "Ctrl + O -> Abrir archivo o elegir carpeta",
      "Ctrl/Alt + 1 -> Foco al editor",
      "Ctrl/Alt + 2 -> Abrir/Foco al terminal",
      "Ctrl + C (en la terminal) -> Cortar el programa",
      "Ctrl+↑/↓ o RePag/AvPag (en la terminal) -> Ver lo anterior",
      "Shift + Flechas -> Seleccionar",
      "Ctrl + Flechas -> Mover por palabra",
      "Inicio/Home -> Mover al principio de la linea",
      "Fin/End -> Mover al final de la linea",
      "Ctrl + Inicio/Home -> Mover al principio del documento",
      "Ctrl + Fin/End -> Mover al final del documento",
      "Esc -> Cerrar ayuda",
    ];

    let box_height = help_lines.len() + 6;
    Popup {
      title: "Atajos del teclado".to_string(),
      lines: help_lines.into_iter().map(|l| PopupLine::new(l, LineStyle::Normal)).collect(),
      footer: "Creado por Ignacio Fonseca".to_string(),
      width: 64,
      height: box_height,
      selected_line: None,
    }
  }
}

/// Aviso (guardado, errores, cambios sin guardar...). Enter o Esc lo cierran; otra tecla lo cierra y hace lo suyo.
pub fn message_popup(text: &str) -> Popup {
  const MAX_TEXT: usize = 60;
  const FOOTER: &str = "Enter o Esc cerrar";
  let lines = wrap_text(text, MAX_TEXT);
  let longest = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0);
  let text_width = longest.max(FOOTER.chars().count()).min(MAX_TEXT);
  Popup {
    title: "Aviso".to_string(),
    height: lines.len() + 6,
    lines: lines.into_iter().map(|l| PopupLine::new(l, LineStyle::Normal)).collect(),
    footer: FOOTER.to_string(),
    width: text_width + 4,
    selected_line: None,
  }
}

/// Selector de archivos: carpeta, campo de texto, lista filtrada y línea de estado.
/// `message`: aviso que se muestra en la línea de estado (ej. un error al guardar)
fn picker_popup(title: &str, picker: &Picker, saving: bool, message: Option<&str>) -> Popup {
  let mut lines = vec![
    PopupLine::new(tail_fit(&picker.dir, PICKER_TEXT), LineStyle::Dim),
    PopupLine::new(picker.query.clone(), LineStyle::Input),
    PopupLine::new("", LineStyle::Separator),
  ];
  let header = lines.len();

  let rows = picker.rows();
  let scroll = picker.scroll();
  for row in rows.iter().skip(scroll).take(VISIBLE) {
    lines.push(match row {
      Row::New(name) => PopupLine::new(format!("+ nuevo archivo: {}", name), LineStyle::Normal),
      Row::UseDir => PopupLine::new("✓ usar esta carpeta", LineStyle::Normal),
      Row::Parent => PopupLine::new("▸ ..  (carpeta de arriba)", LineStyle::Folder),
      Row::Folder(name) => PopupLine::new(format!("▸ {}", name), LineStyle::Folder),
      Row::File(name) => PopupLine::new(format!("  {}", name), LineStyle::Normal),
    });
  }
  // relleno para que la línea de estado quede siempre en el mismo lugar
  while lines.len() < header + VISIBLE {
    lines.push(PopupLine::new("", LineStyle::Normal));
  }

  let status = if picker.match_count() == 0 && !picker.query.is_empty() {
    if saving { "ningún archivo se llama así: se crea uno nuevo".to_string() }
    else { "ningún archivo coincide con lo escrito".to_string() }
  } else if rows.len() > VISIBLE {
    let arrows = match (scroll > 0, scroll + VISIBLE < rows.len()) {
      (true, true) => "↑↓",
      (true, false) => "↑",
      _ => "↓",
    };
    format!("{}-{} de {}  {}", scroll + 1, (scroll + VISIBLE).min(rows.len()), rows.len(), arrows)
  } else {
    String::new()
  };
  // un aviso (ej. "Escribí un nombre") va en la línea de estado, en otro color
  match message {
    Some(msg) => lines.push(PopupLine::new(msg, LineStyle::Warn)),
    None => lines.push(PopupLine::new(status, LineStyle::Dim)),
  }

  Popup {
    title: title.to_string(),
    lines,
    footer: format!("{} · Tab completar · Ctrl+↑ subir · Esc salir", picker.enter_hint()),
    width: PICKER_WIDTH,
    height: PICKER_HEIGHT,
    selected_line: picker.selected_row().map(|r| r - scroll + header),
  }
}

/// "¿Reemplazar?" con el mismo tamaño que el selector
fn confirm_popup(path: &str) -> Popup {
  let name = std::path::Path::new(path)
    .file_name()
    .map(|n| n.to_string_lossy().to_string())
    .unwrap_or_else(|| path.to_string());
  Popup {
    title: "Guardar archivo".to_string(),
    lines: vec![
      PopupLine::new("", LineStyle::Normal),
      PopupLine::new("", LineStyle::Normal),
      PopupLine::new(format!("\"{}\" ya existe.", name), LineStyle::Warn),
      PopupLine::new("¿Querés reemplazarlo?", LineStyle::Normal),
      PopupLine::new("", LineStyle::Normal),
      PopupLine::new(tail_fit(path, PICKER_TEXT), LineStyle::Dim),
    ],
    footer: "Enter reemplazar · Esc volver".to_string(),
    width: PICKER_WIDTH,
    height: PICKER_HEIGHT,
    selected_line: None,
  }
}

impl PopupMode {
  /// `message`: aviso pendiente; los popups que tienen lugar lo muestran adentro
  pub fn to_popup(&self, message: Option<&str>) -> Popup {
    match self {
      PopupMode::Save { confirm: Some(path), .. } => confirm_popup(path),
      PopupMode::Save { picker, confirm: None } => picker_popup("Guardar archivo", picker, true, message),
      PopupMode::Open { picker } => picker_popup("Abrir archivo o carpeta", picker, false, message),
      PopupMode::Help => Popup::help(),
    }
  }
}

/// Texto centrado dentro de `width` columnas (cuenta caracteres, no bytes)
fn centered_x(start_x: usize, width: usize, text: &str) -> usize {
  start_x + width.saturating_sub(text.chars().count()) / 2
}

pub fn draw_popup(
  popup: &Popup,
  term_width: usize,
  term_height: usize,
) -> std::io::Result<()> {
  // si la ventana es más chica que el popup, se achica (y se cortan las últimas líneas)
  let width = popup.width.min(term_width);
  let height = popup.height.min(term_height);
  if width < 8 || height < 6 {
    return Ok(());
  }

  let start_x = (term_width - width) / 2;
  let start_y = (term_height - height) / 2;
  let inner_width = width - 2;
  let text_width = inner_width - 2;
  let mut out = stdout();

  // marco y fondo
  queue!(out, SetForegroundColor(Color::DarkRed), MoveTo(start_x as u16, start_y as u16))?;
  print!("┌{}┐", "─".repeat(inner_width));
  for y in 1..height - 1 {
    queue!(out, MoveTo(start_x as u16, (start_y + y) as u16), SetForegroundColor(Color::DarkRed))?;
    print!("│");
    queue!(out, ResetColor)?;
    print!("{}", " ".repeat(inner_width));
    queue!(out, SetForegroundColor(Color::DarkRed))?;
    print!("│");
  }
  queue!(out, MoveTo(start_x as u16, (start_y + height - 1) as u16))?;
  print!("└{}┘", "─".repeat(inner_width));
  queue!(out, ResetColor)?;

  // título
  let title = fit_width(&popup.title, text_width);
  let title = title.trim_end();
  queue!(out, MoveTo(centered_x(start_x + 1, inner_width, title) as u16, (start_y + 1) as u16))?;
  print!("{}", title);

  // líneas (sin pisar el pie)
  let content_y = start_y + 3;
  let footer_y = start_y + height - 2;
  for (i, line) in popup.lines.iter().enumerate() {
    let y = content_y + i;
    if y >= footer_y {
      break;
    }
    queue!(out, MoveTo((start_x + 2) as u16, y as u16))?;
    draw_line(line, text_width, popup.selected_line == Some(i))?;
  }

  // pie
  let footer = fit_width(&popup.footer, text_width);
  let footer = footer.trim_end();
  queue!(out, MoveTo(centered_x(start_x + 1, inner_width, footer) as u16, footer_y as u16), SetForegroundColor(Color::DarkGrey))?;
  print!("{}", footer);
  queue!(out, ResetColor)?;

  Ok(())
}

fn draw_line(line: &PopupLine, width: usize, selected: bool) -> std::io::Result<()> {
  let mut out = stdout();
  match line.style {
    LineStyle::Separator => {
      queue!(out, SetForegroundColor(Color::DarkGrey))?;
      print!("{}", "─".repeat(width));
    }
    LineStyle::Input => {
      // si no entra se muestra el final, que es lo que se está escribiendo
      let text = tail_fit(&line.text, width.saturating_sub(3));
      queue!(out, SetForegroundColor(Color::DarkRed))?;
      print!("> ");
      queue!(out, ResetColor)?;
      print!("{}", text);
      // cursor de mentira: el de la consola está escondido mientras hay un popup
      queue!(out, SetBackgroundColor(Color::White))?;
      print!(" ");
    }
    style => {
      let text = fit_width(&line.text, width);
      if selected {
        queue!(out, SetForegroundColor(Color::Black), SetBackgroundColor(Color::White))?;
      } else {
        match style {
          LineStyle::Dim => queue!(out, SetForegroundColor(Color::DarkGrey))?,
          LineStyle::Folder => queue!(out, SetForegroundColor(Color::Cyan))?,
          LineStyle::Warn => queue!(out, SetForegroundColor(Color::Yellow))?,
          _ => {}
        }
      }
      print!("{}", text);
    }
  }
  queue!(out, ResetColor)?;
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn entries() -> Vec<String> {
    ["..", "src/", "notas.txt"].iter().map(|s| s.to_string()).collect()
  }

  #[test]
  fn el_selector_tiene_siempre_el_mismo_alto() {
    let pocos = PopupMode::Open { picker: Picker::new("/x", entries(), "", false) }.to_popup(None);
    let muchos: Vec<String> = (0..40).map(|i| format!("f{}.txt", i)).collect();
    let muchos = PopupMode::Open { picker: Picker::new("/x", muchos, "", false) }.to_popup(None);
    assert_eq!(pocos.lines.len(), muchos.lines.len());
    // todas las líneas entran entre el título y el pie
    assert!(pocos.lines.len() <= pocos.height - 5);
    // 40 archivos + la fila "usar esta carpeta"
    assert!(muchos.lines.last().unwrap().text.starts_with("1-10 de 41"));
  }

  #[test]
  fn la_seleccion_apunta_a_la_fila_correcta() {
    let p = PopupMode::Save { picker: Picker::new("/x", entries(), "notas.txt", true), confirm: None }.to_popup(None);
    let sel = p.selected_line.unwrap();
    assert_eq!(p.lines[sel].text, "  notas.txt");
    assert!(p.footer.starts_with("Enter reemplazar"));
  }

  #[test]
  fn la_confirmacion_tiene_el_mismo_tamano() {
    let picker = Picker::new("/x", entries(), "", true);
    let normal = PopupMode::Save { picker: picker.clone(), confirm: None }.to_popup(None);
    let confirm = PopupMode::Save { picker, confirm: Some("/x/notas.txt".into()) }.to_popup(None);
    assert_eq!((normal.width, normal.height), (confirm.width, confirm.height));
    assert!(confirm.lines.iter().any(|l| l.text.contains("\"notas.txt\" ya existe")));
  }

  #[test]
  fn el_aviso_se_adapta_al_texto() {
    let corto = message_popup("Guardado");
    assert_eq!(corto.lines.len(), 1);
    // nunca más angosto que el pie
    assert!(corto.width >= "Enter o Esc cerrar".chars().count() + 4);

    let largo = message_popup("Hay cambios sin guardar.\nCtrl+Q otra vez: salir sin guardar\nCtrl+S: guardar");
    assert_eq!(largo.lines.len(), 3);
    assert_eq!(largo.height, 3 + 6);
    // todas las líneas entran en el recuadro
    assert!(largo.lines.iter().all(|l| l.text.chars().count() <= largo.width - 4));
  }

  #[test]
  fn el_aviso_va_adentro_del_selector() {
    let picker = Picker::new("/x", entries(), "", true);
    let p = PopupMode::Save { picker, confirm: None }.to_popup(Some("Escribí un nombre para el archivo"));
    let last = p.lines.last().unwrap();
    assert_eq!(last.text, "Escribí un nombre para el archivo");
    assert_eq!(last.style, LineStyle::Warn);
  }
}
