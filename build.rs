// Se corre antes de compilar el programa.
// En Windows mete el icono (assets/icon.ico) adentro del .exe.
// En Linux no hace nada: ahí el icono va aparte (ver assets/camelcase-editor.desktop e install.sh).
fn main() {
  println!("cargo:rerun-if-changed=assets/icon.ico");
  println!("cargo:rerun-if-changed=build.rs");

  if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/icon.ico");
    res.compile().expect("no se pudo agregar el icono al .exe");
  }
}
