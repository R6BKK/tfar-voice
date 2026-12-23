#[path = "../resource.rs"]
mod resource;

fn main() {
    resource::embed("TFAR Voice Server", [28, 95, 140]);
}
