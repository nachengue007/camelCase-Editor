use std::fs;
use std::io;

pub fn save_file(path: &str, lines: &Vec<String>) -> io::Result<()> {
  let content = lines.join("\n");
  fs::write(path, content)
}

pub fn open_file(path: &str) -> io::Result<Vec<String>> {
  let content = fs::read_to_string(path)?;
  let lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
  if lines.is_empty() {
      Ok(vec![String::new()])
  } else {
      Ok(lines)
  }
}

pub fn list_directory(path: &str) -> io::Result<Vec<String>> {
    let mut entries = Vec::new();
    let read_dir = fs::read_dir(path)?;

    // Agregamos ".." para subir de nivel
    entries.push("..".to_string());

    for entry in read_dir {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let is_dir = entry.file_type()?.is_dir();
        
        if is_dir {
            entries.push(format!("{}/", name));
        } else {
            entries.push(name);
        }
    }

    // ".." primero, después carpetas y después archivos, cada grupo en orden alfabético
    // (read_dir no garantiza ningún orden)
    entries[1..].sort_by_key(|e| (!e.ends_with('/'), e.to_lowercase()));

    Ok(entries)
}

#[cfg(test)]
mod tests {
  use super::*;
  use std::path::PathBuf;

  /// Crea un directorio temporal único para cada test.
  fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir()
      .join(format!("camelcase_test_{}_{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
  }

  #[test]
  fn guardar_y_abrir_mantiene_las_lineas() {
    let dir = temp_dir("roundtrip");
    let path = dir.join("a.txt");
    let path = path.to_str().unwrap();
    let original = vec!["hola".to_string(), "".to_string(), "ñandú".to_string()];

    save_file(path, &original).unwrap();
    assert_eq!(open_file(path).unwrap(), original);
    fs::remove_dir_all(&dir).unwrap();
  }

  #[test]
  fn abrir_archivo_vacio_da_una_linea_vacia() {
    let dir = temp_dir("vacio");
    let path = dir.join("vacio.txt");
    fs::write(&path, "").unwrap();
    assert_eq!(open_file(path.to_str().unwrap()).unwrap(), vec![String::new()]);
    fs::remove_dir_all(&dir).unwrap();
  }

  #[test]
  fn abrir_archivo_crlf_quita_los_retornos() {
    let dir = temp_dir("crlf");
    let path = dir.join("win.txt");
    fs::write(&path, "uno\r\ndos\r\n").unwrap();
    assert_eq!(open_file(path.to_str().unwrap()).unwrap(), vec!["uno", "dos"]);
    fs::remove_dir_all(&dir).unwrap();
  }

  #[test]
  fn abrir_archivo_inexistente_da_error() {
    let dir = temp_dir("inexistente");
    assert!(open_file(dir.join("no_existe.txt").to_str().unwrap()).is_err());
    fs::remove_dir_all(&dir).unwrap();
  }

  #[test]
  fn list_directory_marca_carpetas_y_agrega_padre() {
    let dir = temp_dir("listar");
    fs::create_dir(dir.join("sub")).unwrap();
    fs::write(dir.join("f.txt"), "x").unwrap();

    let entries = list_directory(dir.to_str().unwrap()).unwrap();
    assert_eq!(entries[0], "..");
    assert!(entries.contains(&"sub/".to_string()));
    assert!(entries.contains(&"f.txt".to_string()));
    assert_eq!(entries.len(), 3);
    fs::remove_dir_all(&dir).unwrap();
  }

  #[test]
  fn list_directory_ordena_carpetas_primero() {
    let dir = temp_dir("ordenar");
    fs::write(dir.join("b.txt"), "x").unwrap();
    fs::write(dir.join("A.txt"), "x").unwrap();
    fs::create_dir(dir.join("zeta")).unwrap();
    fs::create_dir(dir.join("alfa")).unwrap();

    let entries = list_directory(dir.to_str().unwrap()).unwrap();
    assert_eq!(entries, ["..", "alfa/", "zeta/", "A.txt", "b.txt"]);
    fs::remove_dir_all(&dir).unwrap();
  }
}
