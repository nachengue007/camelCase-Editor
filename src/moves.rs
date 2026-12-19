pub fn move_word_left(lines: &Vec<String>, x: &mut usize, y: usize) {
  let line: &String = &lines[y];
  let chars: Vec<char> = line.chars().collect();

  if *x == 0 {
    return;
  }

  let mut i: usize = *x - 1;

  // retroceder sobre separadores
  while i > 0 && crate::draw::is_separator(chars[i]) {
    i -= 1;
  }

  // retroceder hasta el separador anterior
  while i > 0 && !crate::draw::is_separator(chars[i - 1]) {
    i -= 1;
  }

  *x = i;
}

pub fn move_word_right(lines: &Vec<String>, x: &mut usize, y: usize) {
  let line = &lines[y];
  let chars: Vec<char> = line.chars().collect();

  let mut i = *x;

  // avanzo hasta encontrar un separador
  while i < chars.len() && !crate::draw::is_separator(chars[i]) {
    i += 1;
  }

  // salto todos los separadores que me cruce
  while i < chars.len() && crate::draw::is_separator(chars[i]) {
    i += 1;
  }

  *x = i;
}

#[cfg(test)]
mod tests {
  use super::*;

  fn l(s: &str) -> Vec<String> {
    vec![s.to_string()]
  }

  #[test]
  fn derecha_salta_al_inicio_de_la_siguiente_palabra() {
    let lines = l("hola mundo");
    let mut x = 0;
    move_word_right(&lines, &mut x, 0);
    assert_eq!(x, 5);
    move_word_right(&lines, &mut x, 0);
    assert_eq!(x, 10);
  }

  #[test]
  fn derecha_al_final_no_se_pasa() {
    let lines = l("hola");
    let mut x = 4;
    move_word_right(&lines, &mut x, 0);
    assert_eq!(x, 4);
  }

  #[test]
  fn izquierda_vuelve_al_inicio_de_la_palabra() {
    let lines = l("hola mundo");
    let mut x = 10;
    move_word_left(&lines, &mut x, 0);
    assert_eq!(x, 5);
    move_word_left(&lines, &mut x, 0);
    assert_eq!(x, 0);
  }

  #[test]
  fn izquierda_en_cero_no_se_mueve() {
    let lines = l("hola");
    let mut x = 0;
    move_word_left(&lines, &mut x, 0);
    assert_eq!(x, 0);
  }

  #[test]
  fn respeta_otros_separadores_y_unicode() {
    let lines = l("año.nuevo/ñu");
    let mut x = 0;
    move_word_right(&lines, &mut x, 0);
    assert_eq!(x, 4);
    move_word_right(&lines, &mut x, 0);
    assert_eq!(x, 10);
  }
}
