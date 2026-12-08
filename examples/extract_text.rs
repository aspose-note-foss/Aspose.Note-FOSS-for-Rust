//! Extract and print the rich-text content of a OneNote page.
//!
//! Run with: `cargo run --example extract_text`

use std::path::Path;

use aspose_note::{Document, RichText};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("testfiles")
        .join("FormattedRichText.one");

    let document = Document::open(path)?;
    for rich_text in document.get_child_nodes::<RichText>() {
        let text = rich_text.text();
        if !text.is_empty() {
            println!("{text}");
        }
    }
    Ok(())
}
