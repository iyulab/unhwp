//! unhwp CLI - HWP/HWPX document extraction tool
//!
//! A command-line tool for extracting content from HWP and HWPX files.

mod writer;

use clap::{Parser, Subcommand, ValueEnum};
use colored::*;
use indicatif::{ProgressBar, ProgressStyle};
use std::io::{self, Write};
use std::ops::ControlFlow;
use std::path::PathBuf;
use unhwp::{
    model::{Document, OmissionReason},
    parse_file, parse_file_streaming, render, ErrorMode, ParseEvent, RenderOptions,
    SectionMarkerStyle, SectionStreamOptions, TableFallback,
};
use unparser_shared::cli_update::{self, Tool, UpdateCheck};
use unparser_shared::fs_path;
use writer::{MultiFormatWriter, OutputFormat};

/// The subdirectory `convert` extracts images into, relative to its output directory.
/// The markdown link prefix is derived from it rather than written out a second time.
const IMAGES_SUBDIR: &str = "images";

/// HWP/HWPX document extraction to Markdown, text, and JSON
/// This tool, for the update notice and the `update` command.
const TOOL: Tool = Tool {
    repo_owner: "iyulab",
    repo_name: "unhwp",
    bin_name: "unhwp",
    crate_name: "unhwp-cli",
    current_version: env!("CARGO_PKG_VERSION"),
};

#[derive(Parser)]
#[command(
    name = "unhwp",
    author = "iyulab",
    version,
    about = "Extract content from HWP/HWPX documents",
    long_about = "unhwp - High-performance HWP/HWPX document extraction tool.\n\n\
                  Converts HWP and HWPX files to Markdown, plain text, or JSON.\n\n\
                  Usage:\n  \
                  unhwp <file>              Extract Markdown to output directory\n  \
                  unhwp <file> <output>     Extract to specified directory\n  \
                  unhwp md <file>           Convert to Markdown only\n\n\
                  본 제품은 한글과컴퓨터의 한글 문서 파일(.hwp) 공개 문서를 참고하여 개발하였습니다."
)]
struct Cli {
    /// Do not check GitHub for a newer release (also: `UNHWP_NO_UPDATE_CHECK=1`, or
    /// `UNPARSER_NO_UPDATE_CHECK=1` for every tool of the family). No check is made in CI or
    /// when stderr is not a terminal either.
    #[arg(long, global = true)]
    no_update_check: bool,

    #[command(subcommand)]
    command: Option<Commands>,

    /// Input file path (for default conversion)
    #[arg(global = false)]
    input: Option<PathBuf>,

    /// Output directory (for default conversion)
    #[arg(global = false)]
    output: Option<PathBuf>,

    /// Output directory, as `convert -o` takes it -- the same as OUTPUT
    #[arg(
        short = 'o',
        long = "output",
        value_name = "DIR",
        conflicts_with = "output"
    )]
    output_dir: Option<PathBuf>,

    /// Apply text cleanup preset
    #[arg(long, global = true)]
    cleanup: Option<CleanupMode>,

    /// Apply the markdown shape-refinement pass (table shape, list numbering,
    /// link/image paths, frontmatter, section anchors)
    #[arg(long, global = true)]
    refine: bool,
}

/// Arguments for the `convert` subcommand.
#[derive(Parser, Debug)]
struct ConvertArgs {
    /// Input file path
    input: PathBuf,

    /// Output directory (default: <stem>_<ext>_output next to the input)
    #[arg(short, long)]
    output: Option<PathBuf>,

    /// Apply text cleanup preset
    #[arg(long)]
    cleanup: Option<CleanupMode>,

    /// Apply the markdown shape-refinement pass (table shape, list numbering,
    /// link/image paths, frontmatter, section anchors)
    #[arg(long)]
    refine: bool,

    /// Output formats to produce (comma-separated: md,txt,json)
    #[arg(long, value_delimiter = ',', default_value = "md")]
    formats: Vec<String>,

    /// Produce all output formats (md + txt + json)
    #[arg(long)]
    all: bool,

    /// Skip image extraction (images are extracted by default)
    #[arg(long)]
    no_images: bool,

