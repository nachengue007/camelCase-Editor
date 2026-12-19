// Selector de archivos de los popups de guardar y abrir.
//
// - Lo que se escribe filtra la carpeta (sin importar mayúsculas).
// - ↑/↓ eligen una fila, Enter la usa, Tab completa lo escrito.
// - Backspace con el filtro vacío o Ctrl+↑ suben a la carpeta de arriba.
// - Al guardar, si no se elige ninguna fila se usa lo escrito como nombre nuevo.
// - Al abrir, la primera fila ("usar esta carpeta") elige la carpeta en vez de un archivo.
//
// No lista carpetas: cuando hay que cambiar de carpeta devuelve PickerEvent::ChangeDir
// y main hace la lectura del disco. Así la lógica se puede testear con listas inventadas.

use std::path::Path;
use crossterm::event::{ KeyCode, KeyModifiers };
use crate::utils::strip_unc;

/// Filas de la lista que entran en el popup
pub const VISIBLE: usize = 10;

/// Lo que main tiene que hacer después de una tecla
#[derive(Clone, Debug, PartialEq)]
pub enum PickerEvent {
  None,
  /// Listar esta carpeta y pasársela a `change_dir`
  ChangeDir(String),
  /// Guardar o abrir esta ruta
  Accept(String),
  /// Usar esta carpeta como carpeta de trabajo (solo en el popup de abrir)
  ChooseDir(String),
  /// Aviso para la barra de estado
  Message(&'static str),
}

/// Una fila de la lista, como se dibuja
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Row<'a> {
  /// "+ nuevo archivo: ..." (solo al guardar, con un nombre que no existe)
  New(&'a str),
  /// "usar esta carpeta" (solo al abrir, con el filtro vacío)
  UseDir,
  /// ".."
  Parent,
  Folder(&'a str),
  File(&'a str),
}

#[derive(Clone)]
pub struct Picker {
  /// Carpeta que se está mostrando
  pub dir: String,
  /// Todo lo que hay en la carpeta (como lo devuelve list_directory)
  entries: Vec<String>,
  /// Lo que escribió el usuario: filtro y, al guardar, nombre del archivo
  pub query: String,
  /// Índices de `entries` que coinciden con `query`, en el orden en que se muestran
  filtered: Vec<usize>,
  /// Posición elegida dentro de `filtered`. None = la fila de arriba de la lista
  /// (al guardar: usar lo escrito; al abrir: usar la carpeta), o ninguna
  selected: Option<usize>,
  /// Primera fila visible
  scroll: usize,
  /// true en el popup de guardar
  saving: bool,
}

fn is_dir_entry(entry: &str) -> bool {
  entry == ".." || entry.ends_with('/')
}

fn row_of(entry: &str) -> Row<'_> {
  if entry == ".." {
    Row::Parent
  } else if is_dir_entry(entry) {
    Row::Folder(entry)
  } else {
    Row::File(entry)
  }
}

fn join(dir: &str, name: &str) -> String {
  Path::new(dir).join(name).to_string_lossy().to_string()
}

/// Carpeta de arriba de `dir`, o None si ya es la raíz (ej. C:\ o /)
pub fn parent_dir(dir: &str) -> Option<String> {
  let abs = std::fs::canonicalize(dir)
    .map(|p| strip_unc(p.to_string_lossy().to_string()))
    .unwrap_or_else(|_| dir.to_string());
  Path::new(&abs).parent().map(|p| p.to_string_lossy().to_string())
}

/// Parte inicial que tienen en común todos los nombres (sin importar mayúsculas).
/// Se devuelve con las letras del primero.
fn common_prefix(names: &[&str]) -> String {
  let Some(first) = names.first() else { return String::new() };
  let mut len = first.chars().count();
  for name in &names[1..] {
    len = first.chars()
      .zip(name.chars())
      .take(len)
      .take_while(|(a, b)| a.to_lowercase().eq(b.to_lowercase()))
      .count();
  }
  first.chars().take(len).collect()
}

impl Picker {
  pub fn new(dir: &str, entries: Vec<String>, query: &str, saving: bool) -> Self {
    let mut picker = Picker {
      dir: dir.to_string(),
      entries,
      query: query.to_string(),
      filtered: Vec::new(),
      selected: None,
      scroll: 0,
      saving,
    };
    picker.refilter();
    picker
  }

  /// Muestra otra carpeta (main ya la listó)
  pub fn change_dir(&mut self, dir: &str, entries: Vec<String>) {
    self.dir = dir.to_string();
    self.entries = entries;
    self.refilter();
  }

  /// Recalcula qué entradas coinciden con lo escrito y vuelve la selección al principio
  fn refilter(&mut self) {
    let q = self.query.to_lowercase();
    let mut matches: Vec<usize> = (0..self.entries.len())
      .filter(|&i| {
        let entry = &self.entries[i];
        // ".." solo con el filtro vacío: si no, siempre aparecería arriba de todo
        if entry == ".." { q.is_empty() } else { entry.to_lowercase().contains(&q) }
      })
      .collect();
    // primero los que empiezan con lo escrito (el sort es estable: el resto mantiene el orden)
    matches.sort_by_key(|&i| !self.entries[i].to_lowercase().starts_with(&q));
    self.filtered = matches;

    self.selected = if self.saving {
      // si lo escrito es justo un archivo de la carpeta, queda elegido
      self.filtered.iter().position(|&i| self.entries[i] == self.query)
    } else if self.filtered.is_empty() {
      None
    } else {
      Some(0)
    };
    self.scroll = 0;
    self.fix_scroll();
  }

  /// Fila extra arriba de la lista (la que corresponde a `selected = None`):
  /// al guardar "+ nuevo archivo" si lo escrito no existe; al abrir "usar esta carpeta"
  /// si no hay nada escrito (con un filtro se está buscando un archivo, no la carpeta)
  fn top_row(&self) -> Option<Row<'_>> {
    if self.saving {
      let exists = self.filtered.iter().any(|&i| self.entries[i] == self.query);
      (!self.query.trim().is_empty() && !exists).then_some(Row::New(&self.query))
    } else {
      self.query.is_empty().then_some(Row::UseDir)
    }
  }

  /// Todas las filas de la lista, en orden
  pub fn rows(&self) -> Vec<Row<'_>> {
    let mut rows = Vec::with_capacity(self.filtered.len() + 1);
    rows.extend(self.top_row());
    rows.extend(self.filtered.iter().map(|&i| row_of(&self.entries[i])));
    rows
  }

