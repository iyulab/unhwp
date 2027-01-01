# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.30.1] - 2027-01-02

### Fixed

- **A box or a single row in a table cell is written in the cell.** As elsewhere it is written as text and not as a table, but it
  came after the whole table, so the cell was empty and nothing said which one the text was of. A nested table with rows and
  columns still follows the one that holds it.
- **An empty line in a cell no longer cuts an HTML table short.** In Markdown a blank line ends a block of HTML, so the rest of the
  table was read as text.

## [0.30.0] - 2027-01-01

### Added

- **What a form's cells say without words is in the JSON**: `background_color` of a table cell, which was always `null`, and a new
  `has_diagonal` for one with a line drawn from corner to corner. Forms shade the cells that are not for the applicant and strike
  through those to be left empty. Both are read from HWP 5 and HWPX. `TableCell` has a new public field, so code that builds one
  field by field has to give it.

### Fixed

- **Characters past U+FFFF are no longer lost from HWP 5 documents**: the boxed numbers of Hancom's own fonts (U+F02B1 and on),
  rarer Chinese characters and emoji went without a trace. Half of such a character alone, which only a damaged file has, now comes
  out as U+FFFD.

## [0.29.1] - 2026-12-30

### Fixed

- **The commands say when a document's text could not be read.** Of a distribution document, whose body is encrypted, they
  wrote the notice the file holds in its place and nothing told it from the document. A line on standard error now does; the
  exit code is still 0, and `convert --quiet` leaves the line out. `Document::omissions()` has it for a program.

## [0.29.0] - 2026-12-28

### Added

- **What the output leaves out, in one list**: `Document::omissions()`, `unhwp_omissions` in C, `omissions` in Python, `GetOmissions()` in C#
  and `omissions()` in JavaScript. An entry says why (`damaged`, `protected`: the encrypted body of a distribution document), how much, whether it was `lost` -- the document
  shows it and it could not be read -- and which option decides it. `unpdf`, `undoc` and `unhwp` report it in one shape.
- **Parsing options from C, Python and C#.** A document with one unreadable section could only fail there; `error_mode: lenient` reads the
  rest and `omissions` says what is gone. `unhwp_parse_file_with_options` and `unhwp_parse_bytes_with_options` take the options as JSON,
  Python's `parse` and `parse_bytes` a `ParseOptions` in `parse_options`, C#'s `ParseFile` and `ParseBytes` a `ParseOptions`. The default stays strict.

### Fixed

- **The memos of an HWP 5.0 document are comments.** What they say was written as paragraphs at the end of the body. A memo is
  now after the text it is about, in whichever section that is, with its author, as in HWPX: `[^1-2]: Comment by ...: ...`,
  and `--no-comments` leaves it out of the Markdown. One that no text is marked with is kept at the end of the document.
- **A memo's replies come after it.** In an HWPX document they came before it, as their fields end first.

## [0.28.0] - 2026-12-26

### Added

