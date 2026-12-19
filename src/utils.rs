pub fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
  s.char_indices()
    .nth(char_idx)
    .map(|(i, _)| i)
    .unwrap_or_else(|| s.len())
}
 
pub fn line_len_chars(s: &str) -> usize {
  s.chars().count()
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
  fn line_len_chars_cuenta_caracteres_no_bytes() {
    assert_eq!(line_len_chars(""), 0);
    assert_eq!(line_len_chars("hola"), 4);
    assert_eq!(line_len_chars("ñandú"), 5);
  }
}
