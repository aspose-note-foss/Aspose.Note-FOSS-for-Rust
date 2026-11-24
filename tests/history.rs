use std::collections::HashSet;
use std::path::PathBuf;

use aspose_note::internal::onestore::parser::{parse_onestore_file, OneStoreSource};
use aspose_note::{Document, LoadOptions, Outline, Page, RichText, Table, TableCell, TableRow};

fn fixture(name: &str) -> PathBuf {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("testfiles");
    path.push(name);
    path
}

#[test]
fn parser_keeps_default_and_history_roots_separate() {
    let parsed =
        parse_onestore_file(OneStoreSource::Path(fixture("SimpleHistory.one").as_path())).unwrap();
    let content_space = &parsed.object_spaces[1];

    let default_root = content_space.get_latest_root(1, None).expect("default root");
    assert_eq!(content_space.objects[&default_root].jcid_name, "PageManifestNode");

    let context_root_kinds: HashSet<String> = content_space
        .revisions
        .iter()
        .filter_map(|revision| {
            revision.context_id.as_ref()?;
            let root = revision.root_roles.get(&1)?;
            revision.objects.get(root).map(|obj| obj.jcid_name.clone())
        })
        .collect();
    assert!(context_root_kinds.contains("VersionHistoryContent"));
}

#[test]
fn parser_materializes_incremental_current_roots() {
    for name in ["SimpleTable.one", "TagSizes.one", "3ImagesWithDifferentAlignment.one"] {
        let parsed = parse_onestore_file(OneStoreSource::Path(fixture(name).as_path())).unwrap();
        let content_space = parsed
            .object_spaces
            .iter()
            .max_by_key(|space| space.revisions.len())
            .unwrap();

        let default_root = content_space.get_latest_root(1, None).expect("default root");
        assert!(content_space.objects.contains_key(&default_root), "{name}");
        assert_eq!(
            content_space.objects[&default_root].jcid_name, "PageManifestNode",
            "{name}"
        );
    }
}

fn history_options() -> LoadOptions {
    LoadOptions {
        load_history: true,
        ..Default::default()
    }
}

/// The last non-empty, non-metadata rich-text run on a page. Mirrors the
/// Python `_page_body_text` test helper (ignoring the shared date/time runs).
fn page_body_text(page: &Page) -> String {
    let ignored = ["2 февраля 2021 г.", "16:34", "19:01"];
    let mut body: Vec<String> = Vec::new();
    for rich_text in page.get_child_nodes::<RichText>() {
        let text = rich_text.text();
        if !text.is_empty() && !ignored.contains(&text.as_str()) {
            body.push(text);
        }
    }
    body.last().cloned().unwrap_or_default()
}

fn non_empty_outline_texts(page: &Page) -> Vec<String> {
    let mut result = Vec::new();
    for outline in page.get_child_nodes::<Outline>() {
        let texts: Vec<String> = outline
            .get_child_nodes::<RichText>()
            .iter()
            .map(|rich_text| rich_text.text())
            .filter(|text| !text.is_empty())
            .collect();
        if let Some(last) = texts.last() {
            result.push(last.clone());
        }
    }
    result
}

fn table_grid(page: &Page) -> Vec<Vec<String>> {
    let tables = page.get_child_nodes::<Table>();
    let table = match tables.first() {
        Some(table) => table,
        None => return Vec::new(),
    };
    let mut grid = Vec::new();
    for row in table.get_child_nodes::<TableRow>() {
        let mut values = Vec::new();
        for cell in row.get_child_nodes::<TableCell>() {
            let texts: Vec<String> = cell
                .get_child_nodes::<RichText>()
                .iter()
                .map(|rich_text| rich_text.text())
                .filter(|text| !text.is_empty())
                .collect();
            values.push(texts.last().cloned().unwrap_or_default());
        }
        grid.push(values);
    }
    grid
}

fn as_str_vec(values: &[String]) -> Vec<&str> {
    values.iter().map(String::as_str).collect()
}

#[test]
fn get_page_history_returns_all_revisions_in_order() {
    let doc =
        Document::open_with_options(fixture("SimpleHistory.one"), &history_options()).unwrap();
    let page = doc.get_child_nodes::<Page>().remove(0);
    let history = doc.get_page_history(&page);

    assert_eq!(page_body_text(&history.current()), "Third text");
    let texts: Vec<String> = history.iter().map(|item| page_body_text(&item)).collect();
    assert_eq!(as_str_vec(&texts), ["", "First text", "Second text"]);
}

#[test]
fn incremental_history_reconstructs_simple_table_versions() {
    let doc = Document::open_with_options(fixture("SimpleTable.one"), &history_options()).unwrap();
    let page = doc.get_child_nodes::<Page>().remove(0);
    let history = doc.get_page_history(&page);
    let texts: Vec<String> = history.iter().map(|item| page_body_text(&item)).collect();

    assert_eq!(page_body_text(&page), "0");
    assert_eq!(page_body_text(&history.current()), "0");
    assert_eq!(as_str_vec(&texts), ["", "fdf"]);
}

#[test]
fn simple_table_published_history_matches_ui_structure() {
    let doc = Document::open_with_options(fixture("SimpleTable.one"), &history_options()).unwrap();
    let current_page = doc.get_child_nodes::<Page>().remove(0);
    let history = doc.get_page_history(&current_page);

    assert_eq!(history.count(), 2);
    assert_eq!(history.current(), current_page);

    let grid = table_grid(&current_page);
    let grid_ref: Vec<Vec<&str>> = grid.iter().map(|row| as_str_vec(row)).collect();
    assert_eq!(
        grid_ref,
        vec![
            vec!["1", "2", "3"],
            vec!["6", "5", "4"],
            vec!["7", "8", "9"],
            vec!["b", "a", "0"],
        ]
    );

    let previous_page = history.get(1);
    assert_eq!(page_body_text(&previous_page), "fdf");
    assert_eq!(as_str_vec(&non_empty_outline_texts(&previous_page)), ["▪", "fdf"]);

    let oldest_page = history.get(0);
    assert_eq!(page_body_text(&oldest_page), "");
    assert!(non_empty_outline_texts(&oldest_page).is_empty());
}

#[test]
fn incremental_history_reconstructs_image_alignment_versions() {
    let doc = Document::open_with_options(
        fixture("3ImagesWithDifferentAlignment.one"),
        &history_options(),
    )
    .unwrap();
    let page = doc.get_child_nodes::<Page>().remove(0);
    let history = doc.get_page_history(&page);
    let texts: Vec<String> = history.iter().map(|item| page_body_text(&item)).collect();

    assert_eq!(
        page_body_text(&page),
        "Image in the outline with left alignment"
    );
    assert_eq!(
        page_body_text(&history.current()),
        "Image in the outline with left alignment"
    );

    let texts_str = as_str_vec(&texts);
    assert!(texts_str.len() >= 3);
    assert_eq!(texts_str[..3].to_vec(), vec!["", "fdf", "0"]);
    assert!(texts_str[3..].iter().all(|&text| text == "tt"));
}