    /// Write each section's page header and footer around it in Markdown output
    /// (`> *Header: ...*`, `> *Footer: ...*`)
    #[arg(long)]
    include_headers_footers: bool,

    /// Leave out the comments (memos) people left on the text
    #[arg(long)]
    no_comments: bool,

    /// Emit <!-- section N --> markers before each section in Markdown output
    #[arg(long)]
    section_markers: bool,

    /// Suppress progress output
    #[arg(short, long)]
    quiet: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// Convert a document (default command — Markdown output by default)
    Convert(ConvertArgs),

    /// Convert a document to Markdown
    #[command(visible_alias = "md")]
    Markdown {
        /// Input file path
        input: PathBuf,

        /// Output file path (default: stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Include YAML frontmatter with metadata
        #[arg(short, long)]
        frontmatter: bool,

        /// Table rendering mode
        #[arg(long, default_value = "markdown")]
        table_mode: TableMode,

        /// Apply text cleanup
        #[arg(long)]
        cleanup: Option<CleanupMode>,

        /// Apply the markdown shape-refinement pass (table shape, list
        /// numbering, link/image paths, frontmatter, section anchors)
        #[arg(long)]
        refine: bool,

        /// Write each section's page header and footer around it in Markdown output
        /// (`> *Header: ...*`, `> *Footer: ...*`)
        #[arg(long)]
        include_headers_footers: bool,

        /// Leave out the comments (memos) people left on the text
        #[arg(long)]
        no_comments: bool,

        /// Maximum heading level (1-6, default: 4)
        #[arg(long, default_value = "4")]
        max_heading: u8,
    },

    /// Convert a document to plain text
    Text {
        /// Input file path
        input: PathBuf,

        /// Output file path (default: stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Apply text cleanup
        #[arg(long)]
        cleanup: Option<CleanupMode>,

        /// Accepted for API consistency with other subcommands; has no
        /// effect since plain text output is not markdown.
        #[arg(long)]
        refine: bool,
    },

    /// Convert a document to JSON
    Json {
        /// Input file path
        input: PathBuf,

        /// Output file path (default: stdout)
        #[arg(short, long)]
        output: Option<PathBuf>,

        /// Output compact JSON (no indentation)
        #[arg(long)]
        compact: bool,
    },

    /// Show document information and metadata
    Info {
        /// Input file path
        input: PathBuf,
    },

    /// Extract resources (images, media) from a document
    Extract {
        /// Input file path
        input: PathBuf,

        /// Output directory for resources
        #[arg(short, long, default_value = ".")]
        output: PathBuf,
    },

    /// Extract the tables as CSV (RFC 4180), one per table
    ///
    /// Without --output the tables are written to standard output, a blank line between
    /// two. With --output each table is a file in that directory, named for the section it
    /// is in and its place there: s1-t1.csv, s1-t2.csv, … A merged cell's text is in its
    /// top-left position and the positions it covers are empty.
    Tables {
        /// Input file path
        input: PathBuf,

        /// Output directory (stdout if not specified)
        #[arg(short, long, value_name = "DIR")]
        output: Option<PathBuf>,

        /// Write tab-separated values (.tsv) instead of CSV
        #[arg(long)]
        tsv: bool,
    },

    /// Update unhwp to the latest version
    Update {
        /// Check only, don't install
        #[arg(long)]
        check: bool,

        /// Force update even if on latest version
        #[arg(long)]
        force: bool,
    },

    /// Show version information
    Version,
}

/// Table rendering mode
#[derive(Clone, ValueEnum, Debug)]
enum TableMode {
    /// Standard Markdown tables
    Markdown,
    /// HTML tables (for complex layouts)
    Html,
    /// Markdown tables with a merged cell's text repeated in every cell it spans
    Repeat,
}

impl From<TableMode> for TableFallback {
    fn from(mode: TableMode) -> Self {
        match mode {
            TableMode::Markdown => TableFallback::Markdown,
            TableMode::Html => TableFallback::Html,
            TableMode::Repeat => TableFallback::Repeat,
        }
    }
}

/// Cleanup mode
#[derive(Clone, ValueEnum, Debug)]
enum CleanupMode {
    /// No cleanup
    None,
    /// Minimal cleanup
    Minimal,
    /// Standard cleanup (default)
    Standard,
    /// Aggressive cleanup
    Aggressive,
}

