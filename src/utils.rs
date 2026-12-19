pub fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
  s.char_indices()
    .nth(char_idx)
    .map(|(i, _)| i)
    .unwrap_or_else(|| s.len())
}
 
pub fn line_len_chars(s: &str) -> usize {
  s.chars().count()
}

/// En Windows, canonicalize() produce rutas con el prefijo `\\?\` (ej. `\\?\C:\...`)
/// que Node.js y otros programas rechazan. Lo quita para dejar una ruta normal.
/// Las rutas de red `\\?\UNC\servidor\carpeta` vuelven a ser `\\servidor\carpeta`.
pub fn strip_unc(s: String) -> String {
  if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
    format!(r"\\{}", rest)
  } else if let Some(rest) = s.strip_prefix(r"\\?\") {
    rest.to_string()
  } else {
    s
  }
}

/// Ajusta un texto a exactamente `width` caracteres: lo corta si es más largo
/// y lo rellena con espacios si es más corto. Cuenta caracteres, no bytes,
/// así nunca corta a la mitad de una letra como 'ñ' o '—'.
pub fn fit_width(s: &str, width: usize) -> String {
  let mut out: String = s.chars().take(width).collect();
  let len = out.chars().count();
  out.extend(std::iter::repeat_n(' ', width - len));
  out
}
 
/// Si el texto tiene más de `max` caracteres, deja solo el final con "…" adelante.
/// Sirve para rutas largas, donde lo importante es la última parte.
/// Parte un texto en líneas de como mucho `width` caracteres, cortando entre palabras.
/// Respeta los '\n' del texto; una palabra más larga que el ancho (ej. una ruta) se corta.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
  let width = width.max(1);
  let mut out = Vec::new();
  for paragraph in text.split('\n') {
    let mut line = String::new();
    let mut line_len = 0;
    for word in paragraph.split(' ').filter(|w| !w.is_empty()) {
      let mut word: Vec<char> = word.chars().collect();
      // si no entra en lo que queda de la línea, empezar otra
      if line_len > 0 && line_len + 1 + word.len() > width {
        out.push(std::mem::take(&mut line));
        line_len = 0;
      }
      // palabra más larga que una línea entera: se corta en pedazos
      // (si la línea tenía algo ya se cerró arriba, así que acá empieza vacía)
      while word.len() > width {
        let rest = word.split_off(width);
        out.push(word.iter().collect());
        word = rest;
      }
      if line_len > 0 {
        line.push(' ');
        line_len += 1;
      }
      line_len += word.len();
      line.extend(word);
    }
    out.push(line);
  }
  out
}

pub fn tail_fit(s: &str, max: usize) -> String {
  let len = s.chars().count();
  if len <= max {
    return s.to_string();
  }
  if max == 0 {
    return String::new();
  }
  let tail: String = s.chars().skip(len - (max - 1)).collect();
  format!("…{}", tail)
}

// WINDOWS
#[cfg(target_os = "windows")]
pub fn set_windows_clipboard(text: String) {
  use clipboard_win::set_clipboard_string;
  let _ = set_clipboard_string(&text);
}
 
#[cfg(target_os = "windows")]
pub fn get_windows_clipboard() -> Option<String> {
  use clipboard_win::get_clipboard_string;
  get_clipboard_string().ok()
}
 
// GNU LINUX 
#[cfg(not(windows))]
pub fn set_windows_clipboard(text: String) {
  if let Ok(mut clipboard) = arboard::Clipboard::new() {
    let _ = clipboard.set_text(text);
  }
}

#[cfg(not(windows))]
pub fn get_windows_clipboard() -> Option<String> {
  arboard::Clipboard::new().ok()?.get_text().ok()
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn wrap_text_corta_entre_palabras() {
    assert_eq!(wrap_text("hola mundo que tal", 10), ["hola mundo", "que tal"]);
    assert_eq!(wrap_text("uno\ndos", 20), ["uno", "dos"]);
    assert_eq!(wrap_text("", 20), [""]);
  }

  #[test]
  fn wrap_text_corta_palabras_largas() {
    // una ruta sin espacios no entra: se parte en pedazos del ancho
    assert_eq!(wrap_text("en C:\\carpeta\\archivo.txt", 10), ["en", "C:\\carpeta", "\\archivo.t", "xt"]);
    // cuenta caracteres, no bytes
    assert_eq!(wrap_text("ñññññ ñ", 5), ["ñññññ", "ñ"]);
  }

  #[test]
  fn char_to_byte_idx_ascii() {
    assert_eq!(char_to_byte_idx("hola", 0), 0);
    assert_eq!(char_to_byte_idx("hola", 2), 2);
  }

  #[test]
  fn char_to_byte_idx_multibyte() {
    // 'ñ' y 'ú' ocupan 2 bytes cada uno en UTF-8
    assert_eq!(char_to_byte_idx("ñandú", 1), 2);
    assert_eq!(char_to_byte_idx("ñandú", 4), 5);
  }

  #[test]
  fn char_to_byte_idx_fuera_de_rango_devuelve_len() {
    assert_eq!(char_to_byte_idx("ñandú", 5), "ñandú".len());
    assert_eq!(char_to_byte_idx("ñandú", 99), "ñandú".len());
    assert_eq!(char_to_byte_idx("", 0), 0);
  }

  #[test]
  fn strip_unc_quita_el_prefijo() {
    assert_eq!(strip_unc(r"\\?\C:\Users\nacho".to_string()), r"C:\Users\nacho");
  }

  #[test]
  fn strip_unc_rutas_de_red() {
    assert_eq!(strip_unc(r"\\?\UNC\servidor\carpeta".to_string()), r"\\servidor\carpeta");
  }

  #[test]
  fn strip_unc_deja_rutas_normales() {
    assert_eq!(strip_unc(r"C:\Users".to_string()), r"C:\Users");
    assert_eq!(strip_unc("/home/nacho".to_string()), "/home/nacho");
    assert_eq!(strip_unc(r"\\servidor\carpeta".to_string()), r"\\servidor\carpeta");
    assert_eq!(strip_unc(String::new()), "");
  }

  #[test]
  fn fit_width_rellena_y_corta() {
    assert_eq!(fit_width("ab", 4), "ab  ");
    assert_eq!(fit_width("abcdef", 4), "abcd");
    assert_eq!(fit_width("abc", 0), "");
  }

  #[test]
  fn fit_width_no_corta_letras_multibyte() {
    // antes esto entraba en pánico: el corte caía en medio de la 'ñ' o del '—'
    assert_eq!(fit_width("añ", 2), "añ");
    assert_eq!(fit_width("pwsh — C:\\", 6), "pwsh —");
    assert_eq!(fit_width("ñandú", 3), "ñan");
    assert_eq!(fit_width("ñandú", 7).chars().count(), 7);
  }

  #[test]
  fn tail_fit_deja_el_final() {
    assert_eq!(tail_fit("corto", 10), "corto");
    assert_eq!(tail_fit("C:\\Users\\nacho\\proyecto", 10), "…\\proyecto");
    assert_eq!(tail_fit("ñandú", 3), "…dú");
    assert_eq!(tail_fit("abc", 0), "");
  }

  #[test]
  fn line_len_chars_cuenta_caracteres_no_bytes() {
    assert_eq!(line_len_chars(""), 0);
    assert_eq!(line_len_chars("hola"), 4);
    assert_eq!(line_len_chars("ñandú"), 5);
  }
}
