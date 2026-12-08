# Aspose.Note for Rust — Implementation Plan & Roadmap

This document is the living implementation plan for porting
[`aspose-note-for-python`](../aspose-note-for-python) (`aspose-note-foss`, v26.9.0) to Rust as the
crate **`aspose-note-foss`** (import name `aspose_note`). It records the **completed Stages 1–5** (all
stages).

> Goal: same module structure, same public API surface, and the same test set as the Python
> package — expressed idiomatically in Rust. Delivered incrementally.

---

## 1. Architecture (locked decisions)

| Decision | Choice |
|---|---|
| API naming | Idiomatic Rust `snake_case`, 1:1 with the Python/.NET surface (`GetChildNodes` → `get_child_nodes::<T>()`, `Page.Title` → `page.title()`, …). |
| DOM representation | Reference-counted tree: `Rc<RefCell<NodeInner>>` with a `NodeData` enum and thin typed handles (`Page`, `RichText`, …). Preserves parent links, node identity (`Node::ptr_eq`), and in-place mutation. |
| Errors | `Result<_, AsposeNoteError>`; the enum plays the role of the Python base exception, with one variant per Python subclass. |
| Dependencies | **Zero** external crates — GUID formatting, UTF-16LE, and Windows-1252 decoding are hand-rolled on `std`. |
| Crate / lib name | package `aspose-note-foss`, `[lib] name = "aspose_note"`. |

### Module map (mirrors Python 1:1)

```
src/lib.rs                         ↔ aspose/note/__init__.py      (public facade / re-exports)
src/enums.rs                       ↔ enums.py
src/error.rs                       ↔ exceptions.py
src/model.rs                       ↔ model.py                     (DOM, Document, visitor, save dispatch)
src/saving/{mod,options}.rs        ↔ saving/{__init__,options}.py
src/saving/pdf_writer.rs           ↔ saving/pdf_writer.py         (zero-dep PDF writer)
src/internal/onestore/parser.rs    ↔ _internal/onestore/parser.py
src/internal/ms_one/loader.rs      ↔ _internal/ms_one/loader.py
src/internal/ms_one/entities.rs    ↔ _internal/ms_one/entities/
testfiles/                         ↔ testfiles/                   (12 .one fixtures, copied)
tests/                             ↔ tests/                       (ported integration tests)
```

---

## 2. Stage 1 — Open files & read-only DOM — ✅ COMPLETE

Everything required to open the OneNote files in `testfiles/` and expose the full read-only DOM and
traversal/query API.

### Delivered

- **OneStore parser** (`internal/onestore/parser.rs`): header validation (≥1024 bytes, section
  file-type GUID), root FileNodeList, object-space manifests, revision manifests, object groups,
  global-ID tables, the file-data store, property-set decoding for all value types (`0x2`–`0x11`),
  revision-chain resolution, and "latest root" materialization. Includes the best-effort truncation
  guards (zero-padded GUIDs, clamped property counts, stop-on-short-read).
- **MS-ONE loader** (`internal/ms_one/loader.rs`): section/content-space selection, current-revision
  snapshotting, logical-tree build, and builders for Page / Title / Outline / OutlineElement /
  RichText / Image / AttachedFile / Table / Row / Cell / NumberList / NoteTag. Text decoding
  (UTF-16LE + UTF-8/Windows-1252 fallback), per-run `TextRunFormatting` + `TextRunIndex` boundaries
  (handles both inline sets **and** object-reference arrays), timestamp conversions, page ordering,
  and synthetic-title fallback.
- **DOM & public API** (`model.rs`): `Rc<RefCell>` node tree; typed handles with getters/builders;
  `Document::open` / `from_reader` (+ `*_with_options`); `get_child_nodes::<T>()`; `DocumentVisitor`;
  `Page::deep_clone`; `PageHistory` (current-only); `LoadOptions` (password → `IncorrectPassword`);
  `License` / `Metered` no-ops; `DateTime`; `save_*` returning `UnsupportedSaveFormat` for now.
- **Save options** (`saving/options.rs`): `SaveOptions` base + `PdfSaveOptions`.
- **Fixtures**: all 12 `.one` files copied to `testfiles/`.

### Test coverage — 82 tests passing, `cargo clippy` clean