/// Check if we should perform background update check.
/// Skip for update/version commands to avoid redundant checks.
fn should_check_update(cli: &Cli) -> bool {
    !matches!(
        &cli.command,
        Some(Commands::Update { .. }) | Some(Commands::Version)
    )
}

fn main() {
    let cli = Cli::parse();

    // Start background update check (except for update/version commands)
    let update_check = if should_check_update(&cli) {
        UpdateCheck::start(TOOL, cli.no_update_check)
    } else {
        None
    };

    // Run the main command
    let result = run(cli);

    // Check for update result and show notification if available
    if let Some(check) = update_check {
        check.finish();
    }

    // Handle errors
    if let Err(e) = result {
        eprintln!("{}: {}", "Error".red().bold(), e);
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    // Handle default command (unhwp <file> [output])
    if cli.command.is_none() {
        if let Some(input) = cli.input {
            // Synthesize ConvertArgs with defaults (MD-only, images on)
            let args = ConvertArgs {
                input,
                output: cli.output.or(cli.output_dir),
                cleanup: cli.cleanup,
                refine: cli.refine,
                formats: vec!["md".to_string()],
                all: false,
                no_images: false,
                include_headers_footers: false,
                no_comments: false,
                section_markers: false,
                quiet: false,
            };
            return cmd_convert(args);
        } else {
            // No input provided, show help
            use clap::CommandFactory;
            Cli::command().print_help()?;
            return Ok(());
        }
    }

    match cli.command.unwrap() {
        Commands::Convert(args) => {
            cmd_convert(args)?;
        }

        Commands::Markdown {
            input,
            output,
            frontmatter,
            table_mode,
            cleanup,
            refine,
            include_headers_footers,
            no_comments,
            max_heading,
        } => {
            let pb = create_spinner("Parsing document...");

            let doc = parse_file(&input)?;
            pb.set_message("Rendering to Markdown...");

            let mut options = RenderOptions::default()
                .with_table_fallback(table_mode.into())
                .with_max_heading_level(max_heading)
                .with_include_headers_footers(include_headers_footers)
                .with_include_comments(!no_comments);

            if frontmatter {
                options = options.with_frontmatter();
            }

            apply_cleanup(&mut options, cleanup);

            if refine {
                options = options.with_refine();
            }

            let markdown = render::render_markdown(&doc, &options)?;

            pb.finish_and_clear();
            write_output(output.as_ref(), &markdown)?;
            report_omissions(&doc);

            if let Some(ref path) = output {
                println!(
                    "{} Converted to Markdown: {}",
                    "✓".green().bold(),
                    path.display()
                );
            }
        }

        Commands::Text {
            input,
            output,
            cleanup,
            refine,
        } => {
            let pb = create_spinner("Parsing document...");

            let doc = parse_file(&input)?;
            pb.set_message("Extracting text...");

            let text = doc.plain_text();

            pb.finish_and_clear();
            write_output(output.as_ref(), &text)?;
            report_omissions(&doc);

            if let Some(ref path) = output {
                println!(
                    "{} Converted to text: {}",
                    "✓".green().bold(),
                    path.display()
                );
            }

            // Suppress unused variable warning - cleanup/refine are accepted for API consistency
            let _ = cleanup;
            let _ = refine;
        }

        Commands::Json {
            input,
            output,
            compact,
        } => {
            let pb = create_spinner("Parsing document...");

            let doc = parse_file(&input)?;
            pb.set_message("Rendering to JSON...");

            let json = if compact {
                serde_json::to_string(&doc)?
            } else {
                serde_json::to_string_pretty(&doc)?
            };

            pb.finish_and_clear();
            write_output(output.as_ref(), &json)?;
            report_omissions(&doc);

            if let Some(ref path) = output {
                println!(
                    "{} Converted to JSON: {}",
                    "✓".green().bold(),
                    path.display()
                );
            }
        }

        Commands::Info { input } => {
            let pb = create_spinner("Analyzing document...");

            let format = unhwp::detect_format_from_path(&input)?;
            let doc = parse_file(&input)?;

            pb.finish_and_clear();

            println!("{}", "Document Information".cyan().bold());
            println!("{}", "─".repeat(40));
            println!(
                "{}: {}",
                "File".bold(),
                input.file_name().unwrap_or_default().to_string_lossy()
            );
            println!("{}: {:?}", "Format".bold(), format);
            println!("{}: {}", "Sections".bold(), doc.sections.len());
            println!("{}: {}", "Resources".bold(), doc.resources.len());

            if let Some(ref title) = doc.metadata.title {
                println!("{}: {}", "Title".bold(), title);
            }
            if let Some(ref author) = doc.metadata.author {
                println!("{}: {}", "Author".bold(), author);
            }
            if let Some(ref created) = doc.metadata.created {
                println!("{}: {}", "Created".bold(), created);
            }
            if let Some(ref modified) = doc.metadata.modified {
                println!("{}: {}", "Modified".bold(), modified);
            }
            if doc.metadata.is_distribution {
                println!("{}: Yes (DRM protected)", "Distribution".bold());
            }

            let text = doc.plain_text();
            let word_count = text.split_whitespace().count();
            let char_count = text.len();
            println!("\n{}", "Content Statistics".cyan().bold());
            println!("{}", "─".repeat(40));
            println!("{}: {}", "Words".bold(), word_count);
            println!("{}: {}", "Characters".bold(), char_count);
            println!("{}: {}", "Paragraphs".bold(), doc.paragraph_count());
        }

        Commands::Extract { input, output } => {
            let pb = create_spinner("Extracting resources...");

            let doc = parse_file(&input)?;

            fs_path::create_dir_all(&output)?;

            let mut count = 0;
            for (name, resource) in &doc.resources {
                let path = output.join(name);
                fs_path::write(&path, &resource.data)?;
                count += 1;
            }

            pb.finish_and_clear();
            report_omissions(&doc);

            if count > 0 {
                println!(
                    "{} Extracted {} resources to {}",
                    "✓".green().bold(),
                    count,
                    output.display()
                );
            } else {
                println!("{} No resources found in document", "!".yellow().bold());
            }
        }

        Commands::Tables { input, output, tsv } => {
            cmd_tables(&input, output.as_deref(), tsv)?;
        }

        Commands::Update { check, force } => {
            if let Err(e) = cli_update::run_update(&TOOL, check, force) {
                eprintln!("{}: {}", "Error".red().bold(), e);
                std::process::exit(1);
            }
        }

        Commands::Version => {
            print_version();
        }
    }

    Ok(())
}

/// Run the `convert` subcommand — streaming path.
///
/// Uses `parse_file_streaming` to process sections one at a time, keeping
/// memory bounded for large documents. The full `Document` is never
/// materialized in memory.
fn cmd_convert(args: ConvertArgs) -> Result<(), Box<dyn std::error::Error>> {
    // Determine output directory
    let output_dir = match args.output {
        Some(ref p) => p.clone(),
        None => default_output_dir(&args.input),
    };

    // Create output directory
    fs_path::create_dir_all(&output_dir)?;

    // Resolve formats: --all overrides --formats
    let formats: Vec<OutputFormat> = if args.all {
        vec![
            OutputFormat::Markdown,
            OutputFormat::Text,
            OutputFormat::Json,
        ]
    } else {
        let mut fmts = Vec::new();
        for s in &args.formats {
            match OutputFormat::from_str(s) {
                Some(f) => fmts.push(f),
                None => return Err(format!("Unknown format '{}'. Use: md, txt, json", s).into()),
            }
        }
        if fmts.is_empty() {
            fmts.push(OutputFormat::Markdown);
        }
        fmts
    };

    // Images directory (None = skip)
    let images_dir: Option<PathBuf> = if args.no_images {
        None
    } else {
        Some(output_dir.join(IMAGES_SUBDIR))
    };

    // Build render options. The link prefix comes from the same constant the directory
    // above is built from: this command writes the image files and renders the links
    // that point at them, and the two halves must not be able to disagree.
    // `--no-images` renders no image blocks at all, so the prefix is emptied rather than
    // left at the library default (`assets/`), which names a directory this command does
    // not create.
    let mut render_opts = RenderOptions::default()
        .with_frontmatter()
        .with_include_headers_footers(args.include_headers_footers)
        .with_include_comments(!args.no_comments)
        .with_image_prefix(if images_dir.is_some() {
            format!("{}/", IMAGES_SUBDIR)
        } else {
            String::new()
        });
    if args.section_markers {
        render_opts = render_opts.with_section_markers(SectionMarkerStyle::Comment);
    }
    apply_cleanup(&mut render_opts, args.cleanup);
    if args.refine {
        render_opts = render_opts.with_refine();
    }

    // Streaming options: lenient for CLI (best-effort)
    let opts = SectionStreamOptions {
        error_mode: ErrorMode::Lenient,
        extract_resources: images_dir.is_some(),
        ..SectionStreamOptions::default()
    };

    // Progress bar — starts at 0; length set in DocumentStart handler
    let pb = if args.quiet {
        None
    } else {
        let pb = ProgressBar::new(0);
        pb.set_style(
            ProgressStyle::default_bar()
                .template("{spinner:.green} [{bar:40.cyan/blue}] {pos}/{len} sections {msg}")
                .unwrap()
                .progress_chars("#>-"),
        );
        Some(pb)
    };

    // State accumulated across events
    let mut mfw: Option<MultiFormatWriter> = None;
    let mut summary_result: Option<writer::WriteSummary> = None;
    let mut section_count_total: usize = 0;
    let mut protected = false;
    let mut image_count: u32 = 0;

    // Carry errors out of the closure (FnMut cannot return Result)
    let mut cb_err: Option<Box<dyn std::error::Error>> = None;

    let quiet = args.quiet;
    let output_dir_clone = output_dir.clone();
    let images_dir_clone = images_dir.clone();

    // `styles` from DocumentStart has lifetime tied to the streaming call.
    // Pass an empty StyleRegistry to write_section — render_section_standalone
    // uses embedded heading_level from parsed data, not from the registry.
    use unhwp::model::StyleRegistry;
    let empty_styles = StyleRegistry::new();

    parse_file_streaming(&args.input, opts, |event| {
        match event {
            ParseEvent::DocumentStart {
                metadata,
                styles,
                section_count,
                image_map,
            } => {
                section_count_total = section_count;
                protected = metadata.is_distribution;
                // Inject image map so streaming renderer resolves IDs to
                // filenames with extensions (e.g. "image5" → "image5.bmp").
                render_opts.image_id_map = image_map;
                // Create MultiFormatWriter with styles from this event
                match MultiFormatWriter::new(
                    &output_dir_clone,
                    &formats,
                    render_opts.clone(),
                    styles,
                ) {
                    Err(e) => {
                        cb_err = Some(e.into());
                        return ControlFlow::Break(());
                    }
                    Ok(mut writer) => {
                        if let Err(e) = writer.write_document_start(metadata, styles) {
                            cb_err = Some(e.into());
                            return ControlFlow::Break(());
                        }
                        mfw = Some(writer);
                    }
                }
                if let Some(ref pb) = pb {
                    if section_count > 0 {
                        pb.set_length(section_count as u64);
                    } else {
                        // Unknown section count — switch to spinner style
                        pb.set_style(
                            ProgressStyle::default_spinner()
                                .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"])
                                .template("{spinner:.blue} {msg}")
                                .unwrap(),
                        );
                        pb.enable_steady_tick(std::time::Duration::from_millis(100));
                        pb.set_message("Processing sections...");
                    }
                }
            }

            ParseEvent::SectionParsed(section) => {
                if let Some(ref mut writer) = mfw {
                    // render_section_standalone uses embedded heading_level from
                    // parsed data; passing empty_styles is correct here.
                    if let Err(e) = writer.write_section(section, &empty_styles) {
                        cb_err = Some(e.into());
                        return ControlFlow::Break(());
                    }
                } else if !quiet {
                    eprintln!("Warning: section data arrived before DocumentStart — skipping");
                }
                if let Some(ref pb) = pb {
                    pb.inc(1);
                }
            }

            ParseEvent::SectionFailed { index, error } => {
                if !quiet {
                    eprintln!(
                        "{}: section {} failed: {}",
                        "Warning".yellow().bold(),
                        index,
                        error
                    );
                }
                if let Some(ref pb) = pb {
                    pb.inc(1);
                }
            }

            ParseEvent::DocumentEnd => {
                if let Some(writer) = mfw.take() {
                    match writer.finish() {
                        Err(e) => {
                            cb_err = Some(e.into());
                            return ControlFlow::Break(());
                        }
                        Ok(s) => {
                            summary_result = Some(s);
                        }
                    }
                } else {
                    // cb_err is set from DocumentStart failure; post-closure check handles it
                }
            }

            ParseEvent::ResourceExtracted { name, data } => {
                if let Some(ref dir) = images_dir_clone {
                    let result: io::Result<()> = (|| {
                        fs_path::create_dir_all(dir)?;
                        // Sanitize resource name to prevent path traversal attacks
                        let safe_name = std::path::Path::new(&name)
                            .file_name()
                            .unwrap_or_else(|| std::ffi::OsStr::new(&name));
                        fs_path::write(dir.join(safe_name), &data)?;
                        Ok(())
                    })();
                    match result {
                        Err(e) => {
                            cb_err = Some(e.into());
                            return ControlFlow::Break(());
                        }
                        Ok(()) => {
                            image_count += 1;
                        }
                    }
                }
            }
        }
        ControlFlow::Continue(())
    })?;

    // Propagate any error from inside the closure
    if let Some(e) = cb_err {
        return Err(e);
    }

    if let Some(ref pb) = pb {
        pb.finish_and_clear();
    }

    let summary = summary_result.unwrap_or_default();

    // The sections that could not be read were told of as they failed.
    if protected && !quiet {
        warn(PROTECTED);
    }

    // Print summary
    println!("{}", "Conversion Complete".green().bold());
    println!("{}", "─".repeat(40));
    println!("{}: {}", "Output".bold(), output_dir.display());

    if let Some(ref p) = summary.md_path {
        println!(
            "  {} {}",
            "✓".green(),
            p.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    if let Some(ref p) = summary.txt_path {
        println!(
            "  {} {}",
            "✓".green(),
            p.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    if let Some(ref p) = summary.json_path {
        println!(
            "  {} {}",
            "✓".green(),
            p.file_name().unwrap_or_default().to_string_lossy()
        );
    }
    if image_count > 0 {
        println!("  {} images/ ({} files)", "✓".green(), image_count);
    }

    // Statistics
    println!("\n{}", "Statistics".cyan().bold());
    println!("{}", "─".repeat(40));
    println!("{}: {}", "Sections".bold(), section_count_total);
    println!("{}: {}", "Words".bold(), summary.word_count);
    if image_count > 0 {
        println!("{}: {}", "Resources".bold(), image_count);
    }

    Ok(())
}

/// What the output of a distribution document is.
const PROTECTED: &str = "the text of this distribution document is encrypted and was not read; \
                         what is written is the notice the file holds in its place";

/// Say on standard error what the output does not hold, so that a notice or a part of a document
/// is not taken for the whole of it and piped output stays the document alone.
fn report_omissions(doc: &Document) {
    for omission in doc.omissions() {
        match omission.reason {
            OmissionReason::Protected => warn(PROTECTED),
            _ => warn(&format!(
                "{} section(s) of the document could not be read",
                omission.count
            )),
        }
    }
}

fn warn(message: &str) {
    eprintln!("{}: {}", "Warning".yellow().bold(), message);
}

fn apply_cleanup(options: &mut RenderOptions, cleanup: Option<CleanupMode>) {
    if let Some(mode) = cleanup {
        match mode {
            CleanupMode::None => {}
            CleanupMode::Minimal => *options = options.clone().with_minimal_cleanup(),
            CleanupMode::Standard => *options = options.clone().with_cleanup(),
            CleanupMode::Aggressive => *options = options.clone().with_aggressive_cleanup(),
        }
    }
}

fn print_version() {
    println!("{} {}", "unhwp".green().bold(), env!("CARGO_PKG_VERSION"));
    println!("High-performance HWP/HWPX document extraction to Markdown");
    println!();
    println!("Supported formats: HWP 5.0, HWPX, HWP 3.x");
    println!("Repository: https://github.com/iyulab/unhwp");
}

fn create_spinner(message: &str) -> ProgressBar {
    let pb = ProgressBar::new_spinner();
    pb.set_style(
        ProgressStyle::default_spinner()
            .tick_strings(&["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"])
            .template("{spinner:.blue} {msg}")
            .unwrap(),
    );
    pb.set_message(message.to_string());
    pb.enable_steady_tick(std::time::Duration::from_millis(100));
    pb
}

/// Write every table of the document as delimited text: to standard output, a blank line
/// between two, or one file per table in `output`, named `s<section>-t<n>.<ext>`.
fn cmd_tables(
    input: &std::path::Path,
    output: Option<&std::path::Path>,
    tsv: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let doc = parse_file(input)?;
    report_omissions(&doc);

    let (delimiter, extension) = if tsv { ('\t', "tsv") } else { (',', "csv") };
    let tables: Vec<(usize, usize, String)> = doc
        .tables()
        .map(|(section, n, table)| (section, n, table.to_delimited(delimiter)))
        .collect();

    match output {
        // Standard output carries the tables alone, so it can be piped into another tool.
        None => {
            let text: Vec<&str> = tables.iter().map(|(_, _, t)| t.as_str()).collect();
            print!("{}", text.join("\r\n"));
        }
        Some(dir) => {
            fs_path::create_dir_all(dir)?;
            for (section, n, text) in &tables {
                let name = format!("s{section}-t{n}.{extension}");
                fs_path::write(dir.join(&name), text)?;
                println!("{} {}", "Extracted".green(), name);
            }
            println!(
                "\n{} {} tables extracted",
                "Done!".green().bold(),
                tables.len()
            );
        }
    }
    Ok(())
}

fn write_output(path: Option<&PathBuf>, content: &str) -> Result<(), Box<dyn std::error::Error>> {
    match path {
        Some(p) => {
            fs_path::write(p, content)?;
        }
        None => {
            let stdout = io::stdout();
            let mut handle = stdout.lock();
            writeln!(handle, "{}", content)?;
        }
    }
    Ok(())
}

/// The directory a conversion writes to when no `--output` is given: next to the input,
/// named after its stem *and* its extension.
///
/// The extension is what tells `report.docx` and `report.pptx` apart; a directory named
/// after the stem alone sends both to the same place, where the second conversion
/// silently overwrites the first one's files. Lowercased, because on the file systems
/// that ignore case `report.PDF` and `report.pdf` are the same file.
fn default_output_dir(input: &std::path::Path) -> PathBuf {
    let stem = input.file_stem().unwrap_or_default().to_string_lossy();
    let name = match input.extension() {
        Some(ext) => format!("{}_{}_output", stem, ext.to_string_lossy().to_lowercase()),
        None => format!("{}_output", stem),
    };
    input
        .parent()
        .unwrap_or(std::path::Path::new("."))
        .join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_output_dirs_differ_for_inputs_differing_only_in_extension() {
        let a = default_output_dir(std::path::Path::new("dir/A2.hwp"));
        let b = default_output_dir(std::path::Path::new("dir/A2.hwpx"));
        assert_ne!(a, b);
        assert_eq!(a, std::path::Path::new("dir").join("A2_hwp_output"));
    }

    #[test]
    fn default_output_dir_lowercases_the_extension_and_handles_none() {
        assert_eq!(
            default_output_dir(std::path::Path::new("Report.HWP")),
            std::path::Path::new("").join("Report_hwp_output")
        );
        assert_eq!(
            default_output_dir(std::path::Path::new("README")),
            std::path::Path::new("").join("README_output")
        );
    }

    #[test]
    fn test_cli_parse() {
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn test_output_format_from_str() {
        assert_eq!(OutputFormat::from_str("md"), Some(OutputFormat::Markdown));
        assert_eq!(
            OutputFormat::from_str("markdown"),
            Some(OutputFormat::Markdown)
        );
        assert_eq!(OutputFormat::from_str("txt"), Some(OutputFormat::Text));
        assert_eq!(OutputFormat::from_str("text"), Some(OutputFormat::Text));
        assert_eq!(OutputFormat::from_str("json"), Some(OutputFormat::Json));
        assert_eq!(OutputFormat::from_str("JSON"), Some(OutputFormat::Json));
        assert_eq!(OutputFormat::from_str("unknown"), None);
    }
}
