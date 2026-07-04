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