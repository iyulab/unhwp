using System.Text.Json;
using System.Text.Json.Serialization;

namespace Unhwp;

/// <summary>
/// What becomes of a document with a section that cannot be read.
/// </summary>
public enum ErrorMode
{
    /// <summary>The document fails (the default).</summary>
    Strict,

    /// <summary>
    /// The section is left out, and <see cref="UnhwpDocument.GetOmissions"/> says so. An HWP 3.0
    /// document has one body, and is always read strictly.
    /// </summary>
    Lenient,
}

/// <summary>
/// Options for parsing a document; the defaults are the library's own.
/// </summary>
public sealed class ParseOptions
{
    /// <summary>
    /// What becomes of a document with a section that cannot be read.
    /// Default: <see cref="ErrorMode.Strict"/>.
    /// </summary>
    public ErrorMode ErrorMode { get; set; } = ErrorMode.Strict;

    /// <summary>
    /// Read what the sections say; <see langword="false"/> is structure only, every section
    /// there with none of its content. Default: <see langword="true"/>.
    /// </summary>
    public bool ExtractText { get; set; } = true;

    /// <summary>
    /// Read the images and other binary resources. Default: <see langword="true"/>.
    /// </summary>
    public bool ExtractResources { get; set; } = true;

    /// <summary>
    /// Read the sections in parallel. Default: <see langword="true"/>.
    /// </summary>
    public bool Parallel { get; set; } = true;

    /// <summary>
    /// The options as the native parsing functions read them — every property.
    /// </summary>
    internal string ToJson() =>
        JsonSerializer.Serialize(
            new ParseOptionsJson(
                ErrorMode switch
                {
                    ErrorMode.Strict => "strict",
                    ErrorMode.Lenient => "lenient",
                    _ => throw new ArgumentOutOfRangeException(nameof(ErrorMode)),
                },
                ExtractText,
                ExtractResources,
                Parallel),
            UnhwpJsonContext.Default.ParseOptionsJson);
}

/// <summary>
/// The JSON object the <c>_with_options</c> parsing functions read.
/// </summary>
internal sealed record ParseOptionsJson(
    [property: JsonPropertyName("error_mode")] string ErrorMode,
    [property: JsonPropertyName("extract_text")] bool ExtractText,
    [property: JsonPropertyName("extract_resources")] bool ExtractResources,
    [property: JsonPropertyName("parallel")] bool Parallel);
