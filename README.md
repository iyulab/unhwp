# unhwp

[![Crates.io](https://img.shields.io/crates/v/unhwp.svg)](https://crates.io/crates/unhwp)
[![PyPI](https://img.shields.io/pypi/v/unhwp.svg)](https://pypi.org/project/unhwp/)
[![NuGet](https://img.shields.io/nuget/v/Unhwp.svg)](https://www.nuget.org/packages/Unhwp/)
[![npm](https://img.shields.io/npm/v/@iyulab/unhwp.svg)](https://www.npmjs.com/package/@iyulab/unhwp)
[![Documentation](https://docs.rs/unhwp/badge.svg)](https://docs.rs/unhwp)
[![CI](https://github.com/iyulab/unhwp/actions/workflows/ci.yml/badge.svg)](https://github.com/iyulab/unhwp/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

A high-performance Rust library for extracting HWP/HWPX Korean word processor documents into structured Markdown with assets.

Background article: [Text out of PDF, office and HWP documents, with the structure kept](https://research.iyulab.com/en/technology/document-parsers/) ([한국어](https://research.iyulab.com/technology/document-parsers/)).

## Features

- **Multi-format support**: HWP 5.0 (OLE) and HWPX (XML/ZIP)
- **Multiple output formats**: Markdown, Plain Text, JSON (with full metadata)
- **Structure preservation**: Headings, lists, tables, inline formatting
- **Asset extraction**: Images and binary resources
- **Streaming API**: Memory-efficient section-by-section processing for large documents
- **Section markers**: Optional `<!-- section N -->` boundary markers in output
- **Self-update**: Built-in update mechanism via GitHub releases
- **C-ABI FFI**: Native library for C#, Python, and other languages
- **Parallel processing**: HWPX sections parsed in parallel via Rayon
- **Async support**: Optional Tokio integration

---

## Table of Contents

- [Installation](#installation)
  - [Pre-built Binaries (Recommended)](#pre-built-binaries-recommended)
  - [Updating](#updating)
  - [Install via Cargo](#install-via-cargo)
- [CLI Usage](#cli-usage)
- [Rust Library Usage](#rust-library-usage)
  - [Quick Start](#quick-start)
  - [Streaming API](#streaming-api)
  - [Builder API](#builder-api)
- [C# / .NET Integration](#c--net-integration)
- [Output Formats](#output-formats)
- [Feature Flags](#feature-flags)
- [License](#license)

---

## Installation

### Pre-built Binaries (Recommended)

Download the latest release from [GitHub Releases](https://github.com/iyulab/unhwp/releases/latest).

#### Windows (x64)

```powershell
# Auto-detect latest version and download
$VERSION = (Invoke-RestMethod "https://api.github.com/repos/iyulab/unhwp/releases/latest").tag_name
Invoke-WebRequest -Uri "https://github.com/iyulab/unhwp/releases/latest/download/unhwp-windows-x86_64-${VERSION}.zip" -OutFile "unhwp.zip"
Expand-Archive -Path "unhwp.zip" -DestinationPath "."

# Move to a directory in PATH (optional)
Move-Item -Path "unhwp.exe" -Destination "$env:LOCALAPPDATA\Microsoft\WindowsApps\"

# Verify installation
unhwp --version
```

#### Linux (x64)

```bash
# Auto-detect latest version and download
VERSION=$(curl -s "https://api.github.com/repos/iyulab/unhwp/releases/latest" | grep '"tag_name"' | cut -d'"' -f4)
curl -LO "https://github.com/iyulab/unhwp/releases/latest/download/unhwp-linux-x86_64-${VERSION}.tar.gz"
tar -xzf "unhwp-linux-x86_64-${VERSION}.tar.gz"

# Install to /usr/local/bin (requires sudo)
sudo mv unhwp /usr/local/bin/

# Or install to user directory
mkdir -p ~/.local/bin
mv unhwp ~/.local/bin/
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.bashrc
source ~/.bashrc

# Verify installation
unhwp --version
```

#### macOS

```bash
VERSION=$(curl -s "https://api.github.com/repos/iyulab/unhwp/releases/latest" | grep '"tag_name"' | cut -d'"' -f4)

# Intel Mac
curl -LO "https://github.com/iyulab/unhwp/releases/latest/download/unhwp-macos-x86_64-${VERSION}.tar.gz"
tar -xzf "unhwp-macos-x86_64-${VERSION}.tar.gz"

# Apple Silicon (M1/M2/M3/M4)
curl -LO "https://github.com/iyulab/unhwp/releases/latest/download/unhwp-macos-aarch64-${VERSION}.tar.gz"
tar -xzf "unhwp-macos-aarch64-${VERSION}.tar.gz"

# Install
sudo mv unhwp /usr/local/bin/

# Verify
unhwp --version
```

#### Available Binaries

| Platform | Architecture | File |
|----------|--------------|------|
| Windows | x64 | `unhwp-windows-x86_64-{version}.zip` |
| Windows | ARM64 | `unhwp-windows-aarch64-{version}.zip` |
| Linux | x64 | `unhwp-linux-x86_64-{version}.tar.gz` |
| Linux | x64 (musl) | `unhwp-linux-x86_64-musl-{version}.tar.gz` |
| Linux | ARM64 | `unhwp-linux-aarch64-{version}.tar.gz` |
| Linux | ARM64 (musl) | `unhwp-linux-aarch64-musl-{version}.tar.gz` |
| macOS | Intel | `unhwp-macos-x86_64-{version}.tar.gz` |
| macOS | Apple Silicon | `unhwp-macos-aarch64-{version}.tar.gz` |

### Updating

unhwp includes a built-in self-update mechanism:

```bash
# Check for updates
unhwp update --check

# Update to latest version
unhwp update

# Force reinstall (even if on latest)
unhwp update --force
```

**Network access.** Apart from `unhwp update`, the only request the CLI makes on its own is the
update notice: at most once a day it asks the GitHub releases API
(`api.github.com/repos/iyulab/unhwp/releases`) whether a newer version exists, and caches the
answer in your user cache directory, so the other runs make no request and wait for nothing.
It is not made at all when `--no-update-check` is passed, when `UNHWP_NO_UPDATE_CHECK=1` (or
`UNPARSER_NO_UPDATE_CHECK=1`, for every tool of the family) is set, in CI (`CI` set), or when
stderr is not a terminal (scripts, batch jobs, redirected runs).

The update command automatically:
- Detects your platform
- Downloads the appropriate binary from GitHub Releases
- Replaces the current executable
- Preserves your settings

### Install via Cargo

If you have Rust installed:

```bash
# Install CLI
cargo install unhwp-cli

# Add library to your project
cargo add unhwp
```

---

## CLI Usage

### Basic Conversion

```bash
# Convert HWP/HWPX to Markdown (creates <stem>_<ext>_output/ next to the input)
unhwp document.hwp

# Specify output directory
unhwp document.hwp ./output

# Using subcommand
unhwp convert document.hwp -o ./output
```

### Output Structure

By default, only Markdown is produced. Use `--formats` or `--all` to add more formats:

```bash
# Default: Markdown only
unhwp document.hwp
# → document_hwp_output/extract.md
# → document_hwp_output/images/

# All formats
unhwp convert document.hwp --all
# → document_hwp_output/extract.md
# → document_hwp_output/extract.txt
# → document_hwp_output/content.json
# → document_hwp_output/images/

# Specific formats
unhwp convert document.hwp --formats md,txt
```

### Cleanup Options (for LLM Training Data)

```bash
# Standard cleanup (default when --cleanup is specified without a value)
unhwp document.hwp --cleanup

# Preset selection
unhwp document.hwp --cleanup minimal      # Essential normalization only
unhwp document.hwp --cleanup standard     # Balanced (default)
unhwp document.hwp --cleanup aggressive   # Maximum purification
unhwp document.hwp --cleanup none         # Disable cleanup
```

### Section Markers

Insert `<!-- section N -->` boundaries to identify document sections in output:

```bash
unhwp convert document.hwp --section-markers
```

Output:

```markdown
<!-- section 0 -->

# Introduction

Lorem ipsum...

<!-- section 1 -->

## Appendix
```

### Page Headers and Footers

They are not body text, so Markdown leaves them out unless asked; the JSON has them either way (`header` and `footer` of
each section).

```bash
unhwp convert document.hwpx --include-headers-footers   # > *Header: ...* before a section, > *Footer: ...* after it
```

### Comments

The memos and hidden comments of a document are written as footnotes,
`[^1-2]: Comment by ...: ...`; `--no-comments` leaves them out of the Markdown. The JSON has them either way.

### Commands

```bash
unhwp --help                              # Show help
unhwp --version                           # Show version
unhwp version                             # Show detailed version info
unhwp update --check                      # Check for updates
unhwp update                              # Self-update to latest version
unhwp convert FILE [OPTIONS]              # Convert to directory (default command)
unhwp md FILE [-o OUTPUT]                 # Convert to Markdown (stdout or file)
unhwp text FILE [-o OUTPUT]               # Extract plain text
unhwp json FILE [-o OUTPUT]               # Convert to JSON
unhwp info FILE                           # Show document metadata
unhwp extract FILE [-o DIR]               # Extract binary resources only
unhwp tables FILE [-o DIR] [--tsv]       # Extract tables as CSV (one file per table with -o)
```

### Examples

```bash
# Basic conversion
unhwp report.hwp

# All formats + cleanup for AI training
unhwp convert report.hwp --all --cleanup aggressive

# Section-aware Markdown for downstream parsing
unhwp convert report.hwp --section-markers

# Skip image extraction (faster)
unhwp convert report.hwp --no-images

# Every table as CSV (RFC 4180); with -o, one file per table: s1-t1.csv, s1-t2.csv, ...
# A merged cell's text is in its top-left position, the positions it covers empty.
# A table nested in a cell comes right after the table that holds it.
unhwp tables report.hwp -o ./tables

# Quiet batch conversion (shell) — -q is on the `convert` subcommand
for f in *.hwp; do unhwp convert "$f" -q; done

# Quiet batch conversion (PowerShell)
Get-ChildItem *.hwp | ForEach-Object { unhwp convert $_.FullName -q }
```

---

## Rust Library Usage

### Quick Start

```rust
use unhwp::{parse_file, to_markdown};

fn main() -> unhwp::Result<()> {
    // Simple text extraction
    let text = unhwp::extract_text("document.hwp")?;
    println!("{}", text);

    // Convert to Markdown
    let markdown = to_markdown("document.hwp")?;
    std::fs::write("output.md", markdown)?;

    Ok(())
}
```

### Streaming API

For large documents, process section-by-section without loading the entire document:

```rust
use std::ops::ControlFlow;
use unhwp::{parse_file_streaming, ParseEvent, SectionStreamOptions};

fn main() -> unhwp::Result<()> {
    parse_file_streaming(
        "large.hwp",
        SectionStreamOptions::default(),
        |event| {
            match event {
                ParseEvent::DocumentStart { metadata, section_count, .. } => {
                    println!("Title: {:?}, sections: {}", metadata.title, section_count);
                }
                ParseEvent::SectionParsed(section) => {
                    println!("Section {}: {} blocks", section.index, section.content.len());
                    // section memory is freed after this callback returns
                }
                ParseEvent::SectionFailed { index, error } => {
                    eprintln!("Section {} failed: {}", index, error);
                }
                ParseEvent::DocumentEnd => {}
                ParseEvent::ResourceExtracted { name, data } => {
                    std::fs::write(format!("images/{}", name), data).ok();
                }
            }
            ControlFlow::Continue(())
        },
    )?;
    Ok(())
}
```

Event order is always: `DocumentStart → (SectionParsed | SectionFailed)* → DocumentEnd → ResourceExtracted*`

### Section Markers

```rust
use unhwp::{to_markdown_with_options, RenderOptions, SectionMarkerStyle};

let options = RenderOptions::default()
    .with_section_markers(SectionMarkerStyle::Comment);

let markdown = to_markdown_with_options("document.hwp", &options)?;
// Each section preceded by <!-- section N -->
```

## Output Formats

unhwp provides four complementary output formats:

| Format | Method | Description |
|--------|--------|-------------|
| **RawContent** | `doc.raw_content()` | JSON with full metadata, styles, structure |
| **RawText** | `doc.plain_text()` | Pure text without formatting |
| **Markdown** | `to_markdown()` | Structured Markdown |
| **Images** | `doc.resources` | Extracted binary assets |

### RawContent (JSON)

Get the complete document structure with all metadata:

```rust
let doc = unhwp::parse_file("document.hwp")?;
let json = doc.raw_content();

// JSON includes:
// - metadata: title, author, created, modified
// - sections: paragraphs, tables
// - styles: bold, italic, underline, font, color
// - tables: rows, cells, colspan, rowspan, and what a form says without words:
//   background_color ("#D6D6D6") and has_diagonal (a cell struck through)
// - images, equations, links
```

### Builder API

```rust
use unhwp::{Unhwp, TableFallback};

let markdown = Unhwp::new()
    .with_images(true)
    .with_image_dir("./assets")
    .with_table_fallback(TableFallback::Html)
    .with_frontmatter()
    .lenient()  // Continue past invalid sections
    .parse("document.hwp")?
    .to_markdown()?;
```

### Error Handling Defaults

**Parsing is strict by default.** A section that cannot be read, decompressed or parsed fails
the whole document rather than quietly producing a shorter one. For a format whose sections
carry the body text, a document that is short by one section and a document that was always
that length are not distinguishable after the fact — so the default refuses to make that
ambiguity silently.

Opt into salvaging what is readable:

```rust
use unhwp::{parse_file_with_options, ErrorMode, ParseOptions};

let options = ParseOptions {
    error_mode: ErrorMode::Lenient,
    ..ParseOptions::default()
};
let doc = parse_file_with_options("document.hwp", &options)?;

// Lenient keeps what parsed and says what it dropped.
if !doc.skipped_sections.is_empty() {
    eprintln!("sections left out: {:?}", doc.skipped_sections);
}
```

`Document::skipped_sections` holds the index of every section that was left out, and is always
empty under `Strict`. The streaming API reports the same thing as it goes, as
`ParseEvent::SectionFailed { index, error }`, so both APIs answer the question with the same
indices. Check one of them before treating a lenient result as complete: `sections.len()`
alone reports the same number whether a document had three sections or had five and lost two.

Every binding takes the same choice: `unhwp_parse_file_with_options(path, "{\"error_mode\": \"lenient\"}")`
in C, `unhwp.parse(path, parse_options=unhwp.ParseOptions(error_mode="lenient"))` in Python,
`UnhwpDocument.ParseFile(path, new ParseOptions { ErrorMode = ErrorMode.Lenient })` in C#, and
`omissions` says what was left out.

Its sibling parsers answer this differently, because the formats do: `unpdf` defaults to
lenient, and `undoc` has no error mode at all. Code that drives all three should not assume a
shared default.

### Distribution Documents

An HWP 5.0 distribution document (배포용 문서) keeps its body encrypted, and in its place the file
carries a notice that a newer viewer is needed. unhwp does not decrypt the body: parsing succeeds,
and the text and Markdown are that notice. Tell the notice from content by the document's flag —
`document.metadata.is_distribution` in Rust, `unhwp_is_distribution` in C, `is_distribution` in
Python, `IsDistribution` in .NET and `isDistribution()` in JavaScript.

### What Is Left Out

`Document::omissions()` (`unhwp_omissions` in C, `omissions` in Python and JavaScript, `GetOmissions()` in .NET) lists
what the output leaves out as `{reason, unit, count, lost, option}`, the shape `unpdf` and `undoc` use too. Here `reason`
is `protected` for the body of a distribution document and `damaged` for the sections lenient parsing skipped; both count
`sections` and set `lost`: the output is incomplete. An empty list means that nothing is known to be missing.

### RenderOptions

```rust
use unhwp::{to_markdown_with_options, RenderOptions, SectionMarkerStyle, TableFallback};

let options = RenderOptions::default()
    .with_frontmatter()
    .with_table_fallback(TableFallback::Html)
    .with_max_heading_level(3)
    .with_image_dir("./images")
    .with_image_prefix("images/")
    .with_cleanup()                                      // Standard cleanup
    .with_include_headers_footers(true)                  // > *Header: ...*, > *Footer: ...*
    .with_section_markers(SectionMarkerStyle::Comment);  // <!-- section N -->

let markdown = to_markdown_with_options("document.hwp", &options)?;
```

A table with merged cells has three renderings. `TableFallback::Markdown` (the default) puts a
merged cell's text in its first cell and leaves the cells it spans empty; `TableFallback::Html`
writes an HTML table with `rowspan` and `colspan`; `TableFallback::Repeat` writes a Markdown
table with the merged cell's text in every cell it spans, so each row reads on its own -- for
output that is split into rows or chunks before it is read, as in search indexes and retrieval.
A form made mostly of merged cells keeps its layout only in HTML, which is the one to give a
language model.

## C# / .NET Integration

unhwp provides C-ABI compatible bindings for seamless integration with C# and .NET applications.

### Installation via NuGet

```bash
dotnet add package Unhwp
```

Or via Package Manager Console:

```powershell
Install-Package Unhwp
```

### Getting the Native Library (Manual)

Build from source or download from [GitHub Releases](https://github.com/iyulab/unhwp/releases):

| Platform | Archive | Library |
|----------|---------|---------|
| Windows x64 | `libunhwp-windows-x86_64-v<version>.zip` | `unhwp.dll` |
| Windows arm64 | `libunhwp-windows-aarch64-v<version>.zip` | `unhwp.dll` |
| Linux x64 (glibc) | `libunhwp-linux-x86_64-v<version>.tar.gz` | `libunhwp.so` |
| Linux x64 (musl) | `libunhwp-linux-x86_64-musl-v<version>.tar.gz` | `libunhwp.so` |
| Linux arm64 (glibc) | `libunhwp-linux-aarch64-v<version>.tar.gz` | `libunhwp.so` |
| Linux arm64 (musl) | `libunhwp-linux-aarch64-musl-v<version>.tar.gz` | `libunhwp.so` |
| macOS x64 | `libunhwp-macos-x86_64-v<version>.tar.gz` | `libunhwp.dylib` |
| macOS arm64 | `libunhwp-macos-aarch64-v<version>.tar.gz` | `libunhwp.dylib` |

Each archive holds the library and its C header, `unhwp.h`.

The glibc builds -- the `unhwp` command-line binary, `libunhwp.so` in the glibc archive, and the
Linux library inside the NuGet and PyPI packages -- need **glibc 2.35 or newer** (Ubuntu 22.04,
Debian 12, and later releases). The release build checks this: it stops when a binary asks for
more. On an older system, or one without glibc (Alpine), use the musl archive.

```bash
# Build native library from source (requires ffi feature)
cargo build --release --features ffi
```

The C API is declared in [include/unhwp.h](include/unhwp.h). Failures return `NULL` (or
`-1`); call `unhwp_last_error()` for the message and `unhwp_last_error_kind()` for the
`UnhwpErrorKind` classification.

### Quick Start

```csharp
using Unhwp;

// Parse document — always use `using` to release native memory
using var doc = UnhwpDocument.ParseFile("document.hwp");

// Get Markdown
string markdown = doc.ToMarkdown();
File.WriteAllText("output.md", markdown);

// Get plain text
string text = doc.ToText();

// Get full structured JSON
string json = doc.ToJson();

// With frontmatter
var opts = new MarkdownOptions { IncludeFrontmatter = true };
string mdWithFm = doc.ToMarkdown(opts);

// Document statistics
Console.WriteLine($"Sections: {doc.SectionCount}");
Console.WriteLine($"Resources: {doc.ResourceCount}");
Console.WriteLine($"Title: {doc.Title}");
Console.WriteLine($"Author: {doc.Author}");
```

### Parse from Bytes

```csharp
byte[] data = File.ReadAllBytes("document.hwp");
using var doc = UnhwpDocument.ParseBytes(data);
string markdown = doc.ToMarkdown();
```

### Extract Resources

```csharp
using var doc = UnhwpDocument.ParseFile("document.hwp");
Directory.CreateDirectory("./images");

foreach (var resourceId in doc.GetResourceIds())
{
    var bytes = doc.GetResourceData(resourceId);
    if (bytes != null)
        File.WriteAllBytes($"./images/{resourceId}", bytes);
}
```

### Classifying failures

`UnhwpException.Kind` says *why* a call failed, so callers can react to the reason
instead of matching on message text:

```csharp
try
{
    using var doc = UnhwpDocument.ParseFile(path);
    Console.WriteLine(doc.ToMarkdown());
}
catch (UnhwpException ex)
{
    switch (ex.Kind)
    {
        case UnhwpErrorKind.OleContainer:
        case UnhwpErrorKind.ZipArchive:
            Console.Error.WriteLine("The file is damaged.");
            break;
        case UnhwpErrorKind.UnknownFormat:
        case UnhwpErrorKind.UnsupportedFormat:
            Console.Error.WriteLine("Not a supported HWP/HWPX document.");
            break;
        case UnhwpErrorKind.Encrypted:
            Console.Error.WriteLine("The document cannot be opened without authorization.");
            break;
        default:
            // Also the right branch for a reason this build has no name for.
            Console.Error.WriteLine($"Extraction failed ({ex.Kind}): {ex.Message}");
            break;
    }
}
```

The kind numbers are a stable ABI contract: a new failure reason takes the next free
number and existing ones are never renumbered. Always keep a `default` branch — treat an
unrecognised value as a generic failure so a newer library stays usable. `Kind` is
`Other` for failures raised by the wrapper itself, and never `None` (which means
success).

### ASP.NET Core Example

```csharp
[ApiController]
[Route("api/[controller]")]
public class DocumentController : ControllerBase
{
    [HttpPost("convert")]
    public async Task<IActionResult> ConvertHwp(IFormFile file)
    {
        if (file == null) return BadRequest("No file");

        using var ms = new MemoryStream();
        await file.CopyToAsync(ms);

        try
        {
            using var doc = UnhwpDocument.ParseBytes(ms.ToArray());
            var opts = new MarkdownOptions { IncludeFrontmatter = true };
            return Ok(new { markdown = doc.ToMarkdown(opts) });
        }
        catch (UnhwpException ex)
        {
            return BadRequest(new { error = ex.Message });
        }
    }
}
```

## Supported Formats

| Format | Container | Status |
|--------|-----------|--------|
| HWP 5.0+ | OLE/CFB | ✅ Supported |
| HWPX | ZIP/XML | ✅ Supported |
| HWP 3.x | Binary | ✅ Supported (feature: `hwp3`) |

## Structure Preservation

unhwp maintains document structure during conversion:

- **Headings**: Outline levels → `#`, `##`, `###`
- **Lists**: Ordered and unordered with nesting
- **Numbered paragraphs**: A paragraph numbered by the document's numbering or outline definition
  is written with its number (`1.`, `가)`, `(1)`, `①`, ...), counted in reading order per section
- **Tables**: Cell spans, alignment, HTML fallback for complex tables; a table nested in a cell
  is a table of its own (`TableCell::nested_tables`), written after the table that holds it and
  extracted by `unhwp tables` as its own CSV
- **Images**: Extracted with Markdown references
- **Inline styles**: Bold (`**`), italic (`*`), underline (`<u>`), strikethrough (`~~`)
- **Equations**: LaTeX or script format

## Feature Flags

| Feature | Description | Default |
|---------|-------------|---------|
| `hwp5` | HWP 5.0 binary format support | ✅ |
| `hwpx` | HWPX XML format support | ✅ |
| `hwp3` | Legacy HWP 3.x support (EUC-KR) | ❌ |
| `ffi` | C-ABI foreign function interface (required for C# / native bindings) | ❌ |
| `async` | Async I/O with Tokio | ❌ |

## Benchmarks

Two public benchmarks have scored unhwp beside other HWP/HWPX parsers. The figures are theirs, for the versions
they ran; what our own run of the published 0.29.0 gives is below them. Both are small, recent and each the work of
one author.

**[hwp-parser-bench](https://github.com/RionHwang0/hwp-parser-bench)** (results of 2026-12-05, read at `0cd38e8`) —
unhwp 0.24.2 among nine HWPX and eight HWP entries, on government press releases. Its author has also sent changes to unhwp.

| | unhwp | Best of the others |
|---|---|---|
| HWPX, 105 files: text | 100.0 | 100.0 (kordoc) |
| HWPX: table text | 100.0 | 100.0 (kordoc, pyhwpxlib) |
| HWPX: table cells | 99.3 | **99.8** (rhwp-python) |
| HWPX: tables exactly right | **99.5** | 98.8 (rhwp-python) |
| HWP 5.0, 93 files: text | 98.6 | **99.6** (kordoc) |
| Median time per file, HWPX / HWP | **2 ms** / **1 ms** | 5 ms / 3 ms |

**[hwp-parse-bench](https://github.com/hall7024/hwp-parse-bench)** (run of 2026-11-13, read at `d3934d6`) — unhwp
0.23.1 among ten entries, on 22 HWPX press releases and 50 HWP files.

| | unhwp | Best of the others |
|---|---|---|
| Text and order (NID), HWPX | 0.995 | **0.999** (kordoc) |
| Tables of two rows and columns or more (TEDS) | 0.978 | **0.990** (rhwp-python) |
| All tables (TEDS) | 0.389 | **0.996** (rhwp-python) |
| Characters of HWP files without an HWPX twin (F1) | **0.999** | **0.999** (pyhwp) |

**unhwp 0.29.0, run by us** on 2026-12-28, on Windows, with both scorers unchanged. The versions above, run the same way, gave the
published scores back.

- *hwp-parser-bench*: 100.0 on all four HWPX measures over 101 files, and 98.6 for the text of the 93 HWP files. That is
  not a gain over 0.24.2, which scores the same on those tables: four HWPX files have changed at their source and could
  not be used, and one of them is the file 0.24.2 lost its table points on.
- *hwp-parse-bench*: NID 0.996; every other figure in its table is the same as for 0.23.1.
- The first benchmark's generated documents also score headings: 100%, where 0.26.0 found 40% of them, not reading the
  first outline level (개요 1) as a heading. That was found on these documents, so they are not a held-out test of it.

What they show unhwp does not do:

- **Distribution documents (배포용 문서)** keep their body encrypted. unhwp does not decrypt it: what it reads is the
  notice stored in its place, and the document's metadata says it is one (`is_distribution`). kordoc, rhwp-python and
  pyhwp read the body.
- **Boxes and single rows are written as text, not as tables.** Press releases draw their title boxes, their
  section headings (`붙임 1 | 행사 개요`) and their release line (`보도시점 | … | 배포 | …`) as tables of one cell or
  one row. unhwp writes a table of one row as a line of text, its cells separated by spaces, and a table whose every
  row is one cell across the whole width as its paragraphs. That is the 0.389: a score over all tables counts each of
  these as a missing table.

## Performance

- Parallel section processing with Rayon
- Zero-copy parsing where possible
- Memory-efficient streaming for large documents

Run benchmarks:
```bash
cargo bench
```

## Acknowledgement

본 제품은 한글과컴퓨터의 한글 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다.
(This product was developed with reference to Hancom's published documents on the HWP file
format.)

## License

MIT License - see [LICENSE](LICENSE) for details.
