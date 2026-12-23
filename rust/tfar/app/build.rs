#[path = "../resource.rs"]
mod resource;

fn main() {
    resource::embed("TFAR Voice", [44, 122, 72]);
}
