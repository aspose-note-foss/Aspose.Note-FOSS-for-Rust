//! Save every embedded image from a OneNote document into `out_images/`.
//!
//! Run with: `cargo run --example save_images`

use std::fs;
use std::path::Path;

use aspose_note::{Document, Image};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testfiles")
        .join("3ImagesWithDifferentAlignment.one");

    let document = Document::open(path)?;

    let out_dir = Path::new("out_images");
    fs::create_dir_all(out_dir)?;

    for (index, image) in document.get_child_nodes::<Image>().iter().enumerate() {
        let name = image
            .file_name()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| format!("image_{}.png", index + 1));
        let bytes = image.bytes();
        fs::write(out_dir.join(&name), &bytes)?;
        println!("wrote {name} ({} bytes)", bytes.len());
    }
    Ok(())
}