- **Page headers and footers.** A section's `header` and `footer` hold their paragraphs, for HWP 5.0 and HWPX; in the JSON
  they were always `null`. Markdown writes them (`> *Header: ...*` before the section, `> *Footer: ...*` after it) when
  asked: `RenderOptions::include_headers_footers` (`include_headers_footers` in Python and the options JSON,
  `IncludeHeadersFooters` in C#), `--include-headers-footers` on the command line.
- **The memos of an HWPX document.** A memo on the text was left out without a word. It is an `InlineContent::Comment` with
  its author, after the text it is about; Markdown and plain text write it as a footnote,
  `[^1-2]: Comment by ...: ...`. `RenderOptions::include_comments` (`IncludeComments` in C#), on by default, and
  `--no-comments` on the command line leave them out of the Markdown. A hidden comment, of HWP 5.0 and HWPX, is one too;
  HWP 5.0 had its paragraphs in the body, and HWPX left it out.

### Changed

- **The page headers and footers of an HWP 5.0 file are no longer in the body text.** They were read as paragraphs of the
  body, in the middle of the paragraph that held them. An HWPX file's never were. Nor is the text of an HWP 5.0 file's
  master pages, which is drawn behind every page; it is left out, as an HWPX file's is.

### Fixed

- **Plain text has the footnotes**, as references with their text after the section; they were left out, as they were from a
  merged table written as HTML. An empty table cell no longer writes an empty line, and the command line's text output has
  the tables nested in a cell, as the library's has.
- **A footnote's text is not divided where its formatting changes.** Two runs of one word were written with a space
  between them.
- **A document gives the same JSON every time.** The styles came out in a different order on each run. In the Rust API the
  maps of `StyleRegistry` are now `BTreeMap`.
- **The footnotes and endnotes of an HWP 5.0 file are notes.** A note's paragraphs were read as paragraphs of the body; it
  is now where the text references it (`[^1-1]`), with its text after the section, as in HWPX.
- **A numbering level that was passed over is counted.** A fourth-level paragraph right under `4.` is `4.1.1.1.`, and the
  next third-level paragraph is `4.1.2.`; it was given `4.1.1.` again, and everything numbered under it followed.
- **A bullet taken from a symbol font is written as the character it shows** (`●`, `■`, `•`, `✔`, ...). HWP and HWPX store
  such a bullet as the font's own code in the Private Use Area, which showed as nothing or as a box. One with no
  counterpart is `•`, and a soft hyphen used as a bullet is `-`.

## [0.27.0] - 2026-12-24

### Added

- **Linux on arm64 and Windows on arm64.** The NuGet and PyPI packages carry native libraries for `linux-arm64`,
  `linux-musl-arm64` and `win-arm64` -- the first is what a container on an Apple Silicon machine runs, where loading
  the library failed -- and each release has a command-line binary and a C-ABI library for them. The Linux (glibc)
  library asks for glibc 2.35, as the x64 one does.
- **`cargo binstall unhwp-cli` installs the release binary** instead of building from source: the package says where
  each platform's archive is.

### Changed

- **`unparser-shared` 0.13.** The errors that name the path they failed on come from its `fs_path`
  module instead of a copy here; the messages are the same. A build no longer links two
  versions of `pulldown-cmark-to-cmark`.

### Fixed

- **Outline headings are at their own level, the first level included.** HWP and HWPX store the outline level counted
  from 0, and it was read as counted from 1: a paragraph of 개요 1 was no heading, 개요 2 came out as `#`. 개요 1 to 6
  are now `#` to `######`; the levels below are written as text, as HWP files had them.
- **The first outline paragraph of a section has its number.** The section's outline numbering is defined inside its
  first paragraph, which was read before the definition; where that paragraph is itself in the outline it had no
  number, and every one after it was one short.
- **A paragraph taken out of the outline is no heading.** A paragraph whose style is an outline style but whose own
  shape has no head was a heading by its style.

## [0.26.0] - 2026-12-15

### Added

- **`unhwp <file> -o <dir>` works.** Without a subcommand the output directory was taken only as
  the second argument, and `-o` -- which `convert` takes -- was refused as an unexpected argument. It
  is now accepted there too; giving both is an error.
- **`unhwp_is_distribution` tells a distribution document (배포용 문서) from an ordinary one.**
  Such a document keeps its body encrypted in `ViewText`, and its text and Markdown are the notice in
  `BodyText` that it needs a newer viewer. The flag was already read from the file header, but no
  binding could see it: Python's `ParseResult.is_distribution` always returned `False`. It now comes
  from the document, C# gains `UnhwpDocument.IsDistribution`, and the WebAssembly package
  `isDistribution()`. (#10, @RionHwang0)

### Changed

- The native library, command-line tool and bindings link `serde_json` 1.0.157, outside the range of
  RUSTSEC-2026-0649, -0650 (a stack overflow parsing a `Value` from untrusted input) and -0659;
  `serde` 1.0.230 and `pin-project-lite` 0.2.19 replace releases that were yanked.
- HWP 5.0 files are opened with `cfb` 0.17, which refuses a DIFAT that lists one FAT sector more than
  once before reading it again; unhwp's own check of the list's length before opening is gone. Opening
  a file still takes memory in proportion to the file.

### Documentation

- The READMEs say what a distribution document (배포용 문서) gives: unhwp does not decrypt its body,
  the text is the notice the file carries in its place, and the flag tells the two apart. The
  error-handling examples no longer branch on `DistributionRestricted`, which no call raises, and the
  Python and .NET API references list `is_distribution` and `IsDistribution`.
- The README of each package, the crate documentation and the command-line help now carry the
  statement Hancom's published HWP format documents ask products developed from them to show.

### Fixed

- **Footnotes and endnotes in HWPX documents keep their text.** OWPML writes a note as a
  `hp:footNote` or `hp:endNote` control inside a run, its paragraphs in a paragraph list; the run
  skipped the control's content, and the control reader knew the notes only by shorter names, so a
  note's text appeared nowhere. It is now read where the note is referenced and rendered as a
  footnote. A note whose paragraph list held more than one paragraph, or a table, also
  kept only up to the end of its first paragraph.
- **An HWPX table whose caption holds a table is read whole.** Government press releases draw a
  colour key in a table's caption as small inline tables. The caption was not skipped, so the key's
  row joined the table and its closing `</hp:tbl>` ended the table early: the table came out empty and
  its real rows as loose paragraphs, one per line of each cell. The caption is now read as a paragraph
  list, as a picture's caption is: its text -- often the table's title -- comes before the table when
  the caption is set above or to the left of it, after it otherwise, and the tables in it stay its own.
  (#8, @RionHwang0)
- **HWPX text after a text box or a captioned drawing in the same run is kept.** A text box
  (`<hp:drawText>`) and a drawing's caption hold paragraphs with runs of their own; the first of
  their `</hp:run>` ended the run that anchors the drawing, so the rest of its text was lost and the
  box's text was glued into the sentence (`특성 고붙임 1 - 3 - 2`, then nothing). Their paragraphs
  are now read as paragraphs of their own, after the paragraph that anchors them (in a table cell,
  as paragraphs of the cell), as tables anchored in a paragraph already are.
  (#9, @RionHwang0)
- **HWPX text after a footnote, endnote, header, footer or hidden comment in the same run is
  kept.** Each holds a paragraph list with runs of its own, and the run that anchors it ended at the
  first of their `</hp:run>`: the rest of the run was lost, and the paragraph could end early. A run
  now ends at its own closing tag, whatever its objects hold; their text stays out of the run, as
  before.
- **A line break inside HWPX text was dropped, joining the lines** (`현황 및 특성2. C형간염 바로알기`).
  `<hp:lineBreak/>` is now a line break, as the binary format's line-break character already is, and
  a picture between two pieces of a run's text stays between them instead of going before the
  run's text.
- **A non-breaking or fixed-width space in HWPX text was dropped, joining the words around it**
  (`4,076명→8,192명`, `-선거운동`). `<hp:nbSpace/>` and `<hp:fwSpace/>` are now spaces, as the binary
  format's non-breaking and fixed-width spaces already are.
- **The pictures, tables and text boxes of an HWPX header or footer appeared in the body**, in the
  paragraph that anchors the header or footer (a page's logo in the middle of a heading, a
  footer's contact table after the last paragraph). The header's plain text was already left out;
  everything else in it now is too.

## [0.25.0] - 2026-12-05

### Added

- **`TableFallback::Repeat`: a Markdown table in which a merged cell's text fills every cell it
  spans.** With the default, a row under a vertical merge has an empty first cell, so a row read
  on its own -- a search hit, a chunk handed to a language model -- no longer says which group it
  belongs to. `Repeat` writes the merged text into each position the merge covers, across rows and
  columns. Available as `"repeat"` in the FFI options JSON and the Python binding,
  `TableFallback.Repeat` in the .NET binding, and `--table-mode repeat` on the command line.
  Tables without merged cells render as before. (#7, @RionHwang0)

### Fixed

- **Nested lists in Markdown were indented two spaces per level, which nests only under a bullet.**
  Under `1. ` an item's content starts at the fourth column, so a sub-item indented two spaces ended
  the numbered list and started a new one (CommonMark 0.31, 5.2). A sub-item is now indented to its
  parent item's content column -- three spaces under `1. `, two under `- ` -- and an item with no
  parent item before it is written at the margin instead of four spaces in, where it joined the
  paragraph above or became a code block.

## [0.24.2] - 2026-12-02

### Changed

- The command-line updater moves to `self_update` 1.3.4, which verifies release signatures with
  `ed25519-dalek` 3 and `curve25519-dalek` 5.1. The previous 4.1 release is in the range an advisory
  published on 2026-11-29 covers (RUSTSEC-2026-0620, an AVX-512 backend that a default build does not
  enable); the update path no longer links it.

### Fixed

- **A small file could make opening an HWP 5.0 document hold hundreds of times its size.** The header
  of a compound file lists the sectors of its allocation table, each once (MS-CFB 2.5); a file that
  repeated one thousands of times had that sector read once for every entry before it was refused --
  34 KB of input held 12 MB, and the ratio grows with the file. A list longer than the file is now
  refused before any of those sectors is read.

## [0.24.1] - 2026-11-28

### Fixed

- **Every package carries the notices of the crates it links.** The native libraries,
  command-line archives, Python wheel, NuGet package and npm package are built from Rust
  crates whose licences require their notices to travel with each copy; none carried them.
  `THIRD-PARTY-NOTICES` now lists every crate linked for the published targets with its
  licence text.

## [0.24.0] - 2026-11-10

### Changed

- **`Document::resources` is a `BTreeMap`, so the same document gives the same output on every run.**
  The resources were a `HashMap`, whose iteration order changes from one process to the next: the JSON of
  a document with images, the list of resource ids a binding reads and the order the CLI writes extracted
  files in varied from run to run, and two resources whose file names differ only in the extension
  (`image1.bmp`, `image1.png`) could swap which one an image reference resolved to. They are now ordered
  by id. A caller that names the map's type changes `HashMap<String, Resource>` to
  `BTreeMap<String, Resource>`; `get`, `insert`, `keys`, `values` and `iter` are unchanged.

- **Markdown cleanup uses `pulldown-cmark-to-cmark` 23.** The serializer is given the options the
  text was parsed with; table cells gain no escapes (release 23.0.0 wrote `0\.05` inside cells,
  23.0.1 does not).

### Fixed

- **A tie between font sizes no longer depends on the run.** The body font size of a document and the
  dominant font size of a paragraph -- which decide whether a paragraph is read as a heading -- were
  picked from a map by the largest weight; when two sizes weighed the same the one chosen was whichever
  the map handed out last, so the same file could be read with different headings on two runs. The
  smaller size is the body text, and a paragraph's dominant size is, of equal ones, the one it uses first.

- **A file that cannot be read says which file.** The error for an input that does not exist or cannot be opened
  named only the operating-system text ("No such file or directory"), so a caller handing in several paths could
  not tell which one failed. It now reads `I/O error: cannot read '<path>': <os text>`; the `io::ErrorKind` is kept,
  the original error stays reachable as its source, and the classification is still `ErrorKind::Io`.

- **The CLI names the file or folder it could not create or write.** An output folder that cannot be created, or a
  file that cannot be written, was reported with the operating-system text alone; it now says `cannot create output
  directory '<path>'` / `cannot write output file '<path>'`, so a command with both an input file and an output
  folder shows which one is at fault. Exit codes and successful output are unchanged.

## [0.23.1] - 2026-10-24

### Fixed

- **Ordinary HWPX text is no longer marked as struck through.** Hancom writes
  `<hh:strikeout shape="3D">` on the character properties of unstruck text, and the reader
  took every shape other than `NONE` as a strikeout, so whole paragraphs came out wrapped in
  `~~…~~`. Only the line shapes a strikeout offers (`SOLID` through `SLIM_THICK_SLIM`) strike
  the text now; `WAVE`, `DOUBLEWAVE`, the 3D kinds, a missing and an unknown shape do not --
  the mapping hwp2hwpx uses, and what the printed copies show.
- **HWP 5.0 superscripts, subscripts and strikeouts are read from the right bits.** The
  character shape reader took bits 11, 12 and 13 (shadow and emboss) as superscript,
  subscript and strikeout, so real scripts (`m²`, `Nm³`, `E_bo`, footnote marks) were lost
  and shadowed or embossed text was marked instead. They are bits 15, 16 and 18 (HWP 5.0
  table 35); a strikeout counts only with a line shape that strikes (kinds 0-10, the same
  rule as HWPX -- Hancom stores «strikeout on, 3D shape» on ordinary text). An underline of
  kind 2 (middle) is not an underline, and neither is an HWPX `<hh:underline>` of type `CENTER`
  or without a type (its default is `NONE`); `BOTTOM` and `TOP` are.

## [0.23.0] - 2026-10-20

### Fixed

- **A table nested in a table cell is a table, not text.** The HWP 5.0 reader folded every
  paragraph of a nested table into the cell that held it, so the nested table's rows and
  columns ran together as lines of one cell (`a<br>b<br>c...`); the HWPX reader dropped the
  nested table altogether. Both now keep it as `TableCell::nested_tables`, the shape the
  sibling parsers use. The Markdown renderer writes each nested table as a table of its own
  after the one that holds it (depth first), `Document::tables()` lists it right after its
  holder -- so `unhwp tables` writes it as its own CSV -- and `Document::plain_text()` reads
  its cells after the holder's. A table nested more than `MAX_TABLE_NESTING` (64) deep is read
  as paragraphs of its cell (HWP 5.0) or skipped (HWPX), so a hostile document cannot drive
  the recursion without bound.
- **A form-style table keeps its columns in Markdown.** A table whose cells were mostly empty
  (60% or more) was written as lines of `a | b` text with no header, no separator and no
  column positions, so a value could no longer be tied to the column it sat under. It is now
  written as a Markdown table like any other; a table whose every row is one full-width cell
  is still written as text blocks.

- **A numbered paragraph is written with its number.** A paragraph whose shape numbers it
  (HWP 5.0 paragraph shape head type "number", HWPX `hh:heading type="NUMBER"`) holds no
  number in its text -- the number is counted from the document's numbering definition -- so
  `1. Overview` was read as `Overview`, and a paragraph the shape marked as numbered was
  written with a literal `1. ` whatever its number. The readers now count the numbered
  paragraphs of a section in order (a paragraph takes the next number of its level and
  starts the levels below it over; a table cell counts in its place), write the head in
  front of the text in the definition's format and shape (`1.`, `가)`, `(1)`, `①`, `Ⅱ`, ...),
  and do the same for bullets and for outline paragraphs, which are counted by the
  section's outline numbering. A numbered paragraph with no text is counted and says
  nothing. Each section is counted on its own, so reading a document whole and reading it
  section by section give the same heads.
- **An HWP 5.0 paragraph read the wrong paragraph shape.** The paragraph shape is the 16-bit
  value at byte 8 of the paragraph header (the text length and the control mask come
  first); the reader took the first four bytes, the text length, so alignment, outline level
  and every other shape property came from an unrelated shape. The named style a paragraph
  uses is now looked up by its style, not taken for a shape. On a document with outline
  styles this changes which paragraphs are headings: lines of formulas and dates are no
  longer mistaken for headings, and numbered section titles are found.

- **A centred document title just under the stricter threshold is a heading again.** Centred
  text needs a font 1.5 times the body's to be inferred a heading, which keeps a centred
  signature block out. A document title set at 1.45 times the body's size (16 pt over 11 pt)
  fell under it. The paragraph that opens the document is now a heading when it is also the
  largest text in the document, centred or not; a signature at the end stays text.

- **An HWP 5.0 style named the wrong paragraph and character shape.** A style record holds
  its next style in one byte, and the reader took two, so the paragraph and character shape
  IDs after it were each read one byte off (shape 10 as 2816) for every style. The outline
  level a style such as a chapter or section title brings is now found, and more numbered
  section titles are headings.

### Changed

- `ParagraphStyle` gains `head`, the head kind, level and definition of a numbered, outlined
  or bulleted paragraph. The HWP 5.0 reader no longer sets `list_style` for a numbered
  paragraph: its head is in its text.
- `TableCell` gains a public `nested_tables` field (empty tables are omitted from JSON). Code
  that builds a `TableCell` with a struct literal must add it (`..Default::default()` does).

## [0.22.0] - 2026-10-15

### Fixed

- **An HWP 5.0 table no longer allocates the size it declares.** The table record states its
  row and column counts as two 16-bit numbers, and the reader built a grid of that size
  before placing the cells -- up to 65 535 x 65 535 slots for a table holding a handful of
  cells, and an empty row for every declared row. Cells are now read in position order, and
  the table has the rows its cells reach (a row covered only by a span from above stays).
  Rows below the last one any cell reaches are no longer emitted.
- **A declared cell span no longer sizes the rendered table.** An HWPX `cellSpan` takes a
  32-bit `colSpan`, an HWP 5.0 cell a 16-bit one, and the Markdown renderer laid its grid out
  as wide as the spans reach: one cell declaring billions of columns allocated that many. A
  span is now read the way HTML reads one -- past 1000 columns or 65 534 rows, as that bound.
- **A cell pushed right by a vertical merge is no longer dropped from a Markdown table.** The
  renderer took a table's width from the column spans each row adds up to, which misses the
  columns a merged cell from a row above still occupies: in a row under such a merge, the
  last cells had no column left and were not written. Cells are now placed on the table's
  grid (`Table::cell_columns`, the same placement `Table::column_count` uses), so every cell
  keeps its column; the full-width-row and sparse-table checks use that width too.

### Changed

- Requires `unparser-shared` 0.12: a cell span past HTML's bounds (1000 columns, 65 534
  rows) is read as the bound when a table is laid out.

## [0.21.0] - 2026-10-15

### Changed

- **Breaking: `TableFallback::SimplifiedMarkdown` is now `TableFallback::Markdown`**, the name the
  sibling parsers (unpdf, undoc) give the same mode -- C ABI and Python `"table_fallback":
  "markdown"`, .NET `TableFallback.Markdown`. It stays the default. The old string
  `"simplified_markdown"` is refused with an invalid-argument error.

- Requires `unparser-shared` 0.11.

### Removed

- **Breaking: `TableFallback::Skip` is gone** (CLI `--table-mode skip`, C and Python `"skip"`,
  .NET `TableFallback.Skip`). It dropped a table with merged cells and all of its text from the
  output, which no other mode of this library or of its siblings does. Use `Markdown` (the
  default) or `Html`; `"skip"` is refused with an invalid-argument error.

### Fixed

- **A decompression bomb is an error, not an allocation.** An HWPX part, an HWP 5 stream and an
  HWP 3 body were inflated to their end however far they expanded, so a few kilobytes that
  inflate to gigabytes exhausted memory and ended the process. Data that expands more than a
  hundredfold past its first 100 KiB (or past 4 GiB) is now an error -- `ZipArchive` for an
  HWPX part, `Decompression` for an HWP 5 or HWP 3 stream. And an HWP 3 body is read up to the
  size its header gives instead of allocating that size first.

- **Text that a Markdown reader would take for HTML stays text.** With `escape_special_chars`
  on (the default), a `<` that can open a tag or an autolink (`Vec<String>`, `<b>`) and a `&`
  that starts a character reference (`AT&amp;T`) are escaped, in paragraphs and table cells
  alike; written bare, `Vec<String>` showed as `Vec` and `<b>` turned the rest of the line bold.
- **A paragraph whose text starts like a list item, a heading or a quote stays a paragraph.**
  With `escape_special_chars` on (the default), a paragraph the document does not number or
  style but whose text begins `1. `, `* `, `- `, `# ` or `> ` -- hand-typed numbering such as
  `1. 목적` -- was written as is and read as a list item, a heading or a block quote. The
  marker is now escaped (`1\.`, `\*`, `\#`, …) at the start of each of its lines. A bullet
  character the renderer maps to a list marker (`●`, `□`, …) is still written as one, and a
  heading's text is left as it is.

## [0.20.0] - 2026-10-13

### Added

- The options JSON of `unhwp_to_markdown_with_options` takes `"cleanup_preset": "none"`, the
  word the sibling parsers use for no cleanup. It means what `null` or leaving the field out
  already did.

### Changed

- **The CLI checks for a newer release at most once a day, and can be told not to.** Every
  command used to ask GitHub and wait up to half a second for the answer, and nothing turned it
  off. The answer is now cached for a day, so the other runs make no request and wait for
  nothing, and no check is made with `--no-update-check`, with `UNHWP_NO_UPDATE_CHECK=1`
  or `UNPARSER_NO_UPDATE_CHECK=1` set, in CI (`CI` set), or when stderr is not a terminal.
  The README states what the CLI sends over the network.

## [0.19.0] - 2026-10-12

### Added

- **Every rendering setting through the C ABI.** `unhwp_to_markdown_with_options(doc,
  options_json)` renders with a JSON object of options: `image_path_prefix`,
  `table_fallback` (`"simplified_markdown"`, `"html"`, `"skip"`), `max_heading_level`,
  `include_frontmatter`, `preserve_line_breaks`, `include_empty_paragraphs`, `list_marker`,
  `paragraph_spacing`, `escape_special_chars`, `section_markers` (`"none"`, `"comment"`),
  `cleanup_preset` (`"minimal"`, `"standard"`, `"aggressive"`) and `refine`. Every field is
  optional and an absent one keeps its default; NULL is the defaults. Malformed JSON, a field
  the library does not know, or a value it cannot honour fails with
  `UNHWP_ERROR_INVALID_ARGUMENT` instead of being ignored. The flag bitmask of
  `unhwp_to_markdown` reaches three settings and keeps working unchanged.
- The bindings render through it. Python `RenderOptions` gains `max_heading_level`,
  `include_empty_paragraphs`, `list_marker`, `paragraph_spacing`, `section_markers` and
  `cleanup` (a `CleanupOptions`). .NET `MarkdownOptions` gains `ImagePathPrefix`,
  `TableFallback`, `MaxHeadingLevel`, `PreserveLineBreaks`, `IncludeEmptyParagraphs`,
  `ListMarker`, `SectionMarkers` and `Cleanup`, with the enums `TableFallback`,
  `SectionMarkerStyle` and `CleanupPreset`. A value the library cannot honour raises
  `RenderError` / throws `UnhwpException` with the invalid-argument kind.

### Changed

- **Breaking:** the heading-level cap moved from `HeadingConfig` to the analyzer:
  `HeadingConfig::max_heading_level` and `HeadingConfig::with_max_level` are gone, and
  `HeadingAnalyzer::with_max_level` sets the cap. Rendering takes it from
  `RenderOptions::max_heading_level`, the one setting for how deep headings go.
- **Breaking (Python):** `RenderOptions.table_fallback` is a string — `"simplified_markdown"`,
  `"html"` or `"skip"` — where it was an integer naming modes the library does not have, and
  `CleanupOptions.preset` is `"minimal"`, `"standard"` or `"aggressive"` where it was 0-2.
  The declared defaults are the library's: `image_path_prefix="assets/"` and
  `preserve_line_breaks=True`, which is what rendered all along.
- .NET `MarkdownOptions.ParagraphSpacing` defaults to `true`, the library's default, and
  now controls the blank line after each paragraph.
- **Breaking: a flag bit the library does not define is an error.** `unhwp_to_markdown`
  ignored bits outside `UNHWP_FLAG_*`; it now fails with `UNHWP_ERROR_INVALID_ARGUMENT`.

### Removed

- Python `ParseResult.paragraph_count`. It returned the section count under the name of a
  paragraph count; use `section_count`.
- The C# integration guide (`docs/csharp-integration.md`), which described a P/Invoke API the
  package does not have; the .NET binding's README documents the real one.
- `RenderOptions::use_atx_headers`. Nothing read it; headings are always written ATX-style
  (`#`).
- **Breaking (Python):** `CleanupOptions.detect_mojibake` and
  `CleanupOptions.preserve_frontmatter`. Cleanup reaches the library as a preset, so these
  were accepted and ignored.

### Fixed

- **`RenderOptions::max_heading_level` caps headings on the default rendering path.**
  `with_max_heading_level` and the CLI's `--max-heading` reached only the path without
  heading analysis, which is on by default, so setting them changed nothing.
- **Python render options are no longer accepted and ignored.** `RenderOptions` reached the
  library as the flag bitmask, so `image_path_prefix` and `table_fallback` never arrived and
  `preserve_line_breaks=False` did not join lines; `to_markdown_with_cleanup` returned the
  Markdown without cleanup whatever `CleanupOptions` it was given. Every field now applies.
- .NET `MarkdownOptions.ParagraphSpacing` had no effect: it sent `UNHWP_FLAG_PARAGRAPH_SPACING`,
  which keeps line breaks inside paragraphs — already the default. That flag is now documented
  as accepted and without effect, like `UNHWP_FLAG_ESCAPE_SPECIAL`.

## [0.18.0] - 2026-10-10

### Added

- `Table::cell_columns()` — the grid column each cell starts in, one list per row, parallel to
  the row's cells: a merge is recorded once on the cell that owns it, so a cell's index in its
  row is not its column once a cell merged down from a row above sits to its left.
- **Tables as CSV from the bindings and the C ABI.** `unhwp_tables(doc, tsv)` returns every
  table as CSV (RFC 4180), or tab-separated, with the section it is in and its place there, as
  a JSON array of `{"section", "index", "text"}`. Python `ParseResult.get_tables()` and .NET
  `UnhwpDocument.GetTables()` wrap it. For library users, `Document::tables()` lists the
  tables with their place — what `unhwp tables` writes.

### Changed

- The .NET package README documents `UnhwpDocument`, the binding's API; it described types the
  package does not have.

### Fixed

- **`Table::column_count()` counts every column.** It returned the first row's cell count, so a
  table whose first row merges across (`Region` beside `Sales` spanning two columns) reported
  fewer columns than it has. It is now the table's grid width.

## [0.17.0] - 2026-10-10

### Added

- **Tables as CSV.** `unhwp tables <file>` writes every table as CSV (RFC 4180) — to standard
  output, a blank line between two, or one file per table with `-o DIR`, named for the section
  it is in and its place there (`s1-t1.csv`, …); tab-separated with `--tsv`. A merged cell's
  text is in its top-left position and the positions it covers are empty, so every record has
  the same number of fields. For library users, `Table::to_csv()` and
  `Table::to_delimited(delimiter)`.

## [0.16.0] - 2026-10-09

### Changed

- **The C ABI follows the Rust defaults: no flags means escaped Markdown.** A new
  `UNHWP_FLAG_NO_ESCAPE` (16) turns escaping off. `UNHWP_FLAG_ESCAPE_SPECIAL` is accepted and
  has no effect, and its bit is not reused. A C caller passing no flags used to get unescaped
  text and now gets escaped text. C#'s `EscapeSpecialChars` now defaults to `true`, as
  Python's `escape_special_chars` already did; setting either to `false` sends the new flag.
  The same flags now mean the same thing in this crate's sibling parsers.

- **Markdown escapes special characters by default** (`RenderOptions::escape_special_chars`
  is now `true`, as in this crate's sibling parsers): a line opening `* 주:` used to become a
  list item, and `*`/`_` pairs became emphasis. The C ABI is unchanged — `UNHWP_FLAG_ESCAPE_SPECIAL`
  still decides both ways, so a caller that leaves it out gets unescaped text as before.

- Requires `unparser-shared` 0.6.

- Updated `zip` to 9. Its archives report each entry name as a result, since a name is
  decoded (as UTF-8, otherwise as CP437); CP437 maps every byte, so no name fails to decode and
  reading is unchanged.

### Fixed

- **A footnote is a footnote.** An HWPX footnote was written as `[^<its whole text>]` — a
  reference with no definition, which GFM prints as it stands, cut short by any `]` in the
  note. Each reference is now numbered within its section (`[^2-1]`) and its text written as a
  definition after the section, the same whether the document is rendered whole or one
  section at a time.
- **Brackets in the text stay text.** `[` and `]` are escaped: `[x](y)` became a link, and a
  line opening `[x]: y` a link reference definition, which is not printed at all.

- **An equation keeps its table cell.** Inside a table cell, the `|` of an equation such as
  `\left| x \right|` split the cell, because a GFM table splits its cells before it reads any
  inline span; it is now escaped there.
- **An equation shown as its script is written raw.** When the script has no LaTeX form it is
  written as a code span fenced with enough backticks (`markdown::code_span` from
  `unparser-shared` 0.6), so a backtick in the script no longer ends the span.

## [0.15.2] - 2026-10-09

### Fixed

- **Image descriptions and link targets can no longer break the Markdown.** A picture's
  description was written verbatim into `![alt](...)`: a description with a blank line ended the
  paragraph and left the image as literal text plus a stray paragraph, and a `]` ended the alt
  text early. The alt text is now one line with link-text syntax escaped. A link or image target
  with a parenthesis that does not balance, a trailing backslash, a character reference or a line
  break now reads back as written, and a `|` in a target inside a table cell no longer ends the
  cell. Both writers now come from `unparser-shared` 0.4, shared with the other parsers of the
  family.
- **A hyperlink's text is escaped, and can no longer end the link or a table cell.** Link text was
  written verbatim: a `]` ended the link early, a `|` inside a table cell ended the cell, and `*`
  or `_` styled text that the document did not style. It now gets the same escaping as other
  text (`escape_special_chars`), and its brackets, line breaks and — in a cell — `|` are escaped
  even with that option off (`unparser-shared` 0.5).

## [0.15.1] - 2026-10-08

### Documentation

- The README states that no public benchmark for HWP/HWPX documents is known yet, so no
  benchmark scores are reported. No library changes.

## [0.15.0] - 2026-10-07

### Added

- **A C header, `include/unhwp.h`**, declaring the C ABI: its functions, the `UNHWP_FLAG_*`
  and `UNHWP_JSON_*` values, and every `UnhwpErrorKind` number. The library has exported a C
  ABI all along, and its own docs told callers to include this header, which did not exist.
- **Prebuilt C-ABI libraries on every release.** Each GitHub Release now carries
  `libunhwp-<platform>-v<version>` archives for Windows x64, Linux x64 (glibc and musl) and
  macOS (x64 and arm64), each holding the library and `unhwp.h`.
- **A musl-linked Linux CLI on every release** (`unhwp-linux-x86_64-musl-v<version>.tar.gz`),
  for systems without glibc.

### Fixed

- **A musl-linked CLI updates itself to the musl build.** `update` chose its archive by OS
  and architecture alone, so a CLI built for musl (the one that runs on Alpine and other
  systems without glibc) replaced itself with the glibc build, which does not start there.
  It now asks for the `-musl` archive, and finds nothing rather than the glibc one when a
  release lacks it.

- **Python: `UNHWP_LIB_PATH` naming no file is an error.** The binding fell back to its packaged
  library without a word when the variable pointed at a path that does not exist, so a
  mistyped path ran other code than the one asked for. Importing now raises `OSError` naming
  the path.

## [0.14.0] - 2026-10-07

### Fixed

- **Emphasis next to punctuation is emphasis.** A styled run that began or ended in
  punctuation touching a letter or digit was written with its delimiters against the
  punctuation (`32*, s*`), which CommonMark does not read as emphasis. Such punctuation is now
  written outside the delimiters (`32, *s*`), and a run that is only punctuation between words
  is written plain.
- **Emphasis inside a superscript or subscript is emphasis.** Bold or italic was wrapped
  around the HTML tag (`x**<sup>2</sup>**`), which CommonMark does not read as emphasis. It
  now goes inside the tag (`x<sup>**2**</sup>`).

### Changed

- Requires `unparser-shared` 0.3.

## [0.13.3] - 2026-10-06

### Fixed

- `--cleanup` (and `CleanupOptions` with line cleanup) no longer removes a table's delimiter row
  (`|---|---|`) or a row whose cells are all empty. Both were dropped as punctuation-only orphan
  lines, which left pipe lines that are not a table to any Markdown reader.

## [0.13.2] - 2026-10-04

### Fixed

- **.NET:** `GetResourceIds` threw `InvalidOperationException` in apps that disable
  reflection-based `System.Text.Json` serialization — trimmed and Native AOT apps, and
  file-based apps (`dotnet run app.cs`). The binding now uses source-generated serialization
  and is marked `IsAotCompatible`, so the trim, AOT and single-file analyzers keep it that way.

## [0.13.1] - 2026-10-03

### Fixed

- The NuGet package, the PyPI package and the `unhwp-cli` crate now carry the license text
  (`LICENSE`) next to the `MIT` license expression. Only the npm package had it.

## [0.13.0] - 2026-09-28

### Changed

- **Breaking — the CLI's default output directory now carries the input's extension and
  sits next to the input:** `document.hwp` converts into `document_hwp_output/` instead of `document_output/`.
  With the stem alone, two inputs differing only in extension (`report.hwp` and `report.hwpx`) shared one
  directory and the second conversion silently overwrote the first one's `extract.md`
  and images. The extension is lowercased, since `report.HWP` and `report.hwp` are
  the same file where case is ignored. Pass `-o` to choose the directory explicitly, as
  before.

## [0.12.0] - 2026-09-22

### Removed

- **`ExtractMode::TextOnly` and `ParseOptions::text_only()`.** The variant named a mode
  this crate never implemented: the only thing `text_only()` did was turn off resource
  extraction, which `ParseOptions::without_resources()` already says plainly. A variant
  that is an alias for an option on a different axis is a promise the parser does not
  keep, and the honest fix is to remove the promise rather than invent a meaning for it.
  Callers using `text_only()` move to `without_resources()`; `StructureOnly` is unaffected.
- **`ParseOptions::memory_limit` and the `with_memory_limit_mb()` builders.** Nothing read
  the field: a document past the limit parsed like any other. Enforcing it would mean
  choosing what to measure (the input, the peak, the total allocated), where to check it,
  and which error to raise — a design neither sibling parser has, and one nobody has asked
  for. The field is removed rather than left advertising a limit that does not exist.

### Changed

- **`table_fallback` now does what it says.** All three variants existed with documented
  meanings, a builder and a doctest example that set it, and **no code read the option** --
  every table with a merged cell rendered as `SimplifiedMarkdown` whatever the caller chose.
  `Html` now emits a real HTML table keeping `colspan`/`rowspan` (matching the sibling OOXML
  renderer, and using the cell's plain text because emphasis markers inside an HTML block are
  not rendered), and `Skip` leaves such a table out entirely. `SimplifiedMarkdown` stays the
  default and its output is unchanged. A table **without** merged cells is unaffected by the
  setting in every mode: the option is about what to do when Markdown cannot express the
  table, and there is nothing to fall back from otherwise.

- **`ExtractMode` is replaced by `ParseOptions::extract_text: bool`** (builder `with_text`),
  matching the sibling PDF parser's options and the `extract_resources` flag beside it. With
  `TextOnly` gone the enum had two variants, one of which meant "not the other".
- 🔴**`structure_only()` now does what it says.** It set a field nothing read: parsing
  produced the whole document whatever the caller asked for, and the only observable effect
  was the resource extraction it also turned off. Structure-only parsing now produces every
  section carrying its index with **none of its content blocks** — the same shape the sibling
  PDF parser gives a page — on all three format paths (HWPX, HWP 5.0 and HWP 3.0), and
  through the streaming API as well as the batch one. Sections are still read, so a section
  that cannot be read is still reported; what is skipped is parsing it, so a body that could
  not be parsed no longer fails the document. HWP 3.0 differs in one way: its single body is
  read by the same call that parses it, so structure-only parsing of that format does not
  touch the body at all.
- `Hwp3Parser::parse_with_options` joins the other two parsers' options entry point. Only
  `extract_text` applies to it: this format has one body with no skippable unit, so
  `error_mode` has nothing to skip, and it carries no binary resources.
- **`SectionStreamOptions` gains `extract_text`**, so the streaming API carries the same
  contract as the batch one. The conversion from `ParseOptions` used to drop the axis, so a
  caller who asked the batch API for structure only and then switched to streaming silently
  got whole sections back. Adding the field breaks struct-literal construction of
  `SectionStreamOptions`; `..SectionStreamOptions::default()` restores it.
- `structure_only()` is now a preset over two independent axes rather than a mode. Turning
  text off no longer turns resources off by itself — `tests/structure_only.rs` pins that,
  along with the output contract above.

- **WebAssembly: `ParseOptions.textOnly()` is now `ParseOptions.withoutResources()`.** Same
  behaviour, named for what it actually does — the structure and text of the document are
  produced either way. The playground option is relabelled to match.

- The OLE/CFB reader moved to cfb 0.15 (was 0.14). Its permissive parser now tolerates a FAT
  entry that points past the end of the file, so an HWP 5.0 document that previously failed to
  open at the container level can now be read.

- Strict parsing of an HWPX package now reports the failure of the lowest-numbered damaged
  section rather than whichever parallel task failed first. The error a given document
  produces no longer depends on scheduling.

### Documentation

- `ParseOptions` says what each option actually governs: `error_mode` applies to the HWP 5.0
  and HWPX paths, whose unit of failure is a section, and not to HWP 3.0, which has no
  skippable unit and parses strictly; `sequential()` applies to HWPX section parsing, the only
  path that parallelises. (The same entry used to record that `extract_mode` was not honoured
  and `memory_limit` not enforced. Both are resolved in this release — see Changed and
  Removed — so the disclaimer is gone with them.)

- The README states the default error mode, how to opt into lenient parsing, and where a
  lenient result reports what it dropped (`Document::skipped_sections`, or
  `ParseEvent::SectionFailed` when streaming). It also records that the error mode reaches
  Rust callers only — the C ABI and the bindings built on it parse strictly with no way to
  request otherwise.

### Added

- **`Document::skipped_sections`** lists the indices of sections that were left out because
  they could not be read or parsed. It is always empty under the default `ErrorMode::Strict`,
  where such a section fails the whole document. Under `ErrorMode::Lenient` it is how a caller
  learns what continuing cost: `sections.len()` reports the same number whether a document had
  three sections or had five and lost two. The streaming API has always reported this as
  `ParseEvent::SectionFailed`; the batch API now answers the same question with the same
  indices, for both HWP 5.0 and HWPX. The field is present in JSON output even when empty, so
  "nothing was lost" is distinguishable from "this version does not report losses".

### Fixed

- `ParseOptions::sequential()` now actually turns off parallel section parsing. The field it
  sets was never read: the choice between the rayon pool and a plain iterator came from the
  section count alone, so a caller asking for single-threaded parsing -- for a reproducible
  profile, or on a machine where the extra threads are the problem -- got the parallel path
  anyway. The count threshold still applies to callers who have not asked either way.


- A damaged HWP 5.0 container is reported as an OLE container error (`ErrorKind::OleContainer`)
  instead of an I/O error. That discriminant exists for exactly this case and is published to
  the C, C# and Python surfaces, but nothing in the crate produced it: the container was opened
  with `?`, so every parse failure arrived as `Io` and told callers to check a disk that was
  never involved -- the file is fully in memory before the container is opened. Reading a stream
  now keeps the same distinction: a stream this document does not have is still
  `MissingComponent`, while a stream the container cannot deliver is an OLE container error
  rather than being reported as absent. No discriminant was added, renumbered or removed.

- ⚠️ **A damaged section in an HWP 5.0 document no longer disappears silently.** The batch
  parser (`parse_file`, `parse_bytes`, and their `_with_options` forms) skipped any
  `BodyText` section it could not read or decompress regardless of `ErrorMode`, so such a
  document parsed "successfully" with that section's content missing. HWPX packages were
  corrected in 0.10.0 and the streaming parser already honoured the option for both
  formats; the HWP 5.0 batch path now does too. Under the default `Strict` such a document
  fails, and under `Lenient` the readable sections are returned as before. Callers that
  relied on the previous behaviour should pass `ErrorMode::Lenient` explicitly.
- ⚠️ **A truncated or malformed record in an HWP 5.0 section is now an error, not partial
  content.** Section parsing discarded record errors, and the record reader kept going after
  one, so the bytes following a truncated record could be read as further records — damage
  could surface as wrong text rather than as a failure. The reader now stops at the first
  malformed record and the section reports it as `ErrorKind::RecordParse`, the same way the
  `DocInfo` stream already did; `ErrorMode` then applies as for any unparsable section
  (`Strict` fails the document, `Lenient` skips that section).
- Malformed paragraph data inside an HWP 5.0 table cell is now reported like the same damage
  anywhere else in the section. Cell paragraphs discarded the errors that body paragraphs
  return, so a table could lose a cell's text without any failure.

## [0.11.0] - 2026-09-11

### Changed

- **Breaking:** the shared plumbing — error-kind numbering, the C-ABI helpers and the markdown
  shape-refinement pass — now comes from one crate, `unparser-shared`, instead of two
  (`uncore` and `unrefine`). `refine` and `RefineOptions` are still re-exported from this crate
  at the same paths, so code that names them through `unhwp` is unaffected. Code that named
  `unrefine::RefineOptions` directly has to switch, because `RenderOptions::refine` now holds
  `unparser_shared::refine::RefineOptions`. Error kinds, the C ABI and the bindings are unchanged.
  The dependency tree also loses its second copy of `pulldown-cmark` (0.12 next to 0.13) and
  `pulldown-cmark-to-cmark` (18 next to 22), which `unrefine` had been pulling in alongside the
  versions this crate already uses.

## [0.10.0] - 2026-09-09

### Changed

- Refreshed the declared minimum for `colored` (2 → 3), `indicatif` (0.17 → 0.18),
  `criterion` (0.5 → 0.8), `base64` (0.22 → 0.23), `pulldown-cmark` (0.12 → 0.13) and
  `pulldown-cmark-to-cmark` (18 → 22). The `indicatif` bump is the one that matters: 0.17
  pulled in `number_prefix`, which is unmaintained (RUSTSEC-2025-0119), and 0.18 does not
  depend on it. `criterion` 0.8 deprecates its `black_box` re-export in favour of
  `std::hint::black_box`, which the benchmark now uses.

- Updated `quick-xml` to 0.42, which replaces its byte-oriented event API with a string-oriented
  one (`QName`, `LocalName` and `Attribute::value` now carry `str`/`Cow<str>` instead of bytes).
  Parsing behaviour is unchanged: every reader in this crate is constructed from a `&str`, so the
  UTF-8 validation the new API performs sits on input that is already valid by construction. The
  decode-and-fall-back code the old API required around each element name and attribute was
  therefore unreachable, and has been removed rather than translated — it suggested a tolerance for
  malformed bytes that the parser has never actually had. Where invalid UTF-8 does enter, it is
  still rejected at the point it is read, as `ErrorKind::Encoding`.

- The declared minimum supported Rust version is now 1.88. It had said 1.87, which the crate
  has not actually built on for some time — a dependency in the tree raised its own floor —
  so anyone taking the manifest at its word got a compile error rather than a clear refusal.
  CI now builds the workspace on exactly the declared version, so the two cannot drift apart
  again.
  The CLI crate, published alongside the library, now declares it as well — it named no
  minimum at all, which reads as "any version" to anyone checking.

### Fixed

- The WebAssembly usage examples no longer open with `import init` and `await init()`. The npm
  package is built for bundlers, where the module initialises itself and no `init` export exists,
  so anyone following the first example stopped on its first line. The `ParseOptions` example also
  called `parseWithOptions` without importing it.
- ⚠️ **A damaged section in an HWPX package no longer disappears silently.** `ErrorMode`
  documents `Strict` — "fail immediately on any error" — as its default, and the streaming
  parser honoured it, but the batch parser (`parse_file`, `parse_bytes`, and their
  `_with_options` forms) skipped any section it could not read or parse regardless of the
  setting. A package with an unreadable section therefore parsed "successfully" into a
  document with that section's content missing, indistinguishable from a package that never
  had it. Both paths now honour the option: under the default `Strict` such a package fails,
  and under `Lenient` the readable sections are returned as before. Callers that relied on
  the previous behaviour should pass `ErrorMode::Lenient` explicitly.
- `header.xml` being *unreadable* is no longer treated as it being *absent*. The part is
  optional, so a missing one is still not an error, but every other failure — a malformed
  part included — used to be discarded along with it.
- Bytes in an XML part that are not valid UTF-8 are now reported as `ErrorKind::Encoding`
  instead of `ErrorKind::Io`. The condition was classified by where it was noticed (the
  reader raising `InvalidData`) rather than by what went wrong, so a consumer branching on
  the kind saw an I/O problem where the cause was a malformed document. This matches what
  the crate already did for the UTF-16 paths, and what `From<std::str::Utf8Error>` states.

## [0.9.1] - 2026-08-21

### Fixed

- A figure/table caption paragraph (e.g. `[표 1]`, `[Figure 2]`) carrying an explicit heading
  style is no longer promoted to a heading. Previously, under the default
  `trust_explicit_styles`, an explicit style always won even for a caption, so a caption with
  any heading style attached fragmented the document's heading structure.

## [0.9.0] - 2026-08-20

### Added

- **Markdown shape-refinement pass** (`RenderOptions.refine`, CLI `--refine`, C-ABI
  `UNHWP_FLAG_REFINE`, C# `MarkdownOptions.Refine`, Python `RenderOptions.refine`) — a
  lossless, idempotent post-processing pass ([`unrefine`](https://crates.io/crates/unrefine))
  that normalizes table shape (missing separator-row recovery, ragged-row widening),
  ordered-list numbering, link/image path separators, frontmatter formatting, and assigns
  a GitHub-compatible slug to every heading. Never deletes visible text. Off by default —
  existing output is unaffected. The streaming CLI path applies it as a whole-file pass
  after the last section is written, since its passes need whole-document scope that a
  single streamed section doesn't have.

## [0.8.1] - 2026-08-20

### Fixed

- A hyperlink or image destination containing a space is now wrapped in `<...>` —
  previously a raw space produced Markdown that is not valid CommonMark outside
  `<...>` at all, so a downstream consumer read the literal brackets and
  parentheses as text instead of a link. A destination containing a literal `<`
  or `>` is now backslash-escaped rather than percent-encoded, so the escaped
  target still resolves to the original path.

## [0.8.0] - 2026-07-31

### Added
- **Korean chapter and section markers are recognized as headings** — 제N편 / 제N부 / 제N장 /
  제N절 / 제N조 / 제N항, and Roman-numeral sections (Ⅰ. Ⅱ. Ⅲ. …). Legal and regulatory
  documents state their structure in the text itself, frequently with no heading style and no
  font change to go with it, so such a document previously came out as flat prose however
  clearly it was organised. The marker's type sets the level — 편 outranks 장 outranks 절
  outranks 조 — which is an ordering the document states in words rather than in typography.

  This ranks below the document's own heading styles, so `trust_explicit_styles` still wins
  where both are present, and above font-size inference. A consecutive run of chapters is not
  treated as a numbered list to demote. Set `HeadingConfig::detect_korean_chapters` to `false`
  for documents where such a line is ordinary body text.

- **`ErrorKind::Render` (13)** — producing output can fail, and until now that was reported
  as `Other`. `Other` means "this failure carries no classification", which is worth
  keeping true, and the sibling libraries already use this number for the same reason.

### Changed
- **A JSON serialisation failure is now reported as `Render` (13) rather than `Other` (1).**
  Serialising a rendered result is rendering, so it is attributed to rendering. A caller
  branching on `Other` for this case sees a different number; a caller reading the message
  sees no change. Existing discriminants are untouched.

### Fixed
- **Nested lists were flattened by whitespace normalization.** The final cleanup stage
  trimmed every line, and in Markdown leading whitespace is the only expression of list
  nesting — so sub-items came back out at the top level. It also undid the stage that maps
  HWP's hollow bullet to an *indented* marker: one stage of the pipeline expressed nesting
  and the next removed it. Leading whitespace is now preserved; only trailing whitespace
  and runs inside a line are normalized.

  Like the bullet fix below, this affects output only where cleanup is enabled.

- **HWP's own bullet glyphs were deleted instead of converted.** All seven of them live in
  the Private Use Area, and PUA removal ran before the bullet table was consulted — so
  under every shipped cleanup preset (`remove_pua` is set in all three) the glyph was
  discarded and the list item lost its marker entirely. The table is now consulted first:
  a PUA codepoint it names is a glyph whose meaning is known, and stripping PUA is the
  fallback for the ones that carry none. Unmapped PUA is still removed.

  This affects output only where cleanup is enabled (`RenderOptions.cleanup`, or the CLI's
  `--cleanup`); it is not applied by default.

## [0.7.0] - 2026-07-30

### Added
- **Structured error classification.** Failures now carry a machine-readable reason
  alongside their message, so consumers can branch on *why* a call failed instead of
  matching on message text.
  - Rust: `ErrorKind` (`#[repr(i32)]`) and `Error::kind()`.
  - C ABI: `unhwp_last_error_kind()` and the `UnhwpErrorKind` numbering. Written and
    cleared in lockstep with `unhwp_last_error()`, so a message is never paired with a
    stale reason.
  - C#: `UnhwpException.Kind` and `UnhwpErrorKind`.
  - Python: `UnhwpError.kind` (and its subclasses `ParseError`, `RenderError`,
    `UnsupportedFormatError`) plus `ErrorKind`, now exported from the package root.
  - The numbers are a stable ABI contract shared with the sibling `un*` extraction
    libraries: a new reason takes the next free number and existing ones are never
    reused or renumbered, so an unrecognised value can safely be treated as a generic
    failure. Unknown values pass through unchanged in every binding rather than being
    collapsed or rejected. `ErrorKind` is `#[non_exhaustive]`, so Rust callers should
    match it with a `_ =>` arm for the same reason.

### Fixed
- `unhwp_get_title`/`unhwp_get_author` no longer collapse "no title/author" and "the
  value holds an interior NUL byte" into the same silent `null` — the latter now
  reports `UNHWP_ERROR_INVALID_OUTPUT`.
- A resource lookup by an unknown ID now reports a classified failure
  (`ResourceNotFound`) instead of an unclassified message string.
- `unhwp_section_count`/`unhwp_resource_count` did not clear the last-error slot on
  entry, so a stale error `kind` from an earlier failed call could still be read
  after a later, successful call to these two functions.
- The C# bindings' `GetLastError()`/`Version` decoded the native string as ASCII;
  non-ASCII error messages and version strings are now decoded as UTF-8.

## [0.6.0] - 2026-07-22

### Added

- **HWP 5.0 equation extraction** — equations authored with the equation
  editor (EQEdit) are now extracted from HWP 5.0 binary documents and
  rendered as inline LaTeX (`$...$`), matching the existing HWPX behavior.
  Previously they were **silently dropped**, producing markdown that looked
  complete but was missing values (reported from legal/technical documents
  where thresholds are typeset as equations). The inline `0x0B` "eqed"
  control now reserves a position slot and the `HWPTAG_EQ_EDIT` record fills
  in the script — in body paragraphs and table cells alike.
- Equation scripts that cannot be extracted render a visible
  `[unhwp:equation-unsupported]` placeholder instead of disappearing.
- `Paragraph::plain_text()` now includes equation scripts, so the plain-text
  surface (`unhwp text`) no longer loses equation content either.
- **WASM `toImages()`** — `HwpDocument.toImages()` returns the document's
  embedded images as an array of `HwpImage` objects (`id`, `filename`,
  `mimeType`, `bytes` as `Uint8Array`, `base64` for `data:` URLs), sorted by
  resource ID.

### Fixed

- Equation script → LaTeX converter fidelity, validated against a real
  equation-heavy HWP file:
  - `DIVIDE` → `\div`, `LEFT`/`RIGHT` → `\left`/`\right`, `+-`/`-+` →
    `\pm`/`\mp`, backtick small-space → `\,`.
  - `bar` is now the overline accent (`\bar{}`) per the Hancom equation
    spec — previously mis-mapped to a vertical line (that is `vert`).
  - `a-{1} over {2}` no longer pulls preceding operators into the fraction
    numerator, and single-group numerators no longer double their braces
    (`\frac{{4b}}{a}` → `\frac{4b}{a}`).
  - `rm`/`it` font toggles are consumed (content kept) instead of leaking
    into the output.
- Lines starting with enclosed enumeration markers (①, ⓵, ⑴, ㉠, ❶ …) are
  never promoted to headings, even when the source document assigns them an
  outline style (multiple-choice/clause lines rendered as `## …`).

### Removed

- Orphan `src/hwp5/control.rs` stub module (dead code superseded by the
  actual implementations in `bodytext.rs`).

## [0.5.3] - 2026-07-07

### Security

- Bump `crossbeam-epoch` to 0.9.20 (**RUSTSEC-2026-0204**).

### Fixed

- Publish the npm package under its scoped name `@iyulab/unhwp`.

## [0.5.2] - 2026-07-05

### Security

- Bump `quick-xml` from 0.37 to 0.41, remediating **RUSTSEC-2026-0194**
  (quadratic runtime on duplicate attribute-name checks) and
  **RUSTSEC-2026-0195** (unbounded namespace-declaration allocation), both DoS
  advisories affecting consumers that parse untrusted HWPX documents.
  ([#5](https://github.com/iyulab/unhwp/issues/5))
- Bump transitive `bytes`, `tar`, and `time` to their patched releases.
- Add a `cargo audit` job to CI so future advisories are caught automatically.

### Fixed

- Preserve XML entity references (`&amp;`, `&lt;`, `&#NN;`, `&#xNN;`) in HWPX
  body text, equations, footnotes, and metadata. quick-xml 0.40+ emits entities
  as separate `GeneralRef` events; the text-accumulation loops now fold them
  back in, and metadata parsing accumulates per element (dispatching on the
  closing tag) so values such as a title containing `&amp;` are no longer
  truncated to their last fragment.

## [0.4.0] - 2026-05-31

### Added

#### WASM Support
- `unhwp-wasm` crate — WebAssembly bindings via `wasm-bindgen`
- `parse(data: &[u8])` — parse HWP/HWPX from bytes (WASM entry point)
- `parseWithOptions(data, opts)` — parse with options (lenient, textOnly)
- `HwpDocument` — WASM struct with `toMarkdown()`, `toText()`, `toJson()`, `sectionCount()`, `paragraphCount()`
- `ParseOptions` — WASM struct with `lenient()`, `textOnly()` builder methods
- npm package `@iyulab/unhwp` — ES Module for browser and bundler targets

#### GitHub Pages Playground
- `docs/index.html` — single-file SPA: drag-and-drop HWP/HWPX → Markdown/text conversion
- Automatic deployment via `pages.yml` GitHub Actions workflow

#### CI/CD
- `build-wasm` job in `ci.yml` — validates WASM compilation + wasm-pack tests on every push
- `pages.yml` — GitHub Pages deployment on main branch changes
- `publish-npm` job in `release.yml` — publishes `@iyulab/unhwp` to npm on release

### Changed
- `rayon` moved to native-only dependency (not available under `wasm32-unknown-unknown`)
- `zip` uses deflate-only feature set under `wasm32` (bzip2/lzma/xz require C libraries)
- `parse_file`, `extract_text`, `to_markdown`, `to_markdown_with_options`, `parse_file_streaming`, `detect_format_from_path` gated as `#[cfg(not(target_arch = "wasm32"))]`

## [0.3.0] - 2026-05-09

### Added

#### Streaming API
- `parse_file_streaming()` — processes large documents section-by-section with bounded memory
- `ParseEvent` enum: `DocumentStart`, `SectionParsed`, `SectionFailed`, `DocumentEnd`, `ResourceExtracted`
- `SectionStreamOptions` — configure error mode and resource extraction for streaming

#### Section Boundary Markers
- `SectionMarkerStyle` enum (`None`, `Comment`) — insert `<!-- section N -->` before each section
- `RenderOptions::with_section_markers()` builder method
- CLI `--section-markers` flag on `convert` subcommand

#### CLI Improvements
- `--formats <md,txt,json>` — select output formats (default: `md` only)
- `--all` — shorthand for `--formats md,txt,json`
- `--no-images` — skip binary resource extraction
- `--quiet` / `-q` — suppress progress output

### Changed
- `convert` default output is now **Markdown only** (`extract.md` + `images/`); use `--all` or `--formats` for additional formats
- `--cleanup` without a preset argument defaults to `standard`
- `cmd_convert` rewired to streaming pipeline — sections are processed and written one at a time; peak memory no longer scales with document size

### Fixed
- CLI path sanitization in resource extraction (prevent path traversal)
- Removed silent-drop warning on render result
- `render_section_standalone` no longer clones the section (performance)
- Dead `extract_mode` field removed from streaming options

## [0.2.5] - 2026-04-xx

### Changed
- CI: opt all JS Actions into Node.js 24 ahead of GitHub's forced migration

## [0.2.4] - 2026-04-14

### Fixed
- `unhwp update` failed on Windows with "Compression method not supported" because
  `self_update`'s `archive-zip` feature only handles stored-only zips. PowerShell's
  `Compress-Archive` (used by the release workflow) emits Deflate. Added the
  `compression-zip-deflate` feature so self-updating binaries can extract the
  downloaded archive. Users on 0.2.3 or earlier must install 0.2.4 manually once.

### Added
- CI `version-check` job fails fast when the four canonical version files
  (root `Cargo.toml`, `cli/Cargo.toml` + its `unhwp` dep, `pyproject.toml`,
  `Unhwp.csproj`) drift out of sync, preventing partial releases.
- Release workflow `cleanup-old-releases` job keeps the 10 newest GitHub
  Releases and deletes the rest with `--cleanup-tag`, honoring the global
  GitHub Actions resource-management policy.

## [0.1.3] - 2024-12-19

### Fixed
- Fixed crates.io publish workflow with `--allow-dirty` flag

## [0.1.2] - 2024-12-19

### Fixed
- Fixed all Clippy warnings for cleaner code
  - Replaced manual range loops with iterators
  - Used `strip_prefix()` instead of manual string slicing
  - Replaced `map_or()` with `is_some_and()` for cleaner boolean checks
  - Changed `push_str()` to `push()` for single character appends
  - Used `derive(Default)` with `#[default]` attribute for enum defaults
  - Replaced manual `% 2 != 0` checks with `is_multiple_of(2)`
- Fixed FFI safety by wrapping unsafe function calls in `unsafe` blocks

### Changed
- Added `#![allow(clippy::not_unsafe_ptr_arg_deref)]` for FFI module (intentional raw pointer handling)
- CI workflow now uses `dtolnay/rust-toolchain` action correctly

## [0.1.1] - 2024-12-19

### Added

#### RawContent JSON API
- `Document::raw_content()` method returning JSON with full document structure
- `unhwp_result_get_raw_content()` FFI function for C#/Python integration
- Complete metadata, styles, and formatting in JSON output

#### Markdown Renderer Improvements
- Underline support (`<u>text</u>`)

#### C# Integration
- `HwpDocument.RawContent` property for accessing structured JSON
- Updated documentation with JSON parsing examples

#### CI/CD
- GitHub Actions workflow for CI (test, lint)
- Automated release on Cargo.toml version change
- Multi-platform binary builds (Windows, Linux, macOS Intel/ARM)
- Automatic publishing to crates.io and GitHub Releases

### Changed
- Renamed CLI binary from `unhwp` to `unhwp-cli` to avoid name collision with library

### Fixed
- Resolved unused code warnings with `#[allow(dead_code)]` for reserved code
- Fixed unused imports in hwpx and hwp5 modules

#### HWP 3.x Legacy Support (feature: `hwp3`)
- HWP 3.x binary format parser with 128-byte header parsing
- EUC-KR/CP949 text encoding support via `encoding_rs`
- Version detection from signature string (V3.0, V3.1, etc.)
- Compressed body support with zlib decompression
- Control code handling (bold, italic, underline, line break)
- Body text parsing with Korean character handling

## [0.1.0] - 2024-12-19

### Added

#### Core Features
- HWP 5.0 binary format parser with OLE/CFB container support
- HWPX XML format parser with ZIP container support
- Automatic format detection via magic bytes
- Unified document model (IR) for both formats

#### Document Model
- Section, Paragraph, and Block structures
- Inline content: Text, LineBreak, Image, Equation, Link, Footnote
- Style support: Bold, italic, underline, strikethrough, super/subscript
- Table model with row/colspan support
- Resource extraction (images, binary data)

#### Markdown Renderer
- ATX-style headings with configurable max level
- Ordered and unordered lists with nesting
- Table rendering with HTML fallback for merged cells
- Image references with configurable path prefix
- YAML frontmatter option
- Special character escaping

#### Performance
- Parallel section processing with Rayon
- Criterion benchmarks for parsing and rendering
- Efficient XML parsing with quick-xml
- Memory-efficient buffer handling

#### API
- `parse_file()`, `parse_reader()`, `parse_bytes()` functions
- `to_markdown()`, `extract_text()` convenience functions
- `Unhwp` builder with fluent configuration
- `RenderOptions` for customizing output
- `ParseOptions` for error handling modes

#### Async Support (feature: `async`)
- `async_api::parse_file()`, `to_markdown()` functions
- `AsyncUnhwp` builder for async workflows
- Tokio-based file I/O

### Technical Details
- HWP 5.0 record parsing (4-byte headers, extended size support)
- UTF-16LE text decoding for HWP 5.0
- Control character handling (line break, paragraph break, extended control)
- DocInfo style registry parsing
- HWPX OWPML XML namespace handling
- Style reference resolution

### Dependencies
- `cfb` for OLE container parsing
- `zip` for HWPX archive handling
- `quick-xml` for XML parsing
- `flate2` for deflate decompression
- `rayon` for parallel processing
- `tokio` (optional) for async I/O
- `thiserror` for error types
- `bytes` for buffer handling

[Unreleased]: https://github.com/iyulab/unhwp/compare/v0.30.1...HEAD
[0.30.1]: https://github.com/iyulab/unhwp/compare/v0.30.0...v0.30.1
[0.30.0]: https://github.com/iyulab/unhwp/compare/v0.29.1...v0.30.0
[0.29.1]: https://github.com/iyulab/unhwp/compare/v0.29.0...v0.29.1
[0.29.0]: https://github.com/iyulab/unhwp/compare/v0.28.0...v0.29.0
[0.28.0]: https://github.com/iyulab/unhwp/compare/v0.27.0...v0.28.0
[0.27.0]: https://github.com/iyulab/unhwp/compare/v0.26.0...v0.27.0
[0.26.0]: https://github.com/iyulab/unhwp/compare/v0.25.0...v0.26.0
[0.25.0]: https://github.com/iyulab/unhwp/compare/v0.24.2...v0.25.0
[0.24.2]: https://github.com/iyulab/unhwp/compare/v0.24.1...v0.24.2
[0.24.1]: https://github.com/iyulab/unhwp/compare/v0.24.0...v0.24.1
[0.24.0]: https://github.com/iyulab/unhwp/compare/v0.23.1...v0.24.0
[0.23.1]: https://github.com/iyulab/unhwp/compare/v0.23.0...v0.23.1
[0.23.0]: https://github.com/iyulab/unhwp/compare/v0.22.0...v0.23.0
[0.22.0]: https://github.com/iyulab/unhwp/compare/v0.21.0...v0.22.0
[0.21.0]: https://github.com/iyulab/unhwp/compare/v0.20.0...v0.21.0
[0.20.0]: https://github.com/iyulab/unhwp/compare/v0.19.0...v0.20.0
[0.19.0]: https://github.com/iyulab/unhwp/compare/v0.18.0...v0.19.0
[0.18.0]: https://github.com/iyulab/unhwp/compare/v0.17.0...v0.18.0
[0.17.0]: https://github.com/iyulab/unhwp/compare/v0.16.0...v0.17.0
[0.16.0]: https://github.com/iyulab/unhwp/compare/v0.15.2...v0.16.0
[0.15.2]: https://github.com/iyulab/unhwp/compare/v0.15.1...v0.15.2
[0.15.1]: https://github.com/iyulab/unhwp/compare/v0.15.0...v0.15.1
[0.15.0]: https://github.com/iyulab/unhwp/compare/v0.14.0...v0.15.0
[0.14.0]: https://github.com/iyulab/unhwp/compare/v0.13.3...v0.14.0
[0.13.3]: https://github.com/iyulab/unhwp/compare/v0.13.2...v0.13.3
[0.13.2]: https://github.com/iyulab/unhwp/compare/v0.13.1...v0.13.2
[0.13.1]: https://github.com/iyulab/unhwp/compare/v0.13.0...v0.13.1
[0.13.0]: https://github.com/iyulab/unhwp/compare/v0.12.0...v0.13.0
[0.12.0]: https://github.com/iyulab/unhwp/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/iyulab/unhwp/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/iyulab/unhwp/compare/v0.9.1...v0.10.0
[0.9.1]: https://github.com/iyulab/unhwp/compare/v0.9.0...v0.9.1
[0.9.0]: https://github.com/iyulab/unhwp/compare/v0.8.1...v0.9.0
[0.8.1]: https://github.com/iyulab/unhwp/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/iyulab/unhwp/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/iyulab/unhwp/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/iyulab/unhwp/compare/v0.5.3...v0.6.0
[0.5.3]: https://github.com/iyulab/unhwp/compare/v0.5.2...v0.5.3
[0.5.2]: https://github.com/iyulab/unhwp/compare/v0.5.1...v0.5.2
[0.4.0]: https://github.com/iyulab/unhwp/compare/v0.1.4...v0.4.0
[0.3.0]: https://github.com/iyulab/unhwp/compare/v0.2.5...v0.3.0
[0.2.5]: https://github.com/iyulab/unhwp/compare/v0.2.4...v0.2.5
[0.2.4]: https://github.com/iyulab/unhwp/compare/v0.1.3...v0.2.4
[0.1.3]: https://github.com/iyulab/unhwp/compare/v0.1.2...v0.1.3
[0.1.2]: https://github.com/iyulab/unhwp/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/iyulab/unhwp/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/iyulab/unhwp/releases/tag/v0.1.0