| Python test module | Rust location | Status |
|---|---|---|
| `test_imports_smoke` | `tests/imports_smoke.rs` | ✅ ported |
| `test_aspose_note_dom_document` | `tests/dom_document.rs` | ✅ ported |
| `test_aspose_note_dom_content` | `tests/dom_content.rs` | ✅ ported |
| `test_aspose_note_exceptions_and_stubs` | `tests/exceptions_stubs.rs` | ✅ ported |
| `test_aspose_note_richtext_formatting` | `tests/richtext_formatting.rs` | ✅ ported (+ Stage 3 fidelity) |
| `test_aspose_note_tags` | `tests/tags.rs` | ✅ ported (+ Stage 3 fidelity) |
| `test_aspose_note_parser_truncation` | unit tests in `parser.rs` | ✅ ported |
| `test_aspose_note_text_decoding` | unit tests in `loader.rs` | ✅ ported |
| `test_aspose_note_history` | `tests/history.rs` | ✅ ported (Stage 2) |
| `test_aspose_note_compat_smoke` | `dom_document.rs` + `imports_smoke.rs` | ✅ ported (incl. `Save(..Pdf)`) |
| `test_aspose_note_save_options` | `tests/pdf_export.rs` | ✅ ported (Stage 4) |
| `test_aspose_note_pdf_goldens` | `tests/pdf_export.rs` | ✅ ported (Stage 4) |

Validated against Python reference values, e.g. the SimpleTable grid
`[["1","2","3"],["6","5","4"],["7","8","9"],["b","a","0"]]`, subpage titles/levels
`["Page1","Subpage2"]` / `[1,2]`, 3-image alignment `[Right,Center,Left]`, and FormattedRichText
run styles (`This`→highlight 65535, `text`→bold, `is `→highlight 16776960, `not`→italic,
`hyperlink`→underline).

### Build/test notes

- Cargo/rustc 1.92 live in `%USERPROFILE%\.cargo\bin` (not on `PATH`).
- Linking the test binaries needs the MSVC environment; run `cargo test` after
  `call "...\VC\Auxiliary\Build\vcvars64.bat"` (VS 2022). `cargo build` (rlib) works without it.

---

## 3. Stage 2 — Page history (`LoadOptions.load_history`) — ✅ COMPLETE

Full multi-revision page history is reconstructed when `LoadOptions { load_history: true }` is set,
matching the Python `_Builder` history logic.

### Delivered

- Ported `_published_page_revision_indices`, `_build_page_histories`,
  `_revision_last_modified_timestamp`, `_page_identity_keys_from_objects`, `_page_text_signature`,
  and `_build_page_pairs_for_revision` into `internal/ms_one/loader.rs`. The Python `_run_in_space`
  snapshot-restore pattern is expressed via explicit `space_index` / `revision_index` / `objects`
  threading rather than mutable `self` state.
- `Builder::build` now returns real `page_histories` — ordered prior versions sorted by
  last-modified timestamp (then revision index), deduped by text signature, with the current page as
  the final entry — instead of the current-only placeholder; `include_page_history` gates it.
- `Document::from_loaded` maps each history list to a `PageHistory`, so `get_page_history(page)`
  returns `Current` plus the ordered prior versions (existing wiring, now fed real data).
- **Ported the deferred `history` tests**: `get_page_history_returns_all_revisions_in_order`
  (`SimpleHistory` → `["", "First text", "Second text"]`, current "Third text"),
  `incremental_history_reconstructs_simple_table_versions` (`["", "fdf"]`, current "0"),
  `simple_table_published_history_matches_ui_structure` (2 prior versions, UI-matching grid/outlines),
  and `incremental_history_reconstructs_image_alignment_versions`.

---

## 4. Stage 3 — Tag & rich-text fidelity hardening — ✅ COMPLETE

Verified that tag extraction and rich-text decoding match the Python reference 1:1, and locked the
behaviour down with targeted tests whose expected values were generated from the reference package
(`aspose-note-foss`, v26.9.0) running on the same fixtures.

### Delivered

- Confirmed tag parity: `collect_tags` / `tag_from_state` / `tag_from_record` / `unique_tags`
  reproduce the Python label/icon/status/colors/created-completed extraction across shared
  definitions and `NoteTagStates`, including the first-seen dedup order.
- Confirmed rich-text parity: `build_richtext` / `decode_run_boundaries` / `text_style` /
  `paragraph_style` / alignment / hyperlink decoding match, including per-run language, font metrics,
  and `IsHyperlink` field-code detection.
