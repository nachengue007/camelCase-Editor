use crate::CursorPos;
use crate::char_to_byte_idx;

pub fn start_selection_if_needed(selection: &mut Option<CursorPos>, cursor: CursorPos) { 
  if selection.is_none() {
    *selection = Some(cursor);
  }
}

pub fn is_selected(pos: CursorPos, start: CursorPos, end: CursorPos) -> bool {
  if start.y > end.y || (start.y == end.y && start.x > end.x) {
    return is_selected(pos, end, start);
  }

  if pos.y < start.y || pos.y > end.y {
    return false;
  }

  if pos.y == start.y && pos.x < start.x {
    return false;
  }

  if pos.y == end.y && pos.x >= end.x {
    return false;
  }

  true
}

pub fn has_selection(selection: &Option<CursorPos>, cursor: &CursorPos) -> bool {
  if let Some(start) = selection {
    start.x != cursor.x || start.y != cursor.y
  }
  else{
    false
  }
}

pub fn delete_selection(lines: &mut Vec<String>, cursor: &mut CursorPos, selection: &mut Option<CursorPos>) {
  let Some(start) = *selection else { return };
  let mut start = start;
  let mut end = *cursor;

  if start.y > end.y || (start.y == end.y && start.x > end.x) {
    std::mem::swap(&mut start, &mut end);
  }

  // mismo renglón
  if start.y == end.y {
    let line = &lines[start.y];
    let a = char_to_byte_idx(line, start.x);
    let b = char_to_byte_idx(line, end.x);
    lines[start.y].replace_range(a..b, "");
  } else {
    let line = &lines[start.y];
    let a = char_to_byte_idx(line, start.x);
    lines[start.y].replace_range(a.., "");
  
    for _ in (start.y + 1)..end.y {
      lines.remove(start.y + 1);
    }
  
    let tail = lines.remove(start.y + 1);
  
    let tail_byte = char_to_byte_idx(&tail, end.x);
    lines[start.y].push_str(&tail[tail_byte..]);
  }

  cursor.x = start.x;
  cursor.y = start.y;
  *selection = None;
}

pub fn get_selected_text(lines: &[String], cursor: &CursorPos, selection: &Option<CursorPos>) -> Option<String> {
  let Some(start) = selection else { return None };
  let mut start = *start;
  let mut end = *cursor;
  
  if start.y > end.y || (start.y == end.y && start.x > end.x) {
    std::mem::swap(&mut start, &mut end);
  }

  let mut result = String::new();

  if start.y == end.y {
    let line = &lines[start.y];
    let a = char_to_byte_idx(line, start.x);
    let b = char_to_byte_idx(line, end.x);
    result.push_str(&line[a..b]);
  } else {
    // primera línea
    {
      let line = &lines[start.y];
      let a = char_to_byte_idx(line, start.x);
      result.push_str(&line[a..]);
      result.push('\n');
    }

    // líneas intermedias
    for line in &lines[start.y + 1..end.y] {
      result.push_str(line);
      result.push('\n');
    }

    // última línea
    {
      let line = &lines[end.y];
      let b = char_to_byte_idx(line, end.x);
      result.push_str(&line[..b]);
    }
  }

  Some(result)
}

pub fn paste_text(lines: &mut Vec<String>, cursor: &mut CursorPos, selection: &mut Option<CursorPos>, text: &str) {
  if selection.is_some() {
    delete_selection(lines, cursor, selection);
  }

  let parts: Vec<&str> = text.split('\n').collect();

  if parts.len() == 1 {
    let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x);
    lines[cursor.y].insert_str(byte_idx, parts[0]);
    cursor.x += parts[0].chars().count();
  }
  else {
    let byte_idx = char_to_byte_idx(&lines[cursor.y], cursor.x);
    let tail = lines[cursor.y].split_off(byte_idx);
    lines[cursor.y].push_str(parts[0]);

    for (i, part) in parts.iter().enumerate().skip(1) {
      lines.insert(cursor.y + i, part.to_string());
    }

    let last = cursor.y + parts.len() - 1;
    lines[last].push_str(&tail);

    cursor.y = last;
    cursor.x = parts.last().unwrap().chars().count();
  }

  *selection = None;
}

#[cfg(test)]
mod tests {
  use super::*;

  fn pos(x: usize, y: usize) -> CursorPos {
    CursorPos { x, y }
  }

  fn lines(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
  }

  #[test]
  fn is_selected_rango_semiabierto() {
    let (a, b) = (pos(1, 0), pos(3, 0));
    assert!(!is_selected(pos(0, 0), a, b));
    assert!(is_selected(pos(1, 0), a, b));
    assert!(is_selected(pos(2, 0), a, b));
    assert!(!is_selected(pos(3, 0), a, b));
  }

