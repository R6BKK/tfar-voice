//! Writes the programs' icons into a folder, to look at them.
fn main() {
    let folder = std::path::PathBuf::from(std::env::args().nth(1).expect("a folder"));
    std::fs::write(folder.join("player.ico"), tfar_voice_link::icon::ico([44, 122, 72])).unwrap();
    std::fs::write(folder.join("server.ico"), tfar_voice_link::icon::ico([28, 95, 140])).unwrap();
    std::fs::write(folder.join("muted.raw"), tfar_voice_link::icon::draw(64, [176, 40, 31], true)).unwrap();
}
