// Historial para deshacer (Ctrl+Z) y rehacer (Ctrl+Y).
//
// Antes de cada cambio se guarda una foto del texto (líneas + cursor + selección).
// Deshacer vuelve a la foto anterior; rehacer, a la que se deshizo.
//
// Para que Ctrl+Z no borre letra por letra, los cambios seguidos del mismo tipo se
// agrupan: escribir una palabra es un solo paso (el espacio empieza uno nuevo), y
// varios Backspace seguidos también. Moverse con el cursor corta el grupo.
//
// Cada estado del texto tiene un número; guardar anota cuál es el guardado.
// Así, si se deshace hasta lo que está en el disco, deja de estar [modificado].

use crate::cursor::CursorPos;

/// Cantidad máxima de pasos que se pueden deshacer
const MAX_STEPS: usize = 500;

/// Qué tipo de cambio hizo una tecla (para saber si se agrupa con el anterior)
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum EditKind {
  /// Escribir un caracter. `space`: si es un espacio (empieza un grupo nuevo)
  Typing { space: bool },
  /// Backspace sin selección
  Deleting,
  /// Enter, pegar, cortar, borrar o reemplazar una selección: siempre un paso propio
  Other,
}

/// Foto del texto en un momento
#[derive(Clone)]
pub struct Snapshot {
  pub lines: Vec<String>,
  pub cursor: CursorPos,
  pub selection: Option<CursorPos>,
  /// Número del estado (para saber si coincide con lo guardado)
  id: u64,
}

impl Snapshot {
  pub fn new(lines: &[String], cursor: CursorPos, selection: Option<CursorPos>) -> Self {
    Snapshot { lines: lines.to_vec(), cursor, selection, id: 0 }
  }
}

pub struct History {
  undo: Vec<Snapshot>,
  redo: Vec<Snapshot>,
  /// Tipo del último cambio, mientras se pueda seguir agrupando
  last: Option<EditKind>,
  /// Número del estado actual del texto
  current: u64,
  /// Número del estado que está guardado en el disco
  saved: u64,
  next: u64,
}

impl History {
  pub fn new() -> Self {
    History { undo: Vec::new(), redo: Vec::new(), last: None, current: 0, saved: 0, next: 1 }
  }

  /// Registra un cambio. `before` es la foto de antes del cambio.
  pub fn push(&mut self, kind: EditKind, mut before: Snapshot) {
    // un cambio nuevo hace que lo deshecho ya no se pueda rehacer
    self.redo.clear();

    let continues_group = match (self.last, kind) {
      // la palabra sigue mientras no se escriba un espacio después de una letra
      (Some(EditKind::Typing { space: prev }), EditKind::Typing { space }) => !(space && !prev),
      (Some(EditKind::Deleting), EditKind::Deleting) => true,
      _ => false,
    };
    self.last = if kind == EditKind::Other { None } else { Some(kind) };

    if continues_group {
      // la foto del principio del grupo ya está guardada; el estado cambió igual
      self.current = self.take_id();
      return;
    }

    before.id = self.current;
    self.undo.push(before);
    if self.undo.len() > MAX_STEPS {
      self.undo.remove(0);
    }
    self.current = self.take_id();
  }

  /// Corta el grupo actual (se movió el cursor, se guardó, etc.)
  pub fn break_group(&mut self) {
    self.last = None;
  }

  /// Deshace: devuelve la foto a la que hay que volver. `now` es el estado actual.
  pub fn undo(&mut self, now: Snapshot) -> Option<Snapshot> {
    let previous = self.undo.pop()?;
    self.redo.push(Snapshot { id: self.current, ..now });
    self.current = previous.id;
    self.last = None;
    Some(previous)
  }

  /// Rehace: devuelve la foto a la que hay que volver. `now` es el estado actual.
  pub fn redo(&mut self, now: Snapshot) -> Option<Snapshot> {
    let next = self.redo.pop()?;
    self.undo.push(Snapshot { id: self.current, ..now });
    self.current = next.id;
    self.last = None;
    Some(next)
  }

  /// El texto actual es el que está en el disco
  pub fn mark_saved(&mut self) {
    self.saved = self.current;
    // lo que se escriba después tiene que ser un estado nuevo (no seguir el grupo)
    self.last = None;
  }

  /// true si el texto es distinto del guardado
  pub fn is_dirty(&self) -> bool {
    self.current != self.saved
  }