  /// Índice dentro de `rows()` de la fila elegida
  pub fn selected_row(&self) -> Option<usize> {
    let has_top = self.top_row().is_some();
    match self.selected {
      Some(i) => Some(i + usize::from(has_top)),
      None if has_top => Some(0),
      None => None,
    }
  }

  pub fn scroll(&self) -> usize {
    self.scroll
  }

  /// Cuántas entradas de la carpeta coinciden con lo escrito
  pub fn match_count(&self) -> usize {
    self.filtered.len()
  }

  fn move_by(&mut self, delta: isize) {
    let n = self.filtered.len() as isize;
    if n == 0 {
      return;
    }
    // la posición -1 es la fila de arriba: al guardar existe siempre (usar lo escrito);
    // al abrir, solo cuando se muestra "usar esta carpeta"
    let min = if self.saving || self.top_row().is_some() { -1 } else { 0 };
    let current = self.selected.map_or(-1, |i| i as isize);
    let next = (current + delta).clamp(min, n - 1);
    self.selected = usize::try_from(next).ok();
    self.fix_scroll();
  }

  /// Mueve el scroll lo justo para que la fila elegida se vea
  fn fix_scroll(&mut self) {
    let row = self.selected_row().unwrap_or(0);
    if row < self.scroll {
      self.scroll = row;
    } else if row >= self.scroll + VISIBLE {
      self.scroll = row + 1 - VISIBLE;
    }
  }

