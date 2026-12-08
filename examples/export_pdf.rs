//! Export a OneNote document to PDF.
//!
//! Run with: `cargo run --example export_pdf`

use std::path::Path;

use aspose_note::{Document, SaveFormat};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testfiles")
        .join("SimpleTable.one");

    let document = Document::open(path)?;
    document.save_to_path("out.pdf", Some(SaveFormat::Pdf))?;
    println!("wrote out.pdf");
    Ok(())
}