  fn take_id(&mut self) -> u64 {
    let id = self.next;
    self.next += 1;
    id
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  fn pos(x: usize) -> CursorPos {
    CursorPos { x, y: 0 }
  }

  /// Simula una edición: guarda la foto de `text`, y el texto pasa a ser `new_text`
  fn edit(h: &mut History, kind: EditKind, text: &mut String, new_text: &str) {
    h.push(kind, Snapshot::new(std::slice::from_ref(text), pos(text.chars().count()), None));
    *text = new_text.to_string();
  }

  fn type_str(h: &mut History, text: &mut String, s: &str) {
    for c in s.chars() {
      let new = format!("{}{}", text, c);
      edit(h, EditKind::Typing { space: c == ' ' }, text, &new);
    }
  }

  fn undo(h: &mut History, text: &mut String) -> bool {
    match h.undo(Snapshot::new(std::slice::from_ref(text), pos(0), None)) {
      Some(s) => { *text = s.lines[0].clone(); true }
      None => false,
    }
  }

  fn redo(h: &mut History, text: &mut String) -> bool {
    match h.redo(Snapshot::new(std::slice::from_ref(text), pos(0), None)) {
      Some(s) => { *text = s.lines[0].clone(); true }
      None => false,
    }
  }

  #[test]
  fn deshace_por_palabras() {
    let mut h = History::new();
    let mut text = String::new();
    type_str(&mut h, &mut text, "hola mundo");
    assert!(undo(&mut h, &mut text));
    assert_eq!(text, "hola");
    assert!(undo(&mut h, &mut text));
    assert_eq!(text, "");
    assert!(!undo(&mut h, &mut text)); // no hay más
  }

  #[test]
  fn rehacer_vuelve_lo_deshecho() {
    let mut h = History::new();
    let mut text = String::new();
    type_str(&mut h, &mut text, "hola mundo");
    undo(&mut h, &mut text);
    undo(&mut h, &mut text);
    assert!(redo(&mut h, &mut text));
    assert_eq!(text, "hola");
    assert!(redo(&mut h, &mut text));
    assert_eq!(text, "hola mundo");
    assert!(!redo(&mut h, &mut text));
  }

  #[test]
  fn un_cambio_nuevo_borra_lo_que_se_podia_rehacer() {
    let mut h = History::new();
    let mut text = String::new();
    type_str(&mut h, &mut text, "hola mundo");
    undo(&mut h, &mut text);
    type_str(&mut h, &mut text, "!");
    assert!(!redo(&mut h, &mut text));
  }

  #[test]
  fn moverse_corta_el_grupo() {
    let mut h = History::new();
    let mut text = String::new();
    type_str(&mut h, &mut text, "ab");
    h.break_group();
    type_str(&mut h, &mut text, "cd");
    undo(&mut h, &mut text);
    assert_eq!(text, "ab");
  }

  #[test]
  fn backspaces_seguidos_son_un_paso_y_enter_es_otro() {
    let mut h = History::new();
    let mut text = "hola".to_string();
    edit(&mut h, EditKind::Other, &mut text, "hola\n");
    edit(&mut h, EditKind::Deleting, &mut text, "hola");
    edit(&mut h, EditKind::Deleting, &mut text, "hol");
    edit(&mut h, EditKind::Deleting, &mut text, "ho");
    undo(&mut h, &mut text);
    assert_eq!(text, "hola\n");
    undo(&mut h, &mut text);
    assert_eq!(text, "hola");
  }

  #[test]
  fn deshacer_hasta_lo_guardado_deja_de_estar_modificado() {
    let mut h = History::new();
    let mut text = String::new();
    type_str(&mut h, &mut text, "hola");
    h.mark_saved();
    assert!(!h.is_dirty());

    // escribir después de guardar, aunque sea la misma palabra, es un cambio
    type_str(&mut h, &mut text, "s");
    assert!(h.is_dirty());
    undo(&mut h, &mut text);
    assert_eq!(text, "hola");
    assert!(!h.is_dirty());

    // deshacer más allá de lo guardado vuelve a estar modificado
    undo(&mut h, &mut text);
    assert!(h.is_dirty());
    redo(&mut h, &mut text);
    assert!(!h.is_dirty());
  }

  #[test]
  fn devuelve_el_cursor_de_antes_del_cambio() {
    let mut h = History::new();
    let before = Snapshot::new(&["abc".to_string()], CursorPos { x: 1, y: 0 }, Some(CursorPos { x: 3, y: 0 }));
    h.push(EditKind::Other, before);
    let back = h.undo(Snapshot::new(&["a".to_string()], pos(1), None)).unwrap();
    assert_eq!((back.cursor.x, back.selection.map(|s| s.x)), (1, Some(3)));
  }

  #[test]
  fn tiene_un_limite_de_pasos() {
    let mut h = History::new();
    let mut text = String::new();
    for i in 0..(MAX_STEPS + 50) {
      edit(&mut h, EditKind::Other, &mut text, &i.to_string());
    }
    let mut steps = 0;
    while undo(&mut h, &mut text) {
      steps += 1;
    }
    assert_eq!(steps, MAX_STEPS);
  }
}