- **Added targeted fidelity tests** (no Stage 1 duplication):
  - `tests/tags.rs`: `tag_icons_status_and_colors_match_reference` (NumberedListWithTags
    `First-third` → ordered icons `[12, 121, 118, 15, 3, 13]`, all `Open`, no colors/times) and
    `image_and_attachment_tags_expose_icons_and_status` (ImageWithTag / AttachedFileWithTag).
  - `tests/richtext_formatting.rs`: `formatted_richtext_runs_expose_language_and_font_metrics`
    (language `1033`, exact half-point font sizes and BGR colors) and
    `formatted_richtext_marks_hyperlink_runs` (HYPERLINK field-code run flagged, plain word not).

---

## 5. Stage 4 — PDF export — ✅ COMPLETE

`Document::save*` now produces PDF for `SaveFormat::Pdf` via a hand-rolled, **zero-dependency** PDF
writer. Golden parity is resolved with **option (b)** — the Rust writer owns the manifest schema —
and in practice the Rust semantic manifests match the Python/ReportLab goldens 1:1.

### Delivered

- **`saving/pdf_writer.rs`** (`write_pdf`): a dependency-free PDF generator on `std` only — objects,
  xref, content streams, the standard Helvetica font family (WinAnsi; non-WinAnsi glyphs such as
  Cyrillic are drawn as `?` while the manifest keeps the true text), JPEG `DCTDecode` and RGB-PNG
  `FlateDecode`-with-PNG-predictor image XObjects, and `/URI` link annotations. The layout mirrors the
  Python traversal: title/date/time, outline runs with list markers (numeric/alpha/roman nesting via
  `_resolve_list_marker_text`), top-level rich text, tables (row-major cells), images, attachment
  filenames, hyperlink field-codes → links, and subpages as separate PDF pages.
- **`Document::save_to_path` / `save_with_options` / `save_to_writer` / `save_to_writer_with_options`**
  render real PDFs; `PdfSaveOptions` page range (`PageIndex` / `PageCount`) and page settings are honored.
- **`build_pdf_manifest`** produces the semantic manifest (page count + per-page text, links, image
  count) from the same layout pass.
- **Golden & behavioral tests** (`tests/pdf_export.rs`): `pdf_manifests_match_golden` reproduces the
  Python semantic goldens for all 12 fixtures; plus list-marker, attachment-filename, hyperlink,
  page-range, two-page subpage, `%PDF` validity, and options round-trip tests. Externally validated
  with `pypdf` (all 12 parse; page/image counts correct; Latin text extracts).

### Follow-ups (optional)

- Embed a Unicode (TrueType) font to render non-WinAnsi text (e.g. Cyrillic) instead of `?`.
- Richer visual fidelity (true coordinates/fonts/tag icons) is not required by the semantic manifest.

---

## 6. Stage 5 — Examples, CI, docs — ✅ COMPLETE

### Delivered

- **`examples/`** — runnable Cargo examples ported from the Python ones:
  `extract_text` (print a page's rich text), `save_images` (write embedded images to `out_images/`),
  and `export_pdf` (save a document to `out.pdf`). Run with e.g. `cargo run --example extract_text`.
- **CI** — `.github/workflows/ci.yml`: a build/test/clippy matrix on `ubuntu-latest` **and**
  `windows-latest` (the crate is dependency-free, so Linux needs no MSVC; Windows runners provide the
  MSVC linker), with `RUSTFLAGS=-D warnings` and `clippy --all-targets -- -D warnings` as gates. A
  separate advisory `rustfmt` job runs `cargo fmt --all -- --check` with `continue-on-error` — the
  crate is hand-formatted and intentionally not rustfmt-clean, so this surfaces suggestions without
  blocking.
- **Docs & metadata** — crate-level rustdoc now points at PDF export and the examples; `Cargo.toml`
  carries `authors`, `documentation`, `description`, `license`, `keywords`, `categories`, and
  `repository`; example outputs are git-ignored.

---

## 7. Risks / open questions

- **PDF goldens** — *resolved (Stage 4)*: the Rust writer owns the manifest schema (option b), and in
  practice its semantic manifests (text/links/image_count/page_count) match the Python/ReportLab
  goldens 1:1 for all 12 fixtures. The ReportLab `layout_ops` operator stream is intentionally not
  reproduced (it is not part of the semantic comparison).
- **DOM identity**: Python `is`/`==` semantics map to `Node::ptr_eq` / handle `PartialEq` in Rust;
  keep this in mind when porting identity-based history assertions.
- **Snapshot cost**: object-map snapshots are cloned and cached; fine for the small fixtures, revisit
  only if large notebooks become a target.
