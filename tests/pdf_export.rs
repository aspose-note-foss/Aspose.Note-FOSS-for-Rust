use std::path::PathBuf;

use aspose_note::saving::pdf_writer::{build_pdf_manifest, write_pdf, PdfManifest};
use aspose_note::saving::PdfSaveOptions;
use aspose_note::{Document, SaveFormat};

fn fixture(name: &str) -> PathBuf {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("testfiles");
    path.push(name);
    path
}

fn manifest(fixture_name: &str) -> PdfManifest {
    let doc = Document::open(fixture(fixture_name)).unwrap();
    build_pdf_manifest(&doc, &PdfSaveOptions::new())
}

struct GoldenPage {
    text: &'static str,
    links: &'static [&'static str],
    image_count: usize,
}

struct Golden {
    fixture: &'static str,
    pages: &'static [GoldenPage],
}

/// Expected semantic manifests. These values match the Python/ReportLab golden
/// manifests (`tests/goldens/pdf/*.manifest.json`) 1:1 — the independent Rust
/// writer reproduces the same page text, links, image counts, and page counts.
const GOLDENS: &[Golden] = &[
    Golden {
        fixture: "SimpleTable.one",
        pages: &[GoldenPage {
            text: "1\n2\n3\n6\n5\n4\n7\n8\n9\nb\na\n0",
            links: &[],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "AttachedFileWithTag.one",
        pages: &[GoldenPage {
            text: "tyty\n10 апреля 2015 г.\n19:01\nTestOneNoteSaveAsTiffByFormat.tiff",
            links: &[],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "OnePageWithFile.one",
        pages: &[GoldenPage {
            text: "tyty\n10 апреля 2015 г.\n19:01\nTestOneNoteSaveAsTiffByFormat.tiff",
            links: &[],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "FormattedRichText.one",
        pages: &[GoldenPage {
            text: "One\nhyperlink\n14 апреля 2015 г.\n13:12\nThis\nis\nhyperlink\n.\nThis\ntext\nis\nnot\na\nhyperlink\n.",
            links: &["https://www.google.com"],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "ImageWithTag.one",
        pages: &[GoldenPage {
            text: "tyty\n10 апреля 2015 г.\n19:01",
            links: &[],
            image_count: 1,
        }],
    },
    Golden {
        fixture: "3ImagesWithDifferentAlignment.one",
        pages: &[GoldenPage {
            text: "Image in the outline with right alignment\nImage in the outline with center alignment\nImage in the outline with left alignment",
            links: &[],
            image_count: 1,
        }],
    },
    Golden {
        fixture: "SimpleImageFromSeparateFile.one",
        pages: &[GoldenPage {
            text: "",
            links: &[],
            image_count: 1,
        }],
    },
    Golden {
        fixture: "SimpleHistory.one",
        pages: &[GoldenPage {
            text: "2 февраля 2021 г.\n16:34\nThird text",
            links: &[],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "TagSizes.one",
        pages: &[GoldenPage {
            text: "Tag Sizes\n14 апреля 2015 г.\n13:12\n66\n(6-9)\n10\n(10-17)\n18\n(18-23)\n24\n(24-…)",
            links: &[],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "NumberedListWithTags.one",
        pages: &[GoldenPage {
            text: "Tag Sizes\n14 апреля 2015 г.\n13:12\n1.\n66\n(6-9)\n2.\n10\n(10-17)\n3.\n18\n(18-23)\n4.\n24\n(242-…)\n1.\nFirst\na.\nFirst-first\nb.\nFirst-second\ni.\nFirst-second-first\nii.\nFirst-second-second\nc.\nFirst-third\n2.\nSecond",
            links: &[],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "TableWithTag.one",
        pages: &[GoldenPage {
            text: "tyty\n10 апреля 2015 г.\n19:01\nStar\n1.\nNo tag\n1.\nNo tag\n2.\nNo tag\na.\nStart\nb.\nRect-Star-Quest",
            links: &[],
            image_count: 0,
        }],
    },
    Golden {
        fixture: "Issue1Subpages.one",
        pages: &[
            GoldenPage {
                text: "Page1\nDienstag, 20. Januar 2026\n15:50\nContent1",
                links: &[],
                image_count: 0,
            },
            GoldenPage {
                text: "Subpage2\nDienstag, 20. Januar 2026\n15:50\nContent2",
                links: &[],
                image_count: 0,
            },
        ],
    },
];

#[test]
fn pdf_manifests_match_golden() {
    for golden in GOLDENS {
        let actual = manifest(golden.fixture);
        assert_eq!(
            actual.page_count,
            golden.pages.len(),
            "page_count for {}",
            golden.fixture
        );
        for (page, expected) in actual.pages.iter().zip(golden.pages) {
            assert_eq!(page.text, expected.text, "text {} page {}", golden.fixture, page.index);
            let links: Vec<&str> = page.links.iter().map(String::as_str).collect();
            assert_eq!(links, expected.links, "links {} page {}", golden.fixture, page.index);
            assert_eq!(
                page.image_count, expected.image_count,
                "image_count {} page {}",
                golden.fixture, page.index
            );
        }
    }
}

#[test]
fn save_to_writer_produces_valid_pdf() {
    let doc = Document::open(fixture("SimpleTable.one")).unwrap();
    let mut buffer = Vec::new();
    doc.save_to_writer(&mut buffer, SaveFormat::Pdf).unwrap();
    assert!(buffer.starts_with(b"%PDF"));
    assert!(buffer.ends_with(b"%%EOF\n"));
}

#[test]
fn save_infers_pdf_format_from_extension() {
    let doc = Document::open(fixture("SimpleTable.one")).unwrap();
    let out = std::env::temp_dir().join("aspose_note_pdf_export_infer.pdf");
    doc.save_to_path(&out, None).unwrap();
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF"));
    let _ = std::fs::remove_file(&out);
}

#[test]
fn numbered_list_markers_present() {
    let manifest = manifest("NumberedListWithTags.one");
    let text = &manifest.pages[0].text;
    for marker in ["1.", "2.", "a.", "b.", "c.", "i.", "ii."] {
        assert!(text.contains(marker), "missing list marker {marker:?}");
    }
}

#[test]
fn attachment_exports_filename_only() {
    let manifest = manifest("AttachedFileWithTag.one");
    let text = &manifest.pages[0].text;
    assert!(text.contains("TestOneNoteSaveAsTiffByFormat.tiff"));
    assert!(!text.contains("[Attachment]"));
    assert!(!text.contains("Важно"));
}

#[test]
fn hyperlink_becomes_link_and_strips_field_code() {
    let manifest = manifest("FormattedRichText.one");
    let page = &manifest.pages[0];
    assert_eq!(page.links, vec!["https://www.google.com".to_string()]);
    assert!(!page.text.contains("HYPERLINK"));
    assert!(!page.text.contains('\u{fddf}'));
}

#[test]
fn page_range_options_select_subpages() {
    let doc = Document::open(fixture("Issue1Subpages.one")).unwrap();
    assert_eq!(build_pdf_manifest(&doc, &PdfSaveOptions::new()).page_count, 2);

    let mut skip_first = PdfSaveOptions::new();
    skip_first.set_page_index(1);
    let sub = build_pdf_manifest(&doc, &skip_first);
    assert_eq!(sub.page_count, 1);
    assert!(sub.pages[0].text.starts_with("Subpage2"));

    let mut only_first = PdfSaveOptions::new();
    only_first.set_page_count(Some(1));
    let first = build_pdf_manifest(&doc, &only_first);
    assert_eq!(first.page_count, 1);
    assert!(first.pages[0].text.starts_with("Page1"));
}

#[test]
fn page_with_subpage_emits_two_pdf_pages() {
    let doc = Document::open(fixture("Issue1Subpages.one")).unwrap();
    let bytes = write_pdf(&doc, &PdfSaveOptions::new());
    let page_objects = bytes
        .windows("/Type /Page /Parent".len())
        .filter(|window| window == b"/Type /Page /Parent")
        .count();
    assert_eq!(page_objects, 2);
}

#[test]
fn pdf_options_roundtrip_defaults_and_setters() {
    let defaults = PdfSaveOptions::new();
    assert_eq!(defaults.save_format(), SaveFormat::Pdf);
    assert_eq!(defaults.page_index(), 0);
    assert_eq!(defaults.page_count(), None);

    let mut options = PdfSaveOptions::new();
    options.set_page_index(2);
    options.set_page_count(Some(3));
    options.set_fonts_subsystem(Some("fonts".to_string()));
    assert_eq!(options.page_index(), 2);
    assert_eq!(options.page_count(), Some(3));
    assert_eq!(options.fonts_subsystem(), Some("fonts".to_string()));
}