  pub fn handle_key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> PickerEvent {
    let ctrl = modifiers.contains(KeyModifiers::CONTROL);
    match code {
      KeyCode::Up if ctrl => self.go_parent(),
      KeyCode::Up => { self.move_by(-1); PickerEvent::None }
      KeyCode::Down => { self.move_by(1); PickerEvent::None }
      KeyCode::PageUp => { self.move_by(-(VISIBLE as isize)); PickerEvent::None }
      KeyCode::PageDown => { self.move_by(VISIBLE as isize); PickerEvent::None }
      KeyCode::Backspace if self.query.is_empty() => self.go_parent(),
      KeyCode::Backspace => {
        self.query.pop();
        self.refilter();
        PickerEvent::None
      }
      KeyCode::Tab => self.complete(),
      KeyCode::Enter => self.accept(),
      // En Windows AltGr llega como Ctrl+Alt (ej. AltGr+Q = '@'): esos sí se escriben
      KeyCode::Char(c) if !ctrl || modifiers.contains(KeyModifiers::ALT) => {
        self.query.push(c);
        self.refilter();
        PickerEvent::None
      }
      _ => PickerEvent::None,
    }
  }

  fn go_parent(&mut self) -> PickerEvent {
    match parent_dir(&self.dir) {
      Some(parent) => PickerEvent::ChangeDir(parent),
      None => PickerEvent::None,
    }
  }

  fn enter_folder(&mut self, entry: &str) -> PickerEvent {
    if entry == ".." {
      return self.go_parent();
    }
    // lo escrito era para encontrar la carpeta: adentro se empieza de cero
    self.query.clear();
    self.refilter();
    PickerEvent::ChangeDir(join(&self.dir, entry.trim_end_matches('/')))
  }

  fn selected_entry(&self) -> Option<String> {
    self.selected.map(|i| self.entries[self.filtered[i]].clone())
  }

  /// Enter
  fn accept(&mut self) -> PickerEvent {
    match self.selected_entry() {
      Some(entry) if is_dir_entry(&entry) => self.enter_folder(&entry),
      Some(entry) => PickerEvent::Accept(join(&self.dir, &entry)),
      None if self.saving => {
        let name = self.query.trim();
        if name.is_empty() {
          PickerEvent::Message("Escribí un nombre para el archivo")
        } else {
          PickerEvent::Accept(join(&self.dir, name))
        }
      }
      None if self.query.is_empty() => PickerEvent::ChooseDir(self.dir.clone()),
      None => PickerEvent::Message("No hay archivos que coincidan con lo escrito"),
    }
  }

  /// Tab: completa lo escrito con la fila elegida (o con lo que tengan en común las opciones)
  fn complete(&mut self) -> PickerEvent {
    let target = match self.selected_entry() {
      Some(entry) => Some(entry),
      None if self.filtered.len() == 1 => Some(self.entries[self.filtered[0]].clone()),
      None => {
        // varias opciones: completar hasta donde todas son iguales
        let q = self.query.to_lowercase();
        let names: Vec<&str> = self.filtered.iter()
          .map(|&i| self.entries[i].as_str())
          .filter(|e| e.to_lowercase().starts_with(&q))
          .collect();
        let prefix = common_prefix(&names);
        if prefix.chars().count() > self.query.chars().count() {
          self.query = prefix;
          self.refilter();
        }
        None
      }
    };

    match target {
      Some(entry) if is_dir_entry(&entry) => self.enter_folder(&entry),
      Some(entry) => {
        self.query = entry;
        self.refilter();
        PickerEvent::None
      }
      None => PickerEvent::None,
    }
  }