  #[test]
  fn is_selected_funciona_al_reves() {
    assert!(is_selected(pos(2, 0), pos(3, 0), pos(1, 0)));
    assert!(!is_selected(pos(3, 0), pos(3, 0), pos(1, 0)));
  }

  #[test]
  fn is_selected_multilinea() {
    let (a, b) = (pos(2, 0), pos(1, 2));
    assert!(is_selected(pos(5, 0), a, b));
    assert!(is_selected(pos(0, 1), a, b));
    assert!(is_selected(pos(0, 2), a, b));
    assert!(!is_selected(pos(1, 2), a, b));
    assert!(!is_selected(pos(0, 3), a, b));
  }

  #[test]
  fn has_selection_casos() {
    assert!(!has_selection(&None, &pos(0, 0)));
    assert!(!has_selection(&Some(pos(2, 1)), &pos(2, 1)));
    assert!(has_selection(&Some(pos(0, 0)), &pos(1, 0)));
  }

  #[test]
  fn delete_selection_misma_linea() {
    let mut ls = lines(&["hola mundo"]);
    let mut cur = pos(5, 0);
    let mut sel = Some(pos(0, 0));
    delete_selection(&mut ls, &mut cur, &mut sel);
    assert_eq!(ls, lines(&["mundo"]));
    assert_eq!((cur.x, cur.y), (0, 0));
    assert!(sel.is_none());
  }

  #[test]
  fn delete_selection_multilinea_y_al_reves() {
    let mut ls = lines(&["abc", "def", "ghi"]);
    // selección hecha de abajo hacia arriba
    let mut cur = pos(1, 0);
    let mut sel = Some(pos(2, 2));
    delete_selection(&mut ls, &mut cur, &mut sel);
    assert_eq!(ls, lines(&["ai"]));
    assert_eq!((cur.x, cur.y), (1, 0));
  }

  #[test]
  fn delete_selection_con_unicode() {
    let mut ls = lines(&["ñandú"]);
    let mut cur = pos(3, 0);
    let mut sel = Some(pos(1, 0));
    delete_selection(&mut ls, &mut cur, &mut sel);
    assert_eq!(ls, lines(&["ñdú"]));
  }

  #[test]
  fn delete_selection_sin_seleccion_no_hace_nada() {
    let mut ls = lines(&["abc"]);
    let mut cur = pos(1, 0);
    let mut sel = None;
    delete_selection(&mut ls, &mut cur, &mut sel);
    assert_eq!(ls, lines(&["abc"]));
  }

  #[test]
  fn get_selected_text_casos() {
    let ls = lines(&["abc", "def", "ghi"]);
    assert_eq!(get_selected_text(&ls, &pos(3, 0), &None), None);
    assert_eq!(get_selected_text(&ls, &pos(3, 0), &Some(pos(1, 0))).as_deref(), Some("bc"));
    assert_eq!(get_selected_text(&ls, &pos(2, 2), &Some(pos(1, 0))).as_deref(), Some("bc\ndef\ngh"));
    // al revés da lo mismo
    assert_eq!(get_selected_text(&ls, &pos(1, 0), &Some(pos(2, 2))).as_deref(), Some("bc\ndef\ngh"));
  }

  #[test]
  fn paste_una_linea() {
    let mut ls = lines(&["ad"]);
    let mut cur = pos(1, 0);
    let mut sel = None;
    paste_text(&mut ls, &mut cur, &mut sel, "bc");
    assert_eq!(ls, lines(&["abcd"]));
    assert_eq!((cur.x, cur.y), (3, 0));
  }

  #[test]
  fn paste_multilinea() {
    let mut ls = lines(&["aZ"]);
    let mut cur = pos(1, 0);
    let mut sel = None;
    paste_text(&mut ls, &mut cur, &mut sel, "1\n2\n3");
    assert_eq!(ls, lines(&["a1", "2", "3Z"]));
    assert_eq!((cur.x, cur.y), (1, 2));
  }

  #[test]
  fn paste_reemplaza_la_seleccion() {
    let mut ls = lines(&["hola mundo"]);
    let mut cur = pos(10, 0);
    let mut sel = Some(pos(5, 0));
    paste_text(&mut ls, &mut cur, &mut sel, "ñandú");
    assert_eq!(ls, lines(&["hola ñandú"]));
    assert_eq!(cur.x, 10);
    assert!(sel.is_none());
  }
}