  /// Qué haría Enter ahora, para la ayuda del pie del popup
  pub fn enter_hint(&self) -> &'static str {
    match self.selected_row().and_then(|r| self.rows().get(r).copied()) {
      Some(Row::UseDir) => "Enter usar carpeta",
      Some(Row::Parent) | Some(Row::Folder(_)) => "Enter entrar",
      Some(Row::File(_)) if self.saving => "Enter reemplazar",
      Some(Row::File(_)) => "Enter abrir",
      _ if self.saving => "Enter guardar",
      _ => "Enter abrir",
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn entries() -> Vec<String> {
    ["..", "src/", "target/", "Cargo.toml", "notas.txt", "notas-viejas.md", "README.md"]
      .iter().map(|s| s.to_string()).collect()
  }

  fn key(p: &mut Picker, code: KeyCode) -> PickerEvent {
    p.handle_key(code, KeyModifiers::NONE)
  }

  fn type_text(p: &mut Picker, text: &str) {
    for c in text.chars() {
      key(p, KeyCode::Char(c));
    }
  }

  #[test]
  fn el_filtro_ignora_mayusculas_y_pone_primero_los_que_empiezan_igual() {
    let mut p = Picker::new("/x", entries(), "", false);
    type_text(&mut p, "MD");
    assert_eq!(p.rows(), vec![Row::File("notas-viejas.md"), Row::File("README.md")]);

    let mut p = Picker::new("/x", entries(), "", false);
    type_text(&mut p, "r");
    // "README.md" empieza con r; "target/", "Cargo.toml"... solo la contienen
    assert_eq!(p.rows()[0], Row::File("README.md"));
  }

  #[test]
  fn el_padre_solo_aparece_sin_filtro() {
    let p = Picker::new("/x", entries(), "", false);
    assert_eq!(p.rows()[1], Row::Parent);
    let p = Picker::new("/x", entries(), "s", false);
    assert!(!p.rows().contains(&Row::Parent));
  }

  #[test]
  fn guardar_con_nombre_nuevo() {
    let mut p = Picker::new("/x", entries(), "", true);
    type_text(&mut p, "not");
    // fila de nombre nuevo arriba y elegida
    assert_eq!(p.rows()[0], Row::New("not"));
    assert_eq!(p.selected_row(), Some(0));
    assert_eq!(key(&mut p, KeyCode::Enter), PickerEvent::Accept(join("/x", "not")));
  }

  #[test]
  fn guardar_con_nombre_existente_lo_elige() {
    let p = Picker::new("/x", entries(), "notas.txt", true);
    assert_eq!(p.rows()[0], Row::File("notas.txt"));
    assert_eq!(p.enter_hint(), "Enter reemplazar");
  }

  #[test]
  fn guardar_sin_nombre_avisa() {
    let mut p = Picker::new("/x", entries(), "", true);
    assert_eq!(p.selected_row(), None);
    assert!(matches!(key(&mut p, KeyCode::Enter), PickerEvent::Message(_)));
  }

  #[test]
  fn flechas_al_guardar_pasan_por_el_nombre_escrito() {
    let mut p = Picker::new("/x", entries(), "notas", true);
    assert_eq!(p.selected_row(), Some(0)); // "+ nuevo archivo: notas"
    key(&mut p, KeyCode::Down);
    assert_eq!(p.selected_row(), Some(1));
    assert_eq!(key(&mut p, KeyCode::Enter), PickerEvent::Accept(join("/x", "notas.txt")));
    key(&mut p, KeyCode::Up);
    key(&mut p, KeyCode::Up); // no pasa de arriba de todo
    assert_eq!(p.selected_row(), Some(0));
  }

  #[test]
  fn abrir_arranca_en_la_primera_entrada_y_arriba_esta_usar_carpeta() {
    let mut p = Picker::new("/x", entries(), "", false);
    assert_eq!(p.rows()[0], Row::UseDir);
    // elegida queda ".." (como antes), no "usar esta carpeta"
    assert_eq!(p.selected_row(), Some(1));
    key(&mut p, KeyCode::Up);
    assert_eq!(p.selected_row(), Some(0));
    assert_eq!(p.enter_hint(), "Enter usar carpeta");
    key(&mut p, KeyCode::Up); // no pasa de arriba de todo
    assert_eq!(p.selected_row(), Some(0));
    assert_eq!(key(&mut p, KeyCode::Enter), PickerEvent::ChooseDir("/x".to_string()));
  }

  #[test]
  fn abrir_con_filtro_no_ofrece_usar_carpeta() {
    let mut p = Picker::new("/x", entries(), "", false);
    type_text(&mut p, "zzz");
    assert_eq!(p.match_count(), 0);
    assert!(p.rows().is_empty());
    assert!(matches!(key(&mut p, KeyCode::Enter), PickerEvent::Message(_)));
    // un archivo se sigue abriendo como siempre
    let mut p = Picker::new("/x", entries(), "", false);
    type_text(&mut p, "cargo");
    assert_eq!(key(&mut p, KeyCode::Enter), PickerEvent::Accept(join("/x", "Cargo.toml")));
  }

  #[test]
  fn guardar_no_ofrece_usar_carpeta() {
    let p = Picker::new("/x", entries(), "", true);
    assert!(!p.rows().contains(&Row::UseDir));
  }

  #[test]
  fn enter_en_carpeta_entra_y_limpia_el_filtro() {
    let mut p = Picker::new("/x", entries(), "", false);
    type_text(&mut p, "sr");
    assert_eq!(p.enter_hint(), "Enter entrar");
    assert_eq!(key(&mut p, KeyCode::Enter), PickerEvent::ChangeDir(join("/x", "src")));
    assert_eq!(p.query, "");
  }

  #[test]
  fn tab_completa() {
    // una sola coincidencia: completa el nombre entero
    let mut p = Picker::new("/x", entries(), "", true);
    type_text(&mut p, "carg");
    key(&mut p, KeyCode::Tab);
    assert_eq!(p.query, "Cargo.toml");

    // varias: completa lo que tienen en común
    let mut p = Picker::new("/x", entries(), "", true);
    type_text(&mut p, "no");
    key(&mut p, KeyCode::Tab);
    assert_eq!(p.query, "notas");

    // en una carpeta: entra
    let mut p = Picker::new("/x", entries(), "", false);
    type_text(&mut p, "targ");
    assert_eq!(key(&mut p, KeyCode::Tab), PickerEvent::ChangeDir(join("/x", "target")));
  }

  #[test]
  fn subir_de_carpeta() {
    let dir = std::env::temp_dir();
    let dir = dir.to_str().unwrap();
    let parent = parent_dir(dir).unwrap();

    let mut p = Picker::new(dir, entries(), "", false);
    assert_eq!(key(&mut p, KeyCode::Backspace), PickerEvent::ChangeDir(parent.clone()));

    // Ctrl+↑ sube aunque haya algo escrito, y lo escrito se mantiene (para guardar en otra carpeta)
    let mut p = Picker::new(dir, entries(), "notas.txt", true);
    assert_eq!(p.handle_key(KeyCode::Up, KeyModifiers::CONTROL), PickerEvent::ChangeDir(parent));
    assert_eq!(p.query, "notas.txt");
  }

  #[test]
  fn el_scroll_sigue_a_la_seleccion() {
    let many: Vec<String> = (0..30).map(|i| format!("f{:02}.txt", i)).collect();
    let mut p = Picker::new("/x", many, "", false);
    for _ in 0..15 {
      key(&mut p, KeyCode::Down);
    }
    // fila 0 = "usar esta carpeta", así que el archivo 15 es la fila 16
    assert_eq!(p.selected_row(), Some(16));
    assert_eq!(p.scroll(), 16 + 1 - VISIBLE);
    key(&mut p, KeyCode::PageUp);
    assert_eq!(p.selected_row(), Some(6));
    assert_eq!(p.scroll(), 6);
  }

  #[test]
  fn ctrl_letra_no_se_escribe_pero_altgr_si() {
    let mut p = Picker::new("/x", entries(), "", true);
    p.handle_key(KeyCode::Char('s'), KeyModifiers::CONTROL);
    assert_eq!(p.query, "");
    p.handle_key(KeyCode::Char('@'), KeyModifiers::CONTROL | KeyModifiers::ALT);
    assert_eq!(p.query, "@");
  }

  #[test]
  fn prefijo_comun() {
    assert_eq!(common_prefix(&["notas.txt", "Notas-viejas.md"]), "notas");
    assert_eq!(common_prefix(&["a", "b"]), "");
    assert_eq!(common_prefix(&[]), "");
  }
}
